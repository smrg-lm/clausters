use serde_json::json;

use super::*;
use crate::history::History;

fn at(at: f64) -> Event {
    Event::new(at, Value::Null)
}

fn note(at: f64, midinote: i64) -> Event {
    Event::new(at, json!({"midinote": midinote, "instrument": "bell"}))
}

fn set(events: Vec<Event>) -> Opaque {
    payload(&EventsIntent::SetEvents { events })
}

fn beats(sequence: &EventSequence) -> Vec<f64> {
    sequence.events.iter().map(|e| e.at.0).collect()
}

#[test]
fn a_sequence_edited_through_a_history_inverts_to_the_events_it_started_from() {
    let mut history = History::new();
    let roll = history.register(EVENTS);
    let mut sequence = EventSequence::new(vec![at(0.0), at(1.0)]);
    let before = sequence.clone();

    let applied = history.apply(
        roll,
        &mut sequence,
        &set(vec![at(0.0), at(1.5), at(2.0)]),
        "edit the notes",
    );
    assert!(applied.applied);
    assert_eq!(sequence.events.len(), 3);

    for (structure, payload) in history.undo().expect("something to undo").legs {
        assert_eq!(structure, roll);
        sequence.apply(&payload);
    }
    assert_eq!(
        sequence.events, before.events,
        "where it started, ids and all"
    );
    assert_eq!(
        sequence.next_id, 4,
        "and the ids it minted are not minted again"
    );
}

#[test]
fn an_event_gets_an_id_and_keeps_it() {
    let mut sequence = EventSequence::new(vec![note(0.0, 60), note(1.0, 62)]);
    let ids: Vec<u64> = sequence.events.iter().map(|e| e.id).collect();
    assert_eq!(ids, vec![1, 2]);

    // A whole list without ids: the unchanged note keeps its id, the new one
    // gets the next, and the removed one's id is never handed out again.
    let change = sequence
        .edit(EventsIntent::SetEvents {
            events: vec![note(1.0, 62), note(2.0, 64)],
        })
        .unwrap();
    assert!(change.applied);
    let ids: Vec<u64> = sequence.events.iter().map(|e| e.id).collect();
    assert_eq!(ids, vec![2, 3]);
}

/// The defect ids end: removing note k handed note k+1 the data of note k,
/// because an edit named its event by position.
#[test]
fn removing_an_event_leaves_its_neighbours_theirs() {
    let mut sequence = EventSequence::new(vec![note(0.0, 60), note(1.0, 62), note(2.0, 64)]);
    sequence.edit(EventsIntent::Remove { id: 1 }).unwrap();
    sequence
        .edit(EventsIntent::Move {
            id: 2,
            at: Beat(3.0),
        })
        .unwrap();
    assert_eq!(beats(&sequence), vec![2.0, 3.0]);
    assert_eq!(sequence.get(2).unwrap().data.0["midinote"], json!(62));
    assert_eq!(sequence.get(3).unwrap().data.0["midinote"], json!(64));
}

#[test]
fn a_key_is_written_with_its_familys_coherence() {
    let mut sequence = EventSequence::new(vec![Event::new(
        0.0,
        json!({"freq": 440.0, "midinote": 69}),
    )]);
    sequence
        .edit(EventsIntent::Set {
            id: 1,
            key: "midinote".into(),
            value: json!(72),
        })
        .unwrap();
    let freq = sequence.get(1).unwrap().data.0["freq"].as_f64().unwrap();
    assert!((freq - 523.251_130_601_197_3).abs() < 1e-9);
}

#[test]
fn an_add_says_which_id_it_gave_and_keeps_the_order_it_was_made_in() {
    let mut sequence = EventSequence::new(vec![note(1.0, 60)]);
    let change = sequence
        .edit(EventsIntent::Add {
            event: note(1.0, 67),
        })
        .unwrap();
    assert_eq!(change.added, Some(2));
    assert_eq!(sequence.events[1].id, 2, "after the event already at 1.0");
    assert!(sequence.edit(EventsIntent::Remove { id: 9 }).is_err());
}

#[test]
fn a_resend_is_not_an_edit_and_leaves_no_entry() {
    let mut history = History::new();
    let roll = history.register(EVENTS);
    let mut sequence = EventSequence::new(vec![at(0.0)]);

    let applied = history.apply(roll, &mut sequence, &set(vec![at(0.0)]), "edit the notes");
    assert!(!applied.applied);
    assert_eq!(history.len(), 0);
}

#[test]
fn a_bare_list_still_reads_and_the_tempo_map_travels() {
    let sequence: EventSequence =
        serde_json::from_value(json!([{"at": 1.0, "data": {"midinote": 60}}])).unwrap();
    assert_eq!(sequence.events[0].id, 1);

    let mut sequence = sequence;
    let map = TempoMap::new(2.0);
    sequence
        .edit(EventsIntent::Tempo {
            tempo_map: Some(map.clone()),
        })
        .unwrap();
    let back: EventSequence =
        serde_json::from_str(&serde_json::to_string(&sequence).unwrap()).unwrap();
    assert_eq!(back.tempo_map, Some(map));
    assert_eq!(back, sequence);
}

#[test]
fn the_duration_is_where_the_last_note_stops() {
    let sequence = EventSequence::new(vec![
        Event::new(0.0, json!({"dur": 1.0, "legato": 1.0})),
        Event::new(2.0, json!({"sustain": 3.0})),
    ]);
    assert_eq!(sequence.duration(), 5.0);
}

#[test]
fn an_edit_in_another_vocabulary_is_refused_with_the_sequence_as_it_stands() {
    let mut sequence = EventSequence::new(vec![at(3.0)]);
    let applied = sequence.apply(&crate::points::payload(
        &crate::points::PointsIntent::SetPoints { points: Vec::new() },
    ));
    assert!(!applied.applied);
    assert!(applied.reason.is_some());
}

#[test]
fn the_verb_door_answers_in_json() {
    let mut sequence = EventSequence::new(vec![note(0.0, 60)]);
    let added: Value = serde_json::from_str(&call_json(
        &mut sequence,
        r#"{"verb":"apply","intent":{"intent":"add","event":{"at":2.0,"data":{"midinote":64}}}}"#,
    ))
    .unwrap();
    assert_eq!(added["id"], json!(2));
    assert_eq!(added["applied"], json!(true));
    let len: Value = serde_json::from_str(&call_json(&mut sequence, r#"{"verb":"len"}"#)).unwrap();
    assert_eq!(len["len"], json!(2));
    let undone: Value = serde_json::from_str(&call_json(
        &mut sequence,
        &json!({"verb": "apply", "intent": added["current"]}).to_string(),
    ))
    .unwrap();
    assert_eq!(undone["applied"], json!(true));
    assert_eq!(sequence.events.len(), 1);
    let bad: Value = serde_json::from_str(&call_json(&mut sequence, r#"{"verb":"nope"}"#)).unwrap();
    assert!(bad["error"].is_string());
}

#[test]
fn the_door_reads_ids_by_beat_and_curves_by_holder() {
    let mut sequence = EventSequence::new(vec![note(0.0, 60), note(1.0, 62), note(1.0, 64)]);
    let ask = |sequence: &mut EventSequence, request: Value| -> Value {
        serde_json::from_str(&call_json(sequence, &request.to_string())).unwrap()
    };
    assert_eq!(
        ask(&mut sequence, json!({"verb": "ids"}))["ids"],
        json!([1, 2, 3])
    );
    assert_eq!(
        ask(&mut sequence, json!({"verb": "ids", "at": 1.0}))["ids"],
        json!([2, 3])
    );
    assert_eq!(
        ask(&mut sequence, json!({"verb": "ids", "from": 0.5}))["ids"],
        json!([2, 3])
    );
    assert_eq!(
        ask(&mut sequence, json!({"verb": "ids", "to": 1.0}))["ids"],
        json!([1]),
        "the window is half-open"
    );
    let curve = json!({"id": 0, "target": {"cc": 1}, "points": [{"at": 0.0, "value": 1.0}]});
    let added = ask(
        &mut sequence,
        json!({"verb": "apply", "inverse": false,
               "intent": {"intent": "eventautomation", "id": 2, "automation": curve}}),
    );
    assert!(added.get("current").is_none(), "no inverse was asked for");
    let held = ask(&mut sequence, json!({"verb": "automation", "id": 2}));
    assert_eq!(held["automation"][0]["id"], added["id"]);
    assert_eq!(
        ask(&mut sequence, json!({"verb": "automation"}))["automation"],
        json!([])
    );
    assert_eq!(
        ask(&mut sequence, json!({"verb": "automation", "id": 99})),
        Value::Null
    );
}

#[test]
fn coalescing_is_per_verb_and_event() {
    let key = |intent: EventsIntent| coalesce_key(&payload(&intent));
    assert_eq!(
        key(EventsIntent::Move {
            id: 3,
            at: Beat(1.0)
        }),
        Some("events:move:3".into())
    );
    assert_eq!(key(EventsIntent::Remove { id: 3 }), None);
    assert_eq!(
        key(EventsIntent::SetEvents { events: Vec::new() }),
        Some(EVENTS.into())
    );
}

#[test]
fn a_sequence_goes_to_midi_and_back() {
    let mut sequence = EventSequence::new(vec![
        Event::new(
            0.0,
            json!({"midinote": 60, "velocity": 100, "sustain": 1.0}),
        ),
        Event::new(
            1.0,
            json!({"type": "midi", "midicmd": "cc", "cc": 7, "value": 99}),
        ),
        Event::new(2.0, json!({"type": "osc", "addr": "/x"})),
    ]);
    sequence.tempo_map = Some(TempoMap::new(4.0));
    let (events, tempo) = sequence.to_midi(96);
    assert_eq!(
        events,
        vec![
            (0, vec![0x90, 60, 100]),
            (96, vec![0x80, 60, 0]),
            (96, vec![0xB0, 7, 99]),
        ],
        "the osc event has no MIDI spelling"
    );
    assert_eq!(tempo, vec![(0, 250_000)]);

    let back = EventSequence::from_midi(96, &events, &tempo).unwrap();
    assert_eq!(
        back.events.len(),
        1,
        "the note; the CC is a sequence curve now"
    );
    assert_eq!(back.events[0].data.0["sustain"], json!(1.0));
    assert_eq!(back.automation[0].target.0, json!({"cc": 7, "channel": 0}));
    assert_eq!(
        (
            back.automation[0].points[0].at.0,
            back.automation[0].points[0].value
        ),
        (1.0, 99.0)
    );
    assert_eq!(back.tempo_map, Some(TempoMap::new(4.0)));
    let untimed = EventSequence::from_midi(96, &events, &[]).unwrap();
    assert_eq!(
        untimed.tempo_map,
        Some(TempoMap::new(2.0)),
        "a file's default 120"
    );
    assert!(mutates(r#"{"verb":"loadmidi"}"#) && !mutates(r#"{"verb":"midi"}"#));
}

#[test]
fn a_sequence_curve_and_a_notes_curve_are_set_whole_and_removed() {
    use crate::NodeId;
    use crate::multitrack::Automation;
    let mut sequence = EventSequence::new(vec![Event::new(0.0, json!({"midinote": 60}))]);
    let note = sequence.events[0].id;
    let mut cc = Automation::new(NodeId(0), Opaque(json!({"cc": 74})));
    cc.points.push(crate::Point {
        at: Beat(0.0),
        value: 0.5,
        data: Opaque::none(),
    });
    let sequence_curve = sequence
        .edit(EventsIntent::Automation {
            automation: cc.clone(),
        })
        .unwrap()
        .added
        .unwrap();
    assert!(
        sequence_curve > note,
        "a curve's id comes off the events' counter"
    );
    cc.id = NodeId(sequence_curve);
    cc.points.push(crate::Point {
        at: Beat(1.0),
        value: 1.0,
        data: Opaque::none(),
    });
    sequence
        .edit(EventsIntent::Automation {
            automation: cc.clone(),
        })
        .unwrap();
    assert_eq!(sequence.automation.len(), 1, "set whole, not added again");
    assert_eq!(sequence.automation[0].points.len(), 2);

    let bend = Automation::new(NodeId(0), Opaque(json!({"bend": true})));
    let curve = sequence
        .edit(EventsIntent::EventAutomation {
            id: note,
            automation: bend,
        })
        .unwrap()
        .added
        .unwrap();
    assert_eq!(sequence.events[0].automation[0].id, NodeId(curve));
    sequence
        .edit(EventsIntent::RemoveEventAutomation {
            id: note,
            curve: NodeId(curve),
        })
        .unwrap();
    assert!(sequence.events[0].automation.is_empty());
    sequence
        .edit(EventsIntent::RemoveAutomation {
            curve: NodeId(sequence_curve),
        })
        .unwrap();
    assert!(sequence.automation.is_empty());
    assert!(
        sequence
            .edit(EventsIntent::RemoveAutomation { curve: NodeId(99) })
            .is_err()
    );
}

/// **A MIDI spec admits the curves it can say**: MIDI 1.0 a note's pressure
/// and not its bend, MPE a bend and not a per-note CC, 2.0 both; no spec
/// admits a sequence curve over a bare control; and a spec the curves already there
/// cannot be said in is refused, the sequence left as it was.
#[test]
fn a_midi_spec_admits_the_curves_it_can_say() {
    let curve = |target: Value| Automation::new(NodeId(0), Opaque(target));
    let mut sequence = EventSequence::new(vec![note(0.0, 60)]);
    let id = sequence.events[0].id;
    let note_curve = |target: Value| EventsIntent::EventAutomation {
        id,
        automation: curve(target),
    };
    sequence
        .edit(EventsIntent::Midi {
            midi: Some(MidiSpec::Midi1),
        })
        .unwrap();
    assert!(sequence.edit(note_curve(json!({"pressure": true}))).is_ok());
    let refused = sequence
        .edit(note_curve(json!({"bend": true})))
        .unwrap_err();
    assert!(refused.contains("MIDI 1.0"), "{refused}");
    assert!(
        sequence
            .edit(EventsIntent::Automation {
                automation: curve(json!({"control": "cutoff"}))
            })
            .is_err(),
        "a bare control has no MIDI spelling"
    );
    assert!(
        sequence
            .edit(EventsIntent::Automation {
                automation: curve(json!({"cc": 74, "control": "cutoff"}))
            })
            .is_ok(),
        "a CC is one, whatever it reaches on the server"
    );

    let mpe = MidiSpec::Mpe {
        upper: false,
        members: 15,
    };
    sequence
        .edit(EventsIntent::Midi { midi: Some(mpe) })
        .unwrap();
    assert!(sequence.edit(note_curve(json!({"bend": true}))).is_ok());
    assert!(sequence.edit(note_curve(json!({"cc": 1}))).is_err());
    sequence
        .edit(EventsIntent::Midi {
            midi: Some(MidiSpec::Midi2),
        })
        .unwrap();
    assert!(sequence.edit(note_curve(json!({"cc": 1}))).is_ok());

    let before = sequence.clone();
    let back = sequence
        .edit(EventsIntent::Midi {
            midi: Some(MidiSpec::Midi1),
        })
        .unwrap_err();
    assert!(back.contains("bend"), "{back}");
    assert_eq!(sequence, before, "a refused spec changes nothing");
    sequence.edit(EventsIntent::Midi { midi: None }).unwrap();
    assert_eq!(sequence.midi, None, "for the server, everything is legal");
}

/// **A spec is written as the standards name it**, and a file read is MIDI 1.0.
#[test]
fn a_midi_spec_is_written_as_its_name() {
    assert_eq!(serde_json::to_value(MidiSpec::Midi1).unwrap(), json!("1.0"));
    assert_eq!(serde_json::to_value(MidiSpec::Midi2).unwrap(), json!("2.0"));
    assert_eq!(
        serde_json::from_value::<MidiSpec>(json!({"mpe": {"upper": true}})).unwrap(),
        MidiSpec::Mpe {
            upper: true,
            members: 15
        }
    );
    let read = EventSequence::from_midi(480, &[(0, vec![0x90, 60, 100])], &[]).unwrap();
    assert_eq!(read.midi, Some(MidiSpec::Midi1));
}

/// Beats of `ppq` 4, as a file's ticks.
fn ticks(messages: &[(f64, Vec<u8>)]) -> Vec<(u32, Vec<u8>)> {
    messages
        .iter()
        .map(|(beat, bytes)| ((beat * 4.0) as u32, bytes.clone()))
        .collect()
}

/// **A channel's streams are sequence curves, and a note's pressure its own**: a CC,
/// the bend (through the channel's RPN 0 range) and channel pressure on
/// channel 2 are that channel's sequence curves, each message a step; poly pressure is
/// the note's own curve on its key; the RPN is consumed and a program
/// change stays an event.
#[test]
fn a_files_streams_are_sequence_curves_and_a_notes_pressure_its_own() {
    let file = ticks(&[
        (0.0, vec![0xB2, 101, 0]),
        (0.0, vec![0xB2, 100, 0]),
        (0.0, vec![0xB2, 6, 12]),
        (0.0, vec![0xC2, 5]),
        (0.0, vec![0x92, 60, 100]),
        (0.0, vec![0xB2, 7, 100]),
        (1.0, vec![0xB2, 7, 50]),
        (1.0, vec![0xE2, 0x00, 0x60]),
        (1.5, vec![0xD2, 127]),
        (0.5, vec![0xA2, 60, 64]),
        (2.0, vec![0x82, 60, 0]),
    ]);
    let s = EventSequence::from_midi(4, &file, &[]).unwrap();
    assert_eq!(s.midi, Some(MidiSpec::Midi1));
    let curve = |target: Value| s.automation.iter().find(|l| l.target.0 == target).unwrap();
    let volume = curve(json!({"cc": 7, "channel": 2}));
    let points: Vec<(f64, f64)> = volume.points.iter().map(|p| (p.at.0, p.value)).collect();
    assert_eq!(points, [(0.0, 100.0), (1.0, 50.0)]);
    // 0x60 << 7 is 12288, a half of the way up: 6 of the channel's 12.
    assert_eq!(
        curve(json!({"bend": true, "channel": 2})).points[1].value,
        6.0
    );
    assert_eq!(
        curve(json!({"pressure": true, "channel": 2})).points[1].value,
        1.0
    );
    let note = s
        .events
        .iter()
        .find(|e| e.keys().get("midinote").is_some())
        .unwrap();
    assert_eq!(note.automation[0].target.0, json!({"pressure": true}));
    assert_eq!(
        note.automation[0].points[1].at.0, 0.5,
        "from the note's start"
    );
    let kept: Vec<String> = s
        .events
        .iter()
        .filter_map(|e| {
            e.keys()
                .get("midicmd")
                .and_then(Value::as_str)
                .map(String::from)
        })
        .collect();
    assert_eq!(kept, ["program"], "the RPN is consumed, the program kept");
    assert!(
        s.automation
            .iter()
            .chain(&note.automation)
            .all(|c| c.id.0 != 0)
    );
}

/// **A value read from MIDI holds until the next one**, and before a stream's
/// first message it is where MIDI rests: a bend centered, a pedal up, a key
/// with no pressure. What was put there is no message, so the file written
/// again says what the one read said.
#[test]
fn a_value_read_from_midi_holds_until_the_next() {
    let file = ticks(&[
        (0.0, vec![0x90, 60, 100]),
        (1.0, vec![0xE0, 0x00, 0x60]),
        (1.0, vec![0xB0, 64, 127]),
        (1.0, vec![0xB0, 7, 100]),
        (1.0, vec![0xA0, 60, 127]),
        (3.0, vec![0xE0, 0x00, 0x40]),
        (3.0, vec![0xB0, 64, 0]),
        (3.0, vec![0xB0, 7, 50]),
        (3.0, vec![0xA0, 60, 0]),
        (4.0, vec![0x80, 60, 0]),
    ]);
    let s = EventSequence::from_midi(4, &file, &[]).unwrap();
    let note = s.events.iter().find(|e| !e.automation.is_empty()).unwrap();
    let said = |target: Value| {
        let mut curves = s.automation.iter().chain(&note.automation);
        let points = &curves.find(|l| l.target.0 == target).unwrap().points;
        [0.5, 2.0, 3.5].map(|at| crate::multitrack::nodes::value_at(points, Beat(at)))
    };
    assert_eq!(said(json!({"bend": true, "channel": 0})), [0.0, 1.0, 0.0]);
    assert_eq!(said(json!({"cc": 64, "channel": 0})), [0.0, 127.0, 0.0]);
    assert_eq!(said(json!({"pressure": true})), [0.0, 1.0, 0.0]);
    // nothing says where a volume was before its first message
    assert_eq!(said(json!({"cc": 7, "channel": 0})), [100.0, 100.0, 50.0]);
    let streams = |events: &[(u32, Vec<u8>)]| -> Vec<(u32, Vec<u8>)> {
        let mut kept: Vec<_> = (events.iter())
            .filter(|(_, bytes)| !matches!(bytes[0] & 0xF0, 0x80 | 0x90))
            .cloned()
            .collect();
        kept.sort();
        kept
    };
    assert_eq!(streams(&s.to_midi(4).0), streams(&file));
}

/// **An MPE zone's member channels are its notes'**: the configuration
/// declares the lower zone, each member channel's bend (48 semitones by
/// default), pressure and CC 74 are the note's own curve on it -- the
/// first sent just before its note-on -- and the master's bend is a sequence curve over
/// the whole zone.
#[test]
fn an_mpe_zones_members_are_its_notes() {
    let file = ticks(&[
        (0.0, vec![0xB0, 101, 0]),
        (0.0, vec![0xB0, 100, 6]),
        (0.0, vec![0xB0, 6, 15]),
        (0.0, vec![0xE0, 0x00, 0x50]),
        (0.0, vec![0xE1, 0x00, 0x48]),
        (0.0, vec![0x91, 60, 100]),
        (0.0, vec![0xE2, 0x00, 0x40]),
        (0.0, vec![0x92, 64, 100]),
        (1.0, vec![0xD2, 64]),
        (1.0, vec![0xB2, 74, 127]),
        (2.0, vec![0x81, 60, 0]),
        (2.0, vec![0x82, 64, 0]),
    ]);
    let s = EventSequence::from_midi(4, &file, &[]).unwrap();
    assert_eq!(
        s.midi,
        Some(MidiSpec::Mpe {
            upper: false,
            members: 15
        })
    );
    let notes: Vec<&Event> = s.events.iter().collect();
    assert_eq!(notes.len(), 2, "no message is left an event");
    let bend = &notes[0].automation[0];
    assert_eq!(bend.target.0, json!({"bend": true}));
    // 0x48 << 7 is 9216: 1024 of 8192 up, an eighth of 48.
    assert_eq!(bend.points[0].value, 6.0);
    let second: Vec<Value> = notes[1]
        .automation
        .iter()
        .map(|c| c.target.0.clone())
        .collect();
    assert!(second.contains(&json!({"pressure": true})));
    assert!(second.contains(&json!({"timbre": true})));
    let master = &s.automation[0];
    assert_eq!(master.target.0, json!({"bend": true}), "the whole zone's");
}

/// **What is read is what is written**: a sequence's sequence curves as its channels'
/// messages, a note's pressure as poly pressure, and a ramp sampled where the
/// message changes; in MPE a member channel per note, the configuration first
/// and a note's first bend before its on.
#[test]
fn a_sequence_writes_its_curves_as_the_spec_says_them() {
    let curve = |target: Value, points: &[(f64, f64, i32)]| {
        let mut c = Automation::new(NodeId(0), Opaque(target));
        c.points = points
            .iter()
            .map(|(at, value, shape)| crate::Point {
                at: Beat(*at),
                value: *value,
                data: Opaque(json!({"shape": shape})),
            })
            .collect();
        c
    };
    let mut s = EventSequence::new(vec![note(0.0, 60)]);
    s.edit(EventsIntent::Midi {
        midi: Some(MidiSpec::Midi1),
    })
    .unwrap();
    s.edit(EventsIntent::Automation {
        automation: curve(
            json!({"cc": 1, "channel": 0}),
            &[(0.0, 0.0, 1), (1.0, 127.0, 0)],
        ),
    })
    .unwrap();
    let id = s.events[0].id;
    s.edit(EventsIntent::EventAutomation {
        id,
        automation: curve(json!({"pressure": true}), &[(0.0, 0.5, 0)]),
    })
    .unwrap();
    let (written, _) = s.to_midi(64);
    let ccs: Vec<&Vec<u8>> = written
        .iter()
        .filter(|(_, b)| b[0] == 0xB0)
        .map(|(_, b)| b)
        .collect();
    assert!(ccs.len() > 10, "the ramp is sampled: {}", ccs.len());
    assert_eq!(ccs.last().unwrap()[2], 127);
    assert!(
        written.iter().any(|(_, b)| *b == vec![0xA0, 60, 64]),
        "the note's pressure is poly pressure"
    );

    let mut mpe = EventSequence::new(vec![note(0.0, 60), note(0.0, 64)]);
    mpe.edit(EventsIntent::Midi {
        midi: Some(MidiSpec::Mpe {
            upper: false,
            members: 15,
        }),
    })
    .unwrap();
    let first = mpe.events[0].id;
    mpe.edit(EventsIntent::EventAutomation {
        id: first,
        automation: curve(json!({"bend": true}), &[(0.0, 6.0, 0)]),
    })
    .unwrap();
    let (written, _) = mpe.to_midi(64);
    assert_eq!(
        written[..3]
            .iter()
            .map(|(_, b)| b.clone())
            .collect::<Vec<_>>(),
        [vec![0xB0, 101, 0], vec![0xB0, 100, 6], vec![0xB0, 6, 15]]
    );
    let ons: Vec<u8> = written
        .iter()
        .filter(|(_, b)| b[0] & 0xF0 == 0x90)
        .map(|(_, b)| b[0] & 0x0F)
        .collect();
    assert_eq!(ons.len(), 2);
    assert_ne!(ons[0], ons[1], "a member channel each");
    assert!(ons.iter().all(|c| (1..=15).contains(c)));
    let bend = written
        .iter()
        .position(|(_, b)| b[0] & 0xF0 == 0xE0)
        .unwrap();
    let on = written
        .iter()
        .position(|(_, b)| b[0] & 0xF0 == 0x90 && b[1] == 60)
        .unwrap();
    assert!(bend < on, "the note's first bend before its on");
    assert_eq!(
        written[bend].1,
        vec![0xE0 | ons[0], 0x00, 0x48],
        "6 of 48 up"
    );

    // And back: the file read is the sequence written.
    let back = EventSequence::from_midi(64, &written, &[]).unwrap();
    assert_eq!(back.midi, mpe.midi);
    let bent = back
        .events
        .iter()
        .find(|e| e.keys().get("midinote").and_then(Value::as_f64) == Some(60.0))
        .unwrap();
    assert_eq!(bent.automation[0].points[0].value, 6.0);
}

/// **A MIDI 2.0 sequence is its clip's packets, and back**: a note at 16-bit
/// velocity, its bend as a per-note pitch bend, its timbre as the registered
/// per-note controller 74 and a CC as an assignable one, a sequence curve as a 32-bit
/// channel controller, the tempo as a Set Tempo -- and read back, the same
/// sequence, MIDI 2.0.
#[test]
fn a_midi2_sequence_is_its_clips_packets_and_back() {
    let curve = |target: Value, value: f64| {
        let mut c = Automation::new(NodeId(0), Opaque(target));
        c.points = vec![crate::Point {
            at: Beat(0.0),
            value,
            data: Opaque(json!({"shape": 0})),
        }];
        c
    };
    let mut s = EventSequence::new(vec![Event::new(
        0.0,
        json!({"midinote": 60, "velocity": 100, "sustain": 1.0}),
    )]);
    s.tempo_map = Some(TempoMap::new(2.0));
    s.edit(EventsIntent::Midi {
        midi: Some(MidiSpec::Midi2),
    })
    .unwrap();
    let id = s.events[0].id;
    for (target, value) in [
        (json!({"bend": true}), 12.0),
        (json!({"timbre": true}), 0.5),
        (json!({"cc": 1}), 64.0),
    ] {
        s.edit(EventsIntent::EventAutomation {
            id,
            automation: curve(target, value),
        })
        .unwrap();
    }
    s.edit(EventsIntent::Automation {
        automation: curve(json!({"cc": 7, "channel": 0}), 100.0),
    })
    .unwrap();
    let packets = s.to_ump(480);
    let status = |words: &[u32]| (words[0] >> 28, (words[0] >> 20) & 0xF);
    let kinds: Vec<(u32, u32)> = packets.iter().map(|(_, w)| status(w)).collect();
    assert!(kinds.iter().any(|k| k.0 == 0xD), "a Set Tempo");
    assert!(kinds.contains(&(0x4, 0x9)), "the note on");
    assert!(kinds.contains(&(0x4, 0x6)), "a per-note pitch bend");
    assert!(kinds.contains(&(0x4, 0x0)), "the registered per-note 74");
    assert!(
        kinds.contains(&(0x4, 0x1)),
        "an assignable per-note controller"
    );
    assert!(kinds.contains(&(0x4, 0xB)), "the channel's CC");
    let bend = packets
        .iter()
        .find(|(_, w)| status(w) == (0x4, 0x6))
        .unwrap();
    assert_eq!(bend.1[1], 0xA000_0000, "12 of 48 semitones up");

    let back = EventSequence::from_ump(480, &packets).unwrap();
    assert_eq!(back.midi, Some(MidiSpec::Midi2));
    assert_eq!(back.tempo_map, Some(TempoMap::new(2.0)));
    assert_eq!(back.events.len(), 1);
    let keys = back.events[0].keys();
    assert_eq!(keys["midinote"], json!(60.0));
    assert!((keys["velocity"].as_f64().unwrap() - 100.0).abs() < 0.01);
    let value_of = |target: Value| {
        back.events[0]
            .automation
            .iter()
            .find(|c| c.target.0 == target)
            .map(|c| c.points[0].value)
    };
    assert_eq!(value_of(json!({"bend": true})), Some(12.0));
    assert!((value_of(json!({"timbre": true})).unwrap() - 0.5).abs() < 1e-6);
    assert!((value_of(json!({"cc": 1})).unwrap() - 64.0).abs() < 1e-4);
    assert_eq!(back.automation[0].target.0, json!({"cc": 7, "channel": 0}));
    assert!((back.automation[0].points[0].value - 100.0).abs() < 1e-4);
}

/// A curve's points as `(at, value)`, linear.
fn ramp(target: Value, points: &[(f64, f64)]) -> Automation<Beat> {
    let mut c = Automation::new(NodeId(0), Opaque(target));
    c.points = points
        .iter()
        .map(|&(at, value)| crate::Point {
            at: Beat(at),
            value,
            data: Opaque(json!({"shape": 1})),
        })
        .collect();
    c
}

/// Three notes from beat 1 for two beats on channel 0, and one on channel 1.
fn chord() -> EventSequence {
    let note = |midinote: i64, channel: i64| {
        Event::new(
            1.0,
            json!({"midinote": midinote, "sustain": 2.0, "channel": channel}),
        )
    };
    EventSequence::new(vec![note(60, 0), note(64, 0), note(67, 0), note(72, 1)])
}

/// **A sequence curve given to its notes becomes each one's own**: the notes on its
/// channel take the stretch their span covers -- from the value where they
/// begin to the value where they end -- the sequence curve goes, and a note on another
/// channel is untouched.
#[test]
fn a_sequence_curve_given_to_its_notes_is_each_ones_own() {
    let mut s = chord();
    let curve = s
        .edit(EventsIntent::Automation {
            automation: ramp(
                json!({"bend": true, "channel": 0}),
                &[(0.0, 0.0), (4.0, 4.0)],
            ),
        })
        .unwrap()
        .added
        .unwrap();
    s.edit(EventsIntent::AutomationToEvents {
        curve: NodeId(curve),
    })
    .unwrap();
    assert!(
        s.automation.is_empty(),
        "the sequence curve is the notes' now"
    );
    for event in &s.events[..3] {
        let bend = &event.automation[0];
        assert_eq!(bend.target.0, json!({"bend": true}));
        let points: Vec<(f64, f64)> = bend.points.iter().map(|p| (p.at.0, p.value)).collect();
        assert_eq!(points, [(0.0, 1.0), (2.0, 3.0)], "beat 1 to 3 of the ramp");
    }
    assert!(
        s.events[3].automation.is_empty(),
        "channel 1 is not the sequence curve's"
    );
}

/// **A chord gives its sequence curve back**: its notes' curves agree where they sound
/// at once, so gathering them is the sequence curve over their span, on their channel;
/// the notes' curves go.
#[test]
fn a_chords_curves_gather_back_into_its_sequence_curve() {
    let mut s = chord();
    let curve = s
        .edit(EventsIntent::Automation {
            automation: ramp(
                json!({"bend": true, "channel": 0}),
                &[(0.0, 0.0), (4.0, 4.0)],
            ),
        })
        .unwrap()
        .added
        .unwrap();
    s.edit(EventsIntent::AutomationToEvents {
        curve: NodeId(curve),
    })
    .unwrap();
    let back = s
        .edit(EventsIntent::EventsToAutomation {
            target: Opaque(json!({"bend": true})),
            channel: None,
        })
        .unwrap()
        .added
        .unwrap();
    assert_eq!(s.automation[0].id, NodeId(back));
    assert_eq!(
        s.automation[0].target.0,
        json!({"bend": true, "channel": 0})
    );
    let points: Vec<(f64, f64)> = s.automation[0]
        .points
        .iter()
        .map(|p| (p.at.0, p.value))
        .collect();
    assert_eq!(
        points,
        [(1.0, 1.0), (3.0, 3.0)],
        "the stretch the notes held"
    );
    assert!(s.events.iter().all(|e| e.automation.is_empty()));
}

/// **Notes that disagree cannot be one channel's**: two sounding at once with
/// different curves are refused, and say which; a bend curve of the sequence over a note with
/// a bend of its own is refused, since a bend adds; and a sequence curve the spec
/// cannot say of one note stays a sequence curve.
#[test]
fn the_scopes_refuse_what_they_cannot_hold() {
    let mut s = chord();
    let (a, b) = (s.events[0].id, s.events[1].id);
    for (id, to) in [(a, 1.0), (b, 0.5)] {
        s.edit(EventsIntent::EventAutomation {
            id,
            automation: ramp(json!({"pressure": true}), &[(0.0, 0.0), (2.0, to)]),
        })
        .unwrap();
    }
    let before = s.clone();
    let refused = s
        .edit(EventsIntent::EventsToAutomation {
            target: Opaque(json!({"pressure": true})),
            channel: None,
        })
        .unwrap_err();
    assert!(
        refused.contains(&a.to_string()) && refused.contains(&b.to_string()),
        "{refused}"
    );
    assert_eq!(s, before, "refused, nothing moved");

    s.edit(EventsIntent::EventAutomation {
        id: a,
        automation: ramp(json!({"bend": true}), &[(0.0, 1.0)]),
    })
    .unwrap();
    let curve = s
        .edit(EventsIntent::Automation {
            automation: ramp(json!({"bend": true}), &[(0.0, 2.0)]),
        })
        .unwrap()
        .added
        .unwrap();
    let twice = s
        .edit(EventsIntent::AutomationToEvents {
            curve: NodeId(curve),
        })
        .unwrap_err();
    assert!(twice.contains("heard twice"), "{twice}");

    let mut one = chord();
    one.edit(EventsIntent::Midi {
        midi: Some(MidiSpec::Midi1),
    })
    .unwrap();
    let cc = one
        .edit(EventsIntent::Automation {
            automation: ramp(json!({"cc": 7}), &[(0.0, 100.0)]),
        })
        .unwrap()
        .added
        .unwrap();
    assert!(
        one.edit(EventsIntent::AutomationToEvents { curve: NodeId(cc) })
            .unwrap_err()
            .contains("MIDI 1.0")
    );
}

#[test]
fn the_notation_section_is_kept_as_it_was_written() {
    // what a score says that is no note's: here its key, and a slur between
    // two events named by their ids
    let section = json!({
        "key": "Eb",
        "spanners": [{"kind": "slur", "from": 1, "to": 2}],
    });
    let written = json!({
        "events": [
            {"id": 1, "at": 0.0, "data": {"pitches": [{"step": "e", "alter": -1, "octave": 4}]}},
            {"id": 2, "at": 1.0, "data": {"midinote": 65}},
        ],
        "notation": section,
    });
    let mut sequence: EventSequence = serde_json::from_value(written).unwrap();
    assert_eq!(sequence.notation, Some(section.clone()));
    assert!(
        sequence.extra.is_empty(),
        "it is a field of the sequence's own"
    );
    // an edit to the events leaves it where it is, but for a slur over notes
    // that are gone
    let mut history = History::new();
    let roll = history.register(EVENTS);
    history.apply(roll, &mut sequence, &set(vec![at(0.0)]), "set the events");
    assert_eq!(beats(&sequence), vec![0.0]);
    assert_eq!(sequence.notation, Some(json!({"key": "Eb"})));
    for (_, payload) in history.undo().unwrap().legs {
        sequence.apply(&payload);
    }
    assert_eq!(sequence.notation, Some(section.clone()));
    let back = serde_json::to_value(&sequence).unwrap();
    assert_eq!(back["notation"], section);
    // and a sequence that came from no score writes none
    let bare = serde_json::to_value(EventSequence::new(vec![at(0.0)])).unwrap();
    assert!(bare.get("notation").is_none());
}

/// **A channel group is edited as one**: the same lane on each channel of a
/// staff of several voices, each naming the group -- a point given to one is
/// given to all, a lane of another group or target is left alone, and taking
/// one away takes the group.
#[test]
fn a_channel_group_is_edited_and_removed_as_one() {
    use crate::NodeId;
    use crate::multitrack::Automation;
    let mut sequence = EventSequence::new(vec![Event::new(0.0, json!({"midinote": 60}))]);
    let lane = |channel: i64, group: &str| {
        Automation::new(
            NodeId(0),
            Opaque(json!({"cc": 11, "channel": channel, "group": group})),
        )
    };
    let mut ids = Vec::new();
    for automation in [lane(0, "staff 1"), lane(1, "staff 1"), lane(2, "staff 2")] {
        ids.push(
            sequence
                .edit(EventsIntent::Automation { automation })
                .unwrap()
                .added
                .unwrap(),
        );
    }
    let mut edited = lane(0, "staff 1");
    edited.id = NodeId(ids[0]);
    edited.points.push(crate::Point {
        at: Beat(2.0),
        value: 64.0,
        data: Opaque::none(),
    });
    sequence
        .edit(EventsIntent::Automation { automation: edited })
        .unwrap();
    let points = |sequence: &EventSequence, id: u64| {
        sequence
            .automation
            .iter()
            .find(|a| a.id == NodeId(id))
            .map(|a| a.points.len())
    };
    assert_eq!(
        points(&sequence, ids[1]),
        Some(1),
        "the group's other channel"
    );
    assert_eq!(points(&sequence, ids[2]), Some(0), "another group's lane");
    sequence
        .edit(EventsIntent::RemoveAutomation {
            curve: NodeId(ids[1]),
        })
        .unwrap();
    assert_eq!(sequence.automation.len(), 1, "the group went whole");
}

// ---- the rules the vocabulary keeps, over every verb ----

/// A chord whose channel-0 notes each hold a bend of their own, and a
/// sequence curve beside them: what every verb has something to act on in.
/// Answers the sequence curve's id and the first note's bend's.
fn every_verb_fixture() -> (EventSequence, NodeId, NodeId) {
    let mut s = chord();
    let bend = s
        .edit(EventsIntent::Automation {
            automation: ramp(
                json!({"bend": true, "channel": 0}),
                &[(0.0, 0.0), (4.0, 4.0)],
            ),
        })
        .unwrap()
        .added
        .unwrap();
    s.edit(EventsIntent::AutomationToEvents {
        curve: NodeId(bend),
    })
    .unwrap();
    let cc = s
        .edit(EventsIntent::Automation {
            automation: ramp(json!({"cc": 74, "channel": 0}), &[(0.0, 0.0), (4.0, 1.0)]),
        })
        .unwrap()
        .added
        .unwrap();
    let held = s.events[0].automation[0].id;
    // a line that goes on: 100 joins the chord's top note, 101 does not yet
    for (id, at, joins) in [(100, 3.0, Some(4)), (101, 5.0, None)] {
        let mut keys = json!({"midinote": 74, "sustain": 1.0, "channel": 1});
        if let Some(from) = joins {
            keys["joins"] = json!(from);
        }
        s.edit(EventsIntent::Add {
            event: Event {
                id,
                ..Event::new(at, keys)
            },
        })
        .unwrap();
    }
    (s, NodeId(cc), held)
}

/// One of each verb over [`every_verb_fixture`], checked like the
/// multitrack's: an exhaustive match numbers the verbs, so a new one fails
/// to compile until it has an entry here.
fn every_verb(cc: NodeId, held: NodeId) -> Vec<EventsIntent> {
    #[allow(unused_mut)]
    let mut all = vec![
        EventsIntent::SetEvents {
            events: vec![note(3.0, 48)],
        },
        EventsIntent::Add {
            event: note(5.0, 70),
        },
        EventsIntent::Remove { id: 4 },
        EventsIntent::Move {
            id: 4,
            at: Beat(2.5),
        },
        EventsIntent::Set {
            id: 4,
            key: "midinote".into(),
            value: json!(73),
        },
        EventsIntent::Keys {
            id: 4,
            data: Opaque(json!({"midinote": 59})),
        },
        EventsIntent::Tempo {
            tempo_map: Some(TempoMap::new(3.0)),
        },
        EventsIntent::Automation {
            automation: ramp(json!({"cc": 1}), &[(0.0, 0.5)]),
        },
        EventsIntent::RemoveAutomation { curve: cc },
        EventsIntent::EventAutomation {
            id: 4,
            automation: ramp(json!({"pressure": true}), &[(0.0, 0.25)]),
        },
        EventsIntent::RemoveEventAutomation { id: 1, curve: held },
        // MIDI 2.0, since 1.0 has no per-note bend and refuses the fixture
        EventsIntent::Midi {
            midi: Some(MidiSpec::Midi2),
        },
        EventsIntent::AutomationToEvents { curve: cc },
        EventsIntent::EventsToAutomation {
            target: Opaque(json!({"bend": true})),
            channel: Some(0),
        },
        EventsIntent::Restore {
            sequence: Box::new(EventSequence::new(vec![note(0.0, 48)])),
        },
        EventsIntent::SetParts {
            parts: vec![Part {
                name: "Piano".into(),
                staves: 2,
                ..Part::default()
            }],
        },
        EventsIntent::SetReading {
            reading: Some(json!({"meter": "6/8"})),
        },
        EventsIntent::SetMeters {
            meters: vec![super::counted::Meter {
                measure: 0,
                count: 3,
                unit: 4,
            }],
        },
        EventsIntent::Join {
            ids: vec![100, 101],
        },
        EventsIntent::Unjoin { ids: vec![4, 100] },
        EventsIntent::Split {
            ids: vec![100],
            at: Beat(3.5),
        },
        EventsIntent::Markers {
            markers: vec![
                crate::marker::Said(Beat(1.0), Some("intro".into()), Some("#ff0000".into())),
                crate::marker::Said(Beat(0.5), None, None),
            ],
        },
        EventsIntent::WriteEvents {
            events: vec![note(4.0, 71)],
            without: vec![101],
        },
        EventsIntent::amend(Amendment {
            midi: Some(Some(MidiSpec::Midi2)),
            ..Amendment::of_event(
                0,
                Event {
                    id: 101,
                    ..note(0.0, 30)
                },
            )
        }),
    ];
    // a performance derived from a page needs the notation layer
    #[cfg(feature = "notation")]
    all.push(EventsIntent::Realize {
        interpretation: None,
    });
    #[cfg(feature = "notation")]
    all.push(EventsIntent::ToNotation {
        reading: Some(json!({"meter": "3/4"})),
        writing: None,
        interpretation: None,
    });
    let slot = |intent: &EventsIntent| match intent {
        EventsIntent::SetEvents { .. } => 0,
        EventsIntent::Add { .. } => 1,
        EventsIntent::Remove { .. } => 2,
        EventsIntent::Move { .. } => 3,
        EventsIntent::Set { .. } => 4,
        EventsIntent::Keys { .. } => 5,
        EventsIntent::Tempo { .. } => 6,
        EventsIntent::Automation { .. } => 7,
        EventsIntent::RemoveAutomation { .. } => 8,
        EventsIntent::EventAutomation { .. } => 9,
        EventsIntent::RemoveEventAutomation { .. } => 10,
        EventsIntent::Midi { .. } => 11,
        EventsIntent::AutomationToEvents { .. } => 12,
        EventsIntent::EventsToAutomation { .. } => 13,
        EventsIntent::Restore { .. } => 14,
        EventsIntent::SetParts { .. } => 15,
        EventsIntent::SetReading { .. } => 16,
        EventsIntent::Join { .. } => 17,
        EventsIntent::Unjoin { .. } => 18,
        EventsIntent::Realize { .. } => 19,
        EventsIntent::ToNotation { .. } => 20,
        EventsIntent::Split { .. } => 21,
        EventsIntent::Markers { .. } => 22,
        EventsIntent::WriteEvents { .. } => 23,
        EventsIntent::Amend(_) => 24,
        EventsIntent::SetMeters { .. } => 25,
    };
    let mut seen = [false; 26];
    seen[19] = cfg!(not(feature = "notation"));
    seen[20] = cfg!(not(feature = "notation"));
    for intent in &all {
        assert!(!seen[slot(intent)], "{intent:?} is listed twice");
        seen[slot(intent)] = true;
    }
    assert!(seen.iter().all(|s| *s), "a verb is missing");
    all
}

#[test]
fn every_verb_applies_and_inverts_to_the_sequence_it_started_from() {
    use crate::history::Editable;
    let (_, cc, held) = every_verb_fixture();
    for intent in every_verb(cc, held) {
        let (mut sequence, _, _) = every_verb_fixture();
        let before = sequence.clone();
        let edit = payload(&intent);
        let Some(inverse) = sequence.current(&edit) else {
            panic!("{intent:?} cannot be described, so it cannot be logged");
        };
        assert!(sequence.apply(&edit).applied, "{intent:?} did not apply");
        assert!(
            sequence.apply(&inverse).applied,
            "{intent:?} did not invert"
        );
        // The id counter is the one thing an undo does not wind back: an id
        // handed out is never handed out again.
        sequence.next_id = before.next_id;
        assert_eq!(sequence, before, "{intent:?}");
    }
}

/// `sequence` after `intent`, carried out on all of it, with what it added.
fn wholly(
    sequence: &EventSequence,
    intent: &EventsIntent,
) -> Result<(EventSequence, Option<u64>), String> {
    let mut after = sequence.clone();
    let (added, _) = after.carry_out(intent.clone())?;
    Ok((after, added))
}

/// `sequence` with its counter at 0, which no undo winds back.
fn uncounted(sequence: &EventSequence) -> EventSequence {
    EventSequence {
        next_id: 0,
        ..sequence.clone()
    }
}

/// **`intent` made on `sequence` and held against what it is**: as it is
/// carried out on the whole sequence, put back by what it answers, and made
/// again by it, each as a history reads them from JSON.
fn checked(sequence: &mut EventSequence, intent: &EventsIntent) -> Option<Change> {
    let before = sequence.clone();
    let whole = wholly(&before, intent);
    let made = sequence.edit(intent.clone());
    let change = match (made, whole) {
        (Ok(change), Ok((after, added))) => {
            assert_eq!(uncounted(sequence), uncounted(&after), "{intent:?}");
            assert_eq!(change.added, added, "{intent:?}");
            change
        }
        (Err(a), Err(b)) => {
            assert_eq!(a, b, "{intent:?}");
            assert_eq!(uncounted(sequence), uncounted(&before), "{intent:?}");
            return None;
        }
        (a, b) => panic!("{intent:?}: {a:?} and {b:?}"),
    };
    let after = sequence.clone();
    assert_eq!(
        change.applied,
        uncounted(&before) != uncounted(&after),
        "{intent:?}"
    );
    let read = |half: &EventsIntent| -> EventsIntent {
        serde_json::from_str(&payload(half).0.to_string()).unwrap()
    };
    for (half, stands) in [
        (&change.backward, &before),
        (&change.forward, &after),
        (&change.forward, &after),
        (&change.backward, &before),
    ] {
        sequence.edit(read(half)).unwrap();
        assert_eq!(uncounted(sequence), uncounted(stands), "{intent:?}");
    }
    *sequence = after;
    Some(change)
}

#[test]
fn every_verb_answers_what_it_changed_and_what_puts_it_back() {
    let (_, cc, held) = every_verb_fixture();
    for intent in every_verb(cc, held) {
        let (mut sequence, _, _) = every_verb_fixture();
        checked(&mut sequence, &intent).expect("it is made");
    }
}

/// **An edit of some notes comes to the same made on them as made on all**,
/// over many edits one after another: notes that start together, joins that go
/// stale, chords passed and pastes.
#[test]
fn an_edit_of_some_notes_is_that_edit_of_the_sequence() {
    for seed in 0..40u64 {
        let mut state = seed * 7919 + 1;
        let mut pick = |n: u64| {
            state = state
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (state >> 33) % n
        };
        let notes = (0..12).map(|k| note((k / 2) as f64, 60 + k)).collect();
        let mut sequence = EventSequence::new(notes);
        match seed % 4 {
            0 => sequence.midi = Some(MidiSpec::Midi1),
            1 => {
                let ids: Vec<u64> = sequence.events.iter().step_by(2).map(|e| e.id).collect();
                sequence.edit(EventsIntent::Join { ids }).unwrap();
            }
            _ => {}
        }
        for _ in 0..60 {
            let held: Vec<u64> = sequence.events.iter().map(|e| e.id).collect();
            let one = held[pick(held.len() as u64) as usize];
            let beat = Beat(pick(8) as f64);
            let written = |sequence: &EventSequence, id: u64, at: Beat, pitch: u64| {
                let mut event = sequence.get(id).cloned().unwrap();
                event.at = at;
                let mut keys = event.keys().clone();
                keys.insert("midinote".into(), json!(40 + pitch));
                event.data = Opaque(Value::Object(keys));
                event
            };
            let intent = match pick(9) {
                0 => EventsIntent::Move { id: one, at: beat },
                1 if held.len() > 4 => EventsIntent::Remove { id: one },
                2 => EventsIntent::Add {
                    event: Event {
                        id: pick(3) * one,
                        ..note(beat.0, 50)
                    },
                },
                3 => EventsIntent::Set {
                    id: one,
                    key: "velocity".into(),
                    value: json!(pick(100)),
                },
                4 => EventsIntent::EventAutomation {
                    id: one,
                    automation: ramp(json!({"pressure": true}), &[(0.0, 0.25)]),
                },
                5 => EventsIntent::Remove { id: 9999 },
                _ => {
                    let mut events = Vec::new();
                    for id in &held {
                        if pick(3) == 0 {
                            let at = sequence.get(*id).unwrap().at;
                            let at = if pick(2) == 0 {
                                at
                            } else {
                                Beat(pick(8) as f64)
                            };
                            events.push(written(&sequence, *id, at, pick(30)));
                        }
                    }
                    for _ in 0..pick(12) {
                        events.push(note(pick(8) as f64, 33));
                    }
                    let kept = |id: &&u64| events.iter().all(|e| e.id != **id);
                    let without = held.iter().filter(kept).take(pick(3) as usize);
                    let without = without.copied().collect();
                    EventsIntent::WriteEvents { events, without }
                }
            };
            checked(&mut sequence, &intent);
        }
    }
}

/// **What a note moved leaves in a history is that note**, whatever the
/// sequence holds beside it, and one taken away the note that went on from it
/// too.
#[test]
fn an_edit_of_a_note_names_that_note() {
    let mut sequence = EventSequence::new((0..500).map(|k| note(k as f64, 60)).collect());
    let moved = sequence.events[200].id;
    let edits = [
        (
            1,
            EventsIntent::Move {
                id: moved,
                at: Beat(320.5),
            },
        ),
        (
            1,
            EventsIntent::Set {
                id: moved,
                key: "midinote".into(),
                value: json!(72),
            },
        ),
        (
            1,
            EventsIntent::Join {
                ids: vec![moved, sequence.events[321].id],
            },
        ),
        (2, EventsIntent::Remove { id: moved }),
    ];
    for (named, intent) in edits {
        let change = checked(&mut sequence, &intent).unwrap();
        for half in [&change.forward, &change.backward] {
            let EventsIntent::Amend(amendment) = half else {
                panic!("{half:?}")
            };
            assert_eq!(amendment.events.named().count(), named, "{intent:?}");
            assert!(payload(half).0.to_string().len() < 600, "{half:?}");
        }
    }
}

#[test]
fn a_sequence_saved_before_parts_and_readings_writes_what_it_said_and_its_format() {
    let mut written = json!({
        "events": [
            {"id": 1, "at": 0.0, "data": {"midinote": 60, "channel": 1}},
            {"id": 2, "at": 1.0, "data": {"midinote": 64}},
        ],
        "midi": "1.0",
        "notation": {"key": "C"},
        "next_id": 2,
    });
    let sequence: EventSequence = serde_json::from_value(written.clone()).unwrap();
    assert!(sequence.parts.is_empty());
    assert_eq!(sequence.reading(), None);
    written["format"] = json!("1.0");
    assert_eq!(serde_json::to_value(&sequence).unwrap(), written);
    // and what it writes reads back to the same bytes
    let text = serde_json::to_string(&sequence).unwrap();
    let again: EventSequence = serde_json::from_str(&text).unwrap();
    assert_eq!(serde_json::to_string(&again).unwrap(), text);
}

#[test]
fn a_part_writes_only_what_it_does_not_default() {
    let part = Part {
        name: "Piano".into(),
        staves: 2,
        ..Part::default()
    };
    assert_eq!(
        serde_json::to_value(&part).unwrap(),
        json!({"name": "Piano", "staves": 2})
    );
    let read: Part = serde_json::from_value(json!({
        "channels": [0, 1],
        "writing": {"polyphony": "ties", "voices_per_staff": 1},
        "transpose": -2,
    }))
    .unwrap();
    assert_eq!(read.staves, 1);
    assert_eq!(read.writing.polyphony, Polyphony::Ties);
    assert_eq!(read.writing.voices_per_staff, 1);
    assert_eq!(read.transpose, -2);
    assert_eq!(
        serde_json::from_value::<Part>(json!({})).unwrap(),
        Part::default()
    );
}

#[test]
fn a_sequence_with_no_parts_reads_as_one_part_per_staff() {
    // a staff is a channel where no note says its staff
    let mut sequence = EventSequence::new(vec![
        Event::new(0.0, json!({"midinote": 60, "channel": 3})),
        Event::new(0.0, json!({"midinote": 48, "channel": 1})),
    ]);
    sequence.notation = Some(json!({"staves": [{"label": "Flute", "transpose": 0}]}));
    let parts = sequence.parts_read();
    assert_eq!(parts.len(), 2);
    assert_eq!(
        (parts[0].name.as_str(), parts[0].channels.clone()),
        ("Flute", vec![1])
    );
    assert_eq!(parts[1].channels, vec![3]);
    // derived, and not written back
    assert!(sequence.parts.is_empty());
    assert!(
        serde_json::to_value(&sequence)
            .unwrap()
            .get("parts")
            .is_none()
    );
    // a note that says its staff places it, and an MPE zone is one part
    let mut zoned = EventSequence::new(vec![
        Event::new(0.0, json!({"midinote": 60, "channel": 2})),
        Event::new(0.0, json!({"midinote": 62, "channel": 3})),
    ]);
    zoned.midi = Some(MidiSpec::Mpe {
        upper: false,
        members: 15,
    });
    let parts = zoned.parts_read();
    assert_eq!(parts.len(), 1);
    assert_eq!(
        parts[0].zone,
        Some(Zone {
            upper: false,
            members: 15
        })
    );
    let staffed = EventSequence::new(vec![Event::new(0.0, json!({"midinote": 60, "staff": 2}))]);
    assert_eq!(staffed.parts_read().len(), 3);
}

#[test]
fn parts_are_set_whole_and_refused_where_they_disagree() {
    let mut history = History::new();
    let roll = history.register(EVENTS);
    let mut sequence = EventSequence::new(vec![note(0.0, 60)]);
    let piano = Part {
        name: "Piano".into(),
        staves: 2,
        channels: vec![0],
        ..Part::default()
    };
    let applied = history.apply(
        roll,
        &mut sequence,
        &payload(&EventsIntent::SetParts {
            parts: vec![piano.clone()],
        }),
        "set the parts",
    );
    assert!(applied.applied);
    assert_eq!(sequence.parts, vec![piano.clone()]);
    assert_eq!(sequence.parts_read(), vec![piano.clone()]);
    // one undo step
    for (_, payload) in history.undo().unwrap().legs {
        sequence.apply(&payload);
    }
    assert!(sequence.parts.is_empty());

    let refused = |parts: Vec<Part>| {
        let mut sequence = EventSequence::new(Vec::new());
        sequence
            .edit(EventsIntent::SetParts { parts })
            .expect_err("refused")
    };
    let other = Part {
        name: "Bass".into(),
        channels: vec![0],
        ..Part::default()
    };
    assert!(refused(vec![piano.clone(), other]).contains("channel 0"));
    let three = Part {
        writing: Writing {
            voices_per_staff: 3,
            ..Writing::default()
        },
        ..Part::default()
    };
    assert!(refused(vec![three]).contains("one or two"));
    let both = Part {
        channels: vec![1],
        zone: Some(Zone {
            upper: false,
            members: 15,
        }),
        ..Part::default()
    };
    assert!(refused(vec![both]).contains("one or the other"));
    let none = Part {
        staves: 0,
        ..Part::default()
    };
    assert!(refused(vec![none]).contains("no staff"));
    let far = Part {
        channels: vec![16],
        ..Part::default()
    };
    assert!(refused(vec![far]).contains("0 to 15"));
}

#[test]
fn the_reading_is_kept_in_the_notation_section_and_taken_out_whole() {
    let mut sequence = EventSequence::new(vec![note(0.0, 60)]);
    sequence
        .edit(EventsIntent::SetReading {
            reading: Some(json!({"meter": "3/4", "division": 8})),
        })
        .unwrap();
    assert_eq!(
        sequence.reading(),
        Some(&json!({"meter": "3/4", "division": 8}))
    );
    assert_eq!(
        sequence.notation,
        Some(json!({"reading": {"meter": "3/4", "division": 8}}))
    );
    sequence
        .edit(EventsIntent::SetReading { reading: None })
        .unwrap();
    assert_eq!(
        sequence.notation, None,
        "a section of the reading alone goes with it"
    );
    // beside what a render wrote, only the reading moves
    sequence.notation = Some(json!({"key": "F"}));
    sequence
        .edit(EventsIntent::SetReading {
            reading: Some(json!({"key": "G"})),
        })
        .unwrap();
    sequence
        .edit(EventsIntent::SetReading { reading: None })
        .unwrap();
    assert_eq!(sequence.notation, Some(json!({"key": "F"})));
    assert!(
        sequence
            .edit(EventsIntent::SetReading {
                reading: Some(json!(4))
            })
            .unwrap_err()
            .contains("object")
    );
}

#[test]
fn the_parts_door_says_whether_they_are_stated() {
    let mut sequence = EventSequence::new(vec![note(0.0, 60)]);
    let answer: Value =
        serde_json::from_str(&call_json(&mut sequence, r#"{"verb": "parts"}"#)).unwrap();
    assert_eq!(answer["stated"], false);
    assert_eq!(answer["parts"], json!([{"channels": [0]}]));
    let set =
        json!({"verb": "apply", "intent": {"intent": "setparts", "parts": [{"name": "Oboe"}]}});
    call_json(&mut sequence, &set.to_string());
    let answer: Value =
        serde_json::from_str(&call_json(&mut sequence, r#"{"verb": "parts"}"#)).unwrap();
    assert_eq!(answer, json!({"parts": [{"name": "Oboe"}], "stated": true}));
}

#[test]
fn a_line_separated_keeps_the_part_it_is_of() {
    let mut sequence = EventSequence::new(vec![
        Event::new(0.0, json!({"midinote": 72, "staff": 0, "channel": 0})),
        Event::new(0.0, json!({"midinote": 48, "staff": 1, "channel": 1})),
        Event::new(0.0, json!({"midinote": 67, "staff": 2, "channel": 2})),
    ]);
    sequence.parts = vec![
        Part {
            name: "Piano".into(),
            staves: 2,
            channels: vec![0, 1],
            ..Part::default()
        },
        Part {
            name: "Horn".into(),
            channels: vec![2],
            transpose: -7,
            ..Part::default()
        },
    ];
    let staves = rows::separate(&sequence, rows::By::Staff);
    let names: Vec<(&str, usize)> = staves
        .iter()
        .map(|s| (s.parts[0].name.as_str(), s.parts[0].staves))
        .collect();
    assert_eq!(names, vec![("Piano", 1), ("Piano", 1), ("Horn", 1)]);
    let channels = rows::separate(&sequence, rows::By::Channel);
    assert_eq!(channels[2].parts[0].transpose, -7);
    assert_eq!(channels[0].parts[0].staves, 2);
}

#[test]
fn a_split_note_keeps_its_keys_and_its_curves_on_both_halves() {
    // a note with a bend from 0 to 2 over its two beats, a staccato, and a
    // note after it that goes on from it
    let mut s = EventSequence::new(vec![
        Event {
            id: 1,
            ..Event::new(
                0.0,
                json!({"midinote": 60, "dur": 2.0, "sustain": 2.0, "staccato": true}),
            )
        },
        Event {
            id: 2,
            ..Event::new(2.0, json!({"midinote": 62, "sustain": 1.0, "joins": 1}))
        },
    ]);
    s.edit(EventsIntent::EventAutomation {
        id: 1,
        automation: ramp(json!({"bend": true}), &[(0.0, 0.0), (2.0, 2.0)]),
    })
    .unwrap();
    let before = s.clone();
    let change = s
        .edit(EventsIntent::Split {
            ids: vec![1],
            at: Beat(0.5),
        })
        .unwrap();
    let new = change.added.unwrap();
    let (a, b) = (s.get(1).unwrap(), s.get(new).unwrap());
    assert_eq!(b.at, Beat(0.5));
    assert!((a.sustain() - 0.5).abs() < 1e-9 && (b.sustain() - 1.5).abs() < 1e-9);
    assert_eq!(a.keys()["staccato"], json!(true));
    assert_eq!(b.keys()["staccato"], json!(true));
    // the bend is cut where it had reached 0.5, on both sides
    let (ha, hb) = (&a.automation[0].points, &b.automation[0].points);
    assert_eq!(ha.last().unwrap().at, Beat(0.5));
    assert!((ha.last().unwrap().value - 0.5).abs() < 1e-9);
    assert_eq!(hb[0].at, Beat(0.0));
    assert!((hb[0].value - 0.5).abs() < 1e-9);
    assert_eq!(hb.last().unwrap().at, Beat(1.5));
    assert_ne!(a.automation[0].id, b.automation[0].id);
    // the note after goes on from the second half, which is attacked
    assert_eq!(s.get(2).unwrap().keys()["joins"], json!(new));
    assert!(!b.keys().contains_key("joins"));
    // one undo gives it back whole
    use crate::history::Editable;
    let inverse = before
        .clone()
        .current(&payload(&EventsIntent::Split {
            ids: vec![1],
            at: Beat(0.5),
        }))
        .unwrap();
    assert!(s.apply(&inverse).applied);
    s.next_id = before.next_id;
    assert_eq!(s, before);
}

#[test]
fn a_written_note_is_split_on_its_value_and_both_halves_are_written_again() {
    // a half note, written so, that sounds 80% of it
    let mut s = EventSequence::new(vec![Event {
        id: 1,
        ..Event::new(
            0.0,
            json!({"midinote": 60, "dur": 2.0, "sustain": 1.6, "value": [1, 2]}),
        )
    }]);
    let new = s
        .edit(EventsIntent::Split {
            ids: vec![1],
            at: Beat(1.0),
        })
        .unwrap()
        .added
        .unwrap();
    for id in [1, new] {
        let keys = s.get(id).unwrap().keys();
        assert_eq!(keys["value"], json!([1, 4]), "{id}");
        assert_eq!(keys["dur"], json!(1.0));
        assert!((keys["sustain"].as_f64().unwrap() - 0.8).abs() < 1e-9);
    }
}

#[test]
fn a_split_outside_every_note_is_refused() {
    let mut s = EventSequence::new(vec![Event {
        id: 1,
        ..Event::new(0.0, json!({"midinote": 60, "sustain": 1.0}))
    }]);
    let why = s
        .edit(EventsIntent::Split {
            ids: vec![1],
            at: Beat(1.0),
        })
        .unwrap_err();
    assert!(why.contains("inside none"), "{why}");
}

#[test]
fn a_slur_that_ended_on_a_split_note_ends_on_its_second_half() {
    let mut s = EventSequence::new(vec![
        Event {
            id: 1,
            ..Event::new(0.0, json!({"midinote": 60, "dur": 1.0, "value": [1, 4]}))
        },
        Event {
            id: 2,
            ..Event::new(1.0, json!({"midinote": 62, "dur": 2.0, "value": [1, 2]}))
        },
    ]);
    s.notation = Some(json!({"spanners": [{"kind": "slur", "from": 1, "to": 2}]}));
    let new = s
        .edit(EventsIntent::Split {
            ids: vec![2],
            at: Beat(2.0),
        })
        .unwrap()
        .added
        .unwrap();
    let slur = &s.notation.as_ref().unwrap()["spanners"][0];
    assert_eq!(slur["from"], json!(1));
    assert_eq!(slur["to"], json!(new));
}

/// **What is written over a run of notes goes on over those left of it**,
/// whichever edit takes a note away: a slur whose first note goes starts on
/// the next, one whose last goes ends on the one before, and one left with a
/// single note goes. A tuplet, which divides the time of its notes, is not
/// moved to others.
#[test]
fn a_slur_goes_on_over_the_notes_left_of_it() {
    let note = |id: u64| Event {
        id,
        ..Event::new(
            id as f64,
            json!({"midinote": 60 + id, "dur": 1.0, "value": [1, 4], "staff": 0, "voice": 0}),
        )
    };
    let mut whole = EventSequence::new((1..=4).map(note).collect());
    whole.notation = Some(json!({"spanners": [
        {"kind": "slur", "from": 1, "to": 3},
        {"kind": "crescendo", "from": 2, "to": 4},
        {"kind": "tuplet", "from": 1, "to": 3},
    ]}));
    let ends = |s: &EventSequence| -> Vec<(String, u64, u64)> {
        (articulation::spanners(s).iter())
            .map(|s| {
                let end = |e: &str| s[e].as_u64().unwrap();
                (s["kind"].as_str().unwrap().into(), end("from"), end("to"))
            })
            .collect()
    };
    let left = |slur: Option<(u64, u64)>, hairpin: (u64, u64)| {
        let mut out: Vec<_> = (slur.iter())
            .map(|(a, b)| ("slur".to_string(), *a, *b))
            .collect();
        out.push(("crescendo".into(), hairpin.0, hairpin.1));
        out.push(("tuplet".into(), 1, 3));
        out
    };
    let without = |ids: &[u64]| EventsIntent::WriteEvents {
        events: Vec::new(),
        without: ids.to_vec(),
    };
    let kept = |ids: &[u64]| EventsIntent::SetEvents {
        events: (1..=4).filter(|id| !ids.contains(id)).map(note).collect(),
    };
    for (ids, slur, hairpin) in [
        (vec![1], Some((2, 3)), (2, 4)),
        (vec![3], Some((1, 2)), (2, 4)),
        (vec![2, 3], None, (2, 4)),
    ] {
        let mut intents = vec![without(&ids), kept(&ids)];
        if let [id] = ids[..] {
            intents.push(EventsIntent::Remove { id });
        }
        for intent in intents {
            let mut s = whole.clone();
            let backward = s.edit(intent.clone()).unwrap().backward;
            // the hairpin of the last case begins on a note that is gone and
            // has one left
            let mut expected = left(slur, hairpin);
            if ids.len() == 2 {
                expected.retain(|(kind, ..)| kind == "tuplet");
            }
            assert_eq!(ends(&s), expected, "{intent:?}");
            s.edit(backward).unwrap();
            assert_eq!(s, whole, "and back: {intent:?}");
        }
    }
}

/// **A note's curve entirely on one side of its cut still reaches the other
/// half as the value it holds**, so neither half jumps: a bend that rose and
/// held before the cut is held through the second half.
#[test]
fn a_curve_on_one_side_of_a_cut_holds_its_value_on_the_other() {
    use crate::multitrack::nodes::value_at;
    let mut s = EventSequence::new(vec![Event {
        id: 1,
        ..Event::new(0.0, json!({"midinote": 60, "sustain": 2.0}))
    }]);
    s.edit(EventsIntent::EventAutomation {
        id: 1,
        automation: ramp(json!({"bend": true}), &[(0.0, 0.0), (0.5, 2.0)]),
    })
    .unwrap();
    let whole = s.get(1).unwrap().automation[0].points.clone();
    let new = s
        .edit(EventsIntent::Split {
            ids: vec![1],
            at: Beat(1.0),
        })
        .unwrap()
        .added
        .unwrap();
    let (a, b) = (s.get(1).unwrap(), s.get(new).unwrap());
    assert_eq!(b.automation.len(), 1, "the second half holds the bend");
    for step in 0..=20 {
        let t = f64::from(step) * 0.1;
        let heard = if t < 1.0 {
            value_at(&a.automation[0].points, Beat(t))
        } else {
            value_at(&b.automation[0].points, Beat(t - 1.0))
        };
        assert!((heard - value_at(&whole, Beat(t))).abs() < 1e-9, "at {t}");
    }
}

/// **A sequence's markers are set whole, on its beats, and travel with its
/// MIDI**: the intent numbers them in beat order, a beat before the start is
/// refused, the read verb says them, and the MIDI verbs carry them as a
/// file's marker ticks and read them back.
#[test]
fn a_sequences_markers_are_set_whole_and_cross_midi() {
    let mut sequence = EventSequence::default();
    let set = |markers: Value| {
        serde_json::from_value::<EventsIntent>(json!({"intent": "markers", "markers": markers}))
            .unwrap()
    };
    sequence
        .edit(set(json!([[2.0, "verse", "#ff0000"], [0.5, null]])))
        .unwrap();
    assert_eq!(
        sequence
            .markers
            .iter()
            .map(|m| (m.id.0, m.at.0))
            .collect::<Vec<_>>(),
        [(1, 0.5), (2, 2.0)]
    );
    assert!(sequence.edit(set(json!([[-1.0, "x"]]))).is_err());
    let said: Value =
        serde_json::from_str(&call_json(&mut sequence, r#"{"verb": "markers"}"#)).unwrap();
    // each read with its colour, none where it names none
    assert_eq!(
        said["markers"],
        json!([[0.5, null, null], [2.0, "verse", "#ff0000"]])
    );
    let midi: Value =
        serde_json::from_str(&call_json(&mut sequence, r#"{"verb": "midi", "ppq": 96}"#)).unwrap();
    assert_eq!(midi["markers"], json!([[48, ""], [192, "verse"]]));
    let mut read = EventSequence::default();
    let request = json!({"verb": "loadmidi", "ppq": 96, "events": [], "tempo": [],
        "markers": [[96, "intro"]]});
    call_json(&mut read, &request.to_string());
    assert_eq!(
        read.markers_said(),
        [crate::marker::Said(Beat(1.0), Some("intro".into()), None)]
    );
}

/// **The meters come back at their bars from a file**, a MIDI 1.0 and a 2.0
/// one, and so does the key; both stay in every conversion, and a meter that
/// comes inside a bar cuts it.
#[cfg(feature = "notation")]
#[test]
fn meters_go_through_files_and_conversions() {
    let mut s = EventSequence::new(vec![Event::new(0.0, json!({"midinote": 60}))]);
    s.midi = Some(MidiSpec::Midi1);
    // two bars of 3/4, two of 7/8, and 3/4 again
    let marks = [(0, 3, 4), (24, 7, 8), (52, 3, 4)];
    s.read_midi_meters(4, &marks);
    let bars: Vec<usize> = s.meters().iter().map(|m| m.measure).collect();
    assert_eq!(bars, [0, 2, 4]);
    assert_eq!(s.midi_meters(4), marks);
    for fifths in -7..=7 {
        s.read_midi_key(Some(fifths));
        let clip = EventSequence::from_ump(4, &s.to_ump(4)).unwrap();
        assert_eq!(clip.midi_key(), Some(fifths));
    }
    s.read_midi_key(Some(-3));
    assert_eq!(s.key_said(), Some("Eb"));
    let clip = EventSequence::from_ump(4, &s.to_ump(4)).unwrap();
    assert_eq!(clip.midi_meters(4), marks);
    let page = s.notated(None, None, None).unwrap();
    let copies = [
        s.as_events(),
        s.as_midi(MidiSpec::Midi2).unwrap(),
        page.as_events(),
        page,
    ];
    for copy in copies {
        assert_eq!(copy.midi_meters(4), marks, "{:?}", copy.format());
        assert_eq!(copy.midi_key(), Some(-3), "{:?}", copy.format());
    }

    let mut cut = EventSequence::default();
    cut.read_midi_meters(4, &[(0, 4, 4), (20, 3, 4)]);
    assert_eq!(
        super::counted::bars(&cut),
        [0.0, 4.0, 1.0, 4.0, 1.0, 2.0, 5.0, 3.0, 3.0]
    );
    // the bar cut short is one of its own length in the file
    assert_eq!(cut.midi_meters(4), [(0, 4, 4), (16, 1, 4), (20, 3, 4)]);
}

/// **A sequence with no tempo is written with the one it plays at**, a beat a
/// second, so its file lasts what it lasted.
#[test]
fn a_sequence_with_no_tempo_is_written_with_the_one_it_plays_at() {
    let s = EventSequence::new(vec![Event::new(1.0, json!({"midinote": 60}))]);
    let (events, tempo) = s.to_midi(4);
    assert_eq!(tempo, [(0, 1_000_000)]);
    let back = EventSequence::from_midi(4, &events, &tempo).unwrap();
    assert_eq!(back.tempo_played().secs_at(1.0), 1.0);
    let back = EventSequence::from_ump(4, &s.to_ump(4)).unwrap();
    assert_eq!(back.tempo_played().secs_at(1.0), 1.0);
}
