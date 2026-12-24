//! Every verb the multitrack admits, one test each -- which is this milestone's
//! acceptance and not a coverage target: a vocabulary nobody has exercised is a
//! vocabulary whose refusals are guesses.

use super::*;
use crate::multitrack::{Automation, DEFAULT_FADE, TakeLane};
use crate::{Beat, Lifetime, SourceId, SourceRef};

fn window(source: u64) -> crate::multitrack::Window {
    crate::multitrack::Window {
        source: SourceRef {
            source: SourceId(source),
            lifetime: Lifetime::Session,
            generation: 0,
            range: None,
        },
        start: 0.0,
        duration: 8.0,
    }
}

fn region(id: u64, at: f64, len: f64) -> Region {
    Region::new(
        NodeId(id),
        Second(at),
        Second(len),
        Content::window(window(1)),
    )
}

/// Two tracks: the first comped from two take lanes with a region on each, the
/// second empty with one automation curve.
fn multitrack() -> Multitrack {
    let mut first = Track::new(NodeId(10), NodeId(11)).named("vocals");
    first.take_lanes[0].place(region(100, 0.0, 4.0));
    let mut second = TakeLane::new(NodeId(12)).named("take 2");
    second.place(region(101, 8.0, 4.0));
    first.take_lanes.push(second);
    let mut other = Track::new(NodeId(20), NodeId(21)).named("guitar");
    other.automation.push(Automation::new(
        NodeId(22),
        Opaque(serde_json::json!({ "ctl": "level" })),
    ));
    let mut multitrack = Multitrack::new();
    multitrack.tracks = vec![first, other];
    multitrack
}

fn edit(multitrack: &mut Multitrack, intent: MultitrackIntent) -> Outcome<MultitrackIntent> {
    apply(multitrack, &intent, &Against::unstated(), &Rules::none())
}

// ---- the tracks, and which take lane plays ----

#[test]
fn adding_removing_and_reordering_tracks_are_one_verb() {
    let mut multitrack = multitrack();
    let reordered = vec![multitrack.tracks[1].clone(), multitrack.tracks[0].clone()];
    let outcome = edit(
        &mut multitrack,
        MultitrackIntent::SetTracks { tracks: reordered },
    );
    assert!(outcome.applied);
    assert_eq!(multitrack.tracks[0].id, NodeId(20));
    assert_eq!(multitrack.version, crate::FIRST_VERSION + 1);
}

#[test]
fn comping_names_the_lane_and_not_its_index() {
    let mut multitrack = multitrack();
    let outcome = edit(
        &mut multitrack,
        MultitrackIntent::SetActiveTakeLane {
            track: NodeId(10),
            take_lane: NodeId(12),
        },
    );
    assert!(outcome.applied);
    assert_eq!(
        multitrack
            .track(NodeId(10))
            .unwrap()
            .active_take_lane()
            .unwrap()
            .id,
        NodeId(12)
    );

    // A take lane of another track is not this track's choice to make.
    let refused = edit(
        &mut multitrack,
        MultitrackIntent::SetActiveTakeLane {
            track: NodeId(10),
            take_lane: NodeId(21),
        },
    );
    assert!(!refused.applied);
    assert_eq!(
        refused.reason.as_deref(),
        Some("that take lane is not on that track")
    );
    assert!(
        matches!(refused.effective, MultitrackIntent::SetActiveTakeLane { take_lane: lane, .. } if lane == NodeId(21)),
        "a refusal hands back what was asked when nothing else describes it"
    );
}

#[test]
fn a_lanes_contents_are_stated_whole_and_come_back_in_position_order() {
    let mut multitrack = multitrack();
    let outcome = edit(
        &mut multitrack,
        MultitrackIntent::SetTakeLane {
            take_lane: NodeId(11),
            regions: vec![region(103, 16.0, 4.0), region(102, 4.0, 4.0)],
        },
    );
    assert!(outcome.applied);
    assert_eq!(outcome.reason.as_deref(), Some("put in position order"));
    let lane = multitrack.take_lane(NodeId(11)).unwrap().1;
    assert_eq!(
        lane.regions.iter().map(|r| r.id).collect::<Vec<_>>(),
        vec![NodeId(102), NodeId(103)],
        "and the region that was there is gone, because this is whole"
    );
}

// ---- a region's geometry ----

#[test]
fn a_region_moved_to_another_track_is_one_edit() {
    // The acceptance, and the reason the address is part of the value: this is
    // one intent, so it is one entry in a log and one undo -- and there is no
    // moment where the region is on neither take lane.
    let mut multitrack = multitrack();
    let outcome = edit(
        &mut multitrack,
        MultitrackIntent::PlaceRegion {
            region: NodeId(100),
            track: NodeId(20),
            take_lane: NodeId(21),
            position: Second(16.0),
            layer: 2,
        },
    );
    assert!(outcome.applied);
    let (track, lane, moved) = multitrack.locate(NodeId(100)).unwrap();
    assert_eq!((track.id, lane.id), (NodeId(20), NodeId(21)));
    assert_eq!(moved.position, Second(16.0));
    assert_eq!(moved.layer, 2);
    assert!(
        multitrack
            .take_lane(NodeId(11))
            .unwrap()
            .1
            .regions
            .is_empty()
    );
}

#[test]
fn a_placement_snaps_and_says_what_it_snapped_to() {
    let mut multitrack = multitrack();
    let outcome = apply(
        &mut multitrack,
        &MultitrackIntent::PlaceRegion {
            region: NodeId(100),
            track: NodeId(10),
            take_lane: NodeId(11),
            position: Second(4.3),
            layer: 0,
        },
        &Against::unstated(),
        &Rules::quantized(1.0),
    );
    let MultitrackIntent::PlaceRegion { position, .. } = outcome.effective else {
        panic!("the effective edit is the one that landed");
    };
    assert_eq!(position, Second(4.0));
    assert_eq!(outcome.reason.as_deref(), Some("snapped to the grid"));
}

#[test]
fn a_trim_reports_the_effective_placement_after_snapping() {
    let mut multitrack = multitrack();
    let outcome = apply(
        &mut multitrack,
        &MultitrackIntent::TrimRegion {
            region: NodeId(100),
            position: Second(1.1),
            length: Second(2.9),
            content: None,
        },
        &Against::unstated(),
        &Rules::quantized(1.0),
    );
    let MultitrackIntent::TrimRegion {
        position,
        length,
        content,
        ..
    } = outcome.effective
    else {
        panic!("a trim reports a trim");
    };
    assert_eq!((position, length), (Second(1.0), Second(3.0)));
    assert!(
        content.is_some(),
        "and it says what the region reads, so the inverse puts the window back"
    );
}

#[test]
fn a_trim_that_moved_the_window_carries_the_window_it_moved_to() {
    let mut multitrack = multitrack();
    let moved = Content::window(window(2));
    edit(
        &mut multitrack,
        MultitrackIntent::TrimRegion {
            region: NodeId(100),
            position: Second(2.0),
            length: Second(2.0),
            content: Some(moved.clone()),
        },
    );
    assert_eq!(multitrack.locate(NodeId(100)).unwrap().2.content, moved);
}

#[test]
fn a_region_cannot_be_trimmed_to_nothing() {
    let mut multitrack = multitrack();
    let outcome = edit(
        &mut multitrack,
        MultitrackIntent::TrimRegion {
            region: NodeId(100),
            position: Second(0.0),
            length: Second(0.0),
            content: None,
        },
    );
    assert!(!outcome.applied);
    assert_eq!(
        multitrack.locate(NodeId(100)).unwrap().2.length,
        Second(4.0)
    );
}

// ---- the two that change how many regions there are ----

#[test]
fn a_split_names_the_two_identities_and_applying_it_twice_changes_nothing() {
    let mut multitrack = multitrack();
    let split = MultitrackIntent::SplitRegion {
        region: NodeId(100),
        at: Second(1.0),
        left: NodeId(110),
        right: NodeId(111),
        left_content: None,
        right_content: Some(Content::window(window(2))),
    };
    assert!(edit(&mut multitrack, split.clone()).applied);
    let lane = multitrack.take_lane(NodeId(11)).unwrap().1;
    assert_eq!(
        lane.regions
            .iter()
            .map(|r| (r.id, r.position, r.length))
            .collect::<Vec<_>>(),
        vec![
            (NodeId(110), Second(0.0), Second(1.0)),
            (NodeId(111), Second(1.0), Second(3.0)),
        ]
    );
    // The half after the cut reads what the caller said it reads, because the
    // crate will not turn a beat into a frame to work it out.
    assert_eq!(
        multitrack.locate(NodeId(111)).unwrap().2.content,
        Content::window(window(2))
    );
    // **A cut where nothing moved is not heard**: the two edges it makes are
    // butt edges, and the outer ones keep whatever the region had -- here the
    // multitrack's default, which they still state nothing about.
    let defaults = &multitrack.defaults;
    let left = multitrack.locate(NodeId(110)).unwrap().2;
    let right = multitrack.locate(NodeId(111)).unwrap().2;
    assert_eq!(left.fades(defaults), (DEFAULT_FADE, 0.0));
    assert_eq!(right.fades(defaults), (0.0, DEFAULT_FADE));

    let version = multitrack.version;
    let again = edit(&mut multitrack, split);
    assert!(
        !again.applied,
        "absolute, so a resend is not a second split"
    );
    assert_eq!(multitrack.version, version);
}

/// **A cut inside a fade makes new ones**: the half the fade is on keeps it as
/// long as the half, the other half its own, and the cut's two edges take the
/// multitrack's default.
#[test]
fn a_cut_inside_a_fade_shortens_it_and_the_cut_fades_by_default() {
    let cut = |at: f64| {
        let mut multitrack = multitrack();
        let region = &mut multitrack.tracks[0].take_lanes[0].regions[0];
        region.fade_in = Some(Fade {
            shape: clausters_core::math::envshape::SHAPE_SINE,
            ..Fade::of(Second(2.0))
        });
        region.fade_out = Some(Fade::of(Second(1.0)));
        let split = MultitrackIntent::SplitRegion {
            region: NodeId(100),
            at: Second(at),
            left: NodeId(110),
            right: NodeId(111),
            left_content: None,
            right_content: None,
        };
        assert!(edit(&mut multitrack, split).applied);
        let half = |id: u64| multitrack.locate(NodeId(id)).unwrap().2.clone();
        (half(110), half(111))
    };
    let length = |fade: &Option<Fade>| fade.as_ref().map(|f| f.length.get());
    let (left, right) = cut(0.5);
    // as long as its half beside the edge of the cut, and so both are heard
    // as they state
    let edge = Defaults::default().fade.expect("one").length.get();
    assert_eq!(length(&left.fade_in), Some(0.5 - edge));
    let heard = left.fades(&Defaults::default());
    assert!((heard.0 - (0.5 - edge)).abs() < 1e-9 && (heard.1 - edge).abs() < 1e-9);
    assert!((right.fades(&Defaults::default()).0 - edge).abs() < 1e-9);
    let shape = left.fade_in.unwrap().shape;
    assert_eq!(shape, clausters_core::math::envshape::SHAPE_SINE);
    assert_eq!((left.fade_out, right.fade_in), (None, None), "the default");
    assert_eq!(length(&right.fade_out), Some(1.0));
    let (left, right) = cut(3.75);
    assert_eq!(length(&left.fade_in), Some(2.0));
    assert_eq!((left.fade_out, right.fade_in), (None, None));
    assert_eq!(length(&right.fade_out), Some(0.25 - edge));
    // two fades that fill the region are heard shorter than they state, and
    // the one the cut is not in stays as it was heard
    let mut full = multitrack().tracks[0].take_lanes[0].regions[0].clone();
    full.length = Second(4.0);
    full.fade_in = Some(Fade::of(Second(3.0)));
    full.fade_out = Some(Fade::of(Second(3.0)));
    let [(rise, _), (_, fall)] = cut_fades(&full, 1.0, &Defaults::default());
    assert_eq!(
        (length(&rise), length(&fall)),
        (Some(1.0 - edge), Some(2.0))
    );
    // away from the fades, a cut is not heard
    let (left, right) = cut(2.5);
    assert_eq!(length(&left.fade_out), Some(0.0));
    assert_eq!(length(&right.fade_in), Some(0.0));
}

#[test]
fn a_cut_outside_the_region_is_refused_and_says_so() {
    let mut multitrack = multitrack();
    let outcome = edit(
        &mut multitrack,
        MultitrackIntent::SplitRegion {
            region: NodeId(100),
            at: Second(9.0),
            left: NodeId(110),
            right: NodeId(111),
            left_content: None,
            right_content: None,
        },
    );
    assert!(!outcome.applied);
    assert_eq!(
        outcome.reason.as_deref(),
        Some("the cut is not inside the region")
    );
}

#[test]
fn a_join_spans_from_the_first_to_the_last_and_refuses_across_lanes() {
    let mut multitrack = multitrack();
    multitrack
        .take_lane_mut(NodeId(11))
        .unwrap()
        .place(region(102, 4.0, 2.0));
    let outcome = edit(
        &mut multitrack,
        MultitrackIntent::JoinRegions {
            regions: vec![NodeId(102), NodeId(100)],
            into: NodeId(120),
            content: None,
            source: None,
        },
    );
    assert!(outcome.applied);
    let joined = multitrack.locate(NodeId(120)).unwrap().2;
    assert_eq!((joined.position, joined.length), (Second(0.0), Second(6.0)));
    assert!(multitrack.locate(NodeId(100)).is_none());

    let across = edit(
        &mut multitrack,
        MultitrackIntent::JoinRegions {
            regions: vec![NodeId(120), NodeId(101)],
            into: NodeId(121),
            content: None,
            source: None,
        },
    );
    assert!(!across.applied);
    assert_eq!(
        across.reason.as_deref(),
        Some("those regions are not on one take lane")
    );
}

/// **A join keeps every region's curves**, measured from the joined
/// region's start: a target both have is one curve, the first's last value
/// held across the gap until the second's first point, and a target only the
/// second has comes as it was, moved.
#[test]
fn a_join_keeps_each_region_s_curves_and_holds_across_the_gap() {
    let mut multitrack = multitrack();
    let point = |at: f64, value: f64| crate::Point {
        at: Second(at),
        value,
        data: Opaque::default(),
    };
    let level = || Opaque(serde_json::json!({"ctl": "level"}));
    let lane = multitrack.take_lane_mut(NodeId(11)).unwrap();
    let first = lane
        .regions
        .iter_mut()
        .find(|r| r.id == NodeId(100))
        .unwrap();
    let mut mine = Automation::new(NodeId(42), level());
    mine.points = vec![point(0.0, 1.0), point(2.0, 0.8)];
    first.automation.push(mine);
    let mut late = region(102, 6.0, 2.0);
    let mut theirs = Automation::new(NodeId(40), level());
    theirs.points = vec![point(0.5, 0.2), point(1.5, 0.6)];
    let mut pan = Automation::new(NodeId(41), Opaque(serde_json::json!({"ctl": "pan"})));
    pan.points = vec![point(0.0, -1.0)];
    late.automation = vec![theirs, pan];
    lane.place(late);
    let outcome = edit(
        &mut multitrack,
        MultitrackIntent::JoinRegions {
            regions: vec![NodeId(100), NodeId(102)],
            into: NodeId(120),
            content: None,
            source: None,
        },
    );
    assert!(outcome.applied);
    let joined = multitrack.locate(NodeId(120)).unwrap().2;
    let curve = &joined.automation[0];
    let said = |at: f64, value: f64, what: &str| {
        let there = crate::multitrack::nodes::value_at(&curve.points, Second(at));
        assert!((there - value).abs() < 1e-6, "{what}: {there} at {at}");
    };
    said(1.0, 0.9, "the first's own");
    said(5.0, 0.8, "its last value across the gap");
    said(6.4, 0.8, "up to the second's first point");
    said(6.5, 0.2, "the second's from there");
    said(7.0, 0.4, "the second's own");
    let moved: Vec<f64> = joined.automation[1].points.iter().map(|p| p.at.0).collect();
    assert_eq!(moved, vec![6.0], "a curve only the second had");
    assert_eq!(joined.automation[1].id, NodeId(41));
}

#[test]
fn a_join_of_one_region_is_not_a_join() {
    let mut multitrack = multitrack();
    let outcome = edit(
        &mut multitrack,
        MultitrackIntent::JoinRegions {
            regions: vec![NodeId(100)],
            into: NodeId(120),
            content: None,
            source: None,
        },
    );
    assert!(!outcome.applied);
    assert_eq!(
        outcome.reason.as_deref(),
        Some("a join needs two regions or more")
    );
}

// ---- fades, and the crossfade that is two of them ----

#[test]
fn a_crossfade_is_two_fades_over_an_overlap_and_not_a_third_object() {
    let mut multitrack = multitrack();
    multitrack
        .take_lane_mut(NodeId(11))
        .unwrap()
        .place(region(102, 3.0, 4.0));
    assert!(
        edit(
            &mut multitrack,
            MultitrackIntent::FadeRegion {
                region: NodeId(100),
                fade_in: None,
                fade_out: Some(Fade::of(Second(1.0))),
            }
        )
        .applied
    );
    assert!(
        edit(
            &mut multitrack,
            MultitrackIntent::FadeRegion {
                region: NodeId(102),
                fade_in: Some(Fade::of(Second(1.0))),
                fade_out: None,
            }
        )
        .applied
    );
    let first = multitrack.locate(NodeId(100)).unwrap().2;
    let second = multitrack.locate(NodeId(102)).unwrap().2;
    assert!(first.overlaps(second));
    assert_eq!(first.fade_out.as_ref().unwrap().length, Second(1.0));
    assert_eq!(second.fade_in.as_ref().unwrap().length, Second(1.0));

    // Stated whole, so clearing one is stating it as absent.
    edit(
        &mut multitrack,
        MultitrackIntent::FadeRegion {
            region: NodeId(100),
            fade_in: None,
            fade_out: None,
        },
    );
    assert!(multitrack.locate(NodeId(100)).unwrap().2.fade_out.is_none());
}

// ---- the curves, the markers and the timeline ----

#[test]
fn a_regions_own_curve_is_the_same_verb_in_the_other_place() {
    // A track's curve runs the length of the track and is drawn in a row
    // beside it; a region's runs the length of the region and is drawn inside
    // it. Both exist, neither stands in for the other, and **the verb is one**
    // -- which is the whole reason a region carries the same `Automation` a
    // track does rather than a second type.
    let mut multitrack = multitrack();
    let curve = Automation::new(NodeId(30), Opaque(serde_json::json!({ "ctl": "gain" })));
    multitrack.tracks[0].take_lanes[0].regions[0]
        .automation
        .push(curve);

    let points = vec![Point {
        at: Second(0.0),
        value: 0.5,
        data: Opaque::none(),
    }];
    let before = current(
        &multitrack,
        &MultitrackIntent::SetAutomation {
            automation: NodeId(30),
            points: points.clone(),
        },
    )
    .expect("a region's curve is found wherever a track's is");
    assert!(
        edit(
            &mut multitrack,
            MultitrackIntent::SetAutomation {
                automation: NodeId(30),
                points: points.clone(),
            }
        )
        .applied
    );
    assert_eq!(
        multitrack.tracks[0].take_lanes[0].regions[0].automation[0].points,
        points
    );
    // And it inverts: the curve as it was, read before the edit landed.
    edit(&mut multitrack, before);
    assert!(
        multitrack.tracks[0].take_lanes[0].regions[0].automation[0]
            .points
            .is_empty()
    );
}

#[test]
fn a_curve_a_region_carries_is_not_the_tracks_and_is_addressed_apart() {
    let mut multitrack = multitrack();
    multitrack.tracks[0].take_lanes[0].regions[0]
        .automation
        .push(Automation::new(
            NodeId(30),
            Opaque(serde_json::json!({ "ctl": "gain" })),
        ));
    assert_eq!(
        multitrack.automations().count(),
        2,
        "the track's and the region's"
    );
    assert!(multitrack.automation(NodeId(22)).is_some(), "the track's");
    assert!(multitrack.automation(NodeId(30)).is_some(), "the region's");
    assert!(multitrack.track(NodeId(10)).unwrap().automation.is_empty());
}

#[test]
fn an_automation_lane_is_edited_with_the_curves_own_verb() {
    let mut multitrack = multitrack();
    let points = vec![
        Point {
            at: Second(0.0),
            value: 0.0,
            data: Opaque::none(),
        },
        Point {
            at: Second(4.0),
            value: 1.0,
            data: Opaque(serde_json::json!({ "shape": "exp" })),
        },
    ];
    assert!(
        edit(
            &mut multitrack,
            MultitrackIntent::SetAutomation {
                automation: NodeId(22),
                points: points.clone(),
            }
        )
        .applied
    );
    let curve = &multitrack.track(NodeId(20)).unwrap().automation[0];
    assert_eq!(curve.points, points);
    assert_eq!(
        curve.points[1].data.0["shape"], "exp",
        "carried, not interpreted -- an undo that straightened it would lose it"
    );
}

#[test]
fn a_marker_is_placed_moved_renamed_and_removed() {
    let mut multitrack = multitrack();
    assert!(
        edit(
            &mut multitrack,
            MultitrackIntent::SetMarker {
                marker: NodeId(30),
                at: Second(8.0),
                name: Some("chorus".into()),
                color: None,
            }
        )
        .applied
    );
    assert_eq!(multitrack.markers.len(), 1);
    edit(
        &mut multitrack,
        MultitrackIntent::SetMarker {
            marker: NodeId(30),
            at: Second(12.0),
            name: Some("verse".into()),
            color: None,
        },
    );
    assert_eq!(multitrack.markers[0].at, Second(12.0));
    assert_eq!(multitrack.markers[0].name.as_deref(), Some("verse"));
    assert!(
        edit(
            &mut multitrack,
            MultitrackIntent::RemoveMarker { marker: NodeId(30) }
        )
        .applied
    );
    assert!(multitrack.markers.is_empty());
    assert!(
        !edit(
            &mut multitrack,
            MultitrackIntent::RemoveMarker { marker: NodeId(30) }
        )
        .applied,
        "removing what is not there is not an edit"
    );
}

#[test]
fn the_loop_and_the_punch_are_two_spans_and_unset_is_a_value() {
    let mut multitrack = multitrack();
    edit(
        &mut multitrack,
        MultitrackIntent::SetRange {
            range: SpanKind::Loop,
            span: Some(Span::new(Second(0.0), Second(16.0))),
        },
    );
    edit(
        &mut multitrack,
        MultitrackIntent::SetRange {
            range: SpanKind::Punch,
            span: Some(Span::new(Second(4.0), Second(8.0))),
        },
    );
    assert_eq!(multitrack.loop_span.unwrap().length(), Second(16.0));
    assert_eq!(multitrack.punch.unwrap().start, Second(4.0));
    assert!(
        edit(
            &mut multitrack,
            MultitrackIntent::SetRange {
                range: SpanKind::Loop,
                span: None,
            }
        )
        .applied
    );
    assert!(multitrack.loop_span.is_none());
}

#[test]
fn the_two_maps_are_the_parts_and_arrive_in_position_order() {
    let mut multitrack = multitrack();
    edit(
        &mut multitrack,
        MultitrackIntent::SetTempoMap {
            tempo: vec![Tempo::at(Beat(16.0), 2.5), Tempo::at(Beat(0.0), 2.0)],
        },
    );
    assert_eq!(
        multitrack.tempo.iter().map(|t| t.at).collect::<Vec<_>>(),
        vec![Beat(0.0), Beat(16.0)]
    );
    assert_eq!(multitrack.tempo_at(Beat(20.0)).unwrap().tempo, 2.5);
    edit(
        &mut multitrack,
        MultitrackIntent::SetMeterMap {
            meter: vec![Meter::at(Beat(0.0), 7, 8)],
        },
    );
    assert_eq!(multitrack.meter_at(Beat(3.0)).unwrap().beats, 7);
}

// ---- the rules the vocabulary keeps, over every verb ----

#[test]
fn every_verb_states_a_value_and_a_resend_is_not_an_edit() {
    // Idempotence, over the whole vocabulary rather than one verb: applying
    // each edit twice leaves the multitrack where the first one put it, and the
    // second application moves no version.
    let mut multitrack = multitrack();
    for intent in vocabulary() {
        let first = edit(&mut multitrack, intent.clone());
        if !first.applied {
            continue;
        }
        let version = multitrack.version;
        let held = multitrack.clone();
        let again = edit(&mut multitrack, intent.clone());
        assert!(!again.applied, "{intent:?} applied twice");
        assert_eq!(
            multitrack.version, version,
            "{intent:?} moved the version twice"
        );
        assert_eq!(multitrack, held, "{intent:?} changed the multitrack twice");
    }
}

#[test]
fn every_verb_inverts_to_what_the_multitrack_said_before_it() {
    // The whole of what makes undo cheap here, checked verb by verb rather
    // than trusted: read the inverse first, apply, apply the inverse, and the
    // multitrack is exactly what it was -- the version excepted, which moves
    // forward for an undo like it does for anything else.
    for intent in vocabulary() {
        let mut multitrack = multitrack();
        let Some(inverse) = current(&multitrack, &intent) else {
            panic!("{intent:?} cannot be described, so it cannot be logged");
        };
        let before = multitrack.clone();
        if !edit(&mut multitrack, intent.clone()).applied {
            continue;
        }
        assert!(
            edit(&mut multitrack, inverse).applied,
            "{intent:?} did not invert"
        );
        // The whole multitrack, so a verb over a part nobody listed -- a
        // range, the defaults -- is checked like the rest.
        multitrack.version = before.version;
        assert_eq!(multitrack, before, "{intent:?}");
    }
}

#[test]
fn an_edit_against_a_superseded_multitrack_comes_back_stale() {
    let mut multitrack = multitrack();
    let stale = Against::at(multitrack.version + 5);
    let outcome = apply(
        &mut multitrack,
        &MultitrackIntent::PlaceRegion {
            region: NodeId(100),
            track: NodeId(10),
            take_lane: NodeId(11),
            position: Second(8.0),
            layer: 0,
        },
        &stale,
        &Rules::none(),
    );
    assert!(outcome.stale);
    assert!(!outcome.applied);
    assert_eq!(
        multitrack.locate(NodeId(100)).unwrap().2.position,
        Second(0.0)
    );
    assert!(
        matches!(outcome.effective, MultitrackIntent::PlaceRegion { position, .. } if position == Second(0.0)),
        "and what comes back is where the region actually is"
    );
}

#[test]
fn a_refused_edit_leaves_the_version_where_it_was() {
    let mut multitrack = multitrack();
    let version = multitrack.version;
    let outcome = edit(
        &mut multitrack,
        MultitrackIntent::PlaceRegion {
            region: NodeId(999),
            track: NodeId(10),
            take_lane: NodeId(11),
            position: Second(0.0),
            layer: 0,
        },
    );
    assert!(!outcome.applied);
    assert_eq!(outcome.reason.as_deref(), Some("no such region"));
    assert_eq!(multitrack.version, version);
}

#[test]
fn a_run_of_drags_of_one_region_is_one_thing_the_person_did() {
    let drag = |position: f64| {
        coalesce_key(&MultitrackIntent::PlaceRegion {
            region: NodeId(100),
            track: NodeId(10),
            take_lane: NodeId(11),
            position: Second(position),
            layer: 0,
        })
    };
    assert_eq!(drag(1.0), drag(2.0));
    assert_ne!(
        drag(1.0),
        coalesce_key(&MultitrackIntent::TrimRegion {
            region: NodeId(100),
            position: Second(1.0),
            length: Second(1.0),
            content: None,
        })
    );
    // The edits that name the multitrack itself key on the kind alone.
    assert_eq!(
        coalesce_key(&MultitrackIntent::SetTempoMap { tempo: Vec::new() }),
        "settempomap"
    );
}

#[test]
fn the_wire_shape_is_one_tag_and_survives_a_round_trip() {
    for intent in vocabulary() {
        let json = serde_json::to_value(&intent).unwrap();
        assert!(
            json.get("intent").is_some(),
            "{intent:?} is not tagged like every other edit"
        );
        let back: MultitrackIntent = serde_json::from_value(json).unwrap();
        assert_eq!(back, intent);
    }
}

/// One of each verb, so a test over "every intent" is a list nobody has to keep
/// in their head -- and so adding a verb without a test fails to compile here
/// rather than passing quietly.
fn vocabulary() -> Vec<MultitrackIntent> {
    let all = vec![
        MultitrackIntent::SetTracks {
            tracks: vec![multitrack().tracks[1].clone()],
        },
        MultitrackIntent::SetActiveTakeLane {
            track: NodeId(10),
            take_lane: NodeId(12),
        },
        MultitrackIntent::SetTakeLane {
            take_lane: NodeId(11),
            regions: vec![region(102, 4.0, 4.0)],
        },
        MultitrackIntent::PlaceRegion {
            region: NodeId(100),
            track: NodeId(20),
            take_lane: NodeId(21),
            position: Second(16.0),
            layer: 1,
        },
        MultitrackIntent::TrimRegion {
            region: NodeId(100),
            position: Second(1.0),
            length: Second(2.0),
            content: Some(Content::window(window(2))),
        },
        MultitrackIntent::SplitRegion {
            region: NodeId(100),
            at: Second(2.0),
            left: NodeId(110),
            right: NodeId(111),
            left_content: None,
            right_content: None,
        },
        MultitrackIntent::JoinRegions {
            regions: vec![NodeId(100), NodeId(101)],
            into: NodeId(120),
            content: None,
            source: None,
        },
        MultitrackIntent::FadeRegion {
            region: NodeId(100),
            fade_in: Some(Fade::of(Second(1.0))),
            fade_out: None,
        },
        MultitrackIntent::SetParameters {
            values: [("region/100/gain".parse().unwrap(), Some(0.5))].into(),
        },
        MultitrackIntent::SetAutomation {
            automation: NodeId(22),
            points: vec![Point {
                at: Second(0.0),
                value: 1.0,
                data: Opaque::none(),
            }],
        },
        MultitrackIntent::SetMarker {
            marker: NodeId(30),
            at: Second(8.0),
            name: Some("chorus".into()),
            color: None,
        },
        MultitrackIntent::RemoveMarker { marker: NodeId(30) },
        MultitrackIntent::SetRange {
            range: SpanKind::Loop,
            span: Some(Span::new(Second(0.0), Second(16.0))),
        },
        MultitrackIntent::SetTempoMap {
            tempo: vec![Tempo::at(Beat(0.0), 2.2)],
        },
        MultitrackIntent::SetMeterMap {
            meter: vec![Meter::at(Beat(0.0), 7, 8)],
        },
        MultitrackIntent::ShowAutomation {
            automation: NodeId(22),
            visible: true,
        },
        MultitrackIntent::SetComment {
            track: NodeId(10),
            comment: Some("a second take of the bridge".into()),
        },
        MultitrackIntent::SetDefaults {
            defaults: Defaults {
                fade: None,
                crossfade: false,
                ..Defaults::default()
            },
        },
        MultitrackIntent::SetEffects {
            owner: crate::multitrack::ChainOwner::Track(NodeId(10)),
            effects: vec![crate::multitrack::Effect::new(1, "verb")],
        },
        MultitrackIntent::SetBuses {
            buses: vec![crate::multitrack::Bus::new(NodeId(40), 2).named("verb")],
        },
        MultitrackIntent::SetMaster {
            master: crate::multitrack::Master {
                level: 0.5,
                ..crate::multitrack::Master::default()
            },
        },
        MultitrackIntent::SetChannels { channels: 6 },
        MultitrackIntent::SetLinks {
            links: vec![crate::multitrack::LinkSet::linked(
                NodeId(41),
                vec![NodeId(10)],
            )],
        },
        MultitrackIntent::SetSections {
            sections: vec![crate::multitrack::sections::Section::new(
                NodeId(42),
                crate::multitrack::Span::new(Second(0.0), Second(1.0)),
                Some("intro".into()),
            )],
            chain: vec![NodeId(42)],
        },
        MultitrackIntent::SetSnapshots {
            snapshots: vec![crate::multitrack::snapshots::Snapshot {
                id: NodeId(43),
                name: None,
                strips: Vec::new(),
                master: crate::multitrack::snapshots::MasterValues {
                    level: 1.0,
                    pan: 0.0,
                    effects: Vec::new(),
                },
                extra: crate::multitrack::Extra::new(),
            }],
        },
    ];
    // Every verb once: `verb` is an exhaustive match, so a verb added to the
    // enum fails to compile here, and one added there without an entry here
    // fails this count. A count typed by hand is what let two verbs through.
    let mut seen = [false; VERBS];
    for intent in &all {
        let slot = verb(intent);
        assert!(!seen[slot], "{intent:?} is in the vocabulary twice");
        seen[slot] = true;
    }
    assert!(
        seen.iter().all(|s| *s),
        "a verb is missing from the vocabulary"
    );
    all
}

/// How many verbs the enum has: the slots [`verb`] numbers.
const VERBS: usize = 25;

/// The slot each verb takes in [`vocabulary`]'s check.
fn verb(intent: &MultitrackIntent) -> usize {
    match intent {
        MultitrackIntent::SetTracks { .. } => 0,
        MultitrackIntent::SetActiveTakeLane { .. } => 1,
        MultitrackIntent::SetTakeLane { .. } => 2,
        MultitrackIntent::PlaceRegion { .. } => 3,
        MultitrackIntent::TrimRegion { .. } => 4,
        MultitrackIntent::SplitRegion { .. } => 5,
        MultitrackIntent::JoinRegions { .. } => 6,
        MultitrackIntent::FadeRegion { .. } => 7,
        MultitrackIntent::SetAutomation { .. } => 8,
        MultitrackIntent::ShowAutomation { .. } => 9,
        MultitrackIntent::SetMarker { .. } => 10,
        MultitrackIntent::RemoveMarker { .. } => 11,
        MultitrackIntent::SetRange { .. } => 12,
        MultitrackIntent::SetTempoMap { .. } => 13,
        MultitrackIntent::SetMeterMap { .. } => 14,
        MultitrackIntent::SetDefaults { .. } => 15,
        MultitrackIntent::SetParameters { .. } => 16,
        MultitrackIntent::SetEffects { .. } => 17,
        MultitrackIntent::SetBuses { .. } => 18,
        MultitrackIntent::SetMaster { .. } => 19,
        MultitrackIntent::SetLinks { .. } => 20,
        MultitrackIntent::SetSections { .. } => 21,
        MultitrackIntent::SetSnapshots { .. } => 22,
        MultitrackIntent::SetChannels { .. } => 23,
        MultitrackIntent::SetComment { .. } => 24,
    }
}

/// **What is written about a track is one edit**, of as many lines as it
/// takes: its inverse the text it had, an empty text none, and the one it has
/// changes nothing. It reaches no sound and no picture.
#[test]
fn a_track_s_comment_is_text_and_reaches_nothing_that_sounds() {
    let mut multitrack = multitrack();
    let before = multitrack.clone();
    let set = |comment: Option<&str>| MultitrackIntent::SetComment {
        track: NodeId(10),
        comment: comment.map(str::to_string),
    };
    let typed = set(Some("mic 2\nafter the break"));
    let back = current(&multitrack, &typed).expect("it says what was there");
    assert!(edit(&mut multitrack, typed.clone()).applied);
    let held = multitrack.track(NodeId(10)).unwrap();
    assert_eq!(held.comment.as_deref(), Some("mic 2\nafter the break"));
    assert!(!edit(&mut multitrack, typed.clone()).applied);
    let reach = crate::multitrack::reach::Reach::of(&typed, &multitrack);
    assert!(!reach.sounds() && !reach.picture);
    assert!(edit(&mut multitrack, back).applied);
    assert_eq!(multitrack.tracks, before.tracks);
    assert!(!edit(&mut multitrack, set(Some(""))).applied);
    let nowhere = MultitrackIntent::SetComment {
        track: NodeId(999),
        comment: None,
    };
    assert!(edit(&mut multitrack, nowhere).reason.is_some());
}

/// **The master's width is one edit**, its inverse the width it had; a
/// width no master has is refused, and the one it has changes nothing.
#[test]
fn the_master_is_widened_and_back() {
    let mut multitrack = Multitrack::default();
    let wide = MultitrackIntent::SetChannels { channels: 6 };
    let back = current(&multitrack, &wide).expect("an inverse");
    assert_eq!(back, MultitrackIntent::SetChannels { channels: 2 });
    assert!(edit(&mut multitrack, wide.clone()).applied);
    assert_eq!(multitrack.channels, 6);
    assert!(!edit(&mut multitrack, wide).applied, "absolute");
    let refused = edit(
        &mut multitrack,
        MultitrackIntent::SetChannels { channels: 0 },
    );
    assert!(!refused.applied && refused.reason.is_some(), "{refused:?}");
    assert!(edit(&mut multitrack, back).applied);
    assert_eq!(multitrack.channels, 2);
}

// ---- through a history: one pile, two vocabularies ----

mod through_a_history {
    use super::*;
    use crate::history::{Editable, History};
    use crate::points::{POINTS, Points, PointsIntent, payload as points_payload};

    /// Undo, spelled the way a caller has to spell it: the pile hands back the
    /// inverses with the structure each belongs to, and the caller applies them
    /// through that domain's own door.
    fn undo(history: &mut History, multitrack: &mut Multitrack) {
        let undone = history.undo().expect("something to undo");
        for (_, load) in undone.legs {
            MultitrackEdit::new(multitrack).apply(&load);
        }
    }

    #[test]
    fn a_region_moved_between_tracks_undoes_in_one_step() {
        // One intent, so one entry -- and the undo puts the
        // region back on the take lane it came from, not merely at the beat it came
        // from.
        let mut multitrack = multitrack();
        let mut history = History::new();
        let structure = history.register(MULTITRACK);

        history.apply(
            structure,
            &mut MultitrackEdit::new(&mut multitrack),
            &payload(&MultitrackIntent::PlaceRegion {
                region: NodeId(100),
                track: NodeId(20),
                take_lane: NodeId(21),
                position: Second(16.0),
                layer: 1,
            }),
            "move the region",
        );
        assert_eq!(history.len(), 1, "one gesture, one entry");
        assert_eq!(
            multitrack.locate(NodeId(100)).map(|(t, l, _)| (t.id, l.id)),
            Some((NodeId(20), NodeId(21)))
        );

        undo(&mut history, &mut multitrack);
        let (track, lane, back) = multitrack.locate(NodeId(100)).expect("back where it was");
        assert_eq!((track.id, lane.id), (NodeId(10), NodeId(11)));
        assert_eq!((back.position, back.layer), (Second(0.0), 0));
        assert!(!history.can_undo());
    }

    #[test]
    fn a_split_undoes_as_the_lane_that_was_there() {
        let mut multitrack = multitrack();
        let before = multitrack.take_lane(NodeId(11)).unwrap().1.clone();
        let mut history = History::new();
        let structure = history.register(MULTITRACK);
        history.apply(
            structure,
            &mut MultitrackEdit::new(&mut multitrack),
            &payload(&MultitrackIntent::SplitRegion {
                region: NodeId(100),
                at: Second(1.0),
                left: NodeId(110),
                right: NodeId(111),
                left_content: None,
                right_content: None,
            }),
            "split",
        );
        assert_eq!(multitrack.take_lane(NodeId(11)).unwrap().1.regions.len(), 2);
        undo(&mut history, &mut multitrack);
        assert_eq!(
            multitrack.take_lane(NodeId(11)).unwrap().1.regions,
            before.regions,
            "the region that was made out of two is the one that comes back"
        );
    }

    #[test]
    fn a_refused_edit_leaves_no_entry() {
        let mut multitrack = multitrack();
        let mut history = History::new();
        let structure = history.register(MULTITRACK);
        history.apply(
            structure,
            &mut MultitrackEdit::new(&mut multitrack),
            &payload(&MultitrackIntent::RemoveMarker {
                marker: NodeId(999),
            }),
            "remove",
        );
        assert!(history.is_empty(), "a refusal is not an edit");
    }

    #[test]
    fn a_history_holding_a_multitrack_and_a_curve_undoes_them_in_one_order() {
        // The reason the multitrack is a domain rather than a second `apply`: an
        // application showing a multitrack and a curve has one history, and the
        // interleaved order is the pile's. Nothing routes by anything but the
        // structure each leg names.
        let mut multitrack = multitrack();
        let mut curve = Points::new(Vec::new());
        let mut history = History::new();
        let structure = history.register(MULTITRACK);
        let points = history.register(POINTS);

        history.apply(
            structure,
            &mut MultitrackEdit::new(&mut multitrack),
            &payload(&MultitrackIntent::SetMarker {
                marker: NodeId(30),
                at: Second(8.0),
                name: Some("chorus".into()),
                color: None,
            }),
            "add a marker",
        );
        history.apply(
            points,
            &mut curve,
            &points_payload(&PointsIntent::SetPoints {
                points: vec![Point {
                    at: 0.0,
                    value: 1.0,
                    data: Opaque::none(),
                }],
            }),
            "draw",
        );
        history.apply(
            structure,
            &mut MultitrackEdit::new(&mut multitrack),
            &payload(&MultitrackIntent::SetRange {
                range: SpanKind::Loop,
                span: Some(Span::new(Second(0.0), Second(16.0))),
            }),
            "set the loop",
        );
        assert_eq!(history.len(), 3, "one pile over both");

        for expected in [structure, points, structure] {
            for (leg, load) in history.undo().expect("something to undo").legs {
                assert_eq!(leg, expected);
                if leg == structure {
                    MultitrackEdit::new(&mut multitrack).apply(&load);
                } else {
                    curve.apply(&load);
                }
            }
        }
        assert!(multitrack.markers.is_empty());
        assert!(multitrack.loop_span.is_none());
        assert!(curve.0.is_empty());
        assert!(!history.can_undo());
    }
}

// ---- the door a client reaches: the multitrack as JSON state ----

#[test]
fn the_multitrack_is_edited_across_the_seam_as_state_and_an_inverse() {
    // What both clients already have a binding for (`domain_edit`), now
    // answering for the multitrack: hand over the state and the edit, take back the
    // new state and what would put it back. No new surface in either language,
    // which is what keeps the two from growing different doors to one
    // vocabulary.
    let state = Opaque(serde_json::to_value(multitrack()).unwrap());
    let load = payload(&MultitrackIntent::PlaceRegion {
        region: NodeId(100),
        track: NodeId(20),
        take_lane: NodeId(21),
        position: Second(16.0),
        layer: 0,
    });
    let edited = crate::domain::edit(MULTITRACK, &state, &load).expect("the multitrack is served");
    assert!(edited.applied);

    let moved: Multitrack = serde_json::from_value(edited.state.0.clone()).unwrap();
    assert_eq!(
        moved.locate(NodeId(100)).map(|(t, _, _)| t.id),
        Some(NodeId(20))
    );
    assert_eq!(moved.version, crate::FIRST_VERSION + 1);

    let back = crate::domain::edit(MULTITRACK, &edited.state, &edited.current.unwrap())
        .expect("and the inverse goes back through the same door");
    let restored: Multitrack = serde_json::from_value(back.state.0).unwrap();
    assert_eq!(
        restored.locate(NodeId(100)).map(|(t, l, _)| (t.id, l.id)),
        Some((NodeId(10), NodeId(11)))
    );
}

#[test]
fn the_crate_names_the_multitracks_vocabulary_where_a_caller_asks_for_it() {
    assert!(crate::domain::known(MULTITRACK));
    let load = payload(&MultitrackIntent::TrimRegion {
        region: NodeId(100),
        position: Second(0.0),
        length: Second(2.0),
        content: None,
    });
    assert_eq!(
        crate::domain::coalesce_key(MULTITRACK, &load).as_deref(),
        Some("trimregion:100"),
        "asked once here rather than spelled again per language"
    );
    assert_eq!(
        crate::domain::coalesce_key(MULTITRACK, &Opaque(serde_json::json!({"intent": "nope"}))),
        None,
        "and a payload written in another vocabulary says so"
    );
}

/// **The defaults are one edit, undone like any other**: turning the automatic
/// crossfade off changes the multitrack, its inverse puts it back, and saying
/// it again changes nothing.
#[test]
fn the_defaults_are_set_whole_and_undone() {
    let mut multitrack = multitrack();
    let off = MultitrackIntent::SetDefaults {
        defaults: Defaults {
            crossfade: false,
            ..Defaults::default()
        },
    };
    let back = current(&multitrack, &off).expect("an inverse");
    assert!(edit(&mut multitrack, off.clone()).applied);
    assert!(!multitrack.defaults.crossfade);
    assert!(!edit(&mut multitrack, off).applied, "absolute");
    assert!(edit(&mut multitrack, back).applied);
    assert!(multitrack.defaults.crossfade);
}

/// **A split region's curves say what the whole said**: at every instant the
/// half that holds it reads the value the region's curve read there, each half
/// measured from its own start, so a split is not heard in its automation.
#[test]
fn a_split_region_s_curves_are_cut_where_it_is() {
    use crate::multitrack::nodes::value_at;
    let point = |at: f64, value: f64| crate::Point {
        at: Second(at),
        value,
        data: Opaque(serde_json::json!({"shape": 1})),
    };
    let mut multitrack = multitrack();
    let mut gain = Automation::new(NodeId(30), Opaque(serde_json::json!({"port": "gain"})));
    gain.points = vec![point(0.0, 0.0), point(1.0, 1.0), point(3.0, 0.5)];
    // and one whose points are all before the cut, holding its last value
    let mut early = Automation::new(NodeId(31), Opaque(serde_json::json!({"port": "pan"})));
    early.points = vec![point(0.0, -1.0), point(0.5, 0.25)];
    let whole = vec![gain.clone(), early.clone()];
    multitrack.tracks[0].take_lanes[0].regions[0].automation = whole.clone();
    let outcome = edit(
        &mut multitrack,
        MultitrackIntent::SplitRegion {
            region: NodeId(100),
            at: Second(2.0),
            left: NodeId(100),
            right: NodeId(102),
            left_content: None,
            right_content: None,
        },
    );
    assert!(outcome.applied);
    let lane = &multitrack.tracks[0].take_lanes[0];
    let (a, b) = (
        lane.region(NodeId(100)).unwrap(),
        lane.region(NodeId(102)).unwrap(),
    );
    for (k, curve) in whole.iter().enumerate() {
        for step in 0..=40 {
            let t = f64::from(step) * 0.1;
            let heard = if t < 2.0 {
                value_at(&a.automation[k].points, Second(t))
            } else {
                value_at(&b.automation[k].points, Second(t - 2.0))
            };
            let said = value_at(&curve.points, Second(t));
            assert!(
                (heard - said).abs() < 1e-9,
                "curve {k} at {t}: {heard} != {said}"
            );
        }
    }
    assert_ne!(a.automation[0].id, b.automation[0].id);
}
