//! Sample-clock tracking model: `sample(t) = a + b*t` by least squares.
//!
//! The value/time half of locking a client clock to a server's sample counter
//! over a network transport (the Python client's `UdpSampleClock`, the future
//! TS client alike): anchors are `(local monotonic time, counter)` pairs from
//! `/clock_query` round trips, fitted over a sliding window (a delay-locked
//! loop in spirit). The transport -- sockets, threads, round-trip midpoints -- stays
//! in the host language; this module owns only the model, so every client
//! predicts the same sample from the same anchors.

/// **The furthest a fitted slope may stand from the nominal rate**, in parts
/// per million. A device's crystal is off by tens of ppm and a cheap one by a
/// few hundred; a slope further off than this is not a clock but the noise of
/// the anchors, and extrapolating it costs milliseconds a second.
///
/// The counter a `/clock_query` reads moves in whole device callbacks, which
/// arrive irregularly (steps of a few hundred to a couple of thousand
/// samples), so an anchor is off by up to a callback, some 20 ms. Five
/// anchors over a fifth of a second -- a warmup -- then fit a slope off by
/// several percent, which puts the prediction a hundred milliseconds off
/// three seconds later; bounded, the same anchors are off by their own
/// noise and no more.
pub const MAX_DRIFT_PPM: f64 = 1000.0;

/// Least-squares line `sample(t) = a + b*t` over a sliding anchor window.
///
/// With fewer than two anchors the slope falls back to the nominal rate
/// (anchored at the latest pair); from two on it is the fitted slope, held
/// within [`MAX_DRIFT_PPM`] of the nominal rate and the line put back
/// through the anchors' mean.
#[derive(Clone, Debug)]
pub struct SampleClockModel {
    rate: f64,
    window: usize,
    anchors: Vec<(f64, i64)>,
    a: f64,
    b: f64,
}

impl SampleClockModel {
    /// A model at `nominal_rate` keeping at most `window` anchors (min 1).
    pub fn new(nominal_rate: f64, window: usize) -> Self {
        Self {
            rate: nominal_rate,
            window: window.max(1),
            anchors: Vec::new(),
            a: 0.0,
            b: nominal_rate,
        }
    }

    /// Adds an anchor pair and refits. A finite positive `rate` updates the
    /// nominal rate (the `/clock_query` reply carries it); pass a non-positive value
    /// to keep the current one. **Another rate is another counter**: a server
    /// whose engine was booted again at it counts on from the same second in
    /// its own samples, so the anchors before it say nothing of the line.
    pub fn add_anchor(&mut self, t_local: f64, sample: i64, rate: f64) {
        if rate > 0.0 && rate.is_finite() {
            if rate != self.rate {
                self.anchors.clear();
            }
            self.rate = rate;
        }
        self.anchors.push((t_local, sample));
        if self.anchors.len() > self.window {
            let drop = self.anchors.len() - self.window;
            self.anchors.drain(..drop);
        }
        self.fit();
    }

    fn fit(&mut self) {
        let n = self.anchors.len();
        let (t_ref, s_ref) = *self.anchors.last().expect("fit after push");
        if n < 2 {
            self.b = self.rate;
            self.a = s_ref as f64 - self.rate * t_ref;
            return;
        }
        let inv = 1.0 / n as f64;
        let t_mean = self.anchors.iter().map(|(t, _)| t).sum::<f64>() * inv;
        let s_mean = self.anchors.iter().map(|(_, s)| *s as f64).sum::<f64>() * inv;
        let var: f64 = self.anchors.iter().map(|(t, _)| (t - t_mean).powi(2)).sum();
        let cov: f64 = self
            .anchors
            .iter()
            .map(|(t, s)| (t - t_mean) * (*s as f64 - s_mean))
            .sum();
        let fitted = if var > 0.0 { cov / var } else { self.rate };
        let bound = self.rate * MAX_DRIFT_PPM * 1e-6;
        self.b = fitted.clamp(self.rate - bound, self.rate + bound);
        self.a = s_mean - self.b * t_mean;
    }

    /// The predicted counter at local time `t_local` (nearest sample).
    pub fn sample_at(&self, t_local: f64) -> i64 {
        (self.a + self.b * t_local).round_ties_even() as i64
    }

    /// Inverse: the local time the counter reaches `sample`.
    pub fn local_time_of(&self, sample: i64) -> f64 {
        (sample as f64 - self.a) / self.b
    }

    /// Fitted-slope deviation from the nominal rate, in parts per million.
    pub fn drift_ppm(&self) -> f64 {
        (self.b / self.rate - 1.0) * 1e6
    }

    /// Local-time span covered by the current anchor window (0 below two).
    pub fn span(&self) -> f64 {
        match (self.anchors.first(), self.anchors.last()) {
            (Some((t0, _)), Some((t1, _))) if self.anchors.len() >= 2 => t1 - t0,
            _ => 0.0,
        }
    }

    /// The nominal (or last reported) sample rate.
    pub fn rate(&self) -> f64 {
        self.rate
    }

    /// Fitted intercept `a` (samples at local time 0).
    pub fn intercept(&self) -> f64 {
        self.a
    }

    /// Fitted slope `b` (samples per local second).
    pub fn slope(&self) -> f64 {
        self.b
    }

    /// Number of anchors currently in the window.
    pub fn len(&self) -> usize {
        self.anchors.len()
    }

    pub fn is_empty(&self) -> bool {
        self.anchors.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recovers_a_clean_line() {
        let mut m = SampleClockModel::new(48_000.0, 64);
        for i in 0..6 {
            let t = i as f64 * 0.05;
            m.add_anchor(t, (1000.0 + 48_000.0 * t).round() as i64, 48_000.0);
        }
        assert!((m.sample_at(1.0) - (1000 + 48_000)).abs() <= 1);
        assert!(m.drift_ppm().abs() < 1.0);
        assert!((m.local_time_of(1000 + 24_000) - 0.5).abs() < 1e-6);
    }

    #[test]
    fn measures_crystal_drift() {
        let mut m = SampleClockModel::new(48_000.0, 64);
        for i in 0..10 {
            let t = i as f64 * 0.1;
            m.add_anchor(t, (1000.0 + 48_010.0 * t).round() as i64, 48_000.0);
        }
        assert!((m.drift_ppm() - 208.3).abs() < 2.0);
        assert!((m.span() - 0.9).abs() < 1e-6);
    }

    /// **Anchors read off a counter that moves in device callbacks** fit
    /// no slope past the bound: five over a fifth of a second, each up to a
    /// callback behind, still predict three seconds later within the noise
    /// of one anchor.
    #[test]
    fn a_counter_moving_in_callbacks_fits_no_slope_past_the_bound() {
        let mut m = SampleClockModel::new(48_000.0, 64);
        // how far behind the true count each read is, in samples: what a
        // counter advanced by irregular callbacks reads between them
        let behind = [0.0, 1000.0, 200.0, 1900.0, 100.0];
        for (i, lag) in behind.iter().enumerate() {
            let t = i as f64 * 0.05;
            m.add_anchor(t, (48_000.0 * t - lag).round() as i64, 48_000.0);
        }
        assert!(
            m.drift_ppm().abs() <= MAX_DRIFT_PPM + 1e-6,
            "{}",
            m.drift_ppm()
        );
        let off = (m.sample_at(3.0) - 3 * 48_000).abs() as f64 / 48_000.0;
        assert!(off < 0.045, "{off} s off three seconds on");
    }

    /// **A server booted again at another rate** is followed from its first
    /// anchor there: the seconds go on and the samples are the new ones.
    #[test]
    fn another_rate_starts_the_line_again() {
        let mut m = SampleClockModel::new(48_000.0, 64);
        for i in 0..5 {
            m.add_anchor(f64::from(i), i64::from(i) * 48_000, 48_000.0);
        }
        m.add_anchor(5.0, 5 * 96_000, 96_000.0);
        assert_eq!((m.rate(), m.len()), (96_000.0, 1));
        assert_eq!(m.sample_at(6.0), 6 * 96_000);
        m.add_anchor(6.0, 6 * 96_000, 96_000.0);
        assert_eq!(m.sample_at(7.0), 7 * 96_000);
    }

    #[test]
    fn single_anchor_falls_back_to_nominal_rate() {
        let mut m = SampleClockModel::new(48_000.0, 64);
        m.add_anchor(2.0, 96_000, 48_000.0);
        assert_eq!(m.slope(), 48_000.0);
        assert_eq!(m.sample_at(3.0), 96_000 + 48_000);
    }

    #[test]
    fn window_slides() {
        let mut m = SampleClockModel::new(48_000.0, 4);
        for i in 0..10 {
            m.add_anchor(i as f64, i * 48_000, 48_000.0);
        }
        assert_eq!(m.len(), 4);
        assert!((m.span() - 3.0).abs() < 1e-9);
    }
}
