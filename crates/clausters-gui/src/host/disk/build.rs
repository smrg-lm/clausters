//! **A file's summary of an analysis of its own, made**: what a view set to
//! its own transform draws from instead of transforming the samples again
//! at every move (`clausters_core::analysis::spectra`).
//!
//! The answerer finds a file whose summary of the analysis a view asks for
//! is not there ([`super::answer::Answerer::take_builds`]); whoever drives
//! it reads the file a block at a time with the reads it already makes for
//! the answerer ([`Building::next_read`]), folds each block in
//! ([`Building::feed`]), writes what [`Building::finish`] gives beside the
//! file's peaks, and tells the answerer ([`super::answer::Answerer::built`]).
//! A thread of its own does it natively, and a page between its frames, so
//! the same summary is made the same way in both.
//!
//! **It is made whole in memory**, the file it becomes laid out from the
//! first block (the head says where every column goes), each window's
//! column written in place as the samples go by and the levels above folded
//! once at the end. So what it holds is the file it writes, and nothing
//! else; the answerer hands over none larger than
//! [`super::answer::BUILT_BYTES`].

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

/// **A summary being made**, block by block.
pub struct Building {
    order: BuildOrder,
    accumulator: Accumulator,
    head: Head,
    /// The file it becomes.
    bytes: Vec<u8>,
    /// The next frame to read, and the next finest column to write.
    next: u64,
    column: usize,
}

impl Building {
    /// The making of what `order` names, nothing read yet.
    pub fn new(order: BuildOrder) -> Self {
        let channels = order.layout.channels.max(1);
        let mut accumulator = Accumulator::of(order.analysis, channels);
        accumulator.set_channels(channels);
        let head = Head::of_analysis(order.analysis, order.layout.frames as usize, channels);
        let mut bytes = vec![0u8; head.size() as usize];
        bytes[..Head::BYTES].copy_from_slice(&head.to_bytes());
        Self {
            order,
            accumulator,
            head,
            bytes,
            next: 0,
            column: 0,
        }
    }

    /// What it makes.
    pub fn order(&self) -> &BuildOrder {
        &self.order
    }

    /// **The next block of samples to read**, or `None` once every frame
    /// was read.
    pub fn next_read(&self) -> Option<Need> {
        let layout = &self.order.layout;
        if self.next >= layout.frames {
            return None;
        }
        let frames = BUILD_FRAMES.min(layout.frames - self.next);
        let width = layout.frame_bytes() as u64;
        Some(Need::Read {
            path: Arc::clone(&self.order.source),
            offset: layout.data_offset + self.next * width,
            len: (frames * width) as usize,
            what: What::Samples {
                block: (self.next / BUILD_FRAMES) as usize,
            },
        })
    }

    /// **Folds the block [`Self::next_read`] named in**, as its bytes.
    pub fn feed(&mut self, bytes: &[u8]) {
        let layout = &self.order.layout;
        let channels = layout.channels.max(1);
        let samples = decode(layout, bytes);
        let Self {
            accumulator,
            head,
            bytes,
            column,
            ..
        } = self;
        let mut place = |col: &[u8]| place(head, bytes, column, col);
        for frame in samples.chunks_exact(channels) {
            accumulator.push(|c| frame[c], &mut place);
        }
        self.next += (samples.len() / channels) as u64;
    }

    /// **The file**: the last windows, which reach past the end over
    /// silence, folded in, and every level above the finest folded from the
    /// one below.
    pub fn finish(mut self) -> Vec<u8> {
        let Self {
            accumulator,
            head,
            bytes,
            column,
            ..
        } = &mut self;
        accumulator.finish(&mut |col: &[u8]| place(head, bytes, column, col));
        let bins = head.analysis.bins();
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
        std::mem::take(&mut self.bytes)
    }
}

/// Writes finest column `column` (each channel's bins in turn) where the
/// head says it goes, and counts it.
fn place(head: &Head, bytes: &mut [u8], column: &mut usize, col: &[u8]) {
    let bins = head.analysis.bins();
    if *column < head.lens[0] {
        for (c, channel) in col.chunks_exact(bins).enumerate().take(head.channels) {
            let at = head.offset(c, 0, *column) as usize;
            bytes[at..at + bins].copy_from_slice(channel);
        }
    }
    *column += 1;
}
