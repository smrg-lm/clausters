//! **What was played at a MIDI input, as the applications keep it**: the file
//! a recording is read back from, and the notes of one laid into a sequence.
//!
//! The recording itself is the server's (`/midi_record`), on the axis a sound
//! file is written on, so where its notes lie is read by the arithmetic that
//! places one (`clausters_document::multitrack::recording`): the passes of the
//! transport, each a span of the timeline and the second of the file it
//! starts at.

use clausters_core::events::event::render;
use clausters_core::timing::tempomap::{Breakpoint, Curve, TempoMap};
use clausters_document::multitrack::Automation;
use clausters_document::multitrack::nodes::value_at;
use clausters_document::multitrack::recording::Pass;
use clausters_document::{Beat, EventSequence, NodeId, Point};
use clausters_editing::notes_playback::map;
use clausters_editing::pedal::is_pedal;

/// How near two instants are one, in seconds.
const SAME: f64 = 1e-6;

/// A little more than a tick of a recording's file, in beats.
const TICK: f64 = 1.0 / 480.0;

/// **The sequence a recording holds**, or `None` where nothing was played.
///
/// # Errors
/// Bytes that are no MIDI file.
pub fn take_of(bytes: &[u8]) -> Result<Option<EventSequence>, String> {
    let sequence = super::file::read(bytes, None)?;
    let played = !sequence.events.is_empty() || !sequence.automation.is_empty();
    Ok(played.then_some(sequence))
}

/// **The tempo from beat `from` of `map` on**, as a file states one: a step at
/// each change.
#[must_use]
pub fn tempo_from(map: &TempoMap, from: f64) -> TempoMap {
    let step = |beats: f64, tempo: f64| Breakpoint {
        beats,
        tempo,
        curve: Curve::Step,
    };
    let mut points = vec![step(0.0, map.tempo_at(from))];
    let later = map.breakpoints().into_iter().filter(|p| p.beats > from);
    points.extend(later.map(|p| step(p.beats - from, p.tempo)));
    TempoMap::from_breakpoints(&points).unwrap_or_else(|_| TempoMap::new(map.tempo_at(from)))
}

/// **`take` in the format of `sequence`**, which it is laid into: what the
/// format cannot say of a single note (an MPE glide, in MIDI 1.0) is left out.
fn as_written(take: &EventSequence, sequence: &EventSequence) -> EventSequence {
    let Some(spec) = sequence.midi else {
        return take.as_events();
    };
    take.as_midi(spec).unwrap_or_else(|_| {
        let mut plain = take.clone();
        for event in &mut plain.events {
            event.automation.clear();
        }
        plain.as_midi(spec).unwrap_or(plain)
    })
}

/// **`sequence` with the notes of `take` where they were played**: each note
/// at the second of the pass it began in, held no longer than the pass, over
/// the notes that were there. What a controller, a bend or a pressure did is
/// written over the same lane's curve, where the last pass that moved it did;
/// the sustain pedal goes back, where that pass ends, to what the lane had
/// there. What it adds has no id: the sequence gives it one as it takes it in.
#[must_use]
pub fn laid(sequence: &EventSequence, take: &EventSequence, passes: &[Pass]) -> EventSequence {
    let mut out = sequence.clone();
    let take = as_written(take, sequence);
    let (of, on) = (map(&take), map(sequence));
    for pass in passes {
        let ends = pass.read + pass.span.end.0 - pass.span.start.0;
        let beat = |secs: f64| (on.beats_at(pass.span.start.0 + secs - pass.read)).max(0.0);
        for event in &take.events {
            let at = of.secs_at(event.at.0);
            if at < pass.read - SAME || at >= ends - SAME {
                continue;
            }
            let off = of.secs_at(event.at.0 + event.sustain()).min(ends);
            let mut placed = event.clone();
            placed.id = 0;
            placed.at = Beat(beat(at));
            for curve in &mut placed.automation {
                curve.id = NodeId(0);
                let secs = |p: &Point<Beat>| of.secs_at(event.at.0 + p.at.0);
                curve.points.retain(|p| secs(p) < ends);
                for point in &mut curve.points {
                    point.at = Beat(beat(secs(point)) - placed.at.0);
                }
            }
            if let Some(keys) = placed.data.0.as_object_mut()
                && render::Type::of(keys) == render::Type::Note
            {
                sequence.sound_for(keys, beat(off) - placed.at.0);
            }
            out.events.push(placed);
        }
    }
    for curve in &take.automation {
        // the last pass that moved it: one it stood still in says nothing
        let moved = passes.iter().rev().find_map(|pass| {
            let ends = pass.read + pass.span.end.0 - pass.span.start.0;
            // the file lets a pedal go on its last tick, which is no move of
            // it: where it goes to from there is the lane's to say
            let last = if is_pedal(&curve.target.0) {
                of.secs_at((of.beats_at(ends) - TICK).max(0.0))
            } else {
                ends
            };
            let mut points: Vec<_> = curve.said().cloned().collect();
            points.retain(|p| (pass.read - SAME..last).contains(&of.secs_at(p.at.0)));
            for point in &mut points {
                let secs = pass.span.start.0 + of.secs_at(point.at.0) - pass.read;
                point.at = Beat(on.beats_at(secs).max(0.0));
            }
            (!points.is_empty()).then(|| (points, on.beats_at(pass.span.end.0)))
        });
        if let Some((points, to)) = moved {
            write_over(&mut out, curve, points, to);
        }
    }
    out.events.sort_by(|a, b| a.at.0.total_cmp(&b.at.0));
    out
}

/// `points` written into the curve of `out` that drives what `curve` does, in
/// place of its own from the first of them to beat `to`; a curve more where it
/// has none.
fn write_over(
    out: &mut EventSequence,
    curve: &Automation<Beat>,
    mut points: Vec<Point<Beat>>,
    to: f64,
) {
    let Some(first) = points.first().map(|p| p.at.0) else {
        return;
    };
    let pedal = is_pedal(&curve.target.0);
    match (out.automation.iter_mut()).find(|c| c.is_over(&curve.target.0)) {
        Some(held) => {
            if pedal && !held.points.is_empty() {
                let_go(&mut points, to, value_at(&held.points, Beat(to)));
            }
            held.points.retain(|p| p.at.0 < first || p.at.0 >= to);
            held.points.extend(points);
            held.points.sort_by(|a, b| a.at.0.total_cmp(&b.at.0));
        }
        None => {
            if pedal {
                let_go(&mut points, to, 0.0);
            }
            let laid = Automation {
                id: NodeId(0),
                points,
                ..curve.clone()
            };
            out.automation.push(laid.from_rest());
        }
    }
}

/// **A pedal recorded as `points` ends at beat `to`**, where it goes to `value`:
/// what holds notes is part of the take, as a key held is.
fn let_go(points: &mut Vec<Point<Beat>>, to: f64, value: f64) {
    let Some(last) = points.last().filter(|p| p.value != value) else {
        return;
    };
    let up = Point {
        at: Beat(to),
        value,
        data: last.data.clone(),
    };
    points.push(up);
}

#[cfg(test)]
mod tests {
    use super::*;
    use clausters_document::events::EventsIntent;
    use clausters_document::multitrack::Span;
    use clausters_document::timebase::Second;
    use serde_json::json;

    /// A MIDI file at two beats a second of `messages`, each at its second.
    fn played(messages: &[(f64, [u8; 3])]) -> EventSequence {
        let events: Vec<_> = messages
            .iter()
            .map(|(at, bytes)| clausters_midi::TimedMessage {
                tick: (at * 2.0 * 960.0).round() as u32,
                bytes: *bytes,
            })
            .collect();
        let bytes = clausters_midi::write_smf(&events, 960);
        take_of(&bytes).unwrap().expect("something played")
    }

    fn pass(from: f64, to: f64, read: f64) -> Pass {
        let span = Span::new(Second(from), Second(to));
        Pass { span, read }
    }

    fn notes(sequence: &EventSequence) -> Vec<(f64, f64, f64)> {
        let round = |v: f64| (v * 1e3).round() / 1e3;
        (sequence.events.iter())
            .map(|e| {
                let key = e.keys()["midinote"].as_f64().unwrap();
                (round(e.at.0), key, round(e.sustain()))
            })
            .collect()
    }

    #[test]
    fn nothing_played_is_no_sequence() {
        assert_eq!(take_of(&clausters_midi::write_smf(&[], 960)), Ok(None));
    }

    /// **Each note is on the beat it was heard with**, whatever the sequence's
    /// tempo, over the notes that were there, and cut where its pass ends.
    #[test]
    fn a_take_is_laid_where_its_passes_played_it() {
        let mut sequence = played(&[(0.0, [0x90, 40, 90]), (0.5, [0x80, 40, 0])]);
        sequence.tempo_map = Some(TempoMap::new(1.0));
        let take = played(&[
            (0.25, [0x90, 60, 90]),
            (0.75, [0x80, 60, 0]),
            // struck on the first pass of the loop and held into the second
            (1.75, [0x90, 62, 90]),
            (2.5, [0x80, 62, 0]),
            (3.0, [0x90, 64, 90]),
            (3.5, [0x80, 64, 0]),
        ]);
        let passes = [pass(4.0, 6.0, 0.0), pass(4.0, 6.0, 2.0)];
        let laid = laid(&sequence, &take, &passes);
        assert_eq!(
            notes(&laid),
            [
                (0.0, 40.0, 1.0),
                (4.25, 60.0, 0.5),
                (5.0, 64.0, 0.5),
                (5.75, 62.0, 0.25),
            ]
        );
        let mut taken = sequence.clone();
        let sequence = Box::new(laid);
        let change = taken.edit(EventsIntent::Restore { sequence }).unwrap();
        assert!(change.applied);
        assert!(taken.events.iter().all(|e| e.id != 0), "{taken:?}");
    }

    /// **A controller is written over the lane's own**, where the last pass
    /// played it.
    #[test]
    fn a_controller_is_written_over_its_lane() {
        let bend = |at: f64, value: u8| (at, [0xB0, 11, value]);
        let held = [bend(0.0, 0), bend(1.0, 10), bend(3.0, 20), bend(5.0, 30)];
        let sequence = played(&held);
        let take = played(&[bend(0.5, 100), bend(1.5, 120), bend(9.0, 1)]);
        let laid = laid(&sequence, &take, &[pass(2.0, 4.0, 0.0)]);
        assert_eq!(laid.automation.len(), 1);
        let beats: Vec<f64> = laid.automation[0].points.iter().map(|p| p.at.0).collect();
        assert_eq!(beats, [0.0, 2.0, 5.0, 7.0, 10.0]);
    }

    /// **What a pass left still takes nothing from the one before it**: the
    /// wheel moved in the first pass alone is the lane's.
    #[test]
    fn the_last_pass_that_moved_a_wheel_is_kept() {
        let wheel = |at: f64, value: u8| (at, [0xB0, 1, value]);
        let take = played(&[wheel(0.5, 20), wheel(1.0, 40), (2.5, [0x90, 84, 90])]);
        let passes = [pass(4.0, 6.0, 0.0), pass(4.0, 6.0, 2.0)];
        let laid = laid(&EventSequence::default(), &take, &passes);
        let points: Vec<_> = (laid.automation[0].points.iter())
            .map(|p| (p.at.0, p.value))
            .collect();
        // at rest until it is moved
        assert_eq!(points, [(0.0, 0.0), (4.5, 20.0), (5.0, 40.0)]);
    }

    /// **A pedal down as the recording ends is let go there**, to what the lane
    /// had: up where it had none, down where what was written held it, and the
    /// points after are left. The file's own release is no move of it.
    #[test]
    fn a_pedal_held_to_the_end_goes_back_to_what_the_lane_had() {
        let pedal = |at: f64, value: u8| (at, [0xB0, 64, value]);
        let points = |sequence: &EventSequence| -> Vec<(f64, f64)> {
            (sequence.automation[0].points.iter())
                .map(|p| ((p.at.0 * 1e3).round() / 1e3, p.value))
                .collect()
        };
        let take = played(&[pedal(1.0, 127), pedal(2.0, 0)]);
        let bare = laid(&EventSequence::default(), &take, &[pass(4.0, 6.0, 0.0)]);
        assert_eq!(points(&bare), [(0.0, 0.0), (5.0, 127.0), (6.0, 0.0)]);
        // over a lane held down past the end, and let go later
        let mut sequence = played(&[(0.0, [0x90, 60, 90])]);
        sequence.tempo_map = Some(TempoMap::new(1.0));
        let hold = |at: f64, value: f64| json!({"at": at, "value": value, "data": {"shape": 8}});
        sequence.automation = serde_json::from_value(json!([
            {"id": 7, "target": {"cc": 64, "channel": 0},
             "points": [hold(0.0, 0.0), hold(4.5, 100.0), hold(9.0, 0.0)]}
        ]))
        .unwrap();
        let over = laid(&sequence, &take, &[pass(4.0, 6.0, 0.0)]);
        let written = [
            (0.0, 0.0),
            (4.5, 100.0),
            (5.0, 127.0),
            (6.0, 100.0),
            (9.0, 0.0),
        ];
        assert_eq!(points(&over), written);
        // a pass it stood down in, to its end, is not the one that moved it
        let looped = [pass(4.0, 5.5, 0.0), pass(4.0, 4.5, 1.5)];
        let bare = laid(&EventSequence::default(), &take, &looped);
        assert_eq!(points(&bare), [(0.0, 0.0), (5.0, 127.0), (5.5, 0.0)]);
    }

    /// **One function of one channel is one lane**, however its curve writes
    /// the channel, and one that names none is every channel's. What was drawn
    /// before the wheel moved stays.
    #[test]
    fn a_wheel_is_written_over_the_curve_drawn_for_it() {
        let wheel = |at: f64, value: u8| (at, [0xB0, 1, value]);
        let take = played(&[wheel(1.0, 100), wheel(1.5, 20)]);
        for target in [json!({"cc": 1, "channel": 0.0}), json!({"cc": 1})] {
            let mut sequence = played(&[(0.0, [0x90, 60, 90])]);
            sequence.automation = serde_json::from_value(json!([
                {"id": 7, "target": target, "points": [{"at": 1.0, "value": 64.0}]}
            ]))
            .unwrap();
            let laid = laid(&sequence, &take, &[pass(0.0, 4.0, 0.0)]);
            assert_eq!(laid.automation.len(), 1, "{target}");
            let beats: Vec<f64> = laid.automation[0].points.iter().map(|p| p.at.0).collect();
            assert_eq!(beats, [1.0, 2.0, 3.0], "{target}");
        }
    }

    /// **A key's pressure is where it was pressed**, whatever the tempo of the
    /// sequence it is laid into.
    #[test]
    fn a_keys_pressure_is_laid_at_its_time() {
        let mut sequence = played(&[(0.0, [0x90, 40, 90])]);
        sequence.tempo_map = Some(TempoMap::new(1.0));
        let take = played(&[
            (1.0, [0x90, 60, 90]),
            (1.3, [0xA0, 60, 64]),
            (1.6, [0xA0, 60, 127]),
            (2.0, [0x80, 60, 0]),
        ]);
        let laid = laid(&sequence, &take, &[pass(0.0, 4.0, 0.0)]);
        let note = laid.events.iter().find(|e| !e.automation.is_empty());
        let beats: Vec<f64> = (note.unwrap().automation[0].points.iter())
            .map(|p| (p.at.0 * 1e3).round() / 1e3)
            .collect();
        assert_eq!(beats, [0.0, 0.3, 0.6]);
    }

    #[test]
    fn a_files_tempo_is_counted_from_its_start() {
        let mut map = TempoMap::new(2.0);
        map.push(4.0, 1.0).unwrap();
        let from = tempo_from(&map, 2.0);
        assert_eq!((from.tempo_at(0.0), from.tempo_at(2.0)), (2.0, 1.0));
        assert_eq!(from.secs_at(3.0), 2.0);
    }
}
