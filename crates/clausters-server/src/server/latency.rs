//! How long a sound takes from the engine to the ear, and from the microphone
//! to the engine.
//!
//! Someone who plays along with what they hear plays late against the
//! engine's clock by both: a sample is heard some time after its block was
//! computed, and what is played on hearing it reaches the engine's input
//! buses some time after it sounded. A recording lines up with what was
//! playing when it is read from **the sum of the two** on, the round trip.
//!
//! Neither is a constant of the program. Each device callback states when its
//! first frame is to be heard, or was captured, so the instant frame 0 of
//! each stream falls on is a line through those stamps, estimated as the
//! device's own epoch is ([`EpochFilter`]). What joins the two axes is the
//! engine's: how many frames after a captured one's own index it was read
//! into the input buses ([`Latency::read_behind`]), which a callback that
//! came late, or a ring that ran dry, moves.
//!
//! What a converter adds and does not report is in neither figure.

use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};

use crate::server::device_epoch::{DeviceEpoch, EpochFilter};

/// No captured frame has been read yet.
const NONE: i64 = i64::MIN;

/// The figures, shared by the two device callbacks, the engine and the
/// network thread. Cloning shares them; every write is one atomic store.
#[derive(Clone, Debug)]
pub struct Latency {
    /// The instant the engine's sample 0 is heard at.
    heard: DeviceEpoch,
    /// The instant frame 0 of the input stream was captured at.
    captured: DeviceEpoch,
    /// The engine's sample a captured frame is read at, less the frame's own
    /// index.
    behind: Arc<AtomicI64>,
}

impl Default for Latency {
    fn default() -> Self {
        Self {
            heard: DeviceEpoch::default(),
            captured: DeviceEpoch::default(),
            behind: Arc::new(AtomicI64::new(NONE)),
        }
    }
}

impl Latency {
    /// The instant the engine's sample 0 is heard at, as the output callback
    /// states it.
    pub fn heard(&self) -> &DeviceEpoch {
        &self.heard
    }

    /// The instant frame 0 of the input was captured at, as the input
    /// callback states it.
    pub fn captured(&self) -> &DeviceEpoch {
        &self.captured
    }

    /// The engine read captured frame `frame` at its sample `sample`.
    pub fn read_at(&self, sample: u64, frame: u64) {
        self.behind
            .store(sample as i64 - frame as i64, Ordering::Relaxed);
    }

    /// How many samples after its own index a captured frame is read, once
    /// one has been.
    pub fn read_behind(&self) -> Option<i64> {
        let behind = self.behind.load(Ordering::Relaxed);
        (behind != NONE).then_some(behind)
    }

    /// Seconds from a sample's block to its being heard, over the device's
    /// own epoch. `None` where no output callback states it.
    pub fn output(&self, device: Option<f64>) -> Option<f64> {
        Some((self.heard.get()? - device?).max(0.0))
    }

    /// Seconds from a sound at the input to the block that reads it. `None`
    /// with no input, or before its first frame is read.
    pub fn input(&self, device: Option<f64>, rate: f64) -> Option<f64> {
        let behind = self.read_behind()? as f64 / rate;
        Some((device? - self.captured.get()? + behind).max(0.0))
    }
}

/// The input callback's side: how many frames have gone into the ring, and
/// the line through their capture stamps.
#[derive(Debug, Default)]
pub struct Capture {
    pushed: u64,
    filter: EpochFilter,
}

impl Capture {
    /// Takes a callback's stamp: its first frame was captured at Unix time
    /// `stamp`, and it brings `frames` of them.
    pub fn stamp(&mut self, latency: &Latency, stamp: f64, frames: usize, rate: f64) {
        let period = frames as f64 / rate;
        let epoch = self.filter.observe(stamp, self.pushed, rate, period);
        latency.captured.publish(epoch);
    }

    /// `taken` of the callback's `frames` went into the ring. A dropped frame
    /// has no index, so the line starts over after one.
    pub fn pushed(&mut self, taken: usize, frames: usize) {
        self.pushed += taken as u64;
        if taken < frames {
            self.filter = EpochFilter::new();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: f64 = 48_000.0;

    #[test]
    fn the_round_trip_is_what_a_heard_sample_takes_to_come_back() {
        let latency = Latency::default();
        assert_eq!(latency.output(Some(100.0)), None);
        assert_eq!(latency.input(Some(100.0), RATE), None);
        // sample 0 computed at 100 s and heard 10 ms later; the input's frame
        // 0 captured at 101 s and read 2 ms and a second after
        latency.heard().publish(100.010);
        latency.captured().publish(101.0);
        latency.read_at(48_000 + 96, 0);
        let (out, back) = (
            latency.output(Some(100.0)).unwrap(),
            latency.input(Some(100.0), RATE).unwrap(),
        );
        assert!((out - 0.010).abs() < 1e-9, "{out}");
        assert!((back - 0.002).abs() < 1e-9, "{back}");
    }

    #[test]
    fn a_dropped_frame_starts_the_capture_line_over() {
        let latency = Latency::default();
        let mut capture = Capture::default();
        capture.stamp(&latency, 10.0, 480, RATE);
        capture.pushed(480, 480);
        capture.stamp(&latency, 10.010, 480, RATE);
        assert!((latency.captured().get().unwrap() - 10.0).abs() < 1e-6);
        // half of it did not fit: what follows sits 5 ms later on its index
        capture.pushed(240, 480);
        capture.stamp(&latency, 10.020, 480, RATE);
        assert!((latency.captured().get().unwrap() - 10.005).abs() < 1e-6);
    }
}
