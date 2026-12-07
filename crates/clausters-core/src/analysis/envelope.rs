//! **The envelope of a span of a file**, read off the peaks it already has:
//! the loudest magnitude of each bucket of frames over every channel, and
//! what an editor asks of it -- the span's peak, where it is silent and
//! where something starts.
//!
//! The peaks of a file are measured once, when it is opened or made
//! ([`super::peaks::measure`]), and kept beside it; their base level holds the
//! lowest and the highest sample of every bucket of frames, so the loudest
//! magnitude of a bucket is exact, and a span read through them is exact but
//! for the buckets its two edges cut, which are counted whole. That is what a
//! normalize, a strip of silence and a split at the onsets read, at the
//! resolution of a bucket (a few milliseconds) and without reading a sample.
//!
//! **An onset** is where the envelope rises by `rise` decibels over the
//! quietest it has been in the buckets just before, from above a floor: the
//! amplitude-envelope detector of the field's "split at transients", which
//! finds the attack of a note or a hit and does not need the samples' spectrum.

use super::peaks::MultiPyramid;

/// **A span's envelope**: the loudest magnitude over every channel, one value
/// per `step` frames from frame `start`.
#[derive(Clone, Debug, PartialEq)]
pub struct Envelope {
    /// The frame the first value begins at.
    pub start: f64,
    /// How many frames one value covers.
    pub step: f64,
    /// The values, each the loudest magnitude of its frames.
    pub values: Vec<f32>,
}

/// How many buckets before an onset its rise is measured against.
const LOOK_BACK: usize = 8;

impl Envelope {
    /// **The envelope of frames `[from, to)`** of the file `peaks` summarizes,
    /// at its base bucket.
    pub fn of(peaks: &MultiPyramid, from: f64, to: f64) -> Envelope {
        let base = peaks
            .channel(0)
            .and_then(|p| p.level_bucket(0))
            .unwrap_or(1)
            .max(1) as f64;
        let first = (from.max(0.0) / base).floor();
        let mut values = Vec::new();
        let mut at = first * base;
        while at < to {
            let loudest = (0..peaks.num_channels())
                .filter_map(|c| peaks.channel(c)?.column(0, at, at + base))
                .map(|(lo, hi)| lo.abs().max(hi.abs()))
                .fold(0.0f32, f32::max);
            values.push(loudest);
            at += base;
        }
        Envelope {
            start: first * base,
            step: base,
            values,
        }
    }

    /// The loudest magnitude of the span.
    pub fn peak(&self) -> f32 {
        self.values.iter().copied().fold(0.0, f32::max)
    }

    /// **Where it is silent**: the runs of buckets whose loudest magnitude is
    /// under `threshold`, at least `shortest` frames long, as `[from, to)`
    /// frames.
    pub fn silences(&self, threshold: f32, shortest: f64) -> Vec<(f64, f64)> {
        let mut out = Vec::new();
        let mut run: Option<usize> = None;
        for (i, v) in self
            .values
            .iter()
            .chain(std::iter::once(&f32::INFINITY))
            .enumerate()
        {
            match (run, *v < threshold) {
                (None, true) => run = Some(i),
                (Some(from), false) => {
                    let (a, b) = (self.at(from), self.at(i));
                    if b - a >= shortest {
                        out.push((a, b));
                    }
                    run = None;
                }
                _ => {}
            }
        }
        out
    }

    /// **Where something starts**: each bucket louder than the one before it
    /// that rises `rise` decibels over the quietest of the few before it and
    /// stands above
    /// `floor`, no two closer than `gap` frames, as the frame it begins at.
    pub fn onsets(&self, rise: f32, floor: f32, gap: f64) -> Vec<f64> {
        let factor = 10f32.powf(rise / 20.0);
        let mut out: Vec<f64> = Vec::new();
        for (i, v) in self.values.iter().enumerate().skip(1) {
            if *v < floor {
                continue;
            }
            // a rising edge: louder than the bucket before it
            if *v <= self.values[i - 1] {
                continue;
            }
            let back = &self.values[i.saturating_sub(LOOK_BACK)..i];
            let quietest = back.iter().copied().fold(f32::INFINITY, f32::min);
            if *v < quietest.max(f32::EPSILON) * factor {
                continue;
            }
            let at = self.at(i);
            if out.last().is_none_or(|last| at - last >= gap) {
                out.push(at);
            }
        }
        out
    }

    /// The frame value `i` begins at.
    fn at(&self, i: usize) -> f64 {
        self.start + i as f64 * self.step
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Silence, a burst, silence, a burst: two buckets of 64 each.
    fn bursts() -> MultiPyramid {
        let mut samples = vec![0.0f32; 64 * 32];
        for burst in [8, 20] {
            for s in &mut samples[burst * 64..(burst + 4) * 64] {
                *s = 0.5;
            }
        }
        samples[21 * 64] = -0.8;
        MultiPyramid::build_interleaved(&samples, 1, 64)
    }

    /// **The peak, the silences and the onsets of a span.**
    #[test]
    fn an_envelope_finds_its_peak_its_silences_and_its_onsets() {
        let e = Envelope::of(&bursts(), 0.0, 64.0 * 32.0);
        assert_eq!(e.values.len(), 32);
        assert_eq!(e.peak(), 0.8);
        assert_eq!(
            e.silences(0.01, 64.0 * 4.0),
            vec![
                (0.0, 8.0 * 64.0),
                (12.0 * 64.0, 20.0 * 64.0),
                (24.0 * 64.0, 32.0 * 64.0)
            ]
        );
        assert_eq!(
            e.onsets(12.0, 0.05, 64.0 * 2.0),
            vec![8.0 * 64.0, 20.0 * 64.0]
        );
        // a span read from inside: its first value is its bucket's
        let inside = Envelope::of(&bursts(), 9.0 * 64.0 + 10.0, 12.0 * 64.0);
        assert_eq!(inside.start, 9.0 * 64.0);
        assert_eq!(inside.peak(), 0.5);
    }
}
