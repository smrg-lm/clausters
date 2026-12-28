//! The multitrack editor's turns, checked message by message.

use super::*;
use clausters_document::multitrack::Window;
use clausters_document::multitrack::{Content, Region, Track};
use clausters_document::{Lifetime, NodeId, Second, SourceRef};

const SR: f64 = 48_000.0;

fn region(id: u64, at: f64) -> Region {
    let mut region = Region::new(
        NodeId(id),
        Second(at),
        Second(2.0),
        Content::Unknown(Value::Null),
    );
    region.content = Content::window(Window {
        source: SourceRef {
            source: SourceId(1),
            lifetime: Lifetime::Session,
            generation: 0,
            range: None,
        },
        start: 0.0,
        duration: 2.0,
    });
    region
}

/// **A window asks whether there is unsaved work at every event**, and
/// the multitrack is built to compare only when something it reads moved.
#[test]
fn an_unsaved_reading_is_read_again_only_when_what_it_reads_moved() {
    let mut editor = editor();
    editor.set_checkpoint(Some(editor.document_snapshot()));
    assert!(!editor.unsaved_at(1));
    // a change that moves no counter is not seen until one moves
    editor.multitrack().channels = 6;
    assert!(!editor.unsaved_at(1), "the same reading at the same key");
    assert!(editor.unsaved_at(2), "the context moved: read again");
    editor.set_checkpoint(Some(editor.document_snapshot()));
    assert!(!editor.unsaved_at(2), "a new checkpoint is read again");
}

/// **The multitrack's file keeps how its window was left**: what the host
/// tells of the widgets that keep with the document is written in the
/// file's view, is no edit (nothing unsaved), and a file opened hands it
/// back to the window it is drawn in.
#[test]
fn the_file_keeps_how_its_window_was_left() {
    let mut left = editor();
    left.set_checkpoint(Some(left.document_snapshot()));
    let state = json!({"tracks": {"view_start": 4800.0, "view_len": 9600.0}});
    let Value::Object(state) = state else {
        unreachable!()
    };
    Converse::kept(&mut left, state.clone());
    let written = left.document_snapshot();
    assert_eq!(written.views[0].kept, state);
    assert!(!left.unsaved_contents(), "a view is no edit");

    let mut reopened = editor();
    reopened.file_mut().opened(&written);
    reopened.file_mut().doc = Some(written);
    let window = reopened.window(10, 11);
    assert_eq!(window["kept"], Value::Object(state));
}

#[test]
fn a_restored_sequence_checkpoint_is_clean_while_its_id_watermark_is_kept() {
    use clausters_document::events::{Event, EventSequence, EventsIntent};
    let mut editor = MultitrackEditor::new(Multitrack::new(), SR, 0);
    let sequence = std::sync::Arc::new(std::sync::Mutex::new(EventSequence::default()));
    editor.bind_sequence(SourceId(7), sequence.clone());
    editor.set_checkpoint(Some(editor.document_snapshot()));
    let before = sequence.lock().unwrap().state();
    sequence
        .lock()
        .unwrap()
        .edit(EventsIntent::Add {
            event: Event::new(0.0, json!({"midinote":60})),
        })
        .unwrap();
    assert!(editor.unsaved_contents());
    sequence.lock().unwrap().edit(before).unwrap();
    assert!(
        !editor.unsaved_contents(),
        "undo restores the checkpoint's contents"
    );
    assert_eq!(sequence.lock().unwrap().next_id, 1);
    assert!(!editor.unsaved_contents());
    let released = editor.replace_document_binding().unwrap();
    let clausters_document::file::Location::Events { sequence } =
        &released.snapshot.doc.sources[&SourceId(7)].location
    else {
        panic!()
    };
    assert_eq!(
        sequence.next_id, 1,
        "the written id watermark must not go back"
    );
}

/// Two tracks: the first holding boxes 12 and 13, the second box 22.
fn editor() -> MultitrackEditor {
    let mut first = Track::new(NodeId(10), NodeId(11));
    first.take_lanes[0].regions = vec![region(12, 0.0), region(13, 4.0)];
    let mut second = Track::new(NodeId(20), NodeId(21));
    second.take_lanes[0].regions = vec![region(22, 0.0)];
    let multitrack = Multitrack {
        tracks: vec![first, second],
        ..Multitrack::default()
    };
    let mut editor = MultitrackEditor::new(multitrack, SR, 1);
    editor.set_sources(HashMap::from([(SourceId(1), 7)]));
    editor.chrome(None, Transport::Unnumbered, "multitrack", (1000, 560));
    editor.window(40, 41);
    editor.set_window(Some(39));
    editor
}

/// An editor whose first track holds box 12 (0 to 4 s) crossed by box 13
/// (3 to 7 s), its panels numbered.
fn crossed() -> MultitrackEditor {
    let mut ed = editor();
    {
        let mut multitrack = ed.multitrack();
        let regions = &mut multitrack.tracks[0].take_lanes[0].regions;
        regions[0].length = Second(4.0);
        regions[1].position = Second(3.0);
        regions[1].length = Second(4.0);
    }
    ed.dialogs.ids = crate::multitrack::dialogs::names()
        .into_iter()
        .enumerate()
        .map(|(n, name)| (name, 1000 + n as i32))
        .collect();
    ed
}

/// The node of `def` whose id is `id`.
fn node(def: &Value, id: i32) -> Option<&Value> {
    if def["id"] == json!(id) {
        return Some(def);
    }
    let children = def["children"].as_array()?;
    children.iter().find_map(|child| node(child, id))
}

/// **A fade's shape is a verb, a check of the menu and a field of the
/// inspector over the boxes held**, one edit each; a shape no list offers is
/// said as bent, which is a state and offered to no other.
#[test]
fn a_fade_s_shape_is_chosen_over_the_boxes_held() {
    use clausters_core::math::envshape::{SHAPE_CURVE, SHAPE_LINEAR, SHAPE_WELCH};
    let mut ed = crossed();
    let shape = |ed: &MultitrackEditor, id: u64| {
        let m = ed.multitrack();
        let (_, lane, region) = m.locate(NodeId(id)).expect("there");
        lane.edges(region, &m.defaults).0
    };
    let checked = |ed: &MultitrackEditor, verb: &str| {
        let actions = ed.actions(true, true, None);
        serde_json::to_value(&actions[verb]).unwrap()["checked"].clone()
    };
    ed.held = vec![NodeId(12), NodeId(13)];
    assert_eq!(checked(&ed, "fade_in_equal_power"), json!(true));
    let out = ed.event(&event(39, 1, 1, "fade_in_linear", vec![]), 1);
    assert!(out.changed);
    assert_eq!(shape(&ed, 12).shape, SHAPE_LINEAR);
    assert_eq!(shape(&ed, 13).shape, SHAPE_LINEAR);
    assert_eq!(checked(&ed, "fade_in_linear"), json!(true));
    assert_eq!(checked(&ed, "fade_out_linear"), json!(false));
    // a script names its fade, its shape and its curvature
    let args = json!({"regions": [13], "edge": "in", "shape": "curve", "curve": 3.0});
    ed.event(&event(39, 2, 2, "fade_shape", vec![args]), 2);
    assert_eq!(
        (shape(&ed, 13).shape, shape(&ed, 13).curve),
        (SHAPE_CURVE, 3.0)
    );
    assert_eq!(checked(&ed, "fade_in_linear"), json!(false), "they differ");
    let wrong = json!({"edge": "in", "shape": "round"});
    let refused = ed.event(&event(39, 3, 3, "fade_shape", vec![wrong]), 3);
    assert!(!refused.changed);

    // the list of the inspector: the place after its shapes is a bent one
    let bent = projection::FADE_SHAPES.len();
    assert_eq!(regions_panel::shape_index(SHAPE_CURVE), bent);
    assert_eq!(
        regions_panel::shape_names(0).len(),
        bent,
        "a state and no choice"
    );
    assert_eq!(regions_panel::shape_names(bent).last(), Some(&"Bent"));
    let edge = clausters_document::multitrack::Edge {
        length: 1.0,
        shape: SHAPE_WELCH,
        curve: 0.0,
    };
    assert_eq!(
        regions_panel::shape_at(bent as f64, &edge),
        (SHAPE_WELCH, 0.0),
        "nothing is chosen there"
    );
}

/// **The crossfade's panel shows the crossing of the box held**: the two
/// boxes over a row each, fixed, on an axis around where they cross. A fade
/// changed there is the multitrack's edit, which the tracks are told; its
/// shapes are lists; it is played from before it to after it; and a box that
/// crosses nothing leaves the last crossing shown.
#[test]
fn the_crossfade_s_panel_edits_the_two_boxes_that_cross() {
    use clausters_core::math::envshape::SHAPE_SINE;
    let mut ed = crossed();
    let id = |ed: &MultitrackEditor, name: &str| ed.dialogs.ids[name];
    let (boxes, into) = (id(&ed, "crossfade:boxes"), id(&ed, "crossfade:into"));
    let play = id(&ed, "crossfade:play");
    let shown = ed.event(&event(39, 1, 1, "toggle_panel:crossfade", vec![]), 1);
    assert!(shown.restructure);
    let pages = id(&ed, "crossfade:pages");
    let def = ed.window(40, 41);
    assert_eq!(node(&def, pages).expect("there")["index"], 0, "none held");
    let held = ed.event(&event(40, 2, 1, "marked", vec![json!("13")]), 1);
    assert!(!held.restructure, "the panel is corrected");
    let view = told(&held, boxes).expect("the two boxes");
    assert_eq!(told(&held, pages).expect("their page")["index"], 1);
    assert_eq!(view["fixed"], json!(true));
    assert_eq!(
        view["clips"].as_array().map(Vec::len),
        Some(2 * projection::SEPTUPLE)
    );
    assert_eq!(view["view_start"], json!(2.5 * SR), "half of it before it");
    assert_eq!(view["view_len"], json!(2.0 * SR));
    // composed again over the same crossing, the view is the reader's
    let def = ed.window(40, 41);
    let view = node(&def, boxes).expect("there");
    assert!(view.get("view_start").is_none());

    // the fade in of 13 made half a second longer, as the widget reports it
    let mut points = view_points(&def, boxes);
    let end = points
        .iter()
        .position(|v| v == &json!("fade:13"))
        .expect("its fade")
        + 5;
    points[end + 1] = json!(0.5 * SR);
    let out = ed.event(&event(boxes.into(), 3, 1, "points", points), 1);
    assert!(out.changed, "{out:?}");
    let fade = ed.multitrack().locate(NodeId(13)).unwrap().2.clone();
    assert!((fade.fade_in.expect("its own").length.get() - 0.5).abs() < 1e-9);
    assert_eq!(fade.fade_out, None, "the other edge still states none");
    let said = serde_json::to_string(&out.answer).unwrap();
    assert!(
        said.contains(r#""widget":40"#),
        "the tracks are told: {said}"
    );

    // its shape, chosen in the list
    let index = regions_panel::shape_index(SHAPE_SINE);
    let out = ed.event(&event(into.into(), 4, 2, "value", vec![json!(index)]), 2);
    assert!(out.changed);
    let fade = ed
        .multitrack()
        .locate(NodeId(13))
        .unwrap()
        .2
        .fade_in
        .clone();
    assert_eq!(fade.map(|f| f.shape), Some(SHAPE_SINE));

    let out = ed.event(&event(play.into(), 5, 3, "click", vec![]), 3);
    assert_eq!(
        out.transport,
        Some(TransportVerb::PlayStop {
            mark: 0.0,
            range: Some((2.0, 5.0)),
            looping: false
        })
    );
    // box 22 crosses nothing: the crossing shown stays
    let held = ed.event(&event(40, 6, 3, "marked", vec![json!("22")]), 3);
    assert!(told(&held, boxes).is_none(), "nothing of the panel moved");
    // a box moved off it takes it away, and put back brings it, framed again
    let (ed_track, ed_lane) = {
        let multitrack = ed.multitrack();
        let (track, lane, _) = multitrack.locate(NodeId(13)).expect("there");
        (track.id, lane.id)
    };
    let position = |at: f64| {
        landing::to_payloads(&[MultitrackIntent::PlaceRegion {
            region: NodeId(13),
            track: ed_track,
            take_lane: ed_lane,
            position: Second(at),
            layer: 0,
        }])
    };
    let page = |moved: &[Correction]| {
        let its = moved.iter().rev().find(|c| c.widget == i64::from(pages));
        its.expect("its page").props["index"].clone()
    };
    let mut away = Outcome::default();
    let (why, moved) = ed.edited(position(5.0), "move".into(), &mut away);
    assert_eq!(why, None);
    assert_eq!(page(&moved), 0);
    let mut back = Outcome::default();
    let (_, moved) = ed.edited(position(3.0), "move".into(), &mut back);
    assert_eq!(page(&moved), 0, "none of its boxes is held");
    let held = ed.event(&event(40, 7, 4, "marked", vec![json!("13")]), 4);
    assert_eq!(told(&held, pages).expect("its page")["index"], 1);
    assert_eq!(
        told(&held, boxes).expect("there")["view_start"],
        json!(2.5 * SR)
    );
    // hidden and shown again, it is framed again
    ed.event(&event(39, 8, 4, "toggle_panel:crossfade", vec![]), 4);
    ed.window(40, 41);
    ed.event(&event(39, 9, 4, "toggle_panel:crossfade", vec![]), 4);
    let def = ed.window(40, 41);
    let view = node(&def, boxes).expect("there");
    assert_eq!(view["view_start"], json!(2.5 * SR));
}

/// What `out` corrects widget `id` with.
fn told(out: &Outcome, id: i32) -> Option<Value> {
    let answer = serde_json::to_value(&out.answer).ok()?;
    let mut corrections = answer["corrections"].as_array()?.iter().rev();
    let found = corrections.find(|c| c["widget"] == json!(id))?;
    Some(found["props"].clone())
}

/// The `points` the widget `id` of `def` is drawn with.
fn view_points(def: &Value, id: i32) -> Vec<Value> {
    let points = &node(def, id).expect("drawn")["points"];
    points.as_array().expect("a list").clone()
}

/// **The master's two loudness readings are two meters**, each captioned with
/// its window and on its own bus: side by side in one meter they read as the
/// left and the right of a pair.
#[test]
fn the_masters_loudness_readings_are_meters_of_their_own() {
    let mut ed = editor();
    ed.dialogs.ids = super::mixer_panel::mixer_names()
        .into_iter()
        .enumerate()
        .map(|(n, name)| (name, 100 + n as i32))
        .collect();
    ed.mixer_panel = true;
    let meters = |ed: &MultitrackEditor| -> Vec<Value> {
        fn walk(node: &Value, out: &mut Vec<Value>) {
            if node["type"] == "meter" && node.get("label").is_some() {
                out.push(json!([node["label"], node["bus"], node.get("channels")]));
            }
            for child in node["children"].as_array().into_iter().flatten() {
                walk(child, out);
            }
        }
        let [strips, ..] = ed.mixer_contents();
        let mut out = Vec::new();
        for strip in strips.expect("the mixer") {
            walk(&strip, &mut out);
        }
        out
    };
    assert!(meters(&ed).is_empty(), "a master with no reading has none");
    ed.set_loudness(Some(70));
    assert_eq!(
        meters(&ed),
        [
            json!(["M", 70, null]),
            json!(["S", 71, null]),
            json!(["I", 72, null]),
            json!(["LRA", 73, null])
        ]
    );
}

/// **What an edit reaches is all the window has to be told**: each value set
/// on a multitrack that draws a bit of everything, and what the answer says
/// of the multitrack's widget laid over the picture before it is the
/// picture after. A value is told in a few props and never the boxes.
#[test]
fn what_a_value_reaches_is_all_the_window_is_told() {
    let mut ed = editor();
    {
        let curve = |id: u64, port: Value, points: usize| {
            let mut curve = clausters_document::multitrack::Automation::new(
                NodeId(id),
                clausters_document::Opaque(port),
            );
            curve.visible = true;
            curve.points = (0..points)
                .map(|at| clausters_document::Point {
                    at: Second(at as f64),
                    value: 0.5,
                    data: clausters_document::Opaque::default(),
                })
                .collect();
            curve
        };
        let verb = json!({"id": 1, "def": "verb", "values": {"room": 0.5}});
        let mut mt = ed.multitrack();
        let verb: clausters_document::multitrack::Effect = serde_json::from_value(verb).unwrap();
        let first = &mut mt.tracks[0];
        first.effects.push(verb.clone());
        first.automation = vec![
            curve(90, json!({"port": "gain"}), 0),
            curve(91, json!({"port": "pan"}), 2),
            curve(92, json!({"owner": "fx/1", "port": "room"}), 0),
        ];
        let held = &mut first.take_lanes[0].regions[0];
        held.fade_in = Some(clausters_document::multitrack::Fade::of(Second(0.3)));
        held.effects.push(verb);
        held.automation = vec![
            curve(93, json!({"port": "gain"}), 0),
            curve(94, json!({"port": "pan"}), 2),
        ];
    }
    // the window knows what it draws
    ed.window(40, 41);
    let values = [
        ("track/10/gain", 0.25),
        ("track/20/pan", 0.5),
        ("track/20/width", 0.5),
        ("track/10/mute", 1.0),
        ("track/10/solo", 1.0),
        ("track/10/fx/1/room", 0.75),
        ("region/12/gain", 0.5),
        ("region/13/pan", 0.5),
        ("region/12/mute", 1.0),
        ("region/12/fx/1/room", 0.25),
        ("master/gain", 0.5),
    ];
    for (seq, (name, value)) in (2..).zip(values) {
        let mut window = ed.picture(40);
        let id = i64::from(ed.parameter(name));
        let said = ed.event(&event(id, seq, 1, "", vec![json!(value)]), seq);
        assert!(said.changed, "{name}: {said:?}");
        let told: Map<String, Value> = match said.answer {
            Some(Answer::Push { corrections, .. }) => corrections
                .into_iter()
                .filter(|c| c.widget == 40)
                .filter_map(|c| c.props.as_object().cloned())
                .flatten()
                .collect(),
            _ => Map::new(),
        };
        if !name.ends_with("solo") {
            assert!(!told.contains_key("clips"), "{name}: the boxes again");
            assert!(told.len() <= 3, "{name}: {:?}", told.keys());
        }
        window.extend(told);
        let after = ed.picture(40);
        for (key, value) in &after {
            assert_eq!(window.get(key), Some(value), "{name} left {key} untold");
        }
    }
}

/// **A copy of boxes is the regions whole, and a paste keeps all of
/// them**: a box with its fades, a level, a pan and a curve copied by the
/// hand's verb and pasted on the other track keeps each, with new ids;
/// a cut takes the regions out and is one entry of the history.
#[test]
fn a_copy_of_boxes_carries_the_regions_whole() {
    let mut ed = editor();
    {
        let mut mt = ed.multitrack();
        let held = &mut mt.tracks[0].take_lanes[0].regions[0];
        held.level = 0.5;
        held.pan = 0.25;
        held.fade_in = Some(clausters_document::multitrack::Fade::of(Second(0.3)));
        held.muted = true;
        held.automation
            .push(clausters_document::multitrack::Automation::new(
                NodeId(90),
                clausters_document::Opaque(json!({"port": "gain"})),
            ));
    }
    let copied = ed.event(&event(40, 1, 1, "copy", vec![json!("12")]), 1);
    let doc = copied
        .clipboard
        .clone()
        .expect("a copy puts the regions on the clipboard");
    assert!(copied.record.is_none(), "a copy is no edit");
    let pasted = ed.event(
        &event(
            40,
            2,
            1,
            "paste",
            vec![json!(SR * 6.0), json!(1), json!(doc)],
        ),
        1,
    );
    assert!(pasted.record.is_some(), "a paste is one entry");
    let mt = ed.multitrack();
    let original = &mt.tracks[0].take_lanes[0].regions[0];
    let copy = mt.tracks[1].take_lanes[0]
        .regions
        .iter()
        .find(|r| r.position == Second(6.0))
        .expect("pasted on the second track at the cursor");
    assert_ne!(copy.id, original.id);
    assert_ne!(copy.automation[0].id, original.automation[0].id);
    assert_eq!(
        (copy.level, copy.pan, copy.muted, &copy.fade_in),
        (
            original.level,
            original.pan,
            original.muted,
            &original.fade_in
        )
    );
    drop(mt);
    let cut = ed.event(&event(40, 3, 2, "cut", vec![json!("13")]), 2);
    assert!(cut.clipboard.is_some() && cut.record.is_some());
    assert!(ed.multitrack().locate(NodeId(13)).is_none());
}

/// **A delete of boxes leaves its gap or closes it, as the ripple says**:
/// the box after it stays with none and moves back with the ripple per
/// track, each delete one entry.
#[test]
fn a_delete_of_boxes_closes_its_gap_under_the_ripple() {
    for (ripple, at) in [("ripple_off", 4.0), ("ripple_track", 2.0)] {
        let mut ed = editor();
        menu(&mut ed, ripple, 1);
        let out = ed.event(&event(40, 2, 1, "delete", vec![json!("12")]), 1);
        assert_eq!(out.record.expect("one entry").label, "delete a box");
        let mt = ed.multitrack();
        assert!(mt.locate(NodeId(12)).is_none());
        let next = mt.locate(NodeId(13)).expect("the box after it").2;
        assert_eq!(next.position, Second(at), "{ripple}");
    }
}

/// The editor's multitrack with a gain curve on each track, shown: a
/// ramp from 0 to 1 over eight seconds on the first, flat at 1 on the
/// second. Its rows are the first track, its curve, the second, its
/// curve.
fn curved() -> MultitrackEditor {
    let ed = editor();
    {
        let mut mt = ed.multitrack();
        for (t, id, from) in [(0, 90, 0.0), (1, 91, 1.0)] {
            let mut curve = clausters_document::multitrack::Automation::new(
                NodeId(id),
                clausters_document::Opaque(json!({"port": "gain"})),
            );
            curve.visible = true;
            curve.points = [(0.0, from), (8.0, 1.0)]
                .iter()
                .map(|(at, value)| clausters_document::Point {
                    at: Second(*at),
                    value: *value,
                    data: Default::default(),
                })
                .collect();
            mt.tracks[t].automation.push(curve);
        }
        mt.markers.push(clausters_document::multitrack::Marker::new(
            NodeId(80),
            Second(3.0),
        ));
    }
    ed
}

fn menu(ed: &mut MultitrackEditor, verb: &str, seq: i64) -> Outcome {
    ed.event(&event(39, seq, 1, crate::turn::MENU, vec![json!(verb)]), 1)
}

/// **An area over two tracks and their curves is cut and pasted
/// elsewhere**: a sweep across the four rows names the area, a cut with
/// no box held takes it, and its paste writes the regions and each
/// curve's span onto the curve of the same port where it lands.
#[test]
fn an_area_swept_over_two_tracks_is_cut_and_pasted_with_its_curves() {
    let mut ed = curved();
    let swept = vec![json!(SR), json!(SR), json!(0.0), json!(4.0), json!(true)];
    ed.event(&event(40, 1, 1, "selection", swept), 1);
    let area = ed.area().expect("an area");
    assert_eq!(area.rects.len(), 4, "two contents and two curves");
    let cut = ed.event(&event(40, 2, 1, "cut", vec![]), 1);
    let doc = cut.clipboard.clone().expect("the area is on the clipboard");
    assert!(cut.record.is_some(), "a cut is one entry");
    {
        let mt = ed.multitrack();
        let spans: Vec<f64> = mt.tracks[0].take_lanes[0]
            .regions
            .iter()
            .map(|r| r.position.0)
            .collect();
        assert_eq!(spans, [0.0, 4.0], "box 12 cut at the area, the gap left");
        assert_eq!(mt.tracks[0].take_lanes[0].regions[0].length, Second(1.0));
    }
    let pasted = ed.event(
        &event(
            40,
            3,
            2,
            "paste",
            vec![json!(SR * 6.0), json!(0), json!(doc)],
        ),
        2,
    );
    assert!(pasted.record.is_some());
    let mt = ed.multitrack();
    assert!(
        mt.tracks[1].take_lanes[0]
            .regions
            .iter()
            .any(|r| r.position == Second(6.0)),
        "the second row landed on the second track"
    );
    let gain = &mt.tracks[0].automation[0].points;
    let at = |t| clausters_document::multitrack::nodes::value_at(gain, Second(t));
    assert!(
        (at(6.5) - 0.1875).abs() < 1e-9,
        "the ramp's span from 1 to 2, at 6"
    );
}

/// **Delete time closes a gap across all tracks, curves and markers**
/// under a ripple over all tracks, which the window's menu chose; one
/// entry, which one undo puts back.
#[test]
fn delete_time_closes_a_gap_across_all_tracks_curves_and_markers() {
    let mut ed = curved();
    assert!(menu(&mut ed, "delete_time", 1).answer.is_some());
    assert!(
        ed.multitrack().markers[0].at == Second(3.0),
        "no range, no verb"
    );
    menu(&mut ed, "ripple_all", 2);
    assert_eq!(
        ed.policies().ripple,
        clausters_document::multitrack::area::Ripple::All
    );
    let actions = ed.actions(true, true, None);
    assert!(actions["ripple_all"].checked == Some(true));
    let swept = vec![json!(2.0 * SR), json!(SR), json!(true)];
    ed.event(&event(40, 3, 1, "selection", swept), 1);
    let out = menu(&mut ed, "delete_time", 4);
    let record = out.record.expect("one entry");
    {
        let mt = ed.multitrack();
        assert_eq!(mt.markers[0].at, Second(2.0));
        assert_eq!(mt.tracks[0].take_lanes[0].regions[1].position, Second(3.0));
        let gain = &mt.tracks[0].automation[0].points;
        let at = clausters_document::multitrack::nodes::value_at(gain, Second(4.0));
        assert!((at - 5.0 / 8.0).abs() < 1e-9, "the curve closed too");
    }
    for leg in record.legs.iter().rev() {
        assert!(ed.apply(&leg.backward).applied);
    }
    assert_eq!(ed.multitrack().markers[0].at, Second(3.0), "undone");
}

/// **A section's verb from the ruler's menu acts on the section it was
/// opened over**, named by its place as the ruler counts them, in the
/// JSON text the host's wire carries -- with the position cursor
/// nowhere near it.
#[test]
fn a_section_verb_from_the_ruler_acts_on_its_span() {
    let mut ed = curved();
    ed.window(40, 41);
    for (seq, (start, end)) in [(1, (0.0, 1.0)), (2, (2.0, 3.0))] {
        let section = json!({"start": start, "end": end});
        ed.event(&event(39, seq, seq, "add_section", vec![section]), seq);
    }
    assert_eq!(ed.multitrack().sections.len(), 2);
    let out = ed.event(
        &event(39, 3, 3, "delete_section", vec![json!(r#"{"span": 1}"#)]),
        3,
    );
    assert_eq!(out.record.expect("one entry").label, "delete a section");
    let sections = &ed.multitrack().sections;
    assert_eq!(sections.len(), 1);
    assert_eq!(sections[0].span.start, Second(0.0), "the other one stays");
}

/// **The chain is played by a switch of the window's**: refused while there is
/// none, and no edit.
#[test]
fn the_chain_is_played_by_a_switch() {
    let mut ed = curved();
    ed.window(40, 41);
    let reads =
        |ed: &MultitrackEditor| ed.actions(false, false, None)["play_chain"].checked == Some(true);
    ed.event(&event(39, 1, 1, "play_chain", vec![]), 1);
    assert!(!reads(&ed), "nothing to play");
    let section = json!({"start": 1.0, "end": 2.0});
    ed.event(&event(39, 2, 2, "add_section", vec![section]), 2);
    let id = ed.multitrack().sections[0].id.0;
    let chain = json!({"chain": [id, id]});
    ed.event(&event(39, 3, 3, "set_chain", vec![chain]), 3);
    let out = ed.event(&event(39, 4, 4, "play_chain", vec![]), 4);
    assert!(out.record.is_none(), "no edit");
    assert!(reads(&ed));
    ed.event(&event(39, 5, 5, "play_chain", vec![]), 5);
    assert!(!reads(&ed));
}

/// **The punch stands on the ruler while there is one**: set by its verb, told
/// to the strip alone, moved by a hand as one entry whose other end stays
/// exactly where it was, and taken away.
#[test]
fn the_ruler_draws_the_punch_and_a_hand_moves_it() {
    let mut ed = curved();
    ed.window(40, 41);
    assert_eq!(ed.picture(41)["punch"], json!([]));
    let third = 1.0 / 3.0;
    let args = vec![json!({"start": third, "end": 2.0})];
    let out = ed.event(&event(39, 1, 1, "punch", args), 1);
    let drawn = ed.picture(41)["punch"].clone();
    assert_eq!(drawn[1], json!(2.0 * SR));
    let told = serde_json::to_string(&out.answer).unwrap();
    assert!(told.contains(r#""punch":["#), "{told}");

    let edited = vec![drawn[0].clone(), json!(3.0 * SR)];
    let out = ed.event(&event(41, 9, 9, "punch", edited.clone()), 9);
    let record = out.record.expect("one entry");
    assert_eq!(record.label, "move the punch");
    let punch = ed.multitrack().punch.unwrap();
    assert_eq!((punch.start, punch.end), (Second(third), Second(3.0)));
    let again = ed.event(&event(41, 10, 10, "punch", edited), 10);
    assert!(again.record.is_none(), "where it was: no edit");
    for leg in record.legs.iter().rev() {
        assert!(ed.apply(&leg.backward).applied);
    }
    assert_eq!(ed.multitrack().punch.unwrap().end, Second(2.0), "undone");
}

/// **The ruler names what the multitrack names on its timeline**: the
/// markers and a section added by a verb, told to the strip at once; and
/// a marker a hand leaves on it, renames or takes away is the
/// multitrack's, each one entry.
#[test]
fn the_ruler_names_the_sections_and_the_markers() {
    let mut ed = curved();
    ed.window(40, 41);
    assert_eq!(ed.picture(41)["markers"], json!([3.0 * SR, "", ""]));
    assert_eq!(ed.picture(41)["spans"], json!([]));
    let out = ed.event(
        &event(
            39,
            1,
            1,
            "add_section",
            vec![json!({"start": 0.0, "end": 2.0, "name": "intro"})],
        ),
        1,
    );
    let told = serde_json::to_string(&out.answer).unwrap();
    assert!(
        told.contains(r#""spans":[0.0,96000.0,"intro",""]"#),
        "{told}"
    );
    // a section's end and its name, edited on the ruler: one entry
    let edited = vec![json!(0.0), json!(3.0 * SR), json!("verse"), json!("")];
    let out = ed.event(&event(41, 9, 9, "spans", edited), 9);
    let record = out.record.expect("one entry");
    assert_eq!(record.label, "edit a section");
    {
        let mt = ed.multitrack();
        assert_eq!(mt.sections[0].span.end, Second(3.0));
        assert_eq!(mt.sections[0].name.as_deref(), Some("verse"));
    }
    for leg in record.legs.iter().rev() {
        assert!(ed.apply(&leg.backward).applied);
    }
    assert_eq!(ed.multitrack().sections[0].span.end, Second(2.0), "undone");

    // a second marker left on the strip, then the first renamed
    let both = vec![
        json!(SR),
        json!("cue"),
        json!(""),
        json!(3.0 * SR),
        json!(""),
        json!(""),
    ];
    let out = ed.event(&event(41, 2, 2, "markers", both), 2);
    assert!(out.record.is_some(), "one entry");
    let names = |ed: &MultitrackEditor| -> Vec<(f64, Option<String>)> {
        let mut m: Vec<_> = ed
            .multitrack()
            .markers
            .iter()
            .map(|m| (m.at.0, m.name.clone()))
            .collect();
        m.sort_by(|a, b| a.0.total_cmp(&b.0));
        m
    };
    assert_eq!(names(&ed), [(1.0, Some("cue".into())), (3.0, None)]);
    let renamed = vec![
        json!(SR),
        json!("cue"),
        json!(""),
        json!(3.0 * SR),
        json!("drop"),
        json!(""),
    ];
    ed.event(&event(41, 3, 3, "markers", renamed), 3);
    assert_eq!(names(&ed)[1], (3.0, Some("drop".into())));
    assert!(
        ed.multitrack().markers.iter().any(|m| m.id == NodeId(80)),
        "the same marker"
    );
    let out = ed.event(
        &event(
            41,
            4,
            4,
            "markers",
            vec![json!(SR), json!("cue"), json!("")],
        ),
        4,
    );
    assert_eq!(names(&ed), [(1.0, Some("cue".into()))]);
    for leg in out.record.expect("one entry").legs.iter().rev() {
        assert!(ed.apply(&leg.backward).applied);
    }
    assert_eq!(names(&ed).len(), 2, "undone");
}

/// **A multitrack opens with its position cursor at the start**, as in
/// any multitrack editor: a verb at the cursor acts there before a click
/// moves it, and wherever a click or a script puts it after.
#[test]
fn a_multitrack_opens_with_its_cursor_at_the_start() {
    let mut ed = editor();
    assert_eq!(ed.cursor(), 0.0);
    ed.event(&event(40, 1, 1, "marked", vec![json!("13")]), 1);
    assert!(ed.actions(false, false, None)["spot"].enabled);
    let at = |ed: &MultitrackEditor| {
        let mt = ed.multitrack();
        let r = &mt.tracks[0].take_lanes[0].regions;
        r.iter().find(|r| r.id == NodeId(13)).map(|r| r.position)
    };
    ed.set_cursor(6.0);
    menu(&mut ed, "spot", 2);
    assert_eq!(at(&ed), Some(Second(6.0)));
    let out = menu(&mut ed, "trim_end", 3);
    assert!(
        out.record.is_none(),
        "the cursor at its start trims nothing"
    );
    ed.set_cursor(7.0);
    menu(&mut ed, "trim_end", 4);
    let mt = ed.multitrack();
    let r = mt.tracks[0].take_lanes[0]
        .regions
        .iter()
        .find(|r| r.id == NodeId(13));
    assert_eq!(r.map(|r| r.length), Some(Second(1.0)));
}

/// **A quantize is the owner's, and moves a group whole**: the
/// multitrack hands its key to the owner, which moves each group by
/// what its earliest member's snap point needs to land on the grid, so
/// the members keep their distances; the host used to snap each box on
/// its own, and a group's offsets changed.
#[test]
fn a_quantize_from_the_multitrack_moves_a_group_whole() {
    let mut ed = editor();
    ed.set_grid(1.0);
    {
        let mut mt = ed.multitrack();
        mt.tracks[0].take_lanes[0].regions[1].position = Second(4.3);
        mt.tracks[1].take_lanes[0].regions[0].position = Second(5.1);
    }
    ed.event(
        &event(40, 1, 1, "marked", vec![json!("13"), json!("22")]),
        1,
    );
    menu(&mut ed, "group", 2);
    let out = ed.event(&event(40, 3, 1, "quantize", vec![]), 1);
    assert!(out.record.is_some(), "one entry");
    {
        let mt = ed.multitrack();
        let (a, b) = (
            mt.tracks[0].take_lanes[0].regions[1].position.get(),
            mt.tracks[1].take_lanes[0].regions[0].position.get(),
        );
        assert!((a - 4.0).abs() < 1e-9, "the earliest on the grid: {a}");
        assert!((b - 4.8).abs() < 1e-9, "the other 0.8 s after it: {b}");
    }
    // already on the grid, it says so; with no grid, that
    let again = ed.event(&event(40, 4, 1, "quantize", vec![]), 1);
    assert!(again.record.is_none());
    assert!(
        serde_json::to_string(&again.answer)
            .unwrap()
            .contains("already on the grid")
    );
    ed.set_grid(0.0);
    assert!(!ed.actions(false, false, None)["quantize"].enabled);
    let none = ed.event(&event(40, 5, 1, "quantize", vec![]), 1);
    assert!(
        serde_json::to_string(&none.answer)
            .unwrap()
            .contains(region_verbs::NO_GRID)
    );
}

/// **A verb's edit is drawn by the owner**: the window drew nothing of
/// it, so the answer corrects the boxes where the edit put them. A nudge
/// from the menu moved the region and left its box where it was.
#[test]
fn a_verb_corrects_the_boxes_it_moved() {
    let mut ed = editor();
    ed.event(&event(40, 1, 1, "marked", vec![json!("12")]), 1);
    let out = menu(&mut ed, "nudge_later", 2);
    let Some(Answer::Push { corrections, .. }) = out.answer else {
        panic!("the window is corrected: {:?}", out.answer);
    };
    let clips = corrections
        .iter()
        .find(|c| c.widget == 40)
        .and_then(|c| c.props.get("clips").cloned())
        .expect("the boxes corrected");
    let clips = clips.as_array().expect("a flat list");
    let at = clips
        .chunks(7)
        .find(|c| c[0] == json!("12"))
        .map(|c| c[2].as_f64().unwrap_or_default());
    assert_eq!(at, Some(crate::DEFAULT_GRID * SR), "box 12 one step later");
}

/// **The verbs over the boxes held, by the window and by a script**: a
/// nudge by one grid step, a group taken whole by the hand and moved
/// whole, a linked repeat whose reverse reaches every copy and not the
/// box it was not linked to, and each one entry an undo puts back.
#[test]
fn the_region_verbs_act_on_the_boxes_held() {
    let mut ed = editor();
    ed.event(&event(40, 1, 1, "marked", vec![json!("12")]), 1);
    let out = menu(&mut ed, "nudge_later", 2);
    let step = crate::DEFAULT_GRID;
    assert_eq!(
        ed.multitrack().tracks[0].take_lanes[0].regions[0].position,
        Second(step)
    );
    let record = out.record.expect("one entry");
    for leg in record.legs.iter().rev() {
        assert!(ed.apply(&leg.backward).applied);
    }
    assert_eq!(
        ed.multitrack().tracks[0].take_lanes[0].regions[0].position,
        Second(0.0)
    );
    // a group: held whole once one member is taken
    ed.event(
        &event(40, 3, 1, "marked", vec![json!("12"), json!("22")]),
        1,
    );
    menu(&mut ed, "group", 4);
    let taken = ed.event(&event(40, 5, 1, "marked", vec![json!("22")]), 1);
    assert!(
        serde_json::to_string(&taken.answer)
            .unwrap()
            .contains("selected"),
        "the window told to hold the group"
    );
    assert_eq!(ed.held.len(), 2);
    // a script names its numbers: a repeat of box 13, linked
    ed.event(
        &event(
            39,
            6,
            1,
            "repeat",
            vec![json!({"regions": [13], "times": 2, "linked": true})],
        ),
        1,
    );
    let copies: Vec<NodeId> = ed.multitrack().tracks[0].take_lanes[0]
        .regions
        .iter()
        .filter(|r| r.link.is_some())
        .map(|r| r.id)
        .collect();
    assert_eq!(copies.len(), 3, "the box and its two copies, linked");
    ed.event(
        &event(39, 7, 1, "reverse", vec![json!({"regions": [copies[2].0]})]),
        1,
    );
    let mt = ed.multitrack();
    let lane = &mt.tracks[0].take_lanes[0].regions;
    assert!(lane.iter().filter(|r| r.link.is_some()).all(|r| r.reverse));
    assert!(!lane[0].reverse, "box 12 is linked to nothing");
}

/// **A member moved by a hand is answered with where the others went**: the
/// hand drew one box, the group moved whole, and a window that kept the
/// others where they were would put them back with its next report.
#[test]
fn a_member_moved_by_a_hand_answers_where_its_group_went() {
    let mut ed = editor();
    ed.event(
        &event(40, 1, 1, "marked", vec![json!("12"), json!("22")]),
        1,
    );
    menu(&mut ed, "group", 2);
    let moved = boxes(&[("12", "10", 1.0), ("13", "10", 4.0), ("22", "20", 0.0)]);
    let out = ed.event(&event(40, 3, 1, "clips", moved), 1);
    let clips = |out: &Outcome| match &out.answer {
        Some(Answer::Push { corrections, .. }) => corrections
            .iter()
            .find(|c| c.widget == 40)
            .and_then(|c| c.props.get("clips").cloned()),
        _ => None,
    };
    let told = clips(&out).expect("the boxes restated");
    let told: Vec<Value> = told.as_array().expect("a flat list").clone();
    // the next edit, reported from what the window was told
    let at = |ed: &MultitrackEditor, track: usize| {
        ed.multitrack().tracks[track].take_lanes[0].regions[0].position
    };
    assert_eq!((at(&ed, 0), at(&ed, 1)), (Second(1.0), Second(1.0)));
    let mut next = told;
    let row = next.iter().position(|v| *v == json!("13")).unwrap();
    next[row + 2] = json!(6.0 * SR);
    let out = ed.event(&event(40, 4, 1, "clips", next), 2);
    assert_eq!((at(&ed, 0), at(&ed, 1)), (Second(1.0), Second(1.0)));
    assert!(clips(&out).is_none(), "a box moved alone is not said again");
}

/// **A box carried past another is answered with their order**, which says
/// which of the two is over the other where they meet: a window that kept its
/// own drew them another way than the file opened again did.
#[test]
fn a_box_carried_past_another_answers_their_order() {
    let mut ed = editor();
    let moved = boxes(&[("12", "10", 5.0), ("13", "10", 4.0), ("22", "20", 0.0)]);
    let out = ed.event(&event(40, 1, 1, "clips", moved), 1);
    let Some(Answer::Push { corrections, .. }) = out.answer else {
        panic!("the window is corrected: {:?}", out.answer);
    };
    let told = corrections
        .iter()
        .find_map(|c| c.props.get("clips"))
        .and_then(Value::as_array)
        .expect("the boxes restated");
    let names: Vec<&Value> = told.chunks(7).map(|c| &c[0]).collect();
    assert_eq!(names, ["13", "12", "22"]);
}

/// **A box moved while automation follows carries its track's curve
/// under it**; without, the curve stays.
#[test]
fn a_box_moved_while_automation_follows_carries_its_curve() {
    let mut ed = curved();
    {
        let mut mt = ed.multitrack();
        mt.tracks[1].automation[0].points[0].value = 0.0;
    }
    menu(&mut ed, "follows", 1);
    assert!(ed.policies().follows);
    let moved = boxes(&[("12", "10", 0.0), ("13", "10", 4.0), ("22", "20", 5.0)]);
    ed.event(&event(40, 2, 1, "clips", moved), 1);
    let mt = ed.multitrack();
    let gain = &mt.tracks[1].automation[0].points;
    let at = |t| clausters_document::multitrack::nodes::value_at(gain, Second(t));
    assert!(
        (at(6.0) - 0.125).abs() < 1e-9,
        "the span from 0 to 2 is at 5"
    );
    assert!(
        (at(4.0) - 0.5).abs() < 1e-9,
        "the slope before it unchanged"
    );
}

/// **A gesture lands whole or not at all**: one whose second edit is
/// refused leaves the first unmade, records nothing, keeps the version,
/// and hands the window back what to draw with the reason.
#[test]
fn a_gesture_with_a_refused_edit_leaves_the_multitrack_as_it_was() {
    let mut ed = editor();
    let start = ed.multitrack().clone();
    let place = |region: u64, track: u64, lane: u64, at: f64| {
        serde_json::to_value(MultitrackIntent::PlaceRegion {
            region: NodeId(region),
            track: NodeId(track),
            take_lane: NodeId(lane),
            position: Second(at),
            layer: 0,
        })
        .unwrap()
    };
    let mut out = Outcome::default();
    let (why, corrections) = ed.edited(
        vec![place(12, 10, 11, 8.0), place(99, 10, 11, 1.0)],
        "move".into(),
        &mut out,
    );
    assert!(why.is_some(), "the refusal says why");
    assert!(!corrections.is_empty(), "and the window is handed back");
    assert_eq!(
        *ed.multitrack(),
        start,
        "the first move is not left standing"
    );
    assert!(out.record.is_none());
    assert_eq!(out.version, 0);

    // the same move alone lands, recorded as one entry
    let mut out = Outcome::default();
    let (why, _) = ed.edited(vec![place(12, 10, 11, 8.0)], "move".into(), &mut out);
    assert_eq!(why, None);
    assert_eq!(out.record.map(|r| r.legs.len()), Some(1));
}

/// **The window that is the multitrack's one holder asks before it closes
/// with something unsaved**, in the form it holds: Save writes and
/// closes, Don't save closes, Cancel keeps it. A window a client holds,
/// or one with nothing unsaved, closes at once.
#[test]
fn the_multitracks_one_window_asks_before_a_close_loses_work() {
    let ids = crate::closing::Ids {
        dialog: 51,
        save: 52,
        discard: 53,
        cancel: 54,
    };
    let close = || event(39, 1, 1, crate::closing::VERB, vec![]);
    // a client's: no form, no asking, and closing loses nothing
    let mut client = editor();
    assert_eq!(client.window(40, 41)["ask_close"], false);
    client.set_unsaved(true);
    assert!(client.event(&close(), 1).close);
    // the standalone host's: the form is in the window, and it asks
    let mut alone = editor();
    alone.set_close_form(Some(ids));
    alone.set_asks_to_close(true);
    let window = alone.window(40, 41);
    assert_eq!(window["ask_close"], true);
    let held = window["children"]
        .as_array()
        .unwrap()
        .last()
        .unwrap()
        .clone();
    assert_eq!(
        (held["id"].clone(), held["open"].clone()),
        (json!(51), json!(false))
    );
    assert!(alone.event(&close(), 1).close, "nothing unsaved: at once");
    alone.set_unsaved(true);
    let out = alone.event(&close(), 1);
    assert!(!out.close);
    let Some(Answer::Push { corrections, .. }) = out.answer else {
        panic!("the form shown")
    };
    assert_eq!(
        (corrections[0].widget, corrections[0].props.clone()),
        (51, json!({"open": 1}))
    );
    // Cancel keeps the window; Don't save closes; Save saves, then closes
    let said = |editor: &mut MultitrackEditor, widget: i64| {
        editor.event(&event(widget, 2, 1, "click", vec![]), 1)
    };
    let out = said(&mut alone, 54);
    assert!(!out.close && !out.save);
    alone.event(&close(), 1);
    let out = said(&mut alone, 53);
    assert!(out.close && !out.save);
    alone.event(&close(), 1);
    let out = said(&mut alone, 52);
    assert!(out.close && out.save);
}

fn event(widget: i64, seq: i64, against: i64, tag: &str, values: Vec<Value>) -> Event {
    let mut args = vec![json!(widget), json!(seq), json!(against), json!(tag)];
    args.extend(values);
    Event {
        addr: "/gui_event".into(),
        args,
    }
}

fn boxes(entries: &[(&str, &str, f64)]) -> Vec<Value> {
    entries
        .iter()
        .flat_map(|(name, row, at)| {
            [
                json!(name),
                json!(row),
                json!(at * SR),
                json!(2.0 * SR),
                json!(0.0),
                json!(""),
                json!(7),
            ]
        })
        .collect()
}

fn position(editor: &MultitrackEditor) -> f64 {
    editor.multitrack().tracks[0].take_lanes[0].regions[0]
        .position
        .0
}

/// **The editor joins cuts of its own joins flat** *(found 2026-09-13 by
/// the user: a join of joins was refused as nested more than four deep)*.
/// The first join mints a source and the editor keeps its segments; a
/// second join over the joined box reads through them, so what it mints
/// names the take and never the first join.
#[test]
fn the_editor_joins_cuts_of_its_own_joins_flat() {
    let over_take = |id: u64, at: f64, start: f64| {
        let mut region = Region::new(
            NodeId(id),
            Second(at),
            Second(1.0),
            Content::Unknown(Value::Null),
        );
        region.content = Content::window(Window {
            source: SourceRef {
                source: SourceId(1),
                lifetime: Lifetime::Session,
                generation: 0,
                range: None,
            },
            start,
            duration: 1.0,
        });
        region
    };
    // The take's halves swapped, and behind them a box that does not read
    // on from the second.
    let mut track = Track::new(NodeId(10), NodeId(11));
    track.take_lanes[0].regions = vec![
        over_take(12, 0.0, 1.0),
        over_take(13, 1.0, 0.0),
        over_take(14, 2.0, 1.5),
    ];
    let multitrack = Multitrack {
        tracks: vec![track],
        ..Multitrack::default()
    };
    let mut editor = MultitrackEditor::new(multitrack, SR, 1);
    editor.set_takes(HashMap::from([(
        SourceId(1),
        clausters_document::parts::TakeFile {
            path: "/work/take.wav".into(),
            peaks: Some("/work/take.peaks".into()),
            channels: 1,
            // long enough for the box behind the halves to read on
            frames: 3 * SR as u64,
            rate: SR,
            version: 0,
        },
    )]));
    editor.chrome(None, Transport::Unnumbered, "multitrack", (1000, 560));
    editor.window(40, 41);
    editor.set_window(Some(39));

    let first = editor.event(&event(40, 1, 0, "join", vec![json!("12"), json!("13")]), 1);
    let [made] = first.minted.as_slice() else {
        panic!("the first join mints: {:?}", first.minted);
    };
    let made = made["id"].clone();

    // **And the window is told what the join is made of**: a list of
    // two parts of the take's file, its second half and then its first,
    // in the order they play -- drawn as the audio editor draws a file
    // made of parts, from the take's own peaks.
    let props = editor.props(40);
    let list = &props["lists"][made.as_u64().expect("an id").to_string()];
    let parts: Vec<(Value, Value, Value)> = list["parts"]
        .as_array()
        .unwrap_or_else(|| panic!("the join is listed: {props:?}"))
        .iter()
        .map(|p| (p["path"].clone(), p["start"].clone(), p["frames"].clone()))
        .collect();
    let half = json!(SR as u64);
    assert_eq!(
        parts,
        [
            (json!("/work/take.wav"), half.clone(), half.clone()),
            (json!("/work/take.wav"), json!(0), half),
        ],
        "the joined box, drawn from the parts of the take it is made of"
    );
    assert_eq!(list["parts"][0]["peaks"], json!("/work/take.peaks"));
    // ...and its box names it by its own id, as a take's names the take.
    let clips = props["clips"].as_array().expect("clips");
    assert!(
        clips.chunks(7).any(|c| c[0] == json!("12") && c[6] == made),
        "the joined box names the join: {clips:?}"
    );

    let second = editor.event(
        &event(40, 2, 0, "join", vec![json!("12"), json!("14")]),
        first.version,
    );
    let [minted] = second.minted.as_slice() else {
        panic!("the second join mints: {:?}", second.minted);
    };
    assert_ne!(
        minted["id"], made,
        "a new object, not the first join edited"
    );
    let parts = minted["location"]["parts"]
        .as_array()
        .unwrap_or_else(|| panic!("segments in {minted}"));
    assert_eq!(
        parts.len(),
        3,
        "the first join's two spans, then the take's"
    );
    assert!(
        parts.iter().all(|p| p["source"]["source"] == json!(1)),
        "every segment names the take, none the first join: {parts:?}"
    );
}

/// **A move is applied, recorded with its inverse and acknowledged**, and
/// the inverse puts the multitrack back.
#[test]
fn a_move_reaches_the_multitrack_and_its_inverse_puts_it_back() {
    let mut ed = editor();
    let moved = boxes(&[("12", "10", 2.0), ("13", "10", 4.0), ("22", "20", 0.0)]);
    let out = ed.event(&event(40, 5, 1, "clips", moved), 1);
    assert_eq!(out.turn, Kind::Route);
    assert!(out.changed);
    assert_eq!(out.version, 2);
    assert_eq!(position(&ed), 2.0);
    assert_eq!(
        out.answer,
        Some(Answer::Ack {
            seq: 5,
            doc_version: 2,
            reason: None
        })
    );
    let record = out.record.expect("recorded");
    assert_eq!(record.legs.len(), 1, "one box moved");
    assert!(ed.apply(&record.legs[0].backward).applied);
    assert_eq!(position(&ed), 0.0);
    assert!(ed.apply(&record.legs[0].forward["edit"]).applied);
    assert_eq!(position(&ed), 2.0);
}

/// **A box dragged over another is answered with the crossfade**: the hand
/// drew the move, and the owner tells the window what follows from it --
/// the fade envelopes of both boxes, stretched over the overlap -- which
/// no gesture on the box draws. The longer the overlap, the longer the
/// crossfade.
#[test]
fn a_box_dragged_over_another_is_answered_with_the_crossfade() {
    let fades_of = |props: &Value, name: &str| -> Vec<f64> {
        props["points"]
            .as_array()
            .unwrap()
            .chunks(5)
            .filter(|p| p[0] == json!(name))
            .map(|p| p[1].as_f64().unwrap())
            .collect()
    };
    for (at, overlap) in [(3.0, 1.0), (3.5, 1.5)] {
        let mut ed = editor();
        // 12 is two seconds long, and 13 starts at four: 12 at three
        // overlaps it by one second, at three and a half by one and a half.
        let moved = boxes(&[("12", "10", at), ("13", "10", 4.0), ("22", "20", 0.0)]);
        let out = ed.event(&event(40, 5, 1, "clips", moved), 1);
        let Some(Answer::Push { corrections, .. }) = out.answer else {
            panic!("the crossfade is told: {:?}", out.answer);
        };
        assert_eq!(corrections[0].widget, 40);
        let props = &corrections[0].props;
        // 12 fades out over the overlap, from where 13 starts to its end...
        let twelve = fades_of(props, "fade:12");
        assert!(
            (twelve[3] - twelve[2] - overlap * SR).abs() < 1.0,
            "{twelve:?}"
        );
        // ...and 13 fades in over the same span.
        let thirteen = fades_of(props, "fade:13");
        assert!(
            (thirteen[1] - thirteen[0] - overlap * SR).abs() < 1.0,
            "{thirteen:?}"
        );
    }
}

/// **Snap to grid is the window's switch**, from G or the View menu: no
/// edit, and the multitrack is told which way it now is.
#[test]
fn the_snap_to_grid_switch_is_the_window_s_verb() {
    let mut ed = editor();
    assert!(ed.snap(), "on unless turned off");
    let menu = event(39, 6, 1, crate::turn::MENU, vec![json!("snap")]);
    let out = ed.event(&menu, 1);
    assert!(!ed.snap());
    assert!(!out.changed && out.record.is_none(), "no edit");
    let Some(Answer::Push { corrections, .. }) = out.answer else {
        panic!("the window is told: {:?}", out.answer);
    };
    assert_eq!(corrections[0].props["grid_snap"], json!(false));
}

/// **The grid is chosen by a verb of the window**, from its View menu or the
/// chooser of its toolbar: no edit, told to the multitrack, and read back as
/// the choice in force. A step only a script asks for is none of them.
#[test]
fn the_grid_is_the_windows_choice() {
    let mut ed = editor();
    let chosen = |ed: &MultitrackEditor| -> Vec<&str> {
        crate::grid::VERBS
            .iter()
            .map(|(verb, ..)| *verb)
            .filter(|verb| ed.actions(false, false, None)[verb].checked == Some(true))
            .collect()
    };
    assert_eq!(chosen(&ed), ["grid_sixteenth"]);
    let out = ed.event(&event(39, 6, 1, "grid_eighth_triplet", vec![]), 1);
    assert_eq!(ed.grid(), 1.0 / 3.0);
    assert!(!out.changed && out.record.is_none(), "no edit");
    let Some(Answer::Push { corrections, .. }) = out.answer else {
        panic!("the window is told: {:?}", out.answer);
    };
    assert_eq!(corrections[0].props["grid"], json!(1.0 / 3.0));
    assert_eq!(chosen(&ed), ["grid_eighth_triplet"]);
    ed.set_grid(1.5);
    assert!(chosen(&ed).is_empty());
}

/// **The window's crossfade verb is an edit of the multitrack's
/// defaults** -- recorded, undone -- and it acts on the edits that follow:
/// the overlap a move made while it was on keeps the crossfade the move
/// wrote into its fades, and a move made while it is off makes none, though
/// one that is there goes when its boxes part. The
/// state is the document's: the verb arrives here from the Edit menu, and
/// a client sets the same default through `Multitrack.crossfade` with no
/// window at all.
#[test]
fn the_crossfade_switch_acts_on_the_edits_that_follow() {
    let mut ed = editor();
    let fade_out = |ed: &MultitrackEditor, id: u64| {
        let multitrack = ed.multitrack();
        let (_, _, region) = multitrack.locate(NodeId(id)).unwrap();
        region.fade_out.clone()
    };
    let over = boxes(&[("12", "10", 3.0), ("13", "10", 4.0), ("22", "20", 0.0)]);
    let moved = ed.event(&event(40, 5, 1, "clips", over), 1);
    assert!(ed.multitrack().defaults.crossfade, "on unless turned off");
    let legs = moved.record.expect("the move is recorded").legs;
    assert!(legs.len() > 1, "the move and its crossfade are one entry");
    let crossed = fade_out(&ed, 12).expect("the move wrote the crossfade");
    assert!(crossed.crossfade && crossed.length.get() > 0.5);

    let menu = event(39, 6, 2, crate::turn::MENU, vec![json!("overlap_layer")]);
    let out = ed.event(&menu, 2);
    assert!(!ed.multitrack().defaults.crossfade);
    assert!(out.changed);
    let record = out.record.expect("recorded, so it can be undone");
    assert_eq!(
        fade_out(&ed, 12),
        Some(crossed),
        "turning it off changes no region"
    );
    let apart = boxes(&[("12", "10", 9.0), ("13", "10", 4.0), ("22", "20", 0.0)]);
    ed.event(&event(40, 7, 3, "clips", apart), 3);
    assert_eq!(fade_out(&ed, 12), None, "gone with its overlap");
    let over = boxes(&[("12", "10", 3.0), ("13", "10", 4.0), ("22", "20", 0.0)]);
    ed.event(&event(40, 8, 4, "clips", over), 4);
    assert_eq!(fade_out(&ed, 12), None, "off, a move makes none");
    assert!(ed.apply(&record.legs[0].backward).applied);
    assert!(ed.multitrack().defaults.crossfade, "undone");
}

/// **The automatic fades are the multitrack's default**: the switch is an
/// edit, undone as one, and a new multitrack starts with the length the
/// reader chose, which one with work in it does not take.
#[test]
fn the_automatic_fades_are_the_multitrack_s_default() {
    let length = |ed: &MultitrackEditor| {
        let fade = ed.multitrack().defaults.fade.clone();
        fade.map(|f| f.length.get())
    };
    let mut ed = editor();
    let start = length(&ed);
    assert_eq!(start, Some(clausters_document::multitrack::DEFAULT_FADE));
    let menu = |seq| event(39, seq, 1, crate::turn::MENU, vec![json!("auto_fades")]);
    let out = ed.event(&menu(1), 1);
    assert_eq!(length(&ed), None);
    let record = out.record.expect("an edit");
    assert!(ed.apply(&record.legs[0].backward).applied);
    assert_eq!(length(&ed), start, "undone");

    ed.set_new_fade(40.0);
    assert_eq!(
        length(&ed),
        start,
        "a multitrack with work in it keeps its own"
    );
    ed.event(&menu(2), 2);
    assert_eq!(length(&ed), None);
    let saved = serde_json::to_value(&*ed.multitrack()).expect("written");
    let read: Multitrack = serde_json::from_value(saved).expect("read back");
    *ed.multitrack() = read;
    ed.event(&menu(3), 3);
    assert_eq!(
        length(&ed),
        start,
        "turned off, saved, opened and turned on, still its own"
    );
    ed.replace_document_binding();
    ed.set_checkpoint(Some(ed.document_snapshot()));
    assert_eq!(
        length(&ed),
        Some(0.04),
        "a new one starts with what was chosen"
    );
    ed.set_new_fade(0.0);
    assert_eq!(
        length(&ed),
        None,
        "and follows the choice until it is touched"
    );
    assert!(!ed.unsaved_contents(), "which is no work of anybody's");
    ed.file_mut().path = Some("empty.json".into());
    ed.set_new_fade(40.0);
    assert_eq!(length(&ed), None, "one with a file keeps the file's");
    ed.set_new_fade(0.0);
    ed.event(&menu(4), 4);
    assert_eq!(
        length(&ed),
        start,
        "turned on with none chosen, the default's"
    );
}

/// **The real-time stretch's verbs are an edit of the multitrack's
/// defaults**: the grains chosen from the Region menu are recorded and
/// undone, and choosing what holds records nothing.
#[test]
fn the_real_time_stretch_is_the_multitrack_s_default() {
    use clausters_document::multitrack::RealTimeStretch;
    let mut ed = editor();
    assert_eq!(
        ed.multitrack().defaults.real_time_stretch,
        RealTimeStretch::Vocoder
    );
    let menu = |tag: &str, id| event(39, id, id, crate::turn::MENU, vec![json!(tag)]);
    let out = ed.event(&menu("stretch_wsola", 2), 2);
    assert_eq!(
        ed.multitrack().defaults.real_time_stretch,
        RealTimeStretch::Wsola
    );
    let record = out.record.expect("recorded, so it can be undone");
    let again = ed.event(&menu("stretch_wsola", 3), 3);
    assert!(again.record.is_none(), "what holds is no edit");
    assert!(ed.apply(&record.legs[0].backward).applied);
    assert_eq!(
        ed.multitrack().defaults.real_time_stretch,
        RealTimeStretch::Vocoder,
        "undone"
    );
}

/// A report of what already holds is not an edit: nothing recorded, the
/// version unmoved, and the stamp still answered.
#[test]
fn a_report_of_what_holds_is_not_an_edit() {
    let mut ed = editor();
    let held = boxes(&[("12", "10", 0.0), ("13", "10", 4.0), ("22", "20", 0.0)]);
    let out = ed.event(&event(40, 3, 1, "clips", held), 1);
    assert!(!out.changed && out.record.is_none());
    assert_eq!(out.version, 1);
    assert!(matches!(out.answer, Some(Answer::Ack { seq: 3, .. })));
}

/// **The position cursor is kept in seconds, told, and is not an edit.**
/// **The multitrack's time ruler counts in the window's unit**: bars and
/// beats at first, over the multitrack and facing it; a ruler verb is the
/// window's, corrects the strip and the multitrack, and records nothing.
#[test]
fn the_ruler_counts_in_the_unit_the_window_chooses() {
    let mut ed = editor();
    let window = ed.window(40, 41);
    let ruler = &crate::panels::work_in(&window).unwrap()["children"][0];
    assert_eq!(
        ruler["id"], 41,
        "the ruler over the tracks, the dock's work"
    );
    assert_eq!(ruler["axes"]["x"]["unit"], "beats", "{window}");
    assert_eq!(ruler["axes"]["x"]["dir"], "down", "facing the multitrack");
    assert_eq!(
        ed.actions(false, false, None)["ruler_beats"].checked,
        Some(true)
    );
    let out = ed.event(&event(39, 2, 1, "ruler_samples", vec![]), 1);
    assert!(!out.changed, "the window's, no edit");
    let told = serde_json::to_string(&out.answer).unwrap();
    assert!(told.contains("\"ruler\":\"samples\""), "{told}");
    assert!(told.contains("\"ruler_strip\":false"), "{told}");
    assert_eq!(
        ed.actions(false, false, None)["ruler_samples"].checked,
        Some(true)
    );
}

/// **The overview stands over the ruler once the window shows it**, the
/// window's own and no edit.
#[test]
fn the_overview_stands_over_the_ruler_once_it_is_shown() {
    let mut ed = editor();
    ed.dialogs.ids = [("overview".to_string(), 50)].into();
    let ids = |ed: &mut MultitrackEditor| {
        let window = ed.window(40, 41);
        let work = crate::panels::work_in(&window).unwrap()["children"].clone();
        let work = work.as_array().unwrap().iter();
        work.map(|c| c["id"].as_i64().unwrap()).collect::<Vec<_>>()
    };
    assert_eq!(ids(&mut ed), [41, 40]);
    let out = ed.event(&event(39, 2, 1, "overview", vec![]), 1);
    assert!(out.restructure, "drawn again");
    assert!(!out.changed && out.record.is_none(), "no edit");
    assert_eq!(ids(&mut ed), [50, 41, 40]);
    assert_eq!(
        ed.actions(false, false, None)["overview"].checked,
        Some(true)
    );
}

/// **The views follow the playing cursor as the window chooses**: not
/// at all at first; a follow verb is the window's, states the mode on
/// the strip the host moves the views by, and records nothing.
#[test]
fn the_views_follow_the_cursor_as_the_window_chooses() {
    let mut ed = editor();
    let window = ed.window(40, 41);
    let ruler = &crate::panels::work_in(&window).unwrap()["children"][0];
    assert_eq!(ruler["axes"]["x"]["follow"], "off", "{window}");
    assert_eq!(
        ed.actions(false, false, None)["follow_off"].checked,
        Some(true)
    );
    let out = ed.event(&event(39, 2, 1, "follow_continuous", vec![]), 1);
    assert!(
        !out.changed && out.record.is_none(),
        "the window's, no edit"
    );
    let told = serde_json::to_string(&out.answer).unwrap();
    assert!(told.contains("\"widget\":41"), "{told}");
    assert!(told.contains("\"follow\":\"continuous\""), "{told}");
    assert_eq!(
        ed.actions(false, false, None)["follow_continuous"].checked,
        Some(true)
    );
    assert_eq!(
        ed.actions(false, false, None)["follow_off"].checked,
        Some(false)
    );
}

#[test]
fn a_locate_places_the_cursor_and_edits_nothing() {
    let mut ed = editor();
    let out = ed.event(&event(41, 2, 1, "locate", vec![json!(4.0 * SR)]), 1);
    assert_eq!(out.locate, Some(4.0));
    assert_eq!(ed.cursor(), 4.0);
    assert!(!out.changed);
    let mut ruler = ed.props(41);
    for counted in ["tempo_map", "bars", "meter_map"] {
        assert!(ruler.remove(counted).is_some(), "{counted}");
    }
    assert_eq!(
        ruler.remove("changes"),
        Some(json!([0.0, "60", "implied", 0, 0.0, "4/4", "implied", 0])),
        "what it counts by with nothing stated"
    );
    assert_eq!(
        Value::Object(ruler),
        json!({ "cursor": 4.0 * SR, "ruler": "beats", "follow": "off", "markers": [], "spans": [],
                "punch": [] }),
        "the ruler reports the editor's own copy, and what the multitrack names"
    );
}

/// **A box of samples is drawn as either of the audio editor's pictures
/// of its take**: the View menu's two verbs set the window's `view`,
/// which edits nothing, and the menu shows which is on.
#[test]
fn the_view_menu_draws_the_boxes_of_samples_as_waveforms_or_spectrograms() {
    let mut ed = editor();
    assert_eq!(ed.picture(40)["view"], "trace");
    let out = ed.event(&event(39, 2, 1, VIEW_SPECTROGRAM_VERB, vec![]), 1);
    assert!(!out.changed && out.record.is_none());
    assert_eq!(ed.picture(40)["view"], "spectrogram");
    let told = serde_json::to_value(&out.answer).unwrap();
    assert!(told.to_string().contains("spectrogram"), "{told}");
    let actions = ed.actions(false, false, None);
    assert!(actions[VIEW_SPECTROGRAM_VERB].checked == Some(true));
    assert!(actions[VIEW_WAVE_VERB].checked == Some(false));
    ed.event(&event(39, 3, 1, VIEW_WAVE_VERB, vec![]), 1);
    assert_eq!(ed.picture(40)["view"], "trace");
}

/// **A window defined again draws what the corrections said**: its
/// multitrack carries the window's own props (the folders' toggles,
/// the picture of the boxes), so a panel shown keeps them.
#[test]
fn a_window_defined_again_keeps_the_fold_toggles_and_the_view() {
    fn find(def: &Value, id: i64) -> Option<&Value> {
        if def["id"].as_i64() == Some(id) {
            return Some(def);
        }
        def.get("children")?
            .as_array()?
            .iter()
            .find_map(|c| find(c, id))
    }
    let mut ed = editor();
    ed.event(&event(39, 2, 1, VIEW_SPECTROGRAM_VERB, vec![]), 1);
    let def = ed.window(40, 41);
    let multitrack = find(&def, 40).expect("the multitrack in the window");
    for (key, value) in ed.picture(40) {
        if ["view", "folded", "fx_ports", "sel_start", "sel_len"].contains(&key.as_str()) {
            assert_eq!(multitrack[&key], value, "{key}");
        }
    }
    assert_eq!(multitrack["view"], "spectrogram");
    assert!(multitrack.get("folded").is_some());
}

/// **A selection let go puts the position cursor at its start**, the
/// window told, and asks a loop in progress to follow it with the head
/// placed in it; a sweep still moving asks only the loop.
#[test]
fn a_selection_let_go_puts_the_cursor_at_its_start() {
    let mut ed = editor();
    let moving = ed.event(
        &event(40, 2, 1, "selection", vec![json!(2.0 * SR), json!(SR)]),
        1,
    );
    assert_eq!(moving.follow, Some(false));
    assert_eq!(moving.locate, None, "the cursor stays while it sweeps");
    let let_go = ed.event(
        &event(
            40,
            3,
            1,
            "selection",
            vec![json!(2.0 * SR), json!(SR), json!(true)],
        ),
        1,
    );
    assert_eq!(let_go.follow, Some(true));
    assert_eq!(let_go.locate, Some(2.0));
    assert_eq!(ed.cursor(), 2.0);
    assert_eq!(ed.range(), Some((2.0, 3.0)));
    let told = serde_json::to_value(&let_go.answer).unwrap();
    assert!(
        told.to_string().contains("\"cursor\""),
        "the window is told: {told}"
    );
}

/// **An edit made against a picture that is gone is refused**, and the
/// multitrack's props go back with the reason.
#[test]
fn an_overtaken_edit_is_handed_the_picture_back() {
    let mut ed = editor();
    // The version moved to 3 by a route no event of this view took.
    let moved = boxes(&[("12", "10", 2.0), ("13", "10", 4.0), ("22", "20", 0.0)]);
    let out = ed.event(&event(40, 4, 2, "clips", moved), 3);
    assert_eq!(out.turn, Kind::Stale);
    assert_eq!(position(&ed), 0.0, "not applied");
    match out.answer {
        Some(Answer::Push {
            seq,
            reason,
            corrections,
            ..
        }) => {
            assert_eq!(seq, 4);
            assert!(reason.is_some());
            assert_eq!(corrections[0].widget, 40);
            assert!(corrections[0].props.get("clips").is_some());
        }
        other => panic!("a push, not {other:?}"),
    }
}

/// An undo is the window's, and the caller walks it.
#[test]
fn a_step_is_handed_to_the_caller() {
    let mut ed = editor();
    let out = ed.event(&event(39, 9, 1, "undo", vec![]), 1);
    assert_eq!((out.turn, out.seq, out.redo), (Kind::Step, 9, false));
    assert!(
        ed.event(&event(77, 1, 1, "clips", vec![]), 1).turn == Kind::Nothing,
        "a widget this editor did not draw"
    );
}

/// **A name the host minted is answered with the one the multitrack kept**, and
/// a multitrack whose names the host already has is answered with nothing.
#[test]
fn a_minted_name_is_answered_with_the_picture() {
    let mut ed = editor();
    assert_eq!(ed.settle(1), Answer::Silent);
    let split = vec![
        json!("12"),
        json!("10"),
        json!(0.0),
        json!(SR),
        json!(0.0),
        json!(""),
        json!(7),
        json!("12 2"),
        json!("10"),
        json!(SR),
        json!(SR),
        json!(0.0),
        json!(""),
        json!(7),
    ]
    .into_iter()
    .chain(boxes(&[("13", "10", 4.0), ("22", "20", 0.0)]))
    .collect();
    let out = ed.event(&event(40, 6, 1, "clips", split), 1);
    assert!(out.changed);
    assert!(
        matches!(ed.settle(out.version), Answer::Push { seq: 0, .. }),
        "the new box's id goes back"
    );
    assert_eq!(ed.settle(out.version), Answer::Silent, "and only once");
}

/// The JSON door reaches the same verbs.
#[test]
fn the_door_reaches_the_verbs() {
    let mut ed = editor();
    let out: Value = serde_json::from_str(&call_json(
        &mut ed,
        &json!({"verb": "event", "addr": "/gui_event",
                "args": [41, 2, 1, "locate", 96000.0], "version": 1})
        .to_string(),
    ))
    .unwrap();
    assert_eq!(out["locate"], json!(2.0));
    assert_eq!(out["turn"], json!("route"));
    let ack: Value =
        serde_json::from_str(&call_json(&mut ed, r#"{"verb": "announce", "version": 4}"#)).unwrap();
    assert_eq!(ack["answer"], json!("ack"));
    assert_eq!(ack["docVersion"], json!(4));
    assert_eq!(call_json(&mut ed, r#"{"verb": "nope"}"#), "{}");
}

fn with_controls() -> MultitrackEditor {
    let mut ed = editor();
    ed.set_controls(Some(TransportIds {
        row: 0,
        rewind: 50,
        play: 51,
        stop: 52,
    }));
    ed
}

/// **The transport row's buttons are the editor's**, and each is one verb:
/// play/pause toggles, stop goes back to the mark.
#[test]
fn the_buttons_are_the_transport_verbs() {
    let mut ed = with_controls();
    ed.set_cursor(3.0);
    let play = ed.event(&event(51, 7, 1, "click", vec![]), 1);
    assert_eq!(
        play.transport,
        Some(TransportVerb::Toggle { looping: false })
    );
    assert!(matches!(play.answer, Some(Answer::Ack { seq: 7, .. })));
    let stop = ed.event(&event(52, 8, 1, "click", vec![]), 1);
    assert_eq!(stop.transport, Some(TransportVerb::Stop { mark: 3.0 }));
    assert!(
        ed.event(&event(51, 9, 1, "press", vec![]), 1)
            .transport
            .is_none(),
        "a press is not a click"
    );
}

/// **The menu's entries are the window's verbs**: a pick reported as
/// `"menu" <verb>` is read as the verb, so Pause and Stop do what the
/// transport row's buttons do, and a close from the menu is a close.
#[test]
fn the_menu_s_entries_are_the_window_s_verbs() {
    let mut ed = editor();
    ed.set_cursor(3.0);
    let menu = |verb: &str| event(39, 5, 1, crate::turn::MENU, vec![json!(verb)]);
    assert_eq!(
        ed.event(&menu("pause"), 1).transport,
        Some(TransportVerb::Toggle { looping: false })
    );
    assert_eq!(
        ed.event(&menu("stop"), 1).transport,
        Some(TransportVerb::Stop { mark: 3.0 })
    );
    assert_eq!(
        ed.event(&menu(STOP_AT_END_VERB), 1).transport,
        Some(TransportVerb::StopAtEnd)
    );
    // ...and the key, which reaches the window as the bare verb
    assert_eq!(
        ed.event(&event(39, 6, 1, STOP_AT_END_VERB, vec![]), 1)
            .transport,
        Some(TransportVerb::StopAtEnd)
    );
    assert!(ed.event(&menu(crate::closing::VERB), 1).close);
    // a widget's own `menu` is not the window's
    assert!(
        ed.event(&event(40, 6, 1, crate::turn::MENU, vec![json!("stop")]), 1)
            .transport
            .is_none()
    );
}

/// **A Save with no file asks where**: an untitled multitrack's Save opens
/// the Save as form, whose `OK` names the path the holder writes; a
/// multitrack with a file is saved at once, and a read-only window saves
/// nothing and says so.
#[test]
fn an_untitled_save_opens_the_save_as_form() {
    let mut ed = editor();
    let ids: crate::forms::Ids = dialogs::names()
        .into_iter()
        .enumerate()
        .map(|(k, name)| (name, 60 + k as i32))
        .collect();
    ed.set_dialogs(ids.clone());
    ed.set_saves(true);
    ed.set_untitled(true);
    let window = ed.window(40, 41);
    let held = &window["children"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == ids["file"])
        .expect("the window holds the dialogs");
    assert_eq!(held["type"], "file_dialog");
    assert!(held.get("open").is_none(), "closed");
    assert!(
        window["menu"].to_string().contains("save_as"),
        "File has Save as"
    );
    let shown = ed.event(&event(39, 1, 1, SAVE_VERB, vec![]), 1);
    assert!(!shown.save, "nothing written yet");
    let Some(Answer::Push { corrections, .. }) = shown.answer else {
        panic!("the form shown: {:?}", shown.answer)
    };
    assert!(
        corrections
            .iter()
            .any(|c| c.widget == i64::from(ids["file"]) && c.props["open"] == 1),
        "the host's file dialog is up: {corrections:?}"
    );
    let accepted = ed.event(
        &event(
            i64::from(ids["file"]),
            3,
            1,
            "chosen",
            vec![json!("Multitrack"), json!("/songs/a.json")],
        ),
        1,
    );
    assert_eq!(accepted.save_as.as_deref(), Some("/songs/a.json"));
    // with a file, Save writes at once
    ed.set_untitled(false);
    assert!(ed.event(&event(39, 4, 1, SAVE_VERB, vec![]), 1).save);
    // Save as asks again, on the file the multitrack is saved to
    ed.file_mut().path = Some("/songs/a.json".into());
    let again = ed.event(&event(39, 5, 1, SAVE_AS_VERB, vec![]), 1);
    let Some(Answer::Push { corrections, .. }) = again.answer else {
        panic!("the form shown: {:?}", again.answer)
    };
    let props = json!(corrections.iter().map(|c| &c.props).collect::<Vec<_>>()).to_string();
    assert!(props.contains("/songs/a.json"), "{props}");
    // a read-only window writes nothing
    ed.set_saves(false);
    let refused = ed.event(&event(39, 6, 1, SAVE_VERB, vec![]), 1);
    assert!(!refused.save);
}

/// **A curve shown from the context menu is an edit**: the `shown` report
/// is read into the multitrack's own verb, and it is recorded so an undo
/// hides it again.
#[test]
fn a_curve_shown_from_the_menu_is_recorded() {
    use clausters_document::Opaque;
    use clausters_document::multitrack::Automation;
    let mut ed = editor();
    ed.multitrack().tracks[0]
        .automation
        .push(Automation::new(NodeId(30), Opaque(json!({"port": "gain"}))));
    let out = ed.event(&event(40, 7, 1, "shown", vec![json!("30"), json!(1)]), 1);
    let record = out.record.expect("recorded");
    assert_eq!(record.label, "show a curve");
    assert!(ed.multitrack().automation(NodeId(30)).unwrap().visible);
}

/// **A curve asked for by its owner and port from the menu** is one edit
/// of the multitrack, recorded as adding a curve, and the window is told
/// which port it drives.
#[test]
fn a_curve_asked_for_from_the_menu_is_recorded() {
    let mut ed = editor();
    let track = ed.multitrack().tracks[0].id.0.to_string();
    ed.multitrack().tracks[0].pan = 0.25;
    let out = ed.event(
        &event(40, 7, 1, "curve", vec![json!(track), json!("pan")]),
        1,
    );
    let record = out.record.expect("recorded");
    assert_eq!(record.label, "add a curve");
    let curve = ed.multitrack().tracks[0].automation[0].clone();
    assert_eq!(curve.target.0["port"], json!("pan"));
    assert!(
        curve.points.iter().all(|p| p.value == 0.25),
        "at the pan it had"
    );
}

/// **Rewind puts the mark at the top**, cues the transport there, and tells
/// the host where the cursor now is.
#[test]
fn rewind_puts_the_mark_at_the_top() {
    let mut ed = with_controls();
    ed.set_cursor(12.0);
    let out = ed.event(&event(50, 4, 1, "click", vec![]), 1);
    assert_eq!(ed.cursor(), 0.0);
    assert_eq!(out.cursor, Some(0.0));
    assert_eq!(out.transport, Some(TransportVerb::Cue { secs: 0.0 }));
    match out.answer {
        Some(Answer::Push { corrections, .. }) => {
            assert_eq!(corrections[0].widget, 40);
            assert_eq!(corrections[0].props, json!({ "cursor": 0.0 }));
        }
        other => panic!("a push, not {other:?}"),
    }
    assert_eq!(
        ed.rewind(1).transport,
        Some(TransportVerb::Cue { secs: 0.0 })
    );
}

/// **The space bar is the window's play/stop**, whatever is under the
/// pointer, and a stop goes back to the position cursor.
/// **A track's own menu offers what is that track's to do whatever is held**:
/// the window's verb needs a box, a track in a folder or a folder held, and
/// the entry that names a track does not.
#[test]
fn a_track_s_own_menu_asks_for_nothing_held() {
    let ed = editor();
    let actions = ed.actions(false, false, None);
    for verb in [
        "freeze",
        "unfreeze",
        "set_folder",
        "folder_sum",
        "folder_view",
        "measure_sum",
    ] {
        assert!(!actions[verb].enabled, "{verb}: nothing is held");
        assert!(actions[format!("{verb}:").as_str()].enabled, "{verb}:");
    }
}

/// **A verb with nothing to act on is refused with why**, and the host may
/// offer it over what its own hand holds: Split, Join, Copy, Cut and Delete
/// with no box held. An area is something to copy and to delete, and a track
/// something to delete.
#[test]
fn a_verb_with_nothing_held_is_refused() {
    let mut ed = editor();
    let refused = |ed: &MultitrackEditor| -> Vec<&'static str> {
        let actions = ed.actions(false, false, None);
        ["split", "join", "copy", "cut", "delete"]
            .into_iter()
            .filter(|verb| {
                let state = &actions[verb];
                assert_eq!(state.unselected, !state.enabled, "{verb}");
                assert_eq!(state.reason.is_some(), !state.enabled, "{verb}");
                !state.enabled
            })
            .collect()
    };
    assert_eq!(refused(&ed), ["split", "join", "copy", "cut", "delete"]);
    ed.held_by_header = vec![NodeId(10)];
    assert_eq!(refused(&ed), ["split", "join", "copy", "cut"]);
    ed.held_by_header.clear();
    ed.range = Some((1.0, 2.0));
    assert_eq!(refused(&ed), ["split", "join"]);
    ed.held = vec![NodeId(12)];
    assert!(refused(&ed).is_empty());
}

/// **The copy is what is held after a duplicate**, and the window is told:
/// a second one follows on from it, so two of one box are three boxes at
/// three starts. Regions a script names leave the hold as it is.
#[test]
fn a_duplicate_holds_its_copy_and_a_second_one_follows_it() {
    let mut ed = editor();
    let starts = |ed: &MultitrackEditor| {
        let mt = ed.multitrack();
        let mut at: Vec<f64> = mt.tracks[0].take_lanes[0]
            .regions
            .iter()
            .map(|r| r.position.0)
            .collect();
        at.sort_by(f64::total_cmp);
        at
    };
    ed.multitrack().tracks[0].take_lanes[0]
        .regions
        .retain(|r| r.id == NodeId(13));
    let (first, length) = {
        let mt = ed.multitrack();
        let r = &mt.tracks[0].take_lanes[0].regions[0];
        (r.position.0, r.length.0)
    };
    ed.held = vec![NodeId(13)];
    for seq in 1..=2 {
        let before = ed.held.clone();
        let out = ed.event(&event(39, seq, seq, "duplicate", vec![]), seq);
        assert!(out.record.is_some(), "{:?}", out.answer);
        assert_eq!(ed.held.len(), 1);
        assert_ne!(ed.held, before, "the copy is held");
        // the window is told once it has the box, and not before
        let early = serde_json::to_value(&out.answer).unwrap().to_string();
        assert!(!early.contains("\"selected\""), "{early}");
        let Answer::Push { corrections, .. } = ed.settle(out.version) else {
            panic!("the copy goes to the window");
        };
        let name = ed.held[0].0.to_string();
        let has = |c: &Correction| {
            c.props["clips"]
                .as_array()
                .is_some_and(|c| c.contains(&json!(name)))
        };
        let boxes = corrections.iter().position(has).expect("its box");
        let hold = corrections
            .iter()
            .position(|c| c.props["selected"] == json!([name]));
        assert!(hold.expect("its hold") > boxes);
    }
    assert_eq!(starts(&ed), [first, first + length, first + 2.0 * length]);
}

/// **A file closed takes with it what the window showed of its own**: the
/// cursor at the start, no range and nothing held, and the window told.
#[test]
fn a_file_closed_leaves_no_cursor_and_nothing_held() {
    let mut ed = editor();
    ed.event(&event(41, 2, 1, "locate", vec![json!(4.0 * SR)]), 1);
    ed.held = vec![NodeId(12)];
    ed.held_by_header = vec![NodeId(10)];
    ed.range = Some((1.0, 2.0));
    let Answer::Push { corrections, .. } = ed.let_go_presentation(2) else {
        panic!("the window is told");
    };
    assert_eq!(corrections[0].widget, 40);
    assert_eq!(
        corrections[0].props,
        json!({"cursor": 0.0, "selected": [], "held_tracks": [], "held_curves": [], "sel_start": 0, "sel_len": 0})
    );
    assert_eq!((ed.cursor(), ed.range()), (0.0, None));
    assert!(ed.held.is_empty() && ed.held_tracks().is_empty());
}

/// **Meters read from other buses are a change of the picture**, which is
/// what has the window composed again: a strip as wide as a box moved onto
/// its track is made again on buses of its own.
#[test]
fn meters_on_other_buses_are_told() {
    let mut ed = editor();
    let meter = |bus| crate::multitrack::Meter {
        track: 10,
        bus,
        channels: 2,
    };
    assert!(ed.set_meters(vec![meter(20)]));
    assert!(!ed.set_meters(vec![meter(20)]), "the same ones");
    assert!(ed.set_meters(vec![meter(28)]));
    assert_eq!(ed.picture(40)["meters"][1], 28);
}

/// **A folder that does not sum owns no chain**: it has no strip for one to
/// work on.
#[test]
fn a_folder_with_no_strip_is_offered_no_chain() {
    use clausters_document::multitrack::ChainOwner;
    let mut ed = editor();
    let owners = |ed: &MultitrackEditor| -> Vec<ChainOwner> {
        ed.chain_owners().into_iter().map(|(_, o)| o).collect()
    };
    let tracks = [10, 20].map(|id| ChainOwner::Track(NodeId(id)));
    assert_eq!(owners(&ed), [ChainOwner::Master, tracks[0], tracks[1]]);
    ed.held_by_header = vec![NodeId(20)];
    ed.event(
        &event(39, 1, 1, super::mixer_panel::MAKE_FOLDER_VERB, vec![]),
        1,
    );
    let folder = ed
        .multitrack()
        .tracks
        .iter()
        .find(|t| t.is_folder())
        .map(|t| t.id)
        .expect("a folder");
    assert!(!owners(&ed).contains(&ChainOwner::Track(folder)));
    assert_eq!(owners(&ed).len(), 3);
}

/// **The Play button plays the pass the space bar does**: with the loop
/// turned on while stopped, one that loops.
#[test]
fn the_play_button_reads_the_loop_switch() {
    let mut ed = editor();
    ed.event(&event(39, 1, 1, LOOP_KEY, vec![json!(1)]), 1);
    let looped = Some(TransportVerb::Toggle { looping: true });
    assert_eq!(ed.toggle(1).transport, looped);
    let picked = ed.event(&event(39, 2, 1, PAUSE_VERB, vec![]), 1);
    assert_eq!(picked.transport, looped);
}

#[test]
fn the_space_bar_plays_and_stops() {
    let mut ed = editor();
    let out = ed.event(&event(39, 2, 1, PLAY_KEY, vec![]), 1);
    assert_eq!(
        out.transport,
        Some(TransportVerb::PlayStop {
            mark: 0.0,
            range: None,
            looping: false
        })
    );
    assert!(matches!(out.answer, Some(Answer::Ack { seq: 2, .. })));
}

/// The editor with track 10's `port` under a curve, and its parameter's id.
fn under_curve(port: &str) -> (MultitrackEditor, i64) {
    let ed = editor();
    let mut curve = clausters_document::multitrack::Automation::new(
        NodeId(900),
        clausters_document::Opaque(json!({ "port": port })),
    );
    curve.points = vec![clausters_document::Point {
        at: clausters_document::timebase::Second(0.0),
        value: 0.0,
        data: clausters_document::Opaque::none(),
    }];
    ed.multitrack().tracks[0].automation.push(curve);
    let id = ed.parameter(&format!("track/10/{port}"));
    (ed, i64::from(id))
}

/// **A hand on a control over a curve is heard and never written**: it asks
/// the playback to hold the parameter, and nothing reaches the history.
#[test]
fn a_hand_held_parameter_is_no_edit() {
    let (mut ed, id) = under_curve("gain");
    let before = ed.multitrack().clone();
    let parameter = || "track/10/gain".parse().unwrap();
    ed.event(&event(id, 2, 1, "begin", vec![json!(7)]), 1);
    let held = ed.event(&event(id, 3, 1, "0.5", vec![json!(0.5)]), 1);
    assert_eq!(
        held.hold.as_deref(),
        Some(&Held {
            parameter: parameter(),
            value: Some(0.5),
            latch: false,
        })
    );
    assert!(!held.changed && held.record.is_none());
    let gone = ed.event(&event(id, 4, 1, "end", vec![json!(7)]), 1);
    assert_eq!(
        gone.hold.as_deref(),
        Some(&Held {
            parameter: parameter(),
            value: None,
            latch: false,
        })
    );
    assert_eq!(*ed.multitrack(), before);
}

/// **A click on a switch a curve drives is latched**: a hold that latches,
/// and no edit.
#[test]
fn a_switch_over_a_curve_is_latched_and_no_edit() {
    let (mut ed, id) = under_curve("mute");
    let before = ed.multitrack().clone();
    let switched = ed.event(&event(id, 2, 1, "1", vec![json!(1.0)]), 1);
    assert_eq!(
        switched.hold.as_deref(),
        Some(&Held {
            parameter: "track/10/mute".parse().unwrap(),
            value: Some(1.0),
            latch: true,
        })
    );
    assert!(!switched.changed && switched.record.is_none());
    assert_eq!(*ed.multitrack(), before);
}

/// **`L` is the window's too**: the loop switch's new state and the time
/// range, for the pass in progress.
#[test]
fn the_loop_key_asks_the_pass_in_progress_to_follow() {
    let mut ed = editor();
    let out = ed.event(&event(39, 2, 1, LOOP_KEY, vec![json!(1)]), 1);
    assert_eq!(ed.actions(false, false, None)["loop"].checked, Some(true));
    assert_eq!(
        out.transport,
        Some(TransportVerb::Loop {
            range: None,
            looping: true
        })
    );
}

/// **The span is one state, the hand's and the client's**: the client
/// sets it through `span`, the multitrack draws it as the band a sweep
/// leaves, and the space bar plays it.
#[test]
fn a_span_set_by_the_client_is_drawn_and_played_as_a_sweep_is() {
    let mut ed = editor();
    call_json(&mut ed, r#"{"verb": "span", "span": [1.0, 3.0]}"#);
    let props = ed.props(40);
    assert_eq!(
        (props["sel_start"].clone(), props["sel_len"].clone()),
        (json!(SR), json!(2.0 * SR))
    );
    let out = ed.event(&event(39, 3, 1, PLAY_KEY, vec![json!(0)]), 1);
    assert_eq!(
        out.transport,
        Some(TransportVerb::PlayStop {
            mark: 0.0,
            range: Some((1.0, 3.0)),
            looping: false
        })
    );
    call_json(&mut ed, r#"{"verb": "span", "span": null}"#);
    assert_eq!(ed.props(40)["sel_len"], json!(0.0), "no span, no band");
}

/// **A sweep's time range is what the space bar plays**, with the loop
/// switch the host sends beside it; a range of no length is none.
#[test]
fn the_space_bar_plays_the_time_range_a_sweep_left() {
    let mut ed = editor();
    ed.event(
        &event(41, 2, 1, "selection", vec![json!(SR), json!(2.0 * SR)]),
        1,
    );
    let out = ed.event(&event(39, 3, 1, PLAY_KEY, vec![json!(1)]), 1);
    assert_eq!(
        out.transport,
        Some(TransportVerb::PlayStop {
            mark: 0.0,
            range: Some((1.0, 3.0)),
            looping: true
        })
    );
    ed.event(
        &event(41, 4, 1, "selection", vec![json!(SR), json!(0.0)]),
        1,
    );
    let out = ed.event(&event(39, 5, 1, PLAY_KEY, vec![json!(0)]), 1);
    assert!(matches!(
        out.transport,
        Some(TransportVerb::PlayStop {
            range: None,
            looping: false,
            ..
        })
    ));
}

/// **A multitrack of Open Recent is opened as the Open form's is**: the
/// pick the host reports changes the window's multitrack to it.
#[test]
fn a_multitrack_of_open_recent_changes_the_window_s_multitrack() {
    let mut ed = editor();
    let picked = event(
        39,
        5,
        1,
        crate::turn::MENU,
        vec![json!("open_recent"), json!("/tmp/b.json")],
    );
    assert_eq!(
        ed.event(&picked, 1).file,
        Some(FileChange::Open("/tmp/b.json".into()))
    );
}

/// **A track made beside another is brought into view**, and what is held
/// stays held.
#[test]
fn a_track_made_is_brought_into_view() {
    let mut ed = editor();
    ed.held = vec![NodeId(12)];
    let told = ed.event(
        &event(40, 1, 1, "add_track", vec![json!("10"), json!(1)]),
        1,
    );
    let made = ed.multitrack().tracks[1].id;
    assert_eq!(ed.held, [NodeId(12)]);
    let seen = json!({"reveal": [made.0.to_string()]});
    let answer = serde_json::to_string(&told.answer).unwrap();
    assert!(
        !answer.contains("reveal"),
        "the window has no such track yet"
    );
    let Answer::Push { corrections, .. } = ed.settle(told.version) else {
        panic!("the track goes to the window");
    };
    assert_eq!(corrections.last().expect("two").props, seen);
    assert!(corrections[0].props.get("tracks").is_some());
}

/// **A control of a track's instrument takes a curve as an effect's does**: the
/// menu offers it, and under the curve it follows and is no hand's, since every
/// note reads the curve itself.
#[test]
fn an_instrument_s_control_takes_a_curve() {
    use clausters_document::multitrack::effects::{ChainOwner, INSTRUMENT};
    use clausters_document::multitrack::parameters::Parameter;
    let mut editor = editor();
    let track = editor.multitrack().tracks[0].id;
    let mut lead = clausters_document::multitrack::Effect::new(INSTRUMENT, "lead");
    lead.values.insert("cutoff".into(), 800.0);
    editor.multitrack().tracks[0].instrument = Some(lead);
    editor.fx.catalog = vec![json!({"name": "lead", "family": "synth",
        "kind": "instrument", "controls": [
            {"name": "cutoff", "default": 500.0, "min": 20.0, "max": 20000.0, "warp": "exp"},
            {"name": "freq", "default": 440.0, "min": 20.0, "max": 20000.0}]})];
    let ports = editor.fx_ports().to_string();
    assert!(
        ports.contains("fx/0/cutoff") && !ports.contains("fx/0/freq"),
        "{ports}"
    );
    let facts = editor.control_facts(track, "fx/0/cutoff").expect("known");
    assert!(facts.exp);
    let target = json!({"owner": "fx/0", "port": "cutoff"});
    let mut curve = clausters_document::Automation::new(
        clausters_document::NodeId(9_100),
        clausters_document::Opaque(target),
    );
    curve.points = vec![clausters_document::Point {
        at: clausters_document::Second(0.0),
        value: 900.0,
        data: clausters_document::Opaque::none(),
    }];
    let parameter = Parameter::effect(ChainOwner::Track(track), INSTRUMENT, "cutoff");
    assert!(!editor.in_every_note(&parameter));
    editor.multitrack().tracks[0].automation.push(curve);
    assert!(editor.in_every_note(&parameter));
}

/// **A meter written with the cursor on a bar is of that bar**, at a tempo
/// whose bars fall between samples.
#[test]
fn a_meter_lands_on_the_bar_of_the_cursor() {
    use clausters_document::Beat;
    use clausters_document::multitrack::Tempo;
    for bar in 2..10 {
        let mut ed = editor();
        ed.multitrack().tempo = vec![Tempo::at(Beat(0.0), 92.0 / 60.0)];
        let beat = f64::from(bar - 1) * 4.0;
        let units = (beat * 60.0 / 92.0 * SR).round();
        ed.event(&event(41, 2, 1, "locate", vec![json!(units)]), 1);
        assert_eq!(ed.cursor_beat(), beat, "bar {bar}");
        let asked = vec![json!({"beats": 3})];
        ed.event(&event(39, 3, 1, "set_meter", asked), 1);
        let meter = ed.multitrack().meter.clone();
        let written: Vec<_> = meter.iter().map(|m| (m.at.0, m.beats)).collect();
        assert_eq!(written, [(beat, 3)], "bar {bar}");
    }
}

/// **A tempo changed keeps the cursor on its beat**, and the window is told
/// where that is now, by the edit and by the step that takes it back; an edit
/// that moves no time says nothing of the cursor, which the host may have
/// moved since.
#[test]
fn a_cursor_keeps_its_beat_through_a_tempo_and_its_undo() {
    let mut ed = editor();
    let asked = json!({"tempo": 2.0, "beat": 0.0});
    ed.event(&event(39, 2, 1, "set_tempo", vec![asked]), 1);
    ed.event(&event(41, 3, 1, "locate", vec![json!(4.0 * SR)]), 1);
    let said = |answer: &Outcome| told(answer, 40).and_then(|props| props.get("cursor").cloned());
    let asked = json!({"tempo": 1.0, "beat": 0.0});
    let out = ed.event(&event(39, 4, 1, "set_tempo", vec![asked]), 1);
    assert_eq!((ed.cursor(), ed.cursor_beat()), (8.0, 8.0));
    assert_eq!(said(&out), Some(json!(8.0 * SR)));
    let asked = json!({"beats": 3, "beat": 0.0});
    let out = ed.event(&event(39, 5, 1, "set_meter", vec![asked]), 1);
    assert!(out.changed);
    assert_eq!(said(&out), None);
}

/// **A tempo carried on the ruler is one edit**, on the line of the grid it was
/// let go near, and the ruler is told its changes again, a refused one's too:
/// it had drawn the tag where the hand left it.
#[test]
fn a_tempo_carried_on_the_ruler_lands_on_the_grid_and_a_refused_one_goes_back() {
    let mut ed = editor();
    for (seq, beat) in [(2, 0.0), (3, 8.0), (4, 12.0)] {
        let asked = json!({"tempo": if beat == 8.0 { 1.0 } else { 2.0 }, "beat": beat});
        let out = ed.event(&event(39, seq, 1, "set_tempo", vec![asked]), 1);
        assert!(out.changed);
    }
    let changes = |ed: &mut MultitrackEditor| ed.props(41)["changes"].clone();
    let stood = changes(&mut ed);
    assert_eq!(stood[9], json!("60"), "{stood}");
    let corrected = |out: &Outcome| told(out, 41).expect("the ruler is told")["changes"].clone();
    // a little past beat 9, where the tempo before it goes on to
    let out = ed.event(
        &event(41, 5, 1, "change", vec![json!(2), json!(4.52 * SR)]),
        1,
    );
    assert!(out.changed);
    assert_eq!(ed.multitrack().tempo[1].at.0, 9.0);
    assert_eq!(corrected(&out)[8], json!(4.5 * SR));
    // onto the next one: refused, and drawn where it stands
    let stood = changes(&mut ed);
    let next = ed.multitrack().tempo[2].at.0;
    let there = next / 2.0 * SR;
    let out = ed.event(&event(41, 6, 1, "change", vec![json!(2), json!(there)]), 1);
    assert!(!out.changed);
    assert_eq!(corrected(&out), stood);
}

/// **A take at another rate is drawn at its own**: its boxes are told how many
/// of its frames a sample of the multitrack is.
#[test]
fn a_take_at_another_rate_says_so_to_its_boxes() {
    let window = Window {
        source: SourceRef {
            source: SourceId(1),
            lifetime: Lifetime::Session,
            generation: 0,
            range: None,
        },
        start: 0.0,
        duration: 1.0,
    };
    let mut track = Track::new(NodeId(10), NodeId(11));
    let content = Content::window(window);
    track.take_lanes[0].regions = vec![Region::new(NodeId(12), Second(0.0), Second(1.0), content)];
    let multitrack = Multitrack {
        tracks: vec![track],
        ..Multitrack::default()
    };
    let mut editor = MultitrackEditor::new(multitrack, SR, 1);
    let file = clausters_document::parts::TakeFile {
        path: "/work/take.wav".into(),
        peaks: None,
        channels: 1,
        frames: (SR / 2.0) as u64,
        rate: SR / 2.0,
        version: 0,
    };
    editor.set_takes(HashMap::from([(SourceId(1), file)]));
    editor.window(40, 41);
    let props = editor.props(40);
    let rates = props["rates"].as_array().expect("the rates").clone();
    assert_eq!(rates.last().and_then(Value::as_f64), Some(0.5), "{rates:?}");
}
