use super::*;
use crate::SourceId;
use crate::multitrack::handle;

fn window(source: u64, start: f64, duration: f64) -> Content {
    Content::window(Window {
        source: session(SourceId(source)),
        start,
        duration,
    })
}

fn region(id: u64, at: f64, length: f64) -> Region {
    let mut region = Region::new(NodeId(id), Second(at), Second(length), window(1, 0.0, 60.0));
    region.level = 0.5;
    region.effects = vec![Effect::new(1, "verb")];
    region
}

/// Two tracks, a region each and a third on the first; the first with an
/// effect, a fader, a send and a pan; the master with an effect.
fn multitrack() -> Multitrack {
    let mut first = Track::new(NodeId(1), NodeId(2)).named("drums");
    first.level = 0.5;
    first.pan = 0.25;
    first.effects = vec![Effect::new(1, "eq")];
    first.sends = vec![crate::multitrack::Send::new(1, NodeId(50))];
    first.take_lanes[0].place(region(10, 1.0, 2.0));
    first.take_lanes[0].place(region(11, 4.0, 1.0));
    let mut second = Track::new(NodeId(3), NodeId(4)).named("bass");
    second.channels = 1;
    second.take_lanes[0].place(region(12, 0.5, 6.0));
    let mut multitrack = Multitrack {
        channels: 2,
        tracks: vec![first, second],
        buses: vec![crate::multitrack::Bus::new(NodeId(50), 2)],
        ..Multitrack::default()
    };
    multitrack.master.level = 0.25;
    multitrack.master.effects = vec![Effect::new(1, "limiter")];
    multitrack
}

#[test]
fn a_mixdown_is_the_master_over_the_whole_session() {
    let multitrack = multitrack();
    let jobs = plan(&multitrack, &Render::mixdown()).unwrap();
    let [job] = &jobs[..] else {
        panic!("one file: {jobs:?}")
    };
    assert_eq!((job.from, job.to, job.channels), (0.0, 6.5, 2));
    assert_eq!(job.multitrack, multitrack, "the mix as it is");
    assert_eq!(job.replaces, Replaces::Nothing);
    let mut tailed = Render::mixdown();
    tailed.tail = 2.0;
    assert_eq!(
        plan(&multitrack, &tailed).unwrap()[0].to,
        8.5,
        "and its tail"
    );
}

#[test]
fn stems_solo_each_track_through_the_master() {
    let multitrack = multitrack();
    let jobs = plan(&multitrack, &Render::stems(vec![NodeId(1), NodeId(3)])).unwrap();
    assert_eq!(jobs.len(), 2);
    for (job, soloed) in jobs.iter().zip([NodeId(1), NodeId(3)]) {
        assert_eq!((job.from, job.to), (0.0, 6.5), "aligned from the start");
        let marked: Vec<NodeId> = job
            .multitrack
            .tracks
            .iter()
            .filter(|t| t.soloed)
            .map(|t| t.id)
            .collect();
        assert_eq!(marked, vec![soloed]);
        assert_eq!(job.multitrack.master.level, 0.25, "through the master");
    }
    assert_eq!(jobs[0].name, "drums");
}

/// **A file per track is of the tracks that have a signal**: a VCA's and a
/// folder's would be the tracks they scale and hold. A group sums its own, so
/// it has one.
#[test]
fn a_file_per_track_leaves_out_a_vca_and_a_folder() {
    let mut multitrack = multitrack();
    multitrack.tracks.push(Track::new(NodeId(5), NodeId(6)));
    let mut folder = Track::new(NodeId(7), NodeId(8));
    folder.folder = true;
    multitrack.tracks.push(folder);
    let mut group = Track::new(NodeId(9), NodeId(20)).named("group");
    group.feed = crate::multitrack::Feed::Bus(NodeId(50));
    multitrack.tracks.push(group);
    let mut set = crate::multitrack::LinkSet::new(NodeId(30), vec![NodeId(1)]);
    set.vca = Some(NodeId(5));
    multitrack.links.push(set);
    let all = multitrack.tracks.iter().map(|t| t.id).collect();
    let mut everything = Render::stems(Vec::new());
    everything.scope = Scope::Session;
    for render in [Render::stems(all), everything] {
        let jobs = plan(&multitrack, &render).unwrap();
        let names: Vec<_> = jobs.iter().map(|job| job.name.as_str()).collect();
        assert_eq!(names, ["drums", "bass", "group"]);
    }
    let vca = Render::stems(vec![NodeId(5)]);
    assert!(plan(&multitrack, &vca).is_err());
}

#[test]
fn a_glue_renders_each_track_s_clips_and_lands_one_region_in_their_place() {
    let multitrack = multitrack();
    let render = Render::glue(vec![NodeId(10), NodeId(11), NodeId(12)]);
    let jobs = plan(&multitrack, &render).unwrap();
    assert_eq!(jobs.len(), 2, "a job per track");
    let drums = &jobs[0];
    assert_eq!((drums.from, drums.to), (1.0, 5.0));
    assert_eq!(drums.channels, 2, "the track's width");
    let track = &drums.multitrack.tracks[0];
    assert_eq!(drums.multitrack.tracks.len(), 1, "the track alone");
    assert_eq!((track.level, track.pan), (1.0, 0.0), "its fader neutral");
    assert!(track.effects.is_empty() && track.sends.is_empty());
    let clip = &track.take_lanes[0].regions[0];
    assert_eq!(clip.level, 0.5, "the clip's strip is heard");
    assert_eq!(clip.effects.len(), 1);
    assert!(drums.multitrack.master.effects.is_empty());
    assert_eq!(drums.multitrack.master.level, 1.0, "a master doing nothing");
    assert_eq!(jobs[1].channels, 1, "the mono track's");

    let landed = land(&multitrack, &render, &jobs, &[SourceId(7), SourceId(8)])
        .unwrap()
        .expect("an edit");
    let mut after = multitrack.clone();
    assert!(handle::apply(&mut after, &landed, true).applied);
    let lane = &after.tracks[0].take_lanes[0];
    assert_eq!(lane.regions.len(), 1, "the originals removed");
    let glued = &lane.regions[0];
    assert_eq!((glued.position, glued.length), (Second(1.0), Second(4.0)));
    assert_eq!(glued.content.source(), Some(SourceId(7)));
    assert_eq!(
        after.tracks[1].take_lanes[0].regions[0].content.source(),
        Some(SourceId(8))
    );
}

#[test]
fn a_render_in_place_mutes_what_it_renders_and_lies_above_it() {
    let multitrack = multitrack();
    let render = Render::in_place(vec![NodeId(10)], Tap::Clip);
    let jobs = plan(&multitrack, &render).unwrap();
    let [job] = &jobs[..] else { panic!("{jobs:?}") };
    let track = &job.multitrack.tracks[0];
    assert_eq!(track.take_lanes[0].regions.len(), 1, "the region alone");
    let landed = land(&multitrack, &render, &jobs, &[SourceId(7)])
        .unwrap()
        .unwrap();
    let mut after = multitrack.clone();
    assert!(handle::apply(&mut after, &landed, true).applied);
    let lane = &after.tracks[0].take_lanes[0];
    let original = lane.regions.iter().find(|r| r.id == NodeId(10)).unwrap();
    assert!(original.muted);
    let rendered = lane
        .regions
        .iter()
        .find(|r| r.content.source() == Some(SourceId(7)))
        .unwrap();
    assert_eq!(rendered.layer, original.layer + 1);
}

#[test]
fn a_render_to_a_new_track_or_lane_lands_beside_the_original() {
    let multitrack = multitrack();
    let mut render = Render::in_place(vec![NodeId(12)], Tap::PostStrip);
    render.destination = Destination::NewTrack;
    let jobs = plan(&multitrack, &render).unwrap();
    assert_eq!(
        jobs[0].channels, 2,
        "after the strip, as wide as the master"
    );
    let landed = land(&multitrack, &render, &jobs, &[SourceId(7)])
        .unwrap()
        .unwrap();
    let mut after = multitrack.clone();
    assert!(handle::apply(&mut after, &landed, true).applied);
    assert_eq!(after.tracks.len(), 3);
    assert_eq!(after.tracks[2].name.as_deref(), Some("bass (rendered)"));
    let original = &after.tracks[1];
    assert!(!original.muted, "the track plays what else it holds");
    assert!(original.take_lanes[0].regions[0].muted, "what is rendered");

    render.destination = Destination::NewLane;
    let jobs = plan(&multitrack, &render).unwrap();
    let landed = land(&multitrack, &render, &jobs, &[SourceId(7)])
        .unwrap()
        .unwrap();
    let mut after = multitrack.clone();
    assert!(handle::apply(&mut after, &landed, true).applied);
    let bass = &after.tracks[1];
    assert_eq!(bass.take_lanes.len(), 2);
    assert_eq!(bass.active, 1, "the new lane plays");
}

#[test]
fn a_consolidation_reads_the_regions_dry() {
    let multitrack = multitrack();
    let jobs = plan(&multitrack, &Render::consolidate(vec![NodeId(1)])).unwrap();
    let region = &jobs[0].multitrack.tracks[0].take_lanes[0].regions[0];
    assert_eq!(region.level, 1.0);
    assert!(region.effects.is_empty());
    assert_eq!(region.fade_in, Some(Fade::of(Second::ZERO)));
    assert_eq!((jobs[0].from, jobs[0].to), (0.0, 6.5));
}

/// **A box a join renders is rendered alone, as it reads its window**:
/// backwards and at its speed, dry, and without the transposition and the
/// matrix the joined region goes on carrying over every part.
#[test]
fn a_box_a_join_renders_reads_its_window_and_nothing_the_join_carries() {
    let mut multitrack = multitrack();
    {
        let held = &mut multitrack.tracks[0].take_lanes[0].regions[0];
        held.reverse = true;
        held.pitch = 3.0;
        held.formants = true;
        held.matrix = Some(crate::multitrack::Matrix::Routing(vec![1, 0]));
        if let Content::Window { playrate, .. } = &mut held.content {
            *playrate = 0.5;
        }
    }
    let job = for_join(&multitrack, NodeId(10)).unwrap();
    assert_eq!((job.from, job.to, job.channels), (1.0, 3.0, 2));
    assert_eq!(job.replaces, Replaces::Nothing);
    let regions: Vec<&Region> = job.multitrack.regions().collect();
    let [region] = regions[..] else {
        panic!("the box alone: {regions:?}")
    };
    assert_eq!(region.id, NodeId(10));
    assert!(region.reverse, "read backwards");
    assert_eq!(region.rate(), -0.5, "at its own speed");
    assert_eq!((region.pitch, region.formants), (0.0, false));
    assert_eq!(region.matrix, None);
    assert_eq!(
        (region.level, region.fade_in.clone()),
        (1.0, Some(Fade::of(Second::ZERO)))
    );
    assert!(for_join(&multitrack, NodeId(99)).is_err());
}

#[test]
fn what_a_render_cannot_be_is_refused() {
    let multitrack = multitrack();
    let mut render = Render::mixdown();
    render.destination = Destination::InPlace;
    assert!(plan(&multitrack, &render).is_err(), "in place needs tracks");
    render.scope = Scope::Range { from: 2.0, to: 2.0 };
    assert!(plan(&multitrack, &render).is_err(), "an empty range");
    assert!(plan(&multitrack, &Render::glue(vec![NodeId(99)])).is_err());
}

#[test]
fn a_frozen_track_plays_its_render_and_unfreezes_to_what_it_was() {
    let multitrack = multitrack();
    let job = freeze(&multitrack, NodeId(1), 1.0).unwrap();
    assert_eq!(
        (job.from, job.to),
        (0.0, 7.5),
        "from the start to where an effect may ring, with the tail"
    );
    let mut dry = multitrack.clone();
    dry.tracks[0].effects[0].bypass = true;
    let to = |multitrack: &Multitrack| freeze(multitrack, NodeId(1), 1.0).unwrap().to;
    assert_eq!(to(&dry), 7.5, "a box's effect rings on as well");
    for region in &mut dry.tracks[0].take_lanes[0].regions {
        region.effects.clear();
    }
    assert_eq!(to(&dry), 6.0, "its own end");
    assert_eq!(
        job.multitrack.tracks[0].effects.len(),
        1,
        "after its effects"
    );
    assert_eq!(job.multitrack.tracks[0].level, 1.0, "before its fader");

    let mut whole = multitrack.clone();
    let over = |id, owner: &str| {
        let mut curve = mute_curve(id);
        curve.target.0["owner"] = owner.into();
        curve
    };
    let curves = [mute_curve(90), over(91, "send/1"), over(92, "fx/1")];
    whole.tracks[0].automation.extend(curves);
    let intent = frozen(&whole, &[(NodeId(1), session(SourceId(9)), 6.0)]).unwrap();
    let mut after = whole.clone();
    assert!(handle::apply(&mut after, &intent, true).applied);
    let heard = played(&after);
    let track = heard.track(NodeId(1)).unwrap();
    assert!(track.effects.is_empty());
    let kept: Vec<u64> = track.automation.iter().map(|curve| curve.id.0).collect();
    assert_eq!(kept, [90, 91], "the curves of its strip and of its sends");
    assert_eq!(track.level, 0.5, "its fader still its own");
    let regions = &track.take_lanes[0].regions;
    assert_eq!(regions.len(), 1);
    assert_eq!(regions[0].content.source(), Some(SourceId(9)));
    assert!(freeze(&after, NodeId(1), 0.0).is_err(), "frozen already");
    // the document keeps what the track was
    assert_eq!(
        after.track(NodeId(1)).unwrap().take_lanes[0].regions.len(),
        2
    );

    let intent = unfreeze(&after, &[NodeId(1)]).unwrap();
    assert!(handle::apply(&mut after, &intent, true).applied);
    assert_eq!(after.tracks, whole.tracks);
}

/// **A group is frozen by what it holds**: every track in it that plays
/// something and is not frozen, landed as one edit, and unfrozen whole.
#[test]
fn a_group_freezes_and_unfreezes_the_tracks_it_holds() {
    let mut multitrack = multitrack();
    let mut group = crate::multitrack::Track::new(NodeId(960), NodeId(961));
    group.folder = true;
    group.children = multitrack.tracks.iter().map(|t| t.id).collect();
    multitrack.tracks.insert(0, group);
    let held: Vec<NodeId> = multitrack.tracks[1..].iter().map(|t| t.id).collect();
    assert_eq!(to_freeze(&multitrack, &[NodeId(960)]).unwrap(), held);
    assert_eq!(to_freeze(&multitrack, &[held[0]]).unwrap(), [held[0]]);
    assert!(
        unfreeze(&multitrack, &[NodeId(960)]).is_err(),
        "nothing frozen"
    );

    let landed: Vec<_> = held
        .iter()
        .map(|t| (*t, session(SourceId(9)), 6.0))
        .collect();
    let intent = frozen(&multitrack, &landed).unwrap();
    let mut after = multitrack.clone();
    let applied = handle::apply(&mut after, &intent, true);
    assert!(applied.applied, "{applied:?}");
    assert!(after.tracks[1..].iter().all(|t| t.frozen.is_some()));
    assert!(to_freeze(&after, &[NodeId(960)]).is_err(), "all frozen");
    // several asked for at once, each once: a group beside a track it holds
    assert_eq!(
        to_freeze(&multitrack, &[NodeId(960), held[0]]).unwrap(),
        held
    );
    assert!(to_freeze(&after, &[NodeId(960), held[0]]).is_err());

    let intent = unfreeze(&after, &[NodeId(960)]).unwrap();
    assert!(handle::apply(&mut after, &intent, true).applied);
    assert_eq!(after.tracks, multitrack.tracks);
}

#[test]
fn a_process_renders_over_what_the_region_read_before_with_handles() {
    let mut multitrack = multitrack();
    // a region showing 2 s from 10 s of its source
    if let Content::Window { window, .. } =
        &mut multitrack.tracks[1].take_lanes[0].regions[0].content
    {
        window.start = 10.0;
    }
    multitrack.tracks[1].take_lanes[0].regions[0].length = Second(2.0);
    let processes = vec![Effect::new(1, "eq")];
    let (job, at) = process(&multitrack, NodeId(12), &processes).unwrap();
    assert_eq!(at, 9.0, "a handle before");
    assert_eq!((job.from, job.to), (0.0, 4.0), "the handles either side");
    let read = &job.multitrack.tracks[0].take_lanes[0].regions[0];
    assert_eq!(read.effects, processes);
    assert_eq!(read.level, 1.0, "the process alone");

    let intent = processed(
        &multitrack,
        NodeId(12),
        processes.clone(),
        Some((SourceId(20), at, 4.0)),
    )
    .unwrap();
    let mut after = multitrack.clone();
    assert!(handle::apply(&mut after, &intent, true).applied);
    let held = after.regions().find(|r| r.id == NodeId(12)).unwrap();
    let Content::Window { window, .. } = &held.content else {
        panic!()
    };
    assert_eq!((window.source.source, window.start), (SourceId(20), 1.0));
    let kept = held.processed.as_ref().unwrap();
    assert_eq!(kept.processes, processes);
    assert_eq!(kept.original(&held.content).source(), Some(SourceId(1)));

    // a second list renders over the same original, not over the render
    let (again, at) = process(&after, NodeId(12), &[Effect::new(2, "comp")]).unwrap();
    assert_eq!(at, 9.0);
    let Content::Window { window, .. } =
        &again.multitrack.tracks[0].take_lanes[0].regions[0].content
    else {
        panic!()
    };
    assert_eq!(window.source.source, SourceId(1));

    // the list emptied puts back what it read before
    let back = processed(&after, NodeId(12), Vec::new(), None).unwrap();
    let mut undone = after.clone();
    assert!(handle::apply(&mut undone, &back, true).applied);
    assert_eq!(undone.tracks, multitrack.tracks);

    // the list cleared keeps the render and forgets the original
    let cleared = clear_processes(&after, NodeId(12)).unwrap();
    assert!(handle::apply(&mut after, &cleared, true).applied);
    let held = after.regions().find(|r| r.id == NodeId(12)).unwrap();
    assert!(held.processed.is_none());
    assert_eq!(held.content.source(), Some(SourceId(20)));
    assert!(clear_processes(&after, NodeId(12)).is_err());
}

/// **A sum is measured as what reaches the group**: the tracks it holds
/// after their strips and what is sent to it, before its own effects and its
/// fader; what does not reach it is left out. The job is the same one while
/// the sum is: a name, a marker, the group's fader or a track elsewhere do
/// not change it, and a fader inside does.
#[test]
fn a_measured_sum_is_what_reaches_the_group() {
    let mut multitrack = multitrack();
    let mut group = Track::new(NodeId(60), NodeId(61)).named("group");
    group.effects = vec![Effect::new(1, "bus comp")];
    group.level = 0.1;
    group.muted = true;
    group.children = vec![NodeId(1)];
    multitrack.tracks.insert(0, group);
    super::super::routing::sum_on(
        &mut multitrack.tracks,
        &mut multitrack.buses,
        NodeId(60),
        NodeId(62),
    );
    let job = measured(&multitrack, NodeId(60)).unwrap();
    let ids = |job: &Job| -> Vec<NodeId> { job.multitrack.tracks.iter().map(|t| t.id).collect() };
    assert_eq!(ids(&job), [NodeId(60), NodeId(1)], "the bass is elsewhere");
    assert_eq!((job.from, job.to, job.channels), (0.0, 5.0, 2));
    let group = job.multitrack.track(NodeId(60)).unwrap();
    assert!(group.effects.is_empty() && !group.muted);
    assert_eq!((group.level, job.multitrack.master.level), (1.0, 1.0));
    let drums = job.multitrack.track(NodeId(1)).unwrap();
    assert_eq!(
        (drums.level, drums.pan, drums.effects.len()),
        (0.5, 0.25, 1)
    );
    assert!(drums.sends.is_empty(), "a send that goes elsewhere");

    let same = |change: &dyn Fn(&mut Multitrack)| {
        let mut other = multitrack.clone();
        change(&mut other);
        measured(&other, NodeId(60)).unwrap().multitrack == job.multitrack
    };
    assert!(same(&|m| m.tracks[0].level = 0.9));
    assert!(same(&|m| m.tracks[1].name = Some("kit".into())));
    assert!(same(&|m| m.tracks[2].muted = true));
    assert!(same(&|m| m.tracks[2].soloed = true));
    assert!(!same(&|m| m.tracks[1].level = 0.6));
    assert!(!same(&|m| m.tracks[1].muted = true));
    // the bass sent to the group's bus reaches it, by its send alone
    let mut sent = multitrack.clone();
    sent.tracks[2].sends = vec![crate::multitrack::Send::new(1, NodeId(62))];
    let job = measured(&sent, NodeId(60)).unwrap();
    assert_eq!(ids(&job), [NodeId(60), NodeId(1), NodeId(3)]);
    let bass = job.multitrack.track(NodeId(3)).unwrap();
    assert_eq!(bass.output, crate::multitrack::Output::Off);
    assert_eq!(job.to, 6.5, "and lasts as long");
}

/// A folder that does not sum is measured as the group it would be; a track
/// is no folder, and a folder nothing plays into has nothing to measure.
#[test]
fn a_folder_is_measured_as_the_group_it_would_be() {
    let mut multitrack = multitrack();
    let mut folder = Track::new(NodeId(60), NodeId(61)).named("folder");
    folder.folder = true;
    folder.children = vec![NodeId(1), NodeId(3)];
    multitrack.tracks.insert(0, folder);
    let job = measured(&multitrack, NodeId(60)).unwrap();
    assert_eq!(job.multitrack.tracks.len(), 3);
    assert!(job.multitrack.track(NodeId(60)).unwrap().sums());
    assert!(measured(&multitrack, NodeId(1)).is_err());
    multitrack.tracks[0].children.clear();
    assert!(measured(&multitrack, NodeId(60)).is_err());
}

/// `render` planned and landed over `multitrack`, its files the sources from
/// 70 on.
fn landed(multitrack: &Multitrack, render: &Render) -> Multitrack {
    let jobs = plan(multitrack, render).unwrap();
    let made: Vec<SourceId> = (70..70 + jobs.len() as u64).map(SourceId).collect();
    let intent = land(multitrack, render, &jobs, &made).unwrap().unwrap();
    let mut after = multitrack.clone();
    assert!(handle::apply(&mut after, &intent, true).applied);
    after
}

/// The ids of the regions track `track` plays that sound.
fn sounding(multitrack: &Multitrack, track: u64) -> Vec<(f64, f64, bool)> {
    let track = multitrack.track(NodeId(track)).expect("the track stays");
    let lane = track.active_take_lane().unwrap();
    (lane.regions.iter())
        .filter(|r| !crate::multitrack::read::silenced(r))
        .map(|r| {
            let made = r.content.source().is_some_and(|s| s.0 >= 70);
            (r.position.get(), r.end().get(), made)
        })
        .collect()
}

/// A curve over the mute of what holds it, which sounds all through.
fn mute_curve(id: u64) -> crate::multitrack::Automation<Second> {
    let target = CurveTarget::strip(clausters_core::graphs::mixer::MUTE).write();
    let mut curve = crate::multitrack::Automation::new(NodeId(id), target);
    curve.points = vec![crate::Point {
        at: Second(0.0),
        value: 0.0,
        data: Default::default(),
    }];
    curve
}

/// **What a render took in is what it mutes or removes**: one box of a track
/// sent to a new one leaves the track, its other box and its curves.
#[test]
fn a_box_rendered_to_a_new_track_leaves_the_rest_of_its_own() {
    let mut multitrack = multitrack();
    multitrack.tracks[0].automation.push(mute_curve(90));
    for originals in [Originals::Muted, Originals::Removed] {
        let mut render = Render::in_place(vec![NodeId(10)], Tap::Clip);
        render.destination = Destination::NewTrack;
        render.originals = originals;
        let after = landed(&multitrack, &render);
        assert_eq!(after.tracks.len(), 3);
        assert_eq!(sounding(&after, 1), [(4.0, 5.0, false)], "{originals:?}");
        assert_eq!(after.tracks[0].automation, multitrack.tracks[0].automation);
        assert!(!after.tracks[0].muted);
        let print = after.tracks[1].id.0;
        assert_eq!(sounding(&after, print), [(1.0, 3.0, true)]);
    }
}

/// **A muted original is silent whatever its curve says**: the curve over
/// the mute of a track, or of a box, is put aside.
#[test]
fn what_a_render_mutes_is_silent_under_a_mute_curve() {
    let mut multitrack = multitrack();
    multitrack.tracks[0].automation.push(mute_curve(90));
    multitrack.tracks[0].take_lanes[0].regions[0]
        .automation
        .push(mute_curve(91));
    let render = Render {
        scope: Scope::Tracks {
            tracks: vec![NodeId(1)],
        },
        tap: Tap::PostStrip,
        destination: Destination::NewTrack,
        ..Render::in_place(Vec::new(), Tap::Clip)
    };
    let after = landed(&multitrack, &render);
    let track = after.track(NodeId(1)).unwrap();
    assert!(track.muted);
    assert_eq!(track.automation.len(), 1, "the curve is kept");
    assert!(!track.automation[0].enabled, "and not applied");
    let after = landed(&multitrack, &Render::in_place(vec![NodeId(10)], Tap::Clip));
    assert_eq!(sounding(&after, 1), [(1.0, 3.0, true), (4.0, 5.0, false)]);
}

/// **A new lane plays what the one before it did**: the render, and a copy of
/// the boxes it did not take in.
#[test]
fn a_new_lane_keeps_the_boxes_it_did_not_render() {
    let multitrack = multitrack();
    let mut render = Render::in_place(vec![NodeId(10)], Tap::Clip);
    render.destination = Destination::NewLane;
    let after = landed(&multitrack, &render);
    assert_eq!(sounding(&after, 1), [(1.0, 3.0, true), (4.0, 5.0, false)]);
    let before = &after.tracks[0].take_lanes[0];
    assert!(before.regions[0].muted && !before.regions[1].muted);
    render.originals = Originals::Removed;
    let after = landed(&multitrack, &render);
    let ids: Vec<_> = (after.tracks[0].take_lanes[0].regions.iter())
        .map(|r| r.id)
        .collect();
    assert_eq!(ids, [NodeId(11)]);
}

/// **A time range is rendered onto the multitrack**: a track each, or the
/// mix on one, and what is muted or removed is what is inside it.
#[test]
fn a_range_lands_on_new_tracks_and_takes_only_what_is_in_it() {
    let mut multitrack = multitrack();
    let render = |tap, originals| Render {
        scope: Scope::Range { from: 2.0, to: 4.5 },
        tap,
        destination: Destination::NewTrack,
        originals,
        ..Render::mixdown()
    };
    let after = landed(&multitrack, &render(Tap::PostStrip, Originals::Removed));
    assert_eq!(after.tracks.len(), 4);
    assert_eq!(sounding(&after, 1), [(1.0, 2.0, false), (4.5, 5.0, false)]);
    assert_eq!(sounding(&after, 3), [(0.5, 2.0, false), (4.5, 6.5, false)]);
    for print in [1, 3] {
        let id = after.tracks[print].id.0;
        assert_eq!(sounding(&after, id), [(2.0, 4.5, true)]);
    }
    // the mix goes through the master again, so only one that does nothing
    let mix = render(Tap::Master, Originals::Muted);
    let why = plan(&multitrack, &mix).unwrap_err();
    assert!(why.contains("the master would be heard twice"), "{why}");
    multitrack.master = Default::default();
    let after = landed(&multitrack, &mix);
    assert_eq!(after.tracks.len(), 3, "one track of both");
    assert_eq!(after.tracks[2].name.as_deref(), Some("Mix (rendered)"));
    assert_eq!(sounding(&after, 1), [(1.0, 2.0, false), (4.5, 5.0, false)]);
}

/// **Nothing is heard twice**: a render taken after a stage of its track is
/// not put before that stage again, unless it does nothing.
#[test]
fn a_render_does_not_land_before_what_it_went_through() {
    let multitrack = multitrack();
    let asked = |region: u64, tap, destination| {
        let mut render = Render::in_place(vec![NodeId(region)], tap);
        render.destination = destination;
        plan(&multitrack, &render).err().unwrap_or_default()
    };
    use Destination::{InPlace, NewLane, NewTrack};
    for lands in [InPlace, NewLane] {
        assert!(asked(10, Tap::PreFader, lands).contains("the effects of drums"));
        assert!(asked(10, Tap::PostStrip, lands).contains("the effects of drums"));
        assert_eq!(asked(10, Tap::Clip, lands), "");
        // a strip and effects that do nothing are heard once
        assert_eq!(asked(12, Tap::PostStrip, lands), "");
        assert!(asked(12, Tap::ThroughMaster, lands).contains("the master"));
    }
    assert_eq!(asked(10, Tap::PostStrip, NewTrack), "");
    assert!(asked(10, Tap::ThroughMaster, NewTrack).contains("the master"));
}
