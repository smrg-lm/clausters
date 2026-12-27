//! The sections' verbs over a small multitrack.

use super::*;
use crate::multitrack::{Content, Region, Track, Window};
use crate::{Lifetime, SourceId, SourceRef};

fn region(id: u64, at: f64, length: f64) -> Region {
    let window = Window {
        source: SourceRef {
            source: SourceId(1),
            lifetime: Lifetime::Session,
            generation: 0,
            range: None,
        },
        start: 0.0,
        duration: 60.0,
    };
    Region::new(
        NodeId(id),
        Second(at),
        Second(length),
        Content::window(window),
    )
}

/// Two tracks, a region each over [0, 4) and one over [4, 8) on the first,
/// a marker at 2 and two sections, the intro [0, 4) and the verse [4, 8).
fn song() -> Multitrack {
    let mut a = Track::new(NodeId(1), NodeId(2));
    a.take_lanes[0].regions = vec![region(10, 0.0, 4.0), region(11, 4.0, 4.0)];
    let mut b = Track::new(NodeId(3), NodeId(4));
    b.take_lanes[0].regions = vec![region(12, 0.0, 4.0)];
    Multitrack {
        tracks: vec![a, b],
        markers: vec![Marker::new(NodeId(20), Second(2.0)).named("hit")],
        sections: vec![
            Section::new(
                NodeId(30),
                Span::new(Second(0.0), Second(4.0)),
                Some("intro".into()),
            ),
            Section::new(
                NodeId(31),
                Span::new(Second(4.0), Second(8.0)),
                Some("verse".into()),
            ),
        ],
        ..Multitrack::default()
    }
}

fn positions(m: &Multitrack, t: usize) -> Vec<f64> {
    m.tracks[t].take_lanes[0]
        .regions
        .iter()
        .map(|r| r.position.0)
        .collect()
}

/// **A section copied takes everything it covers**: the intro copied to 8
/// puts both tracks' regions there and its marker, a new section named as
/// it is, and nothing before it moves.
#[test]
fn a_section_copied_takes_what_it_covers() {
    let m = song();
    let after = applied(&m, &copy(&m, NodeId(30), Second(8.0)).unwrap()).unwrap();
    assert_eq!(positions(&after, 0), vec![0.0, 4.0, 8.0]);
    assert_eq!(positions(&after, 1), vec![0.0, 8.0]);
    assert_eq!(after.markers.len(), 2, "its marker copied");
    assert!(after.markers.iter().any(|mk| mk.at == Second(10.0)));
    assert_eq!(after.sections.len(), 3);
    assert_eq!(after.sections[2].name.as_deref(), Some("intro"));
    assert_eq!(after.sections[2].span, Span::new(Second(8.0), Second(12.0)));
}

/// **A section copied carries every take lane**: an alternate under the
/// intro is copied into its own lane, cut at the section's edges, and the
/// lane that plays is still the one it was.
#[test]
fn a_section_copied_carries_the_lanes_not_played() {
    let mut m = song();
    let mut alternate = crate::multitrack::TakeLane::new(NodeId(5));
    alternate.regions = vec![region(13, 1.0, 5.0)];
    m.tracks[0].take_lanes.push(alternate);
    let after = applied(&m, &copy(&m, NodeId(30), Second(8.0)).unwrap()).unwrap();
    assert_eq!(after.tracks[0].active, 0, "the comp still plays");
    let lane: Vec<(f64, f64)> = after.tracks[0].take_lanes[1]
        .regions
        .iter()
        .map(|r| (r.position.0, r.length.0))
        .collect();
    assert_eq!(
        lane,
        vec![(1.0, 5.0), (9.0, 3.0)],
        "the alternate, and its copy cut at the section's end"
    );
    assert_eq!(
        positions(&after, 0),
        vec![0.0, 4.0, 8.0],
        "the comp as before"
    );
}

/// **A section copied into the middle opens time**: the intro copied to 4
/// moves the verse, its regions and its section on.
#[test]
fn a_section_copied_inside_moves_what_is_after_it() {
    let m = song();
    let after = applied(&m, &copy(&m, NodeId(30), Second(4.0)).unwrap()).unwrap();
    assert_eq!(positions(&after, 0), vec![0.0, 4.0, 8.0]);
    let verse = after.sections.iter().find(|s| s.id == NodeId(31)).unwrap();
    assert_eq!(verse.span.start, Second(8.0), "the verse moved on");
}

/// **A section deleted closes the gap**, its regions and its section gone.
#[test]
fn a_section_deleted_closes_up() {
    let m = song();
    let after = applied(&m, &delete(&m, NodeId(30)).unwrap()).unwrap();
    assert_eq!(positions(&after, 0), vec![0.0]);
    assert!(positions(&after, 1).is_empty());
    assert_eq!(after.sections.len(), 1);
    assert_eq!(
        after.sections[0].span.start,
        Second(0.0),
        "the verse moved back"
    );
    assert!(after.markers.is_empty(), "the marker inside it went");
}

/// **The chain flattened is the timeline**: verse, intro, verse played one
/// after another from the start.
#[test]
fn a_chain_flattened_is_the_timeline() {
    let mut m = song();
    m.chain = vec![NodeId(31), NodeId(30), NodeId(31)];
    let after = applied(&m, &flatten(&m).unwrap()).unwrap();
    assert_eq!(positions(&after, 0), vec![0.0, 4.0, 8.0]);
    assert_eq!(positions(&after, 1), vec![4.0], "the intro's only region");
    assert_eq!(after.sections.len(), 3);
    assert!(after.chain.is_empty());
    assert!(flatten(&after).is_err(), "nothing left to flatten");
}

/// **The lanes a track does not play go with the time**: a section deleted, a
/// section copied before a take and the chain flattened leave the take where
/// the comp it was recorded with is.
#[test]
fn a_take_goes_with_the_time_as_the_comp_does() {
    let mut m = song();
    let mut take = m.tracks[0].take_lanes[0].clone();
    take.id = NodeId(5);
    for (n, region) in take.regions.iter_mut().enumerate() {
        region.id = NodeId(50 + n as u64);
    }
    m.tracks[0].take_lanes.push(take);
    m.chain = vec![NodeId(31), NodeId(30), NodeId(31)];
    let lane = |m: &Multitrack, at: usize| -> Vec<(f64, f64)> {
        let regions = &m.tracks[0].take_lanes[at].regions;
        regions.iter().map(|r| (r.position.0, r.length.0)).collect()
    };
    for intents in [
        delete(&m, NodeId(30)).unwrap(),
        copy(&m, NodeId(31), Second(0.0)).unwrap(),
        flatten(&m).unwrap(),
    ] {
        let after = applied(&m, &intents).unwrap();
        assert!(!lane(&after, 1).is_empty());
        assert_eq!(lane(&after, 1), lane(&after, 0));
    }
}
