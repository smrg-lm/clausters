//! **The summaries of samples with no header, made**: the peaks and the
//! spectral summary a list over them ([`super::long`]) is drawn from, folded a
//! block at a time off the frame, and the samples a message carried written to
//! their file first.
//!
//! The answerer hands over a file the first time a list names it
//! ([`super::answer::Answerer::take_measures`]) and what is asked of the list
//! waits until it is measured ([`super::answer::Answerer::measured`]), since a
//! picture answered from the samples would read all of them. Whoever drives
//! the answerer reads the blocks with the reads it already makes for it.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use clausters_core::analysis::peaks::measure::Measure;
use clausters_core::analysis::spectra::beside_peaks;
use clausters_core::formats::pcm::Layout;

use super::answer::{Need, What, decode};
use super::build::BUILD_FRAMES;
use super::long::Raw;

/// **A file to be measured**: its samples at `source`, laid out as `layout`,
/// its peaks to `peaks`.
#[derive(Clone, Debug)]
pub struct MeasureOrder {
    pub source: Arc<str>,
    pub peaks: Arc<str>,
    pub layout: Layout,
    /// What the list holds of it, the samples to write among it.
    pub raw: Arc<Raw>,
    /// Whether a list still reads the file.
    pub wanted: Arc<AtomicBool>,
    /// Frames measured so far.
    pub read: Arc<AtomicU64>,
}

impl MeasureOrder {
    /// Whether the summaries are still to be made.
    pub fn wanted(&self) -> Result<(), String> {
        match self.wanted.load(Ordering::Acquire) {
            true => Ok(()),
            false => Err("no list reads its file any more".into()),
        }
    }
}

/// **A file being measured**, block by block.
pub struct Measuring<'a> {
    order: &'a MeasureOrder,
    measure: Measure,
}

impl<'a> Measuring<'a> {
    pub fn new(order: &'a MeasureOrder) -> Self {
        Self {
            order,
            measure: Measure::new(order.layout.channels),
        }
    }

    /// The frames of the next block, or `None` once all were measured.
    fn block(&self) -> Option<(u64, u64)> {
        let from = self.measure.frames();
        let frames = BUILD_FRAMES.min(self.order.layout.frames.saturating_sub(from));
        (frames > 0).then_some((from, frames))
    }

    /// **The next block of samples to read**, or `None` once every frame was.
    pub fn next_read(&self) -> Option<Need> {
        let (from, frames) = self.block()?;
        let width = self.order.layout.frame_bytes() as u64;
        Some(Need::Read {
            path: Arc::clone(&self.order.source),
            offset: self.order.layout.data_offset + from * width,
            len: (frames * width) as usize,
            what: What::Samples {
                block: (from / BUILD_FRAMES) as usize,
            },
        })
    }

    /// Folds the block [`Self::next_read`] named in, as its bytes.
    pub fn feed(&mut self, bytes: &[u8]) {
        self.push(&decode(&self.order.layout, bytes));
    }

    /// Folds the next block in out of `samples`, all there are; `false` once
    /// every frame was.
    pub fn feed_held(&mut self, samples: &[f32]) -> bool {
        let Some((from, frames)) = self.block() else {
            return false;
        };
        let channels = self.order.layout.channels.max(1);
        let from = from as usize * channels;
        let Some(block) = samples.get(from..from + frames as usize * channels) else {
            return false;
        };
        self.push(block);
        true
    }

    fn push(&mut self, block: &[f32]) {
        self.measure.push(block);
        self.order
            .read
            .store(self.measure.frames(), Ordering::Relaxed);
    }

    /// **The summaries, as the files to write**: the peaks and, beside them,
    /// the spectral summary.
    pub fn finish(self) -> Result<Vec<(String, Vec<u8>)>, String> {
        let peaks = self.order.peaks.to_string();
        let (pyramid, spectral) = self.measure.finish().ok_or("a file of no frames")?;
        let beside = spectral.map(|s| (beside_peaks(&peaks), s.to_bytes()));
        Ok(std::iter::once((peaks, pyramid.to_bytes()))
            .chain(beside)
            .collect())
    }
}
