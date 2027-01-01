//! **Where a multitrack's signal goes**: its buses, what feeds a track, where
//! a track's output and its sends go, and what a solo silences.
//!
//! One `Track` is every kind of track the field has, told apart by three
//! relations ([`super::Track`]): its **feed** ([`Feed`]: its regions, or a
//! bus), what it **contains** (its `children`, which carries no signal) and
//! where its signal **goes** (its `output` and its `sends`). A bus track,
//! a return, an effect track, an aux are one thing: a track whose feed is a
//! bus other tracks send to.
//!
//! - **A bus is the session's** ([`Bus`]): named, of a width, and named by
//!   its identity wherever something reads or writes it, never by a number;
//!   the node plan has it allocated and hands it to both ends.
//! - **A track's output** ([`Output`]) is its parent unless it names another:
//!   the folder that routes its children ([`super::Track::route_children`]),
//!   through the bus it is fed by, or the master where none does
//!   ([`output_of`]). It may name the master past the folder, a bus, or
//!   nothing, which leaves it heard by its sends alone.
//! - **A send** ([`Send`]) carries a track's signal to a bus at its own level,
//!   pan and mute, from one of three taps: before the effects, before the
//!   fader, after it ([`Tap`]).
//! - **A cycle is allowed**, as the server allows it: one block of feedback
//!   delay where a bus a track writes is read before it is written, the
//!   members of the cycle in the order the tracks are.
//! - **Solo is a function of the routing** ([`solo_muted`]): the tracks a
//!   solo silences, written into a port of their own so a hand's mute is
//!   never touched.
//! - **A folder's mute and solo are its tracks'** ([`silenced`]): a folder
//!   muted silences every track it holds, at any depth, and a folder soloed
//!   solos them, through the same port, so a track's own toggles are kept.
//! - **A track that plays no regions takes no box** ([`plays_regions`],
//!   [`check_boxes`]): a bus track, a folder and a VCA have no take to play,
//!   so a box placed on one, or a track holding boxes turned into one, is
//!   refused where every edit is applied, rather than left there silent.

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
    /// **The bus with this id**: a bus track, a return, an effect track.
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

/// **Where a track's output goes**, one of four: written as nothing, as
/// `"master"`, as `"none"` or as the bus's id.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Output {
    /// **Its parent**: the bus of the nearest folder that routes its
    /// children, else the master.
    #[default]
    Parent,
    /// The master, past the folder that would sum it.
    Master,
    /// **Nowhere**: the track is heard by its sends, or not at all.
    Off,
    /// The bus with this id; its parent when the multitrack holds none.
    Bus(NodeId),
}

impl Output {
    /// The bus it names, when it names one.
    pub fn bus(self) -> Option<NodeId> {
        match self {
            Self::Bus(bus) => Some(bus),
            _ => None,
        }
    }

    /// Whether it is the default, which is not written.
    pub fn is_default(&self) -> bool {
        crate::value::omits() && *self == Self::Parent
    }
}

/// [`Output`] as it is written.
#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum WrittenOutput {
    Bus(NodeId),
    Named(OutputName),
    Parent(()),
}

/// The outputs written by a name.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum OutputName {
    Master,
    None,
}

impl Serialize for Output {
    fn serialize<S: serde::Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        match *self {
            Self::Parent => WrittenOutput::Parent(()),
            Self::Master => WrittenOutput::Named(OutputName::Master),
            Self::Off => WrittenOutput::Named(OutputName::None),
            Self::Bus(bus) => WrittenOutput::Bus(bus),
        }
        .serialize(to)
    }
}

impl<'de> Deserialize<'de> for Output {
    fn deserialize<D: serde::Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        Ok(match WrittenOutput::deserialize(from)? {
            WrittenOutput::Parent(()) => Self::Parent,
            WrittenOutput::Named(OutputName::Master) => Self::Master,
            WrittenOutput::Named(OutputName::None) => Self::Off,
            WrittenOutput::Bus(bus) => Self::Bus(bus),
        })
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
        send_path(self.id)
    }
}

/// The owner path of send `id` in a curve's target: `send/<id>`.
pub fn send_path(id: u64) -> String {
    format!("send/{id}")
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

/// **The tracks `folder` holds**, at any depth, in the multitrack's order.
/// A folder that holds itself, however far round, holds nothing twice.
pub fn descendants(multitrack: &Multitrack, folder: NodeId) -> Vec<NodeId> {
    let mut found: BTreeSet<NodeId> = BTreeSet::new();
    let mut left = vec![folder];
    while let Some(at) = left.pop() {
        let Some(track) = multitrack.track(at) else {
            continue;
        };
        for child in &track.children {
            if *child != folder && found.insert(*child) {
                left.push(*child);
            }
        }
    }
    multitrack
        .tracks
        .iter()
        .filter(|t| found.contains(&t.id))
        .map(|t| t.id)
        .collect()
}

/// **The tracks out of sight**: each hidden ([`Track::hidden`]), and what
/// it holds, at any depth.
pub fn out_of_sight(multitrack: &Multitrack) -> BTreeSet<NodeId> {
    let mut out = BTreeSet::new();
    for track in multitrack.tracks.iter().filter(|t| t.hidden) {
        out.insert(track.id);
        out.extend(descendants(multitrack, track.id));
    }
    out
}

/// **`track` put beside `beside`, at its level**: right above it, or right
/// below it and everything it holds, in the folder that holds it (none at
/// the top of the stack). Where a new row made from a track's own menu
/// goes, so a track made below a folder's last track stays in that folder
/// and one made below a folder goes after what it holds.
pub fn place_beside(
    tracks: &mut Vec<Track>,
    track: Track,
    beside: NodeId,
    below: bool,
) -> Result<(), String> {
    let now = view_of(tracks);
    let Some(mut at) = tracks.iter().position(|t| t.id == beside) else {
        return Err("no such track".into());
    };
    if below {
        let held = descendants(&now, beside);
        at = tracks
            .iter()
            .rposition(|t| t.id == beside || held.contains(&t.id))
            .map_or(at + 1, |last| last + 1);
    }
    let id = track.id;
    let holder = folder_of(&now, beside).map(|f| f.id);
    tracks.insert(at, track);
    if let Some(holder) = holder
        && let Some(folder) = tracks.iter_mut().find(|t| t.id == holder)
    {
        folder.children.push(id);
    }
    tree_order(tracks);
    Ok(())
}

/// **The tracks in the order a stack draws them**: each folder followed by
/// what it holds, at any depth, and otherwise in the order they were in.
/// Each folder's [`Track::children`] are written in that order too, so the
/// containment and the rows say the same thing.
pub fn tree_order(tracks: &mut Vec<Track>) {
    let parent: BTreeMap<NodeId, NodeId> = tracks
        .iter()
        .flat_map(|t| t.children.iter().map(move |c| (*c, t.id)))
        .collect();
    let ids: Vec<NodeId> = tracks.iter().map(|t| t.id).collect();
    let held = |id: NodeId| ids.contains(&id);
    let mut order: Vec<NodeId> = Vec::with_capacity(ids.len());
    let mut seen: BTreeSet<NodeId> = BTreeSet::new();
    fn visit(
        id: NodeId,
        ids: &[NodeId],
        parent: &BTreeMap<NodeId, NodeId>,
        seen: &mut BTreeSet<NodeId>,
        order: &mut Vec<NodeId>,
    ) {
        if !seen.insert(id) {
            return;
        }
        order.push(id);
        for child in ids.iter().filter(|c| parent.get(c) == Some(&id)) {
            visit(*child, ids, parent, seen, order);
        }
    }
    for id in &ids {
        // a root: held by no folder there is
        if !parent.get(id).is_some_and(|p| held(*p)) {
            visit(*id, &ids, &parent, &mut seen, &mut order);
        }
    }
    // a folder that holds itself, however far round, keeps its place
    for id in &ids {
        if !seen.contains(id) {
            visit(*id, &ids, &parent, &mut seen, &mut order);
        }
    }
    let mut by_id: BTreeMap<NodeId, Track> = tracks.drain(..).map(|t| (t.id, t)).collect();
    tracks.extend(order.iter().filter_map(|id| by_id.remove(id)));
    let at: BTreeMap<NodeId, usize> = order.iter().enumerate().map(|(i, id)| (*id, i)).collect();
    for track in tracks.iter_mut() {
        track.children.retain(|c| at.contains_key(c));
        track.children.sort_by_key(|c| at[c]);
    }
}

/// **`members` put in `folder`**, after the tracks it holds, or taken out
/// of the folder that holds each when `folder` is `None`, and the rows
/// ordered so each folder's tracks follow it ([`tree_order`]). A member a folder holds whose folder
/// is a member too goes with it, and is left where it is. Refused, with
/// why, for a folder that is not one or a member that would hold the folder.
pub fn put_in_folder(
    tracks: &mut Vec<Track>,
    members: &[NodeId],
    folder: Option<NodeId>,
) -> Result<(), String> {
    let whole = view_of(tracks);
    if let Some(f) = folder {
        match whole.track(f) {
            Some(t) if t.is_folder() => {}
            Some(_) => return Err("the track is not a folder".into()),
            None => return Err("no such folder".into()),
        }
        if members.contains(&f) {
            return Err("a folder cannot hold itself".into());
        }
        for m in members {
            if descendants(&whole, *m).contains(&f) {
                return Err("a folder cannot hold the folder that holds it".into());
            }
        }
    }
    // a member whose folder is a member too goes with it
    let moving: Vec<NodeId> = members
        .iter()
        .copied()
        .filter(|m| whole.track(*m).is_some())
        .filter(|m| !folder_of(&whole, *m).is_some_and(|p| members.contains(&p.id)))
        .collect();
    for track in tracks.iter_mut() {
        track.children.retain(|c| !moving.contains(c));
    }
    if let Some(f) = folder
        && let Some(held) = tracks.iter_mut().find(|t| t.id == f)
    {
        held.children.extend(moving.iter().copied());
        held.folder = true;
        // after the tracks it already held, in the order they come
        let mut kept = descendants(&view_of(tracks), f);
        kept.retain(|id| !moving.contains(id));
        let rows: Vec<Track> = tracks
            .iter()
            .filter(|t| moving.contains(&t.id))
            .cloned()
            .collect();
        tracks.retain(|t| !moving.contains(&t.id));
        let after = tracks
            .iter()
            .rposition(|t| t.id == f || kept.contains(&t.id))
            .map_or(tracks.len(), |at| at + 1);
        tracks.splice(after..after, rows);
    }
    tree_order(tracks);
    Ok(())
}

/// **`members` moved among the rows**: in the order they are in, right
/// before `before` and in the folder that holds it, or after every other
/// row and in no folder when it is `None`. Each goes with what it holds.
/// Refused, with why, where one of them would hold itself; `before` one of
/// the members moves nothing.
pub fn move_before(
    tracks: &mut Vec<Track>,
    members: &[NodeId],
    before: Option<NodeId>,
) -> Result<(), String> {
    let whole = view_of(tracks);
    let folder = match before {
        Some(id) if members.contains(&id) => return Ok(()),
        Some(id) if whole.track(id).is_none() => return Err("no such track".into()),
        Some(id) => folder_of(&whole, id).map(|f| f.id),
        None => None,
    };
    put_in_folder(tracks, members, folder)?;
    let (moving, mut rows): (Vec<Track>, Vec<Track>) =
        tracks.drain(..).partition(|t| members.contains(&t.id));
    let at = before
        .and_then(|id| rows.iter().position(|t| t.id == id))
        .unwrap_or(rows.len());
    rows.splice(at..at, moving);
    *tracks = rows;
    tree_order(tracks);
    Ok(())
}

/// **Track `id` let go of among the rows**, right above `before` or after
/// every row when it is `None`: it takes the folder of where it lands --
/// the folder whose header is the row right above it, else the folder that
/// holds the row below it, else none. So it goes in right under a folder's
/// header or between two of its tracks, and comes out after a folder's last
/// track; let go in the empty space `under` the rows it is last and comes
/// out, wherever it was. A folder moved carries what it holds
/// ([`tree_order`]). Refused, with why, for a track that is not there.
pub fn drop_row(
    tracks: &mut Vec<Track>,
    id: NodeId,
    before: Option<NodeId>,
    under: bool,
) -> Result<(), String> {
    if under {
        return move_before(tracks, &[id], None);
    }
    let Some(from) = tracks.iter().position(|t| t.id == id) else {
        return Err("no such track".into());
    };
    if before == Some(id) {
        return Ok(());
    }
    let row = tracks.remove(from);
    let at = before
        .and_then(|before| tracks.iter().position(|t| t.id == before))
        .unwrap_or(tracks.len());
    tracks.insert(at, row);
    land(tracks, id);
    tree_order(tracks);
    Ok(())
}

/// **A track added among the rows takes the folder of where it lands**, by
/// the rule of one let go of there ([`drop_row`]). `before` is the
/// multitrack the rows were added to; nothing else changes.
pub fn contain_by_place(before: &Multitrack, tracks: &mut Vec<Track>) {
    let added: Vec<NodeId> = tracks
        .iter()
        .map(|t| t.id)
        .filter(|id| before.track(*id).is_none())
        .collect();
    for id in added {
        land(tracks, id);
    }
    tree_order(tracks);
}

/// Track `id` put in the folder its place among the rows says ([`drop_row`]).
/// The rows of what it holds are passed over, since they go with it.
fn land(tracks: &mut [Track], id: NodeId) {
    let Some(at) = tracks.iter().position(|t| t.id == id) else {
        return;
    };
    let now = view_of(tracks);
    let held = descendants(&now, id);
    let above = tracks[..at].iter().rev().find(|t| !held.contains(&t.id));
    let below = tracks[at + 1..].iter().find(|t| !held.contains(&t.id));
    let landed = match above {
        Some(above) if above.is_folder() => Some(above.id),
        _ => below.and_then(|below| folder_of(&now, below.id).map(|f| f.id)),
    };
    let was = folder_of(&now, id).map(|f| f.id);
    // a folder moved among its own tracks stays where it was held
    let landed = match landed {
        Some(f) if f == id || held.contains(&f) => was,
        other => other,
    };
    if landed == was {
        return;
    }
    for track in tracks.iter_mut() {
        track.children.retain(|c| *c != id);
    }
    if let Some(f) = landed
        && let Some(held) = tracks.iter_mut().find(|t| t.id == f)
    {
        held.children.push(id);
    }
}

fn view_of(tracks: &[Track]) -> Multitrack {
    let mut m = Multitrack::new();
    m.tracks = tracks.to_vec();
    m
}

/// **The tracks a muted folder silences**: every track a muted folder holds,
/// at any depth.
pub fn folder_muted(multitrack: &Multitrack) -> BTreeSet<NodeId> {
    multitrack
        .tracks
        .iter()
        .filter(|t| t.muted && t.is_folder())
        .flat_map(|t| descendants(multitrack, t.id))
        .collect()
}

/// **The tracks something other than their own mute silences**: a solo
/// elsewhere ([`solo_muted`]) or a folder muted over them
/// ([`folder_muted`]). What the strip's own port for it is written from.
pub fn silenced(multitrack: &Multitrack) -> BTreeSet<NodeId> {
    let mut out = solo_muted(multitrack);
    out.extend(folder_muted(multitrack));
    out
}

/// **Where `track`'s output goes, as it is heard**: what it names, its
/// parent told as the bus or the master it is ([`parent_of`]) and never as
/// [`Output::Parent`]. A bus the multitrack does not hold is its parent.
pub fn output_of(multitrack: &Multitrack, track: &Track) -> Output {
    match track.output {
        Output::Bus(bus) if multitrack.bus(bus).is_none() => parent_of(multitrack, track),
        Output::Parent => parent_of(multitrack, track),
        named => named,
    }
}

/// **The parent of `track`**: the bus of the folder that routes its children
/// (the nearest one up), else the master.
pub fn parent_of(multitrack: &Multitrack, track: &Track) -> Output {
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
            return Output::Bus(bus);
        }
        at = folder.id;
    }
    Output::Master
}

/// **`folder` made to sum**: a bus named for it, `bus`, feeds it, and the
/// tracks it holds whose output is their parent go to it
/// ([`output_of`]).
pub fn sum_on(tracks: &mut [Track], buses: &mut Vec<Bus>, folder: NodeId, bus: NodeId) {
    let Some(held) = tracks.iter_mut().find(|t| t.id == folder) else {
        return;
    };
    let name = held.name.clone().unwrap_or_default();
    buses.push(Bus::new(bus, 2).named(&name));
    held.feed = Feed::Bus(bus);
    held.route_children = true;
    held.folder = true;
}

/// **A bus goes with the last thing that listens to it**: each one something
/// of `before` listened to and nothing of `after` does -- no track is fed by
/// it, no effect takes it for its sidechain -- is gone from `after`, with the
/// sends to it, and a track whose output it was goes to its parent. A bus
/// nothing listened to before is as it was: it is on its way to being used.
///
/// **Of one a sidechain alone listened to, only one made for that goes**, which
/// is one that at most one send writes, before its fader: one that several
/// tracks were sent to by hand is work of its own.
pub fn leave_unheard(before: &Multitrack, after: &mut Multitrack) {
    let heard = |m: &Multitrack| -> (BTreeSet<NodeId>, BTreeSet<NodeId>) {
        let fed = m.tracks.iter().filter_map(|t| t.feed.bus()).collect();
        let master = m.master.effects.iter().filter_map(|e| e.sidechain);
        (fed, m.tracks.iter().flat_map(keys).chain(master).collect())
    };
    let (fed, keyed) = heard(before);
    let (fed_now, keyed_now) = heard(after);
    let made_for_it = |bus: NodeId, tracks: &[Track]| {
        let mut sends = tracks.iter().flat_map(|t| &t.sends).filter(|s| s.to == bus);
        sends.next().is_none_or(|send| send.tap == Tap::PreFader)
            && sends.next().is_none()
            && tracks.iter().all(|t| t.output != Output::Bus(bus))
    };
    for bus in fed.union(&keyed).copied() {
        let kept = fed_now.contains(&bus) || keyed_now.contains(&bus);
        if kept || !(fed.contains(&bus) || made_for_it(bus, &after.tracks)) {
            continue;
        }
        after.buses.retain(|b| b.id != bus);
        for track in &mut after.tracks {
            track.sends.retain(|send| send.to != bus);
            if track.output == Output::Bus(bus) {
                track.output = Output::Parent;
            }
        }
    }
}

/// **The buses `track` writes**: its output's and its sends'.
pub fn writes(multitrack: &Multitrack, track: &Track) -> BTreeSet<NodeId> {
    output_of(multitrack, track)
        .bus()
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

/// **The buses that feed the sidechains of `track`'s effects**, its boxes'
/// among them.
pub fn keys(track: &Track) -> BTreeSet<NodeId> {
    let boxes = track.take_lanes.iter().flat_map(|lane| &lane.regions);
    track
        .effects
        .iter()
        .chain(boxes.flat_map(|region| &region.effects))
        .filter_map(|effect| effect.sidechain)
        .collect()
}

/// **What reaches `buses`**: the tracks that write them added to `tracks`,
/// and back through the buses each of those reads -- the one it is fed by
/// and those that feed its sidechains -- which are added to `buses`.
pub fn trace_back(
    multitrack: &Multitrack,
    tracks: &mut BTreeSet<NodeId>,
    buses: &mut BTreeSet<NodeId>,
) {
    loop {
        let before = tracks.len();
        for track in &multitrack.tracks {
            if !tracks.contains(&track.id) && !writes(multitrack, track).is_disjoint(buses) {
                tracks.insert(track.id);
                buses.extend(track.feed.bus());
                buses.extend(keys(track));
            }
        }
        if tracks.len() == before {
            return;
        }
    }
}

/// **One way a track reaches a folder's sum**: its output, or a send.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Reaching {
    /// The track.
    pub track: NodeId,
    /// The level it is carried at: a send's, and one for an output.
    pub level: f64,
    /// Whether it is read after the track's fader and mute.
    pub after_fader: bool,
}

/// **What reaches `folder`'s sum**, one step up: every track whose output or
/// whose send that is not muted goes to it, held by it or not, and none of
/// those it holds that go elsewhere. A group is one of them, as what it sums is
/// its own; a folder that does not sum is none, since its tracks go where they
/// go. A `folder` that does not sum is read as the group it would be: what goes
/// to its parent and finds this folder first.
pub fn reaching(multitrack: &Multitrack, folder: &Track) -> Vec<Reaching> {
    let bus = folder.feed.bus().filter(|_| folder.sums());
    let output = |track: &Track| match bus {
        Some(bus) => output_of(multitrack, track) == Output::Bus(bus),
        None => {
            let parent = match track.output {
                Output::Parent => true,
                Output::Bus(named) => multitrack.bus(named).is_none(),
                _ => false,
            };
            parent && first_sum_up(multitrack, track, folder.id)
        }
    };
    let mut out = Vec::new();
    for track in &multitrack.tracks {
        if track.id == folder.id || !track.has_strip() {
            continue;
        }
        if output(track) {
            out.push(Reaching {
                track: track.id,
                level: 1.0,
                after_fader: true,
            });
        }
        let sends = track.sends.iter().filter(|s| !s.muted && s.level > 0.0);
        out.extend(sends.filter(|s| Some(s.to) == bus).map(|s| Reaching {
            track: track.id,
            level: s.level,
            after_fader: s.tap == Tap::PostFader,
        }));
    }
    out
}

/// Whether `folder` is over `track` with no folder that sums between.
fn first_sum_up(multitrack: &Multitrack, track: &Track, folder: NodeId) -> bool {
    let mut seen = BTreeSet::from([track.id]);
    let mut at = track.id;
    while let Some(up) = folder_of(multitrack, at) {
        if up.id == folder {
            return true;
        }
        if up.sums() || !seen.insert(up.id) {
            return false;
        }
        at = up.id;
    }
    false
}

/// **The tracks a solo silences**: none while no track is soloed; else
/// every track off the path of a soloed one and not solo safe.
///
/// The path of a soloed track is what it reaches (the tracks fed by the
/// buses it writes, and on through theirs) and what reaches it (the tracks
/// that write the bus it is fed by, and back through theirs): a bus track
/// and a return stay heard, and so do the tracks summed into a soloed one,
/// whichever way the routing goes.
pub fn solo_muted(multitrack: &Multitrack) -> BTreeSet<NodeId> {
    // **a VCA soloed solos what it scales, and a folder what it holds**
    let mut marked: BTreeSet<NodeId> = BTreeSet::new();
    for track in multitrack.tracks.iter().filter(|t| t.soloed) {
        marked.insert(track.id);
        marked.extend(super::links::vca_members(multitrack, track.id));
        if track.is_folder() {
            marked.extend(descendants(multitrack, track.id));
        }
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
        // a VCA's track has no node to silence, nor a folder with no strip
        .filter(|t| !super::links::is_vca(multitrack, t.id) && t.has_strip())
        .map(|t| t.id)
        .collect()
}

/// **Whether `track` plays the regions of its take lanes**: a track fed by
/// them that is no folder and no VCA's. A bus track plays its bus, a folder
/// sums its tracks or nothing, a VCA scales its members, and none of them
/// has a take for a box to be part of.
pub fn plays_regions(multitrack: &Multitrack, track: &Track) -> bool {
    plays(track, &|id| super::links::is_vca(multitrack, id))
}

fn plays(track: &Track, vca: &dyn Fn(NodeId) -> bool) -> bool {
    track.feed.bus().is_none() && !track.is_folder() && !vca(track.id)
}

/// **What `track` may be fed by**, the one it is fed by among them: a group
/// by its own bus alone, which is what sums its tracks; a track that holds
/// boxes by what it holds, since a bus would leave them silent
/// ([`check_boxes`]); any other by what it will hold, or by a bus that is not
/// a group's.
pub fn feeds(multitrack: &Multitrack, track: &Track) -> Vec<Feed> {
    if track.sums() {
        return vec![track.feed];
    }
    let holds = !region_ids(track).is_empty();
    let summed = |bus: NodeId| {
        let mut groups = multitrack.tracks.iter().filter(|t| t.sums());
        groups.any(|t| t.feed.bus() == Some(bus))
    };
    let buses = multitrack.buses.iter().map(|b| b.id);
    let buses = buses.filter(|bus| {
        let held = track.feed.bus() == Some(*bus);
        held || !(holds || summed(*bus))
    });
    std::iter::once(Feed::Regions)
        .chain(buses.map(Feed::Bus))
        .collect()
}

/// **Whether `track` may be fed by `feed`**: `Err` says why a group may not.
/// Its bus is its sum, so another input would take the sum away with it; a
/// group is made a folder by the verb that says so.
pub fn check_feed(track: &Track, feed: Feed) -> Result<(), String> {
    if track.sums() && feed != track.feed {
        return Err(format!("{} is fed by the tracks it sums", named(track)));
    }
    Ok(())
}

/// **Whether `intent` leaves every box on a track that plays it**: `Err`
/// names the track, and why. A box placed, pasted, imported or rendered
/// onto a track that plays no regions ([`plays_regions`]) is refused, and so
/// is a track that holds boxes made a bus track, a folder or a VCA, so no
/// edit leaves a box where it would be silent. Boxes a track already held
/// while it played none (a document written before the rule) stay, and may
/// be trimmed or removed; that is what keeps undoing them whole.
pub fn check_boxes(
    multitrack: &Multitrack,
    intent: &super::edit::MultitrackIntent,
) -> Result<(), String> {
    use super::edit::MultitrackIntent;
    let vca = |id| super::links::is_vca(multitrack, id);
    match intent {
        MultitrackIntent::PlaceRegion { region, track, .. } => {
            let Some(target) = multitrack.track(*track) else {
                return Ok(());
            };
            let already = multitrack
                .locate(*region)
                .is_some_and(|(held, ..)| held.id == *track);
            if already || plays(target, &vca) {
                return Ok(());
            }
            Err(takes_no_box(target))
        }
        MultitrackIntent::SetTakeLane { take_lane, regions } => {
            let Some(held) = multitrack
                .tracks
                .iter()
                .find(|t| t.take_lanes.iter().any(|l| l.id == *take_lane))
            else {
                return Ok(());
            };
            if plays(held, &vca) {
                return Ok(());
            }
            let kept = region_ids(held);
            if regions.iter().all(|r| kept.contains(&r.id)) {
                return Ok(());
            }
            Err(takes_no_box(held))
        }
        MultitrackIntent::SetTracks { tracks } => {
            for after in tracks {
                if plays(after, &vca) {
                    continue;
                }
                let kept = multitrack
                    .track(after.id)
                    .filter(|before| !plays(before, &vca))
                    .map(region_ids)
                    .unwrap_or_default();
                if region_ids(after).is_subset(&kept) {
                    continue;
                }
                return Err(match multitrack.track(after.id) {
                    Some(before) if plays(before, &vca) => holds_boxes(after),
                    _ => takes_no_box(after),
                });
            }
            Ok(())
        }
        MultitrackIntent::SetLinks { links } => {
            let vca = |id| links.iter().any(|set| set.active && set.vca == Some(id));
            let was = |id| super::links::is_vca(multitrack, id);
            match multitrack
                .tracks
                .iter()
                .find(|t| vca(t.id) && !was(t.id) && !region_ids(t).is_empty())
            {
                Some(held) => Err(holds_boxes(held)),
                None => Ok(()),
            }
        }
        _ => Ok(()),
    }
}

fn region_ids(track: &Track) -> BTreeSet<NodeId> {
    track
        .take_lanes
        .iter()
        .flat_map(|l| l.regions.iter().map(|r| r.id))
        .collect()
}

fn named(track: &Track) -> String {
    super::picture::label(track)
}

fn takes_no_box(track: &Track) -> String {
    format!("{} plays no regions, so it takes no box", named(track))
}

fn holds_boxes(track: &Track) -> String {
    format!(
        "{} holds boxes, which a bus track, a folder or a VCA would not play",
        named(track)
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::multitrack::Track;

    fn track(id: u64) -> Track {
        Track::new(NodeId(id), NodeId(id + 100))
    }

    /// **A group is fed by its own bus and nothing else**, which no other
    /// track is offered: an empty track is fed by what it will hold or by a
    /// bus that is no group's.
    #[test]
    fn a_group_is_fed_by_its_sum_alone() {
        let mut multitrack = Multitrack {
            tracks: vec![track(1), track(2)],
            buses: vec![Bus::new(NodeId(50), 2)],
            ..Default::default()
        };
        sum_on(
            &mut multitrack.tracks,
            &mut multitrack.buses,
            NodeId(1),
            NodeId(51),
        );
        let [group, empty] = &multitrack.tracks[..] else {
            panic!("two tracks")
        };
        let bus = |id| Feed::Bus(NodeId(id));
        assert_eq!(feeds(&multitrack, group), [bus(51)]);
        assert_eq!(feeds(&multitrack, empty), [Feed::Regions, bus(50)]);
        assert!(check_feed(group, Feed::Regions).is_err());
        assert!(check_feed(group, bus(51)).is_ok());
        assert!(check_feed(empty, bus(50)).is_ok());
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

    /// **What reaches a group is what goes to its bus**: the tracks it holds
    /// that name no other output, a track outside it that names it, and a send
    /// to it at its level, before the fader or after it. What a folder between
    /// holds goes past it, and a group between is one that reaches.
    #[test]
    fn a_group_is_reached_by_what_goes_to_its_bus() {
        let mut multitrack = routed();
        let mut group = track(10);
        group.children = vec![NodeId(1), NodeId(2), NodeId(11), NodeId(12)];
        let mut folder = track(11);
        folder.children = vec![NodeId(4)];
        multitrack
            .tracks
            .extend([group, folder, track(12), track(13)]);
        sum_on(
            &mut multitrack.tracks,
            &mut multitrack.buses,
            NodeId(10),
            NodeId(60),
        );
        let at =
            |m: &Multitrack, id: u64| m.tracks.iter().position(|t| t.id == NodeId(id)).unwrap();
        let of = |m: &Multitrack, id: u64| -> Vec<(u64, f64, bool)> {
            reaching(m, &m.tracks[at(m, id)])
                .iter()
                .map(|r| (r.track.0, r.level, r.after_fader))
                .collect()
        };
        let whole = |id: u64| (id, 1.0, true);
        assert_eq!(
            of(&multitrack, 10),
            [whole(1), whole(2), whole(4), whole(12)]
        );
        assert_eq!(of(&multitrack, 11), [whole(4)], "as the group it would be");
        // one of them to the master, one outside to the group, one sent to it
        let held = at(&multitrack, 1);
        multitrack.tracks[held].output = Output::Master;
        let outside = at(&multitrack, 13);
        multitrack.tracks[outside].output = Output::Bus(NodeId(60));
        let verb = at(&multitrack, 3);
        let mut send = Send::new(1, NodeId(60));
        (send.level, send.tap) = (0.5, Tap::PreFader);
        multitrack.tracks[verb].sends = vec![send];
        assert_eq!(
            of(&multitrack, 10),
            [whole(2), (3, 0.5, false), whole(4), whole(12), whole(13)]
        );
        multitrack.tracks[verb].sends[0].muted = true;
        assert!(of(&multitrack, 10).iter().all(|r| r.0 != 3));
        // a folder that comes to sum stands between
        sum_on(
            &mut multitrack.tracks,
            &mut multitrack.buses,
            NodeId(11),
            NodeId(61),
        );
        assert_eq!(
            of(&multitrack, 10),
            [whole(2), whole(11), whole(12), whole(13)]
        );
        assert_eq!(of(&multitrack, 11), [whole(4)]);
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
            Output::Master,
            "the folder does not route"
        );
        multitrack.tracks[3].route_children = true;
        assert_eq!(output_of(&multitrack, &a), Output::Bus(NodeId(60)));
        let mut own = a.clone();
        own.output = Output::Bus(NodeId(50));
        assert_eq!(output_of(&multitrack, &own), Output::Bus(NodeId(50)));
        own.output = Output::Bus(NodeId(99));
        assert_eq!(
            output_of(&multitrack, &own),
            Output::Bus(NodeId(60)),
            "no such bus"
        );
        // past the folder to the master, and nowhere
        own.output = Output::Master;
        assert_eq!(output_of(&multitrack, &own), Output::Master);
        own.output = Output::Off;
        own.sends = vec![Send::new(1, NodeId(50))];
        assert_eq!(output_of(&multitrack, &own), Output::Off);
        assert_eq!(
            writes(&multitrack, &own),
            BTreeSet::from([NodeId(50)]),
            "its send alone"
        );
        multitrack.tracks[0] = own;
        let plan = crate::multitrack::nodes::plan(
            &multitrack,
            48_000.0,
            &std::collections::HashMap::new(),
        );
        assert_eq!(
            (plan.tracks[0].output, plan.tracks[0].to_master),
            (None, false)
        );
        assert_eq!(plan.tracks[0].sends.len(), 1);
    }

    /// **An output is written as what it is**, its parent as nothing, and a
    /// bus's as the id a file always held.
    #[test]
    fn an_output_is_written_as_nothing_a_name_or_a_bus() {
        for (output, written) in [
            (Output::Parent, serde_json::Value::Null),
            (Output::Master, serde_json::json!("master")),
            (Output::Off, serde_json::json!("none")),
            (Output::Bus(NodeId(50)), serde_json::json!(50)),
        ] {
            assert_eq!(serde_json::to_value(output).unwrap(), written);
            assert_eq!(serde_json::from_value::<Output>(written).unwrap(), output);
        }
        let plain = serde_json::to_value(track(1)).unwrap();
        assert!(plain.get("output").is_none(), "{plain}");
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
        a.output = Output::Bus(NodeId(51));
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

    /// A folder `9` over tracks `1` and `2`, a track `3` outside it: the
    /// rows in that order.
    fn foldered() -> Multitrack {
        let mut multitrack = Multitrack::new();
        let mut folder = track(9);
        folder.folder = true;
        folder.children = vec![NodeId(1), NodeId(2)];
        multitrack.tracks = vec![folder, track(1), track(2), track(3)];
        multitrack
    }

    fn ids(tracks: &[Track]) -> Vec<u64> {
        tracks.iter().map(|t| t.id.0).collect()
    }

    /// **A folder that does not sum has no strip and plans no node**; one
    /// that sums is a strip fed by its bus.
    #[test]
    fn a_folder_that_does_not_sum_plans_no_node() {
        let mut multitrack = foldered();
        let plan = |m: &Multitrack| {
            crate::multitrack::nodes::plan(m, 48_000.0, &std::collections::HashMap::new())
        };
        assert!(!multitrack.tracks[0].has_strip());
        let planned: Vec<u64> = plan(&multitrack).tracks.iter().map(|t| t.track.0).collect();
        assert_eq!(planned, vec![1, 2, 3]);
        // an empty folder is a folder too
        let mut empty = track(8);
        empty.folder = true;
        assert!(empty.is_folder() && !empty.has_strip());

        multitrack.buses = vec![Bus::new(NodeId(50), 2)];
        multitrack.tracks[0].feed = Feed::Bus(NodeId(50));
        multitrack.tracks[0].route_children = true;
        assert!(multitrack.tracks[0].sums());
        let planned = plan(&multitrack);
        assert_eq!(planned.tracks.len(), 4);
        assert_eq!(planned.tracks[1].output.map(|r| r.bus), Some(NodeId(50)));
    }

    /// **A folder's mute and solo reach every track it holds**, at any
    /// depth, through the port of their own: their own toggles are kept.
    #[test]
    fn a_folder_mutes_and_solos_what_it_holds() {
        let mut multitrack = foldered();
        // a folder inside the folder, holding 2
        let mut inner = track(7);
        inner.folder = true;
        inner.children = vec![NodeId(2)];
        multitrack.tracks[0].children = vec![NodeId(1), NodeId(7)];
        multitrack.tracks.insert(2, inner);
        assert_eq!(
            descendants(&multitrack, NodeId(9)),
            vec![NodeId(1), NodeId(7), NodeId(2)]
        );

        multitrack.tracks[0].muted = true;
        assert_eq!(
            silenced(&multitrack),
            BTreeSet::from([NodeId(1), NodeId(7), NodeId(2)])
        );
        assert!(!multitrack.tracks[1].muted, "a child's own mute is kept");
        let plan = crate::multitrack::nodes::plan(
            &multitrack,
            48_000.0,
            &std::collections::HashMap::new(),
        );
        let solo_mute = |id: u64| {
            plan.tracks
                .iter()
                .find(|t| t.track.0 == id)
                .map(|t| (t.mute, t.solo_mute))
        };
        assert_eq!(solo_mute(1), Some((0.0, 1.0)));
        assert_eq!(solo_mute(3), Some((0.0, 0.0)));

        multitrack.tracks[0].muted = false;
        multitrack.tracks[2].soloed = true;
        assert_eq!(
            silenced(&multitrack),
            BTreeSet::from([NodeId(1), NodeId(3)]),
            "the inner folder soloed solos what it holds"
        );
    }

    /// **A folder's tracks follow it**, and a track put in a folder or taken
    /// out of one moves with its containment.
    #[test]
    fn a_track_put_in_a_folder_follows_it() {
        let mut tracks = foldered().tracks;
        put_in_folder(&mut tracks, &[NodeId(3)], Some(NodeId(9))).unwrap();
        assert_eq!(ids(&tracks), vec![9, 1, 2, 3]);
        assert_eq!(tracks[0].children, vec![NodeId(1), NodeId(2), NodeId(3)]);
        put_in_folder(&mut tracks, &[NodeId(1)], None).unwrap();
        assert_eq!(ids(&tracks), vec![9, 2, 3, 1]);
        assert_eq!(tracks[0].children, vec![NodeId(2), NodeId(3)]);
        // a folder emptied is still a folder
        put_in_folder(&mut tracks, &[NodeId(2), NodeId(3)], None).unwrap();
        assert!(tracks[0].is_folder() && tracks[0].children.is_empty());
        // and a track is not a folder to put things in
        assert!(put_in_folder(&mut tracks, &[NodeId(2)], Some(NodeId(1))).is_err());
        assert!(put_in_folder(&mut tracks, &[NodeId(9)], Some(NodeId(9))).is_err());
    }

    /// **Tracks put before another go in its folder**, in the order they
    /// were in, each with what it holds; before none, after every other and
    /// out of any folder.
    #[test]
    fn tracks_moved_go_where_the_one_they_are_put_before_is() {
        let mut tracks = foldered().tracks;
        move_before(&mut tracks, &[NodeId(3)], Some(NodeId(2))).unwrap();
        assert_eq!(ids(&tracks), vec![9, 1, 3, 2]);
        assert_eq!(tracks[0].children, vec![NodeId(1), NodeId(3), NodeId(2)]);
        move_before(&mut tracks, &[NodeId(2), NodeId(1)], None).unwrap();
        assert_eq!(ids(&tracks), vec![9, 3, 1, 2]);
        assert_eq!(tracks[0].children, vec![NodeId(3)]);
        // a folder goes with what it holds, and not into itself
        move_before(&mut tracks, &[NodeId(9)], Some(NodeId(2))).unwrap();
        assert_eq!(ids(&tracks), vec![1, 9, 3, 2]);
        let was = tracks.clone();
        assert!(move_before(&mut tracks, &[NodeId(9)], Some(NodeId(3))).is_err());
        assert!(move_before(&mut tracks, &[NodeId(1)], Some(NodeId(50))).is_err());
        move_before(&mut tracks, &[NodeId(1)], Some(NodeId(1))).unwrap();
        assert_eq!(tracks, was);
    }

    /// **A track hidden takes what it holds out of sight**, and plays as it
    /// did.
    #[test]
    fn a_folder_hidden_hides_what_it_holds_and_silences_nothing() {
        let mut multitrack = foldered();
        let rates = std::collections::HashMap::new();
        let plan = |m: &Multitrack| crate::multitrack::nodes::plan(m, 48_000.0, &rates);
        let played = plan(&multitrack);
        assert!(out_of_sight(&multitrack).is_empty());
        multitrack.tracks[0].hidden = true;
        let away: Vec<u64> = out_of_sight(&multitrack).iter().map(|t| t.0).collect();
        assert_eq!(away, vec![1, 2, 9]);
        assert_eq!(plan(&multitrack), played);
    }

    /// **A row moved takes the folder of where it lands**: right under a
    /// folder's header or between its tracks it goes in, after its last
    /// track or under the stack it comes out, and a folder moved carries its
    /// tracks.
    #[test]
    fn a_row_moved_takes_the_folder_it_lands_in() {
        let dropped = |m: &Multitrack, id: u64, before: Option<u64>, under: bool| {
            let mut tracks = m.tracks.clone();
            drop_row(&mut tracks, NodeId(id), before.map(NodeId), under).unwrap();
            let held: Vec<u64> = tracks
                .iter()
                .filter(|t| t.id == NodeId(9))
                .flat_map(|t| t.children.iter().map(|c| c.0))
                .collect();
            (ids(&tracks), held)
        };
        let before = foldered();
        // 3 let go under the folder's header, and between its tracks
        assert_eq!(
            dropped(&before, 3, Some(1), false),
            (vec![9, 3, 1, 2], vec![3, 1, 2])
        );
        assert_eq!(
            dropped(&before, 3, Some(2), false),
            (vec![9, 1, 3, 2], vec![1, 3, 2])
        );
        // 1 under 3, which no folder holds: out
        assert_eq!(
            dropped(&before, 1, None, false),
            (vec![9, 2, 3, 1], vec![2])
        );
        // **the folder's last under the row below it: out, and that row is not
        // taken in**, the order being what 3 over 2 leaves too
        assert_eq!(
            dropped(&before, 2, None, false),
            (vec![9, 1, 3, 2], vec![1])
        );
        // the folder under 3: its tracks come with it
        assert_eq!(
            dropped(&before, 9, None, false),
            (vec![3, 9, 1, 2], vec![1, 2])
        );
        // where it was: nothing changes
        assert_eq!(
            dropped(&before, 2, Some(3), false),
            (vec![9, 1, 2, 3], vec![1]),
            "after the folder's last track is out of it"
        );

        // **with the folder at the end, the empty space under it is out**,
        // though the order stays as it was
        let mut last = foldered();
        last.tracks.pop();
        assert_eq!(dropped(&last, 2, None, true), (vec![9, 1, 2], vec![1]));
        assert_eq!(dropped(&last, 1, None, true), (vec![9, 2, 1], vec![2]));
        // the only track of a folder too, whose header is the row over it
        last.tracks.pop();
        last.tracks[0].children = vec![NodeId(1)];
        assert_eq!(dropped(&last, 1, None, true), (vec![9, 1], vec![]));

        // **after a folder's last track, it stays out**
        let mut before = foldered();
        before.tracks.push(track(4));
        assert_eq!(
            dropped(&before, 4, Some(3), false),
            (vec![9, 1, 2, 4, 3], vec![1, 2])
        );

        // **a folder let go at the end stays out of the folder above**: 9
        // past 8, which holds 3, does not go into 8
        let mut before = foldered();
        let mut eight = track(8);
        eight.folder = true;
        eight.children = vec![NodeId(3)];
        before.tracks.insert(3, eight);
        let mut tracks = before.tracks.clone();
        drop_row(&mut tracks, NodeId(9), None, false).unwrap();
        assert_eq!(ids(&tracks), vec![8, 3, 9, 1, 2]);
        assert_eq!(tracks[0].children, vec![NodeId(3)], "8 holds only 3");
        assert!(folder_of(&view_of(&tracks), NodeId(9)).is_none());
        assert!(drop_row(&mut tracks, NodeId(77), None, false).is_err());
    }

    /// **A row added takes the folder of where it lands** too.
    #[test]
    fn a_row_added_takes_the_folder_it_lands_in() {
        let before = foldered();
        for (at, held) in [(1, vec![5, 1, 2]), (2, vec![1, 5, 2]), (3, vec![1, 2])] {
            let mut tracks = before.tracks.clone();
            tracks.insert(at, track(5));
            contain_by_place(&before, &mut tracks);
            let children: Vec<u64> = tracks[0].children.iter().map(|c| c.0).collect();
            assert_eq!(children, held, "added at {at}");
        }
    }

    /// **A row made beside a track is at its level**: above it, or below it
    /// and what it holds, in the folder that holds it.
    #[test]
    fn a_row_made_beside_a_track_is_at_its_level() {
        let before = foldered();
        // below the folder's last track: still in the folder
        let mut tracks = before.tracks.clone();
        place_beside(
            &mut tracks,
            Track::new(NodeId(5), NodeId(50)),
            NodeId(2),
            true,
        )
        .unwrap();
        assert_eq!(ids(&tracks), vec![9, 1, 2, 5, 3]);
        assert_eq!(tracks[0].children, vec![NodeId(1), NodeId(2), NodeId(5)]);
        // above its first track: in it, first
        let mut tracks = before.tracks.clone();
        place_beside(
            &mut tracks,
            Track::new(NodeId(5), NodeId(50)),
            NodeId(1),
            false,
        )
        .unwrap();
        assert_eq!(ids(&tracks), vec![9, 5, 1, 2, 3]);
        assert_eq!(tracks[0].children, vec![NodeId(5), NodeId(1), NodeId(2)]);
        // below the folder: after what it holds, at its level
        let mut tracks = before.tracks.clone();
        place_beside(
            &mut tracks,
            Track::new(NodeId(5), NodeId(50)),
            NodeId(9),
            true,
        )
        .unwrap();
        assert_eq!(ids(&tracks), vec![9, 1, 2, 5, 3]);
        assert_eq!(tracks[0].children, vec![NodeId(1), NodeId(2)]);
        // above the folder: before it
        let mut tracks = before.tracks.clone();
        place_beside(
            &mut tracks,
            Track::new(NodeId(5), NodeId(50)),
            NodeId(9),
            false,
        )
        .unwrap();
        assert_eq!(ids(&tracks), vec![5, 9, 1, 2, 3]);
        assert!(
            place_beside(
                &mut tracks,
                Track::new(NodeId(6), NodeId(60)),
                NodeId(77),
                true
            )
            .is_err()
        );
    }

    /// **A track that plays no regions takes no box**: a box moved, set or
    /// imported onto a bus track or a folder is refused, a track holding
    /// boxes is not made a bus track, and a box the bus track already held
    /// may still be trimmed and removed.
    #[test]
    fn a_track_that_plays_no_regions_takes_no_box() {
        use crate::intent::{Against, Rules};
        use crate::multitrack::edit::{self, MultitrackIntent};
        use crate::multitrack::{Content, Region, Window};
        use crate::timebase::Second;
        use crate::{Lifetime, SourceRef};
        let boxed = |id: u64, at: f64| {
            Region::new(
                NodeId(id),
                Second(at),
                Second(1.0),
                Content::window(Window {
                    source: SourceRef {
                        source: crate::SourceId(1),
                        lifetime: Lifetime::Session,
                        generation: 0,
                        range: None,
                    },
                    start: 0.0,
                    duration: 1.0,
                }),
            )
        };
        let apply = |m: &mut Multitrack, intent: MultitrackIntent| {
            edit::apply(m, &intent, &Against::unstated(), &Rules::none())
        };
        let mut multitrack = routed();
        let mut folder = track(5);
        folder.folder = true;
        multitrack.tracks.push(folder);
        multitrack.tracks[0].take_lanes[0].place(boxed(10, 0.0));
        assert!(plays_regions(&multitrack, &multitrack.tracks[0]));
        assert!(
            !plays_regions(&multitrack, &multitrack.tracks[2]),
            "the return"
        );
        assert!(
            !plays_regions(&multitrack, &multitrack.tracks[4]),
            "the folder"
        );

        // a move onto the return, and onto the folder, is refused
        for (track, lane) in [(3, 103), (5, 105)] {
            let moved = apply(
                &mut multitrack,
                MultitrackIntent::PlaceRegion {
                    region: NodeId(10),
                    track: NodeId(track),
                    take_lane: NodeId(lane),
                    position: Second(0.0),
                    layer: 0,
                },
            );
            assert!(!moved.applied);
            assert!(
                moved.reason.as_deref().unwrap().contains("takes no box"),
                "{:?}",
                moved.reason
            );
        }
        // a lane set with a new box, and a track list that brings one
        let set = apply(
            &mut multitrack,
            MultitrackIntent::SetTakeLane {
                take_lane: NodeId(103),
                regions: vec![boxed(11, 0.0)],
            },
        );
        assert!(!set.applied);
        let mut tracks = multitrack.tracks.clone();
        tracks[4].take_lanes[0].place(boxed(12, 0.0));
        assert!(!apply(&mut multitrack, MultitrackIntent::SetTracks { tracks }).applied);
        // a track that holds a box is not made a bus track, nor a folder
        let mut tracks = multitrack.tracks.clone();
        tracks[0].feed = Feed::Bus(NodeId(50));
        let fed = apply(&mut multitrack, MultitrackIntent::SetTracks { tracks });
        assert!(fed.reason.as_deref().unwrap().contains("holds boxes"));
        assert_eq!(feeds(&multitrack, &multitrack.tracks[0]), [Feed::Regions]);
        let mut tracks = multitrack.tracks.clone();
        tracks[0].folder = true;
        assert!(!apply(&mut multitrack, MultitrackIntent::SetTracks { tracks }).applied);
        // a box the return held before the rule is trimmed, then removed
        multitrack.tracks[2].take_lanes[0].place(boxed(13, 0.0));
        let mut trimmed = boxed(13, 0.0);
        trimmed.length = Second(0.5);
        let kept = apply(
            &mut multitrack,
            MultitrackIntent::SetTakeLane {
                take_lane: NodeId(103),
                regions: vec![trimmed],
            },
        );
        assert!(kept.applied, "{:?}", kept.reason);
        let gone = apply(
            &mut multitrack,
            MultitrackIntent::SetTakeLane {
                take_lane: NodeId(103),
                regions: Vec::new(),
            },
        );
        assert!(gone.applied);
        // and a box moves between tracks that play
        let moved = apply(
            &mut multitrack,
            MultitrackIntent::PlaceRegion {
                region: NodeId(10),
                track: NodeId(2),
                take_lane: NodeId(102),
                position: Second(0.0),
                layer: 0,
            },
        );
        assert!(moved.applied);
    }
}
