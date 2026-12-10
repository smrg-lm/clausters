//! **The phase vocoder**, in its two variants: the offline one, and the
//! real-time one the real-time tier reads with unless a multitrack asks
//! for WSOLA. Its phases are integrated over the time-frequency plane in
//! the order of the magnitudes, with onsets kept and, when asked, formants.
//! The variant is the [`Tier`] it is made for; the two differ only in the
//! sinc their result is read through and in how often the formants'
//! envelope is measured ([`ENVELOPE_HELD`], [`REAL_TIME_ZEROS`]).
//!
//! # A window
//!
//! The input is analysed in Hann windows of [`Vocoder::size`] frames (85 ms
//! at 48 kHz, the next power of two at other rates) and resynthesized every
//! quarter window, or closer when the output is shorter than the input, so
//! the windows analysed are never more than a quarter window apart: a
//! compression that analysed them further apart measured its phases across
//! a gap, and a vowel compressed to half came out far from it. Window `n` is
//! centred at output frame `n * hop` and at input frame `n * hop / ratio`,
//! so the output is the input `ratio` times as long, in step with it at
//! every window.
//!
//! # Starting anywhere
//!
//! A vocoder starts at any output frame ([`Vocoder::starting_at`]): a few
//! windows before it, from the analysis phases, as an onset does, so the
//! frame is made by windows that are all there. A reader that locates
//! starts a new one there rather than running one through what it skipped.
//!
//! Each bin's **instantaneous frequency** is measured from a second analysis
//! a sixteenth of a window later, whatever the hop between two windows is,
//! so a compression that analyses windows far apart still measures it
//! within eight bins.
//!
//! # The phases
//!
//! Each window's synthesis phases are integrated from a reference
//! (per bin, the channel loudest in it) as Prusa and Holighaus (2017) do:
//! the bins of this window and the last are taken in the order of their
//! magnitude, the loudest first; a bin reached from the last window gets
//! its phase there advanced by the mean of its two frequencies over the hop,
//! and a bin reached from its neighbour in this window gets the neighbour's
//! phase plus the phase difference the analysis measured between the two.
//! That last step is identity phase locking's relation, carried by the heap
//! rather than around picked peaks, and it is exact for whatever window the
//! analysis used. A bin no loud bin reaches is advanced from the last window
//! alone, as the classic vocoder does.
//!
//! Every channel then keeps its own analysis phase relative to the
//! reference: its synthesis phase is its analysis phase plus what the
//! reference's moved by, so two channels that differed by a phase still do.
//!
//! # The input's edges
//!
//! A window is never analysed across the edge of what the input holds
//! ([`Input::extent`]): one that would read before its first frame or past
//! its last analyses the nearest window wholly inside it. A file that
//! starts or ends on a sound cuts it, and a window across the cut sees the
//! cut's broad spectrum, which a stretch spreads over `ratio` times as many
//! windows: stretched three or four times, the first and last 160 ms of a
//! box came out as noise. A window is the vocoder's finest time anyway, so
//! the frames within half a window of an edge are made from the window
//! there, and the region's own edge cuts the sound where the file did.
//!
//! # Onsets
//!
//! A window whose spectrum rose -- a rectified spectral flux over the
//! channels' magnitudes, relative to the window's, past [`ONSET`] and past
//! twice its recent mean -- is an onset, and its synthesis phases are its
//! analysis phases (a phase reset), which puts the onset's shape back.
//!
//! # Formants
//!
//! When the result will be read at a transposition `q` and the formants are
//! kept, each window's spectrum is weighted by its spectral envelope at
//! `q` times each frequency over the envelope there, so the transposition
//! moves the partials and not the envelope. The envelope is the true
//! envelope of Robel and Rodet (2005): the cepstrum of the log magnitude,
//! kept to [`ENVELOPE_SECONDS`] of quefrency, iterated with the log
//! spectrum raised to it where it fell below, until it rests on the peaks.
//! Three details keep it on them: each pass raises the target twice as far
//! as the shortfall (the paper's acceleration), the log spectrum stands no
//! lower than 60 dB under the window's loudest bin, and it stands at the
//! lowest partial's level below that partial, down to DC, and at the
//! highest one's above it, up to Nyquist. Without them the empty stretches
//! pull the smooth envelope down: a voice shifted with its formants kept
//! came out with its lowest partial up to 15 dB too loud, and a single tone
//! shifted up faded by 20 to 45 dB.

use std::collections::BinaryHeap;
use std::collections::VecDeque;
use std::f64::consts::{PI, TAU};

use super::{Stretch, Tier};
use crate::dsp::fft::{FftScratch, irfft_with, rfft_with};
use crate::dsp::resample::Sinc;
use crate::dsp::window::Window;

/// **A relative rise of the spectrum that is an onset**: the rectified flux
/// over the window's own magnitude.
pub const ONSET: f32 = 0.3;

/// **The quefrency the spectral envelope keeps**, in seconds: finer than
/// the formants, coarser than a voice's partials.
pub const ENVELOPE_SECONDS: f64 = 0.0015;

/// How far below the window's loudest bin the lowest partial may be, in
/// natural log (40 dB).
const PARTIAL_BELOW: f64 = 4.6;

/// Iterations of the true envelope at most.
const ENVELOPE_PASSES: usize = 64;

/// The envelope rests on the peaks when it is this close below each, in
/// natural log (2 dB).
const ENVELOPE_STEP: f64 = 2.0;

const ENVELOPE_CLOSE: f64 = 0.23;

/// **Windows the formants' envelope is held for in real time**: measured
/// on one, used on this many.
const ENVELOPE_HELD: usize = 4;

/// **Zero crossings of the reading sinc in real time**: half the offline
/// tier's.
const REAL_TIME_ZEROS: usize = 8;

/// How many recent windows an onset is measured against.
const FLUX_MEMORY: usize = 8;

/// **Where the input comes from**: frames `first..first + out.len()` of a
/// channel, what is not there being silence.
pub trait Input {
    /// Fills `out` with input frames from `first` of `channel`.
    fn read(&mut self, channel: usize, first: i64, out: &mut [f32]);

    /// **The frames that hold the input's content**, the first and the one
    /// past the last: a file's, where what is outside it is not silence
    /// recorded but nothing. `None` where it has no edge (a loop).
    fn extent(&self) -> Option<(i64, i64)> {
        None
    }
}

/// **A bin taken from the heap**, packed in one word so the heap compares
/// integers: its weight (a positive float's bits order as the float does),
/// then the last window's before this one's, then the lower bin first.
fn taken(weight: f32, before: bool, bin: usize) -> u64 {
    (u64::from(weight.max(0.0).to_bits()) << 32)
        | (u64::from(before) << 31)
        | (0x7FFF_FFFF - bin as u64)
}

/// What [`taken`] packed: whether the bin is the last window's, and which.
fn untaken(word: u64) -> (bool, usize) {
    (
        (word >> 31) & 1 == 1,
        (0x7FFF_FFFF - (word & 0x7FFF_FFFF)) as usize,
    )
}

/// **A phase vocoder over `channels` channels**, run window by window from
/// the start of its input.
pub struct Vocoder {
    channels: usize,
    size: usize,
    hop: usize,
    ratio: f64,
    transposition: f64,
    formants: bool,
    order: usize,
    /// Windows the formants' envelope is used on once measured.
    envelope_held: usize,
    /// The weights the last envelope measured, and on how many windows
    /// they have been used.
    shape: Option<(Vec<f64>, usize)>,
    /// What the overlap-add is scaled by, for the hop's overlap.
    scale: f32,
    window: Vec<f32>,
    /// The next window to analyse.
    next: i64,
    /// What the last window left: its synthesis phases, its frequencies
    /// and weights, and whether there was one.
    phases: Vec<f64>,
    omega: Vec<f64>,
    weight: Vec<f32>,
    started: bool,
    flux: VecDeque<f32>,
    onset_before: bool,
    /// Overlap-add, a window long per channel, from output frame `base`.
    acc: Vec<Vec<f32>>,
    scratch: FftScratch,
    frame: Vec<f32>,
    spectra: Vec<Vec<f32>>,
    later: Vec<Vec<f32>>,
    read: Vec<f32>,
}

impl Vocoder {
    /// **A vocoder of an input at `rate` frames a second**, its output
    /// `ratio` times as long, to be read at a transposition of
    /// `transposition` (one: none), keeping the formants or not, in the
    /// settings of `tier`, from the input's start.
    pub fn new(
        channels: usize,
        rate: f64,
        ratio: f64,
        transposition: f64,
        formants: bool,
        tier: Tier,
    ) -> Vocoder {
        let channels = channels.max(1);
        let size = Self::size(rate);
        let ratio = ratio.clamp(1.0 / 16.0, 16.0);
        // a quarter window, or a power of two finer when the output is
        // shorter, so the analysis never steps more than a quarter window
        let finer = (1.0 / ratio).ceil().max(1.0) as usize;
        let hop = size / (4 * finer.next_power_of_two());
        // the squared Hann windows overlap-add to 3/8 of the window over
        // the hop
        let scale = (hop as f64 / (0.375 * size as f64)) as f32;
        let mut window = vec![0.0; size];
        Window::Hann.fill(&mut window);
        let bins = size / 2 + 1;
        Vocoder {
            channels,
            size,
            hop,
            ratio,
            transposition,
            formants: formants && (transposition - 1.0).abs() > 1e-9,
            order: ((rate * ENVELOPE_SECONDS).round() as usize).clamp(4, size / 4),
            envelope_held: match tier {
                Tier::RealTime => ENVELOPE_HELD,
                Tier::Offline => 1,
            },
            shape: None,
            scale,
            window,
            next: -1,
            phases: vec![0.0; bins],
            omega: vec![0.0; bins],
            weight: vec![0.0; bins],
            started: false,
            flux: VecDeque::with_capacity(FLUX_MEMORY),
            onset_before: false,
            acc: vec![vec![0.0; size]; channels],
            scratch: FftScratch::new(size),
            frame: vec![0.0; size],
            spectra: vec![vec![0.0; size]; channels],
            later: vec![vec![0.0; size]; channels],
            read: vec![0.0; size],
        }
    }

    /// **The window's length at `rate`**: 85 ms, the power of two at or
    /// above it.
    pub fn size(rate: f64) -> usize {
        let want = (rate.max(8_000.0) * 0.085) as usize;
        want.next_power_of_two().clamp(1024, 16384)
    }

    /// How many output frames a window is resynthesized apart.
    pub fn hop(&self) -> usize {
        self.hop
    }

    /// **Starts again so output frame `frame` is made whole**: the first
    /// window a few before the last one that does not reach it, from the
    /// analysis phases. Every frame from `frame` on is final once
    /// [`Self::next`] has handed it out.
    pub fn starting_at(&mut self, frame: i64) {
        let hop = self.hop as i64;
        let overlap = (self.size / self.hop) as i64;
        let n = (frame + self.size as i64 / 2).div_euclid(hop) - overlap - 2;
        self.next = n;
        self.started = false;
        self.flux.clear();
        self.onset_before = false;
        self.shape = None;
        for acc in &mut self.acc {
            acc.fill(0.0);
        }
    }

    /// **The next output frames, made final by one more window**: the first
    /// of them and, per channel, [`Self::hop`] frames (the earliest are
    /// before the output's start, which a caller leaves out).
    pub fn next(&mut self, input: &mut dyn Input) -> (i64, Vec<Vec<f32>>) {
        let n = self.next;
        self.next += 1;
        self.window_at(n, input);
        let base = n * self.hop as i64 - self.size as i64 / 2;
        let mut out = Vec::with_capacity(self.channels);
        for acc in &mut self.acc {
            out.push(acc[..self.hop].to_vec());
            acc.copy_within(self.hop.., 0);
            let len = acc.len();
            acc[len - self.hop..].fill(0.0);
        }
        (base, out)
    }

    /// Analyses window `n` and adds its synthesis to the overlap-add.
    fn window_at(&mut self, n: i64, input: &mut dyn Input) {
        let size = self.size;
        let bins = size / 2 + 1;
        let lag = (size / 16) as i64;
        let centre = ((n * self.hop as i64) as f64 / self.ratio).round() as i64;
        // a window that would read past the input's edge analyses the
        // nearest one inside it, with its later analysis
        let first = match input.extent() {
            Some((low, high)) if high - low >= size as i64 + lag => {
                (centre - size as i64 / 2).clamp(low, high - size as i64 - lag)
            }
            _ => centre - size as i64 / 2,
        };
        // the channels' spectra, now and a sixteenth of a window later
        for c in 0..self.channels {
            for (spectrum, at) in [(0, first), (1, first + lag)] {
                input.read(c, at, &mut self.read);
                for ((f, &x), &w) in self.frame.iter_mut().zip(&self.read).zip(&self.window) {
                    *f = x * w;
                }
                let target = if spectrum == 0 {
                    &mut self.spectra[c]
                } else {
                    &mut self.later[c]
                };
                rfft_with(&self.frame, target, &mut self.scratch);
            }
        }
        let bin = |spec: &[f32], k: usize| -> (f64, f64) {
            if k == 0 {
                (f64::from(spec[0]), 0.0)
            } else if k == bins - 1 {
                (f64::from(spec[1]), 0.0)
            } else {
                (f64::from(spec[2 * k]), f64::from(spec[2 * k + 1]))
            }
        };
        // per bin: the weight over the channels, the loudest channel's
        // analysis phase and frequency
        let mut weight = vec![0.0f32; bins];
        let mut phase_a = vec![0.0f64; bins];
        let mut omega = vec![0.0f64; bins];
        for k in 0..bins {
            let mut loudest = (0usize, -1.0f64);
            for (c, spectrum) in self.spectra.iter().enumerate() {
                let (re, im) = bin(spectrum, k);
                let m = (re * re + im * im).sqrt();
                weight[k] += m as f32;
                if m > loudest.1 {
                    loudest = (c, m);
                }
            }
            let (re, im) = bin(&self.spectra[loudest.0], k);
            let (re2, im2) = bin(&self.later[loudest.0], k);
            let a = im.atan2(re);
            let expected = TAU * k as f64 / size as f64;
            let advance = princarg(im2.atan2(re2) - a - expected * lag as f64);
            phase_a[k] = a;
            omega[k] = expected + advance / lag as f64;
        }
        // an onset resets the phases
        let total: f32 = weight.iter().sum();
        let rise: f32 = if self.started {
            weight
                .iter()
                .zip(&self.weight)
                .map(|(&now, &before)| (now - before).max(0.0))
                .sum::<f32>()
                / (total + 1e-12)
        } else {
            0.0
        };
        let mean = if self.flux.is_empty() {
            0.0
        } else {
            self.flux.iter().sum::<f32>() / self.flux.len() as f32
        };
        let onset = rise > ONSET && rise > 2.0 * mean && !self.onset_before;
        if self.flux.len() == FLUX_MEMORY {
            self.flux.pop_front();
        }
        self.flux.push_back(rise);
        self.onset_before = onset;
        let mut phase_s = phase_a.clone();
        if self.started && !onset {
            self.integrate(&weight, &phase_a, &omega, &mut phase_s);
        }
        // the formants: what the envelope will be moved from, over it here,
        // measured again once it has been used on the windows it is held for
        if self.formants {
            match &mut self.shape {
                Some((_, used)) if *used < self.envelope_held => *used += 1,
                _ => self.shape = Some((self.formant_weights(&weight), 1)),
            }
        }
        let shape = self.shape.as_ref().map(|(s, _)| s);
        // each channel resynthesized, keeping its phase relative to the
        // reference's: every channel's bin turned by what the reference's
        // phase moved by, one rotation a bin whatever the channels
        let rotation: Vec<(f64, f64)> = (0..bins)
            .map(|k| {
                let g = shape.map_or(1.0, |s| s[k]);
                let (sin, cos) = (phase_s[k] - phase_a[k]).sin_cos();
                (g * cos, g * sin)
            })
            .collect();
        let scale = self.scale;
        for c in 0..self.channels {
            let spec = &self.spectra[c];
            let frame = &mut self.frame;
            for (k, &(rc, rs)) in rotation.iter().enumerate() {
                let (re, im) = bin(spec, k);
                if k == 0 {
                    frame[0] = (re * shape.map_or(1.0, |s| s[0])) as f32;
                } else if k == bins - 1 {
                    frame[1] = (re * shape.map_or(1.0, |s| s[k])) as f32;
                } else {
                    frame[2 * k] = (re * rc - im * rs) as f32;
                    frame[2 * k + 1] = (re * rs + im * rc) as f32;
                }
            }
            irfft_with(&self.frame, &mut self.read, &mut self.scratch);
            for ((a, &y), &w) in self.acc[c].iter_mut().zip(&self.read).zip(&self.window) {
                *a += y * w * scale;
            }
        }
        self.phases = phase_s;
        self.omega = omega;
        self.weight = weight;
        self.started = true;
    }

    /// **The synthesis phases of a window**, integrated from the last one's
    /// over the plane in the order of the magnitudes.
    fn integrate(&self, weight: &[f32], phase_a: &[f64], omega: &[f64], phase_s: &mut [f64]) {
        let bins = weight.len();
        let hop = self.hop as f64;
        let top = weight
            .iter()
            .chain(&self.weight)
            .fold(0.0f32, |a, &b| a.max(b));
        let floor = top * 1e-6;
        let mut todo: Vec<bool> = weight.iter().map(|&w| w > floor).collect();
        let mut left = todo.iter().filter(|&&t| t).count();
        let mut heap = BinaryHeap::with_capacity(2 * bins);
        for k in 1..bins - 1 {
            if todo[k] && self.weight[k] > floor {
                heap.push(taken(self.weight[k], true, k));
            }
        }
        let from_before = |k: usize| self.phases[k] + hop * 0.5 * (self.omega[k] + omega[k]);
        while left > 0 {
            let Some((before, k)) = heap.pop().map(untaken) else {
                // an island no loud bin reaches: advanced from the last
                // window alone
                let Some(k) = (1..bins - 1)
                    .filter(|&k| todo[k])
                    .max_by(|&a, &b| weight[a].total_cmp(&weight[b]))
                else {
                    break;
                };
                phase_s[k] = from_before(k);
                todo[k] = false;
                left -= 1;
                heap.push(taken(weight[k], false, k));
                continue;
            };
            if before {
                if todo[k] {
                    phase_s[k] = from_before(k);
                    todo[k] = false;
                    left -= 1;
                    heap.push(taken(weight[k], false, k));
                }
                continue;
            }
            for nb in [k.wrapping_sub(1), k + 1] {
                if nb == 0 || nb >= bins - 1 || !todo[nb] {
                    continue;
                }
                phase_s[nb] = phase_s[k] + princarg(phase_a[nb] - phase_a[k]);
                todo[nb] = false;
                left -= 1;
                heap.push(taken(weight[nb], false, nb));
            }
        }
    }

    /// **The weights that keep the envelope** where it is once the
    /// result is transposed: the envelope at the frequency each bin will be
    /// moved to over the envelope at it.
    fn formant_weights(&mut self, weight: &[f32]) -> Vec<f64> {
        let size = self.size;
        let bins = size / 2 + 1;
        let mean = self.channels as f64;
        // the floor is the window's own loudest bin less 60 dB: an empty
        // stretch (below the fundamental, above the content) stands close
        // enough to the peaks for the envelope to bridge it, rather than
        // pulling it down toward silence
        let peak = weight.iter().fold(0.0f32, |a, &w| a.max(w));
        let floor = (f64::from(peak) / mean * 1e-3).max(1e-9);
        let mut log: Vec<f64> = weight
            .iter()
            .map(|&w| (f64::from(w) / mean).max(floor).ln())
            .collect();
        // below the lowest partial the spectrum is empty, and an envelope
        // that falls into it rises again past the partial, over the next
        // ones: it stands at the lowest partial's level down to DC
        let top = log.iter().fold(f64::MIN, |a, &b| a.max(b));
        if let Some(mut first) = log.iter().position(|&l| l > top - PARTIAL_BELOW) {
            while first + 1 < log.len() && log[first + 1] > log[first] {
                first += 1;
            }
            let level = log[first];
            for l in &mut log[..first] {
                *l = l.max(level);
            }
        }
        // and above the highest partial likewise, up to Nyquist, past the
        // last bin above the floor (where the spectrum ended, not where it
        // grew weak): a partial moved up past it keeps its level rather than
        // falling down a slope that only says the spectrum ended (a single
        // tone kept at its formants would otherwise fade as it rises)
        let empty = floor.ln() + 1e-6;
        if let Some(mut last) = log.iter().rposition(|&l| l > empty) {
            while last > 0 && log[last - 1] > log[last] {
                last -= 1;
            }
            let level = log[last];
            for l in &mut log[last + 1..] {
                *l = l.max(level);
            }
        }
        let envelope = self.true_envelope(&log);
        let q = self.transposition;
        (0..bins)
            .map(|k| {
                let at = k as f64 * q;
                let there = if at >= (bins - 1) as f64 {
                    envelope[bins - 1]
                } else {
                    let i = at as usize;
                    let f = at - i as f64;
                    envelope[i] + f * (envelope[i + 1] - envelope[i])
                };
                (there - envelope[k])
                    .clamp(-(1000.0f64.ln()), 16.0f64.ln())
                    .exp()
            })
            .collect()
    }

    /// **The true envelope of a log magnitude spectrum**: its cepstrum kept
    /// to the envelope's order, raised to the spectrum where it fell below,
    /// until it rests on the peaks.
    fn true_envelope(&mut self, log: &[f64]) -> Vec<f64> {
        let size = self.size;
        let bins = size / 2 + 1;
        let mut target = log.to_vec();
        let mut envelope = vec![0.0; bins];
        for _ in 0..ENVELOPE_PASSES {
            // the real cepstrum of a symmetric real spectrum, liftered
            self.frame.fill(0.0);
            self.frame[0] = target[0] as f32;
            self.frame[1] = target[bins - 1] as f32;
            for k in 1..bins - 1 {
                self.frame[2 * k] = target[k] as f32;
            }
            irfft_with(&self.frame, &mut self.read, &mut self.scratch);
            for (i, c) in self.read.iter_mut().enumerate() {
                if i > self.order && i < size - self.order {
                    *c = 0.0;
                }
            }
            rfft_with(&self.read, &mut self.frame, &mut self.scratch);
            envelope[0] = f64::from(self.frame[0]);
            envelope[bins - 1] = f64::from(self.frame[1]);
            for (k, e) in envelope.iter_mut().enumerate().take(bins - 1).skip(1) {
                *e = f64::from(self.frame[2 * k]);
            }
            let mut worst = 0.0f64;
            for k in 0..bins {
                let below = log[k] - envelope[k];
                worst = worst.max(below);
                target[k] = envelope[k] + ENVELOPE_STEP * below.max(0.0);
            }
            if worst < ENVELOPE_CLOSE {
                break;
            }
        }
        envelope
    }
}

/// A phase brought to `-pi..pi`.
fn princarg(phase: f64) -> f64 {
    phase - TAU * ((phase + PI) / TAU).floor()
}

/// **A region's content read through the vocoder**: the vocoder over its
/// source, started where it is first read, read at its pitch by the
/// windowed-sinc reader, one frame of the track at a time.
pub struct Stretched {
    vocoder: Vocoder,
    sinc: Sinc,
    pitch: f64,
    /// The vocoder's output held, per channel, from frame `first`.
    held: Vec<VecDeque<f32>>,
    first: i64,
}

/// How many frames of the vocoder's output are kept behind what was read
/// last, for the channels read after the first.
const KEEP: i64 = 1 << 17;

/// **How many windows ahead of what it holds a reader may ask** before the
/// vocoder starts again there rather than running on through them: a start
/// costs about six.
const JUMP_WINDOWS: i64 = 8;

impl Stretched {
    /// **A region of a source `channels` wide at `source_rate`** read at
    /// `speed` frames of the source a frame of the track, its content heard
    /// as `stretch` says, in the settings of `tier`, to be read first from
    /// frame `from` (counted from the region's zero).
    pub fn new(
        channels: usize,
        source_rate: f64,
        speed: f64,
        stretch: &Stretch,
        tier: Tier,
        from: f64,
    ) -> Stretched {
        let pitch = stretch.pitch.abs().max(1e-6);
        let speed = speed.abs().max(1e-6);
        // read `pitch` frames of the result a frame of the track: a tape's
        // reading of a source the stretch made `pitch / speed` times as long
        let transposition = pitch * stretch.rate() / source_rate.max(1.0);
        let mut vocoder = Vocoder::new(
            channels,
            source_rate,
            pitch / speed,
            transposition,
            stretch.formants,
            tier,
        );
        let sinc = match tier {
            Tier::RealTime => Sinc::for_step_with(pitch, REAL_TIME_ZEROS),
            Tier::Offline => Sinc::for_step(pitch),
        };
        vocoder.starting_at((from * pitch).floor() as i64 - sinc.reach() as i64);
        Stretched {
            vocoder,
            sinc,
            pitch,
            held: vec![VecDeque::new(); channels.max(1)],
            first: i64::MIN,
        }
    }

    /// **Frames `from..from + out.len()` of channel `channel`**, counted
    /// from the region's zero (a frame of the track may fall between two),
    /// the vocoder run on from `input` as far as they need. `false` when
    /// the vocoder has gone past them or they are far ahead of it: a reader
    /// that located starts a new one from them.
    pub fn read(
        &mut self,
        from: f64,
        channel: usize,
        input: &mut dyn Input,
        out: &mut [f32],
    ) -> bool {
        let reach = self.sinc.reach() as i64;
        let low = (from * self.pitch).floor() as i64 - reach;
        let high = ((from + out.len() as f64) * self.pitch).ceil() as i64 + reach + 1;
        if self.first != i64::MIN {
            let ahead = JUMP_WINDOWS * self.vocoder.hop as i64;
            if low < self.first || low > self.first + self.held[0].len() as i64 + ahead {
                return false;
            }
        }
        while self.first == i64::MIN || self.first + (self.held[0].len() as i64) < high {
            let (base, frames) = self.vocoder.next(input);
            if self.first == i64::MIN {
                self.first = base;
            }
            for (held, f) in self.held.iter_mut().zip(frames) {
                held.extend(f);
            }
        }
        let first = self.first;
        let Some(held) = self.held.get(channel) else {
            out.fill(0.0);
            return true;
        };
        for (j, o) in out.iter_mut().enumerate() {
            let pos = (from + j as f64) * self.pitch;
            *o = self.sinc.at(pos, |i| {
                if i < 0 {
                    0.0
                } else {
                    held.get((i - first) as usize).copied().unwrap_or(0.0)
                }
            });
        }
        // what no channel will read again goes
        let keep = low - KEEP;
        if keep > self.first {
            let drop = ((keep - self.first) as usize).min(self.held[0].len());
            for held in &mut self.held {
                held.drain(..drop.min(held.len()));
            }
            self.first += drop as i64;
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Tone {
        freq: f64,
        rate: f64,
        frames: i64,
    }

    impl Input for Tone {
        fn read(&mut self, channel: usize, first: i64, out: &mut [f32]) {
            for (i, o) in out.iter_mut().enumerate() {
                let n = first + i as i64;
                *o = if (n < 0 && self.frames != i64::MAX) || n >= self.frames {
                    0.0
                } else {
                    let phase = if channel == 1 { 0.5 } else { 0.0 };
                    (TAU * self.freq * n as f64 / self.rate + phase).sin() as f32 * 0.5
                };
            }
        }

        fn extent(&self) -> Option<(i64, i64)> {
            (self.frames != i64::MAX).then_some((0, self.frames))
        }
    }

    /// The frequency of `x` by its zero crossings.
    fn frequency(x: &[f32], rate: f64) -> f64 {
        let ups: Vec<usize> = (1..x.len())
            .filter(|&i| x[i - 1] < 0.0 && x[i] >= 0.0)
            .collect();
        let periods = (ups.len() - 1) as f64;
        rate * periods / (ups[ups.len() - 1] - ups[0]) as f64
    }

    fn rms(x: &[f32]) -> f64 {
        (x.iter().map(|&v| f64::from(v) * f64::from(v)).sum::<f64>() / x.len() as f64).sqrt()
    }

    /// **At a ratio of one the vocoder gives back its input**: a tone that
    /// was always there (an onset would leave its phase where the onset
    /// put it, which a vocoder is free to).
    #[test]
    fn a_ratio_of_one_is_the_input() {
        let mut tone = Tone {
            freq: 440.0,
            rate: 48_000.0,
            frames: i64::MAX,
        };
        let mut v = Vocoder::new(1, 48_000.0, 1.0, 1.0, false, Tier::Offline);
        let mut out = Vec::new();
        let mut at = 0;
        while at < 30_000 {
            let (base, frames) = v.next(&mut tone);
            if base >= 0 {
                out.extend_from_slice(&frames[0]);
            }
            at = base;
        }
        let mut want = vec![0.0; out.len()];
        tone.read(0, 0, &mut want);
        let err = out[8_000..20_000]
            .iter()
            .zip(&want[8_000..20_000])
            .map(|(a, b)| (a - b).abs())
            .fold(0.0f32, f32::max);
        assert!(err < 1e-3, "{err}");
    }

    /// **Stretched, a tone keeps its pitch and its level**, twice as long,
    /// two-thirds as long and a quarter as long, in either tier's settings,
    /// whole from the first frame read; its channels keep their relation.
    #[test]
    fn a_stretched_tone_keeps_its_pitch() {
        for (speed, tier) in [0.5, 1.5, 4.0]
            .into_iter()
            .flat_map(|speed| [Tier::RealTime, Tier::Offline].map(|tier| (speed, tier)))
        {
            let mut tone = Tone {
                freq: 440.0,
                rate: 48_000.0,
                frames: 480_000,
            };
            let stretch = Stretch {
                pitch: 1.0,
                formants: false,
                rate: 48_000.0,
                real_time: Default::default(),
            };
            let mut s = Stretched::new(2, 48_000.0, speed, &stretch, tier, 48_000.0);
            let mut left = vec![0.0; 24_000];
            let mut right = vec![0.0; 24_000];
            assert!(s.read(48_000.0, 0, &mut tone, &mut left));
            assert!(s.read(48_000.0, 1, &mut tone, &mut right));
            let f = frequency(&left, 48_000.0);
            assert!((f - 440.0).abs() < 1.0, "{tier:?} speed {speed}: {f} Hz");
            let level = rms(&left);
            assert!(
                (level - 0.5 / 2f64.sqrt()).abs() < 0.03,
                "{tier:?} speed {speed}: {level}"
            );
            // whole from the first frame read
            let first = rms(&left[..1024]);
            assert!(
                (first - 0.5 / 2f64.sqrt()).abs() < 0.05,
                "{tier:?} speed {speed}: {first} at the start"
            );
            // the right channel is half a radian ahead
            let lag = (0..40)
                .map(|d| {
                    let e: f32 = (100..20_000).map(|i| (left[i + d] - right[i]).abs()).sum();
                    (e, d)
                })
                .min_by(|a, b| a.0.total_cmp(&b.0))
                .unwrap()
                .1;
            let want = (0.5 / TAU * 48_000.0 / 440.0).round() as usize;
            assert!(lag.abs_diff(want) <= 1, "{lag} against {want}");
        }
    }

    /// **Transposed, a tone moves by the transposition**, lasts as long and
    /// keeps its level, its formants kept.
    #[test]
    fn a_transposed_tone_moves() {
        let mut tone = Tone {
            freq: 330.0,
            rate: 48_000.0,
            frames: 480_000,
        };
        let q = 2f64.powf(7.0 / 12.0);
        let stretch = Stretch {
            pitch: q,
            formants: true,
            rate: 48_000.0,
            real_time: Default::default(),
        };
        let mut s = Stretched::new(1, 48_000.0, 1.0, &stretch, Tier::Offline, 48_000.0);
        let mut out = vec![0.0; 24_000];
        assert!(s.read(48_000.0, 0, &mut tone, &mut out));
        let f = frequency(&out, 48_000.0);
        assert!((f - 330.0 * q).abs() < 1.5, "{f}");
        // a single tone has no envelope but itself: kept at its formants,
        // it moves at its level rather than down the envelope's slope
        let level = rms(&out);
        assert!((level - 0.5 / 2f64.sqrt()).abs() < 0.03, "{level}");
    }

    /// Harmonics of one fundamental at one level: a flat envelope.
    struct Comb;

    impl Input for Comb {
        fn read(&mut self, _channel: usize, first: i64, out: &mut [f32]) {
            for (i, o) in out.iter_mut().enumerate() {
                let t = (first + i as i64) as f64 / 48_000.0;
                *o = (1..=20)
                    .map(|h| (TAU * 220.0 * h as f64 * t + h as f64).sin())
                    .sum::<f64>() as f32
                    * 0.02;
            }
        }
    }

    /// The level of `x` at `freq`.
    fn level_at(x: &[f32], freq: f64) -> f64 {
        let (mut re, mut im) = (0.0, 0.0);
        for (i, &v) in x.iter().enumerate() {
            let w = 0.5 - 0.5 * (TAU * i as f64 / x.len() as f64).cos();
            let a = TAU * freq * i as f64 / 48_000.0;
            re += f64::from(v) * w * a.cos();
            im += f64::from(v) * w * a.sin();
        }
        20.0 * re.hypot(im).log10()
    }

    /// **Kept formants keep a flat envelope flat**, the lowest harmonic
    /// included: the stretch below the fundamental, where the spectrum
    /// is empty, does not pull the envelope down under it.
    #[test]
    fn kept_formants_keep_a_flat_envelope_flat() {
        let stretch = Stretch {
            pitch: 2.0,
            formants: true,
            rate: 48_000.0,
            real_time: Default::default(),
        };
        let mut s = Stretched::new(1, 48_000.0, 1.0, &stretch, Tier::Offline, 48_000.0);
        let mut out = vec![0.0; 24_000];
        assert!(s.read(48_000.0, 0, &mut Comb, &mut out));
        let low = level_at(&out, 440.0);
        let mid = level_at(&out, 1760.0);
        assert!(
            (low - mid).abs() < 3.0,
            "440 Hz {low:.1} dB, 1760 Hz {mid:.1} dB"
        );
    }

    /// The worst 2 ms of `x` off a sinusoid of `freq` fitted to each, in
    /// dB under a tone of amplitude 0.5.
    fn worst_off_tone(x: &[f32], freq: f64) -> f64 {
        x.as_chunks::<96>()
            .0
            .iter()
            .map(|s| {
                let (mut a, mut b, mut aa, mut bb, mut ab) = (0.0, 0.0, 0.0, 0.0, 0.0);
                for (i, &v) in s.iter().enumerate() {
                    let (sn, cs) = (TAU * freq * i as f64 / 48_000.0).sin_cos();
                    a += f64::from(v) * sn;
                    b += f64::from(v) * cs;
                    aa += sn * sn;
                    bb += cs * cs;
                    ab += sn * cs;
                }
                let det = aa * bb - ab * ab;
                let (ca, cb) = ((a * bb - b * ab) / det, (b * aa - a * ab) / det);
                let e = s
                    .iter()
                    .enumerate()
                    .map(|(i, &v)| {
                        let (sn, cs) = (TAU * freq * i as f64 / 48_000.0).sin_cos();
                        (f64::from(v) - ca * sn - cb * cs).powi(2)
                    })
                    .sum::<f64>()
                    / s.len() as f64;
                10.0 * (e / 0.125).max(1e-20).log10()
            })
            .fold(f64::MIN, f64::max)
    }

    /// **A tone the file starts and ends on stays a tone when stretched
    /// far**, at its first and its last frames: no window is analysed
    /// across the file's edges, whose cut a stretch of 3.81 spread over the
    /// first and last 160 ms as noise.
    #[test]
    fn a_far_stretch_keeps_a_file_s_edges_clean() {
        let frames = 96_000;
        let mut tone = Tone {
            freq: 440.0,
            rate: 48_000.0,
            frames,
        };
        let stretch = Stretch {
            pitch: 1.0,
            formants: false,
            rate: 48_000.0,
            real_time: Default::default(),
        };
        let ratio = 3.81;
        for tier in [Tier::RealTime, Tier::Offline] {
            let mut s = Stretched::new(1, 48_000.0, 1.0 / ratio, &stretch, tier, 0.0);
            let length = (frames as f64 * ratio) as usize;
            let mut out = vec![0.0; length];
            assert!(s.read(0.0, 0, &mut tone, &mut out));
            let start = worst_off_tone(&out[..12_000], 440.0);
            let end = worst_off_tone(&out[length - 12_000..length - 96], 440.0);
            assert!(start < -60.0, "{tier:?}: {start:.0} dB at the start");
            assert!(end < -60.0, "{tier:?}: {end:.0} dB at the end");
        }
    }

    /// A reader that goes back, or jumps far ahead, is told to start again.
    #[test]
    fn a_reader_that_locates_starts_again() {
        let mut tone = Tone {
            freq: 440.0,
            rate: 48_000.0,
            frames: 4_800_000,
        };
        let stretch = Stretch {
            pitch: 1.0,
            formants: false,
            rate: 48_000.0,
            real_time: Default::default(),
        };
        let mut s = Stretched::new(1, 48_000.0, 0.8, &stretch, Tier::RealTime, 400_000.0);
        let mut out = vec![0.0; 1024];
        assert!(s.read(400_000.0, 0, &mut tone, &mut out));
        assert!(!s.read(0.0, 0, &mut tone, &mut out));
        assert!(s.read(401_024.0, 0, &mut tone, &mut out), "on from there");
        assert!(
            !s.read(1_000_000.0, 0, &mut tone, &mut out),
            "far ahead, it starts again rather than run through"
        );
    }
}
