//! **Render is one verb**: a scope, a tap, where the result goes and what
//! becomes of the originals.
//!
//! What the field calls a bounce, a freeze, a render in place, a glue, a
//! consolidation, stems, a mixdown and an offline process are points of one
//! space, so they are one planner here. [`plan`] reads a [`Render`] against
//! a multitrack and answers [`Job`]s: each a multitrack to sound (the scope
//! kept, everything past the tap made neutral), the span to render and how
//! wide. The server's offline render sounds each with the same defs and the
//! same plan the multitrack plays with, so what is rendered is what was
//! heard at that tap. [`land`] then states the multitrack the rendered files
//! leave, as one edit.
//!
//! Two of the points keep what they render on the multitrack rather than
//! making a file of it: a **freeze** ([`Frozen`], a track played from its
//! render until it is unfrozen) and a region's **processes**
//! ([`Processed`], the list of effects rendered into what it reads, over
//! what it read before, each one changed or taken out by rendering the list
//! again, and the list cleared keeping the last render).
//!
//! Nothing here renders and nothing names a file: the jobs are sounded by
//! whoever holds a server, and the sources they become are minted by
//! whoever holds the files.

use std::borrow::Cow;
use std::collections::BTreeSet;

use clausters_core::dsp::stretch::Tier;
use serde::{Deserialize, Serialize};

use super::area::Mint;
use super::edit::MultitrackIntent;
use super::target::CurveTarget;
use super::{Content, Effect, Fade, Multitrack, Region, Second, TakeLane, Track, Window};
use crate::{Lifetime, NodeId, SourceRef};

/// **What a region's processes were rendered over**, and the processes.
///
/// The region reads the render; what it read before is the source here,
/// whose second `at` is the render's zero, so the region's own window over
/// the render is its window over the original moved by `at`: a trim, a
/// split or a move changes the one and the other alike, and nothing here
/// changes with them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Processed {
    /// The source it read before the first process.
    pub source: SourceRef,
    /// How long that source's window reached, in its seconds.
    pub duration: f64,
    /// The second of that source the render's zero is.
    pub at: f64,
    /// The processes, in the order they were applied: each a def and its
    /// values, as an effect is.
    pub processes: Vec<Effect>,
}

impl Processed {
    /// **What the region read before**, given what it reads now: the same
    /// window over the original source, `at` later.
    pub fn original(&self, content: &Content) -> Content {
        match content {
            Content::Window {
                window,
                playrate,
                args,
                looping,
            } => Content::Window {
                window: Window {
                    source: self.source.clone(),
                    start: window.start + self.at,
                    duration: self.duration,
                },
                playrate: *playrate,
                args: args.clone(),
                looping: *looping,
            },
            other => other.clone(),
        }
    }
}

/// **A track frozen**: its render, after its effects and before its
/// fader, from the session's start. The track plays it in place of its
/// regions and its effects ([`played`]), which it keeps.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Frozen {
    /// The render.
    pub source: SourceRef,
    /// How long it lasts, in seconds.
    pub duration: f64,
}

/// **What a render takes in.**
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Scope {
    /// Everything, from the start to the end of the last region.
    Session,
    /// Everything, over a span of seconds.
    Range { from: f64, to: f64 },
    /// These tracks, from the start to the end of the last region.
    Tracks { tracks: Vec<NodeId> },
    /// These regions, over the span they cover on each track.
    Regions { regions: Vec<NodeId> },
}

/// **Where in the tree the sound is taken**, each past the one before it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tap {
    /// What the regions read, with nothing done to it: no fades, no level,
    /// no effects.
    Source,
    /// The clip's strip: a region's effects, fades, level and pan.
    Clip,
    /// The track after its effects, before its fader.
    PreFader,
    /// The track after its strip: its fader, pan and mute.
    PostStrip,
    /// The track through the master: its part of the mix, as a solo of it
    /// sounds.
    ThroughMaster,
    /// The master: the mix.
    Master,
}

/// **Where what is rendered goes.**
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Destination {
    /// One file of everything in scope.
    File,
    /// A file per track.
    FilePerTrack,
    /// A file per region.
    FilePerRegion,
    /// A region per track over the span rendered, in place of what it
    /// renders.
    InPlace,
    /// A track per track, below it; one of all of them for the master's mix,
    /// after the last.
    NewTrack,
    /// A take lane per track, made the one that plays: what is rendered, and
    /// a copy of what else the lane that played held.
    NewLane,
}

/// **What becomes of what was rendered**, where the render lands on the
/// multitrack.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Originals {
    Kept,
    Muted,
    Removed,
}

/// **A render**: the verb's four axes and the tail.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Render {
    pub scope: Scope,
    pub tap: Tap,
    pub destination: Destination,
    pub originals: Originals,
    /// Seconds rendered past the end, for what rings on.
    #[serde(default)]
    pub tail: f64,
    /// **Which algorithms read a region whose pitch is not its speed**:
    /// the real-time tier, so the render is what was heard, or the
    /// offline one, knowingly not.
    #[serde(default)]
    pub tier: Tier,
}

impl Render {
    /// **A mixdown**: the master, the whole session, one file.
    pub fn mixdown() -> Self {
        Self {
            scope: Scope::Session,
            tap: Tap::Master,
            destination: Destination::File,
            originals: Originals::Kept,
            tail: 0.0,
            tier: Tier::RealTime,
        }
    }

    /// **Stems**: each track's part of the mix, a file each, from the start.
    pub fn stems(tracks: Vec<NodeId>) -> Self {
        Self {
            scope: Scope::Tracks { tracks },
            tap: Tap::ThroughMaster,
            destination: Destination::FilePerTrack,
            originals: Originals::Kept,
            tail: 0.0,
            tier: Tier::RealTime,
        }
    }

    /// **A glue**: the regions of each track, as their clips sound, one
    /// region in their place.
    pub fn glue(regions: Vec<NodeId>) -> Self {
        Self {
            scope: Scope::Regions { regions },
            tap: Tap::Clip,
            destination: Destination::InPlace,
            originals: Originals::Removed,
            tail: 0.0,
            tier: Tier::RealTime,
        }
    }

    /// **A render in place**: the regions at `tap`, a region in their place
    /// with them muted.
    pub fn in_place(regions: Vec<NodeId>, tap: Tap) -> Self {
        Self {
            scope: Scope::Regions { regions },
            tap,
            destination: Destination::InPlace,
            originals: Originals::Muted,
            tail: 0.0,
            tier: Tier::RealTime,
        }
    }

    /// **A consolidation**: each track's regions with nothing done to them,
    /// a file each from the start.
    pub fn consolidate(tracks: Vec<NodeId>) -> Self {
        Self {
            scope: Scope::Tracks { tracks },
            tap: Tap::Source,
            destination: Destination::FilePerTrack,
            originals: Originals::Kept,
            tail: 0.0,
            tier: Tier::RealTime,
        }
    }
}

/// **What a job's render replaces** where it lands.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Replaces {
    /// Nothing: a file.
    Nothing,
    /// Regions of a track, by a region over the span.
    Regions { track: NodeId, regions: Vec<NodeId> },
    /// A track, by its own render: a freeze.
    Track { track: NodeId },
    /// What is rendered of each of these tracks, by a track beside them or a
    /// lane of the one there is.
    Beside { originals: Vec<Original> },
}

/// **What a render took in of a track**: these regions of the lane it plays,
/// or the whole of it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Original {
    pub track: NodeId,
    pub regions: Option<Vec<NodeId>>,
}

/// **One render to make**: a multitrack to sound, from `from` to `to` in
/// its seconds, `channels` wide.
#[derive(Debug, Clone, PartialEq)]
pub struct Job {
    /// The multitrack as the job sounds it: the scope kept, and every
    /// stage past the tap neutral.
    pub multitrack: Multitrack,
    pub from: f64,
    pub to: f64,
    pub channels: usize,
    /// What it is called, for its file's name.
    pub name: String,
    pub replaces: Replaces,
}

impl Job {
    /// How long it lasts, in seconds.
    pub fn seconds(&self) -> f64 {
        (self.to - self.from).max(0.0)
    }
}

/// What a scope takes in: its tracks, the regions of each when it names
/// regions, and a span when it is one.
type Taken = (Vec<NodeId>, Option<BTreeSet<NodeId>>, Option<(f64, f64)>);

/// **The jobs `render` is over `multitrack`**, in the order they land.
pub fn plan(multitrack: &Multitrack, render: &Render) -> Result<Vec<Job>, String> {
    let played = played(multitrack);
    let end = played.end().get();
    let tail = render.tail.max(0.0);
    // what the scope takes in: tracks, the regions of each when a scope
    // names regions, and a span
    let (tracks, regions, span): Taken = match &render.scope {
        Scope::Session => (all_tracks(&played), None, Some((0.0, end + tail))),
        Scope::Range { from, to } => {
            if to <= from {
                return Err("the range is empty".into());
            }
            (all_tracks(&played), None, Some((*from, *to)))
        }
        Scope::Tracks { tracks } => {
            let known: Vec<NodeId> = tracks
                .iter()
                .copied()
                .filter(|t| played.track(*t).is_some())
                .collect();
            if known.is_empty() {
                return Err("no track to render".into());
            }
            (known, None, Some((0.0, end + tail)))
        }
        Scope::Regions { regions } => {
            let named: BTreeSet<NodeId> = regions.iter().copied().collect();
            let tracks: Vec<NodeId> = played
                .tracks
                .iter()
                .filter(|t| {
                    t.active_take_lane()
                        .is_some_and(|l| l.regions.iter().any(|r| named.contains(&r.id)))
                })
                .map(|t| t.id)
                .collect();
            if tracks.is_empty() {
                return Err("no region to render".into());
            }
            (tracks, Some(named), None)
        }
    };
    if span.is_some_and(|(from, to)| to <= from) {
        return Err("there is nothing to render".into());
    }
    let span_of = |track: NodeId| -> Option<(f64, f64)> {
        let lane = played.track(track)?.active_take_lane()?;
        let mut held = lane
            .regions
            .iter()
            .filter(|r| regions.as_ref().is_none_or(|n| n.contains(&r.id)));
        let first = held.next()?;
        let (from, to) = held.fold((first.position.get(), first.end().get()), |(a, b), r| {
            (a.min(r.position.get()), b.max(r.end().get()))
        });
        Some((from, to + tail))
    };
    let regions_of = |track: NodeId| -> Vec<NodeId> {
        played
            .track(track)
            .and_then(Track::active_take_lane)
            .map(|lane| {
                lane.regions
                    .iter()
                    .filter(|r| regions.as_ref().is_none_or(|n| n.contains(&r.id)))
                    .map(|r| r.id)
                    .collect()
            })
            .unwrap_or_default()
    };
    let name_of = |track: NodeId| -> String {
        played
            .track(track)
            .map_or_else(|| format!("Track {}", track.0), super::picture::label)
    };
    let job = |only: &[NodeId], keep: Option<&BTreeSet<NodeId>>, (from, to): (f64, f64)| {
        let (multitrack, channels) = tapped(&played, only, keep, render.tap);
        (multitrack, from, to, channels)
    };
    let mut jobs = Vec::new();
    match render.destination {
        Destination::File => {
            let span = match span {
                Some(span) => span,
                None => tracks
                    .iter()
                    .filter_map(|t| span_of(*t))
                    .reduce(|(a, b), (c, d)| (a.min(c), b.max(d)))
                    .ok_or("there is nothing to render")?,
            };
            let (multitrack, from, to, channels) = job(&tracks, regions.as_ref(), span);
            jobs.push(Job {
                multitrack,
                from,
                to,
                channels,
                name: "mixdown".into(),
                replaces: Replaces::Nothing,
            });
        }
        Destination::FilePerTrack => {
            for &track in tracks.iter().filter(|t| sounds(&played, **t)) {
                let span = match span {
                    Some(span) => span,
                    None => match span_of(track) {
                        Some(span) => span,
                        None => continue,
                    },
                };
                let (multitrack, from, to, channels) = job(&[track], regions.as_ref(), span);
                jobs.push(Job {
                    multitrack,
                    from,
                    to,
                    channels,
                    name: name_of(track),
                    replaces: Replaces::Nothing,
                });
            }
        }
        Destination::FilePerRegion => {
            for &track in &tracks {
                for region in regions_of(track) {
                    let Some(held) = played.regions().find(|r| r.id == region) else {
                        continue;
                    };
                    let keep = BTreeSet::from([region]);
                    let span = (held.position.get(), held.end().get() + tail);
                    let (multitrack, from, to, channels) = job(&[track], Some(&keep), span);
                    jobs.push(Job {
                        multitrack,
                        from,
                        to,
                        channels,
                        name: held
                            .name
                            .clone()
                            .unwrap_or_else(|| format!("region {}", region.0)),
                        replaces: Replaces::Nothing,
                    });
                }
            }
        }
        Destination::InPlace | Destination::NewTrack | Destination::NewLane => {
            let ranged = matches!(render.scope, Scope::Range { .. });
            let named = regions.is_some() || ranged;
            // a span takes in what of each track sounds in it, and a scope of
            // everything the tracks that are heard by themselves: a group is
            // heard through what its tracks land as
            let whole = matches!(render.scope, Scope::Session | Scope::Range { .. });
            let tracks: Vec<NodeId> = (tracks.iter().copied())
                .filter(|t| {
                    !whole
                        || sounds(&played, *t) && played.track(*t).is_some_and(|t| !t.is_folder())
                })
                .collect();
            let inside = |track: NodeId| -> Vec<NodeId> {
                let (from, to) = span.unwrap_or((f64::MIN, f64::MAX));
                let mut held = regions_of(track);
                held.retain(|id| {
                    played
                        .locate(*id)
                        .map(|(_, _, r)| r)
                        .is_some_and(|r| !ranged || r.position.get() < to && r.end().get() > from)
                });
                held
            };
            let original = |track: NodeId| Original {
                track,
                regions: named.then(|| inside(track)),
            };
            let reach = |track: NodeId| {
                let fed = played.track(track)?.feed.bus().is_some();
                let held = match ranged {
                    true => span.filter(|_| fed || !inside(track).is_empty()),
                    false => span_of(track),
                };
                held.or(span.filter(|_| fed && !named))
            };
            let tracks: Vec<(NodeId, (f64, f64))> = (tracks.into_iter())
                .filter_map(|track| Some((track, reach(track)?)))
                .collect();
            for (track, _) in &tracks {
                if let Some(twice) = heard_twice(multitrack, *track, render) {
                    return Err(twice);
                }
            }
            if render.tap == Tap::Master {
                if render.destination != Destination::NewTrack {
                    return Err("the master's mix lands on a new track or in a file".into());
                }
                let span = (tracks.iter().map(|(_, span)| *span))
                    .reduce(|(a, b), (c, d)| (a.min(c), b.max(d)))
                    .ok_or("there is nothing to render")?;
                let ids: Vec<NodeId> = tracks.iter().map(|(track, _)| *track).collect();
                let heard = if whole {
                    all_tracks(&played)
                } else {
                    ids.clone()
                };
                let (multitrack, from, to, channels) = job(&heard, regions.as_ref(), span);
                jobs.push(Job {
                    multitrack,
                    from,
                    to,
                    channels,
                    name: "Mix".into(),
                    replaces: Replaces::Beside {
                        originals: ids.into_iter().map(original).collect(),
                    },
                });
                return Ok(jobs);
            }
            for (track, span) in tracks {
                let (multitrack, from, to, channels) = job(&[track], regions.as_ref(), span);
                let replaces = match render.destination {
                    Destination::InPlace => Replaces::Regions {
                        track,
                        regions: inside(track),
                    },
                    _ => Replaces::Beside {
                        originals: vec![original(track)],
                    },
                };
                jobs.push(Job {
                    multitrack,
                    from,
                    to,
                    channels,
                    name: name_of(track),
                    replaces,
                });
            }
        }
    }
    if jobs.is_empty() {
        return Err("there is nothing to render".into());
    }
    Ok(jobs)
}

/// **The render a join reads box `region` from** when no part can say what
/// it reads (`picture::read_join`): the box alone, from its first instant to
/// its last, as it reads its window -- its direction, its speed and whether
/// it wraps -- with nothing done to it past that (no fades, no level, no
/// effects, as [`Tap::Source`] takes it), and without what the joined region
/// goes on carrying over every part: its transposition and its channel
/// matrix, which are the first box's after a join.
pub fn for_join(multitrack: &Multitrack, region: NodeId) -> Result<Job, String> {
    let render = Render {
        scope: Scope::Regions {
            regions: vec![region],
        },
        tap: Tap::Source,
        destination: Destination::FilePerRegion,
        originals: Originals::Kept,
        tail: 0.0,
        tier: Tier::RealTime,
    };
    let mut jobs = plan(multitrack, &render)?;
    let (Some(mut job), true) = (jobs.pop(), jobs.is_empty()) else {
        return Err("a box of a join is rendered alone".into());
    };
    let held = job
        .multitrack
        .tracks
        .iter_mut()
        .flat_map(|t| t.take_lanes.iter_mut())
        .flat_map(|l| l.regions.iter_mut())
        .filter(|r| r.id == region);
    for held in held {
        held.pitch = 0.0;
        held.formants = false;
        held.matrix = None;
    }
    Ok(job)
}

/// **What of `track` would be heard twice** where `render` lands: a render
/// taken after a stage is not put before it again, unless the stage does
/// nothing. In words, with what to ask for instead.
fn heard_twice(multitrack: &Multitrack, track: NodeId, render: &Render) -> Option<String> {
    let held = multitrack.track(track)?;
    let curved = |curves: &[super::Automation<Second>]| {
        curves
            .iter()
            .any(|curve| curve.enabled && !curve.points.is_empty())
    };
    let through = |effects: &[Effect]| effects.iter().any(|effect| !effect.bypass);
    let master = &multitrack.master;
    let mastered = through(&master.effects)
        || (master.level, master.pan) != (1.0, 0.0)
        || curved(&master.automation);
    let vca = (multitrack.links.iter()).any(|l| l.vca.is_some() && l.members.contains(&track));
    let strip = (held.level, held.pan, held.width) != (1.0, 0.0, 1.0)
        || held.muted
        || curved(&held.automation)
        || vca;
    let name = super::picture::label(held);
    let summed = super::routing::output_of(multitrack, held) != super::Output::Master;
    let same_track = render.destination != Destination::NewTrack;
    if same_track && render.tap >= Tap::PreFader && through(&held.effects) {
        return Some(format!(
            "the effects of {name} would be heard twice: render to a new track, or take the boxes"
        ));
    }
    if same_track && render.tap >= Tap::PostStrip && strip {
        return Some(format!(
            "the fader and the curves of {name} would be heard twice: render to a new track, or \
             take the boxes"
        ));
    }
    if same_track && render.tap >= Tap::ThroughMaster && summed {
        return Some(format!(
            "the group {name} goes through would be heard twice: render to a new track"
        ));
    }
    (render.tap >= Tap::ThroughMaster && mastered).then(|| {
        "the master would be heard twice: take the tracks after their strips, or render to a file"
            .into()
    })
}

/// **Whether `track` has a signal of its own**: a VCA's track and a folder
/// that sums nothing have none, and a file of one would be the tracks it
/// scales or holds.
fn sounds(multitrack: &Multitrack, track: NodeId) -> bool {
    !super::links::is_vca(multitrack, track)
        && multitrack
            .track(track)
            .is_some_and(|t| !t.is_folder() || t.sums())
}

/// Every track, in order.
fn all_tracks(multitrack: &Multitrack) -> Vec<NodeId> {
    multitrack.tracks.iter().map(|t| t.id).collect()
}

/// **The multitrack as a job sounds it**: what the tap takes from `only`'s
/// tracks (and from `keep`'s regions on them, when it names regions), and
/// every stage past the tap neutral. Answers it and how wide the render is.
fn tapped(
    multitrack: &Multitrack,
    only: &[NodeId],
    keep: Option<&BTreeSet<NodeId>>,
    tap: Tap,
) -> (Multitrack, usize) {
    let mut out = multitrack.clone();
    let mine: BTreeSet<NodeId> = only.iter().copied().collect();
    // the regions a scope of regions does not name are not heard
    if let Some(keep) = keep {
        for track in out.tracks.iter_mut().filter(|t| mine.contains(&t.id)) {
            for lane in &mut track.take_lanes {
                lane.regions.retain(|r| keep.contains(&r.id));
            }
        }
    }
    match tap {
        Tap::Master => {
            // the mix of what is in scope: the rest not heard
            if mine.len() < multitrack.tracks.len() {
                for track in &mut out.tracks {
                    track.soloed = mine.contains(&track.id);
                }
            }
            let channels = out.channels;
            (out, channels)
        }
        Tap::ThroughMaster => {
            // a solo of the scope: its path stays heard, the rest goes
            for track in &mut out.tracks {
                track.soloed = mine.contains(&track.id);
            }
            let channels = out.channels;
            (out, channels)
        }
        Tap::PostStrip | Tap::PreFader | Tap::Clip | Tap::Source => {
            // the scope's tracks alone, straight into a master that does
            // nothing; a VCA over them is kept past the fader. **What feeds
            // the sidechains of what is rendered stays**, heard by them alone
            let mut keys: BTreeSet<NodeId> = out
                .tracks
                .iter_mut()
                .filter(|t| mine.contains(&t.id))
                .flat_map(|track| {
                    if matches!(tap, Tap::Clip | Tap::Source) {
                        track.effects.clear();
                    }
                    if tap == Tap::Source {
                        BTreeSet::new()
                    } else {
                        super::routing::keys(track)
                    }
                })
                .collect();
            let mut sources = mine.clone();
            super::routing::trace_back(&out, &mut sources, &mut keys);
            let sources: BTreeSet<NodeId> = sources.difference(&mine).copied().collect();
            let onto = outputs_onto(&out, &keys);
            for (track, output) in out.tracks.iter_mut().zip(onto) {
                if sources.contains(&track.id) {
                    track.output = output;
                    track.soloed = false;
                }
            }
            if tap != Tap::PostStrip {
                for set in &mut out.links {
                    set.members.retain(|member| sources.contains(member));
                }
                out.links.retain(|set| !set.members.is_empty());
            }
            let vcas: BTreeSet<NodeId> = out.links.iter().filter_map(|set| set.vca).collect();
            out.tracks.retain(|t| {
                mine.contains(&t.id) || vcas.contains(&t.id) || sources.contains(&t.id)
            });
            out.buses.retain(|bus| keys.contains(&bus.id));
            for track in &mut out.tracks {
                track.sends.retain(|send| keys.contains(&send.to));
            }
            neutral_master(&mut out);
            for track in out.tracks.iter_mut().filter(|t| mine.contains(&t.id)) {
                track.output = super::Output::Master;
                track.soloed = false;
                track.solo_safe = false;
                track.route_children = false;
                track.feed = super::Feed::Regions;
                if tap != Tap::PostStrip {
                    neutral_fader(track);
                }
                if matches!(tap, Tap::Clip | Tap::Source) {
                    track.automation.retain(|curve| !of_effect(curve));
                }
                if tap == Tap::Source {
                    for region in track.take_lanes.iter_mut().flat_map(|l| &mut l.regions) {
                        dry(region);
                    }
                }
            }
            let channels = match (tap, only) {
                (Tap::PostStrip, _) => out.channels,
                (_, [one]) => multitrack.track(*one).map_or(out.channels, |t| t.channels),
                _ => out.channels,
            };
            out.channels = channels.max(1);
            (out, channels.max(1))
        }
    }
}

/// **Where each track of `multitrack` goes when only `buses` are left**: to
/// the one it writes, or nowhere.
fn outputs_onto(multitrack: &Multitrack, buses: &BTreeSet<NodeId>) -> Vec<super::Output> {
    multitrack
        .tracks
        .iter()
        .map(|t| match super::routing::output_of(multitrack, t) {
            super::Output::Bus(to) if buses.contains(&to) => super::Output::Bus(to),
            _ => super::Output::Off,
        })
        .collect()
}

/// Whether a curve drives an effect of its holder's, and so goes with the
/// chain: one over a send stays, as the send does.
fn of_effect(curve: &super::Automation<Second>) -> bool {
    CurveTarget::read(&curve.target)
        .and_then(|target| super::effects::effect_of(&target.owner?))
        .is_some()
}

/// Whether a curve drives the holder's own strip rather than a node it
/// holds.
fn is_strip(curve: &super::Automation<Second>) -> bool {
    CurveTarget::read(&curve.target).is_none_or(|target| target.owner.is_none())
}

/// A master that leaves what it is given as it is.
fn neutral_master(multitrack: &mut Multitrack) {
    multitrack.master.level = 1.0;
    multitrack.master.pan = 0.0;
    multitrack.master.effects.clear();
    multitrack.master.automation.clear();
}

/// A track's fader, image and mute left as they are given: what is
/// before the fader is all that sounds.
fn neutral_fader(track: &mut Track) {
    track.level = 1.0;
    track.pan = 0.0;
    track.width = 1.0;
    track.muted = false;
    track.automation.retain(|curve| !is_strip(curve));
}

/// A region with nothing done to what it reads.
fn dry(region: &mut Region) {
    region.level = 1.0;
    region.pan = 0.0;
    region.effects.clear();
    region.automation.clear();
    region.fade_in = Some(Fade::of(Second::ZERO));
    region.fade_out = Some(Fade::of(Second::ZERO));
}

/// **The region a frozen track plays**: its render from the start, by an
/// id no region has (counted down from the top, by the track's).
fn frozen_region(track: &Track, frozen: &Frozen) -> Region {
    let window = Window {
        source: frozen.source.clone(),
        start: 0.0,
        duration: frozen.duration,
    };
    let mut region = Region::new(
        NodeId(u64::MAX - track.id.0),
        Second::ZERO,
        Second(frozen.duration),
        Content::window(window),
    );
    region.fade_in = Some(Fade::of(Second::ZERO));
    region.fade_out = Some(Fade::of(Second::ZERO));
    region
}

/// **The multitrack as it plays**: each frozen track playing its render in
/// place of its regions and its effects, and nothing else changed. What a
/// plan and a track's reading are made from.
pub fn played(multitrack: &Multitrack) -> Cow<'_, Multitrack> {
    if multitrack.tracks.iter().all(|t| t.frozen.is_none()) {
        return Cow::Borrowed(multitrack);
    }
    let mut out = multitrack.clone();
    for track in &mut out.tracks {
        let Some(frozen) = track.frozen.clone() else {
            continue;
        };
        let lane = track
            .active_take_lane()
            .map_or(NodeId(u64::MAX - track.id.0), |l| l.id);
        let mut played = TakeLane::new(lane);
        played.regions.push(frozen_region(track, &frozen));
        track.take_lanes = vec![played];
        track.active = 0;
        track.effects.clear();
        track.automation.retain(|curve| !of_effect(curve));
        track.instrument = None;
        track.feed = super::Feed::Regions;
    }
    Cow::Owned(out)
}

/// **The job a freeze of `track` renders**: the track after its effects,
/// before its fader, from the start to the end of its last region and the
/// tail; or to the multitrack's end and the tail where something of it rings
/// on past its last region (`rings`), so that it plays there what it played
/// before.
pub fn freeze(multitrack: &Multitrack, track: NodeId, tail: f64) -> Result<Job, String> {
    let held = multitrack.track(track).ok_or("there is no such track")?;
    if held.frozen.is_some() {
        return Err("the track is frozen".into());
    }
    let to = held
        .active_take_lane()
        .and_then(|l| l.regions.iter().map(|r| r.end().get()).reduce(f64::max))
        .ok_or("the track plays nothing to freeze")?;
    let to = if rings(held) {
        to.max(multitrack.end().get())
    } else {
        to
    };
    let (multitrack, channels) = tapped(&played(multitrack), &[track], None, Tap::PreFader);
    Ok(Job {
        multitrack,
        from: 0.0,
        to: to + tail.max(0.0),
        channels,
        name: super::picture::label(held),
        replaces: Replaces::Track { track },
    })
}

/// Whether `track` may sound past the end of its last region: an effect heard
/// on it or on a region, an echo's or a reverb's, or a note's release.
fn rings(track: &super::Track) -> bool {
    let heard = |effects: &[Effect]| effects.iter().any(|effect| !effect.bypass);
    let mut regions = track
        .active_take_lane()
        .into_iter()
        .flat_map(|l| &l.regions);
    heard(&track.effects) || track.instrument.is_some() || regions.any(|r| heard(&r.effects))
}

/// **The tracks a freeze of `asked` renders**: each of them not frozen yet,
/// and for a group or a folder every track it holds, at any depth, that plays
/// something and is not frozen yet -- a group is frozen by what it holds, its
/// own effects and fader staying live. Each once, in the multitrack's order.
pub fn to_freeze(multitrack: &Multitrack, asked: &[NodeId]) -> Result<Vec<NodeId>, String> {
    let targets = named_or_held(multitrack, asked)?;
    let plays = |t: &Track| t.active_take_lane().is_some_and(|l| !l.regions.is_empty());
    let one = asked.len() == 1;
    let tracks: Vec<NodeId> = multitrack
        .tracks
        .iter()
        .filter(|t| targets.contains(&t.id) && t.frozen.is_none())
        // the one track asked for says itself why it cannot be rendered
        .filter(|t| plays(t) || (one && asked.contains(&t.id)))
        .map(|t| t.id)
        .collect();
    if tracks.is_empty() {
        let folder = |id: &NodeId| multitrack.track(*id).is_some_and(Track::is_folder);
        return Err(match asked {
            [one] if folder(one) => "the group holds nothing to freeze",
            [_] => "the track is frozen",
            _ => "there is nothing to freeze on the tracks held",
        }
        .into());
    }
    Ok(tracks)
}

/// The tracks `asked` names, those a group or a folder of them holds in its
/// place.
fn named_or_held(multitrack: &Multitrack, asked: &[NodeId]) -> Result<Vec<NodeId>, String> {
    let mut out = Vec::new();
    for &id in asked {
        let track = multitrack.track(id).ok_or("there is no such track")?;
        if track.is_folder() {
            let held = super::routing::descendants(multitrack, id).into_iter();
            out.extend(held.filter(|t| multitrack.track(*t).is_some_and(|t| !t.is_folder())));
        } else {
            out.push(id);
        }
    }
    Ok(out)
}

/// **The job that measures what reaches `folder`**: the mix of what it
/// holds and of what is sent to it, as it is heard -- each strip after its
/// effects, its curves, its fader and its mute -- before the folder's own
/// effects and fader, from the start to the end of the last region that
/// reaches it. A folder that does not sum is measured as the group it would
/// be.
///
/// What nothing of it depends on is left out of the job's multitrack (the
/// tracks that do not reach the folder, the names, the markers, what the
/// folder's own strip does), so two jobs are equal exactly while the sum is
/// the same.
pub fn measured(multitrack: &Multitrack, folder: NodeId) -> Result<Job, String> {
    use super::Output;
    use super::routing;
    let held = multitrack.track(folder).ok_or("there is no such track")?;
    if !held.is_folder() {
        return Err("the track is not a folder".into());
    }
    let name = super::picture::label(held);
    let mut out = played(multitrack).into_owned();
    if !held.sums() {
        let bus = NodeId(super::ids::fresh(&out));
        routing::sum_on(&mut out.tracks, &mut out.buses, folder, bus);
    }
    let bus = out
        .track(folder)
        .and_then(|t| t.feed.bus())
        .ok_or("the folder has no sum")?;
    let inside: BTreeSet<NodeId> = routing::descendants(&out, folder).into_iter().collect();
    // what writes the folder's bus, and back through the buses each reads
    let mut buses = BTreeSet::from([bus]);
    let mut kept = BTreeSet::from([folder]);
    routing::trace_back(&out, &mut kept, &mut buses);
    kept.extend(out.links.iter().filter_map(|set| set.vca));
    // the folders between, whose mute is their tracks'; those over the
    // folder measured are not its sum's
    let mut above = BTreeSet::new();
    let mut at = folder;
    while let Some(up) = routing::folder_of(&out, at).map(|t| t.id) {
        if !above.insert(up) {
            break;
        }
        at = up;
    }
    for id in kept.clone() {
        let mut at = id;
        while let Some(up) = routing::folder_of(&out, at).map(|t| t.id) {
            if above.contains(&up) || !kept.insert(up) {
                break;
            }
            at = up;
        }
    }
    // where each goes, said before a folder over it is left out: to a bus
    // the sum reads, or nowhere
    let outputs = outputs_onto(&out, &buses);
    for (track, output) in out.tracks.iter_mut().zip(outputs) {
        track.output = output;
        track.sends.retain(|send| buses.contains(&send.to));
        track.name = None;
        track.comment = None;
        track.color = None;
        track.hidden = false;
        if track.id == folder {
            track.output = Output::Master;
            track.sends.clear();
            track.effects.clear();
            track.automation.clear();
            neutral_fader(track);
        }
        // a solo elsewhere silences the folder, not what reaches it
        track.soloed &= inside.contains(&track.id);
    }
    out.tracks.retain(|t| kept.contains(&t.id));
    out.buses.retain(|b| buses.contains(&b.id));
    neutral_master(&mut out);
    out.version = 0;
    out.markers.clear();
    out.sections.clear();
    out.snapshots.clear();
    out.loop_span = None;
    out.punch = None;
    let channels = out.track(folder).map_or(2, |t| t.channels).max(1);
    out.channels = channels;
    let to = out.end().get();
    if to <= 0.0 {
        return Err("nothing that plays reaches the folder".into());
    }
    Ok(Job {
        multitrack: out,
        from: 0.0,
        to,
        channels,
        name,
        replaces: Replaces::Nothing,
    })
}

/// **Each track frozen to its source**, `(track, source, duration)`: one
/// edit, however many.
pub fn frozen(
    multitrack: &Multitrack,
    landed: &[(NodeId, SourceRef, f64)],
) -> Result<MultitrackIntent, String> {
    let mut tracks = multitrack.tracks.clone();
    for (track, source, duration) in landed {
        let held = tracks
            .iter_mut()
            .find(|t| t.id == *track)
            .ok_or("there is no such track")?;
        held.frozen = Some(Frozen {
            source: source.clone(),
            duration: *duration,
        });
    }
    Ok(MultitrackIntent::SetTracks { tracks })
}

/// **`track` unfrozen**, or for a group or a folder every frozen track it
/// holds: their regions and effects play again. One edit.
pub fn unfreeze(multitrack: &Multitrack, asked: &[NodeId]) -> Result<MultitrackIntent, String> {
    let targets = named_or_held(multitrack, asked)?;
    let mut tracks = multitrack.tracks.clone();
    let mut any = false;
    for held in tracks.iter_mut().filter(|t| targets.contains(&t.id)) {
        any |= held.frozen.take().is_some();
    }
    if !any {
        let folder = |id: &NodeId| multitrack.track(*id).is_some_and(Track::is_folder);
        return Err(match asked {
            [one] if folder(one) => "the group holds no frozen track",
            [_] => "the track is not frozen",
            _ => "none of the tracks held is frozen",
        }
        .into());
    }
    Ok(MultitrackIntent::SetTracks { tracks })
}

/// **A source of the session**, as a landing names one.
pub fn session(source: crate::SourceId) -> SourceRef {
    SourceRef {
        source,
        lifetime: Lifetime::Session,
        generation: 0,
        range: None,
    }
}

/// **What the jobs of `render` leave on the multitrack**, each rendered
/// into the source `made` names at the same index: one edit, or `None`
/// for a render into files.
pub fn land(
    multitrack: &Multitrack,
    render: &Render,
    jobs: &[Job],
    made: &[crate::SourceId],
) -> Result<Option<MultitrackIntent>, String> {
    if jobs.len() != made.len() {
        return Err("a render did not make what it was to".into());
    }
    if jobs.iter().all(|j| j.replaces == Replaces::Nothing) {
        return Ok(None);
    }
    let mut mint = Mint::new(multitrack);
    let span = match render.scope {
        Scope::Range { from, to } => Some((Second(from), Second(to))),
        _ => None,
    };
    let mut tracks = multitrack.tracks.clone();
    for (job, source) in jobs.iter().zip(made) {
        let seconds = job.seconds();
        let mut region = Region::new(
            mint.next(),
            Second(job.from),
            Second(seconds),
            Content::window(Window {
                source: session(*source),
                start: 0.0,
                duration: seconds,
            }),
        );
        region.fade_in = Some(Fade::of(Second::ZERO));
        region.fade_out = Some(Fade::of(Second::ZERO));
        match &job.replaces {
            Replaces::Nothing | Replaces::Track { .. } => {}
            Replaces::Regions { track, regions } => {
                let held = found(&mut tracks, *track)?;
                let lane = held
                    .active_take_lane_mut()
                    .ok_or("the track plays no take lane")?;
                region.name = lane
                    .regions
                    .iter()
                    .find(|r| regions.contains(&r.id))
                    .and_then(|r| r.name.clone());
                settle_regions(lane, regions, span, render.originals, &mut mint);
                // above whatever it covers
                region.layer = lane
                    .regions
                    .iter()
                    .filter(|r| r.overlaps(&region))
                    .map(|r| r.layer + 1)
                    .max()
                    .unwrap_or(0);
                lane.place(region);
            }
            Replaces::Beside { originals } if render.destination == Destination::NewLane => {
                for original in originals {
                    let held = found(&mut tracks, original.track)?;
                    let old = held
                        .active_take_lane_mut()
                        .ok_or("the track plays no take lane")?;
                    let mut lane = TakeLane::new(mint.next());
                    // what is rendered moves to the new lane, and what is
                    // not is heard in it as it was
                    if let Some(named) = &original.regions {
                        let mut rest = old.clone();
                        settle_regions(&mut rest, named, span, Originals::Removed, &mut mint);
                        for mut kept in rest.regions {
                            kept.id = mint.next();
                            for curve in &mut kept.automation {
                                curve.id = mint.next();
                            }
                            lane.place(kept);
                        }
                    }
                    let every: Vec<NodeId> = old.regions.iter().map(|r| r.id).collect();
                    let named = original.regions.as_ref().unwrap_or(&every);
                    settle_regions(old, named, span, render.originals, &mut mint);
                    lane.place(region.clone());
                    held.take_lanes.push(lane);
                    held.active = held.take_lanes.len() - 1;
                }
            }
            Replaces::Beside { originals } => {
                let mut made = Track::new(mint.next(), mint.next());
                made.channels = job.channels;
                made.name = Some(format!("{} (rendered)", job.name));
                if let Some(lane) = made.active_take_lane_mut() {
                    lane.place(region);
                }
                match originals.as_slice() {
                    // below the track, going where it goes unless the way
                    // there is in the render
                    [original] if render.tap != Tap::Master => {
                        made.output = match render.tap {
                            Tap::ThroughMaster => super::Output::Master,
                            _ => found(&mut tracks, original.track)?.output,
                        };
                        super::routing::place_beside(&mut tracks, made, original.track, true)?;
                    }
                    _ => {
                        made.output = super::Output::Master;
                        tracks.push(made);
                    }
                }
                for original in originals {
                    match &original.regions {
                        Some(named) => {
                            let held = found(&mut tracks, original.track)?;
                            if let Some(lane) = held.active_take_lane_mut() {
                                settle_regions(lane, named, span, render.originals, &mut mint);
                            }
                        }
                        None => match render.originals {
                            Originals::Removed => {
                                tracks.retain(|t| t.id != original.track);
                                for folder in &mut tracks {
                                    folder.children.retain(|id| *id != original.track);
                                }
                            }
                            Originals::Muted => {
                                let held = found(&mut tracks, original.track)?;
                                held.muted = true;
                                silence_curves(&mut held.automation);
                            }
                            Originals::Kept => {}
                        },
                    }
                }
            }
        }
    }
    Ok(Some(MultitrackIntent::SetTracks { tracks }))
}

/// The track `id` of `tracks`.
fn found(tracks: &mut [Track], id: NodeId) -> Result<&mut Track, String> {
    tracks
        .iter_mut()
        .find(|t| t.id == id)
        .ok_or_else(|| "there is no such track".into())
}

/// **What becomes of the regions `named` of `lane`** once they are rendered,
/// or of what of them is inside `span`: each is cut at its ends.
fn settle_regions(
    lane: &mut TakeLane,
    named: &[NodeId],
    span: Option<(Second, Second)>,
    originals: Originals,
    mint: &mut Mint,
) {
    if originals == Originals::Kept {
        return;
    }
    let (rendered, mut kept): (Vec<Region>, Vec<Region>) = std::mem::take(&mut lane.regions)
        .into_iter()
        .partition(|r| named.contains(&r.id));
    let rendered = match span {
        Some((from, to)) => {
            let (outside, inside) = super::area::split_lane(&rendered, from, to, mint, false);
            kept.extend(outside);
            inside
        }
        None => rendered,
    };
    if originals == Originals::Muted {
        kept.extend(rendered.into_iter().map(|mut region| {
            region.muted = true;
            silence_curves(&mut region.automation);
            region
        }));
    }
    super::area::ordered(&mut kept);
    lane.regions = kept;
}

/// **The curves over a mute put aside**, kept and not applied: one that is
/// applied says when its track or its region sounds, over what is muted.
fn silence_curves(curves: &mut [super::Automation<Second>]) {
    for curve in curves {
        if super::nodes::curve_port(curve) == Some(clausters_core::graphs::mixer::MUTE) {
            curve.enabled = false;
        }
    }
}

/// **How far past a region a process renders**, each side, in seconds of
/// what it reads: what a trim can pull the edge out over afterwards.
pub const HANDLE: f64 = 1.0;

/// **The job that renders `processes` over what `region` read before
/// them**, from [`HANDLE`] before what it shows to as far after, and the
/// second of that source the render's zero is.
pub fn process(
    multitrack: &Multitrack,
    region: NodeId,
    processes: &[Effect],
) -> Result<(Job, f64), String> {
    let (track, held) = multitrack
        .tracks
        .iter()
        .find_map(|t| {
            t.take_lanes
                .iter()
                .flat_map(|l| &l.regions)
                .find(|r| r.id == region)
                .map(|r| (t, r))
        })
        .ok_or("there is no such region")?;
    let original = match &held.processed {
        Some(processed) => processed.original(&held.content),
        None => held.content.clone(),
    };
    let Content::Window {
        window, playrate, ..
    } = &original
    else {
        return Err("the region reads nothing a process can render".into());
    };
    // what the box shows, in the source's seconds, and the handles
    let shown = held.length.get() * playrate.abs().max(f64::EPSILON);
    let from = (window.start - HANDLE).max(0.0);
    let to = (window.start + shown + HANDLE).min(window.duration.max(window.start + shown));
    let sounded = processing(
        &Processing {
            window: Window {
                source: window.source.clone(),
                start: from,
                duration: window.duration,
            },
            seconds: to - from,
            processes,
            matrix: held.matrix.clone(),
            channels: track.channels,
        },
        track.id,
        region,
        &multitrack.defaults,
    );
    Ok((
        Job {
            multitrack: sounded,
            from: 0.0,
            to: to - from,
            channels: track.channels.max(1),
            name: held
                .name
                .clone()
                .unwrap_or_else(|| format!("region {}", region.0)),
            replaces: Replaces::Regions {
                track: track.id,
                regions: vec![region],
            },
        },
        from,
    ))
}

/// **What an offline process renders**: `seconds` of a source from where
/// `window` starts, through `processes`, as wide as `channels` and read
/// through `matrix`.
pub struct Processing<'a> {
    pub window: Window,
    pub seconds: f64,
    pub processes: &'a [Effect],
    pub matrix: Option<super::Matrix>,
    pub channels: usize,
}

/// **The multitrack an offline process sounds**: one region over what
/// `processing` reads, its processes its effects and its edges butt, alone
/// on a track `track` with a master that does nothing -- what a region's
/// process renders ([`process`]), and what an audio editor's take renders
/// through the same list.
pub fn processing(
    processing: &Processing<'_>,
    track: NodeId,
    region: NodeId,
    defaults: &super::Defaults,
) -> Multitrack {
    let mut read = Region::new(
        region,
        Second::ZERO,
        Second(processing.seconds),
        Content::window(processing.window.clone()),
    );
    read.effects = processing.processes.to_vec();
    read.fade_in = Some(Fade::of(Second::ZERO));
    read.fade_out = Some(Fade::of(Second::ZERO));
    read.matrix = processing.matrix.clone();
    let mut alone = Track::new(track, NodeId(u64::MAX - track.0));
    alone.channels = processing.channels;
    if let Some(lane) = alone.active_take_lane_mut() {
        lane.place(read);
    }
    let mut sounded = Multitrack {
        channels: processing.channels.max(1),
        tracks: vec![alone],
        defaults: defaults.clone(),
        ..Multitrack::default()
    };
    neutral_master(&mut sounded);
    sounded
}

/// **`region` reading the render of `processes`**, made into `source`
/// whose zero is the second `at` of what it read before: one edit. An empty
/// list puts back what it read before.
pub fn processed(
    multitrack: &Multitrack,
    region: NodeId,
    processes: Vec<Effect>,
    source: Option<(crate::SourceId, f64, f64)>,
) -> Result<MultitrackIntent, String> {
    let mut tracks = multitrack.tracks.clone();
    let (lane_id, regions) = tracks
        .iter_mut()
        .flat_map(|t| &mut t.take_lanes)
        .find(|l| l.regions.iter().any(|r| r.id == region))
        .map(|lane| (lane.id, &mut lane.regions))
        .ok_or("there is no such region")?;
    let held = regions
        .iter_mut()
        .find(|r| r.id == region)
        .expect("found above");
    let (original_source, original_duration, original_start) =
        match (&held.processed, &held.content) {
            (Some(p), Content::Window { window, .. }) => {
                (p.source.clone(), p.duration, window.start + p.at)
            }
            (None, Content::Window { window, .. }) => {
                (window.source.clone(), window.duration, window.start)
            }
            _ => return Err("the region reads nothing a process can render".into()),
        };
    let Content::Window { window, .. } = &mut held.content else {
        unreachable!("a window, read above");
    };
    match source {
        None => {
            window.source = original_source;
            window.start = original_start;
            window.duration = original_duration;
            held.processed = None;
        }
        Some((made, at, duration)) => {
            window.source = session(made);
            window.start = original_start - at;
            window.duration = duration;
            held.processed = Some(Processed {
                source: original_source,
                duration: original_duration,
                at,
                processes,
            });
        }
    }
    let regions = regions.clone();
    Ok(MultitrackIntent::SetTakeLane {
        take_lane: lane_id,
        regions,
    })
}

/// **`region`'s processes cleared**: it keeps reading the last render, and
/// nothing is kept of what it read before.
pub fn clear_processes(
    multitrack: &Multitrack,
    region: NodeId,
) -> Result<MultitrackIntent, String> {
    let lane = multitrack
        .tracks
        .iter()
        .flat_map(|t| &t.take_lanes)
        .find(|l| l.regions.iter().any(|r| r.id == region))
        .ok_or("there is no such region")?;
    let mut regions = lane.regions.clone();
    let held = regions
        .iter_mut()
        .find(|r| r.id == region)
        .expect("found above");
    if held.processed.take().is_none() {
        return Err("the region has no processes".into());
    }
    Ok(MultitrackIntent::SetTakeLane {
        take_lane: lane.id,
        regions,
    })
}

#[cfg(test)]
mod tests;
