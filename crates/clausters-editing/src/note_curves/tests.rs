use clausters_core::wire::ids::{IdShare, IdSpaces, ServerShape};
use serde_json::{Map, json};

use super::*;
use crate::apply::{Applier, Endpoint};
use crate::notes_playback::Placed;

const RATE: f64 = 1000.0;

fn ids() -> IdSpaces {
    IdSpaces::new(
        ServerShape {
            max_nodes: 1024,
            audio_buses: 1024,
            outputs: 2,
            inputs: 0,
            control_buses: 16384,
            buffers: 1024,
            transports: 8,
            event_buses: 64,
        },
        IdShare::WHOLE,
    )
}

fn point(at: f64, value: f64) -> Point<Second> {
    Point {
        at: Second(at),
        value,
        data: clausters_document::Opaque::none(),
    }
}

fn keys(value: Value) -> Map<String, Value> {
    serde_json::from_value(value).unwrap()
}

fn note(id: &str, start: f64, channel: i64, curves: Vec<PlacedCurve>) -> Placed {
    Placed {
        start,
        end: start + 1.0,
        keys: keys(json!({"midinote": 60, "sustain": 1.0, "channel": channel})),
        id: id.into(),
        scope: String::new(),
        curves,
    }
}

fn curve(target: Value, points: Vec<Point<Second>>) -> PlacedCurve {
    PlacedCurve {
        id: String::new(),
        scope: String::new(),
        target,
        points,
    }
}

/// Three notes -- one with a pressure of its own and one plain on channel 0,
/// one on channel 1 -- and two curves of the sequence on channel 0: a cutoff
/// and a bend.
fn placement() -> Placement {
    Placement {
        events: vec![
            note(
                "1",
                0.0,
                0,
                vec![curve(
                    json!({"pressure": true}),
                    vec![point(0.0, 0.0), point(1.5, 1.0)],
                )],
            ),
            note("2", 2.0, 0, Vec::new()),
            note("3", 2.0, 1, Vec::new()),
            Placed {
                start: 1.0,
                end: 1.0,
                keys: keys(json!({"type": "osc", "addr": "/cue"})),
                id: "4".into(),
                scope: String::new(),
                curves: Vec::new(),
            },
        ],
        curves: vec![
            curve(
                json!({"control": "cutoff", "cc": 74, "channel": 0}),
                vec![point(0.0, 200.0), point(3.0, 2000.0)],
            ),
            curve(
                json!({"bend": true, "channel": 0}),
                vec![point(1.0, 0.0), point(2.0, 2.0)],
            ),
        ],
    }
}

/// **The control a curve drives**: a named control wins, a bend is the
/// pitch, pressure and timbre are theirs, and a bare CC drives nothing.
#[test]
fn a_curve_drives_the_control_its_target_names() {
    assert_eq!(
        curve_control(&json!({"cc": 74, "control": "cutoff"})),
        Some("cutoff".into())
    );
    assert_eq!(curve_control(&json!({"bend": true})), Some(BEND.into()));
    assert_eq!(
        curve_control(&json!({"timbre": true})),
        Some("slide".into())
    );
    assert_eq!(
        curve_control(&json!({"pressure": true})),
        Some("press".into())
    );
    assert_eq!(curve_control(&json!({"cc": 74})), None);
}

/// **A note plays in its channel's graph when a curve reaches it**, its own
/// or the channel's, as a slot of its shape; a note on a channel no curve is
/// on stays a plain synth, and so does everything that is not a note.
#[test]
fn a_note_a_curve_reaches_is_a_slot_of_its_channel() {
    let plan = plan(&placement(), RATE);
    assert_eq!(plan.channels.len(), 1, "channel 1 has no curve");
    let channel = &plan.channels[0];
    assert_eq!(channel.key, "#0");
    let controls: Vec<&str> = channel.curves.iter().map(|(c, _)| c.as_str()).collect();
    assert_eq!(controls, [BEND, "cutoff"]);
    assert_eq!(
        channel.notes.len(),
        2,
        "one shape with a pressure, one without"
    );

    let first = plan.notes[0].as_ref().unwrap();
    let second = plan.notes[1].as_ref().unwrap();
    assert_ne!(first.slot, second.slot);
    assert!(plan.notes[2].is_none(), "channel 1");
    assert!(plan.notes[3].is_none(), "a marker");

    // The pressure runs from the note's start past its release to its last
    // point, at 1.5 s: 1500 frames, a sample every 64.
    let (control, table) = &first.curves[0];
    assert_eq!(control, "press");
    assert_eq!(table.at, 0.0);
    assert_eq!(
        table.table.len(),
        (1500.0f64 / CURVE_STEP).ceil() as usize + 1
    );
    assert_eq!(*table.table.last().unwrap(), 1.0);

    // The channel's bend runs from its first point to its last, on the axis.
    let (_, bend) = &channel.curves[0];
    assert_eq!(bend.at, 1000.0);
    assert_eq!(*bend.table.last().unwrap(), 2.0);
}

/// **A sequence curve reaches the notes of its own scope**: two boxes over
/// one sequence are two scopes, and a curve of one is not the other's.
#[test]
fn a_sequence_curve_reaches_the_notes_of_its_scope_alone() {
    let mut placement = placement();
    for event in &mut placement.events {
        event.scope = "a".into();
        event.curves.clear();
    }
    for curve in &mut placement.curves {
        curve.scope = "b".into();
    }
    assert!(plan(&placement, RATE).channels.is_empty());
}

/// **What is made follows the plan**: the defs once, an instance per
/// channel, a buffer per table and the channel's readers' ports; the same
/// plan again makes nothing, and a moved curve is a new table whose old one
/// is given back on the next plan.
#[test]
fn the_ops_make_what_the_plan_says_and_no_more() {
    let mut curves = NoteCurves::new("t");
    let first = curves.ops(&plan(&placement(), RATE), "parent", true);
    let defs = first
        .iter()
        .filter(|op| matches!(op, Op::Def { .. }))
        .count();
    assert_eq!(
        defs, 7,
        "the two readers, the hold, the pitch, two notes and the channel"
    );
    assert!(
        first.iter().any(
            |op| matches!(op, Op::Def { spec, .. } if spec["name"] == event_graph::curve_name())
        )
    );
    assert!(first.iter().any(|op| matches!(op, Op::Barrier)));
    assert_eq!(
        first
            .iter()
            .filter(|op| matches!(op, Op::Graph { .. }))
            .count(),
        1
    );
    assert_eq!(
        first
            .iter()
            .filter(|op| matches!(op, Op::Buffer { .. }))
            .count(),
        3,
        "two channel curves and a pressure"
    );
    assert!(
        curves
            .ops(&plan(&placement(), RATE), "parent", true)
            .is_empty()
    );

    let mut moved = placement();
    moved.curves[0].points[1].value = 1000.0;
    let second = curves.ops(&plan(&moved, RATE), "parent", false);
    assert!(matches!(&second[..], [Op::Buffer { .. }, Op::Set { .. }]));
    let third = curves.ops(&plan(&moved, RATE), "parent", false);
    assert!(
        matches!(&third[..], [Op::FreeBuffer { .. }]),
        "given back a plan later"
    );
}

/// **A slot note names its instance, its slot and its readers' ports**, once
/// the ops are applied; a teardown frees the instance and every buffer.
#[test]
fn a_slot_note_carries_its_readers_ports() {
    let mut curves = NoteCurves::new("t");
    let mut applier = Applier::new(Endpoint::default());
    let mut ids = ids();
    let plan = plan(&placement(), RATE);
    let mut ops = vec![Op::Follow {
        handle: "parent".into(),
        transport: 3,
    }];
    ops.extend(curves.ops(&plan, "parent", true));
    applier.apply(ops, &mut ids).unwrap();
    let slots = curves.slots(&plan, &applier);
    let first = slots[0].as_ref().unwrap();
    assert_eq!(Some(first.graph), applier.node("t/channel/#0/0"));
    assert_eq!(first.slot, plan.notes[0].as_ref().unwrap().slot);
    let names: Vec<&str> = first.ports.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(names, ["press/buf", "press/step"]);
    assert!(slots[1].as_ref().unwrap().ports.is_empty());
    assert!(slots[2].is_none());

    let down = curves.teardown();
    assert!(matches!(down[0], Op::Free { .. }));
    assert_eq!(
        down.iter()
            .filter(|op| matches!(op, Op::FreeBuffer { .. }))
            .count(),
        3
    );
}

/// **A note's old table outlives the edit until the next pass**: a note
/// sounding from before the edit reads it until it ends, and a buffer number
/// handed out again at once would give it another curve.
#[test]
fn a_notes_old_table_is_given_back_on_the_next_pass() {
    let mut curves = NoteCurves::new("t");
    curves.ops(&plan(&placement(), RATE), "parent", true);
    let mut moved = placement();
    moved.events[0].curves[0].points[1].value = 0.5;
    let edit = curves.ops(&plan(&moved, RATE), "parent", false);
    assert!(
        matches!(&edit[..], [Op::Buffer { .. }]),
        "the new table only"
    );
    assert!(curves.ops(&plan(&moved, RATE), "parent", false).is_empty());
    let pass = curves.ops(&plan(&moved, RATE), "parent", true);
    assert!(
        matches!(&pass[..], [Op::FreeBuffer { .. }]),
        "given back on a pass"
    );
}

/// **A curve added while the notes sound does not cut them**: the channel's
/// graph changes, so its new instance is made beside the old one, which keeps
/// the notes it is sounding and the tables they read -- a channel curve's moved table
/// waits with them -- and both are given back on the next pass.
#[test]
fn a_channel_made_again_keeps_its_old_instance_until_the_next_pass() {
    let mut curves = NoteCurves::new("t");
    curves.ops(&plan(&placement(), RATE), "parent", true);
    let mut grown = placement();
    grown.curves[0].points[1].value = 1000.0;
    grown.curves.push(curve(
        json!({"timbre": true, "channel": 0}),
        vec![point(0.0, 0.0), point(1.0, 1.0)],
    ));
    let edit = curves.ops(&plan(&grown, RATE), "parent", false);
    assert!(
        !edit.iter().any(|op| matches!(op, Op::Free { .. })),
        "the old instance is not freed"
    );
    assert!(
        edit.iter()
            .any(|op| matches!(op, Op::Graph { handle, .. } if handle == "t/channel/#0/1"))
    );
    let next = curves.ops(&plan(&grown, RATE), "parent", false);
    assert!(
        next.is_empty(),
        "the cutoff's old table waits with the instance that reads it"
    );
    let pass = curves.ops(&plan(&grown, RATE), "parent", true);
    let [
        Op::Free { handle, .. },
        Op::FreeBuffer { .. },
        Op::FreeDef { names },
    ] = &pass[..]
    else {
        panic!("{pass:?}");
    };
    assert_eq!(handle, "t/channel/#0/0");
    // **And the graph only the old instance played goes with it**: the
    // channel's old graph, never the one the plan names now.
    let now = plan(&grown, RATE).channels[0].graph["name"].clone();
    assert!(!names.is_empty() && names.iter().all(|n| json!(n) != now));
    assert!(
        names.iter().all(|n| n.starts_with("tmp_ev.")),
        "a generated graph, which the server never persists"
    );
}

/// **A plan is named for the lane it plays from**, so two playbacks on one
/// server never share a graph one of them may give back.
#[test]
fn a_scoped_plan_names_its_graphs_for_its_lane() {
    let scoped = plan(&placement(), RATE).scoped(1042);
    let channel = &scoped.channels[0];
    let graph = channel.graph["name"].as_str().unwrap();
    assert!(graph.starts_with("tmp_ev.1042.channel."), "{graph}");
    let note = channel.notes[0]["name"].as_str().unwrap();
    assert!(note.starts_with("tmp_ev.1042.note."), "{note}");
    assert!(
        channel.graph["members"]
            .as_array()
            .unwrap()
            .iter()
            .any(|m| m["def"] == note),
        "the channel's slot plays the renamed note"
    );
    assert!(
        channel.graph["members"]
            .as_array()
            .unwrap()
            .iter()
            .any(|m| m["def"] == clausters_core::events::event_graph::curve_name()),
        "a channel curve's reader plays the shared reader, which is sent unscoped"
    );
}

/// **A playback that goes away gives its graphs back**, and not the four
/// readers every playback shares.
#[test]
fn a_teardown_gives_back_the_graphs_it_sent() {
    let mut curves = NoteCurves::new("t");
    curves.ops(&plan(&placement(), RATE), "parent", true);
    let down = curves.teardown();
    let names: Vec<&String> = down
        .iter()
        .filter_map(|op| match op {
            Op::FreeDef { names } => Some(names),
            _ => None,
        })
        .flatten()
        .collect();
    let planned = plan(&placement(), RATE);
    let mut sent: Vec<String> = planned.channels[0]
        .notes
        .iter()
        .chain([&planned.channels[0].graph])
        .map(|g| g["name"].as_str().unwrap().to_string())
        .collect();
    sent.sort();
    let mut freed: Vec<String> = names.into_iter().cloned().collect();
    freed.sort();
    assert_eq!(freed, sent, "the channel's graph and its notes'");
}

/// **A channel no curve reaches any more outlives its curves too**: its notes
/// play as plain synths from then on, and the ones it was sounding finish in
/// it until the next pass.
#[test]
fn a_channel_whose_curves_go_finishes_its_notes() {
    let mut curves = NoteCurves::new("t");
    curves.ops(&plan(&placement(), RATE), "parent", true);
    let mut bare = placement();
    bare.curves.clear();
    bare.events[0].curves.clear();
    let edit = curves.ops(&plan(&bare, RATE), "parent", false);
    assert!(edit.is_empty(), "nothing freed under the notes");
    let pass = curves.ops(&plan(&bare, RATE), "parent", true);
    assert!(matches!(&pass[0], Op::Free { handle, .. } if handle == "t/channel/#0/0"));
    assert_eq!(
        pass.iter()
            .filter(|op| matches!(op, Op::FreeBuffer { .. }))
            .count(),
        3
    );
}

/// **Curves that go and come back during a pass are made again under names of
/// their own**: the instance they left is still sounding its notes, so nothing
/// made beside it takes its name, or a table's. The next pass frees what was
/// left and not what plays now.
#[test]
fn a_channel_whose_curves_come_back_is_made_beside_what_it_left() {
    let mut curves = NoteCurves::new("t");
    let made = |ops: &[Op]| -> BTreeSet<Handle> {
        ops.iter()
            .filter_map(|op| match op {
                Op::Graph { handle, .. } | Op::Buffer { handle, .. } => Some(handle.clone()),
                _ => None,
            })
            .collect()
    };
    let first = made(&curves.ops(&plan(&placement(), RATE), "parent", true));
    let mut bare = placement();
    bare.curves.clear();
    bare.events[0].curves.clear();
    curves.ops(&plan(&bare, RATE), "parent", false);
    let again = made(&curves.ops(&plan(&placement(), RATE), "parent", false));
    assert_eq!(again.len(), first.len());
    assert!(first.is_disjoint(&again), "{first:?} {again:?}");
    let pass = curves.ops(&plan(&placement(), RATE), "parent", true);
    let freed: BTreeSet<Handle> = pass
        .iter()
        .filter_map(|op| match op {
            Op::Free { handle, .. } | Op::FreeBuffer { handle } => Some(handle.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(freed, first);
}
