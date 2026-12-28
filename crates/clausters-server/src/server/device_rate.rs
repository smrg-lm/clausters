//! **How fast the device really runs**: the rate the card takes samples at,
//! measured against the system's clock.
//!
//! The engine computes at one rate, the one it was started at, and every
//! conversion between time and samples goes by it. The card's crystal is
//! never exactly there: it is off by some parts per million, which is the
//! difference `/server_status.reply` says between its two rates.
//!
//! It is measured where the counter moves, in the audio callback, as scsynth
//! measures it: a **delay-locked loop** over the instants the callbacks come
//! at. The loop predicts when the next one is due, and what it misses by
//! corrects the instant it predicts and, far more slowly, the time a sample
//! takes. That second one is the rate, and the wake-up jitter of the callback
//! thread, a thousand times what is measured, is filtered out of it.

use clausters_core::timing::clocksync::MAX_DRIFT_PPM;

use crate::server::device_epoch::Published;

/// The loop's bandwidth in hertz, scsynth's: a change of the card's speed is
/// followed in some tens of seconds, and a callback's jitter is not.
const BANDWIDTH: f64 = 0.012;

/// How long the instants are only averaged, in seconds, before the loop
/// measures a rate. A loop started on one late callback takes that lateness
/// for a drift, and says a rate several hertz off for half a minute.
const SETTLE: f64 = 2.0;

/// How many times the usual miss of a prediction is no jitter any more.
const OUTLIER: f64 = 4.0;

/// The least of what is no jitter, in seconds.
const LEAST_OUTLIER: f64 = 2e-3;

/// How long the instants may stay off the prediction, in seconds, before they
/// are where the counter is now: an xrun that paused it, a stream suspended,
/// a wall clock set to another time.
const LOST: f64 = 0.5;

/// The loop, on the thread that computes the blocks: plain arithmetic, with
/// no allocation and no lock.
#[derive(Clone, Debug)]
pub struct RateMeter {
    /// The engine's rate.
    rate: f64,
    /// Seconds a frame takes, as measured.
    frame: f64,
    /// The first instant observed, which the others are counted from: in Unix
    /// seconds a double has no room for what one callback corrects.
    origin: Option<f64>,
    /// `(the frame last observed, the instant the loop puts it at)`.
    at: Option<(u64, f64)>,
    /// How many instants were averaged, and since when, while it settles.
    settling: Option<(f64, u32)>,
    /// How far an instant usually falls from its prediction, in seconds.
    miss: f64,
    /// Since when every instant has been off the prediction.
    off: Option<f64>,
    out: Published,
}

impl RateMeter {
    /// Over an engine that runs at `rate`, what it measures published in
    /// `out`.
    pub fn new(rate: f64, out: Published) -> Self {
        Self {
            rate,
            frame: 1.0 / rate,
            origin: None,
            at: None,
            settling: None,
            miss: 0.01,
            off: None,
            out,
        }
    }

    /// Takes one callback: `frame`, a count that never goes back, is being
    /// handed to the device at `stamp`, in seconds of the system's clock.
    pub fn observe(&mut self, stamp: f64, frame: u64) {
        let stamp = stamp - *self.origin.get_or_insert(stamp);
        let Some((last, instant)) = self.at else {
            return self.start(stamp, frame);
        };
        let frames = frame.saturating_sub(last) as f64;
        if frames == 0.0 {
            return;
        }
        let due = instant + frames * self.frame;
        let error = stamp - due;
        let span = frames / self.rate;
        let bound = (OUTLIER * self.miss).max(LEAST_OUTLIER);
        self.miss += span.min(1.0) * (error.abs().min(bound) - self.miss);
        if error.abs() > bound {
            // one callback that came late says nothing of the rate; all of
            // them from here on say the counter stood still
            let since = *self.off.get_or_insert(stamp);
            if !(0.0..LOST).contains(&(stamp - since)) {
                return self.start(stamp, frame);
            }
            self.at = Some((frame, due));
            return;
        }
        self.off = None;
        if let Some((since, seen)) = &mut self.settling {
            *seen += 1;
            self.at = Some((frame, due + error / f64::from(*seen)));
            if stamp - *since >= SETTLE {
                self.settling = None;
            }
            return;
        }
        // a long time between two callbacks is no reason to follow them more
        let turn = (std::f64::consts::TAU * BANDWIDTH * span).min(0.1);
        self.at = Some((frame, due + std::f64::consts::SQRT_2 * turn * error));
        let nominal = 1.0 / self.rate;
        let drift = nominal * MAX_DRIFT_PPM * 1e-6;
        self.frame =
            (self.frame + turn * turn * error / frames).clamp(nominal - drift, nominal + drift);
        self.out.publish(1.0 / self.frame);
    }

    /// The instants are averaged from this one on; the rate measured stands.
    fn start(&mut self, stamp: f64, frame: u64) {
        self.at = Some((frame, stamp));
        self.settling = Some((stamp, 1));
        self.off = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: f64 = 48_000.0;
    const FRAMES: u64 = 1024;
    const START: f64 = 1_800_000_000.0;

    /// Wake-up delays in seconds, deterministic and irregular (0 to ~3 ms).
    fn jitter(i: u64) -> f64 {
        ((i * 7919) % 31) as f64 * 1e-4
    }

    /// What is published after each of `seconds` of callbacks of a card that
    /// runs at `card`, each instant moved by `moved(i)`.
    fn measured(card: f64, frames: u64, seconds: f64, moved: impl Fn(u64) -> f64) -> Vec<f64> {
        let out = Published::default();
        let mut meter = RateMeter::new(RATE, out.clone());
        (0..(seconds * RATE) as u64 / frames)
            .map(|i| {
                let frame = i * frames;
                meter.observe(START + frame as f64 / card + moved(i), frame);
                out.get().unwrap_or(RATE)
            })
            .collect()
    }

    #[test]
    fn the_card_s_own_rate_is_measured_through_the_jitter() {
        for ppm in [-200.0, -30.0, 0.0, 55.0, 400.0] {
            let card = RATE * (1.0 + ppm * 1e-6);
            let said = measured(card, FRAMES, 120.0, jitter);
            let error = said.last().unwrap() - card;
            assert!(error.abs() < 0.3, "{ppm} ppm: {error} Hz off");
        }
    }

    /// A rate is never said that is only the first callbacks' lateness.
    #[test]
    fn it_starts_from_the_engine_s_rate_and_does_not_swing() {
        let said = measured(
            RATE,
            FRAMES,
            60.0,
            |i| if i == 0 { 0.02 } else { jitter(i) },
        );
        assert_eq!(said[0], RATE);
        let worst = said.iter().map(|r| (r - RATE).abs()).fold(0.0, f64::max);
        assert!(worst < 2.0, "{worst} Hz off");
    }

    /// Blocks that come sixteen at a time, as a page's do over a large
    /// buffer of the system's.
    #[test]
    fn blocks_that_come_in_bursts_are_measured_too() {
        let card = RATE * (1.0 + 50e-6);
        let burst = |i: u64| ((i / 16 * 16) as f64 - i as f64) * 128.0 / card + jitter(i / 16);
        let said = measured(card, 128, 120.0, burst);
        let error = said.last().unwrap() - card;
        assert!(error.abs() < 0.3, "{error} Hz off");
    }

    /// The counter standing still, or the clock set to another time, is no
    /// change of the card's rate.
    #[test]
    fn a_gap_is_no_drift() {
        let card = RATE * (1.0 + 30e-6);
        for gap in [0.04, 0.3, 20.0, -3600.0] {
            let half = 60 * RATE as u64 / FRAMES;
            let moved = |i: u64| jitter(i) + if i > half { gap } else { 0.0 };
            let said = measured(card, FRAMES, 120.0, moved);
            let worst = said[half as usize..]
                .iter()
                .map(|r| (r - card).abs())
                .fold(0.0, f64::max);
            assert!(worst < 1.0, "a gap of {gap} s: {worst} Hz off");
        }
    }

    /// One callback that came late moves nothing.
    #[test]
    fn a_late_callback_is_left_out() {
        let late = |i: u64| jitter(i) + if i % 700 == 699 { 0.03 } else { 0.0 };
        let said = measured(RATE, FRAMES, 120.0, late);
        let worst = said.iter().map(|r| (r - RATE).abs()).fold(0.0, f64::max);
        assert!(worst < 1.0, "{worst} Hz off");
    }
}
