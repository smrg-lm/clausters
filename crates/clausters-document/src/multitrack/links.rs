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
//!   A member's row resized resizes the others' ([`EditLink::Height`]), and
//!   its take lanes shown shows the others' ([`EditLink::Lanes`]), which the
//!   window that draws them carries, a height and the lanes shown being the
//!   window's.
//! - **Mix attributes** ([`MixLink`]): a member's fader, pan, mute, solo,
//!   sends or inserts' parameters moved moves the others' ([`propagate`]), by
//!   the same offset when the set is **relative** (a fader or a send by the
//!   same ratio, the same decibels; a pan by the same amount) and to the same
//!   value when it is absolute, a parameter always to the same value. It is a
//!   rule of the edits that state a track's mix (`SetParameters`, and
//!   `SetTracks` where the tracks are stated whole), so a hand and a script
//!   moving one member move the others alike, in one entry; a chain set on
//!   a member whose inserts are shared is stated as the tracks
//!   ([`restated`]).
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

use super::edit::MultitrackIntent;
use super::{Extra, Multitrack, Track};
use crate::NodeId;

/// **What a set's members share when one of them is edited.**
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EditLink {
    /// A box held on one member holds the boxes of the others over the same
    /// time, so a region edit of the hand is made on all of them.
    Selection,
    /// A member's row resized resizes the others': a height is the window's
    /// and not the document's, so the view that draws the rows carries it.
    Height,
    /// A member's take lanes shown or hidden as rows shows or hides the
    /// others': which are shown is the window's, so the window carries it.
    Lanes,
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
    /// **Its sends**: a send's level or mute moved moves the members'
    /// sends to the same bus, by the same ratio when the set is relative.
    Sends,
    /// **Its inserts' parameters**: a control of an effect set sets the same
    /// control of the effect at the same place in each member's chain, when
    /// it is an effect of the same def, to the same value.
    Inserts,
}

impl MixLink {
    /// Every mix attribute, in the order a panel lists them.
    pub const ALL: [MixLink; 6] = [
        MixLink::Gain,
        MixLink::Pan,
        MixLink::Mute,
        MixLink::Solo,
        MixLink::Sends,
        MixLink::Inserts,
    ];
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

    /// **An edit link and a mix link at once**, as a quick link is: every
    /// attribute shared, relative.
    pub fn linked(id: NodeId, members: Vec<NodeId>) -> Self {
        Self {
            edit: vec![EditLink::Selection, EditLink::Height, EditLink::Lanes],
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
    propagate_sets(&before.tracks, after, before.links.iter())
}

/// [`propagate`] over a quick link: a set the window holds and the document
/// does not.
pub fn propagate_quick(before: &Multitrack, after: Vec<Track>, quick: &LinkSet) -> Vec<Track> {
    propagate_sets(&before.tracks, after, std::iter::once(quick))
}

/// [`propagate`] over `sets`, from the tracks as they were.
pub(super) fn propagate_sets<'a>(
    before: &[Track],
    mut after: Vec<Track>,
    sets: impl Iterator<Item = &'a LinkSet>,
) -> Vec<Track> {
    let old = |id: NodeId| before.iter().find(|t| t.id == id);
    for set in sets.filter(|s| s.active && !s.mix.is_empty()) {
        for attr in &set.mix {
            // the member that moved it, and how
            let moved = set.members.iter().find_map(|m| {
                let was = old(*m)?;
                let now = after.iter().find(|t| t.id == *m)?;
                (!same(was, now, *attr)).then(|| (*m, was.clone(), now.clone()))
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
                if !same(held, track, *attr) {
                    continue;
                }
                carry(track, *attr, &was, &now, set.relative);
            }
        }
    }
    after
}

/// Whether `attr` is the same on the two tracks: an attribute a member did
/// not move.
fn same(a: &Track, b: &Track, attr: MixLink) -> bool {
    match attr {
        MixLink::Gain => super::picture::level_of(a) == super::picture::level_of(b),
        MixLink::Pan => a.pan == b.pan,
        MixLink::Mute => a.muted == b.muted,
        MixLink::Solo => a.soloed == b.soloed,
        MixLink::Sends => {
            let of = |t: &Track| -> Vec<(u64, NodeId, f64, bool)> {
                t.sends
                    .iter()
                    .map(|s| (s.id, s.to, s.level, s.muted))
                    .collect()
            };
            of(a) == of(b)
        }
        MixLink::Inserts => {
            let of = |t: &Track| -> Vec<(String, std::collections::BTreeMap<String, f64>)> {
                t.effects
                    .iter()
                    .map(|e| (e.def.clone(), e.values.clone()))
                    .collect()
            };
            of(a) == of(b)
        }
    }
}

/// `track`'s `attr` moved as the mover's moved from `was` to `now`.
fn carry(track: &mut Track, attr: MixLink, was: &Track, now: &Track, relative: bool) {
    match attr {
        MixLink::Gain => {
            let (from, to) = (super::picture::level_of(was), super::picture::level_of(now));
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
        // each send of the mover that moved, onto the member's to its bus
        MixLink::Sends => {
            for moved in &now.sends {
                let Some(from) = was.sends.iter().find(|s| s.id == moved.id) else {
                    continue;
                };
                if (from.level, from.muted) == (moved.level, moved.muted) {
                    continue;
                }
                for send in track.sends.iter_mut().filter(|s| s.to == moved.to) {
                    if from.level != moved.level {
                        send.level = if relative && from.level > 0.0 {
                            (send.level * moved.level / from.level).max(0.0)
                        } else {
                            moved.level
                        };
                    }
                    send.muted = moved.muted;
                }
            }
        }
        // each control set on an effect of the mover, onto the effect at the
        // same place of the member's chain when it is of the same def
        MixLink::Inserts => {
            for (at, moved) in now.effects.iter().enumerate() {
                let Some(from) = was.effects.get(at).filter(|e| e.def == moved.def) else {
                    continue;
                };
                let Some(effect) = track.effects.get_mut(at).filter(|e| e.def == moved.def) else {
                    continue;
                };
                for (control, value) in &moved.values {
                    if from.values.get(control) != Some(value) {
                        effect.values.insert(control.clone(), *value);
                    }
                }
            }
        }
    }
}

/// **A track's chain stated as its mix link shares it**: a `SetEffects`
/// over a track that an active set sharing [`MixLink::Inserts`] links to
/// another track is stated as the tracks, with that chain, so the carry is
/// [`propagate`]'s one rule and an undo puts back every chain it moved.
///
/// **And parameters stated with the ones a link carries**: a member's fader,
/// pan, mute, send or control set sets the others' in the same edit
/// ([`super::parameters`]).
///
/// `None` for any other edit, which is stated as it is.
pub fn restated(multitrack: &Multitrack, intent: &MultitrackIntent) -> Option<MultitrackIntent> {
    restated_by(multitrack, intent, multitrack.links.iter())
}

/// [`restated`] over a quick link: a set the window holds and the document
/// does not.
pub fn restated_quick(
    multitrack: &Multitrack,
    intent: &MultitrackIntent,
    quick: &LinkSet,
) -> Option<MultitrackIntent> {
    restated_by(multitrack, intent, std::iter::once(quick))
}

fn restated_by<'a>(
    multitrack: &Multitrack,
    intent: &MultitrackIntent,
    mut sets: impl Iterator<Item = &'a LinkSet>,
) -> Option<MultitrackIntent> {
    if let MultitrackIntent::SetParameters { values } = intent {
        let values = super::parameters::linked(multitrack, values, sets)?;
        return Some(MultitrackIntent::SetParameters { values });
    }
    let MultitrackIntent::SetEffects {
        owner: super::ChainOwner::Track(id),
        effects,
    } = intent
    else {
        return None;
    };
    let linked = sets.any(|set| {
        set.active
            && set.mix.contains(&MixLink::Inserts)
            && set.members.contains(id)
            && set.members.iter().any(|m| m != id)
    });
    if !linked {
        return None;
    }
    let mut tracks = multitrack.tracks.clone();
    tracks.iter_mut().find(|t| t.id == *id)?.effects = effects.clone();
    Some(MultitrackIntent::SetTracks { tracks })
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

    /// **A relative mix link keeps its offsets**: a fader moved by half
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

    /// **A link set sharing its sends moves the members' sends to the same
    /// bus**: by the same ratio when relative, and a mute is carried; a
    /// send to another bus is left.
    #[test]
    fn a_group_sharing_sends_moves_the_sends_to_the_same_bus() {
        use crate::multitrack::Send;
        let mut before = mixed(true);
        before.links[0].mix = vec![MixLink::Sends];
        before.tracks[0].sends = vec![Send::new(1, NodeId(40))];
        before.tracks[1].sends = vec![Send::new(1, NodeId(40)), Send::new(2, NodeId(41))];
        before.tracks[1].sends[0].level = 0.5;
        let mut after = before.tracks.clone();
        after[0].sends[0].level = 0.5;
        after[0].sends[0].muted = true;
        let after = propagate(&before, after);
        assert_eq!(after[1].sends[0].level, 0.25, "the same ratio");
        assert!(after[1].sends[0].muted);
        assert_eq!(after[1].sends[1].level, 1.0, "another bus");
        assert!(!after[1].sends[1].muted);
    }

    /// **A link set sharing its inserts sets the same control on the same
    /// effect**, the effect at the same place and of the same def; the edit
    /// that sets one member's chain is stated as the tracks, so its inverse
    /// puts every chain back.
    #[test]
    fn a_group_sharing_inserts_sets_the_same_control() {
        use crate::intent::{Against, Rules};
        use crate::multitrack::edit::{MultitrackIntent, apply, current};
        use crate::multitrack::{ChainOwner, Effect};
        let mut multitrack = mixed(true);
        multitrack.links[0].mix = vec![MixLink::Inserts];
        for track in &mut multitrack.tracks {
            track.effects = vec![Effect::new(1, "eq")];
        }
        multitrack.tracks[1].effects.push(Effect::new(2, "verb"));
        let mut chain = multitrack.tracks[0].effects.clone();
        chain[0].values.insert("gain".into(), -3.0);
        let intent = MultitrackIntent::SetEffects {
            owner: ChainOwner::Track(NodeId(1)),
            effects: chain,
        };
        let stated = restated(&multitrack, &intent).expect("stated as the tracks");
        let back = current(&multitrack, &stated).expect("an inverse");
        let out = apply(
            &mut multitrack,
            &intent,
            &Against::unstated(),
            &Rules::none(),
        );
        assert!(out.applied, "{out:?}");
        let gain = |m: &Multitrack, t: usize| m.tracks[t].effects[0].values.get("gain").copied();
        assert_eq!(gain(&multitrack, 1), Some(-3.0), "the member's eq");
        assert_eq!(gain(&multitrack, 2), None, "not a member");
        assert!(
            multitrack.tracks[1].effects[1].values.is_empty(),
            "its verb"
        );
        apply(&mut multitrack, &back, &Against::unstated(), &Rules::none());
        assert_eq!(gain(&multitrack, 0), None, "undone");
        assert_eq!(gain(&multitrack, 1), None, "the member too");
        // a track no set shares inserts with is stated as its chain
        multitrack.links.clear();
        assert!(restated(&multitrack, &intent).is_none());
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

    /// **An edit link holds the boxes over the same time** on its other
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
