//! **How a timeline is counted, changed at one place**: its tempo map and its
//! meters, each a list of changes that hold until the next one.
//!
//! What is here answers the list with one change written, moved or taken
//! away, and applies nothing: the multitrack states the answer through
//! [`retempo`](super::beats::retempo) and [`SetMeterMap`], and a sequence of
//! events through its own two edits (`crate::events::counted`), so a tempo is
//! written by one rule whatever holds it.
//!
//! **A tempo change stands at a beat, a meter at a bar.** A meter written
//! inside a bar goes to the start of that bar, as a page writes one, and a
//! meter that changes keeps the ones after it on the bars they start: the
//! bars before them are longer or shorter now, so their beats are others. A
//! change a script put inside a bar cuts that bar short and goes on doing so.
//!
//! [`SetMeterMap`]: crate::MultitrackIntent::SetMeterMap

use clausters_core::timing::tempomap::TempoMap;

use super::beats::DEFAULT_TEMPO;
use super::{Meter, Tempo};
use crate::timebase::Beat;

/// Two places nearer than this are one: less than a tick of any file.
const SAME: f64 = 1e-6;

/// The meter a timeline that states none is counted in.
pub const DEFAULT_METER: (u32, u32) = (4, 4);

/// The most beats a bar is given.
pub const MOST_BEATS: u32 = 99;

/// **A change asked at a place**: what is left out is as it stands there.
#[derive(Debug, Clone, Copy, Default, PartialEq, serde::Deserialize)]
#[serde(default)]
pub struct Asked {
    /// The beat; the position cursor's where a window is asked with none.
    pub beat: Option<f64>,
    /// Where the change in force at `beat` goes, for one that is moved.
    pub to: Option<f64>,
    /// Beats a second from there on.
    pub tempo: Option<f64>,
    /// Whether it ramps to the next change rather than holding.
    pub ramp: Option<bool>,
    /// Beats to a bar.
    pub beats: Option<u32>,
    /// The note value that gets the beat, `4` for a quarter.
    pub unit: Option<u32>,
}

/// **The change in force at `beat`** among `at`s in order: the last one at or
/// before it.
fn in_force(
    at: impl DoubleEndedIterator<Item = f64> + ExactSizeIterator,
    beat: f64,
) -> Option<usize> {
    at.enumerate()
        .rev()
        .find(|(_, at)| *at <= beat + SAME)
        .map(|(i, _)| i)
}

/// The tempo map `changes` say, over [`DEFAULT_TEMPO`] where they say none.
#[must_use]
pub fn map_of(changes: &[Tempo]) -> TempoMap {
    super::nodes::tempo_map(
        &super::Multitrack {
            tempo: changes.to_vec(),
            ..super::Multitrack::default()
        },
        DEFAULT_TEMPO,
    )
}

/// **`changes` with the tempo `asked` for at `beat`**: the change there
/// written over, or one more; with `to`, the one in force at `beat` moved.
/// What `asked` leaves out is what the timeline does there.
///
/// # Errors
/// A tempo that is none, a place before the start, or a move with no change
/// to move -- the first one of a timeline, which is where it starts, stays --
/// or to a place where another change stands, which would erase it.
pub fn with_tempo(changes: &[Tempo], beat: f64, asked: &Asked) -> Result<Vec<Tempo>, String> {
    if asked.tempo.is_some_and(|t| !(t.is_finite() && t > 0.0)) {
        return Err("a tempo is more than zero".into());
    }
    let beat = place(beat)?;
    let mut out = ordered(changes);
    let at = match asked.to {
        None => {
            let held = out.iter().position(|t| (t.at.0 - beat).abs() < SAME);
            held.unwrap_or_else(|| {
                let tempo = map_of(&out).tempo_at(beat);
                let i = out.partition_point(|t| t.at.0 < beat);
                out.insert(i, Tempo::at(Beat(beat), tempo));
                i
            })
        }
        Some(to) => {
            let to = place(to)?;
            let i = in_force(out.iter().map(|t| t.at.0), beat)
                .ok_or("there is no tempo change to move")?;
            moves(out[i].at.0, "tempo")?;
            let mut moved = out.remove(i);
            moved.at = Beat(to);
            free(out.iter().any(|t| (t.at.0 - to).abs() < SAME), "tempo")?;
            let i = out.partition_point(|t| t.at.0 < to);
            out.insert(i, moved);
            i
        }
    };
    if let Some(tempo) = asked.tempo {
        out[at].tempo = tempo;
    }
    if let Some(ramp) = asked.ramp {
        out[at].ramp = ramp;
    }
    Ok(out)
}

/// **`changes` without the tempo in force at `beat`**: the one before it goes
/// on.
///
/// # Errors
/// Where no change is in force there.
pub fn without_tempo(changes: &[Tempo], beat: f64) -> Result<Vec<Tempo>, String> {
    let mut out = ordered(changes);
    let i = in_force(out.iter().map(|t| t.at.0), place(beat)?)
        .ok_or("there is no tempo change here")?;
    out.remove(i);
    Ok(out)
}

fn ordered(changes: &[Tempo]) -> Vec<Tempo> {
    let mut out = changes.to_vec();
    out.sort_by(|a, b| a.at.0.total_cmp(&b.at.0));
    out
}

/// A place on the timeline, on the beat it is within a hair of.
fn place(beat: f64) -> Result<f64, String> {
    if !(beat.is_finite() && beat > -SAME) {
        return Err("a change stands at a beat of the timeline".into());
    }
    Ok(TempoMap::settle_beat(beat.max(0.0)))
}

/// Whether the change at `at` can be taken elsewhere.
fn moves(at: f64, what: &str) -> Result<(), String> {
    if at < SAME {
        return Err(format!("the first {what} is where the timeline starts"));
    }
    Ok(())
}

/// A change moved goes where none stands: `held` says whether one does.
fn free(held: bool, what: &str) -> Result<(), String> {
    if held {
        return Err(format!("another {what} change is there"));
    }
    Ok(())
}

/// How long a bar of `beats`/`unit` is, in beats: a beat is a quarter.
#[must_use]
pub fn bar_length(beats: u32, unit: u32) -> f64 {
    f64::from(beats.max(1)) * 4.0 / f64::from(unit.max(1))
}

/// The meter `beats`/`unit`, checked.
///
/// # Errors
/// A bar of no beat or of more than [`MOST_BEATS`], or a beat that is no note
/// value.
pub fn meter_checked(beats: u32, unit: u32) -> Result<(u32, u32), String> {
    if beats == 0 || beats > MOST_BEATS {
        return Err(format!("a bar holds 1 to {MOST_BEATS} beats"));
    }
    if !unit.is_power_of_two() || unit > 64 {
        return Err("a beat is a note value: 1, 2, 4, 8, 16, 32 or 64".into());
    }
    Ok((beats, unit))
}

/// The meter in force at `beat`: where it starts, and what it is.
fn meter_at(meters: &[Meter], beat: f64) -> (f64, (u32, u32)) {
    in_force(meters.iter().map(|m| m.at.0), beat).map_or((0.0, DEFAULT_METER), |i| {
        (meters[i].at.0.max(0.0), (meters[i].beats, meters[i].unit))
    })
}

/// **Where the bar that holds `beat` starts**, in beats.
#[must_use]
pub fn bar_start(meters: &[Meter], beat: f64) -> f64 {
    let (from, (beats, unit)) = meter_at(meters, beat);
    let length = bar_length(beats, unit);
    from + ((beat - from) / length + SAME).floor().max(0.0) * length
}

/// **The meters from beat `from` on, counted from it**: the one in force there
/// at 0, and each change after it at how far past it is -- what a sequence
/// that starts at a bar of the multitrack states.
#[must_use]
pub fn meters_from(meters: &[Meter], from: f64) -> Vec<Meter> {
    let (_, (beats, unit)) = meter_at(meters, from);
    let later = in_order(meters).into_iter().filter(|m| m.at.0 > from);
    std::iter::once(Meter::at(Beat(0.0), beats, unit))
        .chain(later.map(|m| Meter::at(Beat(m.at.0 - from), m.beats, m.unit)))
        .collect()
}

/// **`meters` with the meter `asked` for from the bar that holds `beat` on**:
/// the change there written over, or one more; with `to`, the one in force at
/// `beat` moved to the bar that holds `to`. The changes after it stay on the
/// bars they start.
///
/// # Errors
/// What [`meter_checked`] refuses, a place before the start, or a move with
/// no change to move or to a bar another one starts.
pub fn with_meter(meters: &[Meter], beat: f64, asked: &Asked) -> Result<Vec<Meter>, String> {
    let beat = place(beat)?;
    let mut out = in_order(meters);
    let (_, (count, unit)) = meter_at(&out, beat);
    let (count, unit) = meter_checked(asked.beats.unwrap_or(count), asked.unit.unwrap_or(unit))?;
    let mut kept = None;
    let beat = match asked.to {
        None => beat,
        Some(to) => {
            let to = place(to)?;
            let i = in_force(out.iter().map(|m| m.at.0), beat)
                .ok_or("there is no meter change to move")?;
            moves(out[i].at.0, "meter")?;
            // the bar it goes to, counted as the timeline is without it
            let bar = bar_number(&out, to);
            kept = Some(out[i].clone());
            out = taken(out, i);
            let start = bar_at(&out, bar);
            free(out.iter().any(|m| (m.at.0 - start).abs() < SAME), "meter")?;
            start
        }
    };
    let start = bar_start(&out, beat);
    let held = out.iter().position(|m| (m.at.0 - start).abs() < SAME);
    let i = held.unwrap_or_else(|| {
        let (_, (beats, unit)) = meter_at(&out, start);
        let i = out.partition_point(|m| m.at.0 < start);
        let mut meter = kept.clone().unwrap_or(Meter::at(Beat(start), beats, unit));
        (meter.at, meter.beats, meter.unit) = (Beat(start), beats, unit);
        out.insert(i, meter);
        i
    });
    let was = bar_length(out[i].beats, out[i].unit);
    (out[i].beats, out[i].unit) = (count, unit);
    rebarred(&mut out, i, was);
    Ok(out)
}

/// **`meters` without the one in force at `beat`**: the one before it goes
/// on, and the changes after it stay on the bars they start.
///
/// # Errors
/// Where no change is in force there.
pub fn without_meter(meters: &[Meter], beat: f64) -> Result<Vec<Meter>, String> {
    let out = in_order(meters);
    let i = in_force(out.iter().map(|m| m.at.0), place(beat)?)
        .ok_or("there is no meter change here")?;
    Ok(taken(out, i))
}

/// `meters` without the `i`th, what follows it on the bars it starts.
fn taken(mut meters: Vec<Meter>, i: usize) -> Vec<Meter> {
    let gone = meters.remove(i);
    let (start, was) = (gone.at.0, bar_length(gone.beats, gone.unit));
    // counted in the meter that goes on, from where the one gone stood
    let (_, (beats, unit)) = meter_at(&meters[..i], start);
    let mut rest: Vec<Meter> = std::iter::once(Meter::at(Beat(start), beats, unit))
        .chain(meters.drain(i..))
        .collect();
    rebarred(&mut rest, 0, was);
    meters.extend(rest.into_iter().skip(1));
    meters
}

/// **The changes after the `i`th put on the bars they started** while a bar
/// of it was `was` beats long.
fn rebarred(meters: &mut [Meter], i: usize, was: f64) {
    let now = bar_length(meters[i].beats, meters[i].unit);
    let Some(next) = meters.get(i + 1).map(|m| m.at.0) else {
        return;
    };
    let from = meters[i].at.0;
    let bars = ((next - from) / was + SAME).floor();
    // what a change inside a bar left of it
    let left = (next - from - bars * was).max(0.0).min(now);
    let by = from + bars * now + left - next;
    for meter in &mut meters[i + 1..] {
        meter.at = Beat(TempoMap::settle_beat(meter.at.0 + by));
    }
}

/// How many bars start before the one that holds `beat`.
fn bar_number(meters: &[Meter], beat: f64) -> f64 {
    let mut bars = 0.0;
    let mut from = 0.0;
    let mut length = bar_length(DEFAULT_METER.0, DEFAULT_METER.1);
    for meter in meters.iter().take_while(|m| m.at.0 <= beat + SAME) {
        bars += ((meter.at.0 - from) / length - SAME).ceil().max(0.0);
        from = meter.at.0;
        length = bar_length(meter.beats, meter.unit);
    }
    bars + ((beat - from) / length + SAME).floor().max(0.0)
}

/// Where the bar `number` starts, counted from zero.
fn bar_at(meters: &[Meter], number: f64) -> f64 {
    let mut left = number;
    let mut from = 0.0;
    let mut length = bar_length(DEFAULT_METER.0, DEFAULT_METER.1);
    for meter in meters {
        let bars = ((meter.at.0 - from) / length - SAME).ceil().max(0.0);
        if bars > left {
            break;
        }
        left -= bars;
        from = meter.at.0;
        length = bar_length(meter.beats, meter.unit);
    }
    from + left * length
}

fn in_order(meters: &[Meter]) -> Vec<Meter> {
    let mut out = meters.to_vec();
    out.sort_by(|a, b| a.at.0.total_cmp(&b.at.0));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tempos(changes: &[Tempo]) -> Vec<(f64, f64, bool)> {
        changes.iter().map(|t| (t.at.0, t.tempo, t.ramp)).collect()
    }

    fn meters(changes: &[Meter]) -> Vec<(f64, u32, u32)> {
        changes.iter().map(|m| (m.at.0, m.beats, m.unit)).collect()
    }

    fn tempo(tempo: f64) -> Asked {
        Asked {
            tempo: Some(tempo),
            ..Asked::default()
        }
    }

    fn meter(beats: u32, unit: u32) -> Asked {
        Asked {
            beats: Some(beats),
            unit: Some(unit),
            ..Asked::default()
        }
    }

    /// **A tempo is written at a beat, over the one there or as one more**,
    /// and one asked with no number is the tempo the timeline has there.
    #[test]
    fn a_tempo_is_written_moved_and_taken_away() {
        let one = with_tempo(&[], 0.0, &tempo(2.0)).unwrap();
        assert_eq!(tempos(&one), [(0.0, 2.0, false)]);
        let ramp = Asked {
            ramp: Some(true),
            ..Asked::default()
        };
        let ramped = with_tempo(&one, 0.0, &ramp).unwrap();
        let two = with_tempo(&ramped, 8.0, &tempo(4.0)).unwrap();
        assert_eq!(tempos(&two), [(0.0, 2.0, true), (8.0, 4.0, false)]);
        let between = with_tempo(&two, 4.0, &Asked::default()).unwrap();
        assert_eq!(between[1].tempo, 3.0, "what the ramp does there");
        let to = Asked {
            to: Some(16.0),
            ..Asked::default()
        };
        let moved = with_tempo(&two, 11.0, &to).unwrap();
        assert_eq!(tempos(&moved), [(0.0, 2.0, true), (16.0, 4.0, false)]);
        assert!(with_tempo(&two, 3.0, &to).is_err(), "the first stays");
        for taken in [0.0, 4.0] {
            let to = Asked {
                to: Some(taken),
                ..Asked::default()
            };
            let three = with_tempo(&two, 4.0, &Asked::default()).unwrap();
            assert!(with_tempo(&three, 8.0, &to).is_err(), "one stands there");
        }
        assert_eq!(
            tempos(&with_tempo(&moved, 16.0, &to).unwrap()),
            tempos(&moved)
        );
        assert_eq!(without_tempo(&two, 9.0).unwrap(), ramped);
        assert!(without_tempo(&[], 9.0).is_err());
        assert!(with_tempo(&[], 0.0, &tempo(0.0)).is_err());
    }

    /// **A meter is written at the bar that holds the beat, and the ones after
    /// it stay on their bars.**
    #[test]
    fn a_meter_starts_a_bar_and_the_next_ones_keep_theirs() {
        let one = with_meter(&[], 9.5, &meter(3, 4)).unwrap();
        assert_eq!(meters(&one), [(8.0, 3, 4)], "the third bar of 4/4");
        let two = with_meter(&one, 14.0, &meter(7, 8)).unwrap();
        assert_eq!(meters(&two), [(8.0, 3, 4), (14.0, 7, 8)]);
        // the first two bars in 5/4: the third starts at 10, the fifth at 16
        let three = with_meter(&two, 0.0, &meter(5, 4)).unwrap();
        assert_eq!(meters(&three), [(0.0, 5, 4), (10.0, 3, 4), (16.0, 7, 8)]);
        assert_eq!(meters(&without_meter(&three, 2.0).unwrap()), meters(&two));
        // the third bar's gone: the fifth is two bars of 5/4 further
        let gone = without_meter(&three, 11.0).unwrap();
        assert_eq!(meters(&gone), [(0.0, 5, 4), (20.0, 7, 8)]);
        assert!(with_meter(&[], 0.0, &meter(4, 3)).is_err());
        assert!(with_meter(&[], 0.0, &meter(0, 4)).is_err());
    }

    /// A meter moved goes to another bar, and one a script put inside a bar
    /// goes on cutting it.
    #[test]
    fn a_meter_moves_by_bars_and_a_cut_bar_stays_cut() {
        let held = [Meter::at(Beat(0.0), 4, 4), Meter::at(Beat(8.0), 3, 4)];
        let to = Asked {
            to: Some(17.0),
            ..Asked::default()
        };
        // beat 17 is in the sixth bar: two of 4/4 and three of 3/4 before it
        let moved = with_meter(&held, 8.0, &to).unwrap();
        assert_eq!(meters(&moved), [(0.0, 4, 4), (20.0, 3, 4)]);
        let first = Asked {
            to: Some(1.0),
            ..Asked::default()
        };
        assert!(with_meter(&held, 8.0, &first).is_err(), "one stands there");
        let cut = [Meter::at(Beat(0.0), 4, 4), Meter::at(Beat(6.0), 3, 4)];
        let wider = with_meter(&cut, 0.0, &meter(5, 4)).unwrap();
        assert_eq!(meters(&wider), [(0.0, 5, 4), (7.0, 3, 4)]);
        assert_eq!(bar_start(&held, 12.5), 11.0);
    }
}
