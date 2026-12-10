//! **Where a multitrack's signal goes**: its buses, what feeds a track, where
//! a track's output and its sends go, and what a solo silences.
//!
//! One `Track` is every kind of track the field has, told apart by three
//! relations ([`super::Track`]): its **feed** ([`Feed`]: its regions, or a
//! bus), what it **contains** (its `children`, which carries no signal) and
//! where its signal **goes** (its `output` and its `sends`). A group, a
//! return, an effect track, an aux are one thing: a track whose feed is a
//! bus other tracks send to.
//!
//! - **A bus is the session's** ([`Bus`]): named, of a width, and named by
//!   its identity wherever something reads or writes it, never by a number;
//!   the node plan has it allocated and hands it to both ends.
//! - **A track's output** is the master unless it names a bus; a folder that
//!   routes its children ([`super::Track::route_children`]) is where the
//!   children that name none go, through the bus it is fed by
//!   ([`output_of`]).
//! - **A send** ([`Send`]) carries a track's signal to a bus at its own level,
//!   pan and mute, from one of three taps: before the effects, before the
//!   fader, after it ([`Tap`]).
//! - **A cycle is allowed**, as the server allows it: one block of feedback
//!   delay where a bus a track writes is read before it is written, the
//!   members of the cycle in the order the tracks are.
//! - **Solo is a function of the routing** ([`solo_muted`]): the tracks a
//!   solo silences, written into a port of their own so a hand's mute is
//!   never touched.

use clausters_core::graphs::mixer;
use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use serde_json::Map;

use super::{Extra, Multitrack, Track};
use crate::NodeId;

/// **A bus of the session**: what tracks' outputs and sends write and what
/// a track fed by it reads.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Bus {
    /// Its identity, in the multitrack's one id space.
    pub id: NodeId,
    /// What a reader calls it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// **How wide it is**, in channels: a track fed by it is as wide.
    #[serde(default = "stereo")]
    pub channels: usize,
    /// Fields a newer writer wrote. See [`Extra`].
    #[serde(flatten, default, skip_serializing_if = "Map::is_empty")]
    pub extra: Extra,
}

fn stereo() -> usize {
    2
}

impl Bus {
    /// A bus `channels` wide, unnamed.
    pub fn new(id: NodeId, channels: usize) -> Self {
        Self {
            id,
            name: None,
            channels,
            extra: Extra::new(),
        }
    }

    /// Names it.
    pub fn named(mut self, name: impl Into<String>) -> Self {
        self.name = Some(name.into());
        self
    }
}

/// **What a track plays**: its regions, or a bus.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Feed {
    /// The regions of its take lanes: samples, and notes with the
    /// instrument that plays them.
    #[default]
    Regions,
    /// **The bus with this id**: a group, a return, an effect track.
    Bus(NodeId),
}

impl Feed {
    /// The bus it reads, when it reads one.
    pub fn bus(self) -> Option<NodeId> {
        match self {
            Self::Bus(bus) => Some(bus),
            Self::Regions => None,
        }
    }

    /// Whether it is the default, which is not written.
    pub fn is_regions(&self) -> bool {
        crate::value::omits() && *self == Self::Regions
    }
}

/// **Where a send reads its track**.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tap {
    /// Before the track's effects: what its regions or its bus give it.
    PreEffects,
    /// After its effects and before its fader and mute.
    PreFader,
    /// After its fader and mute: what its output carries.
    #[default]
    PostFader,
}

impl Tap {
    pub(crate) fn is_default(&self) -> bool {
        crate::value::omits() && *self == Self::PostFader
    }

    /// The tap as the strip's graph names it.
    pub fn mixer(self) -> mixer::Tap {
        match self {
            Tap::PreEffects => mixer::Tap::PreEffects,
            Tap::PreFader => mixer::Tap::PreFader,
            Tap::PostFader => mixer::Tap::PostFader,
        }
    }
}

/// **One send**: a track's signal carried to a bus.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Send {
    /// Its identity **in its track**, which a curve over its level names
    /// (`send/<id>`).
    pub id: u64,
    /// The bus it writes.
    pub to: NodeId,
    /// Where it reads its track.
    #[serde(default, skip_serializing_if = "Tap::is_default")]
    pub tap: Tap,
    /// Its level, as a linear gain.
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub level: f64,
    /// Where it places its signal, `-1` to `1`, where the bus is wider.
    #[serde(default, skip_serializing_if = "crate::value::omit_zero")]
    pub pan: f64,
    /// Silenced, the send kept.
    #[serde(default, skip_serializing_if = "crate::value::omit_false")]
    pub muted: bool,
    /// Fields a newer writer wrote. See [`Extra`].
    #[serde(flatten, default, skip_serializing_if = "Map::is_empty")]
    pub extra: Extra,
}

fn one() -> f64 {
    1.0
}

fn is_one(value: &f64) -> bool {
    crate::value::omits() && *value == 1.0
}

impl Send {
    /// A send to `to` at unity, after the fader.
    pub fn new(id: u64, to: NodeId) -> Self {
        Self {
            id,
            to,
            tap: Tap::PostFader,
            level: 1.0,
            pan: 0.0,
            muted: false,
            extra: Extra::new(),
        }
    }

    /// The owner path a curve over one of its ports names: `send/<id>`.
    pub fn owner(&self) -> String {
        format!("send/{}", self.id)
    }
}

/// The send an owner path names, when it names one: `send/<id>` is `id`.
pub fn send_of(owner: &str) -> Option<u64> {
    owner.strip_prefix("send/")?.parse().ok()
}

/// **The id a send added to `sends` takes**: one past the highest there.
pub fn mint_send(sends: &[Send]) -> u64 {
    sends.iter().map(|s| s.id).max().map_or(1, |id| id + 1)
}

impl Multitrack {
    /// The bus with id `id`.
    pub fn bus(&self, id: NodeId) -> Option<&Bus> {
        self.buses.iter().find(|b| b.id == id)
    }
}

/// **The folder that holds `track`**, when one does.
pub fn folder_of(multitrack: &Multitrack, track: NodeId) -> Option<&Track> {
    multitrack
        .tracks
        .iter()
        .find(|t| t.children.contains(&track))
}

/// **Where `track`'s output goes**: the bus it names, else the bus of the
/// folder that routes its children (the nearest one up), else the master
/// (`None`). A bus the multitrack does not hold is the master.
pub fn output_of(multitrack: &Multitrack, track: &Track) -> Option<NodeId> {
    if let Some(bus) = track.output.filter(|b| multitrack.bus(*b).is_some()) {
        return Some(bus);
    }
    let mut seen = BTreeSet::from([track.id]);
    let mut at = track.id;
    while let Some(folder) = folder_of(multitrack, at) {
        if !seen.insert(folder.id) {
            break;
        }
        if folder.route_children
            && let Some(bus) = folder.feed.bus().filter(|b| multitrack.bus(*b).is_some())
            && folder.feed.bus() != track.feed.bus()
        {
            return Some(bus);
        }
        at = folder.id;
    }
    None
}

/// **The buses `track` writes**: its output's and its sends'.
pub fn writes(multitrack: &Multitrack, track: &Track) -> BTreeSet<NodeId> {
    output_of(multitrack, track)
        .into_iter()
        .chain(
            track
                .sends
                .iter()
                .map(|s| s.to)
                .filter(|b| multitrack.bus(*b).is_some()),
        )
        .collect()
}

/// **The tracks a solo silences**: none while no track is soloed; else
/// every track off the path of a soloed one and not solo safe.
///
/// The path of a soloed track is what it reaches (the tracks fed by the
/// buses it writes, and on through theirs) and what reaches it (the tracks
/// that write the bus it is fed by, and back through theirs): a group and a
/// return stay heard, and so do the tracks summed into a soloed group,
/// whichever way the routing goes.
pub fn solo_muted(multitrack: &Multitrack) -> BTreeSet<NodeId> {
    // **a VCA soloed solos what it scales**
    let mut marked: BTreeSet<NodeId> = BTreeSet::new();
    for track in multitrack.tracks.iter().filter(|t| t.soloed) {
        marked.insert(track.id);
        marked.extend(super::links::vca_members(multitrack, track.id));
    }
    let soloed: Vec<&Track> = multitrack
        .tracks
        .iter()
        .filter(|t| marked.contains(&t.id) && !super::links::is_vca(multitrack, t.id))
        .collect();
    if soloed.is_empty() {
        return BTreeSet::new();
    }
    // bus -> the tracks it feeds, and track -> the buses it writes
    let mut fed: BTreeMap<NodeId, Vec<NodeId>> = BTreeMap::new();
    let mut written: BTreeMap<NodeId, BTreeSet<NodeId>> = BTreeMap::new();
    for track in &multitrack.tracks {
        if let Some(bus) = track.feed.bus() {
            fed.entry(bus).or_default().push(track.id);
        }
        written.insert(track.id, writes(multitrack, track));
    }
    let mut heard: BTreeSet<NodeId> = BTreeSet::new();
    // downstream: what a soloed track reaches
    let mut left: Vec<NodeId> = soloed.iter().map(|t| t.id).collect();
    while let Some(id) = left.pop() {
        if !heard.insert(id) {
            continue;
        }
        for bus in written.get(&id).into_iter().flatten() {
            left.extend(fed.get(bus).into_iter().flatten().copied());
        }
    }
    // upstream: what reaches a soloed track
    let mut back: BTreeSet<NodeId> = BTreeSet::new();
    let mut left: Vec<NodeId> = soloed.iter().map(|t| t.id).collect();
    while let Some(id) = left.pop() {
        if !back.insert(id) {
            continue;
        }
        let Some(bus) = multitrack.track(id).and_then(|t| t.feed.bus()) else {
            continue;
        };
        for (writer, buses) in &written {
            if buses.contains(&bus) {
                left.push(*writer);
            }
        }
    }
    multitrack
        .tracks
        .iter()
        .filter(|t| !t.solo_safe && !heard.contains(&t.id) && !back.contains(&t.id))
        // a VCA's track has no node to silence
        .filter(|t| !super::links::is_vca(multitrack, t.id))
        .map(|t| t.id)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::multitrack::Track;

    fn track(id: u64) -> Track {
        Track::new(NodeId(id), NodeId(id + 100))
    }

    /// A multitrack of two sources, a reverb return fed by a bus both send
    /// to, and a third track alone.
    fn routed() -> Multitrack {
        let mut multitrack = Multitrack::new();
        multitrack.buses = vec![Bus::new(NodeId(50), 2).named("verb")];
        let mut a = track(1);
        a.sends = vec![Send::new(1, NodeId(50))];
        let mut b = track(2);
        b.sends = vec![Send::new(1, NodeId(50))];
        let mut verb = track(3);
        verb.feed = Feed::Bus(NodeId(50));
        let c = track(4);
        multitrack.tracks = vec![a, b, verb, c];
        multitrack
    }

    /// **A soloed track keeps its return heard, and a soloed return keeps
    /// what feeds it**: the path is heard both ways, the rest is muted, and
    /// a solo safe track is never muted.
    #[test]
    fn a_solo_keeps_its_path_heard_both_ways() {
        let mut multitrack = routed();
        assert!(solo_muted(&multitrack).is_empty(), "nothing soloed");
        multitrack.tracks[0].soloed = true;
        assert_eq!(
            solo_muted(&multitrack),
            BTreeSet::from([NodeId(2), NodeId(4)]),
            "the return stays, the other source and the lone track go"
        );
        multitrack.tracks[0].soloed = false;
        multitrack.tracks[2].soloed = true;
        assert_eq!(
            solo_muted(&multitrack),
            BTreeSet::from([NodeId(4)]),
            "both sources reach the soloed return"
        );
        multitrack.tracks[3].solo_safe = true;
        assert!(solo_muted(&multitrack).is_empty(), "solo safe");
    }

    /// **A folder that routes its children is where the children that name
    /// no output go**, through the bus it is fed by; one that names its own
    /// keeps it, and a bus nobody holds is the master.
    #[test]
    fn a_folder_routes_the_children_that_name_no_output() {
        let mut multitrack = routed();
        multitrack.buses.push(Bus::new(NodeId(60), 2));
        multitrack.tracks[3].feed = Feed::Bus(NodeId(60));
        multitrack.tracks[3].children = vec![NodeId(1), NodeId(2)];
        let a = multitrack.tracks[0].clone();
        assert_eq!(
            output_of(&multitrack, &a),
            None,
            "the folder does not route"
        );
        multitrack.tracks[3].route_children = true;
        assert_eq!(output_of(&multitrack, &a), Some(NodeId(60)));
        let mut own = a.clone();
        own.output = Some(NodeId(50));
        assert_eq!(output_of(&multitrack, &own), Some(NodeId(50)));
        own.output = Some(NodeId(99));
        assert_eq!(
            output_of(&multitrack, &own),
            Some(NodeId(60)),
            "no such bus"
        );
    }

    /// **A routing writes only what it says**: a regions feed, a post-fader
    /// tap, a unity level are the defaults.
    #[test]
    fn a_routing_writes_only_what_it_says() {
        let send = Send::new(2, NodeId(50));
        assert_eq!(
            serde_json::to_value(&send).unwrap(),
            serde_json::json!({"id": 2, "to": 50})
        );
        let feed: Feed = serde_json::from_value(serde_json::json!({"bus": 50})).unwrap();
        assert_eq!(feed, Feed::Bus(NodeId(50)));
        let tap: Tap = serde_json::from_value(serde_json::json!("pre_effects")).unwrap();
        assert_eq!(tap, Tap::PreEffects);
        assert_eq!(send_of("send/2"), Some(2));
    }

    /// **A feedback loop is allowed, and plans the same after a reopen**:
    /// two tracks each fed by the bus the other writes are made in the
    /// document's order, so the server's sort meets them the same way every
    /// time.
    #[test]
    fn a_feedback_loop_plans_the_same_after_a_reopen() {
        let mut multitrack = Multitrack::new();
        multitrack.buses = vec![Bus::new(NodeId(50), 2), Bus::new(NodeId(51), 2)];
        let mut a = track(1);
        a.feed = Feed::Bus(NodeId(50));
        a.output = Some(NodeId(51));
        let mut b = track(2);
        b.feed = Feed::Bus(NodeId(51));
        b.sends = vec![Send::new(1, NodeId(50))];
        multitrack.tracks = vec![a, b];
        let plan = |m: &Multitrack| {
            crate::multitrack::nodes::plan(m, 48_000.0, &std::collections::HashMap::new())
        };
        let reopened: Multitrack =
            serde_json::from_value(serde_json::to_value(&multitrack).unwrap()).unwrap();
        assert_eq!(plan(&multitrack), plan(&reopened));
        let planned = plan(&multitrack);
        assert_eq!(planned.tracks[0].output.map(|r| r.bus), Some(NodeId(51)));
        assert_eq!(planned.tracks[1].sends[0].to.bus, NodeId(50));
        assert_eq!(planned.buses.len(), 2);
    }
}
