//! **The real-time tier**: waveform-similarity overlap-add (WSOLA, Verhelst
//! and Roelands, 1993), planned so a reader may start anywhere.
//!
//! # The grains
//!
//! The output is a sum of **grains**, each two hops long and windowed by a
//! periodic Hann window, one starting every hop: grain `g` covers the output
//! frames `g * hop .. g * hop + 2 * hop`, counted from the region's own zero,
//! and every output frame is under exactly two grains whose windows sum to
//! one. A grain reads its source from its **origin**, at the content's own
//! speed ([`super::Stretch::pitch`], signed by the direction the region
//! reads), so a grain is a short piece of the source as a tape would play
//! it; the origins advance at the region's speed (its `step`), which is
//! where the length changes and the pitch does not.
//!
//! Where it belongs, a grain's middle reads what the region's speed puts at
//! that instant ([`Grains::nominal`]). It may **slide** from there by up to
//! the tolerance, and slides to where its first hop most resembles what the
//! grain before it would have read next -- its natural continuation -- so the
//! two overlap in phase. The resemblance is a normalized cross-correlation,
//! searched over every other slide on every fourth frame and refined at
//! every frame around the best; a silence keeps the natural continuation.
//!
//! # The source's edges
//!
//! No grain is taken across the edge of what the source holds
//! ([`Grains::within`]): one that belongs where it would read before the
//! source's first frame or past its last is taken from the nearest place
//! wholly inside it, and slides from there as any grain does. A file that
//! starts or ends on a sound cuts it, and the grains whose slide or length
//! reaches across the cut each carry it, a stretch laying `ratio` times as
//! many of them over it: stretched 3.81 times, the first 250 ms of a box
//! came out 27 dB under its tone where its middle was 85 under it. The
//! region's own edge cuts the sound where the file did.
//!
//! # Locating
//!
//! A slide depends on the one before. The chain is planned in **blocks** of
//! [`BLOCK`] grains, and each block's chain starts [`WARM`] grains before its
//! first, from a grain that does not slide: a block is then a function of
//! the source alone ([`Grains::plan`]), and a reader that starts in the
//! middle of a region reads what one that arrived there reads. The cost is
//! the warm grains, once per block, and a join between two blocks that is
//! only as good as two chains that met.
//!
//! # Channels
//!
//! The slides are planned once, over a **guide** -- the channels of the
//! source summed -- and every channel reads its grains at the same origins,
//! so the channels of a stereo source keep the relation they had.

use std::f64::consts::PI;

use super::Stretch;

/// **How long a hop is**, in seconds: half a grain. Forty milliseconds of
/// grain hold a period of the lowest notes and are short enough that an
/// onset is not heard twice.
pub const HOP_SECONDS: f64 = 0.02;

/// **How far a grain may slide** from where it belongs, each way, in seconds
/// of the content: half a hop, enough to find the phase of any period down
/// to 50 Hz.
pub const TOLERANCE_SECONDS: f64 = 0.01;

/// **Grains planned together**, the unit a reader asks for.
pub const BLOCK: i64 = 16;

/// **Grains a block's chain runs before its first**, from one that does not
/// slide, so it has met the chain of the block before.
pub const WARM: i64 = 4;

/// Every how many frames the coarse search compares.
const DECIMATE: usize = 4;

/// **A region's grains**: where each belongs, how it is read and how far it
/// may slide.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grains {
    hop: usize,
    tolerance: i64,
    start: f64,
    step: f64,
    pitch: f64,
    /// The source frames that hold its content, when they end.
    within: Option<(f64, f64)>,
}

impl Grains {
    /// **The grains of a region** that reads from source frame `start` at
    /// `step` frames of its source a frame of the track (negative read
    /// backwards), with its content heard as `stretch` says.
    pub fn new(start: f64, step: f64, stretch: &Stretch) -> Grains {
        let rate = stretch.rate();
        let hop = ((rate * HOP_SECONDS).round() as usize).max(16);
        let pitch = stretch.pitch.abs().max(1e-6);
        let direction = if step < 0.0 { -1.0 } else { 1.0 };
        Grains {
            hop,
            tolerance: ((TOLERANCE_SECONDS * rate * pitch).round() as i64).max(1),
            start,
            step,
            pitch: direction * pitch,
            within: None,
        }
    }

    /// **The same grains over a source whose content is frames
    /// `low..high`**: no grain is taken across them (see "The source's
    /// edges").
    pub fn within(self, low: f64, high: f64) -> Grains {
        Grains {
            within: Some((low, high)),
            ..self
        }
    }

    /// How many frames of the track a hop is.
    pub fn hop(&self) -> usize {
        self.hop
    }

    /// How far a grain may slide, in frames of the source.
    pub fn tolerance(&self) -> i64 {
        self.tolerance
    }

    /// **Where grain `g` belongs**: the source frame its first frame reads
    /// before it slides, so that its middle reads what the region's speed
    /// puts at the middle's instant.
    pub fn nominal(&self, g: i64) -> f64 {
        let hop = self.hop as f64;
        let at = self.start + (g + 1) as f64 * hop * self.step - hop * self.pitch;
        let Some((low, high)) = self.within else {
            return at;
        };
        // the frames a grain reads from its first, and the room its slide
        // and the line between two frames need
        let span = 2.0 * hop * self.pitch.abs();
        let room = self.tolerance as f64 + 2.0;
        let (first, last) = if self.pitch > 0.0 {
            (low + room, high - span - room)
        } else {
            (low + span + room, high - room)
        };
        if first <= last {
            at.clamp(first, last)
        } else {
            at
        }
    }

    /// **The block grain `g` is planned in.**
    pub fn block(g: i64) -> i64 {
        g.div_euclid(BLOCK)
    }

    /// **The two grains output frame `p` is under** (counted from the
    /// region's zero), each with the frame of it `p` is: the later one first.
    pub fn over(&self, p: f64) -> [(i64, f64); 2] {
        let hop = self.hop as f64;
        let g = (p / hop).floor() as i64;
        let j = p - g as f64 * hop;
        [(g, j), (g - 1, j + hop)]
    }

    /// **The window over a grain's frame `j`**: a periodic Hann two hops
    /// long, so two grains a hop apart sum to one.
    pub fn weight(&self, j: f64) -> f32 {
        let x = (PI * j / (2.0 * self.hop as f64)).sin();
        (x * x) as f32
    }

    /// **The source position frame `j` of grain `g` reads**, slid by
    /// `offset` frames.
    pub fn position(&self, g: i64, offset: i32, j: f64) -> f64 {
        self.nominal(g) + offset as f64 + j * self.pitch
    }

    /// **The source frames a grain reads** over its frames `j0..j1`, slid
    /// by `offset`: the lowest and one past the highest, with one more for
    /// the line between two frames.
    pub fn reads(&self, g: i64, offset: i32, j0: f64, j1: f64) -> (i64, i64) {
        let a = self.position(g, offset, j0);
        let b = self.position(g, offset, j1);
        let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
        (lo.floor() as i64, hi.floor() as i64 + 2)
    }

    /// **The source frames block `b`'s plan reads of the guide**, the
    /// lowest and one past the highest: every grain of its chain, warm ones
    /// included, at every slide.
    pub fn plan_reads(&self, b: i64) -> (i64, i64) {
        let first = b * BLOCK - WARM;
        let last = b * BLOCK + BLOCK - 1;
        let span = 2.0 * self.hop as f64 * self.pitch;
        let mut lo = f64::INFINITY;
        let mut hi = f64::NEG_INFINITY;
        for g in [first, last] {
            for edge in [self.nominal(g), self.nominal(g) + span] {
                lo = lo.min(edge);
                hi = hi.max(edge);
            }
        }
        let reach = 2 * self.tolerance + 2;
        (lo.floor() as i64 - reach, hi.ceil() as i64 + reach)
    }

    /// **The slides of block `b`'s grains**, in frames of the source, read
    /// over `guide` (the source's channels summed, at a source frame; what
    /// is outside the source is the reader's to say).
    pub fn plan(&self, b: i64, guide: impl Fn(i64) -> f32) -> Vec<i32> {
        let first = b * BLOCK;
        let mut offsets = Vec::with_capacity(BLOCK as usize);
        let mut previous: Option<f64> = None;
        let mut target = Vec::with_capacity(self.hop);
        let mut fine = Vec::with_capacity(self.hop);
        for g in (first - WARM)..(first + BLOCK) {
            let offset = match previous {
                None => 0,
                Some(origin) => self.slide(g, origin, &guide, &mut target, &mut fine),
            };
            previous = Some(self.nominal(g) + f64::from(offset));
            if g >= first {
                offsets.push(offset);
            }
        }
        offsets
    }

    /// **How far grain `g` slides** to follow a grain before it whose
    /// origin is `origin`.
    fn slide(
        &self,
        g: i64,
        origin: f64,
        guide: &impl Fn(i64) -> f32,
        target: &mut Vec<f32>,
        fine: &mut Vec<f32>,
    ) -> i32 {
        let hop = self.hop;
        let nominal = self.nominal(g);
        // what the grain before would read next, over the overlap
        target.clear();
        target.extend(
            (0..hop).map(|j| guide((origin + (hop + j) as f64 * self.pitch).round() as i64)),
        );
        let base: Vec<i64> = (0..hop)
            .map(|j| (nominal + j as f64 * self.pitch).round() as i64)
            .collect();
        let score = |delta: i64, every: usize, cand: &mut Vec<f32>| -> f64 {
            cand.clear();
            let mut dot = 0.0f64;
            let mut energy = 0.0f64;
            for j in (0..hop).step_by(every) {
                let b = f64::from(guide(base[j] + delta));
                dot += f64::from(target[j]) * b;
                energy += b * b;
            }
            dot / (energy + 1e-12).sqrt()
        };
        let d = self.tolerance;
        // the natural continuation, where it is inside the tolerance, is what
        // a silence keeps and what a tie keeps
        let natural = (origin + hop as f64 * self.pitch - nominal).round() as i64;
        let mut best = natural.clamp(-d, d);
        let mut top = score(best, DECIMATE, fine);
        let mut delta = -d;
        while delta <= d {
            let s = score(delta, DECIMATE, fine);
            if s > top + 1e-9 {
                top = s;
                best = delta;
            }
            delta += 2;
        }
        let coarse = best;
        let mut top = score(coarse, 1, fine);
        for delta in (coarse - 2).max(-d)..=(coarse + 2).min(d) {
            let s = score(delta, 1, fine);
            if s > top + 1e-9 {
                top = s;
                best = delta;
            }
        }
        best as i32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stretch(pitch: f64) -> Stretch {
        Stretch {
            pitch,
            formants: false,
            rate: 48_000.0,
            real_time: crate::dsp::stretch::RealTimeStretch::Wsola,
        }
    }

    /// The windows of the two grains over any frame sum to one.
    #[test]
    fn two_grains_sum_to_one() {
        let grains = Grains::new(0.0, 0.5, &stretch(1.0));
        for p in [0.0, 17.3, 960.0, 1500.5, 4000.0] {
            let [(g1, j1), (g0, j0)] = grains.over(p);
            assert_eq!(g1, g0 + 1);
            let sum = grains.weight(j1) + grains.weight(j0);
            assert!((sum - 1.0).abs() < 1e-6, "{p}: {sum}");
        }
    }

    /// A grain's middle reads what the region's speed puts there.
    #[test]
    fn a_grain_belongs_where_its_middle_is() {
        let grains = Grains::new(100.0, 0.5, &stretch(1.0));
        let hop = grains.hop() as f64;
        for g in [-1, 0, 3] {
            let middle = (g as f64 + 1.0) * hop;
            let read = grains.position(g, 0, hop);
            assert!((read - (100.0 + middle * 0.5)).abs() < 1e-9);
        }
    }

    /// **A plan is the source's alone**: a block planned twice, and a block
    /// planned after the one before it, slide the same.
    #[test]
    fn a_block_is_planned_from_the_source_alone() {
        let sine = |f: i64| (f as f64 * 2.0 * PI * 220.0 / 48_000.0).sin() as f32;
        let grains = Grains::new(0.0, 0.5, &stretch(1.0));
        let a = grains.plan(3, sine);
        let _ = grains.plan(2, sine);
        let b = grains.plan(3, sine);
        assert_eq!(a, b);
        assert_eq!(a.len(), BLOCK as usize);
        assert!(a.iter().all(|&o| i64::from(o).abs() <= grains.tolerance()));
    }

    /// **A slide finds the phase**: on a sine, every grain's first hop
    /// continues the one before it, within a frame.
    #[test]
    fn a_slide_continues_the_grain_before() {
        let period = 48_000.0 / 220.0;
        let sine = |f: i64| (f as f64 * 2.0 * PI / period).sin() as f32;
        let grains = Grains::new(0.0, 0.7, &stretch(1.0));
        let offsets = grains.plan(1, sine);
        for g in 1..BLOCK as usize {
            let gi = BLOCK + g as i64;
            let before = grains.position(gi - 1, offsets[g - 1], grains.hop() as f64);
            let now = grains.position(gi, offsets[g], 0.0);
            let lag = (now - before).rem_euclid(period);
            let off = lag.min(period - lag);
            assert!(off <= 1.5, "grain {gi} is {off} frames out of phase");
        }
    }
}
