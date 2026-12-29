use super::*;
use crate::intent::{Against, Rules};
use crate::multitrack::edit::apply;
use crate::multitrack::{Automation, Track, Window};
use crate::{Lifetime, Opaque, Point};

fn source(id: u64) -> SourceRef {
    SourceRef {
        source: SourceId(id),
        lifetime: Lifetime::Session,
        generation: 0,
        range: None,
    }
}

fn region(id: u64, at: f64, length: f64) -> Region {
    let window = Window {
        source: source(1),
        start: 1.0,
        duration: 10.0,
    };
    Region::new(
        NodeId(id),
        Second(at),
        Second(length),
        Content::window(window),
    )
}

/// Two tracks: regions 10 (0 to 2) and 11 (4 to 6) on the first, 20 (1 to
/// 3) on the second.
fn holding() -> Multitrack {
    let mut a = Track::new(NodeId(1), NodeId(2));
    a.take_lanes[0].regions = vec![region(10, 0.0, 2.0), region(11, 4.0, 2.0)];
    let mut b = Track::new(NodeId(3), NodeId(4));
    b.take_lanes[0].regions = vec![region(20, 1.0, 2.0)];
    Multitrack {
        tracks: vec![a, b],
        ..Multitrack::default()
    }
}

fn run(m: &Multitrack, edits: Edits) -> Multitrack {
    let mut out = m.clone();
    for intent in edits.expect("the verb is done") {
        let done = apply(&mut out, &intent, &Against::unstated(), &Rules::none());
        assert!(done.applied, "{intent:?}: {:?}", done.reason);
    }
    out
}

fn get(m: &Multitrack, id: u64) -> Region {
    m.locate(NodeId(id)).expect("there").2.clone()
}

fn plain() -> Policies {
    Policies::default()
}

fn ids(list: &[u64]) -> Vec<NodeId> {
    list.iter().map(|i| NodeId(*i)).collect()
}

/// **A nudge moves the regions, a group whole, and stops at the start.**
#[test]
fn a_nudge_moves_a_group_whole_and_stops_at_the_start() {
    let mut m = holding();
    let grouped = run(&m, group(&m, &ids(&[10, 20])).map(|(e, _)| e));
    m = grouped;
    let after = run(&m, nudge(&m, &ids(&[10]), 0.5, &plain()));
    assert_eq!(get(&after, 10).position, Second(0.5));
    assert_eq!(get(&after, 20).position, Second(1.5), "its group with it");
    assert_eq!(get(&after, 11).position, Second(4.0), "not in it");
    let back = run(&m, nudge(&m, &ids(&[10]), -5.0, &plain()));
    assert_eq!(
        get(&back, 10).position,
        Second(0.0),
        "no earlier than the start"
    );
}

/// **A locked region is left where it is**, and an edit naming it is
/// refused; an edit that changes the lock may move it.
#[test]
fn a_lock_holds_what_it_says_and_is_itself_an_edit() {
    let m = holding();
    let locked = run(
        &m,
        lock(
            &m,
            &ids(&[10]),
            Lock {
                position: true,
                ..Lock::OPEN
            },
        ),
    );
    assert!(nudge(&locked, &ids(&[10]), 1.0, &plain()).is_err());
    let after = run(&locked, nudge(&locked, &ids(&[10, 11]), 1.0, &plain()));
    assert_eq!(get(&after, 10).position, Second(0.0), "locked: left");
    assert_eq!(get(&after, 11).position, Second(5.0), "the other moved");
    let mut direct = locked.clone();
    let refused = apply(
        &mut direct,
        &MultitrackIntent::PlaceRegion {
            region: NodeId(10),
            track: NodeId(1),
            take_lane: NodeId(2),
            position: Second(3.0),
            layer: 0,
        },
        &Against::unstated(),
        &Rules::none(),
    );
    assert!(!refused.applied);
    assert!(refused.reason.unwrap().contains("locked"));
    // a length lock lets it move and not be trimmed
    let trimmed = trim_to(&locked, &ids(&[10]), None, Some(Second(1.0)), &plain());
    assert_eq!(
        run(&locked, trimmed).locate(NodeId(10)).unwrap().2.length,
        Second(1.0)
    );
    // the lock undone by the edit before it puts back what it held
    let open = run(&locked, lock(&locked, &ids(&[10]), Lock::OPEN));
    assert_eq!(open.tracks, m.tracks);
}

/// **A spot lands the earliest snap point on the instant**; a spot to the
/// time stamp puts the material where it was recorded.
#[test]
fn a_spot_lands_the_snap_point() {
    let m = holding();
    let snapped = run(&m, snap_point(&m, NodeId(11), Second(4.5)));
    assert_eq!(get(&snapped, 11).snap, Second(0.5));
    let after = run(&snapped, spot(&snapped, &ids(&[11]), Second(8.0), &plain()));
    assert_eq!(get(&after, 11).position, Second(7.5));
    let stamped = run(&m, spot_stamped(&m, &ids(&[11]), &|_| Some(20.0), &plain()));
    assert_eq!(
        get(&stamped, 11).position,
        Second(21.0),
        "the stamp plus the window's start"
    );
    assert!(spot_stamped(&m, &ids(&[11]), &|_| None, &plain()).is_err());
}

/// **A snap point stays over its material, in the half that has it**, and
/// goes back to the start once a trim or a split leaves its material out; a
/// region that names none snaps by the start of each piece.
#[test]
fn a_snap_point_follows_its_material() {
    let m = holding();
    // region 11 runs 4 to 6; its snap point at 4.5
    let snapped = run(&m, snap_point(&m, NodeId(11), Second(4.5)));
    let split = run(&snapped, split_at(&snapped, &ids(&[11]), &[Second(5.0)]));
    let halves: Vec<Second> = split.tracks[0].take_lanes[0]
        .regions
        .iter()
        .filter(|r| r.position.0 >= 4.0)
        .map(|r| r.snap)
        .collect();
    assert_eq!(halves, [Second(0.5), Second::ZERO], "the first half has it");
    let plain_split = run(&m, split_at(&m, &ids(&[11]), &[Second(5.0)]));
    assert!(
        plain_split.tracks[0].take_lanes[0]
            .regions
            .iter()
            .all(|r| r.snap == Second::ZERO),
        "no snap point, none made"
    );
    let trimmed = run(
        &snapped,
        trim_to(&snapped, &ids(&[11]), Some(Second(4.25)), None, &plain()),
    );
    assert_eq!(
        get(&trimmed, 11).snap,
        Second(0.25),
        "over the same instant"
    );
    let past = run(
        &snapped,
        trim_to(&snapped, &ids(&[11]), Some(Second(4.75)), None, &plain()),
    );
    assert_eq!(
        get(&past, 11).snap,
        Second::ZERO,
        "its material trimmed away"
    );
}

/// **Repeat lays copies end to end; linked, they share what they read.**
#[test]
fn a_repeat_lays_copies_end_to_end_and_links_them_when_asked() {
    let m = holding();
    let after = run(
        &m,
        repeat(&m, &ids(&[11]), 2, false, &plain()).map(|c| c.intents),
    );
    let lane = &after.tracks[0].take_lanes[0].regions;
    let at: Vec<f64> = lane.iter().map(|r| r.position.get()).collect();
    assert_eq!(at, vec![0.0, 4.0, 6.0, 8.0]);
    assert!(lane.iter().all(|r| r.link.is_none()), "independent");
    let linked_copies = run(
        &m,
        repeat(&m, &ids(&[11]), 2, true, &plain()).map(|c| c.intents),
    );
    let links: Vec<Option<u64>> = linked_copies.tracks[0].take_lanes[0]
        .regions
        .iter()
        .map(|r| r.link)
        .collect();
    assert_eq!(links[0], None);
    assert!(links[1].is_some() && links[1..].iter().all(|l| *l == links[1]));
    // **an edit of what one reads reaches the others, and not an unlinked one**
    let copy = linked_copies.tracks[0].take_lanes[0].regions[2].id;
    let reversed = run(&linked_copies, reverse(&linked_copies, &[copy]));
    assert!(
        reversed.tracks[0].take_lanes[0].regions[1..]
            .iter()
            .all(|r| r.reverse)
    );
    assert!(!get(&reversed, 10).reverse);
    let slid = run(&linked_copies, slip(&linked_copies, &[copy], 0.25));
    assert!(
        slid.tracks[0].take_lanes[0].regions[1..].iter().all(|r| r
            .content
            .as_window()
            .unwrap()
            .start
            == 0.75)
    );
    // made unique, it is edited alone
    let alone = run(&linked_copies, unique(&linked_copies, &[copy]));
    let alone_reversed = run(&alone, reverse(&alone, &[copy]));
    assert_eq!(
        alone_reversed.tracks[0].take_lanes[0]
            .regions
            .iter()
            .filter(|r| r.reverse)
            .count(),
        1
    );
}

/// **Duplicate is a repeat of one**, and **fill** repeats until the range
/// ends, the last copy cut there.
#[test]
fn a_fill_cuts_the_last_copy_at_the_range_end() {
    let m = holding();
    let after = run(
        &m,
        fill(&m, &ids(&[11]), Second(9.0), &plain()).map(|c| c.intents),
    );
    let lane = &after.tracks[0].take_lanes[0].regions;
    let spans: Vec<(f64, f64)> = lane
        .iter()
        .map(|r| (r.position.get(), r.end().get()))
        .collect();
    assert_eq!(spans, vec![(0.0, 2.0), (4.0, 6.0), (6.0, 8.0), (8.0, 9.0)]);
}

/// **Mute toggles the set**: muted unless all are.
#[test]
fn mute_mutes_unless_every_one_is() {
    let m = holding();
    let once = run(&m, mute(&m, &ids(&[10, 11]), None));
    assert!(get(&once, 10).muted && get(&once, 11).muted);
    let twice = run(&once, mute(&once, &ids(&[10, 11]), None));
    assert!(!get(&twice, 10).muted && !get(&twice, 11).muted);
}

/// **A trim to a range pulls both edges in**, the window sliding with the
/// left one.
#[test]
fn a_trim_to_a_range_slides_the_window_with_the_left_edge() {
    let m = holding();
    let after = run(
        &m,
        trim_to(
            &m,
            &ids(&[11]),
            Some(Second(4.5)),
            Some(Second(5.5)),
            &plain(),
        ),
    );
    let r = get(&after, 11);
    assert_eq!((r.position, r.length), (Second(4.5), Second(1.0)));
    assert_eq!(r.content.as_window().unwrap().start, 1.5);
}

/// **Quantize puts snap points on the grid**; **align** puts an edge at an
/// instant.
#[test]
fn quantize_and_align_move_what_they_name() {
    let mut m = holding();
    m.tracks[0].take_lanes[0].regions[1].position = Second(4.3);
    let after = run(&m, quantize(&m, &ids(&[11]), &|t| t.round(), &plain()));
    assert_eq!(get(&after, 11).position, Second(4.0));
    let ends = run(
        &m,
        align(&m, &ids(&[11, 20]), Edge::End, Second(10.0), &plain()),
    );
    assert_eq!(get(&ends, 11).end(), Second(10.0));
    assert_eq!(get(&ends, 20).end(), Second(10.0));
}

/// **A split at instants cuts each region at the ones inside it**, the
/// pieces reading on from each other.
#[test]
fn a_split_at_instants_cuts_inside_only() {
    let m = holding();
    let after = run(
        &m,
        split_at(&m, &ids(&[11]), &[Second(4.5), Second(5.0), Second(9.0)]),
    );
    let lane = &after.tracks[0].take_lanes[0].regions;
    assert_eq!(lane.len(), 4);
    let starts: Vec<f64> = lane[1..]
        .iter()
        .map(|r| r.content.as_window().unwrap().start)
        .collect();
    assert_eq!(starts, vec![1.0, 1.5, 2.0]);
}

/// **A cut leaves every box where it was in the stack**: the piece after it
/// starts later than the box that was over it and is still under that one, in
/// the picture and in the file; and a region's layer is what stacks it.
#[test]
fn a_cut_changes_nobodys_place_in_the_stack() {
    let mut m = holding();
    m.tracks[0].take_lanes[0].regions = vec![
        region(10, 0.0, 8.0),
        Region {
            content: Content::window(Window {
                source: source(2),
                start: 0.0,
                duration: 10.0,
            }),
            ..region(11, 1.0, 5.0)
        },
    ];
    let drawn = |m: &Multitrack| -> Vec<u64> {
        let boxes = crate::multitrack::picture::boxes(m);
        (boxes.iter())
            .filter(|b| b.position.0 < 3.0 && (b.position + b.length).0 > 3.0)
            .map(|b| b.region.0)
            .collect()
    };
    assert_eq!(drawn(&m), [10, 11]);
    // by the verb a hand asks for, by the edit a script makes, by an area
    let split = MultitrackIntent::SplitRegion {
        region: NodeId(10),
        at: Second(2.0),
        left: NodeId(30),
        right: NodeId(31),
        left_content: None,
        right_content: None,
    };
    for after in [
        run(&m, split_at(&m, &ids(&[10]), &[Second(2.0)])),
        run(&m, Ok(vec![split])),
    ] {
        let over = drawn(&after);
        assert_eq!((over.len(), over[1]), (2, 11), "{over:?}");
    }
    m.tracks[0].take_lanes[0].regions[0].layer = 1;
    assert_eq!(drawn(&m), [11, 10], "the layer is what is on top");
}

/// **Strip takes the silent spans out**, what is left reading what it read.
#[test]
fn strip_takes_the_silent_spans_out() {
    let m = holding();
    let after = run(
        &m,
        strip(&m, &ids(&[11]), &|_| vec![(Second(4.5), Second(5.0))], 0.0),
    );
    let pieces: Vec<(f64, f64, f64)> = after.tracks[0].take_lanes[0].regions[1..]
        .iter()
        .map(|r| {
            (
                r.position.get(),
                r.end().get(),
                r.content.as_window().unwrap().start,
            )
        })
        .collect();
    assert_eq!(pieces, vec![(4.0, 4.5, 1.0), (5.0, 6.0, 2.0)]);
}

/// **The pad is kept beside what sounds, and nowhere else**: a silence at the
/// region's own edge goes to it, and one that is all of it takes it whole.
#[test]
fn strip_leaves_no_sliver_at_an_edge_that_is_silent() {
    let m = holding();
    let left = |spans: &[(f64, f64)]| -> Vec<(f64, f64)> {
        let spans: Vec<_> = spans.iter().map(|&(a, b)| (Second(a), Second(b))).collect();
        let after = run(&m, strip(&m, &ids(&[11]), &|_| spans.clone(), 0.1));
        (after.tracks[0].take_lanes[0].regions[1..].iter())
            .map(|r| (r.position.get(), r.end().get()))
            .collect()
    };
    assert_eq!(left(&[(4.0, 4.5), (5.5, 6.0)]), [(4.4, 5.6)]);
    assert_eq!(left(&[(4.5, 5.5)]), [(4.0, 4.6), (5.4, 6.0)]);
    assert_eq!(left(&[(4.0, 6.0)]), []);
}

/// **A reverse reads the same span the other way**, mirrors the curves and
/// the snap point, swaps the fades, and twice is nothing; a split of it
/// reads on backwards.
#[test]
fn a_reverse_reads_the_same_span_backwards() {
    let mut m = holding();
    {
        let r = &mut m.tracks[0].take_lanes[0].regions[1];
        r.snap = Second(0.5);
        r.fade_in = Some(crate::multitrack::Fade::of(Second(0.1)));
        let mut curve = Automation::new(NodeId(50), Opaque(serde_json::json!({"port": "gain"})));
        curve.points = vec![
            Point {
                at: Second(0.0),
                value: 0.0,
                data: Opaque::none(),
            },
            Point {
                at: Second(0.5),
                value: 1.0,
                data: Opaque::none(),
            },
        ];
        r.automation.push(curve);
    }
    let after = run(&m, reverse(&m, &ids(&[11])));
    let r = get(&after, 11);
    assert!(r.reverse);
    assert_eq!(
        r.content.as_window().unwrap().start,
        3.0,
        "from the end of what it shows"
    );
    assert_eq!(r.rate(), -1.0);
    assert_eq!(r.snap, Second(1.5));
    assert_eq!(r.fade_out.as_ref().unwrap().length, Second(0.1));
    let at: Vec<f64> = r.automation[0].points.iter().map(|p| p.at.get()).collect();
    assert_eq!(at, vec![1.5, 2.0]);
    let split = run(&after, split_at(&after, &ids(&[11]), &[Second(5.0)]));
    let second = &split.tracks[0].take_lanes[0].regions[2];
    assert_eq!(
        second.content.as_window().unwrap().start,
        2.0,
        "reads on backwards"
    );
    let twice = run(&after, reverse(&after, &ids(&[11])));
    assert_eq!(twice.tracks, m.tracks);
}

/// **The channel modes are matrices, and polarity is a row times -1.**
#[test]
fn channel_modes_and_polarity_are_matrices() {
    let m = holding();
    let stereo = |_: SourceId| Some(2);
    let swapped = run(&m, channels(&m, &ids(&[10]), "swap", &stereo));
    assert_eq!(get(&swapped, 10).matrix, Some(Matrix::Routing(vec![1, 0])));
    let mono = run(&m, channels(&m, &ids(&[10]), "mono", &stereo));
    assert_eq!(
        get(&mono, 10).matrix,
        Some(Matrix::Gains(vec![vec![0.5, 0.5], vec![0.5, 0.5]]))
    );
    let inverted = run(&m, polarity(&m, &ids(&[10]), Some(0), &stereo));
    assert_eq!(
        get(&inverted, 10).matrix,
        Some(Matrix::Gains(vec![vec![-1.0, 0.0], vec![0.0, 1.0]]))
    );
    let back = run(
        &inverted,
        polarity(&inverted, &ids(&[10]), Some(0), &stereo),
    );
    assert_eq!(get(&back, 10).matrix, None, "inverted twice, as it was");
    let normal = run(&swapped, channels(&swapped, &ids(&[10]), "normal", &stereo));
    assert_eq!(get(&normal, 10).matrix, None);
    assert!(channels(&m, &ids(&[10]), "swap", &|_| Some(1)).is_err());
}

/// **Normalize writes the level** its peak reaches the target with.
#[test]
fn normalize_writes_the_level() {
    let m = holding();
    let after = run(
        &m,
        normalize(
            &m,
            &ids(&[10, 11]),
            &|id| (id == NodeId(10)).then_some(0.25),
            1.0,
        ),
    );
    assert_eq!(get(&after, 10).level, 4.0);
    assert_eq!(get(&after, 11).level, 1.0, "not measured: as it was");
}

/// **Paste attributes writes the facets chosen**; **propagate** writes a
/// region's onto the others of its source.
#[test]
fn attributes_are_pasted_by_facet() {
    let m = holding();
    let mut from = region(99, 0.0, 1.0);
    from.level = 0.5;
    from.pan = 0.25;
    from.name = Some("lead".into());
    let after = run(
        &m,
        paste_attributes(&m, &ids(&[11]), &from, &[Facet::Level]),
    );
    let r = get(&after, 11);
    assert_eq!((r.level, r.pan), (0.5, 0.25));
    assert_eq!(r.name, None, "only the facet chosen");
    let mut m2 = m.clone();
    m2.tracks[0].take_lanes[0].regions[0].level = 2.0;
    let spread = run(
        &m2,
        propagate(&m2, NodeId(10), &[Facet::Level], Kin::Source),
    );
    assert_eq!(get(&spread, 11).level, 2.0);
    assert_eq!(get(&spread, 20).level, 2.0);
}

/// **Replace the source** of a region, or of every region of its source.
#[test]
fn replace_source_names_another() {
    let m = holding();
    let one = run(&m, replace_source(&m, &ids(&[10]), &source(7), 3.0, false));
    assert_eq!(get(&one, 10).content.source(), Some(SourceId(7)));
    assert_eq!(get(&one, 11).content.source(), Some(SourceId(1)));
    let all = run(&m, replace_source(&m, &ids(&[10]), &source(7), 3.0, true));
    assert!(
        all.regions()
            .all(|r| r.content.source() == Some(SourceId(7)))
    );
}

/// **A group is acted on whole, and undone whole**; a paste of a group is
/// a group of its own.
#[test]
fn a_group_is_acted_on_whole() {
    let m = holding();
    let (edits, number) = group(&m, &ids(&[10, 20])).unwrap();
    let grouped_m = run(&m, Ok(edits));
    assert_eq!(get(&grouped_m, 20).group, Some(number));
    let muted = run(&grouped_m, mute(&grouped_m, &ids(&[20]), Some(true)));
    assert!(get(&muted, 10).muted, "the group whole");
    let copied =
        super::super::copy::copy(&grouped_m, &ids(&[10, 20]), "", &|_| None, false).unwrap();
    let pasted = super::super::copy::paste(
        &grouped_m,
        &copied,
        super::super::copy::Landing {
            at: Second(10.0),
            onto: None,
        },
        "",
        &|_| None,
        &plain(),
    )
    .unwrap();
    let after = run(&grouped_m, Ok(pasted.intents));
    let copies: Vec<Option<u64>> = after
        .regions()
        .filter(|r| r.position.get() >= 10.0)
        .map(|r| r.group)
        .collect();
    assert_eq!(copies.len(), 2);
    assert!(copies[0].is_some() && copies[0] == copies[1] && copies[0] != Some(number));
    let ungrouped = run(&grouped_m, ungroup(&grouped_m, &ids(&[10])));
    assert!(ungrouped.regions().all(|r| r.group.is_none()));
}

/// **The timebase is set per region**, time written as none.
#[test]
fn a_timebase_is_set_and_time_is_none() {
    let m = holding();
    let beats = run(&m, timebase(&m, &ids(&[10]), Some(Timebase::Beats)));
    assert_eq!(get(&beats, 10).timebase, Some(Timebase::Beats));
    let time = run(&beats, timebase(&beats, &ids(&[10]), Some(Timebase::Time)));
    assert_eq!(get(&time, 10).timebase, None);

    // on a track fixed on the beats, time is said: nothing said is the track's
    let mut m = beats;
    let track = m.locate(NodeId(10)).expect("the region").0.id;
    (m.tracks.iter_mut().find(|t| t.id == track).unwrap()).timebase = Some(Timebase::Beats);
    let time = run(&m, timebase(&m, &ids(&[10]), Some(Timebase::Time)));
    assert_eq!(get(&time, 10).timebase, Some(Timebase::Time));
}

/// **A fade is given its shape and keeps its length**: one on the default
/// takes a fade of its own, and one the crossfade wrote stays the crossfade's,
/// so its length goes on following the overlap with the shape chosen.
#[test]
fn a_fade_takes_a_shape_and_keeps_its_length() {
    use clausters_core::math::envshape::{SHAPE_LINEAR, SHAPE_SINE};
    let mut m = holding();
    let base = m.defaults.fade.clone().expect("a default fade");
    m = run(&m, shape_fade(&m, &ids(&[10]), true, SHAPE_LINEAR, 0.0));
    let held = get(&m, 10);
    let fade = held.fade_in.expect("a fade of its own");
    assert_eq!((fade.length, fade.shape), (base.length, SHAPE_LINEAR));
    assert_eq!(held.fade_out, None, "the other edge is left as it was");
    // the shape it has already changes nothing
    let again = shape_fade(&m, &ids(&[10]), true, SHAPE_LINEAR, 0.0).expect("done");
    assert!(again.is_empty(), "{again:?}");

    let crossed = Fade {
        crossfade: true,
        ..Fade::of(Second(1.0))
    };
    m.tracks[0].take_lanes[0].regions = vec![region(10, 0.0, 4.0), region(11, 3.0, 4.0)];
    m.tracks[0].take_lanes[0].regions[1].fade_in = Some(crossed);
    m = run(&m, shape_fade(&m, &ids(&[11]), true, SHAPE_SINE, 0.0));
    m.tracks[0].take_lanes[0].regions[1].position = Second(2.0);
    let lane = &m.tracks[0].take_lanes[0];
    let (fade_in, _) = lane.crossfaded(&lane.regions[1], &m.defaults, &|_| true);
    let fade_in = fade_in.expect("a crossfade");
    assert_eq!((fade_in.length, fade_in.shape), (Second(2.0), SHAPE_SINE));
    assert!(shape_fade(&m, &[], true, SHAPE_SINE, 0.0).is_err());
}

/// **The crossing of a region is the one at its end, then the one at its
/// start**, and with two regions named the one between them; a region apart,
/// inside another or muted has none.
#[test]
fn a_crossing_is_found_from_its_regions() {
    let mut m = holding();
    m.tracks[0].take_lanes[0].regions = vec![
        region(10, 0.0, 4.0),
        region(11, 3.0, 4.0),
        region(12, 6.5, 4.0),
        region(13, 7.5, 1.0),
    ];
    let of = |m: &Multitrack, list: &[u64]| {
        crossing(m, &ids(list)).map(|c| (c.out.0, c.into.0, c.start.get(), c.end.get()))
    };
    assert_eq!(of(&m, &[10]), Some((10, 11, 3.0, 4.0)));
    assert_eq!(of(&m, &[11]), Some((11, 12, 6.5, 7.0)), "at its end first");
    assert_eq!(of(&m, &[11, 10]), Some((10, 11, 3.0, 4.0)), "between them");
    assert_eq!(of(&m, &[12]), Some((11, 12, 6.5, 7.0)), "at its start");
    assert_eq!(of(&m, &[13]), None, "inside another");
    assert_eq!(of(&m, &[20]), None, "alone on its lane");
    m.tracks[0].take_lanes[0].regions[0].muted = true;
    assert_eq!(of(&m, &[10]), None, "muted");
}

/// **A box cut inside a crossfade leaves the other box's fade as it was**: its
/// first half keeps the crossfade's fade as long as the half, the cut fades by
/// the default, and a later edit of the track does not shorten the other's.
#[test]
fn a_cut_inside_a_crossfade_leaves_the_other_box_as_it_was() {
    use crate::multitrack::{Defaults, Fade, TakeLane};
    let boxed = |id: u64, source: u64, at: f64, fades: (Option<Fade>, Option<Fade>)| {
        let mut region = region(id, at, 4.0);
        if let Content::Window { window, .. } = &mut region.content {
            window.source = self::source(source);
        }
        (region.fade_in, region.fade_out) = fades;
        region
    };
    let crossfade = Some(Fade {
        crossfade: true,
        ..Fade::of(Second(2.0))
    });
    for held in [30, 31] {
        let mut m = Multitrack::new();
        let mut track = Track::new(NodeId(10), NodeId(20));
        let mut lane = TakeLane::new(NodeId(20));
        lane.regions = vec![
            boxed(30, 1, 0.0, (None, crossfade.clone())),
            boxed(31, 2, 2.0, (crossfade.clone(), None)),
            boxed(32, 3, 12.0, (None, None)),
        ];
        track.take_lanes = vec![lane];
        m.tracks = vec![track];
        assert_eq!(m.defaults, Defaults::default());
        let settled = |m: &Multitrack, edits: Vec<MultitrackIntent>| {
            run(m, Ok(area::settle(m, edits, &Policies::default())))
        };
        let cut = settled(&m, split_at(&m, &ids(&[held]), &[Second(3.0)]).unwrap());
        // moved far from the two, which reaches neither
        let after = settled(
            &cut,
            vec![MultitrackIntent::PlaceRegion {
                region: NodeId(32),
                track: NodeId(10),
                take_lane: NodeId(20),
                position: Second(14.0),
                layer: 0,
            }],
        );
        for m in [&cut, &after] {
            let regions = &m.tracks[0].take_lanes[0].regions;
            assert_eq!(regions.len(), 4);
            let other = regions.iter().find(|r| r.id.0 == 61 - held).unwrap();
            let half = |at: f64| {
                let mut found = regions.iter().filter(|r| r.id != other.id);
                found.find(|r| r.position == Second(at)).unwrap().clone()
            };
            let length = |fade: &Option<Fade>| fade.as_ref().map(|f| f.length.get());
            let (kept, seams) = if held == 31 {
                assert_eq!(length(&other.fade_out), Some(2.0), "as it was");
                let (first, second) = (half(2.0), half(3.0));
                (first.fade_in, (first.fade_out, second.fade_in))
            } else {
                assert_eq!(length(&other.fade_in), Some(2.0), "as it was");
                let (first, second) = (half(0.0), half(3.0));
                (second.fade_out, (first.fade_out, second.fade_in))
            };
            let edge = crate::multitrack::DEFAULT_FADE;
            assert_eq!(length(&kept), Some(1.0 - edge), "beside the cut's edge");
            assert_eq!(seams, (None, None), "the default at the cut");
        }
    }
}

/// Two regions of a lane that cross for a second, 10 from 0 to 4 and 11 from
/// 3 to 7, with the crossfade written on both.
fn crossing_pair() -> Multitrack {
    let mut m = holding();
    let crossfade = Some(Fade {
        crossfade: true,
        ..Fade::of(Second(1.0))
    });
    m.tracks[0].take_lanes[0].regions = vec![region(10, 0.0, 4.0), region(11, 3.0, 4.0)];
    m.tracks[0].take_lanes[0].regions[0].fade_out = crossfade.clone();
    m.tracks[0].take_lanes[0].regions[1].fade_in = crossfade;
    m
}

/// How long the fades of the crossing are: 10's out and 11's in, `None`
/// where the edge is the multitrack's default.
fn crossed_for(m: &Multitrack) -> (Option<f64>, Option<f64>) {
    let regions = &m.tracks[0].take_lanes[0].regions;
    let of = |id: u64| regions.iter().find(|r| r.id == NodeId(id));
    let length = |fade: Option<&Fade>| fade.map(|f| f.length.get());
    (
        length(of(10).and_then(|r| r.fade_out.as_ref())),
        length(of(11).and_then(|r| r.fade_in.as_ref())),
    )
}

/// **A crossfade is as long as its overlap, and goes with it**, whichever
/// verb moved an edge and whatever an overlap is told to do.
#[test]
fn no_verb_leaves_a_crossfade_its_overlap_does_not_have() {
    let m = crossing_pair();
    for overlap in [
        area::Overlap::Layer,
        area::Overlap::Replace,
        area::Overlap::Crossfade,
    ] {
        let told = Policies {
            overlap: Some(overlap),
            ..Policies::default()
        };
        let clear = run(&m, nudge(&m, &ids(&[11]), 3.0, &told));
        assert_eq!(
            crossed_for(&clear),
            (None, None),
            "{overlap:?}: moved clear"
        );
        let nearer = run(&m, nudge(&m, &ids(&[11]), -1.0, &told));
        let left = match overlap {
            area::Overlap::Replace => (None, None),
            _ => (Some(2.0), Some(2.0)),
        };
        assert_eq!(crossed_for(&nearer), left, "{overlap:?}: moved nearer");
        let trimmed = trim_to(&m, &ids(&[11]), Some(Second(5.0)), None, &told);
        let trimmed = run(&m, trimmed);
        assert_eq!(crossed_for(&trimmed), (None, None), "{overlap:?}: trimmed");
    }
    let layered = Policies {
        overlap: Some(area::Overlap::Layer),
        ..Policies::default()
    };
    let longer = run(&m, stretch(&m, &ids(&[10]), 1.25, &layered));
    assert_eq!(crossed_for(&longer), (Some(2.0), Some(2.0)), "stretched");
    let shorter = run(&m, stretch(&m, &ids(&[10]), 0.5, &layered));
    assert_eq!(crossed_for(&shorter), (None, None), "stretched clear");
    let cut = run(
        &m,
        Ok(crate::multitrack::area::remove(
            &m,
            &ids(&[10]),
            &crate::multitrack::area::Policies::default(),
        )),
    );
    assert_eq!(crossed_for(&cut), (None, None), "the other cut out");
}

/// **An edit that moves no edge writes no crossfade**: one a verb does not
/// reach keeps the length it has, a layered overlap gets none, and a reversed
/// region's crossfade stays on the edge that crosses.
#[test]
fn a_crossfade_is_left_alone_where_no_edge_moves() {
    let m = crossing_pair();
    let kept = (Some(1.0), Some(1.0));
    let muted = run(&m, mute(&m, &ids(&[10]), Some(true)));
    assert_eq!(crossed_for(&muted), kept, "muted");
    let reversed = run(&m, reverse(&m, &ids(&[10])));
    assert_eq!(crossed_for(&reversed), kept, "reversed");
    assert_eq!(get(&reversed, 10).fade_in, None);

    let layered = Policies {
        overlap: Some(area::Overlap::Layer),
        ..Policies::default()
    };
    let apart = holding();
    let over = run(&apart, nudge(&apart, &ids(&[11]), -3.0, &layered));
    assert_eq!(crossed_for(&over), (None, None), "layered");
}
