use serde_json::json;

use super::*;
use clausters_core::timing::tempomap::TempoMap;

fn sequence() -> EventSequence {
    EventSequence::new(vec![
        Event::new(
            0.0,
            json!({"midinote": 60, "sustain": 1.0, "amp": 0.1, "instrument": "bell"}),
        ),
        Event::new(
            1.0,
            json!({"freq": 440.0, "midinote": 69, "sustain": 0.5, "amp": 0.4}),
        ),
        Event::new(2.0, json!({"type": "osc", "addr": "/cue", "args": [1]})),
        Event::new(3.0, json!({"degree": 2, "sustain": 1.0})),
    ])
}

fn report(notes: &[(u64, f64, f64, f64, f64, f64)]) -> Vec<Value> {
    notes
        .iter()
        .flat_map(|&(id, a, b, c, d, e)| {
            [json!(id), json!(a), json!(b), json!(c), json!(d), json!(e)]
        })
        .collect()
}

fn applied(sequence: &EventSequence, intake: &Intake) -> EventSequence {
    let mut next = sequence.clone();
    let intent: EventsIntent = serde_json::from_value(intake.payloads[0].clone()).unwrap();
    next.edit(intent).unwrap();
    next
}

#[test]
fn a_roll_draws_each_note_with_its_id_where_it_sounds() {
    let p = project(
        &sequence(),
        &YDomain::midi(),
        &Axis::constant(100.0),
        &Editing::default(),
    );
    assert_eq!(p.note_ids, vec![1, 2, 4]);
    assert_eq!(&p.notes[0..5], &[0.0, 100.0, 60.0, 13.0, 0.0]);
    assert!(
        (p.notes[7] - 69.0).abs() < 1e-9,
        "the freq a note was written with"
    );
    assert_eq!(p.notes[12], 64.0, "and the degree");
    assert_eq!(p.osc, vec![json!(200.0), json!("/cue")]);
}

#[test]
fn an_untouched_report_changes_nothing() {
    let seq = sequence();
    let p = project(
        &seq,
        &YDomain::midi(),
        &Axis::constant(100.0),
        &Editing::default(),
    );
    let values: Vec<Value> = p
        .note_ids
        .iter()
        .zip(p.notes.chunks(5))
        .flat_map(|(id, n)| std::iter::once(json!(id)).chain(n.iter().map(|v| json!(v))))
        .collect();
    let intake = intake(
        &seq,
        "notes",
        &values,
        &Axis::constant(100.0),
        &YDomain::midi(),
        &Editing::default(),
    );
    let mut next = seq.clone();
    let intent: EventsIntent = serde_json::from_value(intake.payloads[0].clone()).unwrap();
    assert!(
        !next.edit(intent).unwrap().applied,
        "every key kept, amplitudes included"
    );
}

/// Order is no identity: the note removed is the one named, and every other
/// keeps its own keys -- its instrument, its amplitude.
#[test]
fn removing_a_note_leaves_its_neighbours_theirs() {
    let seq = sequence();
    let values = report(&[
        (2, 100.0, 50.0, 69.0, 51.0, 0.0),
        (4, 300.0, 100.0, 64.0, 13.0, 0.0),
    ]);
    let next = applied(
        &seq,
        &intake(
            &seq,
            "notes",
            &values,
            &Axis::constant(100.0),
            &YDomain::midi(),
            &Editing::default(),
        ),
    );
    assert!(next.get(1).is_none());
    assert_eq!(next.get(2).unwrap().data.0["amp"], json!(0.4));
    assert!(next.get(3).is_some(), "the OSC markers are carried through");
}

#[test]
fn a_moved_note_writes_its_key_with_coherence() {
    let seq = sequence();
    let values = report(&[
        (1, 0.0, 100.0, 60.0, 13.0, 0.0),
        (2, 150.0, 50.0, 72.0, 51.0, 0.0),
        (4, 300.0, 100.0, 66.0, 13.0, 0.0),
    ]);
    let next = applied(
        &seq,
        &intake(
            &seq,
            "notes",
            &values,
            &Axis::constant(100.0),
            &YDomain::midi(),
            &Editing::default(),
        ),
    );
    let moved = next.get(2).unwrap();
    assert_eq!(moved.at.0, 1.5);
    assert!((moved.data.0["freq"].as_f64().unwrap() - 523.251_130_601_197_3).abs() < 1e-9);
    let by_degree = next.get(4).unwrap();
    assert_eq!(
        (
            by_degree.data.0["degree"].as_f64(),
            by_degree.data.0["alter"].as_f64()
        ),
        (Some(3.0), Some(1.0))
    );
    assert_eq!(next.get(1).unwrap().data.0["instrument"], json!("bell"));
}

#[test]
fn a_new_note_and_a_new_velocity() {
    let seq = sequence();
    let values = report(&[
        (1, 0.0, 100.0, 60.0, 100.0, 0.0),
        (0, 400.0, 50.0, 67.0, 90.0, 2.0),
    ]);
    let next = applied(
        &seq,
        &intake(
            &seq,
            "notes",
            &values,
            &Axis::constant(100.0),
            &YDomain::midi(),
            &Editing::default(),
        ),
    );
    let first = next.get(1).unwrap();
    assert_eq!(first.data.0.get("velocity"), None, "it stated an amplitude");
    assert!((first.data.0["amp"].as_f64().unwrap() - 100.0 / 127.0).abs() < 1e-12);
    let made = next.events.iter().find(|e| e.at.0 == 4.0).unwrap();
    assert_eq!(made.id, 5);
    assert_eq!(made.data.0["channel"], json!(2.0));
    assert!(
        next.get(2).is_none() && next.get(4).is_none(),
        "the others were left out"
    );
}

/// **A note is louder on the page when a hand makes it louder in the roll**,
/// and one made beside others is read as they are: the page reads an amplitude
/// and a velocity on scales of their own, so each note keeps the one it states.
#[cfg(feature = "notation")]
#[test]
fn a_level_is_written_as_the_note_states_it() {
    use clausters_document::events::reading::Transcription;
    use clausters_document::events::transcription::read;
    let note = |at: f64, amp: f64| Event::new(at, json!({"midinote": 60, "dur": 1.0, "amp": amp}));
    let seq = EventSequence::new(vec![note(0.0, 0.1), note(1.0, 0.1)]);
    let shown = seq.velocity_of(seq.events[0].keys());
    assert_eq!(shown, 13.0);
    let after = |velocity: f64| {
        let values = report(&[
            (1, 0.0, 100.0, 60.0, shown, 0.0),
            (2, 100.0, 100.0, 60.0, velocity, 0.0),
            // a copy of the first, with no id and the velocity it is shown at
            (0, 200.0, 100.0, 60.0, shown, 0.0),
        ]);
        applied(
            &seq,
            &intake(
                &seq,
                "notes",
                &values,
                &Axis::constant(100.0),
                &YDomain::midi(),
                &Editing::default(),
            ),
        )
    };
    let dynamics = |seq: &EventSequence| -> Vec<Option<String>> {
        let how = Transcription::of(seq);
        let page = read(seq, &how, &clausters_notation::default_interpretation()).unwrap();
        (page.sheet.staves[0].voices[0].items.iter().take(3))
            .map(|item| item.marks().and_then(|marks| marks.dynamic.clone()))
            .collect()
    };
    let louder = after(40.0);
    assert!(
        louder
            .events
            .iter()
            .all(|e| e.keys().get("velocity").is_none())
    );
    let read = dynamics(&louder);
    assert_eq!(read[0], read[2], "the copy is as loud as what was copied");
    assert!(read[0].is_some());
    assert!(
        read[1].as_deref().is_some_and(|name| name.starts_with('f')),
        "{read:?}"
    );
}

#[test]
fn a_roll_in_hz_reads_and_writes_the_frequency() {
    let seq = sequence();
    let domain = YDomain::hz(20.0, 20000.0);
    let p = project(&seq, &domain, &Axis::constant(1.0), &Editing::default());
    assert!((p.notes[2] - 261.625_565_300_598_6).abs() < 1e-6);
    let values = report(&[(2, 1.0, 0.5, 880.0, 51.0, 0.0)]);
    let next = applied(
        &seq,
        &intake(
            &seq,
            "notes",
            &values,
            &Axis::constant(1.0),
            &domain,
            &Editing::default(),
        ),
    );
    assert!((next.get(2).unwrap().data.0["midinote"].as_f64().unwrap() - 81.0).abs() < 1e-9);
}

/// A tempo that changes along the sequence moves where each beat is drawn, and
/// a drag is read back through the same map.
#[test]
fn the_axis_is_the_tempo_map() {
    let mut seq = sequence();
    seq.tempo_map = Some(TempoMap::new(2.0));
    let axis = Axis::of(&seq, 100.0);
    let p = project(&seq, &YDomain::midi(), &axis, &Editing::default());
    assert_eq!(&p.notes[0..2], &[0.0, 50.0], "a beat is half a second");
    let values = report(&[(1, 100.0, 50.0, 60.0, 13.0, 0.0)]);
    let next = applied(
        &seq,
        &intake(
            &seq,
            "notes",
            &values,
            &axis,
            &YDomain::midi(),
            &Editing::default(),
        ),
    );
    assert_eq!(next.get(1).unwrap().at.0, 2.0);
}

#[test]
fn a_marker_moves_by_its_label_and_a_new_one_is_refused() {
    let seq = sequence();
    let next = applied(
        &seq,
        &intake(
            &seq,
            "osc",
            &[json!(250.0), json!("/cue")],
            &Axis::constant(100.0),
            &YDomain::midi(),
            &Editing::default(),
        ),
    );
    assert_eq!(next.get(3).unwrap().at.0, 2.5);
    let refused = intake(
        &seq,
        "osc",
        &[json!(250.0), json!("/cue"), json!(10.0), json!("")],
        &Axis::constant(100.0),
        &YDomain::midi(),
        &Editing::default(),
    );
    assert!(refused.refusal.is_some());
}

/// A sequence with a CC curve and a bend on its first note.
fn curved() -> EventSequence {
    use clausters_document::{NodeId, Point};
    let point = |at: f64, value: f64| Point {
        at: Beat(at),
        value,
        data: Opaque::none(),
    };
    let mut s = sequence();
    let mut cc = Automation::new(NodeId(0), Opaque(json!({"cc": 74})));
    cc.points = vec![point(0.0, 0.0), point(2.0, 127.0)];
    s.edit(EventsIntent::Automation { automation: cc }).unwrap();
    let mut bend = Automation::new(NodeId(0), Opaque(json!({"bend": true})));
    bend.points = vec![point(0.0, 0.0), point(0.5, 1.0)];
    s.edit(EventsIntent::EventAutomation {
        id: 1,
        automation: bend,
    })
    .unwrap();
    s
}

/// **A sequence curve is a row and a note's curve a layer over it**, each point in view
/// units -- a note's measured from the note's start.
#[test]
fn a_roll_draws_the_sequence_curves_and_each_notes_curves() {
    let s = curved();
    let p = project(
        &s,
        &YDomain::midi(),
        &Axis::constant(100.0),
        &Editing::default(),
    );
    let cc = s.automation[0].id.0.to_string();
    let bend = s.events[0].automation[0].id.0.to_string();
    assert_eq!(
        p.curves,
        vec![
            json!(cc),
            json!("CC 74"),
            json!(0.0),
            json!(127.0),
            json!(CURVE_H)
        ]
    );
    assert_eq!(
        p.layers,
        vec![
            json!(bend),
            json!(1),
            json!("bend"),
            json!(-2.0),
            json!(2.0),
            json!(true)
        ]
    );
    // The CC's second point at beat 2 is sample 200; the bend's at half a
    // beat from its note is 50.
    let at_of = |name: &str| -> Vec<f64> {
        p.points
            .chunks(5)
            .filter(|c| c[0] == json!(name))
            .map(|c| c[1].as_f64().unwrap())
            .collect()
    };
    assert_eq!(at_of(&cc), vec![0.0, 200.0]);
    assert_eq!(at_of(&bend), vec![0.0, 50.0]);
}

/// **A roll shows the MIDI spec its sequence is written for**, by the name a
/// reader knows it by, and that it is a sequence where it is written for none,
/// in either mode.
#[test]
fn a_roll_shows_the_midi_spec() {
    use clausters_document::events::MidiSpec;
    let mut s = sequence();
    assert_eq!(
        project(
            &s,
            &YDomain::midi(),
            &Axis::constant(100.0),
            &Editing::default()
        )
        .midi,
        "Seq"
    );
    s.edit(EventsIntent::Midi {
        midi: Some(MidiSpec::Mpe {
            upper: false,
            members: 15,
        }),
    })
    .unwrap();
    assert_eq!(
        project(
            &s,
            &YDomain::midi(),
            &Axis::constant(100.0),
            &Editing::default()
        )
        .midi,
        "MPE"
    );
    // in either mode
    assert_eq!(
        project(
            &s,
            &YDomain::midi(),
            &Axis::constant(100.0),
            &notation_editing()
        )
        .midi,
        "MPE"
    );
}

/// **A sequence curve names its channel**, counted from 1 as MIDI shows one.
#[test]
fn a_sequence_curve_on_a_channel_says_which() {
    let mut s = sequence();
    let cc = Automation::new(
        clausters_document::NodeId(0),
        Opaque(json!({"cc": 74, "channel": 1})),
    );
    s.edit(EventsIntent::Automation { automation: cc }).unwrap();
    let p = project(
        &s,
        &YDomain::midi(),
        &Axis::constant(100.0),
        &Editing::default(),
    );
    assert_eq!(p.curves[1], json!("CC 74 ch 2"));
}

/// **A `points` report is the one curve it changed**, back in beats.
#[test]
fn a_points_report_is_the_edit_of_the_curve_it_changed() {
    let s = curved();
    let axis = Axis::constant(100.0);
    let p = project(&s, &YDomain::midi(), &axis, &Editing::default());
    let bend = s.events[0].automation[0].id;
    // The report as drawn, with the bend's last point moved to 3 semitones at
    // three quarters of a beat.
    let mut values = p.points.clone();
    let last = values
        .chunks(5)
        .rposition(|c| c[0] == json!(bend.0.to_string()))
        .unwrap();
    values[last * 5 + 1] = json!(75.0);
    values[last * 5 + 2] = json!(3.0);
    let intake = intake(
        &s,
        "points",
        &values,
        &axis,
        &YDomain::midi(),
        &Editing::default(),
    );
    let intent: EventsIntent = serde_json::from_value(intake.payloads[0].clone()).unwrap();
    let EventsIntent::EventAutomation { id, automation } = intent else {
        panic!("a note's curve");
    };
    assert_eq!((id, automation.id), (1, bend));
    assert_eq!(automation.points[1].at, Beat(0.75));
    assert_eq!(automation.points[1].value, 3.0);
    // An unchanged report is no edit.
    let same = intake_of(&s, &p.points, &axis);
    assert!(same.payloads.is_empty());
}

fn intake_of(s: &EventSequence, values: &[Value], axis: &Axis) -> Intake {
    intake(
        s,
        "points",
        values,
        axis,
        &YDomain::midi(),
        &Editing::default(),
    )
}

/// **The bars are the page's**: a sequence with no meter has none, one with a
/// reading's meter has its bars, and a grid's meters by measure, an
/// anacrusis and an irregular bar each start a run of their own.
#[test]
fn the_bars_are_the_pages_meters_by_measure() {
    let mut s = sequence();
    assert!(bars(&s).is_empty(), "no meter, no bars of the sequence's");
    s.notation = Some(json!({"reading": {"meter": "3/4"}}));
    assert_eq!(bars(&s), vec![0.0, 3.0, 1.0]);
    s.notation = Some(json!({"grid": {
        "meters": [{"measure": 0, "count": 4, "unit": 4}, {"measure": 3, "count": 6, "unit": 8}],
        "irregular": [[0, [1, 4]], [5, [1, 8]]],
    }}));
    assert_eq!(
        bars(&s),
        vec![
            0.0, 1.0, 0.0, // the pickup, bar 0
            1.0, 4.0, 1.0, // 4/4 from bar 1
            9.0, 3.0, 3.0, // 6/8 from measure 3
            15.0, 0.5, 5.0, // an eighth's bar
            15.5, 3.0, 6.0, // and 6/8 again
        ]
    );
    let p = project(
        &s,
        &YDomain::midi(),
        &Axis::constant(1.0),
        &Editing::default(),
    );
    assert_eq!(p.bars, bars(&s));
}

/// Three notes of one line, a beat each, and one on another channel.
fn line() -> EventSequence {
    EventSequence::new(vec![
        Event::new(0.0, json!({"midinote": 60, "sustain": 1.0, "dur": 1.0})),
        Event::new(
            1.0,
            json!({"midinote": 62, "sustain": 1.0, "dur": 1.0, "value": [1, 4]}),
        ),
        Event::new(2.0, json!({"midinote": 64, "sustain": 1.0, "dur": 1.0})),
        Event::new(1.0, json!({"midinote": 40, "sustain": 2.0, "channel": 1})),
    ])
}

/// The sequence a `notes` report leaves, with the editing options given.
fn reported(s: &EventSequence, values: &[Value], editing: &Editing) -> EventSequence {
    let intake = intake(
        s,
        "notes",
        values,
        &Axis::constant(1.0),
        &YDomain::midi(),
        editing,
    );
    let mut after = s.clone();
    after
        .edit(serde_json::from_value(intake.payloads[0].clone()).unwrap())
        .unwrap();
    after
}

/// **Editing monophonically, the gesture wins over the notes it covers**:
/// lengthened over the next, the first shortens it from its start; over the
/// next whole, it takes it away; and another line is not touched. Edited
/// polyphonically, nothing is shortened.
#[test]
fn a_monophonic_gesture_shortens_what_it_covers_in_its_line() {
    let s = line();
    let p = project(
        &s,
        &YDomain::midi(),
        &Axis::constant(1.0),
        &Editing::default(),
    );
    let mono = Editing {
        monophonic: true,
        ..Editing::default()
    };
    let by = |m: i64| {
        s.events
            .iter()
            .find(|e| e.keys()["midinote"] == json!(m))
            .unwrap()
            .id
    };
    let first = p.note_ids.iter().position(|id| *id == by(60)).unwrap();
    // the first note lengthened to a beat and a half
    let mut values = Vec::new();
    for (i, id) in p.note_ids.iter().enumerate() {
        let q = &p.notes[i * 5..i * 5 + 5];
        let dur = if i == first { 1.5 } else { q[1] };
        values.extend([
            json!(id),
            json!(q[0]),
            json!(dur),
            json!(q[2]),
            json!(q[3]),
            json!(q[4]),
        ]);
    }
    let after = reported(&s, &values, &mono);
    let second = after.get(by(62)).unwrap();
    assert_eq!(second.at, Beat(1.5), "its onset moves to the new end");
    assert_eq!(render::sustain_of(second.keys()), 0.5, "and its end stays");
    assert!(
        second.keys().get("value").is_none(),
        "its written value goes"
    );
    let bass = after.get(by(40)).unwrap();
    assert_eq!((bass.at, render::sustain_of(bass.keys())), (Beat(1.0), 2.0));
    // polyphonically, the two overlap
    let poly = reported(&s, &values, &Editing::default());
    assert_eq!(poly.get(by(62)).unwrap().at, Beat(1.0));
    // lengthened over the second whole, it takes it away
    values[first * 6 + 2] = json!(2.0);
    let covered = reported(&s, &values, &mono);
    assert!(covered.get(by(62)).is_none());
    assert_eq!(covered.events.len(), 3);
}

/// **A hand on the roll in events mode changes what a note sounds and not what
/// is written**, whatever the two lengths were: a `dur` a pattern stated stays
/// where the note held it all, less of it or more. A note drawn there holds no
/// `dur`, since nobody wrote one, and shortened it still holds none, so a page
/// writes it from what it sounds.
#[test]
fn a_hand_in_midi_mode_changes_the_sounding_length_alone() {
    let mut s = EventSequence::new(vec![
        Event::new(0.0, json!({"midinote": 60, "sustain": 1.0, "dur": 1.0})),
        Event::new(1.0, json!({"midinote": 62, "sustain": 0.8, "dur": 1.0})),
        Event::new(2.0, json!({"midinote": 64, "sustain": 1.1, "dur": 1.0})),
    ]);
    // a note drawn, two beats long
    let drawn = |s: &EventSequence| {
        let p = project(
            s,
            &YDomain::midi(),
            &Axis::constant(1.0),
            &Editing::default(),
        );
        p.note_ids
            .iter()
            .enumerate()
            .map(|(i, id)| (*id, p.notes[i * 5..i * 5 + 5].to_vec()))
            .collect::<Vec<_>>()
    };
    let report = |notes: &[(u64, Vec<f64>)], length: Option<f64>| {
        let mut values = Vec::new();
        for (id, q) in notes {
            values.extend([
                json!(id),
                json!(q[0]),
                json!(length.unwrap_or(q[1])),
                json!(q[2]),
                json!(q[3]),
                json!(q[4]),
            ]);
        }
        values
    };
    let mut values = report(&drawn(&s), None);
    values.extend([0.0, 3.0, 2.0, 67.0, 100.0, 0.0].map(|v| json!(v)));
    values[18] = json!(0);
    s = reported(&s, &values, &Editing::default());
    let lengths = |s: &EventSequence| -> Vec<(f64, Option<f64>)> {
        s.events
            .iter()
            .map(|e| {
                let keys = e.keys();
                (
                    render::sustain_of(keys),
                    keys.get("dur").and_then(Value::as_f64),
                )
            })
            .collect()
    };
    assert_eq!(lengths(&s)[3], (2.0, None), "nobody wrote its length");

    let after = reported(&s, &report(&drawn(&s), Some(0.5)), &Editing::default());
    let written = Some(1.0);
    assert_eq!(
        lengths(&after),
        [(0.5, written), (0.5, written), (0.5, written), (0.5, None)]
    );
}

/// **A join is drawn as a link**, and `join` and `unjoin` are the sequence's
/// own two edits over the notes named.
#[test]
fn joins_are_drawn_and_edited_by_the_notes_named() {
    let s = line();
    let ids: Vec<u64> = s.events.iter().map(|e| e.id).collect();
    let axis = Axis::constant(1.0);
    let join = intake(
        &s,
        "join",
        &[json!(ids[0]), json!(ids[1])],
        &axis,
        &YDomain::midi(),
        &Editing::default(),
    );
    let mut joined = s.clone();
    joined
        .edit(serde_json::from_value(join.payloads[0].clone()).unwrap())
        .unwrap();
    assert_eq!(join.label, "join");
    let p = project(&joined, &YDomain::midi(), &axis, &Editing::default());
    let at = |id: u64| p.note_ids.iter().position(|n| *n == id).unwrap();
    assert_eq!(p.joins, vec![at(ids[0]), at(ids[1])]);
    // the two joined draw one pitch line, across both, and nothing else
    // does: the third and the other channel are attacked, and bend nothing
    assert_eq!(
        p.lines,
        vec![vec![0.0, 60.0, 1.0, 60.0, 1.0, 62.0, 2.0, 62.0]]
    );
    let unjoin = intake(
        &joined,
        "unjoin",
        &[json!(ids[1])],
        &axis,
        &YDomain::midi(),
        &Editing::default(),
    );
    joined
        .edit(serde_json::from_value(unjoin.payloads[0].clone()).unwrap())
        .unwrap();
    let apart = project(&joined, &YDomain::midi(), &axis, &Editing::default());
    assert!(apart.joins.is_empty());
    assert!(apart.lines.is_empty(), "an attack cuts the line");
    let none = intake(
        &s,
        "join",
        &[],
        &axis,
        &YDomain::midi(),
        &Editing::default(),
    );
    assert_eq!(none.refusal.as_deref(), Some("nothing is selected"));
}

/// A line written as notation: three quarters on staff 0, voice 0.
#[cfg(feature = "notation")]
fn written_line() -> EventSequence {
    let mut s = EventSequence::new(vec![
        Event::new(
            0.0,
            json!({"midinote": 60, "dur": 1.0, "value": [1, 4], "staff": 0, "voice": 0}),
        ),
        Event::new(
            1.0,
            json!({"midinote": 60, "dur": 1.0, "value": [1, 4], "staff": 0, "voice": 0}),
        ),
        Event::new(
            2.0,
            json!({"midinote": 64, "dur": 1.0, "value": [1, 4], "staff": 0, "voice": 0}),
        ),
    ]);
    s.notation = Some(json!({"grid": {"meters": [{"measure": 0, "count": 4, "unit": 4}]}}));
    s
}

fn notation_editing() -> Editing {
    Editing {
        mode: Mode::Notation,
        ..Editing::default()
    }
}

/// The sequence a gesture in notation mode leaves, or why it was refused.
#[cfg(feature = "notation")]
fn in_notation(
    s: &EventSequence,
    tag: &str,
    values: &[Value],
    editing: &Editing,
) -> Result<EventSequence, String> {
    let intake = intake(
        s,
        tag,
        values,
        &Axis::constant(1.0),
        &YDomain::midi(),
        editing,
    );
    if let Some(why) = intake.refusal {
        return Err(why);
    }
    let mut after = s.clone();
    after
        .edit(serde_json::from_value(intake.payloads[0].clone()).unwrap())
        .unwrap();
    Ok(after)
}

/// The report of every note of `s` as the roll in `editing` draws it, with
/// `more` sextuples after.
fn drawn_report(s: &EventSequence, editing: &Editing, more: &[f64]) -> Vec<Value> {
    let p = project(s, &YDomain::midi(), &Axis::constant(1.0), editing);
    let mut values = Vec::new();
    for (i, id) in p.note_ids.iter().enumerate() {
        values.push(json!(id));
        values.extend(p.notes[i * 5..i * 5 + 5].iter().map(|v| json!(v)));
    }
    values.extend(more.iter().map(|v| json!(v)));
    values
}

/// **A note in notation mode is written**: it lands on the reading's grid
/// and a written value, in the voice edited, its pitch spelled; what it
/// sounds is derived; and a velocity moved is written as a dynamic.
#[cfg(feature = "notation")]
#[test]
fn a_note_in_notation_mode_lands_on_the_grid_and_a_written_value() {
    let s = written_line();
    let editing = Editing {
        voice: [0, 1],
        ..notation_editing()
    };
    let p = project(&s, &YDomain::midi(), &Axis::constant(1.0), &editing);
    assert_eq!(p.voices, vec![0, 0, 0, 0, 0, 0]);
    assert_eq!(p.dimmed, vec![1, 1, 1], "another voice is edited");
    let after = in_notation(
        &s,
        "notes",
        &drawn_report(&s, &editing, &[0.0, 3.05, 0.7, 67.0, 64.0, 0.0]),
        &editing,
    )
    .unwrap();
    let new = after
        .events
        .iter()
        .find(|e| e.keys()["midinote"] == json!(67.0))
        .unwrap();
    let keys = new.keys();
    assert_eq!(new.at, Beat(3.0));
    assert_eq!(keys["value"], json!([3, 16]), "a dotted eighth");
    assert_eq!(
        (keys["staff"].clone(), keys["voice"].clone()),
        (json!(0), json!(1))
    );
    assert_eq!(keys["pitches"][0]["step"], json!("g"));
    assert!(keys.get("sustain").is_some(), "derived");
    // the velocity of the first, moved: a dynamic
    let mut values = drawn_report(&after, &editing, &[]);
    values[4] = json!(120.0);
    let louder = in_notation(&after, "notes", &values, &editing).unwrap();
    let dynamic = louder.events[0].keys()["dynamic"].clone();
    assert!(
        dynamic.as_str().is_some_and(|d| d.starts_with('f')),
        "{dynamic}"
    );
}

/// **Two notes of one voice overlap only as a chord** where the part writes
/// voices, and freely where it writes ties.
#[cfg(feature = "notation")]
#[test]
fn notes_of_one_voice_overlap_only_as_a_chord_unless_written_with_ties() {
    let s = written_line();
    let editing = notation_editing();
    // the first lengthened over the second
    let mut values = drawn_report(&s, &editing, &[]);
    values[2] = json!(1.5);
    let why = in_notation(&s, "notes", &values, &editing).unwrap_err();
    // where, as the roll's ruler counts it
    assert!(why.contains("overlap at 1:2: "), "{why}");
    // a chord: a note that starts and ends with the first
    let chord = drawn_report(&s, &editing, &[0.0, 0.0, 1.0, 64.0, 64.0, 0.0]);
    assert!(in_notation(&s, "notes", &chord, &editing).is_ok());
    // written with ties, the overlap is kept
    let mut ties = s.clone();
    ties.parts = vec![
        serde_json::from_value(json!({"writing": {"polyphony": "ties", "voices_per_staff": 1}}))
            .unwrap(),
    ];
    assert!(in_notation(&ties, "notes", &values, &editing).is_ok());
    // monophonically, the overlap shortens the second instead
    let mono = Editing {
        monophonic: true,
        ..notation_editing()
    };
    let after = in_notation(&s, "notes", &values, &mono).unwrap();
    let second = &after.events[1];
    assert_eq!(
        (second.at, second.keys()["value"].clone()),
        (Beat(1.5), json!([1, 8]))
    );
}

/// **A roll in notation mode draws the section's slurs** by the notes it
/// draws, with whether each joins them; in events mode it draws none.
#[cfg(feature = "notation")]
#[test]
fn the_slurs_are_projected_by_the_notes_drawn() {
    let mut s = written_line();
    let ids: Vec<u64> = s.events.iter().map(|e| e.id).collect();
    s.notation = Some(json!({"spanners": [
        {"kind": "slur", "from": ids[0], "to": ids[1], "join": true},
        {"kind": "slur", "from": ids[1], "to": ids[2], "join": false},
        {"kind": "slur", "from": ids[0], "to": 999, "join": true},
    ]}));
    let drawn = project(
        &s,
        &YDomain::midi(),
        &Axis::constant(1.0),
        &notation_editing(),
    );
    assert_eq!(drawn.slurs, vec![0, 1, 1, 1, 2, 0]);
    let midi = project(
        &s,
        &YDomain::midi(),
        &Axis::constant(1.0),
        &Editing::default(),
    );
    assert!(midi.slurs.is_empty());
}

/// **The page's marks over a selection**: a staccato toggles, a tie makes
/// two notes of one pitch that touch one note, a slur is drawn joined where
/// the roll edits monophonically, and each is heard at once.
#[cfg(feature = "notation")]
#[test]
fn the_pages_marks_are_written_over_the_selection() {
    let s = written_line();
    let ids: Vec<Value> = s.events.iter().map(|e| json!(e.id)).collect();
    let editing = notation_editing();
    let short = in_notation(&s, "staccato", &ids[..1], &editing).unwrap();
    assert_eq!(short.events[0].keys()["articulations"], json!(["stacc"]));
    assert!(
        render::sustain_of(short.events[0].keys()) < render::sustain_of(short.events[1].keys()),
        "and heard short"
    );
    let back = in_notation(&short, "staccato", &ids[..1], &editing).unwrap();
    assert!(back.events[0].keys().get("articulations").is_none());
    // an accent and a tenuto beside it, by their MEI names, drawn by name
    let accented = in_notation(&s, "accent", &ids[..2], &editing).unwrap();
    let both = in_notation(&accented, "tenuto", &ids[..1], &editing).unwrap();
    assert_eq!(
        both.events[0].keys()["articulations"],
        json!(["acc", "ten"])
    );
    assert_eq!(both.events[1].keys()["articulations"], json!(["acc"]));
    let drawn = project(&both, &YDomain::midi(), &Axis::constant(1.0), &editing);
    assert_eq!(drawn.marks[..2], ["acc ten".to_string(), "acc".to_string()]);
    // a breath takes length from the note before the next attack
    let breathed = in_notation(&s, "breath", &ids[..1], &editing).unwrap();
    assert_eq!(breathed.events[0].keys()["breath"], json!("breath"));
    assert!(
        render::sustain_of(breathed.events[0].keys())
            < render::sustain_of(breathed.events[1].keys()),
        "and heard as the shortened note"
    );
    assert_eq!(
        project(&breathed, &YDomain::midi(), &Axis::constant(1.0), &editing).marks[0],
        "breath"
    );
    // a dynamic written on each selected note, and taken away
    let loud = in_notation(&s, "dynamic_ff", &ids[1..], &editing).unwrap();
    assert_eq!(loud.events[1].keys()["dynamic"], json!("ff"));
    assert_eq!(loud.events[2].keys()["dynamic"], json!("ff"));
    let quiet = in_notation(&loud, "dynamic_none", &ids[1..2], &editing).unwrap();
    assert!(quiet.events[1].keys().get("dynamic").is_none());
    // a tie: the two Cs are one note, a half
    let tied = in_notation(&s, "tie", &ids[..2], &editing).unwrap();
    assert_eq!(tied.events.len(), 2);
    assert_eq!(tied.events[0].keys()["value"], json!([1, 2]));
    assert!(
        in_notation(&s, "tie", &ids[1..], &editing).is_err(),
        "another pitch"
    );
    // a slur, joined where the roll edits monophonically
    let mono = Editing {
        monophonic: true,
        ..notation_editing()
    };
    let slurred = in_notation(&s, "slur", &ids[1..], &mono).unwrap();
    let spanner = slurred.notation.as_ref().unwrap()["spanners"][0].clone();
    assert_eq!(spanner["join"], json!(true));
    assert_eq!(slurred.events[2].keys()["joins"], ids[1]);
    let attacked = in_notation(&slurred, "slur_join", &ids[1..], &mono).unwrap();
    assert!(attacked.events[2].keys().get("joins").is_none());
    // in events mode a mark is refused
    let refused = intake(
        &s,
        "slur",
        &ids,
        &Axis::constant(1.0),
        &YDomain::midi(),
        &Editing::default(),
    );
    assert!(refused.refusal.is_some());
}

/// The written value of a length in beats.
#[test]
fn a_length_is_written_as_its_value() {
    assert_eq!(notation::value_of(1.5, 4), Some(json!([3, 8])));
    assert_eq!(notation::value_of(1.0 / 3.0, 4), Some(json!([1, 12])));
    assert_eq!(notation::value_of(0.0, 4), None);
}

/// **A piano part edited in notation mode is the page the score editor
/// reads**: a note drawn in the lower staff's voice is on that staff of the
/// page, where it is written, with nothing read anew.
#[cfg(feature = "notation")]
#[test]
fn a_piano_part_edited_in_notation_mode_is_its_page() {
    use clausters_document::events::reading::Transcription;
    use clausters_document::events::transcription::read;
    use clausters_notation::{Item, default_interpretation};

    let mut take = EventSequence::new(vec![
        Event::new(0.0, json!({"midinote": 72, "dur": 2.0})),
        Event::new(0.0, json!({"midinote": 48, "dur": 2.0})),
    ]);
    take.parts = vec![serde_json::from_value(json!({"name": "Piano", "staves": 2})).unwrap()];
    take.edit(EventsIntent::ToNotation {
        reading: Some(json!({"meter": "4/4"})),
        writing: None,
        interpretation: None,
    })
    .unwrap();
    let editing = Editing {
        voice: [1, 0],
        ..notation_editing()
    };
    let after = in_notation(
        &take,
        "notes",
        &drawn_report(&take, &editing, &[0.0, 2.0, 2.0, 43.0, 64.0, 0.0]),
        &editing,
    )
    .unwrap();
    let page = read(
        &after,
        &Transcription::of(&after),
        &default_interpretation(),
    )
    .unwrap()
    .sheet;
    let lower: Vec<(Vec<i32>, f64)> = page.staves[1].voices[0]
        .items
        .iter()
        .map(|item| {
            (
                item.pitches().iter().map(|p| p.midi()).collect(),
                item.dur().to_f64(),
            )
        })
        .collect();
    assert_eq!(lower, vec![(vec![48], 0.5), (vec![43], 0.5)]);
    assert!(matches!(
        page.staves[0].voices[0].items[0],
        Item::Note { .. }
    ));
}

/// The sequence a roll's report leaves, or why it was refused -- in any mode.
fn answered(
    s: &EventSequence,
    tag: &str,
    values: &[Value],
    editing: &Editing,
) -> Result<EventSequence, String> {
    let intake = intake(
        s,
        tag,
        values,
        &Axis::constant(1.0),
        &YDomain::midi(),
        editing,
    );
    if let Some(why) = intake.refusal {
        return Err(why);
    }
    let mut after = s.clone();
    after
        .edit(serde_json::from_value(intake.payloads[0].clone()).unwrap())
        .unwrap();
    Ok(after)
}

/// **A transposition in events mode is by semitones and octaves**, of the
/// selection or of every note, what it sounds moved with its family.
#[test]
fn a_transposition_in_midi_mode_moves_the_selection_or_every_note() {
    let s = sequence();
    let midi = |s: &EventSequence, i: usize| {
        let keys = s.events[i].keys();
        render::pitch_of(keys).midinote(&render::scale_of(keys))
    };
    let first = s.events[0].id;
    let after = answered(&s, "step_up", &[json!(first)], &Editing::default()).unwrap();
    assert_eq!(midi(&after, 0), 61.0);
    assert_eq!(midi(&after, 1), 69.0, "a note not selected stays");
    assert_eq!(after.events[0].keys()["instrument"], json!("bell"));
    let after = answered(&s, "octave_down", &[], &Editing::default()).unwrap();
    assert_eq!(midi(&after, 0), 48.0);
    assert_eq!(midi(&after, 1), 57.0);
    assert!((after.events[1].keys()["freq"].as_f64().unwrap() - 220.0).abs() < 1e-6);
    assert_eq!(after.events[2], s.events[2], "a marker is no note");
    let empty = EventSequence::new(vec![]);
    assert!(answered(&empty, "step_up", &[], &Editing::default()).is_err());
}

/// **A step in notation mode is a step of the key**: the next letter, with
/// the sign the key writes on it, and what it sounds follows.
#[test]
fn a_step_in_notation_mode_is_a_step_of_the_key() {
    let mut s = EventSequence::new(vec![Event::new(
        0.0,
        json!({"midinote": 64, "dur": 1.0, "value": [1, 4], "staff": 0, "voice": 0,
               "pitches": [{"step": "e", "alter": 0, "octave": 4}]}),
    )]);
    s.notation = Some(json!({"key": "D"}));
    let editing = notation_editing();
    let after = answered(&s, "step_up", &[], &editing).unwrap();
    let keys = after.events[0].keys();
    assert_eq!(
        keys["pitches"],
        json!([{"step": "f", "alter": 1, "octave": 4}])
    );
    assert_eq!(keys["midinote"].as_f64(), Some(66.0));
    let after = answered(&s, "octave_up", &[], &editing).unwrap();
    let keys = after.events[0].keys();
    assert_eq!(keys["pitches"][0]["step"], json!("e"));
    assert_eq!(keys["midinote"].as_f64(), Some(76.0));
    // after a change, of the key the note is in
    s.notation = Some(json!({
        "key": "C",
        "grid": {"meters": [{"count": 4, "unit": 4}], "keys": [[1, "D"]]},
    }));
    let after = answered(&s, "step_up", &[], &editing).unwrap();
    assert_eq!(after.events[0].keys()["pitches"][0]["alter"], json!(0));
    s.events[0].at = clausters_document::timebase::Beat(4.0);
    let after = answered(&s, "step_up", &[], &editing).unwrap();
    assert_eq!(after.events[0].keys()["pitches"][0]["alter"], json!(1));
}

/// **A selection by data marks every note sharing it**: a pitch, a
/// channel, a voice, among the notes the roll takes.
#[test]
fn a_selection_by_data_marks_every_note_that_shares_it() {
    let s = EventSequence::new(vec![
        Event::new(
            0.0,
            json!({"midinote": 60, "channel": 1, "staff": 0, "voice": 0}),
        ),
        Event::new(
            1.0,
            json!({"midinote": 64, "channel": 2, "staff": 0, "voice": 1}),
        ),
        Event::new(
            2.0,
            json!({"midinote": 60, "channel": 2, "staff": 1, "voice": 0}),
        ),
        Event::new(3.0, json!({"type": "osc", "addr": "/cue"})),
    ]);
    let id = |i: usize| s.events[i].id;
    let like =
        |tag: &str, ids: &[u64]| select_like(&s, tag, ids, &YDomain::midi(), &Editing::default());
    assert_eq!(like("select_pitch", &[id(0)]), vec![id(0), id(2)]);
    assert_eq!(like("select_channel", &[id(1)]), vec![id(1), id(2)]);
    assert_eq!(like("select_voice", &[id(0)]), vec![id(0)]);
    assert_eq!(like("select_staff", &[id(1)]), vec![id(0), id(1)]);
    assert!(
        like("select_pitch", &[id(3)]).is_empty(),
        "a marker is no note"
    );
    // in notation mode, only the voice edited is taken
    let notation = notation_editing();
    assert_eq!(
        select_like(&s, "select_pitch", &[id(0)], &YDomain::midi(), &notation),
        vec![id(0)]
    );
}

/// **A split is the document's in either mode**: the cut in the view's
/// units and the notes, one intent; in notation mode the halves' written
/// values are read again.
#[test]
fn a_split_is_the_documents_in_either_mode() {
    let s = EventSequence::new(vec![Event::new(
        0.0,
        json!({"midinote": 60, "dur": 2.0, "value": [1, 2], "staff": 0, "voice": 0}),
    )]);
    let id = s.events[0].id;
    for editing in [Editing::default(), notation_editing()] {
        let after = answered(&s, "split", &[json!(1.0), json!(id)], &editing).unwrap();
        assert_eq!(after.events.len(), 2);
        assert!(
            after
                .events
                .iter()
                .all(|e| e.keys()["value"] == json!([1, 4]))
        );
    }
    assert!(answered(&s, "split", &[json!(1.0)], &Editing::default()).is_err());
}

/// **In notation mode a roll is told how each note is written**: its written
/// value, its spelling and its marks, as a reader says them.
#[test]
fn a_roll_in_notation_mode_says_how_each_note_is_written() {
    let s = EventSequence::new(vec![Event::new(
        0.0,
        json!({"midinote": 66, "dur": 1.0, "value": [1, 4], "staff": 0, "voice": 0,
               "pitches": [{"step": "f", "alter": 1, "octave": 4}],
               "articulations": ["stacc"]}),
    )]);
    let p = project(
        &s,
        &YDomain::midi(),
        &Axis::constant(1.0),
        &notation_editing(),
    );
    assert_eq!(p.spelled, vec!["1/4  F#4  stacc".to_string()]);
    let midi = project(
        &s,
        &YDomain::midi(),
        &Axis::constant(1.0),
        &Editing::default(),
    );
    assert!(
        midi.spelled.is_empty(),
        "events mode writes nothing of a page"
    );
}

/// **A note's tint tells apart what the editing says**: in notation mode its
/// voice by default, its staff or its part when asked; the first is
/// untinted, and events mode tints nothing.
#[cfg(feature = "notation")]
#[test]
fn a_notes_tint_is_its_voice_its_staff_or_its_part() {
    let mut s = written_line();
    let mut second = s.events[2].keys().clone();
    second.insert("staff".into(), json!(1));
    s.events[2].data = clausters_document::Opaque(Value::Object(second));
    let axis = Axis::constant(1.0);
    let tinted = |color_by| {
        let editing = Editing {
            color_by,
            ..notation_editing()
        };
        project(&s, &YDomain::midi(), &axis, &editing).tints
    };
    assert_eq!(tinted(ColorBy::Voice), vec![0, 0, 0]);
    assert_eq!(tinted(ColorBy::Staff), vec![0, 0, 1]);
    assert!(
        project(&s, &YDomain::midi(), &axis, &Editing::default())
            .tints
            .is_empty()
    );
}

/// **In events mode the roll edits one channel or every one**: with one
/// edited, another channel's note is veiled and not taken by a selection by
/// data or a transposition of the whole, and a note made lands on the
/// channel edited; with every one edited nothing is veiled.
#[test]
fn a_roll_in_midi_mode_edits_the_channel_chosen() {
    let s = line();
    let axis = Axis::constant(1.0);
    let every = Editing::default();
    assert!(
        project(&s, &YDomain::midi(), &axis, &every)
            .dimmed
            .is_empty()
    );
    let second = Editing {
        channel: Some(1),
        ..Editing::default()
    };
    let p = project(&s, &YDomain::midi(), &axis, &second);
    let low = |keys: &Value| keys["midinote"] == json!(40);
    let taken: Vec<u8> = s.events.iter().map(|e| u8::from(!low(&e.data.0))).collect();
    assert_eq!(p.dimmed, taken, "only channel 2 is taken");
    let first = s.events.iter().find(|e| e.at.0 == 0.0).unwrap().id;
    let like =
        |editing: &Editing| select_like(&s, "select_pitch", &[first], &YDomain::midi(), editing);
    assert!(like(&second).is_empty(), "a veiled note selects nothing");
    assert_eq!(like(&every), vec![first]);
    let up = applied(
        &s,
        &intake(&s, "step_up", &[], &axis, &YDomain::midi(), &second),
    );
    let pitch = |s: &EventSequence, low_one: bool| {
        s.events
            .iter()
            .find(|e| e.data.0.get("channel").is_some() == low_one)
            .map(|e| e.data.0["midinote"].clone())
            .unwrap()
    };
    assert_eq!(pitch(&up, false), json!(60), "not taken");
    assert_eq!(pitch(&up, true), json!(41.0), "taken");
    // a note drawn on channel 1 lands on the channel edited
    let values = drawn_report(&s, &every, &[0.0, 5.0, 1.0, 70.0, 100.0, 0.0]);
    let made = reported(&s, &values, &second);
    let new = made.events.iter().find(|e| e.at.0 == 5.0).unwrap();
    assert_eq!(new.data.0["channel"], json!(1.0));
}

/// **A roll of a part edits the notes that begin in it**: the others are
/// veiled, a selection by data, a transposition of the whole and a monophonic
/// gesture leave them as they are; a note on the part's first beat is of it, a
/// note on its last is not, and a hair of rounding moves neither.
#[test]
fn a_roll_of_a_part_edits_the_notes_that_begin_in_it() {
    let note = |at: f64| Event::new(at, json!({"midinote": 60, "sustain": 1.0}));
    let s = EventSequence::new(vec![note(0.0), note(1.0), note(2.0), note(3.0)]);
    let ids: Vec<u64> = s.events.iter().map(|e| e.id).collect();
    let axis = Axis::constant(1.0);
    for hair in [0.0, 1e-9, -1e-9] {
        let part = Editing {
            part: Some([1.0 + hair, 3.0 + hair]),
            ..Editing::default()
        };
        let p = project(&s, &YDomain::midi(), &axis, &part);
        assert_eq!(p.dimmed, vec![1, 0, 0, 1]);
    }
    let part = Editing {
        part: Some([1.0, 3.0]),
        monophonic: true,
        ..Editing::default()
    };
    let like = select_like(&s, "select_pitch", &[ids[1]], &YDomain::midi(), &part);
    assert_eq!(like, ids[1..3].to_vec());
    let up = applied(
        &s,
        &intake(&s, "step_up", &[], &axis, &YDomain::midi(), &part),
    );
    let pitches: Vec<f64> = up
        .events
        .iter()
        .map(|e| e.data.0["midinote"].as_f64().unwrap())
        .collect();
    assert_eq!(pitches, vec![60.0, 61.0, 61.0, 60.0]);
    // the third note lengthened over the fourth, which is of another part
    let values: Vec<Value> = ids
        .iter()
        .enumerate()
        .flat_map(|(i, id)| {
            let len = if i == 2 { 1.5 } else { 1.0 };
            [
                json!(id),
                json!(i as f64),
                json!(len),
                json!(60.0),
                json!(100.0),
                json!(0.0),
            ]
        })
        .collect();
    let after = reported(&s, &values, &part);
    assert_eq!(after.get(ids[3]).unwrap().at, Beat(3.0), "not of the part");
}

/// **A slur taken away leaves the section as the document writes one**:
/// no empty list of spanners, and no section left with nothing in it.
#[cfg(feature = "notation")]
#[test]
fn a_slur_taken_away_leaves_no_empty_list() {
    let s = written_line();
    let ids: Vec<Value> = s.events.iter().map(|e| json!(e.id)).collect();
    let editing = notation_editing();
    let slurred = in_notation(&s, "slur", &ids[1..], &editing).unwrap();
    assert!(slurred.notation.is_some());
    let unslurred = in_notation(&slurred, "slur", &ids[1..], &editing).unwrap();
    assert_eq!(unslurred.notation, s.notation);
}

/// **A paste writes the notes whole**, keys and curves, at the position and in
/// the channel edited: beside what they were copied from, once they were cut,
/// and in another sequence. A join between two of them stays theirs.
#[test]
fn a_paste_writes_the_notes_copied_with_all_they_have() {
    let axis = Axis::constant(100.0);
    let mut s = curved();
    s.edit(EventsIntent::Join { ids: vec![1, 2] }).unwrap();
    let whole = |e: &Event| {
        let points: Vec<_> = e.automation.iter().map(|a| a.points.clone()).collect();
        (e.data.0["instrument"].clone(), points)
    };
    let ids = [json!(1), json!(2)];
    let doc = copies::copy(&s, &ids, &axis, &YDomain::midi()).unwrap();
    let clausters_document::clipboard::Content::Events { notes, .. } = &doc.content else {
        panic!("notes");
    };
    assert_eq!(notes.len(), 10, "and as a roll with no sequence takes them");
    let at = [json!(500.0), json!(doc.to_json())];
    let cut = answered(&s, "cut", &ids, &Editing::default()).unwrap();
    assert_eq!(cut.events.len(), s.events.len() - 2);
    for into in [&s, &cut, &EventSequence::default()] {
        let intake = intake(
            into,
            "paste",
            &at,
            &axis,
            &YDomain::midi(),
            &Editing::default(),
        );
        assert_eq!((intake.label.as_str(), &intake.said), ("paste", &None));
        let after = applied(into, &intake);
        assert_eq!(after.events.len(), into.events.len() + 2);
        let [first, second] = &after.events[after.events.len() - 2..] else {
            unreachable!()
        };
        assert_eq!((first.at.0, second.at.0), (5.0, 6.0));
        assert_eq!(whole(first), whole(&s.events[0]));
        assert_eq!(second.data.0["joins"], json!(first.id));
        assert!(into.get(first.id).is_none(), "an id of its own");
    }

    let edited = Editing {
        channel: Some(3),
        ..Editing::default()
    };
    let after = answered(&EventSequence::default(), "paste", &at, &edited).unwrap();
    assert!(after.events.iter().all(|e| e.data.0["channel"] == json!(3)));
}

/// **A paste into a format that cannot say a note's curves says so**, and
/// writes the notes without them.
#[test]
fn a_paste_says_what_a_format_leaves_out() {
    let axis = Axis::constant(100.0);
    let doc = copies::copy(&curved(), &[json!(1)], &axis, &YDomain::midi()).unwrap();
    let at = [json!(0.0), json!(doc.to_json())];
    let into = |midi| EventSequence {
        midi: Some(midi),
        ..EventSequence::default()
    };
    let pasted = |midi| {
        let s = into(midi);
        let intake = intake(
            &s,
            "paste",
            &at,
            &axis,
            &YDomain::midi(),
            &Editing::default(),
        );
        (applied(&s, &intake).events.remove(0), intake.said)
    };
    let (note, said) = pasted(clausters_document::events::MidiSpec::Midi1);
    assert!(note.automation.is_empty());
    assert_eq!(
        said.unwrap(),
        "pasted without the notes' curves, which MIDI 1.0 cannot say"
    );
    let (note, said) = pasted(clausters_document::events::MidiSpec::Midi2);
    assert_eq!((note.automation.len(), said), (1, None));
}

/// **Notes of a page keep what is written of them**, and those of a roll with
/// no sequence are written as drawn ones are.
#[cfg(feature = "notation")]
#[test]
fn a_paste_on_a_page_keeps_what_is_written() {
    let page = |events| EventSequence {
        page: true,
        ..EventSequence::new(events)
    };
    let s = page(vec![Event::new(
        0.0,
        json!({"midinote": 66, "dur": 1.0, "value": [1, 4], "staff": 0, "voice": 0,
               "pitches": [{"step": "f", "alter": 1, "octave": 4}],
               "articulations": ["stacc"]}),
    )]);
    let ids = [json!(s.events[0].id)];
    let doc = copies::copy(&s, &ids, &Axis::constant(1.0), &YDomain::midi()).unwrap();
    let paste = |doc: String| {
        answered(&s, "paste", &[json!(2.0), json!(doc)], &notation_editing())
            .unwrap()
            .events
            .remove(1)
    };
    let note = paste(doc.to_json());
    assert_eq!(note.at.0, 2.0);
    for key in ["value", "pitches", "articulations"] {
        assert_eq!(note.data.0[key], s.events[0].data.0[key], "{key}");
    }
    let note = paste("[7.0, 1.0, 60.0, 90.0, 0.0]".into());
    assert_eq!((note.at.0, &note.data.0["value"]), (2.0, &json!([1, 4])));
    assert!(
        answered(
            &s,
            "paste",
            &[json!(0.0), json!("hola")],
            &notation_editing()
        )
        .is_err()
    );
}

/// **A note held off its own pitch has its line**, though nothing in it moves.
#[test]
fn a_held_bend_draws_its_pitch() {
    let mut seq = EventSequence::new(vec![Event::new(
        0.0,
        json!({"midinote": 60, "sustain": 1.0, "channel": 1}),
    )]);
    let line = |seq: &EventSequence| {
        let axis = Axis::constant(100.0);
        project(seq, &YDomain::midi(), &axis, &Editing::default()).lines
    };
    for (value, drawn) in [(0.0, 0), (1.0, 1)] {
        let curve = json!({"id": 0, "target": {"bend": true}, "visible": true,
            "points": [{"at": 0.0, "value": value}]});
        seq.events[0].automation = vec![serde_json::from_value(curve).unwrap()];
        assert_eq!(line(&seq).len(), drawn, "bent by {value}");
    }
}

/// **A length written on a note is what it sounds from then on**: the old
/// length's sound goes with it, longer or shorter, in a voice that holds one
/// note at a time too.
#[cfg(feature = "notation")]
#[test]
fn a_length_written_on_a_note_is_what_it_sounds() {
    let note = |at: f64, midinote: i64| {
        Event::new(
            at,
            json!({"midinote": midinote, "dur": 1.0, "value": [1, 4], "sustain": 1.0,
                   "staff": 0, "voice": 0}),
        )
    };
    let s = EventSequence::new(vec![note(0.0, 60), note(4.0, 64)]);
    for (length, value) in [(0.5, json!([1, 8])), (2.0, json!([1, 2]))] {
        let editing = notation_editing();
        let mut values = drawn_report(&s, &editing, &[]);
        values[2] = json!(length);
        let after = in_notation(&s, "notes", &values, &editing).unwrap();
        let keys = after.events[0].keys();
        assert_eq!(keys["value"], value);
        assert_eq!(render::sustain_of(keys), length);
        assert_eq!(render::sustain_of(after.events[1].keys()), 1.0);
    }
    // covered by a note drawn over its end, one note at a time
    let editing = Editing {
        monophonic: true,
        ..notation_editing()
    };
    let values = drawn_report(&s, &editing, &[0.0, 0.5, 1.0, 72.0, 64.0, 0.0]);
    let after = in_notation(&s, "notes", &values, &editing).unwrap();
    let keys = after.events[0].keys();
    assert_eq!(
        (&keys["dur"], &keys["value"]),
        (&json!(0.5), &json!([1, 8]))
    );
    assert_eq!(render::sustain_of(keys), 0.5);
}

/// **A pitch moved or drawn is spelled in the key where it is**, in both
/// modes: a semitone under E in F major is E flat, and it is in C.
#[cfg(feature = "notation")]
#[test]
fn a_pitch_is_spelled_in_the_key_signature() {
    let mut s = EventSequence::new(vec![Event::new(
        0.0,
        json!({"midinote": 64, "dur": 1.0, "value": [1, 4], "staff": 0, "voice": 0,
               "pitches": [{"step": "e", "alter": 0, "octave": 4}]}),
    )]);
    let flat = json!([{"step": "e", "alter": -1, "octave": 4}]);
    for key in ["F", "C"] {
        s.notation = Some(json!({"key": key}));
        for editing in [notation_editing(), Editing::default()] {
            let mut values = drawn_report(&s, &editing, &[]);
            values[3] = json!(63.0);
            let after = in_notation(&s, "notes", &values, &editing).unwrap();
            assert_eq!(after.events[0].keys()["pitches"], flat, "{key}");
        }
        let down = answered(&s, "step_down", &[], &Editing::default()).unwrap();
        assert_eq!(down.events[0].keys()["pitches"], flat, "{key}");
        let editing = notation_editing();
        let drawn = drawn_report(&s, &editing, &[0.0, 2.0, 1.0, 63.0, 64.0, 0.0]);
        let after = in_notation(&s, "notes", &drawn, &editing).unwrap();
        assert_eq!(after.events[1].keys()["pitches"], flat, "{key}");
    }
}
