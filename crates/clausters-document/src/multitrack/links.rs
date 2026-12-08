//! **Link sets**: tracks that share attributes, which is what an edit group,
//! a mix group, a quick link and a VCA all are.
//!
//! A link set ([`LinkSet`]) names its member tracks and the attributes they
//! share:
//!
//! - **Edit attributes** ([`EditLink`]): the selection, so a box held on one
//!   member holds the boxes of the others over the same time, and every
//!   region edit the hand makes on what it holds (a split, a move, a delete)
//!   is made on all of them ([`linked_regions`]).
//! - **Mix attributes** ([`MixLink`]): a member's fader, pan, mute or solo
//!   moved moves the others' ([`propagate`]), by the same offset when the set
//!   is **relative** (a fader by the same ratio, the same decibels; a pan by
//!   the same amount) and to the same value when it is absolute. It is a rule
//!   of the edit that states the tracks (`SetTracks`), so a hand and a script
//!   moving one member move the others alike, in one entry.
//! - **A VCA** ([`LinkSet::vca`]): a track with no audio whose fader, mute and
//!   curve scale its members' gain **without moving their faders**. It has no
//!   node: the plan resolves it into each member's `vca` port, nested VCAs
//!   multiplied, their curves multiplied ([`vca_of`]). Its track is the strip
//!   and the row a hand moves and draws its curve on.
//!
//! A **quick link** is a link set made from the selection, kept by the window
//! and never stored. Grouping changes no routing: a link set carries no
//! signal.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use serde_json::Map;

use super::{Extra, Multitrack, Track};
use crate::NodeId;

/// **What a set's members share when one of them is edited.**
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EditLink {
    /// A box held on one member holds the boxes of the others over the same
    /// time, so a region edit of the hand is made on all of them.
    Selection,
}

/// **What a set's members share when one of them is mixed.**
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MixLink {
    /// The fader.
    Gain,
    /// The pan.
    Pan,
    /// The mute.
    Mute,
    /// The solo.
    Solo,
}

impl MixLink {
    /// Every mix attribute, in the order a panel lists them.
    pub const ALL: [MixLink; 4] = [MixLink::Gain, MixLink::Pan, MixLink::Mute, MixLink::Solo];
}

/// **A link set**: tracks and the attributes they share.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LinkSet {
    /// Its identity, in the multitrack's one id space.
    pub id: NodeId,
    /// What a reader calls it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Its member tracks, in the order they were named.
    #[serde(default)]
    pub members: Vec<NodeId>,
    /// What an edit of one member does to the others.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub edit: Vec<EditLink>,
    /// What a mix change of one member does to the others.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mix: Vec<MixLink>,
    /// **Whether the mix attributes keep their offsets** (the default) or
    /// are set to the same value.
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub relative: bool,
    /// **The VCA's track**, when the set has one: its fader, mute and curve
    /// scale the members' gain.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vca: Option<NodeId>,
    /// Whether it acts; a set switched off keeps its members.
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub active: bool,
    /// Fields a newer writer wrote. See [`Extra`].
    #[serde(flatten, default, skip_serializing_if = "Map::is_empty")]
    pub extra: Extra,
}

fn yes() -> bool {
    true
}

fn is_true(value: &bool) -> bool {
    *value
}

impl LinkSet {
    /// A set of `members` sharing nothing yet, relative and active.
    pub fn new(id: NodeId, members: Vec<NodeId>) -> Self {
        Self {
            id,
            name: None,
            members,
            edit: Vec::new(),
            mix: Vec::new(),
            relative: true,
            vca: None,
            active: true,
            extra: Extra::new(),
        }
    }

    /// **An edit group and a mix group at once**, as a quick link is: every
    /// attribute shared, relative.
    pub fn linked(id: NodeId, members: Vec<NodeId>) -> Self {
        Self {
            edit: vec![EditLink::Selection],
            mix: MixLink::ALL.to_vec(),
            ..Self::new(id, members)
        }
    }
}

impl Multitrack {
    /// The link set with id `id`.
    pub fn link(&self, id: NodeId) -> Option<&LinkSet> {
        self.links.iter().find(|set| set.id == id)
    }
}

/// **Whether `track` is a VCA's track**: one an active set names as its VCA,
/// which plays nothing and has no node.
pub fn is_vca(multitrack: &Multitrack, track: NodeId) -> bool {
    multitrack
        .links
        .iter()
        .any(|set| set.active && set.vca == Some(track))
}

/// **The VCA tracks that scale `track`**, nested ones included (a VCA's
/// track that is itself a member of a set with a VCA), each once, nearest
/// first.
pub fn vca_of(multitrack: &Multitrack, track: NodeId) -> Vec<NodeId> {
    let mut found: Vec<NodeId> = Vec::new();
    let mut left = vec![track];
    while let Some(id) = left.pop() {
        for set in &multitrack.links {
            let Some(vca) = set.vca.filter(|_| set.active) else {
                continue;
            };
            if set.members.contains(&id) && vca != track && !found.contains(&vca) {
                found.push(vca);
                left.push(vca);
            }
        }
    }
    found
}

/// **The tracks a VCA scales**, nested ones included: what soloing it solos.
pub fn vca_members(multitrack: &Multitrack, vca: NodeId) -> BTreeSet<NodeId> {
    let mut members = BTreeSet::new();
    let mut left = vec![vca];
    while let Some(id) = left.pop() {
        for set in &multitrack.links {
            if set.active && set.vca == Some(id) {
                for member in &set.members {
                    if members.insert(*member) {
                        left.push(*member);
                    }
                }
            }
        }
    }
    members
}

/// **The boxes a hand holds, with the ones its edit links take**: for each
/// held region on a member of a set that shares the selection (or of
/// `quick`, the window's quick link), every region of the other members'
/// active take lanes that overlaps it in time. In the multitrack's order,
/// the held ones first.
pub fn linked_regions(
    multitrack: &Multitrack,
    held: &[NodeId],
    quick: Option<&LinkSet>,
) -> Vec<NodeId> {
    let sets: Vec<&LinkSet> = multitrack
        .links
        .iter()
        .chain(quick)
        .filter(|set| set.active && set.edit.contains(&EditLink::Selection))
        .collect();
    let mut out: Vec<NodeId> = held.to_vec();
    if sets.is_empty() {
        return out;
    }
    for id in held {
        let Some((held_on, _, region)) = multitrack.locate(*id) else {
            continue;
        };
        let (from, to) = (region.position.get(), region.end().get());
        for set in sets.iter().filter(|s| s.members.contains(&held_on.id)) {
            for member in set.members.iter().filter(|m| **m != held_on.id) {
                let Some(lane) = multitrack.track(*member).and_then(Track::active_take_lane) else {
                    continue;
                };
                for other in &lane.regions {
                    let overlaps = other.position.get() < to && other.end().get() > from;
                    if overlaps && !out.contains(&other.id) {
                        out.push(other.id);
                    }
                }
            }
        }
    }
    out
}

/// **The tracks `after` states, with each mix link carried**: a member of an
/// active set whose shared attribute moved from `before` moves the members
/// that did not move it themselves, by its offset when the set is relative
/// and to its value when it is absolute. Sets are taken in order, so a track
/// in two sets carries a move on.
pub fn propagate(before: &Multitrack, after: Vec<Track>) -> Vec<Track> {
    propagate_sets(before, after, before.links.iter())
}

/// [`propagate`] over a quick link: a set the window holds and the document
/// does not.
pub fn propagate_quick(before: &Multitrack, after: Vec<Track>, quick: &LinkSet) -> Vec<Track> {
    propagate_sets(before, after, std::iter::once(quick))
}

fn propagate_sets<'a>(
    before: &Multitrack,
    mut after: Vec<Track>,
    sets: impl Iterator<Item = &'a LinkSet>,
) -> Vec<Track> {
    let old = |id: NodeId| before.track(id);
    for set in sets.filter(|s| s.active && !s.mix.is_empty()) {
        for attr in &set.mix {
            // the member that moved it, and how
            let moved = set.members.iter().find_map(|m| {
                let was = old(*m)?;
                let now = after.iter().find(|t| t.id == *m)?;
                (value(was, *attr) != value(now, *attr)).then(|| (*m, was.clone(), now.clone()))
            });
            let Some((mover, was, now)) = moved else {
                continue;
            };
            for track in after.iter_mut() {
                if track.id == mover || !set.members.contains(&track.id) {
                    continue;
                }
                let Some(held) = old(track.id) else {
                    continue;
                };
                // a member that moved it too keeps its own move
                if value(held, *attr) != value(track, *attr) {
                    continue;
                }
                carry(track, *attr, &was, &now, set.relative);
            }
        }
    }
    after
}

/// An attribute's value, as a number a move is measured by.
fn value(track: &Track, attr: MixLink) -> f64 {
    match attr {
        MixLink::Gain => super::picture::level_of(track),
        MixLink::Pan => track.pan,
        MixLink::Mute => f64::from(u8::from(track.muted)),
        MixLink::Solo => f64::from(u8::from(track.soloed)),
    }
}

/// `track`'s `attr` moved as the mover's moved from `was` to `now`.
fn carry(track: &mut Track, attr: MixLink, was: &Track, now: &Track, relative: bool) {
    match attr {
        MixLink::Gain => {
            let (from, to) = (value(was, attr), value(now, attr));
            let level = super::picture::level_of(track);
            track.level = if relative && from > 0.0 {
                (level * to / from).max(0.0)
            } else {
                to
            };
        }
        MixLink::Pan => {
            track.pan = if relative {
                (track.pan + now.pan - was.pan).clamp(-1.0, 1.0)
            } else {
                now.pan
            };
        }
        MixLink::Mute => track.muted = now.muted,
        MixLink::Solo => track.soloed = now.soloed,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::multitrack::{Content, Region, Window};
    use crate::timebase::Second;
    use crate::{Lifetime, SourceId, SourceRef};

    fn track(id: u64) -> Track {
        Track::new(NodeId(id), NodeId(id + 100))
    }

    fn mixed(relative: bool) -> Multitrack {
        let mut multitrack = Multitrack::new();
        multitrack.tracks = vec![track(1), track(2), track(3)];
        multitrack.tracks[1].level = 0.5;
        let mut set = LinkSet::new(NodeId(50), vec![NodeId(1), NodeId(2)]);
        set.mix = MixLink::ALL.to_vec();
        set.relative = relative;
        multitrack.links = vec![set];
        multitrack
    }

    /// **A relative mix group keeps its offsets**: a fader moved by half
    /// moves the other member's by half, a pan by the same amount, and a
    /// track outside the set not at all.
    #[test]
    fn a_relative_mix_group_moves_by_the_same_offset() {
        let before = mixed(true);
        let mut after = before.tracks.clone();
        after[0].level = 0.5;
        after[0].pan = 0.25;
        let after = propagate(&before, after);
        assert_eq!(after[1].level, 0.25, "the same ratio, the same decibels");
        assert_eq!(after[1].pan, 0.25);
        assert_eq!(after[2].level, 1.0, "not a member");
    }

    /// **An absolute one sets the same value**, and a mute is carried.
    #[test]
    fn an_absolute_mix_group_sets_the_same_value() {
        let before = mixed(false);
        let mut after = before.tracks.clone();
        after[0].level = 0.8;
        after[0].muted = true;
        let after = propagate(&before, after);
        assert_eq!(after[1].level, 0.8);
        assert!(after[1].muted);
    }

    /// **A VCA's members, nested**: a VCA in a set of an outer VCA scales
    /// its members by both.
    #[test]
    fn a_vca_nests() {
        let mut multitrack = mixed(true);
        multitrack.links[0].mix.clear();
        multitrack.links[0].vca = Some(NodeId(3));
        multitrack.tracks.push(track(4));
        let mut outer = LinkSet::new(NodeId(51), vec![NodeId(3)]);
        outer.vca = Some(NodeId(4));
        multitrack.links.push(outer);
        assert_eq!(vca_of(&multitrack, NodeId(1)), vec![NodeId(3), NodeId(4)]);
        assert!(is_vca(&multitrack, NodeId(3)));
        assert_eq!(
            vca_members(&multitrack, NodeId(4)),
            [NodeId(1), NodeId(2), NodeId(3)].into_iter().collect()
        );
    }

    /// **An edit group holds the boxes over the same time** on its other
    /// members, and nothing outside it.
    #[test]
    fn an_edit_group_holds_the_boxes_over_the_same_time() {
        let mut multitrack = mixed(true);
        multitrack.links[0].edit = vec![EditLink::Selection];
        let boxed = |id: u64, at: f64| {
            Region::new(
                NodeId(id),
                Second(at),
                Second(1.0),
                Content::window(Window {
                    source: SourceRef {
                        source: SourceId(1),
                        lifetime: Lifetime::Session,
                        generation: 0,
                        range: None,
                    },
                    start: 0.0,
                    duration: 1.0,
                }),
            )
        };
        multitrack.tracks[0].take_lanes[0].place(boxed(10, 0.0));
        multitrack.tracks[1].take_lanes[0].place(boxed(20, 0.5));
        multitrack.tracks[1].take_lanes[0].place(boxed(21, 3.0));
        multitrack.tracks[2].take_lanes[0].place(boxed(30, 0.0));
        assert_eq!(
            linked_regions(&multitrack, &[NodeId(10)], None),
            vec![NodeId(10), NodeId(20)]
        );
    }

    /// **A VCA soloed solos what it scales**, and the rest is silenced.
    #[test]
    fn a_vca_soloed_solos_its_members() {
        let mut multitrack = mixed(true);
        multitrack.links[0].mix.clear();
        multitrack.links[0].vca = Some(NodeId(3));
        multitrack.tracks.push(track(4));
        multitrack.tracks[2].soloed = true;
        let silenced = crate::multitrack::routing::solo_muted(&multitrack);
        assert_eq!(silenced, [NodeId(4)].into_iter().collect());
    }
}
