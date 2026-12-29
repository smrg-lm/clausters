use super::*;
use crate::clipboard::Content as Copied;
use crate::multitrack::copy::{self, Landing};
use crate::multitrack::nodes::value_at;
use crate::multitrack::{Defaults, Marker, Track, Window};
use crate::{Lifetime, Opaque, Point, SourceId, SourceRef};
use clausters_core::math::envshape;
use serde_json::json;

const HERE: &str = "here";

fn region(id: u64, at: f64, length: f64, start: f64) -> Region {
    let window = Window {
        source: SourceRef {
            source: SourceId(1),
            lifetime: Lifetime::Session,
            generation: 0,
            range: None,
        },
        start,
        duration: 60.0,
    };
    Region::new(
        NodeId(id),
        Second(at),
        Second(length),
        Content::window(window),
    )
}

fn curve(id: u64, port: &str, points: &[(f64, f64)], shape: Option<i32>) -> Automation<Second> {
    let mut curve = Automation::new(NodeId(id), Opaque(json!({ "port": port })));
    curve.points = points
        .iter()
        .map(|(at, value)| Point {
            at: Second(*at),
            value: *value,
            data: shape.map_or_else(Opaque::default, |s| Opaque(json!({ "shape": s }))),
        })
        .collect();
    curve
}

/// Four tracks. A: regions 10 `[0, 4)` and 11 `[6, 8)`, a gain ramp from 0
/// at 0 to 1 at 8 and a mute that steps on at 5. B: region 12 `[1, 3)` and a
/// gain flat at 1. C: no region, a gain flat at 0.5 and a pan. D: nothing.
/// Markers at 2 and 7.
fn multitrack() -> Multitrack {
    let mut a = Track::new(NodeId(1), NodeId(2)).named("a");
    a.take_lanes[0].regions = vec![region(10, 0.0, 4.0, 0.0), region(11, 6.0, 2.0, 10.0)];
    a.automation = vec![
        curve(30, "gain", &[(0.0, 0.0), (8.0, 1.0)], None),
        curve(
            31,
            "mute",
            &[(0.0, 0.0), (5.0, 1.0)],
            Some(envshape::SHAPE_HOLD),
        ),
    ];
    let mut b = Track::new(NodeId(3), NodeId(4)).named("b");
    b.take_lanes[0].regions = vec![region(12, 1.0, 2.0, 0.0)];
    b.automation = vec![curve(32, "gain", &[(0.0, 1.0), (8.0, 1.0)], None)];
    let mut c = Track::new(NodeId(5), NodeId(6)).named("c");
    c.automation = vec![
        curve(33, "gain", &[(0.0, 0.5), (8.0, 0.5)], None),
        curve(34, "pan", &[(0.0, 0.0), (8.0, 0.0)], None),
    ];
    let d = Track::new(NodeId(7), NodeId(8)).named("d");
    Multitrack {
        tracks: vec![a, b, c, d],
        markers: vec![
            Marker::new(NodeId(40), Second(2.0)),
            Marker::new(NodeId(41), Second(7.0)),
        ],
        defaults: Defaults {
            crossfade: false,
            ..Defaults::default()
        },
        ..Multitrack::default()
    }
}

/// Every intent applied, none refused: what a verb answers is what a history
/// would apply.
fn applied(mut multitrack: Multitrack, intents: &[MultitrackIntent]) -> Multitrack {
    for intent in intents {
        let outcome = edit::apply(
            &mut multitrack,
            intent,
            &Against::unstated(),
            &Rules::none(),
        );
        assert!(
            outcome.applied || outcome.reason.is_none(),
            "{intent:?} refused: {:?}",
            outcome.reason
        );
    }
    multitrack
}

/// `(position, length)` of each region of a track, in order.
fn spans(multitrack: &Multitrack, t: usize) -> Vec<(f64, f64)> {
    multitrack.tracks[t].take_lanes[0]
        .regions
        .iter()
        .map(|r| (r.position.0, r.length.0))
        .collect()
}

fn value(multitrack: &Multitrack, t: usize, c: usize, at: f64) -> f64 {
    value_at(&multitrack.tracks[t].automation[c].points, Second(at))
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9
}

fn policies(ripple: Ripple, follows: bool) -> Policies {
    Policies {
        ripple,
        follows,
        ..Policies::default()
    }
}

/// **A range is every lane of its tracks**; regions are their spans.
#[test]
fn a_range_and_regions_convert_to_an_area() {
    let mt = multitrack();
    let range = Area::range(&mt, Span::new(Second(1.0), Second(2.0)), &[NodeId(1)]);
    assert_eq!(range.rects.len(), 3, "content and two curves");
    assert!(range.rects.iter().all(|r| r.track == NodeId(1)));
    let all = Area::range(&mt, Span::new(Second(1.0), Second(2.0)), &[]);
    assert_eq!(all.rects.len(), 3 + 2 + 3 + 1);
    let regions = Area::of_regions(&mt, &[NodeId(11), NodeId(12)]);
    assert_eq!(regions.extent(), Some(Span::new(Second(1.0), Second(8.0))));
    assert!(regions.rects.iter().all(|r| r.curve.is_none()));
}

/// **A delete without ripple leaves its gap**: a region across an edge is
/// cut there, the second piece reading on from where it was cut, and a curve
/// keeps every value outside the span.
#[test]
fn a_delete_without_ripple_leaves_the_gap() {
    let mt = multitrack();
    let area = Area::range(&mt, Span::new(Second(2.0), Second(3.0)), &[NodeId(1)]);
    let after = applied(
        mt.clone(),
        &delete(&mt, &area, &Policies::default()).unwrap(),
    );
    assert_eq!(spans(&after, 0), [(0.0, 2.0), (3.0, 1.0), (6.0, 2.0)]);
    assert_eq!(
        after.tracks[0].take_lanes[0].regions[0].id,
        NodeId(10),
        "the piece left keeps the id"
    );
    assert_eq!(
        spans(&after, 1),
        spans(&mt, 1),
        "another track is untouched"
    );
    assert!(close(value(&after, 0, 0, 1.0), 0.125));
    assert!(
        close(value(&after, 0, 0, 4.0), 0.5),
        "outside the span, unchanged"
    );
    assert_eq!(after.markers, mt.markers);
}

/// **A ripple per track closes each lane's own gap**, and with automation
/// following the track's curves close with their content.
#[test]
fn a_delete_rippled_per_track_closes_its_lanes() {
    let mt = multitrack();
    let area = Area::of_regions(&mt, &[NodeId(10)]);
    let without = applied(
        mt.clone(),
        &delete(&mt, &area, &policies(Ripple::Track, false)).unwrap(),
    );
    assert_eq!(
        spans(&without, 0),
        [(2.0, 2.0)],
        "region 11 moved back by 4"
    );
    assert!(
        close(value(&without, 0, 0, 4.0), 0.5),
        "the curve did not move"
    );
    let with = applied(
        mt.clone(),
        &delete(&mt, &area, &policies(Ripple::Track, true)).unwrap(),
    );
    assert_eq!(spans(&with, 0), [(2.0, 2.0)]);
    assert!(
        close(value(&with, 0, 0, 2.0), 0.75),
        "the gain at 6 is now at 2"
    );
    assert!(
        close(value(&with, 0, 1, 1.5), 1.0),
        "the mute that stepped on at 5 steps at 1"
    );
    assert!(close(value(&with, 0, 1, 0.5), 0.0));
    assert_eq!(spans(&with, 1), spans(&mt, 1));
    assert_eq!(
        with.markers, mt.markers,
        "markers move only with every track"
    );
}

/// **Regions removed close the time they leave**, as the ripple says: none
/// of it with no ripple, on their own tracks per track, and everywhere over
/// all tracks. No region that was not named goes or is cut, whatever time
/// closes under it.
#[test]
fn regions_removed_close_the_time_they_leave() {
    let mt = multitrack();
    let after = |ripple, follows| {
        applied(
            mt.clone(),
            &remove(&mt, &[NodeId(10)], &policies(ripple, follows)),
        )
    };
    let off = after(Ripple::Off, true);
    assert_eq!(spans(&off, 0), [(6.0, 2.0)], "the gap stays");
    assert_eq!(off.tracks[0].automation, mt.tracks[0].automation);
    let track = after(Ripple::Track, false);
    assert_eq!(spans(&track, 0), [(2.0, 2.0)]);
    assert!(
        close(value(&track, 0, 0, 4.0), 0.5),
        "the curve did not move"
    );
    assert_eq!(spans(&track, 1), spans(&mt, 1));
    let follows = after(Ripple::Track, true);
    assert!(close(value(&follows, 0, 0, 2.0), 0.75));
    let all = after(Ripple::All, false);
    assert_eq!(spans(&all, 0), [(2.0, 2.0)]);
    let (was, now) = (spans(&mt, 1), spans(&all, 1));
    assert_eq!(was.len(), now.len(), "none of another track's goes");
    for ((from, length), (to, kept)) in was.iter().zip(&now) {
        let moved = if *from >= 4.0 { from - 4.0 } else { 0.0 };
        assert!(
            close(*to, moved) && close(*length, *kept),
            "{was:?} {now:?}"
        );
    }
}

/// **Only what is left empty closes**: time another region of the lane
/// still covers stays, and a region over the middle of one removed leaves
/// a span to close on each side.
#[test]
fn what_another_region_covers_does_not_close() {
    let mut mt = multitrack();
    let regions = &mut mt.tracks[0].take_lanes[0].regions;
    // 10 is 0..4 and 11 is 6..8: one over 1..2 of the first
    let mut over = regions[1].clone();
    (over.id, over.position, over.length) = (NodeId(77), Second(1.0), Second(1.0));
    regions.insert(1, over);
    let after = applied(
        mt.clone(),
        &remove(&mt, &[NodeId(10)], &policies(Ripple::Track, false)),
    );
    assert_eq!(spans(&after, 0), [(0.0, 1.0), (3.0, 2.0)]);
}

/// **A ripple over all tracks closes the gap everywhere**: every track's
/// content and curves, and the markers, one inside the span removed.
#[test]
fn delete_time_closes_a_gap_across_all_tracks_curves_and_markers() {
    let mt = multitrack();
    let area = Area::range(&mt, Span::new(Second(1.5), Second(2.5)), &[NodeId(3)]);
    let after = applied(
        mt.clone(),
        &delete(&mt, &area, &policies(Ripple::All, false)).unwrap(),
    );
    assert_eq!(spans(&after, 0), [(0.0, 1.5), (1.5, 1.5), (5.0, 2.0)]);
    assert_eq!(spans(&after, 1), [(1.0, 0.5), (1.5, 0.5)]);
    let second = &after.tracks[1].take_lanes[0].regions[1];
    assert_eq!(
        second.content.as_window().unwrap().start,
        1.5,
        "reads on from where it was cut"
    );
    assert!(
        close(value(&after, 0, 0, 4.0), 5.0 / 8.0),
        "the gain at 5 is at 4"
    );
    assert_eq!(after.markers.len(), 1, "the marker at 2 was inside");
    assert_eq!(after.markers[0].at, Second(6.0));
}

/// **An insert opens time**: a region across the instant is cut there and
/// what is after moves on; the curve holds its value across the new time.
#[test]
fn an_insert_opens_time_on_its_lanes() {
    let mt = multitrack();
    let area = Area::range(&mt, Span::new(Second(2.0), Second(3.0)), &[NodeId(1)]);
    let after = applied(
        mt.clone(),
        &insert(&mt, &area, &Policies::default()).unwrap(),
    );
    assert_eq!(spans(&after, 0), [(0.0, 2.0), (3.0, 2.0), (7.0, 2.0)]);
    assert!(
        close(value(&after, 0, 0, 2.5), 0.25),
        "held across the opened time"
    );
    assert!(close(value(&after, 0, 0, 7.0), 0.75));
    assert_eq!(spans(&after, 1), spans(&mt, 1));
    assert_eq!(after.markers, mt.markers);
    let all = applied(
        mt.clone(),
        &insert(&mt, &area, &policies(Ripple::All, false)).unwrap(),
    );
    assert_eq!(spans(&all, 1), [(1.0, 1.0), (3.0, 1.0)]);
    assert_eq!(all.markers[0].at, Second(3.0));
}

/// **A crop keeps what is inside**: a region across an edge is cut, the
/// inside piece keeps its id, and a curve keeps its span.
#[test]
fn a_crop_keeps_what_is_inside() {
    let mt = multitrack();
    let area = Area::range(&mt, Span::new(Second(1.0), Second(7.0)), &[NodeId(1)]);
    let after = applied(mt.clone(), &crop(&mt, &area).unwrap());
    assert_eq!(spans(&after, 0), [(1.0, 3.0), (6.0, 1.0)]);
    let regions = &after.tracks[0].take_lanes[0].regions;
    assert_eq!((regions[0].id, regions[1].id), (NodeId(10), NodeId(11)));
    assert_eq!(regions[0].content.as_window().unwrap().start, 1.0);
    let points = &after.tracks[0].automation[0].points;
    assert_eq!(
        (points[0].at, points.last().unwrap().at),
        (Second(1.0), Second(7.0))
    );
}

/// **A toggle's curve stays steps** however a verb cuts it.
#[test]
fn a_mute_curve_cut_by_an_area_still_steps() {
    let mt = multitrack();
    let area = Area::range(&mt, Span::new(Second(4.0), Second(6.0)), &[NodeId(1)]);
    for intents in [
        delete(&mt, &area, &Policies::default()).unwrap(),
        insert(&mt, &area, &Policies::default()).unwrap(),
    ] {
        let after = applied(mt.clone(), &intents);
        let mute = &after.tracks[0].automation[1];
        let port = target::takes(mute).unwrap();
        for point in &mute.points[..mute.points.len() - 1] {
            let shape = point
                .data
                .0
                .get("shape")
                .and_then(serde_json::Value::as_i64);
            assert!(port.admits_shape(shape.map_or(envshape::SHAPE_LINEAR, |s| s as i32)));
        }
    }
}

/// **An area over two tracks and their curves pastes onto two others**, each
/// curve row onto the curve of its port there; a row with no curve of its
/// port where it lands is reported and written nowhere.
#[test]
fn an_area_over_two_tracks_pastes_onto_two_others_by_port() {
    let mt = multitrack();
    let area = Area::range(
        &mt,
        Span::new(Second(1.0), Second(3.0)),
        &[NodeId(1), NodeId(3)],
    );
    let copied = copy::copy_area(&mt, &area, HERE, &|_| None).unwrap();
    let Copied::Regions {
        rows, curves, span, ..
    } = &copied
    else {
        panic!("regions")
    };
    assert_eq!(*span, Some(Second(2.0)));
    assert_eq!(rows.len(), 2);
    assert_eq!(curves.len(), 3, "a's gain and mute, b's gain");
    // onto c and d: c has a gain and no mute, d has no curve at all
    let landing = Landing {
        at: Second(4.0),
        onto: Some(2),
    };
    let pasted = copy::paste(&mt, &copied, landing, HERE, &|_| None, &Policies::default()).unwrap();
    assert_eq!(pasted.dropped.len(), 2, "{:?}", pasted.dropped);
    assert!(pasted.dropped.iter().any(|d| d.contains("mute")));
    let after = applied(mt.clone(), &pasted.intents);
    assert_eq!(
        spans(&after, 2),
        [(4.0, 2.0)],
        "a's region 10 cut to [1, 3)"
    );
    assert_eq!(spans(&after, 3), [(4.0, 2.0)], "b's region 12");
    assert!(
        close(value(&after, 2, 0, 5.0), 0.25),
        "a's gain at 2, at 5 on c's gain"
    );
    assert!(
        close(value(&after, 2, 0, 3.0), 0.5),
        "c's gain outside the span unchanged"
    );
    assert!(close(value(&after, 2, 0, 7.0), 0.5));
    assert_eq!(
        after.tracks[2].automation[1].points, mt.tracks[2].automation[1].points,
        "the pan is not a gain"
    );
}

/// **The paste modes**: a merge goes over what is there, an overwrite clears
/// the span first, an insert opens time for it and moves on what is after.
#[test]
fn each_paste_mode_does_what_it_says_to_what_is_under_it() {
    let mt = multitrack();
    let copied = copy::copy(&mt, &[NodeId(12)], HERE, &|_| None, false).unwrap();
    let landing = Landing {
        at: Second(3.0),
        onto: Some(0),
    };
    let mode = |paste| Policies {
        paste,
        ..Policies::default()
    };
    let merged = applied(
        mt.clone(),
        &copy::paste(
            &mt,
            &copied,
            landing,
            HERE,
            &|_| None,
            &mode(PasteMode::Merge),
        )
        .unwrap()
        .intents,
    );
    assert_eq!(spans(&merged, 0), [(0.0, 4.0), (3.0, 2.0), (6.0, 2.0)]);
    let over = applied(
        mt.clone(),
        &copy::paste(
            &mt,
            &copied,
            landing,
            HERE,
            &|_| None,
            &mode(PasteMode::Overwrite),
        )
        .unwrap()
        .intents,
    );
    assert_eq!(spans(&over, 0), [(0.0, 3.0), (3.0, 2.0), (6.0, 2.0)]);
    let inserted = applied(
        mt.clone(),
        &copy::paste(
            &mt,
            &copied,
            landing,
            HERE,
            &|_| None,
            &mode(PasteMode::Insert),
        )
        .unwrap()
        .intents,
    );
    assert_eq!(
        spans(&inserted, 0),
        [(0.0, 3.0), (3.0, 2.0), (5.0, 1.0), (8.0, 2.0)]
    );
    // over every track, the sections after it go with it
    let mut named = mt.clone();
    named.sections = vec![crate::multitrack::sections::Section::new(
        NodeId(950),
        Span::new(Second(6.0), Second(8.0)),
        None,
    )];
    let all = Policies {
        ripple: Ripple::All,
        ..mode(PasteMode::Insert)
    };
    let pasted = copy::paste(&named, &copied, landing, HERE, &|_| None, &all).unwrap();
    let after = applied(named.clone(), &pasted.intents);
    assert_eq!(after.sections[0].span.start, Second(8.0));
}

/// **The overlap policies**, on a move a hand made: layered, both stay;
/// replaced, what is behind is cut away; crossfaded, the two fade over the
/// overlap.
#[test]
fn each_overlap_policy_changes_what_a_move_leaves() {
    let mt = multitrack();
    let moved = vec![MultitrackIntent::PlaceRegion {
        region: NodeId(11),
        track: NodeId(1),
        take_lane: NodeId(2),
        position: Second(3.0),
        layer: 0,
    }];
    let with = |overlap| Policies {
        overlap: Some(overlap),
        ..Policies::default()
    };
    let layered = applied(
        mt.clone(),
        &settle(&mt, moved.clone(), &with(Overlap::Layer)),
    );
    assert_eq!(spans(&layered, 0), [(0.0, 4.0), (3.0, 2.0)]);
    let replaced = applied(
        mt.clone(),
        &settle(&mt, moved.clone(), &with(Overlap::Replace)),
    );
    assert_eq!(spans(&replaced, 0), [(0.0, 3.0), (3.0, 2.0)]);
    let crossed = settle(&mt, moved.clone(), &with(Overlap::Crossfade));
    assert!(
        crossed
            .iter()
            .any(|i| matches!(i, MultitrackIntent::FadeRegion { .. }))
    );
    let default = settle(&mt, moved, &Policies::default());
    assert_eq!(
        default.len(),
        1,
        "the multitrack's default here is to layer"
    );
}

/// **A region moved while automation follows carries its track's curve
/// span**, and the curve outside the span, where it left and where it went,
/// keeps its slope.
#[test]
fn a_region_moved_with_automation_following_carries_its_curve_span() {
    let mt = multitrack();
    let moved = vec![MultitrackIntent::PlaceRegion {
        region: NodeId(12),
        track: NodeId(5),
        take_lane: NodeId(6),
        position: Second(5.0),
        layer: 0,
    }];
    let after = applied(
        mt.clone(),
        &settle(&mt, moved.clone(), &policies(Ripple::Off, true)),
    );
    // b's gain was flat at 1 under [1, 3): c's gain says 1 over [5, 7)
    assert!(close(value(&after, 2, 0, 6.0), 1.0));
    assert!(
        close(value(&after, 2, 0, 4.0), 0.5),
        "c's gain before the span unchanged"
    );
    assert!(close(value(&after, 2, 0, 7.5), 0.5), "and after it");
    assert!(
        close(value(&after, 1, 0, 2.0), 1.0),
        "where it left, the values around it"
    );
    let still = applied(
        mt.clone(),
        &settle(&mt, moved, &policies(Ripple::Off, false)),
    );
    assert!(
        close(value(&still, 2, 0, 6.0), 0.5),
        "without following, nothing moves"
    );
}

/// **A copy of regions while automation follows** takes its track's curves
/// under it, which a paste writes where it lands.
#[test]
fn a_copy_of_regions_takes_its_curves_while_automation_follows() {
    let mt = multitrack();
    let copied = copy::copy(&mt, &[NodeId(10)], HERE, &|_| None, true).unwrap();
    let Copied::Regions { curves, .. } = &copied else {
        panic!("regions")
    };
    assert_eq!(curves.len(), 2);
    let landing = Landing {
        at: Second(0.0),
        onto: Some(2),
    };
    let pasted = copy::paste(&mt, &copied, landing, HERE, &|_| None, &Policies::default()).unwrap();
    let after = applied(mt.clone(), &pasted.intents);
    assert!(close(value(&after, 2, 0, 2.0), 0.25), "a's gain at 2 on c");
    assert!(close(value(&after, 2, 0, 6.0), 0.5));
}

/// **A take stays under its comp when time moves**: opened, closed or cropped,
/// in every lane of the track, under each ripple; taking regions out and
/// leaving their time is the comp's alone.
#[test]
fn time_opened_closed_or_cropped_is_every_take_lane_s() {
    let mut m = multitrack();
    let mut take = m.tracks[0].take_lanes[0].clone();
    take.id = NodeId(900);
    for (n, region) in take.regions.iter_mut().enumerate() {
        region.id = NodeId(901 + n as u64);
        region.automation.clear();
    }
    m.tracks[0].take_lanes.push(take);
    let lane = |m: &Multitrack, at: usize| -> Vec<(f64, f64)> {
        let regions = &m.tracks[0].take_lanes[at].regions;
        regions.iter().map(|r| (r.position.0, r.length.0)).collect()
    };
    let area = Area::range(&m, Span::new(Second(1.0), Second(3.0)), &[]);
    let mut after = vec![crop(&m, &area).unwrap()];
    for ripple in [Ripple::Track, Ripple::All] {
        after.push(delete(&m, &area, &policies(ripple, false)).unwrap());
    }
    for ripple in [Ripple::Off, Ripple::Track, Ripple::All] {
        after.push(insert(&m, &area, &policies(ripple, false)).unwrap());
    }
    for intents in after {
        let after = applied(m.clone(), &intents);
        assert_ne!(lane(&after, 0), lane(&m, 0));
        assert_eq!(lane(&after, 1), lane(&after, 0));
    }
    let cut = delete(&m, &area, &policies(Ripple::Off, false)).unwrap();
    assert_eq!(lane(&applied(m.clone(), &cut), 1), lane(&m, 1));
}

/// **The butt edge of a cut is the two halves' together**: once the other half
/// is removed, moved away, moved over another region or read backwards, the
/// edge is the region's own again. A 0 somebody stated is kept.
#[test]
fn the_edge_of_a_cut_goes_with_the_half_it_was_shared_with() {
    let whole = multitrack();
    let split = super::super::regions::split_at(&whole, &[NodeId(10)], &[Second(2.0)]).unwrap();
    let cut = applied(whole, &split);
    let lane = |mt: &Multitrack| mt.take_lane(NodeId(2)).unwrap().1.regions.clone();
    let halves = lane(&cut);
    let (first, second) = (halves[0].clone(), halves[1].clone());
    assert!(first.fade_out.as_ref().is_some_and(|f| f.cut));
    assert!(second.fade_in.as_ref().is_some_and(|f| f.cut));
    let policies = Policies::default();
    let of = |mt: &Multitrack, id| mt.regions().find(|r| r.id == id).unwrap().clone();

    let left = applied(cut.clone(), &remove(&cut, &[second.id], &policies));
    assert_eq!(of(&left, first.id).fade_out, None);
    let left = applied(cut.clone(), &remove(&cut, &[first.id], &policies));
    assert_eq!(of(&left, second.id).fade_in, None);

    let placed = |id, position| MultitrackIntent::PlaceRegion {
        region: id,
        track: NodeId(1),
        take_lane: NodeId(2),
        position: Second(position),
        layer: 0,
    };
    for overlap in [Overlap::Layer, Overlap::Replace, Overlap::Crossfade] {
        let policies = Policies {
            overlap: Some(overlap),
            ..Policies::default()
        };
        let away = settle(&cut, vec![placed(second.id, 20.0)], &policies);
        let away = applied(cut.clone(), &away);
        assert_eq!(of(&away, first.id).fade_out, None, "{overlap:?}");
        assert_eq!(of(&away, second.id).fade_in, None, "{overlap:?}");
        // both of them together are still one cut
        let both = vec![placed(second.id, 22.0), placed(first.id, 20.0)];
        let both = applied(cut.clone(), &settle(&cut, both, &policies));
        assert_eq!(of(&both, first.id).fade_out, first.fade_out);
        assert_eq!(of(&both, second.id).fade_in, second.fade_in);
    }
    // over its other half it is an overlap as any other
    let crossing = Policies {
        overlap: Some(Overlap::Crossfade),
        ..Policies::default()
    };
    let over = settle(&cut, vec![placed(second.id, 1.0)], &crossing);
    let over = applied(cut.clone(), &over);
    assert!(of(&over, second.id).fade_in.is_some_and(|f| f.crossfade));

    let back = super::super::regions::reverse(&cut, &[second.id]).unwrap();
    let back = applied(cut.clone(), &back);
    assert_eq!(of(&back, first.id).fade_out, None);
    assert_eq!(of(&back, second.id).fade_in, None);

    let mut stated = cut.clone();
    for region in &mut stated.tracks[0].take_lanes[0].regions {
        if region.id == first.id {
            region.fade_out = Some(crate::multitrack::Fade::of(Second(0.0)));
        }
    }
    let left = applied(stated.clone(), &remove(&stated, &[second.id], &policies));
    assert_eq!(
        of(&left, first.id).fade_out,
        Some(crate::multitrack::Fade::of(Second(0.0)))
    );
}
