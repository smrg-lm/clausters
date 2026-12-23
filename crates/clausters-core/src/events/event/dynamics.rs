//! **What a dynamic is worth**, on the two scales a level is said on.
//!
//! An amplitude is what a synth is played at: a page's notes add up, so an
//! `f` is well under one. A MIDI velocity is a keyboard's own scale, where an
//! `f` is three quarters of the way up. `velocity / 127`
//! ([`super::amp_of_velocity`]) is how a velocity is heard as an amplitude,
//! and is no reading of either as a dynamic: read so, every note a file holds
//! is `ff`. A dynamic is the same mark on both, and what lies between two of
//! them on one scale lies between them on the other.
//!
//! The velocities are the ones notation software usually plays a dynamic at,
//! about sixteen apart, an unmarked `mf` at 80.

/// The dynamics from the softest: a name, its amplitude and its velocity.
///
/// The amplitudes are a factor of about 1.45 apart, centred so that an
/// unmarked page and an `mf` one sound the same.
pub const DYNAMICS: [(&str, f64, f64); 8] = [
    ("ppp", 0.02, 16.0),
    ("pp", 0.035, 33.0),
    ("p", 0.05, 49.0),
    ("mp", 0.08, 64.0),
    ("mf", 0.12, 80.0),
    ("f", 0.17, 96.0),
    ("ff", 0.25, 112.0),
    ("fff", 0.36, 127.0),
];

/// **The two scales side by side**: the amplitude and the velocity of each
/// dynamic known on both, rising.
#[derive(Debug, Clone, PartialEq)]
pub struct Scale(Vec<(f64, f64)>);

impl Default for Scale {
    fn default() -> Self {
        Self::of(DYNAMICS.iter().map(|(name, amp, _)| (*name, *amp)))
    }
}

impl Scale {
    /// The scale of a reading whose dynamics are worth these amplitudes. A
    /// name with no velocity of its own says nothing here, and neither does
    /// one that is no louder than a softer one.
    pub fn of<'a>(dynamics: impl IntoIterator<Item = (&'a str, f64)>) -> Self {
        let mut pairs: Vec<(f64, f64)> = dynamics
            .into_iter()
            .filter(|(_, amp)| *amp > 0.0)
            .filter_map(|(name, amp)| {
                let known = DYNAMICS.iter().find(|(known, ..)| *known == name)?;
                Some((amp, known.2))
            })
            .collect();
        pairs.sort_by(|a, b| a.1.total_cmp(&b.1));
        let mut rising: Vec<(f64, f64)> = Vec::with_capacity(pairs.len());
        for pair in pairs {
            if rising.last().is_none_or(|last| pair.0 > last.0) {
                rising.push(pair);
            }
        }
        Self(rising)
    }

    /// The velocity, `0..=127` and whole or not, a note played at `amp` is
    /// struck at.
    #[must_use]
    pub fn velocity_of(&self, amp: f64) -> f64 {
        let (Some(first), Some(last)) = (self.0.first(), self.0.last()) else {
            return (amp * 127.0).clamp(0.0, 127.0);
        };
        if amp <= first.0 {
            return (amp / first.0 * first.1).max(0.0);
        }
        self.0
            .windows(2)
            .find(|pair| amp <= pair[1].0)
            .map_or(last.1, |pair| {
                let ((a, low), (b, high)) = (pair[0], pair[1]);
                low + (high - low) * (amp / a).ln() / (b / a).ln()
            })
    }

    /// The amplitude a note struck at `velocity` is played at: the inverse of
    /// [`velocity_of`](Self::velocity_of), up to the loudest dynamic.
    #[must_use]
    pub fn amp_of(&self, velocity: f64) -> f64 {
        let (Some(first), Some(last)) = (self.0.first(), self.0.last()) else {
            return super::amp_of_velocity(velocity);
        };
        if velocity <= first.1 {
            return (velocity / first.1 * first.0).max(0.0);
        }
        self.0
            .windows(2)
            .find(|pair| velocity <= pair[1].1)
            .map_or(last.0, |pair| {
                let ((a, low), (b, high)) = (pair[0], pair[1]);
                a * (b / a).powf((velocity - low) / (high - low))
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// **A dynamic is itself on both scales**, and every velocity is an
    /// amplitude that comes back as it.
    #[test]
    fn a_velocity_and_an_amplitude_are_the_same_dynamic() {
        let scale = Scale::default();
        for (name, amp, velocity) in DYNAMICS {
            assert!((scale.velocity_of(amp) - velocity).abs() < 1e-9, "{name}");
            assert!((scale.amp_of(velocity) - amp).abs() < 1e-9, "{name}");
        }
        let mut last = 0.0;
        for velocity in 1..=127 {
            let velocity = f64::from(velocity);
            let amp = scale.amp_of(velocity);
            assert!(amp > last, "louder at {velocity}");
            assert!((scale.velocity_of(amp) - velocity).abs() < 1e-9);
            last = amp;
        }
        assert_eq!(scale.velocity_of(0.0), 0.0);
        assert_eq!(scale.velocity_of(1.0), 127.0, "past the loudest");
    }

    /// A reading of its own moves the amplitudes and not the velocities, and
    /// one that names no dynamic known here is `velocity / 127`.
    #[test]
    fn a_reading_s_own_levels_are_its_scale() {
        let own = Scale::of([("p", 0.2), ("f", 0.8), ("sfz", 0.9)]);
        assert!((own.velocity_of(0.8) - 96.0).abs() < 1e-9);
        assert!((own.amp_of(49.0) - 0.2).abs() < 1e-9);
        let none = Scale::of([("loud", 0.5)]);
        assert!((none.velocity_of(0.5) - 63.5).abs() < 1e-9);
        assert!((none.amp_of(127.0) - 1.0).abs() < 1e-9);
    }
}
