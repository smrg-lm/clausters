use super::*;
use crate::notes_playback::{PlacedCurve, data};
use clausters_core::events::event_lane::EventLaneDestination;

const RATE: f64 = 100.0;

fn note(start: f64, end: f64, keys: Value) -> Placed {
    Placed {
        start,
        end,
        keys: serde_json::from_value(keys).unwrap(),
        id: String::new(),
        scope: String::new(),
        curves: Vec::new(),
    }
}

/// A pedal over channel 0, each point held to the next.
fn pedal(points: &[(f64, f64)]) -> PlacedCurve {
    shaped(points, json!({"shape": SHAPE_HOLD}))
}

fn shaped(points: &[(f64, f64)], data: Value) -> PlacedCurve {
    PlacedCurve {
        id: "1".into(),
        scope: String::new(),
        target: json!({"cc": 64, "channel": 0}),
        points: points
            .iter()
            .map(|(at, value)| Point {
                at: Second(*at),
                value: *value,
                data: Opaque(data.clone()),
            })
            .collect(),
    }
}

/// **A note let go under the pedal ends with it**, one let go with it up
/// where it says, and one that ends as the pedal is pressed is not held.
#[test]
fn a_note_under_the_pedal_ends_with_it() {
    let placement = Placement {
        events: vec![
            note(0.0, 0.5, json!({"midinote": 60})),
            note(1.0, 1.5, json!({"midinote": 62})),
            note(2.0, 4.5, json!({"midinote": 64})),
            note(1.0, 1.5, json!({"midinote": 65, "channel": 1})),
        ],
        curves: vec![pedal(&[(0.0, 0.0), (0.5, 127.0), (4.0, 0.0)])],
    };
    assert_eq!(ends(&placement), [0.5, 4.0, 4.5, 1.5]);
    // and the lane is told so
    let lane = data(&placement, RATE, &[], &|_| None);
    assert_eq!(lane.notes[1].end, 400);
    assert!(lane.messages.is_empty(), "a synth is told no controller");
}

/// **A pedal changed on a beat lets go of what it held** and holds what is
/// played after, and a key struck again ends its last note.
#[test]
fn a_change_of_pedal_and_a_key_struck_again_end_a_note() {
    let placement = Placement {
        events: vec![
            note(0.0, 0.5, json!({"midinote": 60})),
            note(1.0, 2.0, json!({"midinote": 67})),
            note(2.0, 2.5, json!({"midinote": 60})),
            note(3.0, 3.5, json!({"midinote": 60})),
        ],
        curves: vec![pedal(&[(0.0, 127.0), (2.0, 0.0), (2.0, 127.0), (5.0, 0.0)])],
    };
    assert_eq!(ends(&placement), [2.0, 2.0, 3.0, 5.0]);
}

/// **A pedal never let go holds to the last thing there is**, and one drawn
/// as a ramp is down from its middle.
#[test]
fn a_pedal_left_down_and_a_drawn_one() {
    let mut placement = Placement {
        events: vec![
            note(0.0, 0.5, json!({"midinote": 60})),
            note(1.0, 3.0, json!({"midinote": 62})),
        ],
        curves: vec![pedal(&[(0.0, 127.0)])],
    };
    assert_eq!(ends(&placement), [3.0, 3.0]);
    placement.curves = vec![shaped(&[(0.0, 128.0), (2.0, 0.0)], json!({}))];
    assert!((ends(&placement)[0] - 1.0).abs() < 1e-3);
}

/// **A node is told the pedal and holds its own notes**: they keep their
/// ends, and the controller is said where it moves, a press a sample late,
/// and as each note starts.
#[test]
fn a_node_is_told_the_controller() {
    let on = json!({"node": 7});
    let placement = Placement {
        events: vec![
            note(0.0, 1.0, json!({"midinote": 60, "instrument": on})),
            note(2.0, 2.5, json!({"midinote": 62, "instrument": on})),
        ],
        curves: vec![pedal(&[(0.0, 0.0), (1.0, 127.0), (3.0, 0.0)])],
    };
    let lane = data(&placement, RATE, &[], &|_| None);
    assert!(
        lane.notes
            .iter()
            .all(|n| n.destination == EventLaneDestination::Node(7))
    );
    assert_eq!((lane.notes[0].end, lane.notes[1].end), (100, 250));
    let said: Vec<(u64, f64)> = lane
        .messages
        .iter()
        .map(|m| {
            assert_eq!((m.addr.as_str(), &m.args[0]), ("/node_event", &Arg::Int(7)));
            let Arg::Str(event) = &m.args[1] else {
                panic!("an event");
            };
            let event: Value = serde_json::from_str(event).unwrap();
            assert_eq!(event["controller"], json!(64));
            (m.position, event["value"].as_f64().unwrap())
        })
        .collect();
    assert_eq!(said, [(0, 0.0), (101, 1.0), (200, 1.0), (300, 0.0)]);
}

/// **A window onto a pedal has it up outside**: down from where the window
/// begins when it was down there, and let go where the window ends.
#[test]
fn a_window_lets_the_pedal_go() {
    let whole = pedal(&[(0.0, 127.0), (2.0, 0.0), (6.0, 127.0), (9.0, 0.0)]);
    let seen: Vec<(f64, f64)> = windowed(&whole.points, 1.0, 7.0)
        .iter()
        .map(|p| (p.at.get(), p.value))
        .collect();
    assert_eq!(
        seen,
        [
            (1.0, 0.0),
            (1.0, 127.0),
            (2.0, 0.0),
            (6.0, 127.0),
            (7.0, 0.0)
        ]
    );
}
