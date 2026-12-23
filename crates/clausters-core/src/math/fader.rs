//! **A fader's law**: where a linear gain stands along a fader's travel.
//!
//! A gain drawn linearly spends half its travel on the last six decibels and
//! leaves everything quieter than -20 dB a tenth of it at the foot. A mixing
//! fader is even **in decibels** where a mix is made, around unity, gives a
//! decibel less room the further down it is, and ends in silence, which no
//! scale of decibels reaches.
//!
//! The law is a line through a few marks ([`MARKS`]), each with the room it
//! has from the foot, so a decibel takes the same travel all the way from -10
//! dB up to the top, whatever the top is. Under the last mark the travel is
//! linear in the gain itself, which is what brings it to silence. The two
//! directions read the one table, so a handle is drawn where a drag would
//! have to leave it.

use crate::analysis::measure::amplitude_of_db;

/// **The law's marks**: a level in decibels and its distance from the foot,
/// in the room one decibel has around unity. Above the last mark every decibel
/// goes on taking one.
const MARKS: [(f32, f32); 3] = [(-60.0, 2.0), (-30.0, 9.5), (-10.0, 19.5)];

/// How far from the foot a gain stands, in [`MARKS`]' unit.
fn room(gain: f32) -> f32 {
    let (foot_db, foot) = MARKS[0];
    let least = amplitude_of_db(foot_db);
    if gain <= least {
        return foot * gain.max(0.0) / least;
    }
    let db = 20.0 * gain.log10();
    for pair in MARKS.windows(2) {
        let ((lo, from), (hi, to)) = (pair[0], pair[1]);
        if db <= hi {
            return from + (db - lo) / (hi - lo) * (to - from);
        }
    }
    let (last_db, last) = MARKS[MARKS.len() - 1];
    last + (db - last_db)
}

/// The gain that stands `at` from the foot: the inverse of [`room`].
fn gain(at: f32) -> f32 {
    let (foot_db, foot) = MARKS[0];
    if at <= foot {
        return amplitude_of_db(foot_db) * at.max(0.0) / foot;
    }
    for pair in MARKS.windows(2) {
        let ((lo, from), (hi, to)) = (pair[0], pair[1]);
        if at <= to {
            return amplitude_of_db(lo + (at - from) / (to - from) * (hi - lo));
        }
    }
    let (last_db, last) = MARKS[MARKS.len() - 1];
    amplitude_of_db(last_db + (at - last))
}

/// **Where `value` stands on a fader** whose top is the gain `max`: `0` at
/// silence, `1` at the top.
pub fn fader_unit(value: f32, max: f32) -> f32 {
    let top = room(max);
    if top <= 0.0 {
        return 0.0;
    }
    (room(value) / top).clamp(0.0, 1.0)
}

/// **The gain at `t` of a fader's travel**, whose top is the gain `max`: the
/// inverse of [`fader_unit`], exactly silence at the foot and `max` at the top.
pub fn fader_value(t: f32, max: f32) -> f32 {
    if t >= 1.0 {
        return max;
    }
    gain(t.max(0.0) * room(max)).min(max)
}

#[cfg(test)]
mod tests {
    use super::*;

    const TOP: f32 = 1.995_262_3; // +6 dB

    /// The two directions are one law, at every level a fader reaches.
    #[test]
    fn a_fader_read_back_is_the_gain_that_was_set() {
        for max in [1.0, TOP, amplitude_of_db(12.0)] {
            for i in 0..=1000 {
                let t = i as f32 / 1000.0;
                let back = fader_unit(fader_value(t, max), max);
                assert!((back - t).abs() < 1e-4, "{t} came back {back}");
            }
        }
    }

    /// Silence at the foot, the top at the top, and never a step down.
    #[test]
    fn a_fader_goes_from_silence_to_its_top() {
        assert_eq!(fader_value(0.0, TOP), 0.0);
        assert_eq!(fader_value(1.0, TOP), TOP);
        assert_eq!(fader_unit(0.0, TOP), 0.0);
        assert_eq!(fader_unit(TOP, TOP), 1.0);
        let mut last = -1.0;
        for i in 0..=1000 {
            let v = fader_value(i as f32 / 1000.0, TOP);
            assert!(v > last, "it rises all along");
            last = v;
        }
    }

    /// A decibel has the same room from -10 up, and less the further down.
    #[test]
    fn the_most_room_is_around_unity() {
        let room = |db: f32| {
            fader_unit(amplitude_of_db(db + 1.0), TOP) - fader_unit(amplitude_of_db(db), TOP)
        };
        assert!((room(4.0) - room(-9.0)).abs() < 1e-4);
        assert!(room(-9.0) > 1.9 * room(-20.0));
        assert!(room(-20.0) > 1.9 * room(-40.0));
        // half of the travel is above -17 dB, and unity well over it
        assert!(fader_unit(amplitude_of_db(-17.0), TOP) < 0.5);
        assert!((0.8..0.9).contains(&fader_unit(1.0, TOP)));
    }
}
