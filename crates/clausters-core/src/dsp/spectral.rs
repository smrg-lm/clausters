//! **Editing a region of a sound's spectrum**: a stretch of time by a band of
//! frequencies (or any shape inside it) made quieter, louder, taken away, or
//! filled from what surrounds it.
//!
//! # The problem
//!
//! A short-time Fourier transform (STFT) overlaps its windows, so it has more
//! coefficients than the sound has samples, and most arrays of coefficients
//! are the transform of no sound. Multiplying the cells of a region by a gain
//! and transforming back gives the nearest sound to that array, whose own
//! transform is neither: the region keeps part of what was to go, and what
//! was outside it changes. That is heard as the ghost of what was erased and
//! as a smear around the region's edges.
//!
//! # A change of level: a least-squares problem with one weight
//!
//! After Kreme, Emiya, Chaux and Torresani, "Time-frequency fading algorithms
//! based on Gabor multipliers" (IEEE Journal of Selected Topics in Signal
//! Processing 15(1), 2021), and their local form ("Local time-frequency
//! fading", 2022). With `V` the STFT, `z` the sound, `omega` the region and
//! `g` its gain, the sound answered is the one that minimizes
//!
//! ```text
//! |V x - V z|^2 outside omega  +  weight * |V x - g V z|^2 inside it
//! ```
//!
//! A weight of 1 is the plain multiplication; a larger one takes more of the
//! region away and still leaves outside it the least change that allows. The
//! weight is found, not asked for: it is the one at which the energy left in
//! the region is the one the gain asks for.
//!
//! With `P` the projection of a sound on the region's cells, the change `y`
//! solves `(I + (weight - 1) P) y = weight (g - 1) P z`. It is a sum of the
//! region's own windowed cells, so **nothing further than one window from the
//! region changes at all**, and each step of the conjugate gradient that
//! solves it transforms the region's columns alone. The eigenvalues of `P`
//! gather at 0 and 1, so a few steps are enough whatever the weight.
//!
//! # An erasure: each cell brought down to its background
//!
//! The same problem, with a target of its own for each cell in the place of
//! `g V z`. A gain of 0 over the region would leave a hole in a room's noise,
//! and no weight fills it: what energy is left gathers at the region's border.
//!
//! A cell holds an event of energy `S` over a background of energy `B`, both
//! taken as Gaussian, so what the background was there is known up to its
//! spread: it is the cell times `w = B / (S + B)`, the Wiener filter's
//! estimate, with a deviation of energy `B (1 - w)`. The target is that
//! estimate and a noise of that energy, one sound of those that may have been
//! there, whose energy is `B` whatever the event's. The estimate alone would
//! be a hole, and the cell scaled down to `B` a faint event, as pure as the one
//! that was there. Where nothing stands out of the background `w` is 1 and
//! the cell is left as it is. The weight is the least that brings the region
//! to its targets.
//!
//! # A region isolated: what the change takes out
//!
//! The region alone is the change itself, of the region taken down as far as
//! one is ever taken: what is heard alone, copied or measured is then exactly
//! what goes, and the two parts are the sound again. It is the estimate Le
//! Roux and Vincent call consistent ("Consistent Wiener filtering for audio
//! source separation", IEEE Signal Processing Letters 20(3), 2013), whose
//! mask is this region: the cells of a loud event reach past what is drawn
//! around it, and the region's cells alone transformed back leave that part
//! behind.
//!
//! # A fill: a sparse phase-aware spectrum
//!
//! After Balusik, Rajmic and Mokry, "Inpainting in the time-frequency domain
//! with a phase-aware prior" (2026, U-PHAIN-TF), which listeners preferred to
//! the autoregressive method (Janssen-TF), to a deep prior and to the plain
//! sparse one. The cells of the region are unknown, the others are kept, and
//! the sound answered is the one whose spectrum changes least from a column
//! to the next once each cell's phase is turned back by its own instantaneous
//! frequency: a partial that crosses the region is continued at its pitch and
//! in phase with both its sides. The instantaneous frequency is measured
//! again from each solution.
//!
//! **A region over every frequency is a stretch of time**, and what is
//! unknown in it is its samples: the same sparse prior over the gap in time it
//! was first written for (Tanaka, Yatabe and Oikawa, "PHAIN: Audio inpainting
//! via phase-aware optimization with instantaneous frequency", 2024). The
//! samples on both sides are held to, to the bit. By its cells the windows
//! centered just outside would be believed, and they hold half of the click
//! or of the silence that is to be filled.
//!
//! What is sparse has no noise in it, so a fill alone leaves a hole in a
//! breath or in a room's tone. The energy the background has and the fill
//! lacks is added as noise shaped by it, cell by cell.

use serde::{Deserialize, Serialize};

use crate::dsp::fft::{self, FftScratch, irfft_with, rfft_with};
use crate::dsp::window::Window;
use crate::math::rng::WhiteNoise;
use crate::platform::CALLED_OFF;

/// How many columns a window covers: the hop is a quarter of it.
const OVERLAP: usize = 4;
/// The transform sizes an edit takes, those a picture is analyzed with.
pub const SIZES: std::ops::RangeInclusive<usize> = 256..=16384;
/// The transform size an edit uses when none is asked for.
pub const DEFAULT_SIZE: usize = 2048;
/// The most columns a fill takes: past it, what is between the two sides is
/// no longer something they say.
pub const FILL_COLUMNS: usize = 512;

/// **A free-hand region, one bit per cell**, row-major with the low bit
/// first.
///
/// A mask and not a polygon: every operation that reads a region asks whether
/// a cell is in it rather than drawing an outline again, and a union or an
/// intersection of two needs no geometry. The grid is the region's own:
/// `cols` cells along its time, `rows` up its other axis from the low edge.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mask {
    /// Cells along the time axis.
    pub cols: u32,
    /// Cells across the other axis.
    pub rows: u32,
    /// The bits, row-major, low bit first.
    pub bits: Vec<u8>,
}

impl Mask {
    /// An empty mask of this size -- nothing selected.
    pub fn new(cols: u32, rows: u32) -> Self {
        let cells = cols as usize * rows as usize;
        Self {
            cols,
            rows,
            bits: vec![0; cells.div_ceil(8)],
        }
    }

    /// **The cells inside the closed line through `points`**, by the even-odd
    /// rule: cell `(col, row)` is in where its center, `xs[col]` by
    /// `ys[row]`, is, in the units the points are in. `ys` need not be evenly
    /// spaced, so a line drawn over a logarithmic axis is read as drawn.
    pub fn of_line(points: &[(f64, f64)], xs: &[f64], ys: &[f64]) -> Self {
        let mut mask = Mask::new(xs.len() as u32, ys.len() as u32);
        let next = points.iter().cycle().skip(1);
        let sides: Vec<_> = points.iter().zip(next).collect();
        let mut crossed: Vec<f64> = Vec::new();
        for (row, y) in ys.iter().enumerate() {
            crossed.clear();
            crossed.extend(
                sides
                    .iter()
                    .filter(|(a, b)| (a.1 <= *y) != (b.1 <= *y))
                    .map(|(a, b)| a.0 + (y - a.1) / (b.1 - a.1) * (b.0 - a.0)),
            );
            crossed.sort_by(f64::total_cmp);
            for [from, to] in crossed.as_chunks::<2>().0 {
                let first = xs.partition_point(|x| x < from);
                let last = xs.partition_point(|x| x < to);
                for col in first..last {
                    mask.set(col as u32, row as u32, true);
                }
            }
        }
        mask
    }

    /// **The cells a brush passed over**: those whose center is within
    /// `radius` (one number an axis) of the line through `points`, and those
    /// nearest each point, so a brush thinner than a cell still paints it.
    pub fn of_stroke(points: &[(f64, f64)], radius: (f64, f64), xs: &[f64], ys: &[f64]) -> Self {
        let mut mask = Mask::new(xs.len() as u32, ys.len() as u32);
        let nearest = |at: f64, of: &[f64]| {
            let after = of.partition_point(|v| *v < at);
            match after {
                0 => 0,
                n if n == of.len() => n - 1,
                n if at - of[n - 1] < of[n] - at => n - 1,
                n => n,
            }
        };
        let (rx, ry) = (
            radius.0.max(f64::MIN_POSITIVE),
            radius.1.max(f64::MIN_POSITIVE),
        );
        if xs.is_empty() || ys.is_empty() {
            return mask;
        }
        for (i, b) in points.iter().enumerate() {
            let a = points[i.saturating_sub(1)];
            mask.set(nearest(b.0, xs) as u32, nearest(b.1, ys) as u32, true);
            let cols = xs.partition_point(|x| *x < a.0.min(b.0) - rx)
                ..xs.partition_point(|x| *x <= a.0.max(b.0) + rx);
            let rows = ys.partition_point(|y| *y < a.1.min(b.1) - ry)
                ..ys.partition_point(|y| *y <= a.1.max(b.1) + ry);
            // the distance to the segment, where the brush is a unit circle
            let along = ((b.0 - a.0) / rx, (b.1 - a.1) / ry);
            let long = along.0 * along.0 + along.1 * along.1;
            for (row, col) in rows.flat_map(|row| cols.clone().map(move |col| (row, col))) {
                let to = ((xs[col] - a.0) / rx, (ys[row] - a.1) / ry);
                let at = match long > 0.0 {
                    true => ((to.0 * along.0 + to.1 * along.1) / long).clamp(0.0, 1.0),
                    false => 0.0,
                };
                let off = (to.0 - at * along.0, to.1 - at * along.1);
                if off.0 * off.0 + off.1 * off.1 <= 1.0 {
                    mask.set(col as u32, row as u32, true);
                }
            }
        }
        mask
    }

    /// Whether this cell is in. Out of range reads as out, so a mask that
    /// arrived short or oversized answers rather than panicking.
    pub fn get(&self, col: u32, row: u32) -> bool {
        let Some(index) = self.index(col, row) else {
            return false;
        };
        self.bits
            .get(index / 8)
            .is_some_and(|byte| byte & (1 << (index % 8)) != 0)
    }

    /// Puts a cell in or out. Out of range does nothing.
    pub fn set(&mut self, col: u32, row: u32, on: bool) {
        let Some(index) = self.index(col, row) else {
            return;
        };
        let Some(byte) = self.bits.get_mut(index / 8) else {
            return;
        };
        if on {
            *byte |= 1 << (index % 8);
        } else {
            *byte &= !(1 << (index % 8));
        }
    }

    /// How many cells are in.
    pub fn count(&self) -> u64 {
        (0..self.cols)
            .flat_map(|c| (0..self.rows).map(move |r| (c, r)))
            .filter(|(c, r)| self.get(*c, *r))
            .count() as u64
    }

    /// Whether the mask selects nothing.
    pub fn is_empty(&self) -> bool {
        self.count() == 0
    }

    /// Whether the bit vector matches the declared size -- what a reader checks
    /// on something that arrived over a wire.
    pub fn is_well_formed(&self) -> bool {
        let cells = self.cols as usize * self.rows as usize;
        self.bits.len() == cells.div_ceil(8)
    }

    fn index(&self, col: u32, row: u32) -> Option<usize> {
        if col >= self.cols || row >= self.rows {
            return None;
        }
        Some(row as usize * self.cols as usize + col as usize)
    }
}

/// **A region of a spectrum**: `frames` samples from `start`, between `low`
/// and `high` hertz, and the shape inside that box when it is not all of it.
#[derive(Debug, Clone, PartialEq)]
pub struct Region {
    pub start: usize,
    pub frames: usize,
    pub low: f64,
    pub high: f64,
    pub mask: Option<Mask>,
}

/// What is done to a region.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Edit {
    /// Its level changed by this many decibels, down or up.
    Gain(f32),
    /// What stands out of the background taken away.
    Erase,
    /// Its contents replaced by what surrounds them.
    Fill,
    /// It alone, the rest of the sound taken away: what taking the region
    /// down as far as one is taken takes out of the sound.
    Isolate,
}

/// **Who follows an edit as it is made**: told how far it is, from 0 to 1,
/// and answering whether to go on.
pub type Watch<'a> = dyn FnMut(f64) -> bool + 'a;

/// **Edits `region` of the mono sound `samples`**, at `rate`, over an
/// analysis of `size` samples a window: [`SIZES`], a power of two. What is
/// further than a window from the region is left as it was, to the bit; of a
/// region isolated, silent.
pub fn edit(
    samples: &mut [f32],
    rate: f64,
    region: &Region,
    edit: Edit,
    size: usize,
) -> Result<(), String> {
    edit_while(samples, rate, region, edit, size, &mut |_| true)
}

/// [`edit`], **while `watch` says to go on**: one of minutes of sound takes a
/// minute. Let go, it answers [`CALLED_OFF`] and `samples` is as it was.
pub fn edit_while(
    samples: &mut [f32],
    rate: f64,
    region: &Region,
    edit: Edit,
    size: usize,
    watch: &mut Watch,
) -> Result<(), String> {
    if !SIZES.contains(&size) || !fft::supports(size) {
        let (least, most) = (SIZES.start(), SIZES.end());
        return Err(format!(
            "a window of {size} samples: a power of two from {least} to {most}"
        ));
    }
    let cells = Cells::of(region, samples.len(), rate, size)?;
    let mut gabor = Gabor::new(size, watch);
    let change = match edit {
        Edit::Gain(0.0) => return Ok(()),
        Edit::Gain(db) => {
            let gain = 10f64.powf(f64::from(db) / 20.0);
            level(&mut gabor, samples, &cells, &Aim::Gain(gain))
        }
        Edit::Erase => {
            let background = Background::of(&mut gabor, samples, &cells);
            level(&mut gabor, samples, &cells, &Aim::Background(&background))
        }
        Edit::Fill => {
            let every = cells.inside.is_empty() && cells.low == 0 && cells.high == size / 2;
            let end = region.start.saturating_add(region.frames);
            let gap = every.then(|| region.start..end.min(samples.len()));
            let (from, change) = fill(&mut gabor, samples, &cells, gap)?;
            gabor.ended()?;
            add(samples, from, &change);
            return Ok(());
        }
        Edit::Isolate => {
            let least = 10f64.powf(-LEAST_DB / 20.0);
            let mut taken = level(&mut gabor, samples, &cells, &Aim::Gain(least));
            taken.iter_mut().for_each(|t| *t = -*t);
            taken
        }
    };
    gabor.ended()?;
    if edit == Edit::Isolate {
        samples.fill(0.0);
    }
    add(samples, cells.origin(), &change);
    Ok(())
}

/// Adds `change`, whose first sample is the one at `from`.
fn add(samples: &mut [f32], from: i64, change: &[f32]) {
    for (at, change) in (from..).zip(change) {
        if let Some(sample) = usize::try_from(at).ok().and_then(|at| samples.get_mut(at)) {
            *sample += change;
        }
    }
}

/// The cells of a region over the analysis: which bins of each of its
/// columns, whose centers are at whole hops from the sound's start.
struct Cells {
    size: usize,
    /// The first column, and how many.
    first: i64,
    cols: usize,
    /// The bins of its box, `low..=high`.
    low: usize,
    high: usize,
    /// Which of them are in, `high - low + 1` a column; empty when all are.
    inside: Vec<bool>,
}

impl Cells {
    fn of(region: &Region, len: usize, rate: f64, size: usize) -> Result<Cells, String> {
        let end = region.start.saturating_add(region.frames).min(len);
        if region.start >= end {
            return Err("the region holds no samples".into());
        }
        if !(region.high >= region.low && region.low.is_finite() && region.high.is_finite()) {
            return Err(format!("no band from {} to {} Hz", region.low, region.high));
        }
        let hop = size / OVERLAP;
        let (start, frames) = (region.start as f64, (end - region.start) as f64);
        // the columns centered in the region, or the one nearest to its middle
        let mut first = (region.start.div_ceil(hop)) as i64;
        let mut last = ((end - 1) / hop) as i64;
        if last < first {
            first = ((start + frames / 2.0) / hop as f64).round() as i64;
            last = first;
        }
        let bin = rate / size as f64;
        let top = size / 2;
        let mut low = (region.low / bin).ceil().max(0.0) as usize;
        let mut high = (region.high / bin).floor().max(0.0) as usize;
        if high < low {
            low = ((region.low + region.high) / 2.0 / bin).round() as usize;
            high = low;
        }
        if low > top {
            return Err(format!("the region is above {} Hz", rate / 2.0));
        }
        let high = high.min(top);
        let cols = (last - first + 1) as usize;
        let mut inside = Vec::new();
        if let Some(mask) = &region.mask {
            if !mask.is_well_formed() || mask.cols == 0 || mask.rows == 0 {
                return Err("the region's mask is not as large as it says".into());
            }
            let band = (region.high - region.low).max(f64::MIN_POSITIVE);
            let of = |fraction: f64, n: u32| {
                ((fraction * f64::from(n)).floor().max(0.0) as u32).min(n - 1)
            };
            for col in 0..cols {
                let at = ((first + col as i64) * hop as i64) as f64;
                let c = of((at - start) / frames, mask.cols);
                for b in low..=high {
                    let r = of((b as f64 * bin - region.low) / band, mask.rows);
                    inside.push(mask.get(c, r));
                }
            }
            if !inside.contains(&true) {
                return Err("the region holds no cell of the analysis".into());
            }
        }
        Ok(Cells {
            size,
            first,
            cols,
            low,
            high,
            inside,
        })
    }

    fn hop(&self) -> usize {
        self.size / OVERLAP
    }

    /// Where in the sound the first column's window starts, before its start
    /// for a region at its very beginning.
    fn origin(&self) -> i64 {
        self.at(self.first)
    }

    /// Where the window of a column of the sound starts.
    fn at(&self, col: i64) -> i64 {
        col * self.hop() as i64 - self.size as i64 / 2
    }

    /// How many samples the windows of `cols` columns cover.
    fn covered(&self, cols: usize) -> usize {
        (cols - 1) * self.hop() + self.size
    }

    /// Whether bin `bin` of the region's column `col` is in it.
    fn holds(&self, col: usize, bin: usize) -> bool {
        let width = self.high - self.low + 1;
        (self.low..=self.high).contains(&bin)
            && (self.inside.is_empty() || self.inside[col * width + bin - self.low])
    }

    /// Clears what is outside the region in the spectrum of its column `col`.
    fn keep(&self, col: usize, frame: &mut [f32]) {
        let half = self.size / 2;
        for bin in 0..=half {
            if !self.holds(col, bin) {
                match bin {
                    0 => frame[0] = 0.0,
                    b if b == half => frame[1] = 0.0,
                    b => frame[2 * b..2 * b + 2].fill(0.0),
                }
            }
        }
    }

    /// Every column whose window reads some of the region, all of it in.
    fn touched(&self) -> Cells {
        Cells {
            first: self.first - OVERLAP as i64 / 2,
            cols: self.cols + OVERLAP,
            inside: Vec::new(),
            ..*self
        }
    }

    /// The same region, its columns `from..from + cols` alone.
    fn part(&self, from: usize, cols: usize) -> Cells {
        let width = self.high - self.low + 1;
        Cells {
            first: self.first + from as i64,
            cols,
            inside: match self.inside.is_empty() {
                true => Vec::new(),
                false => self.inside[from * width..(from + cols) * width].to_vec(),
            },
            ..*self
        }
    }
}

/// **The STFT and its adjoint**, scaled so that one undoes the other and the
/// energy of a sound is its spectrum's (a Parseval frame). A spectrum is the
/// packed half [`rfft_with`] answers.
struct Gabor<'a> {
    /// Who follows the edit, and whether it goes on: let go, nothing more is
    /// transformed.
    watch: &'a mut Watch<'a>,
    live: bool,
    /// The part of the edit being made, and how far it is, both of the whole.
    part: (f64, f64),
    reached: f64,
    /// The spectra taken since the edit began.
    taken: u32,
    size: usize,
    analysis: Vec<f32>,
    synthesis: Vec<f32>,
    scratch: FftScratch,
    time: Vec<f32>,
}

/// How many spectra are taken between two looks at whether to go on.
const LOOKED: u32 = 64;

impl<'a> Gabor<'a> {
    fn new(size: usize, watch: &'a mut Watch<'a>) -> Gabor<'a> {
        let mut window = vec![0.0f32; size];
        Window::Hann.fill(&mut window);
        // four squared Hann windows a quarter apart sum to 3/2
        let unit = (1.5 * size as f32).sqrt();
        Gabor {
            watch,
            live: true,
            part: (0.0, 1.0),
            reached: 0.0,
            taken: 0,
            size,
            analysis: window.iter().map(|w| w / unit).collect(),
            synthesis: window.iter().map(|w| w / unit * size as f32).collect(),
            scratch: FftScratch::new(size),
            time: vec![0.0; size],
        }
    }

    /// What follows is the edit from `from` to `to`, of the whole.
    fn part(&mut self, from: f64, to: f64) {
        self.part = (from, to);
        self.at(0.0);
    }

    /// The part being made is this far, from 0 to 1.
    fn at(&mut self, within: f64) {
        let (from, to) = self.part;
        let at = from + (to - from) * within.clamp(0.0, 1.0);
        self.reached = self.reached.max(at);
        self.look();
    }

    /// Tells how far the edit is and reads whether it goes on.
    fn look(&mut self) {
        self.live = self.live && (self.watch)(self.reached);
    }

    /// Whether the edit was let run to its end.
    fn ended(&self) -> Result<(), String> {
        match self.live {
            true => Ok(()),
            false => Err(CALLED_OFF.into()),
        }
    }

    /// The spectrum of the window of `sound` that starts at `at`.
    fn analyse(&mut self, sound: &[f32], at: i64, frame: &mut [f32]) {
        self.taken = self.taken.wrapping_add(1);
        if self.taken.is_multiple_of(LOOKED) {
            self.look();
        }
        if !self.live {
            return;
        }
        self.read(sound, at);
        for (t, w) in self.time.iter_mut().zip(&self.analysis) {
            *t *= w;
        }
        rfft_with(&self.time, frame, &mut self.scratch);
    }

    /// The window's samples, silence where the sound has none.
    fn read(&mut self, sound: &[f32], at: i64) {
        match usize::try_from(at) {
            Ok(at) if at + self.size <= sound.len() => {
                self.time.copy_from_slice(&sound[at..at + self.size]);
            }
            _ => {
                for (at, t) in (at..).zip(&mut self.time) {
                    let sample = usize::try_from(at).ok().and_then(|at| sound.get(at));
                    *t = sample.copied().unwrap_or(0.0);
                }
            }
        }
    }

    /// Adds the sound of the spectrum `frame` at `at` of `sound`.
    fn synthesize(&mut self, frame: &[f32], sound: &mut [f32], at: usize) {
        if !self.live {
            return;
        }
        irfft_with(frame, &mut self.time, &mut self.scratch);
        for ((s, t), w) in sound[at..].iter_mut().zip(&self.time).zip(&self.synthesis) {
            *s += t * w;
        }
    }
}

/// The energy of a packed half-spectrum, as that of the whole.
fn energy(frame: &[f32]) -> f64 {
    let ends: f64 = frame[..2].iter().map(|v| f64::from(*v).powi(2)).sum();
    let bins: f64 = frame[2..].iter().map(|v| f64::from(*v).powi(2)).sum();
    ends + 2.0 * bins
}

fn dot(a: &[f32], b: &[f32]) -> f64 {
    a.iter()
        .zip(b)
        .map(|(a, b)| f64::from(*a) * f64::from(*b))
        .sum()
}

/// `out` is `sound` projected on the cells, both over the samples the region
/// covers.
fn project(gabor: &mut Gabor, cells: &Cells, sound: &[f32], out: &mut [f32]) {
    let mut frame = vec![0.0; cells.size];
    out.fill(0.0);
    for col in 0..cells.cols {
        let at = col * cells.hop();
        gabor.analyse(sound, at as i64, &mut frame);
        cells.keep(col, &mut frame);
        gabor.synthesize(&frame, out, at);
    }
}

/// The most columns the weight is found over: it says how much of the region
/// is to go, which a part of it says as well as the whole.
const TUNED: usize = 192;
/// The weights tried.
const WEIGHTS: (f64, f64) = (1e-2, 1e3);
/// How far down a region is ever taken, in decibels.
pub const LEAST_DB: f64 = 60.0;
/// The steps a change is solved in at most, and what is left of its error
/// when it is said to be solved.
const SOLVED: (usize, f64) = (32, 1e-5);

/// What a change of level brings the cells of a region to.
enum Aim<'a> {
    /// Themselves, times this.
    Gain(f64),
    /// What of them is the background's.
    Background(&'a Background),
}

/// How far over its background a cell is before anything of it is taken for
/// an event's, as an energy: a noise's own cells are over it by as much.
const STANDS_OUT: f64 = 2.0;
/// How many columns and bins on each side of a cell say what energy it has.
const SMOOTHED: (i64, usize) = (2, 1);
/// How near its targets a region is brought: the energy it may be off by,
/// over its background's and, where that is silence, over what it held.
const NEARED: (f64, f64) = (0.05, 1e-7);

/// **What an erasure adds to each cell** to leave the background there, a
/// column at a time: the part of the event taken out and the noise put in.
struct Taken<'a> {
    background: &'a Background,
    noise: Vec<f32>,
    hiss: Vec<f32>,
    /// The bins of the last columns read, by their number.
    powers: std::collections::VecDeque<(i64, Vec<f64>)>,
}

impl<'a> Taken<'a> {
    fn new(background: &'a Background, sound: &[f32], cells: &Cells) -> Taken<'a> {
        Taken {
            background,
            noise: noise_over(sound, cells),
            hiss: vec![0.0; cells.size],
            powers: std::collections::VecDeque::new(),
        }
    }

    /// The change of the region's column `col`, in the place of its spectrum.
    fn change(
        &mut self,
        gabor: &mut Gabor,
        sound: &[f32],
        cells: &Cells,
        col: usize,
        frame: &mut [f32],
    ) {
        let half = cells.size / 2;
        let at = cells.first + col as i64;
        let near = at - SMOOTHED.0..=at + SMOOTHED.0;
        while self
            .powers
            .front()
            .is_some_and(|(c, _)| *c < at - SMOOTHED.0)
        {
            self.powers.pop_front();
        }
        for c in near {
            if self.powers.back().is_none_or(|(last, _)| *last < c) {
                gabor.analyse(sound, cells.at(c), &mut self.hiss);
                let powers = (0..=half).map(|b| power(&self.hiss, b)).collect();
                self.powers.push_back((c, powers));
            }
        }
        gabor.analyse(&self.noise, (col * cells.hop()) as i64, &mut self.hiss);
        for bin in cells.low..=cells.high {
            let bins = bin.saturating_sub(SMOOTHED.1)..=(bin + SMOOTHED.1).min(half);
            let of = self.powers.iter().flat_map(|(_, p)| &p[bins.clone()]);
            let seen = of.sum::<f64>() / (self.powers.len() * bins.count()) as f64;
            let floor = self.background.0[bin - cells.low];
            let kept = match seen > STANDS_OUT * floor {
                true => STANDS_OUT * floor / seen,
                false => 1.0,
            };
            let put = (floor * (1.0 - kept) / WHITE).sqrt() as f32;
            let away = kept as f32 - 1.0;
            let values = match bin {
                0 => 0..1,
                b if b == half => 1..2,
                b => 2 * b..2 * b + 2,
            };
            for (v, n) in frame[values.clone()].iter_mut().zip(&self.hiss[values]) {
                *v = away * *v + put * n;
            }
        }
    }
}

/// The energy a cell has of a white noise between -1 and 1.
const WHITE: f64 = 1.0 / 3.0 / OVERLAP as f64;

/// **A white noise over the samples a region's windows cover**, the same each
/// time for the same sound and another for another, so the channels of a take
/// are given a noise each.
fn noise_over(sound: &[f32], cells: &Cells) -> Vec<f32> {
    let covered = cells.covered(cells.cols);
    let from = cells.origin().max(0) as usize;
    let of = sound.iter().skip(from).take(covered);
    let seed = of.fold(cells.first as u64, |seed, v| {
        (seed.rotate_left(5) ^ u64::from(v.to_bits())).wrapping_mul(0x517c_c1b7_2722_0a95)
    });
    let mut noise = vec![0.0f32; covered];
    WhiteNoise::from_seed(seed).fill(&mut noise);
    noise
}

/// **The change that brings a region's cells to what `aim` says**, over the
/// samples its windows cover.
fn level(gabor: &mut Gabor, sound: &[f32], cells: &Cells, aim: &Aim) -> Vec<f32> {
    // the part with the most of what is to change says the weight
    let mut weight = None;
    if cells.cols > TUNED {
        let mut frame = vec![0.0; cells.size];
        let held: Vec<f64> = (0..cells.cols)
            .map(|col| {
                gabor.analyse(sound, cells.at(cells.first + col as i64), &mut frame);
                cells.keep(col, &mut frame);
                energy(&frame)
            })
            .collect();
        let mut sum: f64 = held[..TUNED].iter().sum();
        let (mut best, mut from) = (sum, 0);
        for col in TUNED..cells.cols {
            sum += held[col] - held[col - TUNED];
            if sum > best {
                (best, from) = (sum, col + 1 - TUNED);
            }
        }
        let part = cells.part(from, TUNED);
        gabor.part(0.05, 0.15);
        weight = Some(Level::new(gabor, sound, &part, aim).tuned(gabor).0);
    }
    let level = Level::new(gabor, sound, cells, aim);
    match weight {
        Some(weight) => {
            gabor.part(0.2, 1.0);
            level.solved(gabor, weight)
        }
        None => level.tuned(gabor).1,
    }
}

/// A change of level being solved.
struct Level<'a> {
    cells: &'a Cells,
    /// The sound of the change asked of the region's cells, over the samples
    /// it covers: what multiplying them alone would add.
    pushed: Vec<f32>,
    /// The energy the region has.
    held: f64,
    /// The energy of the change asked.
    asked: f64,
    /// What says that a weight is enough.
    enough: Enough,
}

/// What a region is at when its weight is enough.
enum Enough {
    /// The level this gain leaves.
    Level(f64),
    /// Its targets, off by this energy.
    Near(f64),
}

impl Level<'_> {
    fn new<'a>(gabor: &mut Gabor, sound: &[f32], cells: &'a Cells, aim: &Aim) -> Level<'a> {
        let mut pushed = vec![0.0; cells.covered(cells.cols)];
        let (mut held, mut asked) = (0.0, 0.0);
        let mut taken = match aim {
            Aim::Gain(_) => None,
            Aim::Background(background) => Some(Taken::new(background, sound, cells)),
        };
        let mut frame = vec![0.0; cells.size];
        for col in 0..cells.cols {
            gabor.analyse(sound, cells.at(cells.first + col as i64), &mut frame);
            cells.keep(col, &mut frame);
            held += energy(&frame);
            match (aim, &mut taken) {
                (_, Some(taken)) => {
                    taken.change(gabor, sound, cells, col, &mut frame);
                    cells.keep(col, &mut frame);
                }
                (Aim::Gain(gain), None) => {
                    let by = (gain - 1.0) as f32;
                    frame.iter_mut().for_each(|v| *v *= by);
                }
                (Aim::Background(_), None) => unreachable!("made with it"),
            }
            asked += energy(&frame);
            gabor.synthesize(&frame, &mut pushed, col * cells.hop());
        }
        Level {
            cells,
            pushed,
            held,
            asked,
            enough: match aim {
                Aim::Gain(gain) => Enough::Level(*gain),
                Aim::Background(floor) => {
                    Enough::Near((NEARED.0 * floor.total(cells)).max(NEARED.1 * held))
                }
            },
        }
    }

    /// **The weight that is enough, and its change.**
    ///
    /// One basis serves every weight: the sounds that projecting the region's
    /// own again and again gives (Lanczos), in which the projection is a
    /// matrix of three diagonals. Trying a weight is then solving a small
    /// system, and only the basis transforms anything.
    fn tuned(&self, gabor: &mut Gabor) -> (f64, Vec<f32>) {
        let mut change = vec![0.0; self.pushed.len()];
        let size = dot(&self.pushed, &self.pushed).sqrt();
        if self.held <= 0.0 || size <= 0.0 {
            return (1.0, change);
        }
        // past a point nothing more of the region is heard to go, and what is
        // beside it is made to give way for it
        let least = self.held * 10f64.powf(-LEAST_DB / 10.0);
        let basis = Basis::of(gabor, self.cells, &self.pushed, size);
        // how far the region's cells are from what was asked of them, which
        // the ones of no sound keep some of at any weight
        let off = |u: &[f64]| self.asked - 2.0 * size * u[0] + basis.energy(u);
        let (mut low, mut high) = (WEIGHTS.0.ln(), WEIGHTS.1.ln());
        let nearest = match self.enough {
            Enough::Near(_) => off(&basis.solved(WEIGHTS.1, size)),
            Enough::Level(_) => 0.0,
        };
        for _ in 0..40 {
            let at = (low + high) / 2.0;
            let u = basis.solved(at.exp(), size);
            // what is left falls as the weight grows on a region made
            // quieter, and rises on one made louder
            let short = match self.enough {
                Enough::Level(gain) => {
                    let left = self.held + 2.0 * size * u[0] / (gain - 1.0) + basis.energy(&u);
                    match gain < 1.0 {
                        true => left > (gain * gain * self.held).max(least),
                        false => left < gain * gain * self.held,
                    }
                }
                Enough::Near(by) => off(&u) > nearest + by,
            };
            match short {
                true => low = at,
                false => high = at,
            }
        }
        let weight = ((low + high) / 2.0).exp();
        for (u, sound) in basis.solved(weight, size).iter().zip(&basis.sounds) {
            for (c, s) in change.iter_mut().zip(sound) {
                *c += (u * f64::from(*s)) as f32;
            }
        }
        (weight, change)
    }

    /// **The change at `weight`**, by conjugate gradient: what a region too
    /// long to keep a basis of is solved by.
    fn solved(&self, gabor: &mut Gabor, weight: f64) -> Vec<f32> {
        let n = self.pushed.len();
        let mut change = vec![0.0f32; n];
        let mut residual: Vec<f32> = self.pushed.iter().map(|p| weight as f32 * p).collect();
        let mut step = residual.clone();
        let mut left = dot(&residual, &residual);
        let first = left;
        let small = left * SOLVED.1 * SOLVED.1;
        let mut of_step = vec![0.0f32; n];
        for _ in 0..2 * SOLVED.0 {
            if left <= small || !gabor.live {
                break;
            }
            // what is left falls by about as many times at each step
            gabor.at((left / first).ln() / (small / first).ln());
            project(gabor, self.cells, &step, &mut of_step);
            for (p, s) in of_step.iter_mut().zip(&step) {
                *p = s + (weight - 1.0) as f32 * *p;
            }
            let far = (left / dot(&step, &of_step)) as f32;
            for i in 0..n {
                change[i] += far * step[i];
                residual[i] -= far * of_step[i];
            }
            let now = dot(&residual, &residual);
            let turn = (now / left) as f32;
            left = now;
            for (s, r) in step.iter_mut().zip(&residual) {
                *s = r + turn * *s;
            }
        }
        change
    }
}

/// **The sounds a change of level is a sum of**: orthogonal, of unit energy,
/// the first the region's own, and the projection on the region between them,
/// which is its diagonal and the one beside it.
struct Basis {
    sounds: Vec<Vec<f32>>,
    diagonal: Vec<f64>,
    beside: Vec<f64>,
}

impl Basis {
    fn of(gabor: &mut Gabor, cells: &Cells, first: &[f32], size: f64) -> Basis {
        let scaled = |sound: &[f32], by: f64| -> Vec<f32> {
            sound.iter().map(|v| (f64::from(*v) / by) as f32).collect()
        };
        let mut basis = Basis {
            sounds: vec![scaled(first, size)],
            diagonal: Vec::new(),
            beside: Vec::new(),
        };
        let mut next = vec![0.0f32; first.len()];
        loop {
            gabor.at(basis.sounds.len() as f64 / SOLVED.0 as f64);
            let last = &basis.sounds[basis.sounds.len() - 1];
            project(gabor, cells, last, &mut next);
            basis.diagonal.push(dot(last, &next));
            // taken out of what the ones before hold, all of them, since the
            // rounding lets the older ones back in
            for sound in basis.sounds.iter().rev() {
                let held = dot(sound, &next) as f32;
                for (n, s) in next.iter_mut().zip(sound) {
                    *n -= held * s;
                }
            }
            let left = dot(&next, &next).sqrt();
            if left < SOLVED.1 || !gabor.live || basis.sounds.len() == SOLVED.0 {
                return basis;
            }
            basis.beside.push(left);
            basis.sounds.push(scaled(&next, left));
        }
    }

    /// The change at `weight` in this basis: the tridiagonal system
    /// `(I + (weight - 1) P) u = weight * push * e1`.
    fn solved(&self, weight: f64, push: f64) -> Vec<f64> {
        let n = self.diagonal.len();
        let more = weight - 1.0;
        let mut upper = vec![0.0; n];
        let mut out = vec![0.0; n];
        let mut pivot = 1.0 + more * self.diagonal[0];
        out[0] = weight * push / pivot;
        for i in 1..n {
            let beside = more * self.beside[i - 1];
            upper[i - 1] = beside / pivot;
            pivot = 1.0 + more * self.diagonal[i] - beside * upper[i - 1];
            out[i] = -beside * out[i - 1] / pivot;
        }
        for i in (1..n).rev() {
            out[i - 1] -= upper[i - 1] * out[i];
        }
        out
    }

    /// The energy a change has in the region.
    fn energy(&self, u: &[f64]) -> f64 {
        let own = u.iter().zip(&self.diagonal).map(|(u, d)| u * u * d);
        let beside = self.beside.iter().zip(u.iter().zip(&u[1..]));
        own.sum::<f64>() + beside.map(|(b, (u, v))| 2.0 * b * u * v).sum::<f64>()
    }
}

/// How many columns and bins around a region say what its background is.
const AROUND: (usize, usize) = (12, 24);
/// How many bins past the region's edge its own partials reach, which is no
/// background.
const SKIRT: usize = 4;

/// **The background of a region**, as the energy a cell of each of its bins
/// has: the lesser of what the bin has before and after the region and of what
/// the bins beside its band have during it. The first says it for an event
/// and the second for a partial that goes on past the region.
///
/// **What is beside the band is believed as far as there is a beside**: whole
/// while there is as much of the spectrum outside the band as in it, less and
/// less down to a quarter of that, and past it not at all. A region over most
/// of the spectrum is then erased as one over all of it, which has nothing
/// beside: read there, the hiss over the box took the held notes in it down
/// to a hiss.
struct Background(Vec<f64>);

impl Background {
    fn of(gabor: &mut Gabor, sound: &[f32], cells: &Cells) -> Background {
        let half = cells.size / 2;
        let mut frame = vec![0.0; cells.size];
        let mut column = |col: i64| {
            let at = cells.at(col);
            let kept = at >= 0 && at as usize + cells.size <= sound.len();
            kept.then(|| {
                gabor.analyse(sound, at, &mut frame);
                (0..=half).map(|b| power(&frame, b)).collect::<Vec<f64>>()
            })
        };
        let last = cells.first + cells.cols as i64 - 1;
        let away = OVERLAP as i64..OVERLAP as i64 + AROUND.0 as i64;
        let around: Vec<Vec<f64>> = away
            .flat_map(|n| [cells.first - n, last + n])
            .filter_map(&mut column)
            .collect();
        let every = cells.cols.div_ceil(64).max(1);
        let during: Vec<Vec<f64>> = (cells.first..=last)
            .step_by(every)
            .filter_map(&mut column)
            .collect();
        let beside = |bins: std::ops::Range<usize>| {
            let values = during.iter().flat_map(|c| c[bins.clone()].iter().copied());
            median(values.collect())
        };
        let below = cells.low.saturating_sub(SKIRT);
        let above = (cells.high + 1 + SKIRT).min(half);
        let below = beside(below.saturating_sub(AROUND.1)..below);
        let above = beside(above..(above + AROUND.1).min(half));
        let width = (cells.high - cells.low).max(1) as f64;
        let outside = (cells.low + half - cells.high) as f64;
        let believed = ((4.0 * outside / width - 1.0) / 3.0).clamp(0.0, 1.0);
        Background(
            (cells.low..=cells.high)
                .map(|bin| {
                    let before = median(around.iter().map(|c| c[bin]).collect());
                    let along = (bin - cells.low) as f64 / width;
                    // level by level, which is a line in decibels
                    let beside = match (below, above) {
                        (Some(a), Some(b)) => {
                            Some((a + 1e-30).powf(1.0 - along) * (b + 1e-30).powf(along))
                        }
                        (a, b) => a.or(b),
                    };
                    match (before, beside) {
                        (Some(a), Some(b)) if b < a => {
                            (a + 1e-30).powf(1.0 - believed) * (b + 1e-30).powf(believed)
                        }
                        (a, b) => a.or(b).unwrap_or(0.0),
                    }
                })
                .collect(),
        )
    }

    /// What the region would hold if it held its background alone.
    fn total(&self, cells: &Cells) -> f64 {
        (0..cells.cols)
            .flat_map(|col| (cells.low..=cells.high).map(move |bin| (col, bin)))
            .filter(|(col, bin)| cells.holds(*col, *bin))
            .map(|(_, bin)| {
                let twice = if bin == 0 || bin == cells.size / 2 {
                    1.0
                } else {
                    2.0
                };
                twice * self.0[bin - cells.low]
            })
            .sum()
    }
}

/// The squared magnitude of bin `bin` of a packed half-spectrum.
fn power(frame: &[f32], bin: usize) -> f64 {
    match bin {
        0 => f64::from(frame[0]).powi(2),
        b if 2 * b == frame.len() => f64::from(frame[1]).powi(2),
        b => f64::from(frame[2 * b]).powi(2) + f64::from(frame[2 * b + 1]).powi(2),
    }
}

/// The mean energy of cells whose median is taken: that of a noise, whose
/// cells' energies fall off exponentially, is its median over `ln 2`.
fn median(mut values: Vec<f64>) -> Option<f64> {
    if values.is_empty() {
        return None;
    }
    let middle = values.len() / 2;
    let (_, value, _) = values.select_nth_unstable_by(middle, f64::total_cmp);
    Some(*value / std::f64::consts::LN_2)
}

/// The fill's iterations: how many times the instantaneous frequency is
/// measured, how many steps are made with each, and the change below which
/// another measure says nothing new.
const MEASURES: usize = 10;
const STEPS: usize = 100;
const SETTLED: f64 = 1e-3;
/// The energy, over that of its sides, past which a cell of a fill says its
/// own instantaneous frequency.
const REACHED: f64 = 0.25;
/// The primal and the two dual step sizes, and the threshold below which a
/// change from a column to the next is taken as none.
const TAU: f32 = 0.25;
const ETA: f32 = 4.0;
const SIGMA: f32 = 1.0;
const THRESHOLD: f32 = 0.3;

/// **The change that fills a region from what surrounds it**, and where its
/// first sample goes. With `gap`, the stretch of the sound the region is over
/// every frequency of, its samples are what is unknown and not its cells.
fn fill(
    gabor: &mut Gabor,
    sound: &[f32],
    cells: &Cells,
    gap: Option<std::ops::Range<usize>>,
) -> Result<(i64, Vec<f32>), String> {
    if cells.cols > FILL_COLUMNS {
        return Err(format!(
            "a fill of {} windows: {FILL_COLUMNS} at most",
            cells.cols
        ));
    }
    let centered = cells.cols;
    let wide = gap.is_some().then(|| cells.touched());
    let cells = wide.as_ref().unwrap_or(cells);
    let (size, hop) = (cells.size, cells.hop());
    // the region and a window's columns on each side of it
    let cols = cells.cols + 2 * OVERLAP;
    let origin = cells.at(cells.first - OVERLAP as i64);
    let covered = cells.covered(cols);
    let mut x: Vec<f32> = (0..covered as i64)
        .map(|i| {
            let sample = usize::try_from(origin + i)
                .ok()
                .and_then(|at| sound.get(at));
            sample.copied().unwrap_or(0.0)
        })
        .collect();
    let peak = x.iter().fold(0.0f32, |m, v| m.max(v.abs()));
    if peak <= 0.0 {
        return Ok((origin, Vec::new()));
    }
    for v in &mut x {
        *v /= peak;
    }
    let given = x.clone();
    let unknown = |i: usize| {
        let at = usize::try_from(origin + i as i64).ok();
        at.is_some_and(|at| gap.as_ref().is_some_and(|gap| gap.contains(&at)))
    };
    let inside = |col: usize, bin: usize| {
        (OVERLAP..OVERLAP + cells.cols).contains(&col) && cells.holds(col - OVERLAP, bin)
    };
    // which values of a packed column are the region's
    let half = size / 2;
    let free: Vec<Vec<bool>> = (0..cols)
        .map(|col| {
            (0..size)
                .map(|i| match i {
                    0 => inside(col, 0),
                    1 => inside(col, half),
                    i => inside(col, i / 2),
                })
                .collect()
        })
        .collect();
    let mut kept = Spectrum::of(gabor, &x, cols, hop);
    let original = kept.clone();
    for (frame, free) in kept.0.iter_mut().zip(&free) {
        for (v, free) in frame.iter_mut().zip(free) {
            if *free {
                *v = 0.0;
            }
        }
    }
    match &gap {
        Some(_) => (0..covered)
            .filter(|i| unknown(*i))
            .for_each(|i| x[i] = 0.0),
        None => x = kept.sound(gabor, covered, hop),
    }

    let mut seen = Spectrum::of(gabor, &x, cols, hop);
    let mut dual = Spectrum::silent(cols, size);
    let mut turned = Spectrum::silent(cols - 1, size);
    let mut before = x.clone();
    for measure in 0..MEASURES {
        let mut off = offsets(gabor, &x, &seen, hop);
        carry(&mut off, &seen, cells);
        let turns = turns(&off, size, hop);
        for step in 0..STEPS {
            if !gabor.live {
                return Ok((origin, Vec::new()));
            }
            gabor.at((measure * STEPS + step) as f64 / (MEASURES * STEPS) as f64);
            // the adjoint of what the phase-aware change is measured by
            let mut back = turned.unmeasured(&turns);
            if gap.is_some() {
                let pull = back.sound(gabor, covered, hop);
                for i in (0..covered).filter(|i| unknown(*i)) {
                    x[i] -= TAU * pull[i];
                }
                let now = Spectrum::of(gabor, &x, cols, hop);
                turned.measure(&now, &seen, &turns);
                seen = now;
                continue;
            }
            back.add(&dual, 1.0);
            let pull = back.sound(gabor, covered, hop);
            let ahead: Vec<f32> = x.iter().zip(&pull).map(|(x, p)| x - TAU * p).collect();
            let mut next = Spectrum::of(gabor, &ahead, cols, hop);
            // what is kept is held to, and the region is let free
            for col in 0..cols {
                let free = &free[col];
                for i in 0..size {
                    let reach = dual.0[col][i] + ETA * next.0[col][i];
                    next.0[col][i] = match free[i] {
                        true => 0.0,
                        false => reach - ETA * kept.0[col][i],
                    };
                }
            }
            let mut moved = next.clone();
            moved.add(&dual, -1.0);
            let pull_dual = moved.sound(gabor, covered, hop);
            for ((x, p), d) in x.iter_mut().zip(&pull).zip(&pull_dual) {
                *x -= TAU * (p + d);
            }
            dual = next;
            let now = Spectrum::of(gabor, &x, cols, hop);
            turned.measure(&now, &seen, &turns);
            seen = now;
        }
        let far: f64 = x
            .iter()
            .zip(&before)
            .map(|(a, b)| f64::from(a - b).powi(2))
            .sum();
        if far.sqrt() < SETTLED {
            break;
        }
        before.clone_from(&x);
    }

    // only the region's cells change, so the sound does only where they reach
    let background = Background::of(gabor, sound, cells);
    let mut out = vec![0.0; cells.covered(cells.cols)];
    let within = (cells.cols - centered) / 2..(cells.cols + centered) / 2;
    let level = missing(&seen, &background, cells, within, peak);
    // a noise analysed is a noise's spectrum, whatever it is shaped by
    let noise = noise_over(sound, cells);
    let mut hiss = vec![0.0f32; size];
    for col in 0..cells.cols {
        gabor.analyse(&noise, (col * hop) as i64, &mut hiss);
        let mut frame = seen.0[col + OVERLAP].clone();
        for (v, was) in frame.iter_mut().zip(&original.0[col + OVERLAP]) {
            *v = match gap {
                Some(_) => 0.0,
                None => (*v - was) * peak,
            };
        }
        for bin in cells.low.max(1)..=cells.high.min(half - 1) {
            let level = level[bin - cells.low];
            frame[2 * bin] += level * hiss[2 * bin];
            frame[2 * bin + 1] += level * hiss[2 * bin + 1];
        }
        cells.keep(col, &mut frame);
        gabor.synthesize(&frame, &mut out, col * hop);
    }
    let first = OVERLAP * hop;
    if gap.is_some() {
        for (i, v) in (first..).zip(&mut out) {
            *v = match unknown(i) {
                true => *v + (x[i] - given[i]) * peak,
                false => 0.0,
            };
        }
    }
    Ok((cells.origin(), out))
}

/// How many bins on each side of one say what noise it has: a partial fills
/// four, less than half of them.
const NEAR: usize = 8;

/// What the noise added to a filled region is multiplied by, for each bin of
/// its band: what brings the energy the fill has there up to the
/// background's. Its columns `within` say what the fill has.
fn missing(
    filled: &Spectrum,
    background: &Background,
    cells: &Cells,
    within: std::ops::Range<usize>,
    peak: f32,
) -> Vec<f32> {
    (cells.low..=cells.high)
        .map(|bin| {
            let of = within.clone().filter(|col| cells.holds(*col, bin));
            let of: Vec<f64> = of.map(|col| power(&filled.0[col + OVERLAP], bin)).collect();
            if of.is_empty() {
                return 0.0;
            }
            let held = of.iter().sum::<f64>() / of.len() as f64 * f64::from(peak).powi(2);
            // a partial stands out of the bins beside it, and is no noise
            let at = bin - cells.low;
            let beside = at.saturating_sub(NEAR)..(at + NEAR + 1).min(background.0.len());
            let mut beside = background.0[beside].to_vec();
            let middle = beside.len() / 2;
            let (_, floor, _) = beside.select_nth_unstable_by(middle, f64::total_cmp);
            let short = *floor - held;
            (short.max(0.0) / WHITE).sqrt() as f32
        })
        .collect()
}

/// A spectrum: packed columns.
#[derive(Clone)]
struct Spectrum(Vec<Vec<f32>>);

impl Spectrum {
    fn silent(cols: usize, size: usize) -> Spectrum {
        Spectrum(vec![vec![0.0; size]; cols])
    }

    /// The first `cols` columns of `sound`, whose first starts with it.
    fn of(gabor: &mut Gabor, sound: &[f32], cols: usize, hop: usize) -> Spectrum {
        let mut out = Spectrum::silent(cols, gabor.size);
        for (col, frame) in out.0.iter_mut().enumerate() {
            gabor.analyse(sound, (col * hop) as i64, frame);
        }
        out
    }

    /// The adjoint of [`Self::of`]: the sound of `len` samples it sums to.
    fn sound(&self, gabor: &mut Gabor, len: usize, hop: usize) -> Vec<f32> {
        let mut out = vec![0.0; len];
        for (col, frame) in self.0.iter().enumerate() {
            gabor.synthesize(frame, &mut out, col * hop);
        }
        out
    }

    fn add(&mut self, other: &Spectrum, scale: f32) {
        for (a, b) in self.0.iter_mut().zip(&other.0) {
            for (a, b) in a.iter_mut().zip(b) {
                *a += scale * b;
            }
        }
    }

    /// **One step of what the phase-aware change is measured by**: the
    /// change from each column to the next of twice `now` less `was`, their
    /// phases turned back, added to it and held under the threshold.
    fn measure(&mut self, now: &Spectrum, was: &Spectrum, turns: &Spectrum) {
        for (col, held) in self.0.iter_mut().enumerate() {
            let ahead = |col: usize, bin: usize| {
                let (now, was, turn) = (&now.0[col], &was.0[col], &turns.0[col]);
                let (re, im) = (2 * bin, 2 * bin + 1);
                let (a, b) = (2.0 * now[re] - was[re], 2.0 * now[im] - was[im]);
                // times the conjugate of the turn
                (a * turn[re] + b * turn[im], b * turn[re] - a * turn[im])
            };
            for (i, v) in held[..2].iter_mut().enumerate() {
                let at = |c: usize| 2.0 * now.0[c][i] - was.0[c][i];
                *v = (*v + SIGMA * (at(col) - at(col + 1))).clamp(-THRESHOLD, THRESHOLD);
            }
            for bin in 1..held.len() / 2 {
                let (a, b) = (ahead(col, bin), ahead(col + 1, bin));
                let re = held[2 * bin] + SIGMA * (a.0 - b.0);
                let im = held[2 * bin + 1] + SIGMA * (a.1 - b.1);
                // what is left of a value once its part past the threshold
                // is taken from it
                let over = (re * re + im * im).sqrt();
                let keep = if over > THRESHOLD {
                    THRESHOLD / over
                } else {
                    1.0
                };
                (held[2 * bin], held[2 * bin + 1]) = (re * keep, im * keep);
            }
        }
    }

    /// The adjoint of what [`Self::measure`] applies, over one column more.
    fn unmeasured(&self, turns: &Spectrum) -> Spectrum {
        let (cols, size) = (turns.0.len(), turns.0[0].len());
        let mut out = Spectrum::silent(cols, size);
        for (col, frame) in out.0.iter_mut().enumerate() {
            let here = |i: usize| self.0.get(col).map_or(0.0, |c| c[i]);
            let last = |i: usize| match col.checked_sub(1) {
                Some(last) => self.0[last][i],
                None => 0.0,
            };
            for (i, value) in frame.iter_mut().take(2).enumerate() {
                *value = here(i) - last(i);
            }
            let turn = &turns.0[col];
            for bin in 1..size / 2 {
                let (re, im) = (2 * bin, 2 * bin + 1);
                let (a, b) = (here(re) - last(re), here(im) - last(im));
                frame[re] = a * turn[re] - b * turn[im];
                frame[im] = b * turn[re] + a * turn[im];
            }
        }
        out
    }
}

/// **How far each cell's instantaneous frequency is from its bin's**, in
/// radians a sample, a column at a time: measured from `sound`, whose
/// spectrum is `seen`, with the derivative of the window.
fn offsets(gabor: &mut Gabor, sound: &[f32], seen: &Spectrum, hop: usize) -> Vec<Vec<f64>> {
    let size = gabor.size;
    let step = std::f64::consts::TAU / size as f64;
    let unit = (1.5 * size as f64).sqrt();
    let slope: Vec<f32> = (0..size)
        .map(|i| ((step * i as f64).sin() * step / 2.0 / unit) as f32)
        .collect();
    let window = std::mem::replace(&mut gabor.analysis, slope);
    let sloped = Spectrum::of(gabor, sound, seen.0.len(), hop);
    gabor.analysis = window;
    let bins = 1..size / 2;
    let every = seen
        .0
        .iter()
        .flat_map(|c| bins.clone().map(|b| power(c, b)));
    let least = 1e-10 * every.fold(0.0f64, f64::max) + f64::MIN_POSITIVE;
    let column = |(cell, slope): (&Vec<f32>, &Vec<f32>)| {
        let mut out = vec![0.0; size / 2];
        for bin in bins.clone() {
            let crossed = f64::from(slope[2 * bin + 1]) * f64::from(cell[2 * bin])
                - f64::from(slope[2 * bin]) * f64::from(cell[2 * bin + 1]);
            out[bin] = -crossed / (power(cell, bin) + least);
        }
        out
    };
    seen.0.iter().zip(&sloped.0).map(column).collect()
}

/// **The offsets of the cells the fill has not reached**, taken from the
/// nearest columns on their two sides, in a line from one to the other: a cell
/// with a fraction of the energy its sides have says nothing of its own yet,
/// and what it would say holds the fill back.
fn carry(offsets: &mut [Vec<f64>], seen: &Spectrum, cells: &Cells) {
    for bin in cells.low.max(1)..=cells.high.min(cells.size / 2 - 1) {
        let mut col = 0;
        while col < cells.cols {
            if !cells.holds(col, bin) {
                col += 1;
                continue;
            }
            let run = (col..cells.cols).take_while(|c| cells.holds(*c, bin));
            let run = run.count();
            let (from, to) = (col + OVERLAP - 1, col + OVERLAP + run);
            let (a, b) = (offsets[from][bin], offsets[to][bin]);
            let least = power(&seen.0[from], bin).min(power(&seen.0[to], bin)) * REACHED;
            for at in from + 1..to {
                if power(&seen.0[at], bin) < least {
                    let along = (at - from) as f64 / (to - from) as f64;
                    offsets[at][bin] = a + (b - a) * along;
                }
            }
            col += run;
        }
    }
}

/// **How far each cell's phase has turned** by each column, as unit complex
/// numbers: the sum of its instantaneous frequency over the columns before.
fn turns(offsets: &[Vec<f64>], size: usize, hop: usize) -> Spectrum {
    let step = std::f64::consts::TAU / size as f64;
    let mut turned = vec![0.0f64; size / 2];
    let mut out = Spectrum::silent(offsets.len(), size);
    for (frame, off) in out.0.iter_mut().zip(offsets) {
        for bin in 1..size / 2 {
            let (sin, cos) = turned[bin].sin_cos();
            (frame[2 * bin], frame[2 * bin + 1]) = (cos as f32, sin as f32);
            turned[bin] += hop as f64 * (step * bin as f64 + off[bin]);
            turned[bin] %= std::f64::consts::TAU;
        }
    }
    out
}

#[cfg(test)]
mod tests;
