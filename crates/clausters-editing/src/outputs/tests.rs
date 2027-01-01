use super::*;
use crate::notes_playback::{PlacedCurve, data};
use clausters_document::{Point, Second};

const RATE: f64 = 1000.0;

fn event(start: f64, keys: Value) -> Placed {
    Placed {
        start,
        end: start + 0.5,
        keys: keys.as_object().unwrap().clone(),
        id: String::new(),
        scope: "7".into(),
        curves: Vec::new(),
    }
}

fn curve(target: Value, points: &[(f64, f64)]) -> PlacedCurve {
    PlacedCurve {
        id: String::new(),
        scope: "7".into(),
        target,
        points: (points.iter())
            .map(|(at, value)| Point {
                at: Second(*at),
                value: *value,
                data: clausters_document::Opaque(json!({"shape": 8})),
            })
            .collect(),
    }
}

/// `event`, on node 40 as port `Out`'s.
fn on_node(mut event: Placed) -> Placed {
    send_to(&mut event.keys, "Out");
    if output_of(&event).is_some() {
        event.keys["instrument"]["node"] = json!(40);
    }
    event
}

/// What the output's node is told, as `(sample, event)`.
fn said(placement: &Placement) -> Vec<(u64, Value)> {
    let mut out: Vec<(u64, Value)> = Vec::new();
    for message in data(placement, RATE, &[], &|_| None).messages {
        let [Arg::Int(40), Arg::Str(events)] = &message.args[..] else {
            panic!("{message:?}");
        };
        let events: Value = serde_json::from_str(events).unwrap();
        let events = match events {
            Value::Array(events) => events,
            one => vec![one],
        };
        out.extend(events.into_iter().map(|e| (message.position, e)));
    }
    out.sort_by_key(|(at, _)| *at);
    out
}

/// **What goes out of a port is what names no instrument, and MIDI**: a note
/// that names its own keeps it, and a command is nobody's to send.
#[test]
fn a_note_with_an_instrument_of_its_own_keeps_it() {
    let goes = |keys: Value| output_of(&on_node(event(0.0, keys))).map(str::to_string);
    assert_eq!(goes(json!({"midinote": 60})).as_deref(), Some("Out"));
    let default = json!({"midinote": 60, "instrument": "default"});
    assert_eq!(goes(default).as_deref(), Some("Out"));
    assert_eq!(goes(json!({"midinote": 60, "instrument": "bell"})), None);
    let program = json!({"type": "midi", "midicmd": "program", "program": 5});
    assert_eq!(goes(program).as_deref(), Some("Out"));
    assert_eq!(goes(json!({"type": "osc", "addr": "/x"})), None);
}

/// **A port is one node, and there while something goes out of it**; a medium
/// with no outputs makes none, and what names one is left out.
#[test]
fn a_port_is_one_node_while_it_is_used() {
    #[derive(Debug)]
    struct Ports;
    impl Medium for Ports {
        fn apply(
            &mut self,
            _: Vec<Op>,
            _: &mut clausters_core::wire::ids::IdSpaces,
        ) -> Result<Vec<crate::apply::Step>, clausters_core::wire::ids::IdError> {
            Ok(Vec::new())
        }
        fn bus(&self, _: &str) -> Option<(i32, usize)> {
            None
        }
        fn node(&self, handle: &str) -> Option<i32> {
            (handle == super::handle("Out")).then_some(40)
        }
        fn buffer(&self, _: &str) -> Option<i32> {
            None
        }
        fn node_count(&self) -> usize {
            0
        }
        fn midi_outputs(&self) -> bool {
            true
        }
    }
    let mut placement = Placement::default();
    for at in [0.0, 1.0] {
        let mut note = event(at, json!({"midinote": 60, "cutoff": 900}));
        send_to(&mut note.keys, "Out");
        placement.events.push(note);
    }
    let mut outputs = Outputs::default();
    let made = outputs.ops(&Ports, &placement, "notes");
    assert!(
        matches!(&made[..], [Op::Synth { def, target, .. }] if def == "midi_out:Out" && target == "notes"),
        "{made:?}"
    );
    assert!(outputs.ops(&Ports, &placement, "notes").is_empty());
    let played = routed(&Ports, placement.clone());
    let note = render::node_note_of(&played.events[1].keys).unwrap();
    assert_eq!(note.node, 40);
    assert!(note.controls.is_empty(), "a port has no controls");
    let gone = outputs.ops(&Ports, &Placement::default(), "notes");
    assert!(matches!(&gone[..], [Op::Free { .. }]));
    // a server's or a render's
    let server = crate::apply::Applier::new(crate::apply::Endpoint::default());
    assert!(outputs.ops(&server, &placement, "notes").is_empty());
    assert!(routed(&server, placement).events.is_empty());
}

/// **A channel's curves go out as the messages a file has**: where they move,
/// and again as they stand where a note starts, since a pass begins anywhere.
/// Another channel's and another box's are not its.
#[test]
fn a_channels_curves_are_said_where_they_move_and_where_a_note_starts() {
    let note = |at| on_node(event(at, json!({"midinote": 60, "channel": 2})));
    let placement = Placement {
        events: vec![note(0.0), note(2.0)],
        curves: vec![
            curve(json!({"cc": 7, "channel": 2}), &[(0.0, 127.0), (1.0, 0.0)]),
            curve(json!({"cc": 10, "channel": 3}), &[(0.0, 64.0)]),
            PlacedCurve {
                scope: "8".into(),
                ..curve(json!({"cc": 11}), &[(0.0, 64.0)])
            },
        ],
    };
    let volume =
        |value: f64| json!({"kind": "controller", "channel": 2, "controller": 7, "value": value});
    assert_eq!(
        said(&placement),
        [(0, volume(1.0)), (1000, volume(0.0)), (2000, volume(0.0))]
    );
}

/// **A bend that goes farther than two semitones says its range first**, and a
/// MIDI message and a note's own pressure go out as they are.
#[test]
fn a_wide_bend_says_its_range_and_a_message_is_itself() {
    let mut pressed = event(0.0, json!({"midinote": 64}));
    pressed.scope = "8".into();
    pressed.curves = vec![curve(
        json!({"pressure": true}),
        &[(0.25, 1.0), (0.75, 0.0)],
    )];
    let program = json!({"type": "midi", "midicmd": "program", "program": 5});
    let placement = Placement {
        events: [
            event(0.0, json!({"midinote": 60})),
            pressed,
            event(1.0, program),
        ]
        .map(on_node)
        .to_vec(),
        curves: vec![curve(json!({"bend": true}), &[(0.1, 12.0)])],
    };
    let said = said(&placement);
    let controller = |cc: u8, v: u8| json!({"kind": "controller", "channel": 0, "controller": cc, "value": f64::from(v) / 127.0});
    assert_eq!(said[0], (100, controller(101, 0)));
    assert_eq!(said[2], (100, controller(6, 12)));
    assert_eq!(
        said[4],
        (100, json!({"kind": "bend", "channel": 0, "value": 1.0}))
    );
    assert_eq!(
        said[5],
        (
            250,
            json!({"kind": "expression", "expression": "pressure", "channel": 0,
            "key": 64, "value": 1.0})
        ),
        "the one inside the note"
    );
    assert_eq!(
        said[6],
        (1000, json!({"kind": "program", "channel": 0, "program": 5}))
    );
    assert_eq!(said.len(), 7);
}
