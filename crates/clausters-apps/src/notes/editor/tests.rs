use serde_json::json;

use super::*;
use clausters_document::events::Event as SeqEvent;

fn shared() -> Shared {
    Arc::new(Mutex::new(EventSequence::new(vec![
        SeqEvent::new(0.0, json!({"midinote": 60, "sustain": 1.0, "amp": 0.1})),
        SeqEvent::new(1.0, json!({"midinote": 64, "sustain": 1.0, "amp": 0.4})),
    ])))
}

/// [`shared`]'s two notes written as a page, read as they were played.
#[cfg(feature = "notation")]
fn page() -> Shared {
    let written = shared().lock().unwrap().notated(None, None, None).unwrap();
    Arc::new(Mutex::new(written))
}

fn editor(sequence: Shared) -> NotesEditor {
    let mut editor = new_json(sequence, r#"{"rate": 100.0, "version": 1}"#);
    editor.window(40);
    call_json(&mut editor, r#"{"verb": "sync", "window": 39}"#);
    editor
}

fn gesture(tag: &str, values: Vec<Value>) -> Event {
    let mut args = vec![json!(40), json!(1), json!(0), json!(tag)];
    args.extend(values);
    Event {
        addr: "/gui_event".into(),
        args,
    }
}

#[test]
fn the_window_draws_the_notes_with_their_ids() {
    let mut e = editor(shared());
    let tree = e.window(40);
    let roll = &tree["children"][2]["children"][0];
    assert_eq!(roll["type"], "notes");
    assert_eq!(roll["id"], 40);
    assert_eq!(roll["note_ids"], json!([1, 2]));
    assert_eq!(
        roll["notes"].as_array().unwrap()[0..5],
        json!([0.0, 100.0, 60.0, 13.0, 0.0]).as_array().unwrap()[..]
    );
}

/// The sequence is edited in place: the holder reads the edit through its own
/// handle, and the entry puts it back.
#[test]
fn a_gesture_edits_the_shared_sequence_and_leaves_its_inverse() {
    let sequence = shared();
    let mut e = editor(sequence.clone());
    let moved = vec![
        json!(1),
        json!(0.0),
        json!(100.0),
        json!(62.0),
        json!(13.0),
        json!(0.0),
        json!(2),
        json!(100.0),
        json!(100.0),
        json!(64.0),
        json!(51.0),
        json!(0.0),
    ];
    let out = e.event(&gesture("notes", moved), 1);
    assert_eq!(out.turn, Kind::Route);
    assert!(out.changed && out.version == 2);
    assert_eq!(
        sequence.lock().unwrap().get(1).unwrap().data.0["midinote"],
        json!(62.0)
    );
    let record = out.record.expect("an entry");
    assert_eq!(record.label, "move the notes");
    // The entry's inverse puts the sequence back.
    let backward = record.legs[0].backward.clone();
    assert!(e.apply_step(&[Opaque(backward.clone())]).0);
    assert_eq!(
        sequence.lock().unwrap().get(1).unwrap().data.0["midinote"],
        json!(60)
    );
    // the hand drew it: there is nothing to correct
    assert!(
        matches!(out.answer, Some(Answer::Ack { .. })),
        "{:?}",
        out.answer
    );
}

/// **What a hand drew is said again where the edit left it as it was**: the
/// window shows the hand's, and the last thing it was told is not what it
/// draws.
#[test]
fn a_list_a_hand_drew_over_is_said_again() {
    let mut e = editor(shared());
    e.window(40);
    assert_eq!(e.moved(), vec![], "a window just drawn shows all of it");
    for (tag, list) in [("osc", "osc"), ("points", "points")] {
        e.drew(tag, &[]);
        let said = e.moved();
        assert!(said[0].props.get(list).is_some(), "{tag}: {said:?}");
        assert!(said[0].props.get("notes").is_none(), "{tag}: {said:?}");
        assert_eq!(e.moved(), vec![], "once");
    }
    // a note the edit puts back where it was
    e.drew("notes", &[1, 0, 100, 72, 13, 0].map(|v| json!(v)));
    let said = e.moved();
    assert_eq!(said[0].props["note_ids"], json!([1, 2]), "{said:?}");
    assert_eq!(e.moved(), vec![]);
}

/// **A roll that paints what is played says so to the host**: opened with
/// `midi_in`, or told by a `sync`, the roll carries the prop, and a correction
/// states it either way. What the host paints comes back as `"notes"`, the
/// report a hand's edit makes.
#[test]
fn a_roll_that_paints_what_is_played_carries_midi_in() {
    let roll = |window: &Value| -> Value {
        fn find(node: &Value) -> Option<&Value> {
            if node["type"] == "notes" {
                return Some(node);
            }
            node["children"].as_array()?.iter().find_map(find)
        }
        find(window).cloned().expect("the window holds a roll")
    };
    let mut plain = editor(shared());
    assert!(
        roll(&plain.window(7)).get("midi_in").is_none(),
        "off by default"
    );

    let mut listening = new_json(shared(), r#"{"rate": 100.0, "midi_in": true}"#);
    assert_eq!(roll(&listening.window(7))["midi_in"], 1);
    call_json(
        &mut listening,
        r#"{"verb": "sync", "window": 1, "midi_in": false}"#,
    );
    let corrected: Value = serde_json::from_str(&call_json(
        &mut listening,
        r#"{"verb": "props", "widget": 7}"#,
    ))
    .unwrap();
    assert_eq!(corrected["midi_in"], 0, "a correction states the switch");
    assert!(roll(&listening.window(7)).get("midi_in").is_none());
}

#[test]
fn a_roll_that_cannot_be_edited_refuses_and_says_why() {
    let mut e = new_json(shared(), r#"{"rate": 100.0, "editable": false}"#);
    e.window(40);
    let out = e.event(&gesture("notes", vec![]), 1);
    assert!(!out.changed);
    let Some(Answer::Push { reason, .. }) = out.answer else {
        panic!("an acknowledgement with corrections");
    };
    assert_eq!(reason.as_deref(), Some(crate::notes::READ_ONLY));
}

/// **The window's loop tool reads the switch**, which the host keeps and tells
/// the window of as it turns.
#[test]
fn the_loop_switch_is_read_where_a_tool_reads_it() {
    let mut e = editor(shared());
    assert_eq!(e.actions(false, false)["loop"].checked, Some(false));
    let turned = |on: i64| Event {
        addr: "/gui_event".into(),
        args: vec![json!(39), json!(3), json!(0), json!("loop"), json!(on)],
    };
    e.event(&turned(1), 1);
    assert_eq!(e.actions(false, false)["loop"].checked, Some(true));
    e.event(&turned(0), 1);
    assert_eq!(e.actions(false, false)["loop"].checked, Some(false));
}

#[test]
fn the_space_bar_over_the_window_asks_for_a_play() {
    let mut e = editor(shared());
    let out = e.event(
        &Event {
            addr: "/gui_event".into(),
            args: vec![json!(39), json!(3), json!(0), json!("play"), json!(0)],
        },
        1,
    );
    assert_eq!(out.turn, Kind::Route);
    assert_eq!(out.play, Some(json!({"looping": false, "range": null})));
    assert!(e.window(40)["plays"].as_bool().unwrap());
}

/// **A sweep's time range is what the space bar plays**, in beats, with the
/// loop switch beside it; a range of no length is none.
#[test]
fn the_space_bar_plays_the_time_range_a_sweep_left() {
    let mut e = editor(shared());
    let space = |e: &mut NotesEditor, looping: i64| {
        e.event(
            &Event {
                addr: "/gui_event".into(),
                args: vec![json!(39), json!(3), json!(0), json!("play"), json!(looping)],
            },
            1,
        )
        .play
    };
    e.event(&gesture("selection", vec![json!(50.0), json!(100.0)]), 1);
    assert_eq!(
        space(&mut e, 1),
        Some(json!({"looping": true, "range": [0.5, 1.5]}))
    );
    e.event(&gesture("selection", vec![json!(80.0), json!(0.0)]), 1);
    assert_eq!(
        space(&mut e, 0),
        Some(json!({"looping": false, "range": null}))
    );
}

/// **The time range is one state, the hand's and the client's**: a sweep
/// reports it, the client sets it through `span`, the roll draws it, and the
/// space bar plays it either way.
#[test]
fn a_span_set_by_the_client_is_drawn_and_played_as_a_sweep_is() {
    let mut e = editor(shared());
    let swept = e.event(&gesture("selection", vec![json!(50.0), json!(100.0)]), 1);
    assert_eq!(swept.span, Some(json!([0.5, 1.5])), "a sweep reports it");
    call_json(&mut e, r#"{"verb": "span", "span": [1.0, 2.0]}"#);
    let props: Value =
        serde_json::from_str(&call_json(&mut e, r#"{"verb": "props", "widget": 40}"#)).unwrap();
    assert_eq!(
        (props["sel_start"].clone(), props["sel_len"].clone()),
        (json!(100.0), json!(100.0))
    );
    let space = e.event(
        &Event {
            addr: "/gui_event".into(),
            args: vec![json!(39), json!(3), json!(0), json!("play"), json!(0)],
        },
        1,
    );
    assert_eq!(
        space.play,
        Some(json!({"looping": false, "range": [1.0, 2.0]}))
    );
    call_json(&mut e, r#"{"verb": "span", "span": null}"#);
    let props: Value =
        serde_json::from_str(&call_json(&mut e, r#"{"verb": "props", "widget": 40}"#)).unwrap();
    assert_eq!(props["sel_len"], json!(0.0), "no span, no band");
}

/// **A time range swept and let go puts the cursor at its start**, as in every
/// application; one still being swept moves nothing.
#[test]
fn a_time_range_let_go_puts_the_cursor_at_its_start() {
    let mut e = editor(shared());
    let mut sweep = |released: bool| {
        let values = vec![json!(50.0), json!(100.0), json!(released)];
        e.event(&gesture("selection", values), 1).locate
    };
    assert_eq!(sweep(false), None);
    assert_eq!(sweep(true), Some(0.5));
}

/// **What acts on notes reads as refused with none selected**, whatever time
/// range is swept over them.
#[test]
fn a_verb_over_notes_is_refused_with_none_selected() {
    let mut e = editor(shared());
    e.event(&gesture("selection", vec![json!(50.0), json!(100.0)]), 1);
    for verb in ["delete", "cut", "copy", "join"] {
        let state = &e.actions(false, false)[verb];
        assert_eq!(
            state.reason.as_deref(),
            Some("no note is selected"),
            "{verb}"
        );
    }
    e.event(&gesture("marked", vec![json!(0)]), 1);
    assert!(e.actions(false, false)["delete"].enabled);
    e.event(&gesture("marked", vec![]), 1);
    assert!(
        e.actions(false, false)["quantize"].enabled,
        "every note with none selected"
    );
}

/// **`L` over the window changes the pass in progress**: the loop switch's
/// new state and the time range a sweep left, apart from a play.
#[test]
fn the_loop_key_asks_the_pass_in_progress_to_follow() {
    let mut e = editor(shared());
    e.event(&gesture("selection", vec![json!(50.0), json!(100.0)]), 1);
    let out = e.event(
        &Event {
            addr: "/gui_event".into(),
            args: vec![json!(39), json!(3), json!(0), json!("loop"), json!(1)],
        },
        1,
    );
    assert_eq!(out.turn, Kind::Route);
    assert_eq!(out.play, None, "no play");
    assert_eq!(
        out.relooped,
        Some(json!({"looping": true, "range": [0.5, 1.5]}))
    );
}

/// **A click on the ruler places the position cursor**, as a beat of the
/// sequence, and edits nothing; the roll's play cursor is anchored so the
/// transport's position is where it is drawn.
#[test]
fn a_locate_places_the_cursor_on_a_beat_and_edits_nothing() {
    let mut e = editor(shared());
    let out = e.event(&gesture("locate", vec![json!(150.0)]), 1);
    // 100 samples a beat: one beat a second at a rate of 100.
    assert_eq!(out.locate, Some(1.5));
    assert!(!out.changed);
    assert!(out.record.is_none());
    let roll = &e.window(40)["children"][2]["children"][0];
    assert_eq!(roll["axes"]["x"]["playhead_at"], 0.0);
}

/// **A roll in hertz** is told its unit and a window in hertz around its
/// notes, draws each note at its frequency, and a note reported at a new
/// frequency is that frequency -- with the MIDI note it was written with
/// following it, through the pitch family's coherence.
#[test]
fn a_roll_in_hertz_draws_and_edits_frequencies() {
    let sequence = shared();
    let mut e = new_json(
        sequence.clone(),
        r#"{"rate": 100.0, "version": 1, "domain": "hz"}"#,
    );
    let tree = e.window(40);
    call_json(&mut e, r#"{"verb": "sync", "window": 39}"#);
    let roll = &tree["children"][2]["children"][0];
    assert_eq!(roll["axes"]["y"]["unit"], "hz");
    let (min, max) = (
        roll["axes"]["y"]["min"].as_f64().unwrap(),
        roll["axes"]["y"]["max"].as_f64().unwrap(),
    );
    assert!(min < 261.63 && max > 329.63, "{min} {max}");
    let y = roll["notes"][2].as_f64().unwrap();
    assert!((y - 261.6256).abs() < 1e-3, "middle C in hertz: {y}");

    // The first note to 300 Hz, the second as it was.
    let out = e.event(
        &gesture(
            "notes",
            vec![
                json!(1),
                json!(0.0),
                json!(100.0),
                json!(300.0),
                json!(13.0),
                json!(0.0),
                json!(2),
                json!(100.0),
                json!(100.0),
                json!(329.6276),
                json!(51.0),
                json!(0.0),
            ],
        ),
        1,
    );
    assert!(out.changed);
    let held = sequence.lock().unwrap();
    let first = &held.get(1).unwrap().data.0;
    assert!((first["freq"].as_f64().unwrap() - 300.0).abs() < 1e-6);
    let midinote = first["midinote"].as_f64().unwrap();
    assert!((midinote - 62.37).abs() < 0.01, "{midinote}");
    assert_eq!(held.get(2).unwrap().data.0["midinote"], json!(64));
}

/// **A roll navigates its whole domain and opens on its notes**: the compass
/// is MIDI notes 0 to 127 -- or, in hertz, past the highest MIDI note -- and
/// the window the view starts on is the notes with air around them.
#[test]
fn a_roll_navigates_its_whole_domain_and_opens_on_its_notes() {
    let mut midi = editor(shared());
    let y = &midi.window(40)["children"][2]["children"][0]["axes"]["y"];
    assert_eq!(
        (y["min"].as_f64(), y["max"].as_f64()),
        (Some(0.0), Some(127.0))
    );
    let (start, len) = (y["start"].as_f64().unwrap(), y["len"].as_f64().unwrap());
    let (low, high) = (start * 127.0, (start + len) * 127.0);
    assert!(low <= 60.0 && high >= 64.0 && len < 1.0, "{low} {high}");

    let mut hz = new_json(shared(), r#"{"rate": 100.0, "version": 1, "domain": "hz"}"#);
    let y = &hz.window(40)["children"][2]["children"][0]["axes"]["y"];
    assert!(y["max"].as_f64().unwrap() > 12_543.9, "past MIDI note 127");
    let (floor, ceiling) = (
        clausters_core::analysis::scale::hz_to_midi(y["min"].as_f64().unwrap()),
        clausters_core::analysis::scale::hz_to_midi(y["max"].as_f64().unwrap()),
    );
    let (start, len) = (y["start"].as_f64().unwrap(), y["len"].as_f64().unwrap());
    let low = floor + start * (ceiling - floor);
    let high = low + len * (ceiling - floor);
    assert!(low <= 60.0 && high >= 64.0 && len < 1.0, "{low} {high}");
}

/// **The roll's window is the reader's**, as the multitrack's is: its axis
/// does not follow a change of what it holds, so entering notation mode,
/// which draws the last note at its written value and moves where the
/// notes end, does not page the view forward onto that end.
#[test]
fn the_rolls_window_does_not_follow_its_content() {
    let mut e = editor(shared());
    let roll = &e.window(40)["children"][2]["children"][0];
    assert_eq!(roll["autofit"], json!(false));
}

/// **A curve drawn on the roll is one edit of the sequence**: the window draws
/// the curve, a `points` gesture lands on it, and the entry puts it back.
#[test]
fn a_curve_drawn_on_the_roll_is_an_edit_of_the_sequence() {
    use clausters_document::NodeId;
    use clausters_document::multitrack::Automation;
    let sequence = shared();
    let curve = sequence
        .lock()
        .unwrap()
        .edit(EventsIntent::Automation {
            automation: Automation::new(NodeId(0), Opaque(json!({"cc": 1}))),
        })
        .unwrap()
        .added
        .unwrap();
    let mut e = editor(sequence.clone());
    let tree = e.window(40);
    assert_eq!(
        tree["children"][2]["children"][0]["curves"][0],
        json!(curve.to_string())
    );
    let name = json!(curve.to_string());
    let drawn = vec![
        name.clone(),
        json!(0.0),
        json!(10.0),
        json!(1),
        json!(0.0),
        name,
        json!(100.0),
        json!(90.0),
        json!(1),
        json!(0.0),
    ];
    let out = e.event(&gesture("points", drawn), 1);
    assert!(out.changed);
    let record = out.record.expect("an entry");
    assert_eq!(record.label, "draw a curve");
    let points = sequence.lock().unwrap().automation[0].points.clone();
    assert_eq!((points[1].at.0, points[1].value), (1.0, 90.0));
    assert!(e.apply_step(&[Opaque(record.legs[0].backward.clone())]).0);
    assert!(sequence.lock().unwrap().automation[0].points.is_empty());
}

/// **The roll lands on a grid in beats**, a sixteenth until somebody chooses
/// another: the window states it on its time axis, a correction carries it,
/// and the door reads and sets it.
#[test]
fn the_roll_has_a_grid_in_beats() {
    let mut e = editor(shared());
    let tree = e.window(40);
    assert_eq!(
        tree["children"][2]["children"][0]["axes"]["x"]["grid"],
        json!(crate::DEFAULT_GRID)
    );
    assert_eq!(
        call_json(&mut e, r#"{"verb": "grid"}"#),
        r#"{"grid":0.25,"snap":true}"#
    );
    call_json(&mut e, r#"{"verb": "sync", "grid": 1.0}"#);
    assert_eq!(e.grid(), 1.0);
    let props: Value =
        serde_json::from_str(&call_json(&mut e, r#"{"verb": "props", "widget": 40}"#)).unwrap();
    assert_eq!(
        props["grid"],
        json!(1.0),
        "a correction states the grid it lands on"
    );
    call_json(&mut e, r#"{"verb": "sync", "grid": -3.0}"#);
    assert_eq!(e.grid(), 0.0, "no negative grid: none");
}

/// **Snap to grid is a switch, and the window's verb**: on until it is turned
/// off, by the window's G or its View menu, and a correction says which.
#[test]
fn the_snap_to_grid_switch_is_the_window_s_verb() {
    let mut e = editor(shared());
    let tree = e.window(40);
    assert_eq!(
        tree["children"][2]["children"][0]["axes"]["x"]["grid_snap"],
        json!(true)
    );
    let window_verb = Event {
        addr: "/gui_event".into(),
        args: vec![json!(39), json!(1), json!(0), json!("snap")],
    };
    e.event(&window_verb, 1);
    assert!(!e.snap(), "off");
    let props: Value =
        serde_json::from_str(&call_json(&mut e, r#"{"verb": "props", "widget": 40}"#)).unwrap();
    assert_eq!(props["grid_snap"], json!(false), "and the roll is told");
    assert_eq!(
        call_json(&mut e, r#"{"verb": "grid"}"#),
        r#"{"grid":0.25,"snap":false}"#
    );
    call_json(&mut e, r#"{"verb": "sync", "snap": true}"#);
    assert!(e.snap());
}

/// The grid is a choice of the window's too, told to the roll.
#[test]
fn the_grid_is_the_windows_choice() {
    let mut e = editor(shared());
    e.window(40);
    let chosen = Event {
        addr: "/gui_event".into(),
        args: vec![json!(39), json!(1), json!(0), json!("grid_eighth")],
    };
    let out = e.event(&chosen, 1);
    assert_eq!(e.grid(), 0.5);
    assert!(out.record.is_none(), "no edit");
    let props: Value =
        serde_json::from_str(&call_json(&mut e, r#"{"verb": "props", "widget": 40}"#)).unwrap();
    assert_eq!(props["grid"], json!(0.5));
}

/// A note, an id and a marker in one sequence, the ids its events take.
fn with_markers(markers: &[(f64, &str, i64)]) -> Shared {
    let mut events = vec![SeqEvent::new(
        0.0,
        json!({"midinote": 60, "sustain": 1.0, "instrument": "bell"}),
    )];
    events.extend(markers.iter().map(|(at, addr, value)| {
        SeqEvent::new(*at, json!({"type": "osc", "addr": addr, "args": [value]}))
    }));
    Arc::new(Mutex::new(EventSequence::new(events)))
}

/// What the roll cannot draw stays on the note it moves, and on the events
/// it does not draw.
#[test]
fn a_note_keeps_what_the_roll_cannot_draw() {
    let sequence = with_markers(&[(3.0, "/mark", 1)]);
    let mut e = editor(sequence.clone());
    let notes = vec![
        json!(1),
        json!(0.0),
        json!(100.0),
        json!(65.0),
        json!(13.0),
        json!(0.0),
    ];
    assert!(e.event(&gesture("notes", notes), 1).changed);
    let held = sequence.lock().unwrap();
    let note = held.get(1).unwrap();
    assert_eq!(note.data.0["midinote"], json!(65.0));
    assert_eq!(note.data.0["instrument"], "bell");
    assert_eq!(
        held.get(2).unwrap().data.0["type"],
        "osc",
        "the marker stays"
    );
}

/// A note is named by its id, never by its place: the one left out is the
/// one removed, and one with no id is minted one, which the roll is told.
#[test]
fn a_note_is_named_by_its_id_and_a_new_one_is_told_its_own() {
    let sequence = shared();
    let mut e = editor(sequence.clone());
    let out = e.event(
        &gesture(
            "notes",
            vec![
                json!(2),
                json!(200.0),
                json!(100.0),
                json!(65.0),
                json!(13.0),
                json!(0.0),
            ],
        ),
        1,
    );
    assert!(out.changed);
    {
        let held = sequence.lock().unwrap();
        assert!(held.get(1).is_none(), "the one left out is the one removed");
        assert_eq!(held.get(2).unwrap().at.0, 2.0, "and the other keeps its id");
    }
    let out = e.event(
        &gesture(
            "notes",
            vec![
                json!(2),
                json!(200.0),
                json!(100.0),
                json!(65.0),
                json!(13.0),
                json!(0.0),
                json!(0),
                json!(300.0),
                json!(100.0),
                json!(67.0),
                json!(90.0),
                json!(0.0),
            ],
        ),
        out.version,
    );
    assert!(out.changed);
    let told = serde_json::to_value(&out.answer).unwrap().to_string();
    assert!(
        told.contains("note_ids"),
        "the roll is told the new id: {told}"
    );
    assert_eq!(sequence.lock().unwrap().events.len(), 2);
}

/// A marker is matched by the message it sends: a drag moves it, what it sends
/// stays, and leaving one out removes that one and no other.
#[test]
fn a_marker_is_moved_and_removed_by_the_message_it_sends() {
    let sequence = with_markers(&[(0.0, "/a", 1), (1.0, "/b", 2), (2.0, "/c", 3)]);
    let mut e = editor(sequence.clone());
    let out = e.event(
        &gesture(
            "osc",
            vec![
                json!(50.0),
                json!("/a"),
                json!(100.0),
                json!("/b"),
                json!(200.0),
                json!("/c"),
            ],
        ),
        1,
    );
    assert!(out.changed);
    assert_eq!(out.record.as_ref().unwrap().label, "edit the markers");
    let markers = |sequence: &Shared| -> Vec<(f64, Value)> {
        sequence
            .lock()
            .unwrap()
            .events
            .iter()
            .filter(|event| event.data.0["type"] == "osc")
            .map(|event| (event.at.0, event.data.0["addr"].clone()))
            .collect()
    };
    assert_eq!(markers(&sequence)[0], (0.5, json!("/a")));
    assert_eq!(
        sequence.lock().unwrap().get(2).unwrap().data.0["args"],
        json!([1]),
        "the message it sends is not the lane's to lose"
    );
    let out = e.event(
        &gesture(
            "osc",
            vec![json!(50.0), json!("/a"), json!(200.0), json!("/c")],
        ),
        out.version,
    );
    assert!(out.changed);
    assert_eq!(
        markers(&sequence),
        vec![(0.5, json!("/a")), (2.0, json!("/c"))]
    );
}

/// A marker is the message it sends, and the lane has no way to type one: one
/// added there is refused, says why, and the lane is put back.
#[test]
fn a_marker_added_in_the_roll_is_refused_and_says_why() {
    let sequence = with_markers(&[(0.0, "/a", 1)]);
    let mut e = editor(sequence.clone());
    let out = e.event(
        &gesture(
            "osc",
            vec![json!(0.0), json!("/a"), json!(100.0), json!("")],
        ),
        1,
    );
    assert!(!out.changed);
    assert_eq!(
        sequence.lock().unwrap().events.len(),
        2,
        "nothing was added"
    );
    let told = serde_json::to_value(&out.answer).unwrap().to_string();
    assert!(told.contains("a marker is the message it sends"), "{told}");
    assert!(told.contains("\"osc\""), "the lane is put back: {told}");
}

/// **The switch that keeps a roll to its box is the window's**: the Edit
/// menu's entry flips it and records nothing, a script sets it, and a roll
/// opened from no box refuses it with why from both.
#[test]
fn the_box_switch_is_the_window_s_and_a_roll_of_no_box_refuses_it() {
    let mut e = editor(shared());
    let switch = &e.actions(false, false)[KEEP_TO_BOX];
    assert!(!switch.enabled && switch.checked == Some(false));
    let refused = call_json(&mut e, r#"{"verb": "sync", "keep_to_box": false}"#);
    assert!(refused.contains("not opened from a box"), "{refused}");
    e.open_box(Some(("7".into(), (0.0, 1.0))), 1);
    let on = |e: &NotesEditor| e.actions(false, false)[KEEP_TO_BOX].checked;
    assert_eq!(on(&e), Some(true));
    let out = e.event(&window_verb(KEEP_TO_BOX), 1);
    assert!(out.record.is_none(), "the window's, no edit");
    assert_eq!((on(&e), e.editing().part), (Some(false), None));
    let told = serde_json::to_string(&out.answer).unwrap();
    assert!(told.contains("\"part\":[]"), "nothing marked: {told}");
    call_json(&mut e, r#"{"verb": "sync", "keep_to_box": true}"#);
    let said: Value = serde_json::from_str(&call_json(&mut e, r#"{"verb": "editing"}"#)).unwrap();
    assert_eq!(said["keep_to_box"], json!(true));
    assert!(e.editing().part.is_some());
}

/// **The monophonic switch is the window's**, as snap is: M flips it, nothing
/// is recorded, the menu reads it; and a gesture then shortens what it
/// covers in one entry.
#[test]
fn the_monophonic_switch_is_the_window_s_and_a_gesture_obeys_it() {
    let sequence = shared();
    let mut e = editor(sequence.clone());
    let tree = e.window(40);
    assert_eq!(tree["keys"], json!(["notes"]));
    assert_eq!(tree["verbs"]["notes"]["monophonic"]["keys"], json!(["M"]));
    let out = e.event(
        &Event {
            addr: "/gui_event".into(),
            args: vec![json!(39), json!(1), json!(0), json!("monophonic")],
        },
        1,
    );
    assert!(out.record.is_none() && e.editing().monophonic);
    assert_eq!(e.actions(false, false)["monophonic"].checked, Some(true));
    let editing: Value =
        serde_json::from_str(&call_json(&mut e, r#"{"verb": "editing"}"#)).unwrap();
    assert_eq!(editing["monophonic"], json!(true));
    assert_eq!(editing["mode"], json!("events"));
    // the first note lengthened over the second: the second starts where
    // the first now ends
    let values = vec![
        json!(1),
        json!(0.0),
        json!(150.0),
        json!(60.0),
        json!(13.0),
        json!(0.0),
        json!(2),
        json!(100.0),
        json!(100.0),
        json!(64.0),
        json!(51.0),
        json!(0.0),
    ];
    let out = e.event(&gesture("notes", values), 1);
    assert!(out.record.is_some());
    assert_eq!(sequence.lock().unwrap().get(2).unwrap().at.0, 1.5);
}

/// **`join` and `unjoin` from the roll are the sequence's edits**, recorded.
#[test]
fn a_join_from_the_roll_is_an_edit_of_the_sequence() {
    let sequence = shared();
    let mut e = editor(sequence.clone());
    let out = e.event(&gesture("join", vec![json!(1), json!(2)]), 1);
    assert_eq!(out.record.expect("an entry").label, "join");
    assert_eq!(
        sequence.lock().unwrap().get(2).unwrap().data.0["joins"],
        json!(1)
    );
    let out = e.event(&gesture("unjoin", vec![json!(2)]), 2);
    assert!(out.record.is_some());
    assert!(
        sequence
            .lock()
            .unwrap()
            .get(2)
            .unwrap()
            .data
            .0
            .get("joins")
            .is_none()
    );
}

/// **In MIDI a join from the roll holds one pitch on**: MIDI has no join,
/// so two notes of one pitch become one, and notes of different pitches are
/// refused, the sequence left as it was.
#[test]
fn a_join_from_the_roll_in_midi_holds_one_pitch_on() {
    let mut midi = EventSequence::new(vec![
        SeqEvent::new(0.0, json!({"midinote": 60, "sustain": 1.0})),
        SeqEvent::new(1.0, json!({"midinote": 64, "sustain": 1.0})),
        SeqEvent::new(2.0, json!({"midinote": 60, "sustain": 1.0})),
    ]);
    midi.midi = Some(clausters_document::events::MidiSpec::Midi1);
    let sequence = Arc::new(Mutex::new(midi));
    let mut e = editor(sequence.clone());
    let before = sequence.lock().unwrap().clone();
    let out = e.event(&gesture("join", vec![json!(1), json!(2)]), 1);
    assert!(out.record.is_none(), "two pitches are not joined");
    assert_eq!(*sequence.lock().unwrap(), before);
    let out = e.event(&gesture("join", vec![json!(1), json!(3)]), 2);
    assert_eq!(out.record.expect("an entry").label, "join");
    let held = sequence.lock().unwrap();
    let ids: Vec<u64> = held.events.iter().map(|n| n.id).collect();
    assert_eq!(ids, vec![1, 2], "the second 60 is part of the first");
    assert!((held.get(1).unwrap().sustain() - 3.0).abs() < 1e-9);
}

/// **A split from the roll is the document's**: the cut, in the axis's
/// units, and the notes; one entry, and the second half a new event with the
/// first's keys.
#[test]
fn a_split_from_the_roll_is_an_edit_of_the_sequence() {
    let sequence = shared();
    let mut e = editor(sequence.clone());
    // 100 units a beat: the first note cut halfway
    let out = e.event(&gesture("split", vec![json!(50.0), json!(1)]), 1);
    assert_eq!(out.record.expect("an entry").label, "split");
    let held = sequence.lock().unwrap();
    assert_eq!(held.events.len(), 3);
    let second = held.events.iter().find(|n| n.at.0 == 0.5).expect("a half");
    assert_eq!(second.data.0["amp"], json!(0.1));
    assert!((held.get(1).unwrap().sustain() - 0.5).abs() < 1e-9);
    drop(held);
    let out = e.event(&gesture("split", vec![json!(500.0), json!(1)]), 2);
    assert!(out.record.is_none(), "a cut outside the note edits nothing");
}

/// **A selection by data corrects the roll's selection** and edits nothing.
#[test]
fn a_selection_by_pitch_is_the_window_s_and_records_nothing() {
    let sequence = Arc::new(Mutex::new(EventSequence::new(vec![
        SeqEvent::new(0.0, json!({"midinote": 60, "sustain": 1.0})),
        SeqEvent::new(1.0, json!({"midinote": 64, "sustain": 1.0})),
        SeqEvent::new(2.0, json!({"midinote": 60, "sustain": 1.0})),
    ])));
    let mut e = editor(sequence);
    let out = e.event(&gesture("select_pitch", vec![json!(1)]), 1);
    assert!(out.record.is_none());
    let told = serde_json::to_string(&out.answer).unwrap();
    assert!(told.contains("\"selected\":[1,3]"), "{told}");
}

/// **What the notation mode shows and the voice it edits are the
/// window's**: a staff, a part or the system shown, the staff edited moved
/// up and down and refused past the edge, the voice chosen; none of it is
/// recorded, and over a performance each is refused with why.
#[cfg(feature = "notation")]
#[test]
fn the_notation_mode_shows_a_staff_and_edits_a_voice_of_it() {
    let sequence = Arc::new(Mutex::new(EventSequence::new(vec![
        SeqEvent::new(
            0.0,
            json!({"midinote": 72, "dur": 1.0, "value": [1, 4], "staff": 0, "voice": 0}),
        ),
        SeqEvent::new(
            0.0,
            json!({"midinote": 48, "dur": 1.0, "value": [1, 4], "staff": 1, "voice": 0}),
        ),
    ])));
    let mut midi = editor(shared());
    let out = midi.event(&window_verb("show_staff"), 1);
    assert!(
        out.record.is_none() && midi.editing().scope == Scope::System,
        "refused with the mode off"
    );
    let mut e = editor(sequence);
    assert_eq!(e.editing().mode, Mode::Notation, "the format's mode");
    let out = e.event(&window_verb("staff_up"), 2);
    let told = serde_json::to_string(&out.answer).unwrap();
    assert!(told.contains("top staff"), "{told}");
    e.event(&window_verb("show_staff"), 2);
    e.event(&window_verb("staff_down"), 2);
    assert_eq!(e.editing().voice, [1, 0]);
    assert_eq!(
        e.editing().scope,
        Scope::Staff(1),
        "the staff shown follows"
    );
    let out = e.event(&window_verb("staff_down"), 2);
    let told = serde_json::to_string(&out.answer).unwrap();
    assert!(told.contains("bottom staff"), "{told}");
    e.event(&window_verb("voice_2"), 2);
    assert_eq!(e.editing().voice, [1, 1]);
    e.event(&window_verb("show_system"), 2);
    assert_eq!(e.editing().scope, Scope::System);
    assert!(out.record.is_none());
}

/// **The panel follows the roll and edits through it**: shown by its verb
/// (the window drawn again), the roll's marks shown in the inspector and the
/// list, a velocity typed written on the marked note as one entry, and a row
/// chosen in the list marked on the roll.
#[test]
fn the_panel_follows_the_roll_and_edits_through_it() {
    let sequence = shared();
    let mut e = new_json(sequence.clone(), r#"{"rate": 100.0, "version": 1}"#);
    let names: Value = serde_json::from_str(&call_json(&mut e, r#"{"verb": "dialogs"}"#)).unwrap();
    let numbered: serde_json::Map<String, Value> = names["dialogs"]
        .as_array()
        .unwrap()
        .iter()
        .enumerate()
        .map(|(i, n)| (n.as_str().unwrap().to_string(), json!(200 + i as i64)))
        .collect();
    let ids = |name: &str| numbered[name].as_i64().unwrap();
    let request = json!({"verb": "window", "widget": 40, "dialogs": numbered}).to_string();
    let tree = call_json(&mut e, &request);
    assert!(!tree.contains("\"table\""), "hidden at first");
    assert!(tree.contains("tell_marks"), "told with no panel: {tree}");
    call_json(&mut e, r#"{"verb": "sync", "window": 39}"#);
    e.event(&gesture("marked", vec![json!(1)]), 1);
    let out = e.event(&window_verb("toggle_panel:events"), 1);
    assert!(out.restructure && out.record.is_none());
    let tree = e.window(40).to_string();
    assert!(tree.contains("\"table\""), "{tree}");
    assert!(
        tree.contains("\"selected\":[1]"),
        "the notes marked stay marked beside the panel: {tree}"
    );
    e.event(&gesture("marked", vec![]), 1);
    // the roll says what the hand marked
    let out = e.event(&gesture("marked", vec![json!(1)]), 1);
    let told = serde_json::to_string(&out.answer).unwrap();
    assert!(told.contains("\"Velocity\""), "{told}");
    // a velocity typed in the inspector
    let field = Event {
        addr: "/gui_event".into(),
        args: vec![
            json!(e.field_id("velocity").unwrap()),
            json!(2),
            json!(1),
            json!(110.0),
        ],
    };
    let out = e.event(&field, 1);
    assert!(out.record.is_some(), "one entry");
    let sequence_held = sequence.lock().unwrap().clone();
    let keys = sequence_held.get(1).unwrap().keys();
    assert_eq!(sequence_held.velocity_of(keys), 110.0);
    // a row chosen in the list marks its note
    let list = Event {
        addr: "/gui_event".into(),
        args: vec![
            json!(ids("events:list")),
            json!(3),
            json!(2),
            json!("select"),
            json!(1),
        ],
    };
    let out = e.event(&list, 2);
    let told = serde_json::to_string(&out.answer).unwrap();
    assert!(told.contains("\"selected\":[2]"), "{told}");
    // two notes that differ are moved together, and an undo begins again
    e.event(&gesture("marked", vec![json!(1), json!(2)]), 2);
    let pitches = |s: &Shared| -> Vec<Value> {
        let held = s.lock().unwrap();
        [1, 2]
            .map(|id| held.get(id).unwrap().keys()["midinote"].clone())
            .to_vec()
    };
    let was = pitches(&sequence);
    let up = Event {
        addr: "/gui_event".into(),
        args: vec![
            json!(e.field_id("pitch").unwrap()),
            json!(4),
            json!(2),
            json!(2.0),
        ],
    };
    let out = e.event(&up, 2);
    assert!(out.record.is_some());
    let now = pitches(&sequence);
    for (was, now) in was.iter().zip(&now) {
        assert_eq!(now.as_f64().unwrap() - was.as_f64().unwrap(), 2.0);
    }
    assert_eq!(e.moved_by("pitch"), 2.0);
    e.interrupted();
    assert_eq!(e.moved_by("pitch"), 0.0);
}

fn window_verb(verb: &str) -> Event {
    Event {
        addr: "/gui_event".into(),
        args: vec![json!(39), json!(1), json!(0), json!(verb)],
    }
}

/// A take a hand played: two notes off the grid, the second short.
#[cfg(feature = "notation")]
fn take() -> Shared {
    Arc::new(Mutex::new(EventSequence::new(vec![
        SeqEvent::new(
            0.03,
            json!({"midinote": 60, "sustain": 0.94, "velocity": 71, "instrument": "bell"}),
        ),
        SeqEvent::new(
            1.02,
            json!({"midinote": 64, "sustain": 0.4, "velocity": 83, "instrument": "bell"}),
        ),
    ])))
}

/// **The notation mode is the window's, and changes nothing in the
/// sequence**: a take is shown as the page it reads as, each note where it is
/// written and as long, and is as it was; turned off, the roll shows what was
/// played again.
#[cfg(feature = "notation")]
#[test]
fn the_notation_mode_shows_a_take_as_its_page_and_leaves_it() {
    let sequence = take();
    let before = sequence.lock().unwrap().clone();
    let mut e = editor(sequence.clone());
    assert_eq!(e.editing().mode, Mode::Events);
    let starts = |e: &mut NotesEditor| -> Vec<f64> {
        let props = call_json(e, r#"{"verb": "props", "widget": 40}"#);
        let props: Value = serde_json::from_str(&props).unwrap();
        let notes: Vec<f64> = serde_json::from_value(props["notes"].clone()).unwrap();
        notes.iter().step_by(5).copied().collect()
    };
    assert_eq!(starts(&mut e), [3.0, 102.0]);
    let out = e.event(&window_verb(NOTATION_MODE), 1);
    assert!(out.record.is_none() && out.restructure, "{:?}", out.answer);
    assert_eq!(e.editing().mode, Mode::Notation);
    assert_eq!(starts(&mut e), [0.0, 100.0], "where they are written");
    assert_eq!(e.actions(false, false)[NOTATION_MODE].checked, Some(true));
    assert!(!e.actions(false, false)[ARM].enabled, "nothing is recorded");
    assert!(e.arm(true).is_err());
    assert_eq!(*sequence.lock().unwrap(), before);
    e.event(&window_verb(NOTATION_MODE), 1);
    assert_eq!(e.editing().mode, Mode::Events);
    assert_eq!(starts(&mut e), [3.0, 102.0]);
}

/// **An edit of the page is the take's**: the note it touched is as it was
/// written, one it wrote is new, and the other is as it was played.
#[cfg(feature = "notation")]
#[test]
fn an_edit_in_notation_mode_leaves_the_rest_of_the_take_as_played() {
    let sequence = take();
    let before = sequence.lock().unwrap().clone();
    let ids: Vec<u64> = before.events.iter().map(|e| e.id).collect();
    let mut e = editor(sequence.clone());
    e.event(&window_verb(NOTATION_MODE), 1);
    let out = e.event(&gesture("accent", vec![json!(ids[1])]), 2);
    assert!(out.record.is_some(), "{:?}", out.answer);
    let after = sequence.lock().unwrap().clone();
    assert_eq!(after.events[0], before.events[0], "as it was played");
    let accented = after.get(ids[1]).unwrap();
    assert_eq!(accented.data.0["articulations"], json!(["acc"]));
    assert_eq!(accented.at.0, 1.02, "an accent moves nothing");
    // a note drawn over the page is one of the take
    let props = call_json(&mut e, r#"{"verb": "props", "widget": 40}"#);
    let props: Value = serde_json::from_str(&props).unwrap();
    let notes: Vec<Value> = serde_json::from_value(props["notes"].clone()).unwrap();
    let mut report: Vec<Value> = Vec::new();
    for (id, note) in ids.iter().zip(notes.as_chunks::<5>().0) {
        report.push(json!(id));
        report.extend(note.iter().cloned());
    }
    report.extend([0.0, 200.0, 100.0, 67.0, 64.0, 0.0].map(|v| json!(v)));
    let out = e.event(&gesture("notes", report), 3);
    assert!(out.record.is_some(), "{:?}", out.answer);
    let now = sequence.lock().unwrap().clone();
    assert_eq!(
        now.events[..2],
        after.events[..],
        "the others are as they were"
    );
    let drawn = &now.events[2];
    assert_eq!((drawn.at.0, &drawn.data.0["midinote"]), (2.0, &json!(67.0)));
    assert_eq!(drawn.data.0["instrument"], "bell");
    // and one entry takes it back
    let undone = out.record.unwrap().legs[0].backward.clone();
    let undone: EventsIntent = serde_json::from_value(undone).unwrap();
    sequence.lock().unwrap().edit(undone).unwrap();
    assert_eq!(sequence.lock().unwrap().events, after.events);
}

/// **Over MIDI there is no notation mode**: the verb and what a page writes
/// are refused naming the conversion that gives them.
#[test]
fn midi_has_no_notation_mode() {
    let midi = shared().lock().unwrap().as_midi(events::MidiSpec::Midi1);
    let mut e = editor(Arc::new(Mutex::new(midi.unwrap())));
    let states = e.actions(false, false);
    let slur = gesture("slur", vec![json!(1), json!(2)]);
    for (verb, event) in [
        (NOTATION_MODE, window_verb(NOTATION_MODE)),
        ("show_staff", window_verb("show_staff")),
        ("slur", slur),
    ] {
        assert!(!states[verb].enabled, "{verb}");
        let out = e.event(&event, 1);
        let told = serde_json::to_string(&out.answer).unwrap();
        assert!(told.contains("convert a copy to a sequence"), "{told}");
    }
    assert!(states["convert_events"].enabled);
}

/// **A page converted to MIDI is a copy that sounds as the page did**, its
/// notation left out, and the page is as it was.
#[cfg(feature = "notation")]
#[test]
fn converting_a_page_to_midi_opens_a_copy_and_leaves_the_page() {
    let sequence = page();
    let before = sequence.lock().unwrap().clone();
    let mut e = editor(sequence.clone());
    let out = e.event(&window_verb("convert_midi2"), 1);
    assert!(out.record.is_none());
    assert_eq!(*sequence.lock().unwrap(), before);
    let converted = out.converted.expect("the copy");
    assert_eq!(converted["title"], json!("Notes (MIDI 2.0)"));
    let copy: EventSequence = serde_json::from_value(converted["sequence"].clone()).unwrap();
    assert_eq!(copy.format().name(), "2.0");
    assert!(
        copy.events
            .iter()
            .all(|ev| ev.data.0.get("value").is_none())
    );
}

/// **MIDI converted to a sequence is a copy**, and a sequence of either kind,
/// a page or what a hand played, is one already.
#[test]
fn midi_converts_to_a_sequence_and_a_sequence_is_one() {
    let midi = shared().lock().unwrap().as_midi(events::MidiSpec::Midi2);
    let mut e = editor(Arc::new(Mutex::new(midi.unwrap())));
    let out = e.event(&window_verb("convert_events"), 1);
    let converted = out.converted.expect("the copy");
    assert_eq!(converted["title"], json!("Notes (sequence)"));
    let copy: EventSequence = serde_json::from_value(converted["sequence"].clone()).unwrap();
    assert_eq!(copy.format().name(), "events");
    #[cfg(feature = "notation")]
    let sequences = [Arc::new(Mutex::new(copy)), page()];
    #[cfg(not(feature = "notation"))]
    let sequences = [Arc::new(Mutex::new(copy))];
    for sequence in sequences {
        let mut again = editor(sequence);
        assert!(!again.actions(false, false)["convert_events"].enabled);
        let out = again.event(&window_verb("convert_events"), 2);
        assert!(out.converted.is_none());
        let told = serde_json::to_string(&out.answer).unwrap();
        assert!(told.contains("a sequence already"), "{told}");
    }
}

/// **Turning the notation mode on asks for what the sequence does not say of
/// its page**, once: `Cancel` leaves the mode off, `OK` turns it on and keeps
/// the answer in the sequence as one edit, and the next time nothing is asked.
#[cfg(feature = "notation")]
#[test]
fn the_notation_mode_asks_once_for_what_is_not_said() {
    let sequence = shared();
    sequence.lock().unwrap().read_midi_key(Some(-3));
    let mut e = new_json(sequence.clone(), r#"{"rate": 100.0, "version": 1}"#);
    let names: Value = serde_json::from_str(&call_json(&mut e, r#"{"verb": "dialogs"}"#)).unwrap();
    let ids: serde_json::Map<String, Value> = names["dialogs"]
        .as_array()
        .unwrap()
        .iter()
        .enumerate()
        .map(|(i, name)| (name.as_str().unwrap().to_string(), json!(100 + i)))
        .collect();
    let request = json!({"verb": "window", "widget": 40, "dialogs": ids}).to_string();
    call_json(&mut e, &request);
    call_json(&mut e, r#"{"verb": "sync", "window": 39}"#);
    let said = |e: &mut NotesEditor, name: &str, tag: &str| {
        let event = Event {
            addr: "/gui_event".into(),
            args: vec![ids[name].clone(), json!(1), json!(0), json!(tag)],
        };
        e.event(&event, 1)
    };
    let before = sequence.lock().unwrap().clone();
    let out = e.event(&window_verb(NOTATION_MODE), 1);
    let answer = serde_json::to_value(out.answer.unwrap()).unwrap();
    let props = |name: &str| {
        let corrections = answer["corrections"].as_array().unwrap();
        let of = |c: &&Value| c["widget"] == ids[name];
        corrections
            .iter()
            .filter(of)
            .map(|c| c["props"].clone())
            .reduce(|mut a, b| {
                a.as_object_mut()
                    .unwrap()
                    .extend(b.as_object().unwrap().clone());
                a
            })
            .unwrap()
    };
    assert_eq!(props("notation")["open"], 1, "{answer}");
    // the key is the file's: shown, and not asked
    let key = props("notation:key");
    assert_eq!(
        (&key["index"], &key["enabled"]),
        (&json!(10), &json!(false))
    );
    assert_eq!(
        props("notation:meter"),
        json!({"value": "4/4", "enabled": true})
    );
    // Cancel: the mode is off and nothing is said
    said(&mut e, "notation:cancel", "click");
    assert_eq!(e.editing().mode, Mode::Events);
    assert_eq!(*sequence.lock().unwrap(), before);
    // OK, in 3/4 with ties
    e.event(&window_verb(NOTATION_MODE), 1);
    said(&mut e, "notation:meter", "3/4");
    said(&mut e, "notation:writing", "2");
    let out = said(&mut e, "notation:ok", "click");
    assert!(out.record.is_some(), "{:?}", out.answer);
    assert_eq!(e.editing().mode, Mode::Notation);
    let held = sequence.lock().unwrap().clone();
    assert_eq!(held.events, before.events, "the notes are as they were");
    assert_eq!(held.format().name(), "events");
    assert_eq!(held.midi_meters(4), [(0, 3, 4)]);
    assert_eq!(held.key_said(), Some("Eb"));
    assert_eq!(
        held.parts_read()[0].writing.polyphony,
        clausters_document::events::Polyphony::Ties
    );
    // off and on again: everything is said
    e.event(&window_verb(NOTATION_MODE), 2);
    assert_eq!(e.editing().mode, Mode::Events);
    let out = e.event(&window_verb(NOTATION_MODE), 2);
    assert_eq!(e.editing().mode, Mode::Notation);
    assert!(out.record.is_none());
}

/// **A script says it with the call**, and is asked nothing: what it leaves
/// out is read, and not kept.
#[cfg(feature = "notation")]
#[test]
fn a_script_turns_the_notation_mode_on_with_what_it_says() {
    let sequence = shared();
    let mut e = editor(sequence.clone());
    let verb = |values: Value| {
        let mut event = window_verb(NOTATION_MODE);
        event.args.push(values);
        event
    };
    let out = e.event(
        &verb(json!({"on": true, "meter": "5/8", "tuplets": [3]})),
        1,
    );
    assert!(out.record.is_some(), "{:?}", out.answer);
    let held = sequence.lock().unwrap().clone();
    assert_eq!(held.midi_meters(4), [(0, 5, 8)]);
    assert_eq!(held.reading().unwrap(), &json!({"tuplets": [3]}));
    e.event(&verb(json!({"on": true})), 2);
    assert_eq!(e.editing().mode, Mode::Notation, "on is not the other");
    for (bad, why) in [
        (
            json!({"on": true, "meter": "three"}),
            "a meter is written as 3/4",
        ),
        (json!({"on": true, "key": "H"}), "tonic"),
    ] {
        let out = e.event(&verb(bad), 2);
        assert!(out.record.is_none());
        let told = serde_json::to_string(&out.answer).unwrap();
        assert!(told.contains(why), "{told}");
    }
    e.event(&verb(json!({"on": false})), 2);
    assert_eq!(e.editing().mode, Mode::Events);
}

/// **A meter that is not one keeps the dialog up**, and says why.
#[cfg(feature = "notation")]
#[test]
fn a_meter_that_is_not_one_is_refused_in_the_dialog() {
    let mut e = new_json(shared(), r#"{"rate": 100.0, "version": 1}"#);
    let ids: serde_json::Map<String, Value> = super::dialogs::names()
        .into_iter()
        .enumerate()
        .map(|(i, name)| (name, json!(100 + i)))
        .collect();
    call_json(
        &mut e,
        &json!({"verb": "window", "widget": 40, "dialogs": ids}).to_string(),
    );
    call_json(&mut e, r#"{"verb": "sync", "window": 39}"#);
    e.event(&window_verb(NOTATION_MODE), 1);
    let event = |name: &str, tag: &str| Event {
        addr: "/gui_event".into(),
        args: vec![ids[name].clone(), json!(1), json!(0), json!(tag)],
    };
    e.event(&event("notation:meter", "three"), 1);
    let out = e.event(&event("notation:ok", "click"), 1);
    assert!(out.record.is_none());
    let answer = serde_json::to_value(out.answer.unwrap()).unwrap();
    assert!(answer.to_string().contains("a meter is written as 3/4"));
    assert_eq!(e.editing().mode, Mode::Events);
}

/// **A bare window has no dialog**, and converts as it did.
#[test]
fn a_bare_roll_names_no_dialog() {
    let mut e = new_json(shared(), r#"{"rate": 100.0, "chrome": false}"#);
    assert_eq!(
        call_json(&mut e, r#"{"verb": "dialogs"}"#),
        r#"{"dialogs":[]}"#
    );
}

/// **In notation mode a note lands on a written value, in the voice edited,
/// and sounds as written**; a slur over a selection is a page's mark, heard
/// at once; and the writing of the polyphony is an edit of the parts.
#[cfg(feature = "notation")]
#[test]
fn a_note_in_notation_mode_is_written_and_its_sound_derived() {
    let sequence = page();
    let mut e = editor(sequence.clone());
    e.event(&window_verb("voice_2"), 2);
    assert_eq!(e.editing().voice, [0, 1]);
    // a new note, a little off the grid and a little short of a half
    let props: Value =
        serde_json::from_str(&call_json(&mut e, r#"{"verb": "props", "widget": 40}"#)).unwrap();
    let mut values = Vec::new();
    let notes: Vec<f64> = serde_json::from_value(props["notes"].clone()).unwrap();
    let ids: Vec<u64> = serde_json::from_value(props["note_ids"].clone()).unwrap();
    for (i, id) in ids.iter().enumerate() {
        values.push(json!(id));
        values.extend(notes[i * 5..i * 5 + 5].iter().map(|v| json!(v)));
    }
    values.extend([
        json!(0),
        json!(203.0),
        json!(190.0),
        json!(67.0),
        json!(64.0),
        json!(0.0),
    ]);
    let out = e.event(&gesture("notes", values), 2);
    assert!(out.record.is_some(), "{:?}", out.answer);
    let held = sequence.lock().unwrap().clone();
    let new = held
        .events
        .iter()
        .find(|ev| ev.data.0["midinote"] == json!(67.0))
        .unwrap();
    assert_eq!(new.at.0, 2.0, "on the grid");
    assert_eq!(new.data.0["value"], json!([1, 2]), "a half");
    assert_eq!(
        (new.data.0["staff"].clone(), new.data.0["voice"].clone()),
        (json!(0), json!(1))
    );
    assert!(
        new.data.0.get("sustain").is_some(),
        "what it sounds is derived"
    );
    // a slur over the first two
    let first: Vec<u64> = held.events.iter().take(2).map(|ev| ev.id).collect();
    let out = e.event(&gesture("slur", vec![json!(first[0]), json!(first[1])]), 3);
    assert_eq!(out.record.expect("an entry").label, "write a slur");
    let spanners = sequence.lock().unwrap().notation.clone().unwrap()["spanners"].clone();
    assert!(
        spanners
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s["kind"] == "slur")
    );
    // the writing
    let out = e.event(&window_verb("write_ties"), 4);
    assert_eq!(
        out.record.expect("an entry").label,
        "write the polyphony with ties"
    );
    assert_eq!(e.actions(true, false)["write_ties"].checked, Some(true));
}

/// **A mark of a page is the notation mode's**: in events mode it is refused
/// with why, and the menu reads it unavailable.
#[test]
fn a_page_s_mark_waits_for_the_notation_mode() {
    let mut e = editor(shared());
    let out = e.event(&gesture("slur", vec![json!(1), json!(2)]), 1);
    assert!(out.record.is_none());
    assert!(!e.actions(false, false)["slur"].enabled);
}

/// **Without the notation layer the mode says why it is not there**, and
/// stays off.
#[cfg(not(feature = "notation"))]
#[test]
fn without_the_notation_layer_the_mode_says_why() {
    let mut e = editor(shared());
    let out = e.event(&window_verb(NOTATION_MODE), 1);
    let told = serde_json::to_string(&out.answer).unwrap();
    assert!(told.contains("notation layer"), "{told}");
    assert!(out.record.is_none());
    assert_eq!(e.editing().mode, Mode::Events);
}

/// **A page's marks are drawn with the engraver's symbols**, asked once and
/// only when the roll first shows a page: an accent the engraver has an
/// outline for is its character, and a tenuto it has none for the text the
/// palette labels it with, one mark after another with a space between, for
/// the roll to lay each out. The outlines reach the roll as its `glyphs`.
#[cfg(feature = "notation")]
#[test]
fn a_page_s_marks_are_drawn_with_the_engraver_s_symbols() {
    let mut midi = editor(shared());
    let asked = Arc::new(Mutex::new(0));
    let count = Arc::clone(&asked);
    let outlines: crate::notes::OutlineSource = Arc::new(move |codes: &[&str]| {
        *count.lock().unwrap() += 1;
        codes
            .iter()
            .filter(|c| **c == "E4A0")
            .map(|c| (c.to_string(), "M0 0 L100 0 L100 100 Z".to_string()))
            .collect()
    });
    midi.set_outlines(Some(outlines.clone()));
    midi.event(&gesture("accent", vec![json!(1)]), 1);
    assert_eq!(
        *asked.lock().unwrap(),
        0,
        "a roll in events mode asks nothing"
    );
    let sequence = page();
    let mut e = new_json(sequence.clone(), r#"{"rate": 100.0, "version": 1}"#);
    e.set_outlines(Some(outlines));
    let told = e.window(40).to_string();
    call_json(&mut e, r#"{"verb": "sync", "window": 39}"#);
    assert!(told.contains("\"glyphs\":{\"E4A0\""), "{told}");
    let first = sequence.lock().unwrap().events[0].id;
    e.event(&gesture("accent", vec![json!(first)]), 2);
    let out = e.event(&gesture("tenuto", vec![json!(first)]), 3);
    let Some(Answer::Push { corrections, .. }) = out.answer else {
        panic!("a correction");
    };
    let marks = corrections
        .iter()
        .find_map(|c| c.props.get("marks"))
        .expect("the marks");
    assert_eq!(marks[0], json!("\u{E4A0} -"));
    e.window(40);
    assert_eq!(*asked.lock().unwrap(), 1, "asked once");
}

/// **The lanes are chosen by the tabs the roll draws over its lane**: the
/// velocities first, then each curve of the sequence; a curve added from
/// the roll is one entry and a tab more, and a tab pressed shows its lane in
/// the roll, recording nothing. A roll alone draws its rows stacked, and no
/// tabs.
#[test]
fn the_lanes_are_chosen_by_their_tabs_and_a_curve_added_is_one_entry() {
    let sequence = shared();
    let mut e = new_json(sequence.clone(), r#"{"rate": 100.0, "version": 1}"#);
    let alone = e.window(40);
    assert!(
        alone["children"][2]["children"][0]
            .get("lane_tabs")
            .is_none(),
        "a roll alone"
    );
    let window: Value = serde_json::from_str(&call_json(
        &mut e,
        r#"{"verb": "window", "widget": 40, "dialogs": {"events:list": 41}}"#,
    ))
    .unwrap();
    call_json(&mut e, r#"{"verb": "sync", "window": 39}"#);
    let roll = &window["children"][2]["children"][0];
    assert_eq!(roll["lane_tabs"], json!(["velocity", "velocity"]));
    assert_eq!(roll["lane"], "velocity");
    assert!(
        !window["children"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["view"] == "tabs"),
        "no tabs at the window's foot"
    );
    let out = e.event(&gesture("curve_cc1", vec![]), 1);
    assert!(out.record.is_some(), "one entry");
    let curve = sequence.lock().unwrap().automation[0].id.0;
    let told = serde_json::to_string(&out.answer).unwrap();
    assert!(
        told.contains(&format!(
            "\"lane_tabs\":[\"velocity\",\"velocity\",\"{curve}\",\"CC 1 ch 1\"]"
        )),
        "{told}"
    );
    let out = e.event(&gesture("lane", vec![json!(curve.to_string())]), 2);
    assert!(out.record.is_none());
    let told = serde_json::to_string(&out.answer).unwrap();
    assert!(told.contains(&format!("\"lane\":\"{curve}\"")), "{told}");
}

/// **The display panel says how the roll draws what is beyond its boxes**:
/// shown by its switch (the window drawn again), a report of it is a setting
/// of the window's and no entry, the roll drawn as it says -- the pitch line
/// taken off, the slurs drawn as chosen -- and a lane taken off the tabs.
#[test]
fn the_display_panel_sets_how_the_roll_draws_and_records_nothing() {
    let sequence = shared();
    let mut e = new_json(sequence.clone(), r#"{"rate": 100.0, "version": 1}"#);
    let names: Value = serde_json::from_str(&call_json(&mut e, r#"{"verb": "dialogs"}"#)).unwrap();
    let numbered: serde_json::Map<String, Value> = names["dialogs"]
        .as_array()
        .unwrap()
        .iter()
        .enumerate()
        .map(|(i, n)| (n.as_str().unwrap().to_string(), json!(200 + i as i64)))
        .collect();
    let ids = |name: &str| numbered[name].as_i64().unwrap();
    let request = json!({"verb": "window", "widget": 40, "dialogs": numbered}).to_string();
    let tree = call_json(&mut e, &request);
    assert!(
        tree.contains("\"slur_style\":\"arc\""),
        "drawn as the default"
    );
    assert!(
        !tree.contains("Pitch line between notes"),
        "hidden at first"
    );
    call_json(&mut e, r#"{"verb": "sync", "window": 39}"#);
    let out = e.event(&window_verb("toggle_panel:display"), 1);
    assert!(out.restructure && out.record.is_none());
    let tree = e.window(40).to_string();
    assert!(tree.contains("Pitch line between notes"), "{tree}");
    let report = |id: i64, value: Value| Event {
        addr: "/gui_event".into(),
        args: vec![json!(id), json!(2), json!(1), value],
    };
    let out = e.event(&report(ids("display:pitch_line"), json!(0)), 1);
    assert!(out.record.is_none(), "a setting, no entry");
    let told = serde_json::to_string(&out.answer).unwrap();
    assert!(told.contains("\"lines\":[]"), "{told}");
    let out = e.event(&report(ids("display:slurs"), json!(4)), 1);
    let told = serde_json::to_string(&out.answer).unwrap();
    assert!(told.contains("\"slur_style\":\"band\""), "{told}");
    // the lane under the roll: its velocities as bars, and the height its
    // divider was left at, which the panel shows
    assert!(told.contains("\"velocities\":\"curve\""), "{told}");
    let out = e.event(&report(ids("display:velocities"), json!(1)), 1);
    let told = serde_json::to_string(&out.answer).unwrap();
    assert!(told.contains("\"velocities\":\"bars\""), "{told}");
    let out = e.event(&gesture("lane_height", vec![json!(180.4)]), 1);
    assert!(out.record.is_none(), "the view's, no entry");
    let told = serde_json::to_string(&out.answer).unwrap();
    assert!(told.contains("\"lane_height\":180.0"), "{told}");
    // the velocity taken off the tabs leaves no lane drawn
    e.event(&gesture("curve_cc1", vec![]), 1);
    let out = e.event(&report(ids("display:lane:0"), json!(0)), 2);
    let told = serde_json::to_string(&out.answer).unwrap();
    assert!(told.contains("\"CC 1 ch 1\"]"), "{told}");
    assert!(!told.contains("\"lane_tabs\":[\"velocity\""), "{told}");
    let said: Value = serde_json::from_str(&call_json(&mut e, r#"{"verb": "editing"}"#)).unwrap();
    assert_eq!(said["display"]["slurs"], "band");
    assert_eq!(said["display"]["hidden_lanes"], json!(["velocity"]));
    let panels: Value = serde_json::from_str(&call_json(&mut e, r#"{"verb": "panels"}"#)).unwrap();
    assert_eq!(panels["display"], true);
    // a client's setting is checked, and a refused one changes nothing
    let refused = call_json(
        &mut e,
        r#"{"verb": "sync", "display": {"marks": "spiral"}}"#,
    );
    assert!(refused.contains("refused"), "{refused}");
}

/// A roll whose window is its sequence's only holder, every dialog numbered
/// from 100, its window 39 and its roll 40; and its widgets by name.
fn holder(sequence: Shared) -> (NotesEditor, serde_json::Map<String, Value>) {
    let mut e = new_json(sequence, r#"{"rate": 100.0, "version": 1}"#);
    let names: Value = serde_json::from_str(&call_json(&mut e, r#"{"verb": "dialogs"}"#)).unwrap();
    let ids: serde_json::Map<String, Value> = names["dialogs"]
        .as_array()
        .unwrap()
        .iter()
        .enumerate()
        .map(|(i, name)| (name.as_str().unwrap().to_string(), json!(100 + i)))
        .collect();
    call_json(
        &mut e,
        &json!({"verb": "window", "widget": 40, "dialogs": ids}).to_string(),
    );
    call_json(&mut e, r#"{"verb": "sync", "window": 39, "asks": true}"#);
    (e, ids)
}

/// **A roll that holds its sequence alone has a file**: Save with none yet
/// asks where, Save with one names it for the holder to write, a close with
/// changes the file does not hold asks first, and Don't save closes.
#[test]
fn a_roll_with_a_file_saves_and_asks_before_a_close_loses_work() {
    let sequence = shared();
    let (mut e, ids) = holder(sequence.clone());
    assert!(e.actions(false, false)["save"].enabled);
    // its window asks before a close, as every application's that holds
    // its work alone; a client's roll does not
    assert_eq!(e.window(40)["ask_close"], true);
    assert_eq!(editor(shared()).window(40)["ask_close"], false);
    let file = e.window(40)["menu"][0]["menu"].to_string();
    assert!(
        file.contains("open_file") && file.contains("save_as"),
        "{file}"
    );
    // no file yet: the Save as form, offering a file of the format
    let out = e.event(&window_verb("save"), 1);
    assert!(out.save.is_none());
    let told = serde_json::to_string(&out.answer).unwrap();
    assert!(told.contains("untitled.clseq"), "{told}");
    let said = |e: &mut NotesEditor, name: &str, tag: &str| {
        let event = Event {
            addr: "/gui_event".into(),
            args: vec![ids[name].clone(), json!(1), json!(0), json!(tag)],
        };
        e.event(&event, 1)
    };
    let chosen = Event {
        addr: "/gui_event".into(),
        args: vec![
            ids["file"].clone(),
            json!(1),
            json!(0),
            json!("chosen"),
            json!("MIDI file"),
            json!("/tmp/a roll.mid"),
        ],
    };
    let out = e.event(&chosen, 1);
    assert_eq!(out.save.as_deref(), Some("/tmp/a roll.mid"));
    // a path the host said: Save names it at once
    call_json(&mut e, r#"{"verb": "sync", "path": "/tmp/b.clseq"}"#);
    let out = e.event(&window_verb("save"), 1);
    assert_eq!(out.save.as_deref(), Some("/tmp/b.clseq"));
    // a file of another format is not saved over: it asks, offering the name
    // the sequence is written under
    call_json(&mut e, r#"{"verb": "sync", "path": "/tmp/c.mid"}"#);
    let out = e.event(&window_verb("save"), 1);
    assert!(out.save.is_none());
    let told = serde_json::to_string(&out.answer).unwrap();
    assert!(told.contains("/tmp/c.clseq"), "{told}");
    call_json(&mut e, r#"{"verb": "sync", "path": "/tmp/b.clseq"}"#);
    // a change the file does not hold, and a close
    assert!(!e.unsaved());
    sequence.lock().unwrap().events.pop();
    assert!(e.unsaved());
    let out = e.event(&window_verb("close"), 2);
    assert!(!out.close, "asked first");
    let out = said(&mut e, "close:discard", "click");
    assert!(out.close, "Don't save closes");
}

/// **Save as in another kind of file writes a copy**: asked first where that
/// kind has no place for part of the sequence, naming it, and the window keeps
/// its file and what it has not saved. A close that waited for a save does not
/// go by one.
#[test]
fn another_kind_of_file_is_a_copy_and_says_what_it_leaves_out() {
    let sequence = shared();
    sequence.lock().unwrap().events[0]
        .data
        .0
        .as_object_mut()
        .unwrap()
        .insert("instrument".into(), json!("pluck"));
    let (mut e, ids) = holder(sequence.clone());
    call_json(&mut e, r#"{"verb": "sync", "path": "/tmp/b.clseq"}"#);
    let chosen = |e: &mut NotesEditor, path: &str| {
        e.event(&window_verb("save_as"), 1);
        let event = Event {
            addr: "/gui_event".into(),
            args: vec![
                ids["file"].clone(),
                json!(1),
                json!(0),
                json!("chosen"),
                json!("MIDI file, as it is played"),
                json!(path),
            ],
        };
        e.event(&event, 1)
    };
    let said = |e: &mut NotesEditor, name: &str| {
        let event = Event {
            addr: "/gui_event".into(),
            args: vec![ids[name].clone(), json!(1), json!(0), json!("click")],
        };
        e.event(&event, 1)
    };
    let out = chosen(&mut e, "/tmp/b.mid");
    assert!(out.save.is_none(), "asked first");
    let told = serde_json::to_string(&out.answer).unwrap();
    assert!(told.contains("b.mid leaves out the defs"), "{told}");
    // another kind, instead
    let out = said(&mut e, "copy:discard");
    let told = serde_json::to_string(&out.answer).unwrap();
    assert!(out.save.is_none() && told.contains("b.clseq"), "{told}");
    chosen(&mut e, "/tmp/b.mid");
    let out = said(&mut e, "copy:ok");
    assert_eq!(out.save.as_deref(), Some("/tmp/b.mid"));
    assert_eq!(e.file_path().as_deref(), Some("/tmp/b.clseq"));
    // its own kind is asked nothing
    let out = chosen(&mut e, "/tmp/c.clseq");
    assert_eq!(out.save.as_deref(), Some("/tmp/c.clseq"));
    // a close waiting for a save is not let go by a copy
    call_json(&mut e, r#"{"verb": "sync", "path": null}"#);
    sequence.lock().unwrap().events.pop();
    assert!(!e.event(&window_verb("close"), 2).close);
    said(&mut e, "close:ok");
    let out = chosen(&mut e, "/tmp/d.mid");
    assert!(out.save.is_none() && !out.close);
    let out = said(&mut e, "copy:ok");
    assert_eq!(out.save.as_deref(), Some("/tmp/d.mid"));
    assert!(!out.close, "the copy is not the save it waited for");
}

/// **A save over a file another program changed asks first**: Save over it
/// names the file for the holder to write, Save as asks for another name.
#[test]
fn a_save_over_a_file_another_program_changed_asks_first() {
    let dir = std::env::temp_dir().join(format!("clausters-roll-over-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("held.clseq");
    let at = path.to_str().unwrap().to_string();
    std::fs::write(&path, b"as read").unwrap();
    let (mut e, ids) = holder(shared());
    call_json(&mut e, &json!({"verb": "sync", "path": at}).to_string());
    let said = |e: &mut NotesEditor, name: &str| {
        let event = Event {
            addr: "/gui_event".into(),
            args: vec![ids[name].clone(), json!(1), json!(0), json!("click")],
        };
        e.event(&event, 1)
    };
    // as it was read, it is saved at once
    assert_eq!(
        e.event(&window_verb("save"), 1).save.as_deref(),
        Some(at.as_str())
    );
    std::fs::write(&path, b"another program's").unwrap();
    let out = e.event(&window_verb("save"), 2);
    assert!(out.save.is_none(), "asked first");
    let told = serde_json::to_string(&out.answer).unwrap();
    assert!(told.contains("another program"), "{told}");
    let out = said(&mut e, "over:discard");
    assert!(out.save.is_none());
    let told = serde_json::to_string(&out.answer).unwrap();
    assert!(told.contains("Save as"), "another name: {told}");
    e.event(&window_verb("save"), 3);
    let out = said(&mut e, "over:ok");
    assert_eq!(
        out.save.as_deref(),
        Some(at.as_str()),
        "over it all the same"
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

/// **A roll whose file it read is written over it**, and writing it asks
/// the sequence's format with the sequence not yet held: the lock is not
/// reentrant, and a second save over the same file stopped the host.
#[test]
fn a_roll_writes_over_the_file_it_read() {
    use crate::file::FileWindow;
    let dir = std::env::temp_dir().join(format!("clausters-roll-again-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("held.clseq");
    let at = path.to_str().unwrap().to_string();
    std::fs::write(
        &path,
        crate::notes::file::write(&EventSequence::default()).unwrap(),
    )
    .unwrap();
    let sequence = shared();
    let (mut e, _) = holder(sequence.clone());
    call_json(&mut e, &json!({"verb": "sync", "path": at}).to_string());
    assert!(
        e.disk().and_then(|d| d.bytes()).is_some(),
        "the file was read"
    );
    let (contents, _) = e.write_file(&at).unwrap();
    assert_eq!(
        contents,
        crate::notes::file::write(&sequence.lock().unwrap()).unwrap()
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

/// **A file another program changed is read again or asked about** when the
/// window comes back: with nothing unsaved it is opened again; with a change
/// the file does not hold the window asks, and Read again opens it.
#[test]
fn a_file_changed_on_disk_is_read_again_or_asked_about() {
    let dir = std::env::temp_dir().join(format!("clausters-roll-back-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("held.clseq");
    let at = path.to_str().unwrap().to_string();
    std::fs::write(&path, b"as read").unwrap();
    let sequence = shared();
    let (mut e, ids) = holder(sequence.clone());
    call_json(&mut e, &json!({"verb": "sync", "path": at}).to_string());
    let back = Event {
        addr: "/gui_event".into(),
        args: vec![json!(39), json!(1), json!(0), json!("activated"), json!(1)],
    };
    let open = Some(crate::closing::FileChange::Open(at.clone()));
    std::fs::write(&path, b"another program's").unwrap();
    assert_eq!(e.event(&back, 1).file, open, "nothing unsaved: read again");
    assert_eq!(e.event(&back, 1).file, None, "once");
    sequence.lock().unwrap().events.pop();
    assert!(e.unsaved());
    std::fs::write(&path, b"another program's, again").unwrap();
    let out = e.event(&back, 1);
    assert_eq!(out.file, None, "nothing read over the work");
    let told = serde_json::to_string(&out.answer).unwrap();
    assert!(told.contains("Read again"), "the question: {told}");
    let event = Event {
        addr: "/gui_event".into(),
        args: vec![
            ids["changed:ok"].clone(),
            json!(1),
            json!(0),
            json!("click"),
        ],
    };
    assert_eq!(e.event(&event, 1).file, open, "Read again");
    // **gone, with the folder it was in**: asked once, and Save writes it
    // there again; Ignore leaves the window as it is
    std::fs::remove_dir_all(&dir).unwrap();
    let out = e.event(&back, 1);
    let told = serde_json::to_string(&out.answer).unwrap();
    assert!(
        told.contains("Ignore") && told.contains("held.clseq"),
        "{told}"
    );
    let press = |button: &str| Event {
        addr: "/gui_event".into(),
        args: vec![ids[button].clone(), json!(1), json!(0), json!("click")],
    };
    assert_eq!(e.event(&press("gone:cancel"), 1).save, None);
    let out = e.event(&back, 1);
    assert!(
        !serde_json::to_string(&out.answer)
            .unwrap()
            .contains("Ignore"),
        "once"
    );
    *crate::file::FileWindow::disk_mut(&mut e) =
        Some(crate::on_disk::OnDisk::whole(&at, b"as read"));
    e.event(&back, 1);
    assert_eq!(e.event(&press("gone:ok"), 1).save, Some(at));
    assert!(dir.is_dir(), "its folder is there again");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// **A note drawn and undone leaves nothing to save**: the id it was given
/// is not handed out again, and is no change of the sequence.
#[test]
fn a_note_drawn_and_undone_is_nothing_to_save() {
    let sequence = shared();
    let mut e = editor(sequence.clone());
    let held = sequence.lock().unwrap().clone();
    e.set_saved(held.clone());
    let before = sequence.lock().unwrap().state();
    let event = SeqEvent::new(9.0, json!({"midinote": 72}));
    let add = clausters_document::events::EventsIntent::Add { event };
    sequence.lock().unwrap().edit(add).unwrap();
    assert!(e.unsaved());
    sequence.lock().unwrap().edit(before).unwrap();
    assert_ne!(sequence.lock().unwrap().next_id, held.next_id);
    assert!(!e.unsaved());
}

/// **A client's roll has the file section a multitrack's has**: New,
/// Open... and Close File, which hand the sequence back to its holder, and no
/// Save, since the holder keeps the work. A roll over another window's
/// sequence is a view of that window's document and has no file of its own.
#[test]
fn a_client_s_roll_has_new_open_and_close_file_and_a_view_none() {
    let mut e = editor(shared());
    let actions = e.actions(false, false);
    for verb in ["new_file", "open_file", "close_file"] {
        assert!(actions[verb].enabled, "{verb}");
    }
    assert!(!actions["save"].enabled && !actions["save_as"].enabled);
    let file = e.window(40)["menu"][0]["menu"].to_string();
    assert!(
        file.contains("open_file") && file.contains("close_file") && !file.contains("\"save\""),
        "{file}"
    );
    let out = e.event(&window_verb("save"), 1);
    let told = serde_json::to_string(&out.answer).unwrap();
    assert!(told.contains("writes no file"), "{told}");
    // New lets the sequence go at once: nothing is asked of a client's
    let out = e.event(&window_verb("new_file"), 2);
    assert_eq!(out.file, Some(crate::closing::FileChange::New));

    let mut view = editor(shared());
    view.set_view(true);
    let out = view.event(&window_verb("new_file"), 1);
    let told = serde_json::to_string(&out.answer).unwrap();
    assert!(told.contains("no file of its own"), "{told}");
    assert!(!view.actions(false, false)["open_file"].enabled);
    let file = view.window(40)["menu"][0]["menu"].to_string();
    assert!(
        !file.contains("open_file") && !file.contains("\"save\""),
        "{file}"
    );
}

/// **The events mode edits one channel or every one, the window's**: a
/// channel chosen from the menu is the one in force and the roll veils the
/// others' notes; nothing is recorded; a script sets it through `sync`; and
/// under MPE it is refused with why, from the menu and from a script.
#[test]
fn the_midi_mode_edits_the_channel_chosen() {
    let sequence = Arc::new(Mutex::new(EventSequence::new(vec![
        SeqEvent::new(0.0, json!({"midinote": 60, "sustain": 1.0})),
        SeqEvent::new(1.0, json!({"midinote": 64, "sustain": 1.0, "channel": 1})),
    ])));
    let mut e = editor(sequence);
    assert_eq!(e.editing().channel, None, "every channel, at first");
    assert_eq!(e.actions(false, false)["channel_all"].checked, Some(true));
    let out = e.event(&window_verb("channel_2"), 1);
    assert!(out.record.is_none(), "the window's, no edit");
    assert_eq!(e.editing().channel, Some(1));
    assert_eq!(e.actions(false, false)["channel_2"].checked, Some(true));
    let props = call_json(&mut e, r#"{"verb": "props", "widget": 40}"#);
    assert!(props.contains("\"dimmed\":[1,0]"), "{props}");
    // the lanes are the channel's curves and those of every channel, each
    // named with the channel it is on
    for (name, target) in [
        ("dynamics", json!({"cc": 11, "channel": 0})),
        ("dynamics", json!({"cc": 11, "channel": 1})),
        ("all", json!({"cc": 1})),
    ] {
        let curve = json!({"id": 0, "name": name, "target": target, "visible": true,
            "points": [{"at": 0.0, "value": 1.0}]});
        let intent = json!({"intent": "automation", "automation": curve});
        e.held()
            .edit(serde_json::from_value(intent).unwrap())
            .unwrap();
    }
    let labels = |e: &NotesEditor| -> Vec<String> {
        e.lanes().into_iter().map(|(_, label)| label).collect()
    };
    assert_eq!(labels(&e), ["velocity", "dynamics ch 2", "all"]);
    call_json(&mut e, r#"{"verb": "sync", "channel": null}"#);
    assert_eq!(e.editing().channel, None);
    // under MPE a channel is one note's
    let mut mpe = EventSequence::new(vec![SeqEvent::new(
        0.0,
        json!({"midinote": 60, "sustain": 1.0, "channel": 1}),
    )]);
    mpe.midi = Some(clausters_document::events::MidiSpec::Mpe {
        upper: false,
        members: 15,
    });
    let mut zone = editor(Arc::new(Mutex::new(mpe)));
    // what no format says is refused before it is asked
    let actions = zone.actions(false, false);
    assert!(!actions["curve_bend"].enabled && actions["note_bend"].enabled);
    assert!(
        actions["convert_midi1"].enabled,
        "nothing it cannot say yet"
    );
    let note = zone.held().events[0].id;
    let ids = vec![json!(note)];
    zone.event(&gesture("note_bend", ids), 1);
    let actions = zone.actions(false, false);
    assert!(!actions["convert_midi1"].enabled, "a note's bend");
    assert!(actions["convert_midi2"].enabled);
    let out = zone.event(&window_verb("channel_2"), 1);
    let told = serde_json::to_string(&out.answer).unwrap();
    assert!(told.contains("under MPE"), "{told}");
    assert_eq!(zone.editing().channel, None);
    assert!(!zone.actions(false, false)["channel_2"].enabled);
    let said = call_json(&mut zone, r#"{"verb": "sync", "channel": 1}"#);
    assert!(said.contains("refused"), "{said}");
}

/// **A curve added while the display panel is up gets its switch**: the
/// panel's lanes no longer being the ones it was composed for, the window is
/// drawn again, and then it has the new lane's switch.
#[test]
fn a_curve_added_with_the_display_panel_up_draws_the_window_again() {
    let sequence = shared();
    let mut e = new_json(sequence.clone(), r#"{"rate": 100.0, "version": 1}"#);
    let names: Value = serde_json::from_str(&call_json(&mut e, r#"{"verb": "dialogs"}"#)).unwrap();
    let numbered: serde_json::Map<String, Value> = names["dialogs"]
        .as_array()
        .unwrap()
        .iter()
        .enumerate()
        .map(|(i, n)| (n.as_str().unwrap().to_string(), json!(200 + i as i64)))
        .collect();
    let request = json!({"verb": "window", "widget": 40, "dialogs": numbered}).to_string();
    call_json(&mut e, &request);
    call_json(&mut e, r#"{"verb": "sync", "window": 39}"#);
    assert!(!e.panel_stale(), "hidden, nothing to compose");
    e.event(&window_verb("toggle_panel:display"), 1);
    let tree = e.window(40).to_string();
    assert!(!tree.contains("CC 1 ch 1") && !e.panel_stale());
    e.event(&gesture("curve_cc1", vec![]), 1);
    assert!(e.panel_stale(), "a lane with no switch");
    let tree = e.window(40).to_string();
    assert!(tree.contains("\"label\":\"CC 1 ch 1\""), "{tree}");
    assert!(!e.panel_stale());
}

/// **The roll's tool is the window's**: chosen by its verb (a key, the Edit
/// menu's Tool, the toolbar), in force in the window's actions and sent to
/// the roll; nothing is recorded; a script sets it by name, and a name no
/// tool has is refused.
#[test]
fn the_roll_s_tool_is_the_window_s_and_reaches_the_roll() {
    let mut e = editor(shared());
    assert_eq!(e.actions(false, false)["tool_select"].checked, Some(true));
    let out = e.event(&window_verb("tool_draw"), 1);
    assert!(out.record.is_none(), "no edit");
    let told = serde_json::to_string(&out.answer).unwrap();
    assert!(told.contains("\"tool\":\"draw\""), "{told}");
    assert_eq!(e.actions(false, false)["tool_draw"].checked, Some(true));
    assert_eq!(e.window(40)["children"][2]["children"][0]["tool"], "draw");
    call_json(&mut e, r#"{"verb": "sync", "tool": "erase"}"#);
    let said: Value = serde_json::from_str(&call_json(&mut e, r#"{"verb": "editing"}"#)).unwrap();
    assert_eq!(said["tool"], "erase");
    let refused = call_json(&mut e, r#"{"verb": "sync", "tool": "brush"}"#);
    assert!(refused.contains("refused"), "{refused}");
}

/// **The overview stands over the ruler once the window shows it**, the
/// window's own and no edit.
#[test]
fn the_overview_stands_over_the_roll_s_ruler_once_it_is_shown() {
    let mut e = new_json(shared(), r#"{"rate": 100.0, "version": 1}"#);
    let ids = |e: &mut NotesEditor| {
        let window: Value = serde_json::from_str(&call_json(
            e,
            r#"{"verb": "window", "widget": 40, "dialogs": {"ruler": 41, "overview": 50}}"#,
        ))
        .unwrap();
        let work = crate::panels::work_in(&window).unwrap()["children"].clone();
        let work = work.as_array().unwrap().iter();
        work.map(|c| c["id"].as_i64().unwrap()).collect::<Vec<_>>()
    };
    assert_eq!(ids(&mut e), [41, 40]);
    call_json(&mut e, r#"{"verb": "sync", "window": 39}"#);
    let out = e.event(&window_verb("overview"), 1);
    assert!(out.restructure && out.record.is_none(), "no edit");
    assert_eq!(ids(&mut e), [50, 41, 40]);
    assert_eq!(e.actions(false, false)["overview"].checked, Some(true));
}

/// **The roll's time ruler is the window's, over the roll**: composed where
/// the caller numbered it, on the roll's group and facing it, the roll
/// drawing no strip of its own; a ruler verb is the window's and corrects
/// both, recording nothing.
#[test]
fn the_roll_s_ruler_is_the_window_s_and_counts_in_its_unit() {
    let mut e = new_json(shared(), r#"{"rate": 100.0, "version": 1}"#);
    let window: Value = serde_json::from_str(&call_json(
        &mut e,
        r#"{"verb": "window", "widget": 40, "dialogs": {"ruler": 41}}"#,
    ))
    .unwrap();
    call_json(&mut e, r#"{"verb": "sync", "window": 39}"#);
    let children = window["children"].as_array().unwrap();
    // the ruler and the roll are the work of the window's dock, one column
    let dock = children.iter().find(|c| c["type"] == "dock").unwrap();
    let work = dock["children"][0]["children"].as_array().unwrap();
    let ids: Vec<&Value> = work.iter().map(|c| &c["id"]).collect();
    assert_eq!(ids, [41, 40], "the ruler is over the roll");
    let (ruler, roll) = (&work[0], &work[1]);
    assert_eq!(ruler["type"], "field");
    assert_eq!(ruler["axes"]["x"]["dir"], "down");
    assert_eq!(ruler["axes"]["x"]["link"], 40);
    assert_eq!(roll["axes"]["x"]["strip"], false);
    assert_eq!(roll["axes"]["x"]["link"], 40);
    assert_eq!(roll["axes"]["x"]["unit"], "beats");
    let out = e.event(&window_verb("ruler_time"), 1);
    assert!(out.record.is_none(), "the window's, no edit");
    let told = serde_json::to_string(&out.answer).unwrap();
    assert!(told.contains("\"widget\":41"), "{told}");
    assert!(told.contains("\"ruler\":\"time\""), "{told}");
    assert_eq!(e.actions(false, false)["ruler_time"].checked, Some(true));
    // how the views follow the playing cursor: the window's, on the ruler
    let out = e.event(&window_verb("follow_page"), 1);
    assert!(out.record.is_none(), "the window's, no edit");
    let told = serde_json::to_string(&out.answer).unwrap();
    assert!(told.contains("\"follow\":\"page\""), "{told}");
    assert_eq!(e.actions(false, false)["follow_page"].checked, Some(true));
    // a click on the ruler places the roll's position cursor
    let click = Event {
        addr: "/gui_event".into(),
        args: vec![json!(41), json!(3), json!(0), json!("locate"), json!(200.0)],
    };
    let out = e.event(&click, 1);
    assert_eq!(out.locate, Some(2.0), "the beat it fell on");
}

/// **A file of Open Recent is opened as the Open form's is**: the window's
/// document changes to it, by the rule every change of one follows.
#[test]
fn a_file_of_open_recent_changes_the_window_s_file() {
    let (mut e, _) = holder(shared());
    let picked = Event {
        addr: "/gui_event".into(),
        args: vec![
            json!(39),
            json!(1),
            json!(0),
            json!("menu"),
            json!("open_recent"),
            json!("/tmp/c.mid"),
        ],
    };
    let out = e.event(&picked, 1);
    assert_eq!(
        out.file,
        Some(crate::closing::FileChange::Open("/tmp/c.mid".into()))
    );
}

/// **A transposition from the roll moves the notes**: the selected ones,
/// or every one the roll takes when none is.
#[test]
fn a_transposition_from_the_roll_moves_the_notes() {
    let sequence = shared();
    let mut e = editor(sequence.clone());
    let pitch = |id: u64| sequence.lock().unwrap().get(id).unwrap().data.0["midinote"].as_f64();
    let out = e.event(&gesture("step_up", vec![json!(1)]), 1);
    assert!(out.record.is_some(), "{:?}", out.answer);
    assert_eq!((pitch(1), pitch(2)), (Some(61.0), Some(64.0)));
    let out = e.event(&gesture("octave_up", vec![]), 2);
    assert!(out.record.is_some(), "{:?}", out.answer);
    assert_eq!((pitch(1), pitch(2)), (Some(73.0), Some(76.0)));
}

/// **The files a roll reads, let go over it, are each opened in a roll of
/// its own**: the roll declares them, and a drop leaves its sequence as it
/// is.
#[test]
fn files_dropped_on_the_roll_open_in_rolls_of_their_own() {
    let mut e = editor(shared());
    let tree = e.window(40);
    let takes = &tree["children"][2]["children"][0]["takes"];
    assert_eq!(takes["kind"], "files");
    assert!(takes["filter"].as_array().unwrap().contains(&json!("mid")));
    let paths = json!(["/music/a.mid", "/music/b.mei"]).to_string();
    let out = e.event(
        &gesture("dropped", vec![json!("files"), json!(paths), json!("null")]),
        1,
    );
    assert_eq!(out.opens, ["/music/a.mid", "/music/b.mei"]);
    assert!(!out.changed, "the roll's own sequence is left as it is");
}

/// **The roll's ruler shows the sequence's markers, and a hand on them is
/// an edit of the sequence**: one put down lands on the beat the ruler's
/// sample reads as, a name given is the marker's, each act one entry of
/// the history, and the ruler is told the list it is now. A MIDI file of
/// the sequence holds them, and reads them back.
#[test]
fn the_roll_s_ruler_marks_the_sequence() {
    let mut e = new_json(shared(), r#"{"rate": 100.0, "version": 1}"#);
    call_json(
        &mut e,
        r#"{"verb": "window", "widget": 40, "dialogs": {"ruler": 41}}"#,
    );
    call_json(&mut e, r#"{"verb": "sync", "window": 39}"#);
    let marks = |values: Vec<Value>| Event {
        addr: "/gui_event".into(),
        args: [
            vec![json!(41), json!(3), json!(0), json!("markers")],
            values,
        ]
        .concat(),
    };
    let out = e.event(&marks(vec![json!(100.0), json!(""), json!("")]), 1);
    assert_eq!(
        out.record.as_ref().map(|r| r.label.as_str()),
        Some("place a marker")
    );
    let told = serde_json::to_string(&out.answer).unwrap();
    assert!(
        told.contains("\"widget\":41") && told.contains("\"markers\""),
        "{told}"
    );
    let out = e.event(&marks(vec![json!(100.0), json!("intro"), json!("")]), 2);
    assert!(out.record.is_some(), "a name is an edit of its own");
    let held = e.sequence().lock().unwrap().clone();
    assert_eq!(
        held.markers_said(),
        [clausters_document::marker::Said(
            clausters_document::Beat(1.0),
            Some("intro".into()),
            None
        )]
    );
    let file = crate::notes::file::midi_file(&held, false);
    let read = crate::notes::file::read(&file, None).unwrap().sequence;
    assert_eq!(read.markers_said(), held.markers_said());
    let out = e.event(&marks(vec![]), 3);
    assert_eq!(
        out.record.as_ref().map(|r| r.label.as_str()),
        Some("remove a marker")
    );
    assert!(e.sequence().lock().unwrap().markers.is_empty());
}

/// **A script's edit of the sequence reaches the ruler**: the host asks the
/// editor to resync the window after an edit no hand made, and the answer
/// corrects the ruler with the markers the sequence holds now.
#[test]
fn a_script_s_markers_reach_the_ruler() {
    let mut e = new_json(shared(), r#"{"rate": 100.0, "version": 1}"#);
    call_json(
        &mut e,
        r#"{"verb": "window", "widget": 40, "dialogs": {"ruler": 41}}"#,
    );
    call_json(&mut e, r#"{"verb": "sync", "window": 39}"#);
    e.sequence().lock().unwrap().markers = vec![
        clausters_document::marker::Marker::new(
            clausters_document::NodeId(1),
            clausters_document::Beat(2.0),
        )
        .named("two"),
    ];
    let told: Value = serde_json::from_str(&call_json(&mut e, r#"{"verb": "resync"}"#)).unwrap();
    let ruler = told["corrections"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["widget"] == 41)
        .expect("the ruler is corrected");
    assert_eq!(ruler["props"]["markers"][1], "two", "{ruler}");
}

/// **A refused press on the ruler's markers puts the ruler back**: the
/// marker the host drew for it is taken away by the correction the refusal
/// carries, so the ruler never shows one the sequence does not hold.
#[test]
fn a_stale_press_on_the_ruler_puts_its_markers_back() {
    let mut e = new_json(shared(), r#"{"rate": 100.0, "version": 1}"#);
    call_json(
        &mut e,
        r#"{"verb": "window", "widget": 40, "dialogs": {"ruler": 41}}"#,
    );
    call_json(&mut e, r#"{"verb": "sync", "window": 39}"#);
    let corrections = e.resync(41);
    let ruler = corrections
        .iter()
        .find(|c| c.widget == 41)
        .expect("the ruler is corrected");
    assert_eq!(ruler.props["markers"], json!([]));
}

/// **A panel stands beside the ruler and the roll both**, which are one
/// column: beside the roll alone, the ruler kept the whole width and its
/// labels stood off the notes.
#[test]
fn a_panel_stands_beside_the_ruler_and_the_roll() {
    let mut e = new_json(shared(), r#"{"rate": 100.0, "version": 1}"#);
    let request = json!({"verb": "window", "widget": 40, "dialogs":
        {"ruler": 41, "panel:events": 42, "panel:display": 43}});
    call_json(&mut e, &request.to_string());
    call_json(&mut e, r#"{"verb": "sync", "window": 39}"#);
    e.event(&window_verb("show_panel:events"), 1);
    let tree = e.window(40);
    fn dock(node: &Value) -> Option<&Value> {
        if node["type"] == "dock" {
            return Some(node);
        }
        node["children"].as_array()?.iter().find_map(dock)
    }
    let work = &dock(&tree).expect("a dock")["children"][0];
    let ids: Vec<&Value> = work["children"]
        .as_array()
        .expect("a column of the two")
        .iter()
        .map(|c| &c["id"])
        .collect();
    assert_eq!(ids, [41, 40], "one x and one width: {work}");
}

/// **The three verbs over the roll's panels**, by name: shown, hidden,
/// switched, and a name the window has not refused with the window as it
/// was.
#[test]
fn the_panel_verbs_show_hide_and_switch_each_panel_by_name() {
    let mut e = new_json(shared(), r#"{"rate": 100.0, "version": 1}"#);
    call_json(&mut e, r#"{"verb": "sync", "window": 39}"#);
    for name in ["events", "display"] {
        let shown = |e: &mut NotesEditor| {
            let read: Value = serde_json::from_str(&call_json(e, r#"{"verb": "panels"}"#)).unwrap();
            read[name].as_bool().unwrap()
        };
        assert!(!shown(&mut e), "{name} starts hidden");
        let out = e.event(&window_verb(&format!("show_panel:{name}")), 1);
        assert!(out.restructure && shown(&mut e), "{name}");
        let out = e.event(&window_verb(&format!("show_panel:{name}")), 2);
        assert!(!out.restructure && shown(&mut e), "{name}: shown already");
        e.event(&window_verb(&format!("hide_panel:{name}")), 3);
        assert!(!shown(&mut e), "{name}");
        e.event(&window_verb(&format!("toggle_panel:{name}")), 4);
        assert!(shown(&mut e), "{name}");
        e.event(&window_verb(&format!("toggle_panel:{name}")), 5);
        assert!(!shown(&mut e), "{name}");
    }
    let out = e.event(&window_verb("show_panel:mixer"), 6);
    let told = serde_json::to_string(&out.answer).unwrap();
    assert!(told.contains("no panel named mixer"), "{told}");
    assert!(!out.restructure);
}

/// **A field over the notes marked is one parameter**: the window declares it,
/// its control names it, and a drag of it is one entry, counted from the notes
/// as it found them: one the hand let go of is another's, and a change of
/// what is marked ends it.
#[test]
fn a_drag_of_a_field_of_the_notes_is_one_entry() {
    let mut editing = crate::editing::Editing::new();
    let notes = json!({"events": [
            {"at": 0.0, "data": {"midinote": 60, "sustain": 1.0, "velocity": 80}},
            {"at": 1.0, "data": {"midinote": 64, "sustain": 1.0, "velocity": 90}}]});
    let sequence: EventSequence = serde_json::from_value(notes).unwrap();
    let shared: Shared = std::sync::Arc::new(std::sync::Mutex::new(sequence));
    let mut editor = NotesEditor::new(shared.clone(), 100.0, 0);
    let numbered: serde_json::Map<String, Value> = panel::names()
        .into_iter()
        .enumerate()
        .map(|(i, name)| (name, json!(200 + i)))
        .collect();
    let request = json!({"verb": "window", "widget": 40, "dialogs": numbered}).to_string();
    call_json(&mut editor, &request);
    call_json(&mut editor, r#"{"verb": "sync", "window": 39}"#);
    editor.event(&window_verb("toggle_panel:events"), 0);
    let member = editing.join("roll", crate::editing::Member::Notes(Box::new(editor)));
    let mut seq = 1;
    let mut says = |editing: &mut crate::editing::Editing, widget: i32, args: Vec<Value>| {
        seq += 1;
        let mut all = vec![json!(widget), json!(seq), json!(editing.version())];
        all.extend(args);
        let event = Event {
            addr: "/gui_event".into(),
            args: all,
        };
        editing.event(member, &event).expect("a member")
    };
    let ids: Vec<u64> = shared.lock().unwrap().events.iter().map(|e| e.id).collect();
    let marked = |ids: &[u64]| {
        std::iter::once(json!("marked"))
            .chain(ids.iter().map(|id| json!(id)))
            .collect::<Vec<_>>()
    };
    says(&mut editing, 40, marked(&ids));
    let field = |editing: &crate::editing::Editing, name: &str| {
        let Some(crate::editing::Member::Notes(editor)) = editing.member(member) else {
            panic!("a roll");
        };
        editor.field_id(name).unwrap()
    };
    let velocities = || -> Vec<f64> {
        let held = shared.lock().unwrap();
        held.events
            .iter()
            .map(|e| e.keys()["velocity"].as_f64().unwrap())
            .collect()
    };
    let before = shared.lock().unwrap().clone();
    let velocity = field(&editing, "velocity");
    says(&mut editing, velocity, vec![json!("begin"), json!(7)]);
    for value in [10.0, 20.0, 30.0] {
        let said = says(&mut editing, velocity, vec![json!(value)]);
        let answer = format!("{:?}", said.outcome);
        assert!(!answer.contains("reason: Some"), "{answer}");
    }
    says(&mut editing, velocity, vec![json!("end"), json!(7)]);
    assert_eq!(velocities(), [110.0, 120.0], "moved together");

    // the hand still down as the notes marked are others: another's
    says(&mut editing, velocity, vec![json!("begin"), json!(7)]);
    says(&mut editing, velocity, vec![json!(20.0)]);
    says(&mut editing, 40, marked(&ids[1..]));
    says(&mut editing, velocity, vec![json!(60.0)]);
    assert_eq!(velocities(), [100.0, 60.0]);
    let undone: Vec<Vec<f64>> = (0..3)
        .map(|_| {
            editing.step(clausters_document::history::Direction::Undo);
            velocities()
        })
        .collect();
    assert_eq!(undone, [[100.0, 110.0], [110.0, 120.0], [80.0, 90.0]]);
    assert_eq!(*shared.lock().unwrap(), before, "where it began");
    assert!(editing.undo_label().is_none(), "one entry each");
}

/// **View > Markers shows the list of the ruler's markers**, which names the
/// ruler: the list's edits come from the ruler, so nothing of it is answered.
#[test]
fn the_markers_panel_lists_the_rulers() {
    let mut e = editor(shared());
    let window = r#"{"verb": "window", "widget": 40,
        "dialogs": {"ruler": 41, "markers_list": 42}}"#;
    assert!(!call_json(&mut e, window).contains(r#""shows":"markers""#));
    let out = e.event(&window_verb("toggle_panel:markers"), 1);
    assert!(out.restructure && out.record.is_none());
    let drawn = call_json(&mut e, window);
    let list = r#""id":42,"ruler":41,"shows":"markers","type":"table""#;
    assert!(drawn.contains(list), "{drawn}");
}

/// **The roll's tempo and meters are written where the cursor stands**, by a
/// verb or its panel, and the ruler is told; a page's meters are the page's.
#[test]
fn the_tempo_panel_writes_the_sequences_maps() {
    let shared = shared();
    let mut e = editor(shared.clone());
    let window = r#"{"verb": "window", "widget": 40, "dialogs": {"ruler": 41,
        "tempo_list": 42, "tempo_list:bpm": 43, "tempo_list:tempo": 44}}"#;
    call_json(&mut e, window);
    e.stand(9.0);
    let out = e.event(&window_verb("set_meter"), 1);
    assert!(out.record.is_some());
    let mut args = window_verb("set_meter");
    args.args.push(json!({"beats": 3, "unit": 4, "beat": 9.0}));
    let out = e.event(&args, 2);
    let told = format!("{:?}", out.answer);
    assert!(told.contains("bars"), "{told}");
    let bars = clausters_editing::notes::bars(&shared.lock().unwrap());
    assert_eq!(bars, [0.0, 4.0, 1.0, 8.0, 3.0, 3.0]);

    e.event(&window_verb("toggle_panel:tempo"), 3);
    assert!(call_json(&mut e, window).contains(r#""Tempo and meter""#));
    let said = |widget: i32, tag: &str| Event {
        addr: "/gui_event".into(),
        args: vec![json!(widget), json!(1), json!(0), json!(tag)],
    };
    e.event(&said(44, "click"), 3);
    let first = e.event(&said(43, "90"), 4);
    let told = format!("{:?}", first.answer);
    assert!(told.contains("90 BPM"), "the panel is told: {told}");
    assert!(first.record.is_some() && !first.continuing);
    assert!(e.event(&said(43, "96"), 5).continuing, "one run");
    let map = shared.lock().unwrap().tempo_map.clone().unwrap();
    assert_eq!((map.tempo_at(0.0), map.tempo_at(9.0)), (1.0, 1.6));

    shared.lock().unwrap().page = true;
    let refused = e.event(&args, 6);
    assert!(refused.record.is_none());
    assert!(format!("{:?}", refused.answer).contains("page"));
}

/// **A meter written with the cursor on a bar is of that bar**, at a tempo
/// whose bars fall between samples, and it is the change chosen after.
#[test]
fn a_meter_lands_on_the_bar_of_the_cursor() {
    for bar in 2..10 {
        let shared = shared();
        shared.lock().unwrap().tempo_map =
            Some(clausters_core::timing::tempomap::TempoMap::new(92.0 / 60.0));
        let mut e = new_json(shared.clone(), r#"{"rate": 48000.0, "version": 1}"#);
        let window = r#"{"verb": "window", "widget": 40, "dialogs": {"ruler": 41,
            "tempo_list": 42, "tempo_list:meter": 43, "tempo_list:beats": 44}}"#;
        call_json(&mut e, window);
        e.event(&window_verb("toggle_panel:tempo"), 1);
        let beat = f64::from(bar - 1) * 4.0;
        let units = Axis::of(&shared.lock().unwrap(), 48_000.0).units(beat);
        let located = e.event(&gesture("locate", vec![json!(units.round())]), 2);
        assert_eq!(located.locate, Some(beat));
        e.stand(beat);
        let said = |widget: i32, tag: &str| Event {
            addr: "/gui_event".into(),
            args: vec![json!(widget), json!(1), json!(0), json!(tag)],
        };
        e.event(&said(43, "click"), 3);
        e.event(&said(44, "3"), 4);
        let bars = clausters_editing::notes::bars(&shared.lock().unwrap());
        assert_eq!(bars, [0.0, 4.0, 1.0, beat, 3.0, f64::from(bar)]);
    }
}

/// **Each tempo typed is an entry of its own**, and a tempo changed tells the
/// window where the cursor's beat is now.
#[test]
fn a_tempo_typed_is_an_entry_and_the_cursor_keeps_its_beat() {
    let shared = shared();
    let mut e = editor(shared.clone());
    e.share_parameters(crate::parameters::Ids::default(), 1);
    let window = r#"{"verb": "window", "widget": 40, "dialogs": {"ruler": 41,
        "tempo_list": 42, "tempo_list:bpm": 43}}"#;
    call_json(&mut e, window);
    e.stand(8.0);
    e.event(&window_verb("toggle_panel:tempo"), 1);
    let name = crate::tempo_panel::parameter(40, "tempo_list:bpm");
    let id = e.parameter_ids.id(1, &name).unwrap();
    let drawn = call_json(&mut e, window);
    assert!(drawn.contains(&format!(r#""param":{id}"#)), "{drawn}");
    let says = |e: &mut NotesEditor, args: Vec<Value>| {
        let mut all = vec![json!(id), json!(1), json!(0)];
        all.extend(args);
        let event = Event {
            addr: "/gui_event".into(),
            args: all,
        };
        e.event(&event, 2)
    };
    for bpm in [120.0, 240.0] {
        says(&mut e, vec![json!("begin"), json!(7)]);
        let out = says(&mut e, vec![json!(bpm)]);
        assert!(
            out.record.is_some() && !out.continuing,
            "{bpm}: {:?}",
            out.answer
        );
        let told = format!("{:?}", out.answer);
        let cursor = format!(r#""cursor": Number({:.1})"#, 8.0 * 60.0 / bpm * 100.0);
        assert!(told.contains(&cursor), "{cursor}: {told}");
        says(&mut e, vec![json!("end"), json!(7)]);
    }
}

/// **A copy and a cut put the notes on the clipboard whole, and a paste writes
/// them there** and selects them, each one entry.
#[test]
fn notes_travel_by_the_clipboard_whole() {
    let sequence = shared();
    let mut e = editor(sequence.clone());
    let before = sequence.lock().unwrap().clone();
    let out = e.event(&gesture("copy", vec![json!(1)]), 1);
    assert!(out.record.is_none() && !out.changed);
    let copied = out.clipboard.expect("a copy");
    let out = e.event(&gesture("cut", vec![json!(1)]), 1);
    assert_eq!(out.clipboard.as_deref(), Some(copied.as_str()));
    assert_eq!(out.record.expect("an entry").label, "cut");
    assert!(sequence.lock().unwrap().get(1).is_none());

    let out = e.event(&gesture("paste", vec![json!(0.0), json!(copied)]), 2);
    assert_eq!(out.record.expect("an entry").label, "paste");
    let now = sequence.lock().unwrap().clone();
    let new: Vec<_> = (now.events.iter())
        .filter(|event| before.get(event.id).is_none())
        .collect();
    assert_eq!(new.len(), 1);
    assert_eq!(new[0].data, before.get(1).unwrap().data);
    assert_eq!(e.marked, [new[0].id], "what was pasted is selected");
    let out = e.event(&gesture("copy", vec![]), 3);
    assert!(out.clipboard.is_none());
}
