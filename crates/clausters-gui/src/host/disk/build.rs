//! **A file's summary of an analysis of its own, made**: what a view set to
//! its own transform draws from instead of transforming the samples again
//! at every move (`clausters_core::analysis::spectra`).
//!
//! The answerer finds a file whose summary of the analysis a view asks for
//! is not there ([`super::answer::Answerer::take_builds`]); whoever drives
//! it splits the finest level into **stretches** of columns ([`stretches`]),
//! reads each stretch's samples a block at a time with the reads it already
//! makes for the answerer ([`Stretch::next_read`]), folds each block in
//! ([`Stretch::feed`]), lays the stretches' columns out as the file and
//! folds the levels above ([`assemble`]), writes it beside the file's peaks,
//! and tells the answerer ([`super::answer::Answerer::built`]). A stretch
//! reads from the first frame of its first window, so the stretches are
//! independent of each other: natively each has a thread, and the summary of
//! a few minutes is made in the time a few seconds of it take one; a page
//! makes them one after another between its frames. The columns are the
//! same however the level is split.
//!
//! **It is made whole in memory**, the columns of every stretch and then
//! the file they are laid out into, so the answerer hands over none larger
//! than [`super::answer::BUILT_BYTES`].

use std::sync::Arc;

use clausters_core::analysis::spectra::{Accumulator, Analysis, Head};
use clausters_core::formats::pcm::Layout;

use super::answer::{Need, What, decode};

/// Frames read and folded at a time: about a second and a half at 48 kHz,
/// a few hundred kilobytes of stereo floats.
pub const BUILD_FRAMES: u64 = 1 << 16;

/// **A summary to be made**: of the file at `source`, laid out as
/// `layout`, of `analysis`, written at `target`.
#[derive(Clone, Debug, PartialEq)]
pub struct BuildOrder {
    pub source: Arc<str>,
    pub target: Arc<str>,
    pub layout: Layout,
    pub analysis: Analysis,
}

/// **A run of the finest level's columns being made**, block by block.
pub struct Stretch {
    layout: Layout,
    source: Arc<str>,
    analysis: Analysis,
    columns: std::ops::Range<usize>,
    accumulator: Accumulator,
    /// The next frame to read, and the frame its reads end at.
    next: u64,
    end: u64,
    /// Whether it ends the level, its last windows reaching past the end
    /// of the file over silence.
    last: bool,
    /// Its columns so far, each channel's bins in turn.
    out: Vec<u8>,
}

/// **The finest level of what `order` names, split into `n` stretches**
/// of about as many columns each (one at least).
pub fn stretches(order: &BuildOrder, n: usize) -> Vec<Stretch> {
    let channels = order.layout.channels.max(1);
    let frames = order.layout.frames as usize;
    let len = order.analysis.level_lens(frames)[0];
    let n = n.clamp(1, len.max(1));
    let each = len.div_ceil(n);
    (0..len)
        .step_by(each.max(1))
        .map(|first| {
            let columns = first..(first + each).min(len);
            let analysis = order.analysis;
            let start = (columns.start * analysis.base * analysis.hop) as u64;
            let last = columns.end == len;
            // the last window of the stretch ends a window after it starts
            let windows = columns.len() * analysis.base;
            let reach = start + ((windows - 1) * analysis.hop + analysis.window) as u64;
            let mut accumulator = Accumulator::of(analysis, channels);
            accumulator.set_channels(channels);
            Stretch {
                layout: order.layout.clone(),
                source: Arc::clone(&order.source),
                analysis,
                columns,
                accumulator,
                next: start,
                end: if last {
                    order.layout.frames
                } else {
                    reach.min(order.layout.frames)
                },
                last,
                out: Vec::new(),
            }
        })
        .collect()
}

impl Stretch {
    /// **The next block of samples to read**, or `None` once every frame
    /// of the stretch was read.
    pub fn next_read(&self) -> Option<Need> {
        if self.next >= self.end {
            return None;
        }
        let frames = BUILD_FRAMES.min(self.end - self.next);
        let width = self.layout.frame_bytes() as u64;
        Some(Need::Read {
            path: Arc::clone(&self.source),
            offset: self.layout.data_offset + self.next * width,
            len: (frames * width) as usize,
            what: What::Samples {
                block: (self.next / BUILD_FRAMES) as usize,
            },
        })
    }

    /// **Folds the block [`Self::next_read`] named in**, as its bytes.
    pub fn feed(&mut self, bytes: &[u8]) {
        let channels = self.layout.channels.max(1);
        let samples = decode(&self.layout, bytes);
        let Self {
            accumulator, out, ..
        } = self;
        for frame in samples.chunks_exact(channels) {
            accumulator.push(|c| frame[c], &mut |col: &[u8]| out.extend_from_slice(col));
        }
        self.next += (samples.len() / channels) as u64;
    }

    /// Frames read, and frames it reads in all.
    pub fn progress(&self) -> (u64, u64) {
        let first = (self.columns.start * self.analysis.base * self.analysis.hop) as u64;
        (
            self.next.saturating_sub(first),
            self.end.saturating_sub(first),
        )
    }

    /// **Its columns**, the last stretch's windows past the end of the file
    /// folded in over silence: as many as it was split to make.
    pub fn finish(mut self) -> Vec<u8> {
        if self.last {
            let Self {
                accumulator, out, ..
            } = &mut self;
            accumulator.finish(&mut |col: &[u8]| out.extend_from_slice(col));
        }
        let size = self.columns.len() * self.layout.channels.max(1) * self.analysis.bins();
        self.out.resize(size, 0);
        self.out
    }
}

/// **The file of what `order` names** from its stretches' columns, in
/// order: each column laid where the head says it goes, and every level
/// above the finest folded from the one below.
pub fn assemble(order: &BuildOrder, stretches: Vec<Vec<u8>>) -> Vec<u8> {
    let channels = order.layout.channels.max(1);
    let head = Head::of_analysis(order.analysis, order.layout.frames as usize, channels);
    let mut bytes = vec![0u8; head.size() as usize];
    bytes[..Head::BYTES].copy_from_slice(&head.to_bytes());
    let bins = head.analysis.bins();
    let columns = stretches
        .iter()
        .flat_map(|s| s.chunks_exact(channels * bins));
    for (k, col) in columns.enumerate().take(head.lens[0]) {
        for (c, channel) in col.chunks_exact(bins).enumerate() {
            let at = head.offset(c, 0, k) as usize;
            bytes[at..at + bins].copy_from_slice(channel);
        }
    }
    let mut pair = vec![0u8; bins];
    for c in 0..head.channels {
        for level in 1..head.lens.len() {
            for k in 0..head.lens[level] {
                pair.fill(0);
                for j in [2 * k, 2 * k + 1] {
                    if j < head.lens[level - 1] {
                        let at = head.offset(c, level - 1, j) as usize;
                        for (p, m) in pair.iter_mut().zip(&bytes[at..at + bins]) {
                            *p = (*p).max(*m);
                        }
                    }
                }
                let at = head.offset(c, level, k) as usize;
                bytes[at..at + bins].copy_from_slice(&pair);
            }
        }
    }
    bytes
}
