//! **What is sounding, and the difference that makes it match.**
//!
//! The third projection, and the one with memory. The other two are functions
//! of a structure alone -- the props it is drawn with, the payloads a gesture
//! becomes -- and this one is a function of the structure *and of what a server
//! already holds*: a multitrack plays itself from the transport, so the nodes have
//! to **stay**. Rebuilding the tree on every edit would restart everything that
//! is sounding, and a hand dragging a box would hear its own gesture as a
//! stutter.
//!
//! # The shape: a reconciler, and the client is the host config
//!
//! [`clausters_document::multitrack::nodes::plan`] says what a multitrack *needs* --
//! which tracks, which clips, which readers, at which frames, with which
//! levels -- and it is pure. [`Instance`] holds what was made from the last one,
//! and [`Instance::reconcile`] answers the **difference** as a list of
//! [`Op`]: send this def, add this slot, set these ports, free that node. It
//! opens no socket, awaits nothing and allocates no resource. That is what
//! makes it testable with no server in the room, identical under NRT, and
//! usable by a standalone host with no client in the process.
//!
//! It is the shape React's reconciler has and for the same reason: the tree
//! that *should* be is cheap to describe, the tree that *is* costs real
//! resources, and everything hard is in the diff between them. What React calls
//! a host config -- who actually makes a node, who allocates -- is here the
//! client, and it stays there because a bus allocator is a property of a
//! running session and not of a multitrack.
//!
//! # Handles: the crate names things it cannot make
//!
//! An op never carries a node id, a bus index or a buffer number, because this
//! allocates none of them. It carries a **handle** -- a string this mints from
//! the document's own ids -- and the client keeps one table from handle to
//! whatever it made. A port that has to name a resource names it the same way
//! ([`Port::Bus`], [`Port::Buffer`]), resolved by the client as it applies.
//!
//! So the client's half is exactly: a table, an allocator, and a socket. That
//! is the acceptance of this milestone stated as a sentence.
//!
//! # What a `set` cannot express is torn down, and only that
//!
//! One thing: a clip whose source changed **width** is a different wiring -- a
//! mono take is panned into its track and a stereo one is balanced -- so it is
//! another clip def and is made again. A clip that changed **track** is not
//! torn down: a clip is a slot *inside* a track's group, and the server moves a
//! slot to another instance and re-wires it there (`/graph_moveSlot`), so its
//! readers and the curves mapped onto its ports go with it.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use clausters_core::graphs::mixer;
use clausters_core::graphs::plugin_catalog::REDUCTION;

use clausters_document::NodeId;
use clausters_document::multitrack::effects::{ChainOwner, INSTRUMENT};
use clausters_document::multitrack::nodes::{
    Plan, PlannedClip, PlannedCurve, PlannedEffect, PlannedFeed, PlannedTrack, SourceInfo,
};
use clausters_document::multitrack::tables::Table;

/// What the crate calls a thing it asked a client to make.
///
/// Minted from the document's own ids, so the same multitrack reconciled twice names
/// the same things -- which is what lets an `Instance` be compared in a test
/// instead of being watched through a server.
pub type Handle = String;

/// One value of one port, as an op states it.
///
/// A plain number where it is one, and a **reference** where the value is a
/// resource this did not allocate: the client resolves it out of the same table
/// it filled when it applied the op that made it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Port {
    /// A number, which is what most ports are.
    Number(f64),
    /// The index of a control bus, `offset` channels along its run.
    Bus {
        /// The bus's handle.
        bus: Handle,
        /// How many channels past its first this port wants.
        #[serde(default, skip_serializing_if = "is_zero")]
        offset: usize,
    },
    /// A buffer's number.
    Buffer {
        /// The buffer's handle.
        buffer: Handle,
    },
    /// **A node's id**: what a def that acts on a node is told -- an
    /// effect's blend pausing the slot it is in.
    Node {
        /// The node's handle.
        node: Handle,
    },
}

fn is_zero(n: &usize) -> bool {
    *n == 0
}

impl From<f64> for Port {
    fn from(value: f64) -> Self {
        Port::Number(value)
    }
}

impl From<f32> for Port {
    fn from(value: f32) -> Self {
        Port::Number(f64::from(value))
    }
}

/// The ports of one node, in name order so two of them compare and print the
/// same way whoever built them.
pub type Ports = BTreeMap<String, Port>;

/// **Where a plain group stands**: right beside a node, which is what says
/// which of the two writes first, or inside another group.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Place {
    /// Right before this node.
    Before(Handle),
    /// Right after this node.
    After(Handle),
    /// At the tail of this group.
    In(Handle),
}

/// **One thing a client does to a server** to make what sounds be what is
/// drawn.
///
/// Deliberately small and deliberately not OSC: the crate defines edits and
/// does not encode them, so what an `AddSlot` *is* on the wire stays the
/// client's, and a client that speaks to an embedded server over a ring rather
/// than a socket applies the same list.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "camelCase")]
pub enum Op {
    /// Send a def of `family` (`"synth"` or `"graph"`).
    ///
    /// In the order they come: a graph never names one that has not been sent,
    /// and getting that wrong fails in another process at instantiation with
    /// nothing to point at.
    Def {
        /// `"synth"` or `"graph"`.
        family: String,
        /// The def itself.
        spec: Value,
    },
    /// Wait for the defs just sent before anything else goes out.
    ///
    /// **One barrier for a whole batch, and only when something was sent.** A
    /// def send answers `/done`, so a `/done` left in flight is one the next
    /// command that waits for one takes as its own.
    Barrier,
    /// Instantiate a graph at the tail of a group: the multitrack itself, inside the
    /// transport's.
    #[serde(rename_all = "camelCase")]
    Graph {
        /// What to call it.
        handle: Handle,
        /// The group it is made at the tail of.
        parent: Handle,
        /// The graph's name.
        graph: String,
        /// Its ports, and the buses it is given by the names of its external
        /// ones.
        ports: Ports,
        /// What its group is called in the server's tree; what its handle
        /// names it where it says nothing.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
    },
    /// **A group at the top that follows transport `transport`**
    /// (`/transport_follow`): its nodes read that transport and nothing
    /// freezes them -- where an application's output goes, beside its
    /// governed group.
    Follow {
        /// What to call it.
        handle: Handle,
        /// The transport it follows.
        transport: i32,
    },
    /// **What is under node `handle` runs in the order of its signal**, so
    /// the server aligns its paths (`/group_sortMode`, mode 2): an effect
    /// that is late delays what it is added to by as much.
    Compensate {
        /// The group.
        handle: Handle,
    },
    /// **A group at the tail of `parent`, governed by transport
    /// `transport`** (`/transport_group`): the subtree that transport freezes
    /// and thaws, for an application whose governed group sits inside one of
    /// its own.
    Governed {
        /// What to call it.
        handle: Handle,
        /// The group it is made at the tail of.
        parent: Handle,
        /// The transport that governs it.
        transport: i32,
    },
    /// **The children of a group run side by side**, as many at once as their
    /// buses allow, in an order the server keeps by those buses
    /// (`/group_sortMode`, mode 1, and `/group_parallel`).
    Parallel {
        /// The group.
        handle: Handle,
    },
    /// **Another place for a node where its group leaves it open**
    /// (`/node_before`, `/node_after`): an effect among those of its chain.
    Order {
        /// The node.
        handle: Handle,
        /// Beside which.
        place: Place,
    },
    /// **What a group is called** in the server's tree (`/group_name`), in
    /// place of what its handle names it: one segment of the path a person
    /// reads and a `/group_query` takes.
    Name {
        /// The group.
        handle: Handle,
        /// Its name.
        name: String,
    },
    /// Allocate a run of `channels` **audio** buses -- one an application
    /// passes between two graphs of its own. Given back by [`Op::FreeBus`].
    AudioBus {
        /// What to call it.
        handle: Handle,
        /// How wide.
        channels: usize,
    },
    /// Pause (`run: false`) or resume a node (`/node_run`), its state kept.
    Run {
        /// The node.
        handle: Handle,
        /// Whether it runs.
        run: bool,
    },
    /// A plain group, beside another node or inside another group.
    Group {
        /// What to call it.
        handle: Handle,
        /// The node it stands beside, and on which side.
        #[serde(flatten)]
        place: Place,
    },
    /// Add a slot instance to a graph instance.
    Slot {
        /// What to call it.
        handle: Handle,
        /// The instance it goes in.
        target: Handle,
        /// The slot's name in that graph's surface.
        slot: String,
        /// Its ports.
        ports: Ports,
    },
    /// **Add one more of an open slot, holding `def`**: an effect of a chain,
    /// its def the one a hand inserted (`/graph_addSlot` with a def).
    Insert {
        /// What to call it.
        handle: Handle,
        /// The instance it goes in.
        target: Handle,
        /// The slot's name in that graph.
        slot: String,
        /// The def its open member holds.
        def: String,
        /// Its ports: the slot's own and the def's controls.
        ports: Ports,
    },
    /// **What was made for `from` is `to`'s from here on**, so that another
    /// may be made for `from` beside it: the table's own business, and
    /// nothing is sent.
    Rename {
        /// What it was made for.
        from: Handle,
        /// What it answers to now.
        to: Handle,
    },
    /// Move a slot instance into another graph instance, re-wired there and
    /// not made again: what hangs off its nodes stays.
    Move {
        /// The slot.
        handle: Handle,
        /// The instance it moves into.
        target: Handle,
    },
    /// A synth of `def`, in `target`.
    Synth {
        /// What to call it.
        handle: Handle,
        /// The def's name.
        def: String,
        /// The group it goes in.
        target: Handle,
        /// Its ports.
        ports: Ports,
    },
    /// A node of `voices` voices of `def`, in `target`, playing the event bus
    /// its `notes` names.
    Voices {
        /// What to call it.
        handle: Handle,
        /// The def's name.
        def: String,
        /// The group it goes in.
        target: Handle,
        /// How many notes it sounds at once.
        voices: usize,
        /// Its ports: its def's, and `notes`.
        ports: Ports,
    },
    /// Allocate a control bus of `channels`.
    Bus {
        /// What to call it.
        handle: Handle,
        /// How wide.
        channels: usize,
    },
    /// Allocate a buffer holding `samples`.
    Buffer {
        /// What to call it.
        handle: Handle,
        /// Its contents.
        samples: Vec<f32>,
    },
    /// Write ports onto a node that is already there.
    Set {
        /// The node.
        handle: Handle,
        /// Only what moved: a resend states what is already there.
        ports: Ports,
    },
    /// Map a port of a node onto a control bus, so a curve drives it.
    Map {
        /// The node whose surface names the port.
        handle: Handle,
        /// The port.
        port: String,
        /// The bus.
        bus: Handle,
    },
    /// Give a port back to the hand.
    ///
    /// **Not optional.** A port left mapped to a bus nobody writes holds
    /// whatever was in it, so a curve that was deleted would go on driving the
    /// control it drove, at the last value it happened to say.
    Unmap {
        /// The node.
        handle: Handle,
        /// The port.
        port: String,
    },
    /// Free a node.
    ///
    /// **Freeing a group frees what is inside it**, so `forget` names the
    /// handles that went with it -- the readers of a clip, the clips and meters
    /// of a track. A client drops those from its table without sending
    /// anything: a second free would name a node that is already gone, and
    /// keeping them would grow the table by every box a session ever removed.
    Free {
        /// The node.
        handle: Handle,
        /// What went with it.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        forget: Vec<Handle>,
    },
    /// Give a control bus back.
    FreeBus {
        /// The bus.
        handle: Handle,
    },
    /// Give a buffer back.
    FreeBuffer {
        /// The buffer.
        handle: Handle,
    },
    /// Give defs back (`/def_free`): generated ones nothing plays any more.
    FreeDef {
        /// Their names.
        names: Vec<String>,
    },
    /// **Roll or stop transport `transport`** (`/transport_play`,
    /// `/transport_stop`).
    TransportRun {
        /// The transport.
        transport: i32,
        /// Whether it rolls.
        rolling: bool,
    },
    /// **Stand transport `transport` at `sample`** of its own axis
    /// (`/transport_locateSample`).
    TransportLocate {
        /// The transport.
        transport: i32,
        /// Where it stands.
        sample: i64,
    },
    /// **The span transport `transport` wraps inside**, or none
    /// (`/transport_loop`).
    TransportLoop {
        /// The transport.
        transport: i32,
        /// `[start, end)` in samples, or `None` to stop looping.
        span: Option<(i64, i64)>,
    },
    /// **The spans transport `transport` plays in their order**
    /// (`/transport_chain`), in place of a loop.
    TransportChain {
        /// The transport.
        transport: i32,
        /// Each `[start, end)` in samples; none is no chain.
        spans: Vec<(i64, i64)>,
        /// Whether it starts over past the last.
        repeats: bool,
    },
    /// **Where a rolling transport stops**, and where it goes back to
    /// (`/transport_end`), or no mark.
    TransportEnd {
        /// The transport.
        transport: i32,
        /// The end and the return, in samples, or `None` to clear the mark.
        mark: Option<(i64, i64)>,
    },
    /// **How long a stop and a play ramp** on transport `transport`, in
    /// samples (`/transport_fade`).
    TransportFade {
        /// The transport.
        transport: i32,
        /// The ramp's length.
        samples: i64,
    },
    /// **Ready transport `transport`'s disk readers where it stands**, before
    /// a play: the engine's cue, carried out only in an engine an application
    /// holds.
    TransportCue {
        /// The transport.
        transport: i32,
    },
    /// **What transport `transport` governs starts again on its own memory**
    /// before a pass, so the tail an effect was sounding where the last one
    /// stopped is not heard in the next: carried out only in an engine an
    /// application holds, and by one that rolls not at all.
    TransportReset {
        /// The transport.
        transport: i32,
    },
    /// **Node `handle` brings what is heard as it is played, or no more**: no
    /// effect of another path makes it late. Carried out only in an engine an
    /// application holds.
    Live {
        /// The node.
        handle: Handle,
        /// Whether it does.
        live: bool,
    },
    /// **Transport `transport` is kept open, or no more**, while an input is
    /// heard through the tracks it governs: they run whether it rolls or not.
    /// Carried out only in an engine an application holds.
    TransportOpen {
        /// The transport.
        transport: i32,
        /// Whether it is.
        open: bool,
    },
    /// **Transport `transport` counts `speed` times as much of what it plays
    /// in each sample from here on**, standing on the same place of it, with
    /// the loop and the end mark as that count has them. Carried out only in
    /// an engine an application holds, whose takes are the ones read at a
    /// speed.
    TransportRecount {
        /// The transport.
        transport: i32,
        /// Times as fast as what it plays was recorded.
        speed: f64,
        /// `[start, end)` in samples of the new count, or `None` with no loop.
        span: Option<(i64, i64)>,
        /// The end and the return, or `None` with no mark.
        mark: Option<(i64, i64)>,
    },
    /// **Fill the control bus run a handle became** with `value`
    /// (`/bus_fill`): a meter zeroed as its transport pauses.
    FillBus {
        /// The bus.
        handle: Handle,
        /// The value.
        value: f32,
    },
    /// **An event lane on transport `transport`** (`/lane_new`), named by
    /// node `lane`, its notes made in node `target`.
    Lane {
        /// The transport.
        transport: i32,
        /// The node the lane is named by.
        lane: i32,
        /// The group its notes are made in.
        target: i32,
    },
    /// **A lane's data** (`/lane_set`), as `clausters_core::events::event_lane`
    /// reads it.
    LaneSet {
        /// The lane.
        lane: i32,
        /// Its data.
        data: String,
    },
    /// **What changed of a lane's notes** (`/lane_amend`), as
    /// `clausters_core::events::event_lane::EventLaneAmend` reads it.
    LaneAmend {
        /// The lane.
        lane: i32,
        /// The amendment.
        data: String,
    },
    /// A lane freed (`/lane_free`): its notes are released.
    LaneFree {
        /// The lane.
        lane: i32,
    },
}

impl Op {
    /// **The handle this op makes something for**: a node, a bus or a buffer.
    #[must_use]
    pub fn makes(&self) -> Option<&Handle> {
        match self {
            Op::Graph { handle, .. }
            | Op::Follow { handle, .. }
            | Op::Governed { handle, .. }
            | Op::Group { handle, .. }
            | Op::Slot { handle, .. }
            | Op::Insert { handle, .. }
            | Op::Synth { handle, .. }
            | Op::Voices { handle, .. }
            | Op::AudioBus { handle, .. }
            | Op::Bus { handle, .. }
            | Op::Buffer { handle, .. } => Some(handle),
            _ => None,
        }
    }

    /// **The handles a node this op makes is told to use**: the buses it
    /// reads and writes, its buffers, the nodes it answers to.
    pub fn uses(&self) -> impl Iterator<Item = &Handle> {
        let ports = match self {
            Op::Graph { ports, .. }
            | Op::Slot { ports, .. }
            | Op::Insert { ports, .. }
            | Op::Synth { ports, .. }
            | Op::Voices { ports, .. } => Some(ports),
            _ => None,
        };
        ports
            .into_iter()
            .flat_map(|ports| ports.values())
            .filter_map(|port| match port {
                Port::Number(_) => None,
                Port::Bus { bus, .. } => Some(bus),
                Port::Buffer { buffer } => Some(buffer),
                Port::Node { node } => Some(node),
            })
    }

    /// The handle whose node, bus or buffer this op frees.
    #[must_use]
    pub fn frees(&self) -> Option<&Handle> {
        match self {
            Op::Free { handle, .. } | Op::FreeBus { handle } | Op::FreeBuffer { handle } => {
                Some(handle)
            }
            _ => None,
        }
    }
}

/// **The master's graph**, which is the one of the multitrack's own: what the
/// whole of it is summed into.
pub const MULTITRACK: &str = "multitrack";

/// The group the curve nodes live in, **before** the tracks so a value is
/// written in the block it is read.
pub const CURVES: &str = "curves";

/// **The transport's group**: made at the top by every endpoint alike, it
/// **follows** the multitrack's transport, and everything of the multitrack is
/// made inside it, in the order of its signal -- the curves, the voices, the
/// tracks, the master -- so every node reads that transport, and a stop
/// freezes only [`TRACKS`].
pub const TRANSPORT: &str = "transport";

/// **The tracks' group**: each track a graph of its own in it, and a group for
/// each bus of the session something is summed into ([`sum_handle`]). It is
/// the group the transport governs -- the tracks, their clips and their
/// readers freeze on a stop, and the master beside them does not -- and its
/// children run side by side, since no two of them write one bus.
pub const TRACKS: &str = "tracks";

/// **The group the notes' voices are made in**, before the tracks: a
/// voice writes the bus of its box, and the box's clip reads it in the same
/// block only if the voice ran first. Inside the transport's group, so its
/// nodes read the transport, and outside the tracks', so a stop releases a
/// note rather than freezing it. Made the first time a plan holds a box of
/// notes.
///
/// **What it holds runs side by side**, as the tracks do: an instrument that is
/// one node, and for the notes of a synth's def a group of each track's
/// ([`voices_handle`]), since those of one box sum into one bus.
pub const VOICES: &str = "voices";

/// **The group the notes of a track's boxes are made in**, in [`VOICES`].
fn voices_handle(track: u64) -> Handle {
    format!("voices:{track}")
}

/// **The bus a box's voices sound into**, by its region: what the box's clip
/// reads, and what whoever plays its notes tells them as their `out`.
pub fn voice_bus_handle(region: u64) -> Handle {
    format!("voicebus:{region}")
}

fn track_handle(id: u64) -> Handle {
    format!("track:{id}")
}

/// **A bus of the session**, by its id in the document.
fn bus_handle(id: u64) -> Handle {
    format!("bus:{id}")
}

/// The copy a track fed by a bus reads it through.
/// **The node a track's instrument is**, named as an effect of the track's.
pub fn instrument_handle(track: u64) -> Handle {
    effect_handle(&track_handle(track), INSTRUMENT)
}

/// The bus it writes, and the strip the track reads that through.
fn instrument_bus_handle(track: u64) -> Handle {
    format!("instrumentbus:{track}")
}

fn instrument_strip_handle(track: u64) -> Handle {
    format!("instrument:{track}")
}

fn input_handle(track: u64) -> Handle {
    format!("in:{track}")
}

/// **What carries a track's output** into the master or into a bus: a node of
/// what it goes into.
fn output_handle(track: u64) -> Handle {
    format!("out:{track}")
}

/// **The buses a track writes**, one tap after another ([`mixer::Tap`]): this
/// instance's, so what carries the track anywhere has them to read.
pub(crate) fn taps_handle(track: u64) -> Handle {
    format!("taps:{track}")
}

/// **What is summed into bus `bus` of the session**: a group of the tracks',
/// one node for each output and each send that goes into it. One group for
/// them all, so the bus is written in one place of the tracks' order however
/// many feed it.
fn sum_handle(bus: u64) -> Handle {
    format!("sum:{bus}")
}

/// **A send of a track**, by the track and the send's id in it.
fn send_handle(track: u64, id: u64) -> Handle {
    format!("send:{track}:{id}")
}

fn meter_bus_handle(id: u64) -> Handle {
    format!("meterbus:{id}")
}

/// The control buses an effect of `holder`'s chain says its gain reduction on.
fn reduction_bus_handle(holder: &str, id: u64) -> Handle {
    format!("fxreduction:{holder}:{id}")
}

/// The master's loudness meter, and the bus it writes its readings on.
const LOUDNESS: &str = "loudness";
const LOUDNESS_BUS: &str = "loudnessbus";
/// The fold-down of a master wider than its outputs, and the bus it reads.
const FOLD: &str = "fold";
const FOLD_BUS: &str = "foldbus";

fn meter_handle(id: u64, n: usize) -> Handle {
    format!("meter:{id}:{n}")
}

pub(crate) fn clip_handle(id: u64) -> Handle {
    format!("clip:{id}")
}

fn reader_handle(region: u64, channel: usize) -> Handle {
    format!("reader:{region}:{channel}")
}

fn feed_handle(track: u64, channel: usize) -> Handle {
    format!("feed:{track}:{channel}")
}

fn clip_feed_handle(region: u64, channel: usize) -> Handle {
    format!("clipfeed:{region}:{channel}")
}

/// **The chain a holder's handle is**: the master's ([`MULTITRACK`]), a
/// track's or a box's.
fn chain_owner(holder: &str) -> Option<ChainOwner> {
    if holder == MULTITRACK {
        return Some(ChainOwner::Master);
    }
    let (kind, id) = holder.split_once(':')?;
    let id = NodeId(id.parse().ok()?);
    match kind {
        "track" => Some(ChainOwner::Track(id)),
        "clip" => Some(ChainOwner::Region(id)),
        _ => None,
    }
}

/// **An effect of a chain**: the slot it is in, by its holder's handle and
/// its id in the holder's chain.
fn effect_handle(holder: &str, id: u64) -> Handle {
    format!("fx:{holder}:{id}")
}

/// The bus an effect of `holder`'s chain keeps what it was given on, for its
/// blend: `own`'s, or the one the chain shares, since its effects are heard one
/// after another.
fn dry_bus_handle(holder: &str, own: Option<u64>) -> Handle {
    match own {
        Some(id) => format!("fxdry:{holder}:{id}"),
        None => format!("fxdry:{holder}"),
    }
}

fn curve_handle(id: u64) -> Handle {
    format!("curve:{id}")
}

fn curve_bus_handle(id: u64) -> Handle {
    format!("curvebus:{id}")
}

/// A curve's table is **replaced** rather than written into -- its length
/// changes with its first and last point -- so each one is its own buffer and
/// the generation is what keeps the old handle addressable until the new table
/// is in.
fn curve_buffer_handle(id: u64, generation: u32) -> Handle {
    format!("curvebuf:{id}:{generation}")
}

/// What a track is, once it is sounding.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct TrackState {
    channels: usize,
    ports: Ports,
    /// The slot its meters are in, which is where they read it.
    meters: String,
    /// What it is called in the server's tree.
    #[serde(default)]
    name: String,
}

/// What a clip is, once it is sounding.
///
/// The slot is kept because a source of another width is another clip def,
/// which is the one change a `set` cannot express; the track is kept so a track
/// that went away takes its clips out of the table with it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct ClipState {
    /// What it is called in the server's tree.
    #[serde(default)]
    name: String,
    slot: String,
    ports: Ports,
    track: u64,
    /// How wide that track is, which its slots are built by.
    #[serde(default)]
    width: usize,
}

/// **A track made again at another width, as it rings out**: the graph it was,
/// with its effects and its ways out and nothing that plays into it, under
/// names of its own, kept until it is silent ([`Instance::end_tail`]).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Tail {
    /// What stands for the track's id in its names.
    id: u64,
    /// The track it was.
    of: u64,
    track: TrackState,
    route: RouteState,
    chain: Chain,
    /// Its boxes with effects of their own, each by what stands for its id.
    clips: Vec<(u64, ClipState, Chain)>,
    /// The ports of it a curve drives, by the curve.
    maps: Vec<(u64, Handle, String)>,
}

/// Where what stands for a track's id in a tail's names is counted from: past
/// any id a document gives.
const TAILS: u64 = 1 << 62;

/// How many tails are kept at once: another ends the oldest.
const MOST_TAILS: usize = 8;

/// What a curve is, once it is sounding.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct CurveState {
    owner: Handle,
    /// Whether that owner is a box rather than a track -- which table to look
    /// in to find out whether it is still there.
    owner_is_clip: bool,
    /// The owner's own id, so the lookup needs no handle to be parsed back.
    owner_id: u64,
    /// Which making of that owner the port was mapped on. See
    /// [`Instance::makings`].
    owner_generation: u32,
    /// **The holder whose chain the owner is an effect of**, when the curve
    /// drives an effect's control rather than its holder's strip.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    chain: Option<Handle>,
    /// **The track whose send the owner is**, when the curve drives a
    /// send's port; `owner_id` is then the send's id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    send_track: Option<u64>,
    /// Whether the owner is the master.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    master: bool,
    port: String,
    table: Table,
    /// **Where its table starts and how far apart its samples are**, as
    /// they were last sent: a reconcile sends them again only when they
    /// moved, since an edit of anything else leaves them where they are.
    #[serde(default)]
    at: f64,
    #[serde(default)]
    step: f64,
    generation: u32,
    /// **Read and mapped on nothing** ([`PlannedTrack::shown`]): its bus is
    /// for the views of its parameter alone, so there is no map to make or
    /// to give back.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    shown: bool,
}

/// **Where one effect's gain is read**, by its id in its chain: the bus of
/// what it is given, for one a view draws it of, and, for one that says its
/// reduction, the first of the buses it says it on and how many.
pub(crate) type Reads = (u64, Option<Handle>, Option<(Handle, usize)>);

/// **What a server already holds of one multitrack**, and the diff that keeps it
/// right.
///
/// Held by whoever is playing the multitrack, across edits. It is state and says so:
/// the other two projections are functions of a structure and this one is a
/// function of a structure *and* of what was made from the last one.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Instance {
    /// The def names already sent. A multitrack asks for the widths it uses, and a
    /// take of another width arriving later asks for more.
    sent: BTreeSet<String>,
    /// **The widths those were made for**, with the master's: the defs are made
    /// again only for others, since every edit comes through here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    made_for: Option<(Vec<(usize, usize)>, usize)>,
    /// Whether the transport's group and the tracks' are up.
    #[serde(default)]
    grouped: bool,
    /// Whether the master's graph is up.
    multitrack: bool,
    /// **The graph the master is an instance of** (`mixer::multitrack_name`),
    /// which says how wide it is: a plan that names another is the master made
    /// again.
    #[serde(default)]
    graph: String,
    /// Whether the curve group is up.
    curve_group: bool,
    tracks: BTreeMap<u64, TrackState>,
    clips: BTreeMap<u64, ClipState>,
    readers: BTreeMap<String, Ports>,
    curves: BTreeMap<u64, CurveState>,
    /// **The curves a hand on a control holds**, at the hand's value until it
    /// lets go ([`Instance::hold`]).
    held: BTreeSet<u64>,
    /// **How many times each box has been made.**
    ///
    /// A handle is a name for "the node that plays region 3" and stays the same
    /// across a rebuild, which is what a client's table wants -- so a curve
    /// mapped onto the node that went cannot tell by the name alone that it
    /// went. This is what it tells by.
    ///
    /// It is kept apart from [`ClipState`] because the two have different
    /// lives: a box dragged to another track leaves its old track's table
    /// before it reaches the new one's, so the state it was in is gone by the
    /// time the making matters. A counter per region, never decremented.
    makings: BTreeMap<u64, u32>,
    /// Whether the voices' group is up.
    #[serde(default)]
    voice_group: bool,
    /// The tracks with a group for their notes ([`voices_handle`]).
    #[serde(default)]
    voicing: BTreeSet<u64>,
    /// The boxes of notes holding a bus for their voices, by region.
    #[serde(default)]
    voices: BTreeSet<u64>,
    /// **The chains that are sounding**, by their holder's handle: each
    /// effect's id, and what it was last told.
    #[serde(default)]
    chains: BTreeMap<Handle, Chain>,
    /// **The effects fading out of their chains**, each with its chain's
    /// holder and its id there: no part of the chain any more, and freed once
    /// nothing of them is heard ([`Self::let_go`]).
    #[serde(default)]
    leaving: Vec<(Handle, u64, EffectState)>,
    /// The tracks made again that ring out as they were.
    #[serde(default)]
    tails: Vec<Tail>,
    /// How many names have been given to what rings out.
    #[serde(default)]
    tails_named: u64,
    /// The boxes this plan makes again as what they were rings out.
    #[serde(skip)]
    rang: BTreeSet<u64>,
    /// Whether an effect taken out of a chain fades out
    /// ([`Self::set_fading`]).
    #[serde(skip)]
    fading: bool,
    /// **The session's buses that are allocated**, by id, with their width.
    #[serde(default)]
    buses: BTreeMap<u64, usize>,
    /// **Each sounding track's routing**, by its id.
    #[serde(default)]
    routes: BTreeMap<u64, RouteState>,
    /// **Each sounding track's instrument**, by the track's id.
    #[serde(default)]
    instruments: BTreeMap<u64, InstrumentState>,
    /// **How many times each track, effect, instrument and send and the
    /// master have been made**, by their handles: a curve over one of their ports is mapped
    /// again on a node made again.
    #[serde(default)]
    node_makings: BTreeMap<Handle, u32>,
    /// **What this plan makes that holds effects**: a chain made with its
    /// holder is whole from the first sample, and one that comes to a holder
    /// that sounds fades in.
    #[serde(skip)]
    fresh: BTreeSet<Handle>,
    /// **The buses something is summed into**, each with its group
    /// ([`sum_handle`]).
    #[serde(default)]
    sums: BTreeMap<u64, String>,
    /// What the master's own ports were last told.
    #[serde(default)]
    master_ports: Ports,
    /// Whether the master's meters are up.
    #[serde(default)]
    master_meter: bool,
    /// Whether the master's loudness meter is up.
    #[serde(default)]
    loudness: bool,
    /// **How many outputs the multitrack plays through**, where its holder
    /// knows ([`Self::set_outputs`]): a device's width. `None` is every
    /// channel the master has, which is what a render writes.
    #[serde(default)]
    outputs: Option<usize>,
    /// **The fold-down sounding**, as the master's width and the outputs'
    /// ([`Self::fold`]).
    #[serde(default)]
    fold: Option<(usize, usize)>,
}

/// **A track's instrument, once it is sounding**: the node its notes are
/// given, the bus it writes and the strip the track reads that bus through.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct InstrumentState {
    def: String,
    ports: Ports,
    /// How wide it writes.
    channels: usize,
    /// The width of the track its strip was made for, while it has one.
    strip: Option<usize>,
}

/// The master's meters, as a track's are keyed: by an id no track has.
pub const MASTER_METER: u64 = u64::MAX;

/// **What a track's output goes into**: a bus of the session, or the master,
/// how wide that is and how wide the track.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
struct Way {
    /// The bus, or `None` for the master.
    bus: Option<u64>,
    channels: usize,
    from: usize,
}

/// **Where a track's signal goes, once it is sounding**: the bus it is fed
/// by (with the bus's width and the track's), what its output goes into, and
/// its sends.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
struct RouteState {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    input: Option<(u64, usize, usize)>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    output: Option<Way>,
    #[serde(default)]
    output_ports: Ports,
    /// The curve its output's pan is mapped to: the track's own, where the
    /// track is panned on its way ([`mixer::way_out_pans`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    output_pan: Option<u64>,
    #[serde(default)]
    sends: BTreeMap<u64, SendState>,
}

/// What a send is, once it is sounding.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct SendState {
    bus: u64,
    channels: usize,
    track_channels: usize,
    tap: mixer::Tap,
    ports: Ports,
}

/// What an effect is, once it is sounding.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct EffectState {
    def: String,
    ports: Ports,
    bypass: bool,
    /// How many control buses it says its gain reduction on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    reduction: Option<usize>,
    /// How wide what it is given is.
    #[serde(default)]
    channels: usize,
    /// Whether it keeps it on a bus of its own.
    #[serde(default)]
    shows_given: bool,
}

/// A chain as it sounds: each effect's id, and what it was last told.
type Chain = Vec<(u64, EffectState)>;

/// The ports the **hand** writes: everything a curve is not driving.
///
/// A mapped control is taken back by a plain `set` -- that is the protocol's own
/// rule, and the right one, since it is what gives the fader back when a curve
/// is deleted. It also means that anything sending a value for a port a curve
/// drives **silences that curve**, and a multitrack reconciles on every edit, so
/// adding a box to a track was enough to stop its automation from being heard.
///
/// So the two stop competing. A curve owns the port it names and the hand's
/// value is not sent for it, which is also what a mixer means by an automation
/// in read: touching the fader under a curve does nothing until the curve is
/// gone. Writing *through* a curve -- touch, latch -- is a mode nothing has yet,
/// and it would be this function's answer changing rather than a set slipping
/// past.
fn hand_ports(ports: &[(&str, f32)], curves: &[PlannedCurve]) -> Ports {
    ports
        .iter()
        .filter(|(port, _)| !curves.iter().any(|curve| curve.port == *port))
        .map(|(port, value)| ((*port).to_string(), Port::from(*value)))
        .collect()
}

/// The curves over a holder's own strip, leaving out those over an effect of
/// its chain.
fn strip_curves(curves: &[PlannedCurve]) -> Vec<PlannedCurve> {
    curves.iter().filter(|c| c.is_strip()).cloned().collect()
}

/// **What a node is worth, control by control**: what is set over what its def
/// leaves the others at. What was set and no longer is goes back to the def's
/// value, since the node keeps the last one it was told.
fn over_defaults(defaults: &BTreeMap<String, f32>, set: &Ports) -> Ports {
    defaults
        .iter()
        .map(|(port, value)| (port.clone(), Port::from(*value)))
        .chain(
            set.iter()
                .map(|(port, value)| (port.clone(), value.clone())),
        )
        .collect()
}

/// Only what moved: a resend states what is already there and is heard by
/// nobody.
fn moved(now: &Ports, sent: &Ports) -> Ports {
    now.iter()
        .filter(|(port, value)| sent.get(*port) != Some(value))
        .map(|(port, value)| (port.clone(), value.clone()))
        .collect()
}

/// The bus `effect` of `holder`'s chain keeps what it is given on.
fn kept_on(holder: &str, effect: &PlannedEffect) -> Handle {
    dry_bus_handle(holder, effect.shows_given.then_some(effect.id))
}

/// **What `effect` is told where it is made, and what it is then worth**: a
/// control a curve drives is in neither, so it is set again once the curve
/// goes.
fn effect_ports(holder: &str, effect: &PlannedEffect, curves: &[PlannedCurve]) -> (Ports, Ports) {
    let hand = |port: &str| {
        let mut over = curves.iter().filter(|c| c.effect == Some(effect.id));
        !over.any(|c| c.port == port)
    };
    // what feeds its sidechain: the bus it names, nothing where its def knows
    // that for unconnected, or what it is given
    let key = effect.sidechain.as_ref().map(|side| {
        let port = match &effect.key {
            Some(route) => Port::Bus {
                bus: bus_handle(route.bus.0),
                offset: 0,
            },
            None if side.unconnected => Port::Number(-1.0),
            None => Port::Bus {
                bus: kept_on(holder, effect),
                offset: 0,
            },
        };
        (side.control.clone(), port)
    });
    let set: Ports = effect
        .ports
        .iter()
        .filter(|(port, _)| hand(port))
        .map(|(port, value)| (port.clone(), Port::from(*value)))
        .chain(key)
        .collect();
    let mut worth = over_defaults(&effect.defaults, &set);
    worth.retain(|port, _| hand(port));
    (set, worth)
}

/// **An effect that is there told what moved** of `effect`, `state` what it is.
fn tell_effect(
    holder: &str,
    effect: &PlannedEffect,
    curves: &[PlannedCurve],
    state: &mut EffectState,
    ops: &mut Vec<Op>,
) {
    let handle = effect_handle(holder, effect.id);
    let (_, ports) = effect_ports(holder, effect, curves);
    let mut moved = moved(&ports, &state.ports);
    match (state.bypass, effect.bypass) {
        (false, true) => {
            moved.insert(mixer::FX_ON.into(), Port::Number(0.0));
        }
        (true, false) => {
            ops.push(Op::Run {
                handle: handle.clone(),
                run: true,
            });
            moved.insert(mixer::FX_ON.into(), Port::Number(1.0));
        }
        _ => {}
    }
    if !moved.is_empty() {
        ops.push(Op::Set {
            handle,
            ports: moved,
        });
    }
    state.ports = ports;
    state.bypass = effect.bypass;
}

/// **An effect of `holder`'s chain, gone**: freed when `freeing`, and the
/// buses it had alone given back.
fn free_effect(holder: &str, id: u64, state: &EffectState, freeing: bool, ops: &mut Vec<Op>) {
    if freeing {
        ops.push(Op::Free {
            handle: effect_handle(holder, id),
            forget: Vec::new(),
        });
    }
    let reduction = (state.reduction.is_some()).then(|| reduction_bus_handle(holder, id));
    let given = state.shows_given.then(|| dry_bus_handle(holder, Some(id)));
    let buses = reduction.into_iter().chain(given);
    ops.extend(buses.map(|handle| Op::FreeBus { handle }));
}

/// `handle`'s group called `name` in the server's tree.
fn named(handle: &str, name: &str) -> Op {
    Op::Name {
        handle: handle.into(),
        name: name.into(),
    }
}

/// **What a track is called in the server's tree**: its name and its id, which
/// no other track has, with nothing that separates a path.
fn track_label(track: &PlannedTrack) -> String {
    label(&track.name, "track", track.track.0)
}

/// What a group is called: the `name` the document gives what it plays, or
/// `kind` where it has none, and its `id`, which no other beside it has.
fn label(name: &str, kind: &str, id: u64) -> String {
    let name = name.replace('/', "-");
    let name = match name.trim() {
        "" => kind,
        name => name,
    };
    format!("{name}:{id}")
}

/// **The buses of the session an output or a send goes into.**
fn summed(plan: &Plan) -> BTreeSet<u64> {
    (plan.tracks.iter())
        .flat_map(|track| track.output.iter().chain(track.sends.iter().map(|s| &s.to)))
        .map(|to| to.bus.0)
        .collect()
}

impl Instance {
    /// Nothing is sounding yet.
    pub fn new() -> Self {
        Self::default()
    }

    /// **How many outputs the multitrack plays through**: a device's width,
    /// which a master wider than it is folded down to from the next
    /// reconcile; `None` plays every channel of the master as it is.
    pub fn set_outputs(&mut self, outputs: Option<usize>) {
        self.outputs = outputs.filter(|outputs| *outputs > 0);
    }

    /// **Whether an effect taken out of a chain fades out of it** from the
    /// next reconcile on, as one put into it fades in: while it plays, and for
    /// a holder that then calls [`Self::let_go`].
    pub fn set_fading(&mut self, fading: bool) {
        self.fading = fading;
    }

    /// Whether anything fades out.
    pub fn leaves(&self) -> bool {
        !self.leaving.is_empty()
    }

    /// Whether `holder` has an effect, one that fades out included.
    pub(crate) fn holds_effects(&self, holder: &str) -> bool {
        self.chains.contains_key(holder) || self.leaving.iter().any(|(h, ..)| h == holder)
    }

    /// **The effects that faded out, freed**, once their fade is over.
    pub fn let_go(&mut self) -> Vec<Op> {
        let mut ops = Vec::new();
        while let Some((holder, id, state)) = self.leaving.pop() {
            free_effect(&holder, id, &state, true, &mut ops);
            self.free_shared(&holder, &state, &mut ops);
        }
        ops
    }

    /// The bus `holder`'s chain shares, given back with the last effect on it:
    /// `state`'s, which is no longer held.
    fn free_shared(&self, holder: &str, state: &EffectState, ops: &mut Vec<Op>) {
        let chain = self.chains.get(holder).into_iter().flatten();
        let leaving = self.leaving.iter().filter(|(h, ..)| h == holder);
        let mut others = chain.map(|(_, s)| s).chain(leaving.map(|(.., s)| s));
        if !state.shows_given && others.all(|s| s.shows_given) {
            ops.push(Op::FreeBus {
                handle: dry_bus_handle(holder, None),
            });
        }
    }

    /// Whether anything of a multitrack is believed to be sounding.
    ///
    /// The defs are not part of it: a def sent is on the server whatever this
    /// holds, and a torn-down instance that sent it again would be sending what
    /// is already there.
    pub fn is_sounding(&self) -> bool {
        self.grouped
            || self.multitrack
            || self.curve_group
            || !self.tracks.is_empty()
            || !self.clips.is_empty()
            || !self.readers.is_empty()
            || !self.curves.is_empty()
            || self.voice_group
            || !self.chains.is_empty()
    }

    /// Which control bus run each track's meters write, by track -- what a host
    /// reads every frame, and the reason a level that moves every block costs
    /// no message.
    ///
    /// A run of `2 * channels`: the level first and the mark that waits after
    /// it. The handle is the client's to resolve, like every other.
    pub fn meters(&self) -> Vec<(u64, Handle, usize)> {
        self.tracks
            .iter()
            .map(|(id, track)| (*id, meter_bus_handle(*id), track.channels))
            .collect()
    }

    /// **The handle of each effect sounding**, by the chain that holds it
    /// and its id in that chain, and of each track's instrument that is a node: what a node a plugin's own editor names is
    /// read back to, and what an editor is opened on.
    pub fn effect_handles(&self) -> Vec<(ChainOwner, u64, Handle)> {
        self.chains
            .iter()
            .filter_map(|(holder, chain)| Some((chain_owner(holder)?, holder, chain)))
            .flat_map(|(owner, holder, _)| {
                let handles = self.chain_handles(holder).into_iter();
                handles.map(move |(id, handle)| (owner, id, handle))
            })
            .chain(self.instruments.keys().map(|id| {
                let owner = ChainOwner::Track(NodeId(*id));
                (owner, INSTRUMENT, instrument_handle(*id))
            }))
            .collect()
    }

    /// The handle of each effect `holder`'s chain has made, by its id there.
    pub(crate) fn chain_handles(&self, holder: &str) -> Vec<(u64, Handle)> {
        let chain = self.chains.get(holder).into_iter().flatten();
        chain
            .map(|(id, _)| (*id, effect_handle(holder, *id)))
            .collect()
    }

    /// **What each sounding effect says of its gain**
    /// ([`Self::chain_readings`]), by the chain that holds it.
    pub(crate) fn effect_readings(&self) -> Vec<(ChainOwner, Reads)> {
        self.chains
            .keys()
            .filter_map(|holder| Some((chain_owner(holder)?, holder)))
            .flat_map(|(owner, holder)| {
                let said = self.chain_readings(holder).into_iter();
                said.map(move |said| (owner, said))
            })
            .collect()
    }

    /// What each effect of `holder`'s chain says of its gain, by its id
    /// there: the bus of what it is given, as wide as its chain, for one a
    /// view draws it of, and the control buses it says its reduction on, with
    /// how many, for one that says it. The handles are the client's to
    /// resolve.
    pub(crate) fn chain_readings(&self, holder: &str) -> Vec<Reads> {
        let chain = self.chains.get(holder).into_iter().flatten();
        chain
            .map(|(id, state)| {
                let said = |channels| (reduction_bus_handle(holder, *id), channels);
                let given = state.shows_given.then(|| dry_bus_handle(holder, Some(*id)));
                (*id, given, state.reduction.map(said))
            })
            .collect()
    }

    /// **The bus each sounding curve writes**, by the document's id for the
    /// curve: what every view of the parameter it drives reads, the value
    /// that is heard. The handle is the client's to resolve, like every other.
    pub fn curve_buses(&self) -> Vec<(u64, Handle)> {
        self.curves
            .keys()
            .map(|id| (*id, curve_bus_handle(*id)))
            .collect()
    }

    /// **The master's meter**: the bus its level is written to and how many
    /// channels, as [`Self::meters`] says a track's; `None` until it is up.
    pub fn master_meter(&self) -> Option<(Handle, usize)> {
        self.master_meter
            .then(|| (meter_bus_handle(MASTER_METER), self.master_channels()))
    }

    /// **The master's loudness**: the first of the buses its readings are
    /// written to, in the order of [`mixer::LOUDNESS_PORTS`]; `None` before
    /// it is up.
    pub fn loudness_bus(&self) -> Option<Handle> {
        self.loudness.then(|| LOUDNESS_BUS.to_string())
    }

    /// What measures the master started again, as a pass is about to: the
    /// integrated loudness and its range are of one pass, and its meters,
    /// which no stop freezes, would show the last one's level falling.
    pub(crate) fn measured_again(&self) -> Vec<Op> {
        let again = |handle: Handle, port: String| Op::Set {
            handle,
            ports: BTreeMap::from([(port, Port::Number(1.0))]),
        };
        let mut ops = Vec::new();
        if self.loudness {
            ops.push(again(LOUDNESS.into(), mixer::LOUDNESS_RESET.into()));
        }
        if self.master_meter {
            let port = mixer::METER_RESET_PORT;
            ops.extend([0, 1].map(|n| again(meter_handle(MASTER_METER, n), port.into())));
        }
        ops
    }

    fn master_channels(&self) -> usize {
        self.master_ports
            .get("channels")
            .and_then(|p| match p {
                Port::Number(n) => Some(*n as usize),
                _ => None,
            })
            .unwrap_or(2)
    }

    /// [`Instance::meters`] as the JSON both doors carry.
    pub fn meters_json(&self) -> String {
        let rows: Vec<Value> = self
            .meters()
            .into_iter()
            .map(|(track, bus, channels)| {
                serde_json::json!({ "track": track, "bus": bus, "channels": channels })
            })
            .collect();
        serde_json::to_string(&rows).unwrap_or_else(|_| "[]".into())
    }

    /// [`Instance::teardown`] as the JSON both doors carry.
    pub fn teardown_json(&mut self) -> String {
        serde_json::to_string(&self.teardown()).unwrap_or_else(|_| "[]".into())
    }

    /// **The difference between what is sounding and what `plan` says.**
    ///
    /// Everything already right is left alone, which is what lets a hand drag a
    /// box without hearing the rest of the multitrack restart. `gain` is the
    /// master's own level, which is the caller's and not the multitrack's;
    /// `transport` is the one it plays on, the caller's too, read only when
    /// the multitrack's structure is first made.
    pub fn reconcile(&mut self, plan: &Plan, gain: f32, transport: i32) -> Vec<Op> {
        let mut ops = Vec::new();
        self.fresh.clear();
        self.rang.clear();
        self.defs(plan, &mut ops);
        if !self.grouped {
            // **The transport's group first, the tracks' group inside it and
            // governed, the master after them**: every node reads the
            // transport, a stop freezes the tracks, and the master -- its
            // strip, its meter and its way out -- goes on running, so its
            // meter falls and its declick is heard across the stop.
            ops.extend(crate::pass::following_and_governed(
                TRANSPORT, TRACKS, transport,
            ));
            ops.push(named(TRANSPORT, "multitrack"));
            ops.push(Op::Parallel {
                handle: TRACKS.into(),
            });
            self.grouped = true;
        }
        // **A master of another width is another graph**, which a `set` cannot
        // reach: it is made again, and no track is
        if self.multitrack && self.graph != plan.graph {
            self.free_master(&mut ops);
        }
        if !self.multitrack {
            self.graph = plan.graph.clone();
            ops.push(Op::Graph {
                handle: MULTITRACK.into(),
                parent: TRANSPORT.into(),
                graph: plan.graph.clone(),
                ports: [("gain".to_string(), Port::from(gain))]
                    .into_iter()
                    .collect(),
                name: Some("master".into()),
            });
            self.made(MULTITRACK);
            self.multitrack = true;
        }
        let voiced = plan
            .tracks
            .iter()
            .any(|t| t.instrument.is_some() || t.clips.iter().any(|clip| clip.voices > 0));
        if voiced && !self.voice_group {
            // **Before the tracks**, so a voice has written its box's bus by
            // the time the box's clip reads it.
            ops.push(Op::Group {
                handle: VOICES.into(),
                place: Place::Before(TRACKS.into()),
            });
            ops.push(Op::Parallel {
                handle: VOICES.into(),
            });
            self.voice_group = true;
        }
        for graph in &plan.graphs {
            // a mono effect's graph, before the slot that holds it
            if let Some(name) = graph.get("name").and_then(Value::as_str)
                && self.sent.insert(name.to_string())
            {
                ops.push(Op::Def {
                    family: "graph".into(),
                    spec: graph.clone(),
                });
                ops.push(Op::Barrier);
            }
        }
        self.strips(plan, &mut ops);
        self.alloc_buses(plan, &mut ops);
        let summed = summed(plan);
        for bus in &summed {
            let handle = sum_handle(*bus);
            let name = plan.bus_names.get(bus).map_or("", String::as_str);
            let name = label(name, "sum", *bus);
            let held = self.sums.insert(*bus, name.clone());
            if held.is_none() {
                ops.push(Op::Group {
                    handle: handle.clone(),
                    place: Place::In(TRACKS.into()),
                });
            }
            if held.as_ref() != Some(&name) {
                ops.push(named(&handle, &name));
            }
        }
        self.tracks(&plan.tracks, plan.channels.max(1), &mut ops);
        self.master(plan, gain, &mut ops);
        self.fold(plan.channels, &mut ops);
        self.reap_curves(plan, &mut ops);
        // what rings out into a bus ends before it
        let buses: BTreeSet<u64> = plan.buses.iter().map(|r| r.bus.0).collect();
        if self.sums.keys().any(|bus| !summed.contains(bus))
            || self.buses.keys().any(|bus| !buses.contains(bus))
        {
            for tail in std::mem::take(&mut self.tails) {
                self.end(tail, &mut ops);
            }
        }
        self.sums.retain(|bus, _| {
            let stays = summed.contains(bus);
            if !stays {
                ops.push(Op::Free {
                    handle: sum_handle(*bus),
                    forget: Vec::new(),
                });
            }
            stays
        });
        self.free_buses(plan, &mut ops);
        ops
    }

    /// `handle` has been made once more.
    fn made(&mut self, handle: &str) {
        *self.node_makings.entry(handle.to_string()).or_default() += 1;
        self.fresh.insert(handle.to_string());
    }

    /// Which making of `handle` this is.
    fn making(&self, handle: &str) -> u32 {
        self.node_makings.get(handle).copied().unwrap_or(0)
    }

    /// **The master, freed**: its graph and everything in it, its fold-down and
    /// the buses they wrote. What a track's output goes into it through is the
    /// master's, so it goes too, and is made again with it.
    fn free_master(&mut self, ops: &mut Vec<Op>) {
        for tail in std::mem::take(&mut self.tails) {
            self.end(tail, ops);
        }
        let mut inside = self.free_chain(MULTITRACK, false, ops);
        for (id, route) in &mut self.routes {
            if route.output.is_some_and(|way| way.bus.is_none()) {
                route.output = None;
                route.output_pan = None;
                inside.push(output_handle(*id));
            }
        }
        if std::mem::take(&mut self.master_meter) {
            inside.extend([0, 1].map(|n| meter_handle(MASTER_METER, n)));
            ops.push(Op::FreeBus {
                handle: meter_bus_handle(MASTER_METER),
            });
        }
        if std::mem::take(&mut self.loudness) {
            inside.push(LOUDNESS.into());
            ops.push(Op::FreeBus {
                handle: LOUDNESS_BUS.into(),
            });
        }
        if self.fold.take().is_some() {
            ops.push(Op::Free {
                handle: FOLD.into(),
                forget: Vec::new(),
            });
            ops.push(Op::FreeBus {
                handle: FOLD_BUS.into(),
            });
        }
        self.master_ports.clear();
        self.multitrack = false;
        ops.push(Op::Free {
            handle: MULTITRACK.into(),
            forget: inside,
        });
    }

    /// **What a send, an instrument or an output to a bus plays through**,
    /// sent once each; what an output to the master does is with the master's
    /// own defs ([`mixer::defs_for`]).
    fn strips(&mut self, plan: &Plan, ops: &mut Vec<Op>) {
        let before = ops.len();
        let strips = plan.strips.iter().map(|&(from, to)| {
            let def = mixer::strip_def as fn(usize, usize) -> Result<Value, String>;
            (mixer::routing_def(from, to), def, from, to)
        });
        let outputs = plan.tracks.iter().filter_map(|track| {
            let (from, to) = (track.channels.max(1), track.output?.channels);
            let def = mixer::way_out_def as fn(usize, usize) -> Result<Value, String>;
            Some((mixer::way_out(from, to), def, from, to))
        });
        for (name, def, from, to) in strips.chain(outputs) {
            if self.sent.contains(&name) {
                continue;
            }
            let Ok(spec) = def(from, to) else {
                continue;
            };
            self.sent.insert(name);
            ops.push(Op::Def {
                family: "synth".into(),
                spec,
            });
        }
        self.key_routes(plan.routes.iter().copied(), ops);
        if ops.len() > before {
            ops.push(Op::Barrier);
        }
    }

    /// **The routes keyed effects fold their sidechain through**
    /// (`mixer::fitted_graph`), sent once each.
    pub(crate) fn key_routes(
        &mut self,
        routes: impl IntoIterator<Item = (usize, usize)>,
        ops: &mut Vec<Op>,
    ) {
        for (from, to) in routes {
            let name = mixer::route_name(from, to);
            if self.sent.contains(&name) {
                continue;
            }
            let Ok(spec) = mixer::route_def(from, to) else {
                continue;
            };
            self.sent.insert(name);
            ops.push(Op::Def {
                family: "synth".into(),
                spec,
            });
        }
    }

    /// **The session's buses the plan reads or writes**, allocated before
    /// anything names them; one of another width is allocated again.
    fn alloc_buses(&mut self, plan: &Plan, ops: &mut Vec<Op>) {
        for route in &plan.buses {
            let id = route.bus.0;
            match self.buses.get(&id) {
                Some(&channels) if channels == route.channels => {}
                held => {
                    if held.is_some() {
                        ops.push(Op::FreeBus {
                            handle: bus_handle(id),
                        });
                    }
                    ops.push(Op::AudioBus {
                        handle: bus_handle(id),
                        channels: route.channels,
                    });
                    self.buses.insert(id, route.channels);
                    // whatever read or wrote it is made again on the new one
                    let on = bus_handle(id);
                    for (_, effect) in self.chains.values_mut().flatten() {
                        effect
                            .ports
                            .retain(|_, port| !matches!(port, Port::Bus { bus, .. } if *bus == on));
                    }
                    for state in self.routes.values_mut() {
                        if state.input.is_some_and(|(bus, _, _)| bus == id) {
                            state.input = Some((u64::MAX, 0, 0));
                        }
                        if let Some(way) = &mut state.output
                            && way.bus == Some(id)
                        {
                            way.channels = 0;
                        }
                        for send in state.sends.values_mut() {
                            if send.bus == id {
                                send.bus = u64::MAX;
                            }
                        }
                    }
                }
            }
        }
    }

    /// **The buses nothing names any more**, given back once what read and
    /// wrote them is gone.
    fn free_buses(&mut self, plan: &Plan, ops: &mut Vec<Op>) {
        let named: BTreeSet<u64> = plan.buses.iter().map(|r| r.bus.0).collect();
        let gone: Vec<u64> = self
            .buses
            .keys()
            .copied()
            .filter(|id| !named.contains(id))
            .collect();
        for id in gone {
            self.buses.remove(&id);
            ops.push(Op::FreeBus {
                handle: bus_handle(id),
            });
        }
    }

    /// **The master's own ports, its curves, its chain and its meters.**
    fn master(&mut self, plan: &Plan, gain: f32, ops: &mut Vec<Op>) {
        let (strip, effects): (Vec<PlannedCurve>, Vec<PlannedCurve>) = plan
            .master
            .curves
            .iter()
            .cloned()
            .partition(PlannedCurve::is_strip);
        let ports = hand_ports(
            &[("gain", gain * plan.master.gain), ("pan", plan.master.pan)],
            &strip,
        );
        let moved = moved(&ports, &self.master_ports);
        if !moved.is_empty() {
            ops.push(Op::Set {
                handle: MULTITRACK.into(),
                ports: moved,
            });
        }
        self.master_ports = ports;
        self.master_ports
            .insert("channels".into(), Port::Number(plan.channels as f64));
        if !self.master_meter {
            self.meter(MASTER_METER, plan.channels.max(1), ops);
            self.loudness(ops);
            self.master_meter = true;
        }
        let making = self.making(MULTITRACK);
        self.curves(MULTITRACK, false, 0, making, &strip, ops);
        for curve in &strip {
            if let Some(state) = self.curves.get_mut(&curve.id.0) {
                state.master = true;
            }
        }
        self.chain(MULTITRACK, &plan.master_effects, &effects, ops);
        self.chain_curves(MULTITRACK, &effects, ops);
    }

    /// **A master wider than its outputs, folded down to them**: the field's
    /// fold-down of an output bus onto a narrower output path, by the
    /// standard table the tracks' way into a narrower master already uses
    /// (`mixer::route_def`). The master's way out writes a bus of its own
    /// (its `dest` ports), and a route after the multitrack, in the
    /// transport's group so a stop does not freeze it, reads the bus and
    /// writes the outputs. Nothing of the multitrack changes: a render, which
    /// states no outputs, writes every channel.
    fn fold(&mut self, master: usize, ops: &mut Vec<Op>) {
        let want = self
            .outputs
            .filter(|outputs| master > *outputs)
            .map(|outputs| (master, outputs));
        if self.fold == want {
            return;
        }
        if let Some((was, _)) = self.fold.take() {
            ops.push(Op::Free {
                handle: FOLD.into(),
                forget: Vec::new(),
            });
            ops.push(Op::FreeBus {
                handle: FOLD_BUS.into(),
            });
            if want.is_none() {
                // the master's channels to the outputs of their numbers again
                ops.push(Op::Set {
                    handle: MULTITRACK.into(),
                    ports: (0..was)
                        .map(|c| (mixer::dest_port(c), Port::Number(c as f64)))
                        .collect(),
                });
            }
        }
        let Some((master, outputs)) = want else {
            return;
        };
        let def = mixer::route_name(master, outputs);
        if !self.sent.contains(&def) {
            let Ok(spec) = mixer::route_def(master, outputs) else {
                return;
            };
            self.sent.insert(def.clone());
            ops.push(Op::Def {
                family: "synth".into(),
                spec,
            });
            ops.push(Op::Barrier);
        }
        let on = |c: usize| Port::Bus {
            bus: FOLD_BUS.into(),
            offset: c,
        };
        ops.push(Op::AudioBus {
            handle: FOLD_BUS.into(),
            channels: master,
        });
        ops.push(Op::Set {
            handle: MULTITRACK.into(),
            ports: (0..master).map(|c| (mixer::dest_port(c), on(c))).collect(),
        });
        let ports = (0..master)
            .map(|c| (format!("in{c}"), on(c)))
            .chain((0..outputs).map(|c| (format!("out{c}"), Port::Number(c as f64))))
            .collect();
        ops.push(Op::Synth {
            handle: FOLD.into(),
            def,
            target: TRANSPORT.into(),
            ports,
        });
        self.fold = want;
    }

    /// **Where one track's signal goes**: the copy it reads a bus through,
    /// what carries its output into the master (`master` channels wide) or
    /// into a bus, and its sends, each made again when what it reads or writes
    /// changed and set when only its values did; then the curves over its
    /// sends. All but the first are nodes of what they go into, and read the
    /// track's buses.
    fn route(
        &mut self,
        track: &PlannedTrack,
        master: usize,
        curves: &[PlannedCurve],
        ops: &mut Vec<Op>,
    ) {
        let id = track.track.0;
        let channels = track.channels.max(1);
        let mut state = self.routes.remove(&id).unwrap_or_default();
        let bus_port = |bus: u64, offset: usize| Port::Bus {
            bus: bus_handle(bus),
            offset,
        };
        // the bus it is fed by
        let input = track.input.map(|r| (r.bus.0, r.channels, channels));
        if state.input != input {
            if state.input.is_some() {
                ops.push(Op::Free {
                    handle: input_handle(id),
                    forget: Vec::new(),
                });
            }
            if let Some((bus, width, _)) = input {
                let ports = (0..width.min(channels))
                    .map(|k| (format!("in{k}"), bus_port(bus, k)))
                    .collect();
                ops.push(Op::Insert {
                    handle: input_handle(id),
                    target: track_handle(id),
                    slot: mixer::INPUT_SLOT.into(),
                    def: mixer::input_def_name(channels),
                    ports,
                });
            }
            state.input = input;
        }
        let reads = |tap: mixer::Tap| {
            (0..channels).map(move |k| {
                let (bus, offset) = (taps_handle(id), tap.offset(channels) + k);
                (format!("in{k}"), Port::Bus { bus, offset })
            })
        };
        // what its output goes into
        let output = match track.output {
            Some(to) => Some(Way {
                bus: Some(to.bus.0),
                channels: to.channels,
                from: channels,
            }),
            None => track.to_master.then_some(Way {
                bus: None,
                channels: master,
                from: channels,
            }),
        };
        // **a track of one channel has its image here**, where it meets more
        let pans = output.is_some_and(|way| mixer::way_out_pans(way.from, way.channels));
        let out_ports: Ports = if pans {
            hand_ports(&[("pan", track.pan)], &strip_curves(curves))
        } else {
            Ports::new()
        };
        let driven = curves.iter().find(|c| c.is_strip() && c.port == "pan");
        let driven = driven.filter(|_| pans).map(|c| c.id.0);
        if state.output != output {
            if state.output.is_some() {
                ops.push(Op::Free {
                    handle: output_handle(id),
                    forget: Vec::new(),
                });
            }
            if let Some(way) = output {
                let mut ports = out_ports.clone();
                ports.extend(reads(mixer::Tap::PostFader));
                let def = mixer::way_out(channels, way.channels);
                ops.push(match way.bus {
                    None => Op::Insert {
                        handle: output_handle(id),
                        target: MULTITRACK.into(),
                        slot: mixer::RETURN_SLOT.into(),
                        def,
                        ports,
                    },
                    Some(bus) => {
                        ports.extend(
                            (0..way.channels).map(|k| (format!("out{k}"), bus_port(bus, k))),
                        );
                        Op::Synth {
                            handle: output_handle(id),
                            def,
                            target: sum_handle(bus),
                            ports,
                        }
                    }
                });
            }
            state.output = output;
            // the map goes with the node it was on
            state.output_pan = None;
        } else if output.is_some() {
            if state.output_pan.is_some() && driven.is_none() {
                ops.push(Op::Unmap {
                    handle: output_handle(id),
                    port: "pan".into(),
                });
            }
            let moved = moved(&out_ports, &state.output_ports);
            if !moved.is_empty() {
                ops.push(Op::Set {
                    handle: output_handle(id),
                    ports: moved,
                });
            }
        }
        state.output_ports = out_ports;
        // **a pan's curve is heard where the track's signal is placed**, so it
        // is mapped here as well, to the bus the curve writes
        if let Some(curve) = driven.filter(|_| state.output_pan != driven) {
            ops.push(Op::Map {
                handle: output_handle(id),
                port: "pan".into(),
                bus: curve_bus_handle(curve),
            });
        }
        state.output_pan = driven;
        // its sends
        let mut sends = BTreeMap::new();
        for send in &track.sends {
            let handle = send_handle(id, send.id);
            let driven: Vec<&PlannedCurve> =
                curves.iter().filter(|c| c.send == Some(send.id)).collect();
            let ports: Ports = [
                ("gain", send.gain),
                ("pan", send.pan),
                ("mute", send.mute),
                (mixer::SOLO_MUTE, track.solo_mute),
            ]
            .into_iter()
            .filter(|(port, _)| !driven.iter().any(|c| c.port == *port))
            .map(|(port, value)| (port.to_string(), Port::from(value)))
            .collect();
            let held = state.sends.remove(&send.id);
            let same = held.as_ref().is_some_and(|h| {
                h.bus == send.to.bus.0
                    && h.channels == send.to.channels
                    && h.track_channels == channels
                    && h.tap == send.tap
            });
            if same {
                let held = held.expect("same");
                let moved = moved(&ports, &held.ports);
                if !moved.is_empty() {
                    ops.push(Op::Set {
                        handle: handle.clone(),
                        ports: moved,
                    });
                }
            } else {
                if held.is_some() {
                    ops.push(Op::Free {
                        handle: handle.clone(),
                        forget: Vec::new(),
                    });
                }
                let mut all = ports.clone();
                all.extend(reads(send.tap));
                for k in 0..send.to.channels {
                    all.insert(format!("out{k}"), bus_port(send.to.bus.0, k));
                }
                ops.push(Op::Synth {
                    handle: handle.clone(),
                    def: mixer::routing_def(channels, send.to.channels),
                    target: sum_handle(send.to.bus.0),
                    ports: all,
                });
                self.made(&handle);
            }
            sends.insert(
                send.id,
                SendState {
                    bus: send.to.bus.0,
                    channels: send.to.channels,
                    track_channels: channels,
                    tap: send.tap,
                    ports,
                },
            );
        }
        for gone in state.sends.keys() {
            ops.push(Op::Free {
                handle: send_handle(id, *gone),
                forget: Vec::new(),
            });
        }
        state.sends = sends;
        self.routes.insert(id, state);
        // the curves over its sends, each mapped on its send's slot
        for curve in curves {
            let Some(send) = curve.send.filter(|s| {
                self.routes
                    .get(&id)
                    .is_some_and(|r| r.sends.contains_key(s))
            }) else {
                continue;
            };
            let owner = send_handle(id, send);
            let making = self.making(&owner);
            self.curves(
                &owner,
                false,
                send,
                making,
                std::slice::from_ref(curve),
                ops,
            );
            if let Some(state) = self.curves.get_mut(&curve.id.0) {
                state.send_track = Some(id);
            }
        }
    }

    /// **A holder's chain made to be what `planned` says**, `curves` the
    /// holder's curves (those over an effect's control are this chain's).
    ///
    /// **An effect is made, freed or put elsewhere by itself**, so what the
    /// others are still sounding (a reverb's tail, a delay's repeats) goes on.
    /// It is a slot of the holder's graph, added at the head of it and put
    /// after the one before it in the chain, which the graph's sort leaves to
    /// whoever makes them, since they all replace one bus. One that is already
    /// there is told only what moved: a control's value, a bypass (a fade to
    /// what it was given, after which the effect pauses itself) or its end (the
    /// slot run again and faded in).
    pub(crate) fn chain(
        &mut self,
        holder: &str,
        planned: &[PlannedEffect],
        curves: &[PlannedCurve],
        ops: &mut Vec<Op>,
    ) {
        let mut held = self.chains.remove(holder).unwrap_or_default();
        let shares = held.iter().any(|(_, state)| !state.shows_given);
        // one on its way out that comes back is made again
        let (back, leaving) = std::mem::take(&mut self.leaving)
            .into_iter()
            .partition(|(h, id, _)| h == holder && planned.iter().any(|e| e.id == *id));
        self.leaving = leaving;
        for (_, id, state) in &back {
            free_effect(holder, *id, state, true, ops);
        }
        let shares = shares || back.iter().any(|(.., state)| !state.shows_given);
        // what stays is what is the same node; the rest goes first
        held.retain(|(id, state)| {
            let stays = planned.iter().any(|effect| {
                (effect.id, &effect.def, effect.channels, effect.shows_given)
                    == (*id, &state.def, state.channels, state.shows_given)
            });
            if !stays {
                // heard as what it is given before it goes, where it may be
                let again = planned.iter().any(|effect| effect.id == *id);
                if self.fading && !state.bypass && !again {
                    ops.push(Op::Set {
                        handle: effect_handle(holder, *id),
                        ports: [(mixer::FX_ON.to_string(), Port::Number(0.0))].into(),
                    });
                    self.leaving.push((holder.to_string(), *id, state.clone()));
                } else {
                    free_effect(holder, *id, state, true, ops);
                }
            }
            stays
        });
        let share = planned.iter().find(|effect| !effect.shows_given);
        let shared = dry_bus_handle(holder, None);
        let keeps = held.iter().any(|(_, state)| !state.shows_given)
            || (self.leaving.iter()).any(|(h, _, state)| h == holder && !state.shows_given);
        if shares && !keeps {
            ops.push(Op::FreeBus {
                handle: shared.clone(),
            });
        }
        if let Some(effect) = share.filter(|_| !keeps) {
            ops.push(Op::AudioBus {
                handle: shared,
                channels: effect.channels,
            });
        }
        // **A chain made whole is made last effect first**, each in its place
        // as it is added.
        if held.is_empty() {
            for effect in planned.iter().rev() {
                let state = self.make_effect(holder, effect, curves, false, ops);
                held.insert(0, (effect.id, state));
            }
        }
        for (at, effect) in planned.iter().enumerate() {
            let handle = effect_handle(holder, effect.id);
            let before = at.checked_sub(1).map(|at| planned[at].id);
            let beside = before.map(|id| Place::After(effect_handle(holder, id)));
            match held.iter().position(|(id, _)| *id == effect.id) {
                None => {
                    // bypassed until it is where it goes: it is heard as what
                    // it is given, wherever that is
                    let mut state = self.make_effect(holder, effect, curves, true, ops);
                    if let Some(place) = beside {
                        ops.push(Op::Order {
                            handle: handle.clone(),
                            place,
                        });
                    }
                    if !effect.bypass {
                        state.bypass = false;
                        ops.push(Op::Run {
                            handle: handle.clone(),
                            run: true,
                        });
                        ops.push(Op::Set {
                            handle,
                            ports: [(mixer::FX_ON.to_string(), Port::Number(1.0))].into(),
                        });
                    }
                    held.insert(at, (effect.id, state));
                }
                Some(was) => {
                    if was != at {
                        let place = Place::Before(effect_handle(holder, held[at].0));
                        ops.push(Op::Order { handle, place });
                        let moved = held.remove(was);
                        held.insert(at, moved);
                    }
                    tell_effect(holder, effect, curves, &mut held[at].1, ops);
                }
            }
        }
        if !held.is_empty() {
            self.chains.insert(holder.to_string(), held);
        }
    }

    /// **One effect inserted at the head of its holder's graph**, which begins
    /// at what it is given and fades in where the holder already sounds,
    /// `bypassed` for now or not.
    fn make_effect(
        &mut self,
        holder: &str,
        effect: &PlannedEffect,
        curves: &[PlannedCurve],
        bypassed: bool,
        ops: &mut Vec<Op>,
    ) -> EffectState {
        let handle = effect_handle(holder, effect.id);
        let dry = kept_on(holder, effect);
        if effect.shows_given {
            ops.push(Op::AudioBus {
                handle: dry.clone(),
                channels: effect.channels,
            });
        }
        let (mut ports, worth) = effect_ports(holder, effect, curves);
        let state = EffectState {
            def: effect.def.clone(),
            ports: worth,
            bypass: bypassed || effect.bypass,
            reduction: (effect.reduction > 0).then_some(effect.reduction),
            channels: effect.channels,
            shows_given: effect.shows_given,
        };
        if let Some(channels) = state.reduction {
            let bus = reduction_bus_handle(holder, effect.id);
            ops.push(Op::Bus {
                handle: bus.clone(),
                channels,
            });
            ports.insert(REDUCTION.into(), Port::Bus { bus, offset: 0 });
        }
        ports.insert(
            mixer::FX_ON.into(),
            Port::Number(if state.bypass { 0.0 } else { 1.0 }),
        );
        if !self.fresh.contains(holder) {
            ports.insert(mixer::FX_FROM.into(), Port::Number(0.0));
        }
        ports.insert(
            mixer::FX_SLOT_ID.into(),
            Port::Node {
                node: handle.clone(),
            },
        );
        for channel in 0..effect.channels {
            ports.insert(
                mixer::fx_dry_port(channel),
                Port::Bus {
                    bus: dry.clone(),
                    offset: channel,
                },
            );
        }
        ops.push(Op::Insert {
            handle: handle.clone(),
            target: holder.to_string(),
            slot: mixer::FX_SLOT.into(),
            def: effect.def.clone(),
            ports,
        });
        ops.push(named(&handle, &label(&effect.name, "fx", effect.id)));
        self.made(&handle);
        state
    }

    /// **A holder's chain, gone**: its effects freed when `freeing` (not when
    /// the holder is going, which takes them), the buses they kept what they
    /// were given on given back either way. Answers the effects' handles.
    pub(crate) fn free_chain(
        &mut self,
        holder: &str,
        freeing: bool,
        ops: &mut Vec<Op>,
    ) -> Vec<Handle> {
        let mut held = self.chains.remove(holder).unwrap_or_default();
        let (mine, leaving) = std::mem::take(&mut self.leaving)
            .into_iter()
            .partition(|(h, ..)| h == holder);
        self.leaving = leaving;
        held.extend(
            mine.into_iter()
                .map(|(_, id, state): (Handle, _, _)| (id, state)),
        );
        for (id, state) in &held {
            free_effect(holder, *id, state, freeing, ops);
        }
        if held.iter().any(|(_, state)| !state.shows_given) {
            ops.push(Op::FreeBus {
                handle: dry_bus_handle(holder, None),
            });
        }
        let handles = held.iter().map(|(id, _)| effect_handle(holder, *id));
        handles.collect()
    }

    /// **The curves over the effects of a holder's chain**, each mapped on
    /// the slot of the effect it drives.
    fn chain_curves(&mut self, holder: &str, curves: &[PlannedCurve], ops: &mut Vec<Op>) {
        let held: Vec<u64> = self
            .chains
            .get(holder)
            .map(|c| c.iter().map(|(id, _)| *id).collect())
            .unwrap_or_default();
        for curve in curves {
            let Some(effect) = curve.effect.filter(|e| held.contains(e)) else {
                continue;
            };
            let owner = effect_handle(holder, effect);
            let making = self.making(&owner);
            self.curves(
                &owner,
                false,
                effect,
                making,
                std::slice::from_ref(curve),
                ops,
            );
            if let Some(state) = self.curves.get_mut(&curve.id.0) {
                state.chain = Some(holder.to_string());
            }
        }
    }

    /// **Everything, freed.** The multitrack itself is untouched: what an instance
    /// holds is nodes, and nodes are not the document.
    pub fn teardown(&mut self) -> Vec<Op> {
        let mut ops = Vec::new();
        // Everything the two groups take with them, read before the tables are
        // emptied: a client drops these from its own table without sending
        // anything, since freeing a group frees what is inside it.
        for tail in std::mem::take(&mut self.tails) {
            self.take_back(tail);
        }
        let curves = self.curve_handles();
        let mut under: Vec<Handle> = self
            .tracks
            .keys()
            .flat_map(|id| {
                [
                    track_handle(*id),
                    meter_handle(*id, 0),
                    meter_handle(*id, 1),
                ]
            })
            .collect();
        under.extend(self.clips.keys().map(|id| clip_handle(*id)));
        under.extend(self.readers.keys().cloned());
        // every chain goes with its holder; the buses its effects kept what
        // they were given on are this instance's, and given back
        let leaving = self.leaving.iter().map(|(holder, ..)| holder);
        let holders: BTreeSet<Handle> = self.chains.keys().chain(leaving).cloned().collect();
        for holder in holders {
            under.extend(self.free_chain(&holder, false, &mut ops));
        }
        // every track's routing goes with it, and the session's buses and the
        // master's meters are this instance's, given back
        for (id, route) in std::mem::take(&mut self.routes) {
            if route.input.is_some() {
                under.push(input_handle(id));
            }
            if route.output.is_some() {
                under.push(output_handle(id));
            }
            under.extend(route.sends.keys().map(|send| send_handle(id, *send)));
        }
        self.node_makings.clear();
        under.extend(std::mem::take(&mut self.sums).into_keys().map(sum_handle));
        for (id, held) in std::mem::take(&mut self.instruments) {
            under.push(instrument_handle(id));
            if held.strip.is_some() {
                under.push(instrument_strip_handle(id));
            }
            ops.push(Op::FreeBus {
                handle: instrument_bus_handle(id),
            });
        }
        for id in std::mem::take(&mut self.buses).into_keys() {
            ops.push(Op::FreeBus {
                handle: bus_handle(id),
            });
        }
        if std::mem::take(&mut self.master_meter) {
            under.extend([meter_handle(MASTER_METER, 0), meter_handle(MASTER_METER, 1)]);
            ops.push(Op::FreeBus {
                handle: meter_bus_handle(MASTER_METER),
            });
        }
        if std::mem::take(&mut self.loudness) {
            under.push(LOUDNESS.into());
            ops.push(Op::FreeBus {
                handle: LOUDNESS_BUS.into(),
            });
        }
        self.master_ports.clear();
        if self.fold.take().is_some() {
            under.push(FOLD.into());
            ops.push(Op::FreeBus {
                handle: FOLD_BUS.into(),
            });
        }

        for (id, curve) in std::mem::take(&mut self.curves) {
            ops.push(Op::FreeBuffer {
                handle: curve_buffer_handle(id, curve.generation),
            });
            ops.push(Op::FreeBus {
                handle: curve_bus_handle(id),
            });
        }
        if std::mem::take(&mut self.curve_group) {
            ops.push(Op::Free {
                handle: CURVES.into(),
                forget: curves,
            });
        }
        for id in std::mem::take(&mut self.tracks).into_keys() {
            ops.push(Op::FreeBus {
                handle: meter_bus_handle(id),
            });
            ops.push(Op::FreeBus {
                handle: taps_handle(id),
            });
        }
        for id in std::mem::take(&mut self.voices) {
            ops.push(Op::FreeBus {
                handle: voice_bus_handle(id),
            });
        }
        self.readers.clear();
        self.clips.clear();
        self.makings.clear();
        let voice_group = std::mem::take(&mut self.voice_group);
        let master = std::mem::take(&mut self.multitrack);
        if std::mem::take(&mut self.grouped) {
            // One free: everything the multitrack holds is inside the transport's
            // group, the master's graph, the tracks' group and the voices'
            // included.
            let mut under = under;
            if master {
                under.push(MULTITRACK.into());
            }
            under.push(TRACKS.into());
            if voice_group {
                under.push(VOICES.into());
            }
            let voicing = std::mem::take(&mut self.voicing);
            under.extend(voicing.into_iter().map(voices_handle));
            ops.push(Op::Free {
                handle: TRANSPORT.into(),
                forget: under,
            });
        }
        ops
    }

    /// The defs this multitrack's widths need, and only the ones not sent.
    fn defs(&mut self, plan: &Plan, ops: &mut Vec<Op>) {
        let made_for = self.made_for.as_ref();
        if made_for
            .is_some_and(|(widths, master)| *widths == plan.widths && *master == plan.channels)
        {
            return;
        }
        self.made_for = Some((plan.widths.clone(), plan.channels));
        #[cfg(test)]
        tests::DEFS_MADE.set(tests::DEFS_MADE.get() + 1);
        let Ok(defs) = mixer::defs_for(&plan.widths, plan.channels) else {
            return;
        };
        let before = ops.len();
        for (family, specs) in [("synth", &defs.synth), ("graph", &defs.graph)] {
            for spec in specs {
                let Some(name) = spec.get("name").and_then(Value::as_str) else {
                    continue;
                };
                if !self.sent.insert(name.to_string()) {
                    continue;
                }
                ops.push(Op::Def {
                    family: family.to_string(),
                    spec: spec.clone(),
                });
            }
        }
        if ops.len() > before {
            ops.push(Op::Barrier);
        }
    }

    fn tracks(&mut self, planned: &[PlannedTrack], master: usize, ops: &mut Vec<Op>) {
        let clips: BTreeSet<u64> = planned
            .iter()
            .flat_map(|track| track.clips.iter().map(|clip| clip.region.0))
            .collect();
        let mut seen = BTreeSet::new();
        for track in planned {
            let id = track.track.0;
            seen.insert(id);
            let ports = hand_ports(
                &[
                    ("gain", track.gain),
                    ("pan", track.pan),
                    ("width", track.width),
                    ("mute", track.mute),
                    (mixer::SOLO_MUTE, track.solo_mute),
                    // what its VCAs scale it by, beside its fader
                    (mixer::VCA, track.vca),
                ],
                &strip_curves(&track.curves),
            );
            let channels = track.channels.max(1);
            // **What a `set` cannot express**: a track of another width is
            // another track graph, so it is made again -- and its clips with
            // it, which are another clip def on a track of another width.
            if (self.tracks.get(&id)).is_some_and(|held| held.channels != channels) {
                self.leave(id, planned, ops);
                self.ring_out(id, ops);
            }
            let handle = track_handle(id);
            let name = track_label(track);
            match self.tracks.get(&id) {
                None => {
                    ops.push(Op::AudioBus {
                        handle: taps_handle(id),
                        channels: mixer::tap_width(channels),
                    });
                    let mut given = ports.clone();
                    for tap in mixer::Tap::ALL {
                        let (bus, offset) = (taps_handle(id), tap.offset(channels));
                        given.insert(tap.bus().into(), Port::Bus { bus, offset });
                    }
                    ops.push(Op::Graph {
                        handle: handle.clone(),
                        parent: TRACKS.into(),
                        graph: track.graph.clone(),
                        ports: given,
                        name: Some(name.clone()),
                    });
                    self.made(&handle);
                    ops.push(Op::Bus {
                        handle: meter_bus_handle(id),
                        channels: 2 * channels,
                    });
                    self.meter_in(id, channels, &track.meters, ops);
                    self.tracks.insert(
                        id,
                        TrackState {
                            channels,
                            ports: ports.clone(),
                            meters: track.meters.clone(),
                            name,
                        },
                    );
                }
                Some(held) => {
                    let moved = moved(&ports, &held.ports);
                    if !moved.is_empty() {
                        ops.push(Op::Set {
                            handle: handle.clone(),
                            ports: moved,
                        });
                    }
                    if held.name != name {
                        ops.push(named(&handle, &name));
                    }
                    // **its meters read it elsewhere**: taken out of the
                    // slot they were in and made again in the new one
                    if held.meters != track.meters {
                        for n in 0..2 {
                            ops.push(Op::Free {
                                handle: meter_handle(id, n),
                                forget: Vec::new(),
                            });
                        }
                        self.meter_in(id, channels, &track.meters, ops);
                    }
                    self.tracks.insert(
                        id,
                        TrackState {
                            channels,
                            ports: ports.clone(),
                            meters: track.meters.clone(),
                            name,
                        },
                    );
                }
            }
            let strip = strip_curves(&track.curves);
            let effects: Vec<PlannedCurve> = track
                .curves
                .iter()
                .filter(|c| c.effect.is_some())
                .cloned()
                .collect();
            let making = self.making(&handle);
            self.curves(&handle, false, id, making, &strip, ops);
            self.curves_on(&handle, false, id, making, &track.shown, false, ops);
            self.route(track, master, &track.curves, ops);
            self.instrument(track, &effects, ops);
            if track.clips.iter().any(|clip| clip.voices > 0) && self.voicing.insert(id) {
                ops.push(Op::Group {
                    handle: voices_handle(id),
                    place: Place::In(VOICES.into()),
                });
                ops.push(named(&voices_handle(id), &track_label(track)));
            }
            self.clips((id, channels), &track.clips, &clips, ops);
            self.feed_on(
                &track_handle(id),
                &format!("feed:{id}:"),
                &|channel| feed_handle(id, channel),
                track.feed.as_ref(),
                ops,
            );
            self.chain(&track_handle(id), &track.effects, &effects, ops);
            self.chain_curves(&track_handle(id), &effects, ops);
        }
        // **what rings out follows its track's hand**, and goes with it
        for tail in std::mem::take(&mut self.tails) {
            let Some(held) = self
                .tracks
                .get(&tail.of)
                .filter(|_| seen.contains(&tail.of))
            else {
                self.end(tail, ops);
                continue;
            };
            let mut tail = tail;
            let heard = ["gain", "mute", mixer::SOLO_MUTE];
            let ports: Ports = (held.ports.iter())
                .filter(|(port, _)| heard.contains(&port.as_str()))
                .filter(|(port, _)| tail.track.ports.contains_key(*port))
                .map(|(port, value)| (port.clone(), value.clone()))
                .collect();
            let moved = moved(&ports, &tail.track.ports);
            if !moved.is_empty() {
                tail.track.ports.extend(moved.clone());
                ops.push(Op::Set {
                    handle: track_handle(tail.id),
                    ports: moved,
                });
            }
            self.tails.push(tail);
        }
        let gone: Vec<u64> = self
            .tracks
            .keys()
            .copied()
            .filter(|id| !seen.contains(id))
            .collect();
        for id in gone {
            self.free_track(id, ops);
        }
        let silent: Vec<u64> = self
            .instruments
            .keys()
            .copied()
            .filter(|id| !seen.contains(id))
            .collect();
        for id in silent {
            self.free_instrument(id, ops);
        }
        // kept while its track is there, for the notes that ring on past
        // their box
        self.voicing.retain(|id| {
            let stays = seen.contains(id);
            if !stays {
                ops.push(Op::Free {
                    handle: voices_handle(*id),
                    forget: Vec::new(),
                });
            }
            stays
        });
    }

    /// **A track's instrument, when it is one node**: made in the voices'
    /// group, as the notes of a synth's def are, onto a bus of its own, and
    /// read by the track through a strip in the slot a bus is read by. A
    /// track made again keeps the node and its state, and only the strip is
    /// made with it.
    ///
    /// A curve over one of its controls (among `curves`) drives the node's; of
    /// an instrument made for each note it is only read here, for the views of
    /// the control: its notes play through it ([`crate::multitrack::placed_notes`]).
    fn instrument(&mut self, track: &PlannedTrack, curves: &[PlannedCurve], ops: &mut Vec<Op>) {
        let node = instrument_handle(track.track.0);
        let over: Vec<PlannedCurve> = (curves.iter())
            .filter(|c| c.effect == Some(INSTRUMENT))
            .cloned()
            .collect();
        self.instrument_node(track, &over, ops);
        let making = self.making(&node);
        let maps = self.instruments.contains_key(&track.track.0);
        self.curves_on(&node, false, track.track.0, making, &over, maps, ops);
    }

    /// The node of [`Self::instrument`], told what no curve of `over` drives.
    fn instrument_node(&mut self, track: &PlannedTrack, over: &[PlannedCurve], ops: &mut Vec<Op>) {
        let id = track.track.0;
        let held = self.instruments.get(&id);
        let Some(planned) = &track.instrument else {
            if held.is_some() {
                self.free_instrument(id, ops);
            }
            return;
        };
        if held.is_some_and(|h| h.def != planned.def || h.channels != planned.channels) {
            self.free_instrument(id, ops);
        }
        let hand = |port: &str| !over.iter().any(|c| c.port == port);
        let ports: Ports = planned
            .ports
            .iter()
            .filter(|(port, _)| hand(port))
            .map(|(port, value)| (port.clone(), Port::from(*value)))
            .collect();
        let mut worth = over_defaults(&planned.defaults, &ports);
        worth.retain(|port, _| hand(port));
        let bus = |offset: usize| Port::Bus {
            bus: instrument_bus_handle(id),
            offset,
        };
        let mut strip = None;
        match self.instruments.get(&id) {
            Some(held) => {
                strip = held.strip;
                let moved = moved(&worth, &held.ports);
                if !moved.is_empty() {
                    ops.push(Op::Set {
                        handle: instrument_handle(id),
                        ports: moved,
                    });
                }
            }
            None => {
                ops.push(Op::AudioBus {
                    handle: instrument_bus_handle(id),
                    channels: planned.channels,
                });
                let mut all = ports.clone();
                all.insert("out".into(), bus(0));
                ops.push(Op::Synth {
                    handle: instrument_handle(id),
                    def: planned.def.clone(),
                    target: VOICES.into(),
                    ports: all,
                });
                self.made(&instrument_handle(id));
            }
        }
        let width = track.channels.max(1);
        if strip != Some(width) {
            if strip.is_some() {
                ops.push(Op::Free {
                    handle: instrument_strip_handle(id),
                    forget: Vec::new(),
                });
            }
            ops.push(Op::Insert {
                handle: instrument_strip_handle(id),
                target: track_handle(id),
                slot: mixer::INPUT_SLOT.into(),
                def: mixer::routing_def(planned.channels, width),
                ports: (0..planned.channels)
                    .map(|k| (format!("in{k}"), bus(k)))
                    .chain([("gain".to_string(), Port::Number(1.0))])
                    .collect(),
            });
        }
        self.instruments.insert(
            id,
            InstrumentState {
                def: planned.def.clone(),
                ports: worth,
                channels: planned.channels,
                strip: Some(width),
            },
        );
    }

    /// Track `id`'s instrument, gone: its node, its strip and its bus.
    fn free_instrument(&mut self, id: u64, ops: &mut Vec<Op>) {
        let Some(held) = self.instruments.remove(&id) else {
            return;
        };
        if held.strip.is_some() {
            ops.push(Op::Free {
                handle: instrument_strip_handle(id),
                forget: Vec::new(),
            });
        }
        ops.push(Op::Free {
            handle: instrument_handle(id),
            forget: Vec::new(),
        });
        ops.push(Op::FreeBus {
            handle: instrument_bus_handle(id),
        });
    }

    /// **The master's loudness meter**, its readings side by side on a bus of
    /// their own, in the order of [`mixer::LOUDNESS_PORTS`].
    fn loudness(&mut self, ops: &mut Vec<Op>) {
        ops.push(Op::Bus {
            handle: LOUDNESS_BUS.into(),
            channels: mixer::LOUDNESS_PORTS.len(),
        });
        let mut ports: Ports = BTreeMap::new();
        for (offset, port) in mixer::LOUDNESS_PORTS.into_iter().enumerate() {
            ports.insert(
                port.into(),
                Port::Bus {
                    bus: LOUDNESS_BUS.into(),
                    offset,
                },
            );
        }
        ops.push(Op::Slot {
            handle: LOUDNESS.into(),
            target: MULTITRACK.to_string(),
            slot: mixer::LOUDNESS_SLOT.into(),
            ports,
        });
        self.loudness = true;
    }

    /// Put this track's meters on it, and remember where they write.
    ///
    /// **Two of them**, which is one def twice: with no hold it is the level,
    /// with the core's hold it is the mark that stays up long enough to be
    /// read. Both are slot instances, so a multitrack nobody meters holds none.
    fn meter(&mut self, id: u64, channels: usize, ops: &mut Vec<Op>) {
        ops.push(Op::Bus {
            handle: meter_bus_handle(id),
            channels: 2 * channels,
        });
        self.meter_in(id, channels, mixer::METER_SLOT, ops);
    }

    /// **The two meters of `id` in `slot`**, over the run its bus holds:
    /// the slot is where they read the strip ([`mixer::meter_slot`]), so a
    /// strip that reads elsewhere has its meters taken out and made again
    /// there, writing the same run.
    fn meter_in(&mut self, id: u64, channels: usize, slot: &str, ops: &mut Vec<Op>) {
        let target = if id == MASTER_METER {
            MULTITRACK.to_string()
        } else {
            track_handle(id)
        };
        for (n, (run, hold)) in [(0, 0.0), (channels, mixer::METER_HOLD)]
            .into_iter()
            .enumerate()
        {
            let mut ports: Ports = BTreeMap::new();
            for channel in 0..channels {
                ports.insert(
                    mixer::meter_port(slot, &format!("out{channel}")),
                    Port::Bus {
                        bus: meter_bus_handle(id),
                        offset: run + channel,
                    },
                );
            }
            ports.insert(mixer::meter_port(slot, "hold"), Port::from(hold));
            ops.push(Op::Slot {
                handle: meter_handle(id, n),
                target: target.clone(),
                slot: slot.into(),
                ports,
            });
        }
    }

    /// **The clips that go on from `track` to another one, moved there**
    /// before it is freed with what it holds: each that fits the track it goes
    /// to as that track stands now ([`Self::clips`]).
    fn leave(&mut self, track: u64, planned: &[PlannedTrack], ops: &mut Vec<Op>) {
        for to in planned.iter().filter(|to| to.track.0 != track) {
            let (id, width) = (to.track.0, to.channels.max(1));
            if (self.tracks.get(&id)).is_none_or(|held| held.channels != width) {
                continue;
            }
            for clip in &to.clips {
                if let Some(held) = self.clips.get_mut(&clip.region.0)
                    && held.track == track
                    && held.slot == clip.slot
                    && held.width == width
                {
                    held.track = id;
                    ops.push(Op::Move {
                        handle: clip_handle(clip.region.0),
                        target: track_handle(id),
                    });
                }
            }
        }
    }

    /// The clips of `track`, a track's id and its width.
    fn clips(
        &mut self,
        (track, width): (u64, usize),
        planned: &[PlannedClip],
        planned_all: &BTreeSet<u64>,
        ops: &mut Vec<Op>,
    ) {
        let mut seen = BTreeSet::new();
        for clip in planned {
            let id = clip.region.0;
            seen.insert(id);
            let mut ports = hand_ports(
                &[("gain", clip.gain), ("pan", clip.pan), ("mute", clip.mute)],
                &strip_curves(&clip.curves),
            );
            // **A box of notes reads the bus its voices write**, one port per
            // channel: the bus is this instance's to ask for, and it is asked
            // for before the slot that names it.
            for channel in 0..clip.voices {
                ports.insert(
                    mixer::voice_port(channel),
                    Port::Bus {
                        bus: voice_bus_handle(id),
                        offset: channel,
                    },
                );
            }
            // **And plays its edges through it**, the fades a reader plays for
            // a box of samples.
            if let Some(edges) = &clip.edges {
                for (port, value) in [
                    (mixer::AT, edges.at),
                    (mixer::SPAN, edges.span),
                    (mixer::FADE_IN, edges.fade_in),
                    (mixer::FADE_OUT, edges.fade_out),
                    (mixer::FADE_IN_SHAPE, f64::from(edges.fade_in_shape.0)),
                    (mixer::FADE_IN_CURVE, edges.fade_in_shape.1),
                    (mixer::FADE_OUT_SHAPE, f64::from(edges.fade_out_shape.0)),
                    (mixer::FADE_OUT_CURVE, edges.fade_out_shape.1),
                ] {
                    ports.insert(port.to_string(), Port::Number(value));
                }
            }
            let held = self.clips.get(&id).cloned();
            // **a box given its first effect as it plays was heard without
            // it**, in its track's take: the effect fades in over that
            let fades = self.fading && held.is_none() && !self.rang.contains(&id);
            let name = label(&clip.name, "clip", id);
            // **What a `set` cannot express.** A source of another width is
            // another clip def, so that clip is made again, and so is one on a
            // track of another width than the one it was made in, whose slots
            // are other defs. A clip that changed track is a slot in another
            // group -- the node carries no track id to update, so a set would
            // leave it sounding through the track it came from -- and the
            // server moves it there, re-wired, with its readers and the maps
            // on its ports still on it.
            let held = match held {
                Some(held) if held.slot != clip.slot || held.width != width => {
                    self.free_clip(id, true, ops);
                    None
                }
                Some(held) if held.track != track => {
                    ops.push(Op::Move {
                        handle: clip_handle(id),
                        target: track_handle(track),
                    });
                    Some(held)
                }
                other => other,
            };
            if clip.voices > 0 && self.voices.insert(id) {
                ops.push(Op::AudioBus {
                    handle: voice_bus_handle(id),
                    channels: clip.voices,
                });
            }
            let generation = match held {
                None => {
                    ops.push(Op::Slot {
                        handle: clip_handle(id),
                        target: track_handle(track),
                        slot: clip.slot.clone(),
                        ports: ports.clone(),
                    });
                    ops.push(named(&clip_handle(id), &name));
                    if !fades {
                        self.fresh.insert(clip_handle(id));
                    }
                    let made = self.makings.entry(id).or_default();
                    *made += 1;
                    *made
                }
                Some(held) => {
                    let moved = moved(&ports, &held.ports);
                    if !moved.is_empty() {
                        ops.push(Op::Set {
                            handle: clip_handle(id),
                            ports: moved,
                        });
                    }
                    if held.name != name {
                        ops.push(named(&clip_handle(id), &name));
                    }
                    self.makings.get(&id).copied().unwrap_or(1)
                }
            };
            self.clips.insert(
                id,
                ClipState {
                    name,
                    slot: clip.slot.clone(),
                    ports: ports.clone(),
                    track,
                    width,
                },
            );
            let (strip, effects): (Vec<PlannedCurve>, Vec<PlannedCurve>) = clip
                .curves
                .iter()
                .cloned()
                .partition(|c| c.effect.is_none());
            self.curves(&clip_handle(id), true, id, generation, &strip, ops);
            self.readers(id, clip, ops);
            if clip.feed.is_some()
                || self
                    .readers
                    .keys()
                    .any(|h| h.starts_with(&format!("clipfeed:{id}:")))
            {
                self.feed_on(
                    &clip_handle(id),
                    &format!("clipfeed:{id}:"),
                    &|channel| clip_feed_handle(id, channel),
                    clip.feed.as_ref(),
                    ops,
                );
            }
            self.chain(&clip_handle(id), &clip.effects, &effects, ops);
            self.chain_curves(&clip_handle(id), &effects, ops);
        }
        // A clip the plan holds on another track is not gone: it moves when
        // that track is reached, whichever comes first.
        let gone: Vec<u64> = self
            .clips
            .iter()
            .filter(|(id, held)| {
                held.track == track && !seen.contains(id) && !planned_all.contains(id)
            })
            .map(|(id, _)| *id)
            .collect();
        for id in gone {
            self.free_clip(id, true, ops);
        }
    }

    /// **A track's own take**: one reader per channel in its feed slot, its
    /// buffer and its length set when they move. An edit of the track's
    /// regions changes neither, so it makes and frees nothing here.
    ///
    /// A region read apart is the same, on its clip ([`PlannedClip::feed`]):
    /// `target` is whose feed slot, `prefix` what its readers' handles start
    /// with and `handle` each one's.
    fn feed_on(
        &mut self,
        target: &str,
        prefix: &str,
        handle: &dyn Fn(usize) -> Handle,
        feed: Option<&PlannedFeed>,
        ops: &mut Vec<Op>,
    ) {
        let mut seen = BTreeSet::new();
        for (channel, buffer) in feed
            .map(|f| f.buffers.as_slice())
            .unwrap_or(&[])
            .iter()
            .enumerate()
        {
            let handle = handle(channel);
            seen.insert(handle.clone());
            let ports: Ports = [
                (mixer::BUF, f64::from(*buffer)),
                (mixer::CHAN, channel as f64),
                (mixer::SPAN, feed.map_or(0.0, |f| f.frames)),
            ]
            .into_iter()
            .map(|(port, value)| (port.to_string(), Port::Number(value)))
            .collect();
            match self.readers.get(&handle) {
                None => ops.push(Op::Slot {
                    handle: handle.clone(),
                    target: target.to_string(),
                    slot: mixer::FEED_SLOT.into(),
                    ports: ports.clone(),
                }),
                Some(sent) => {
                    let moved = moved(&ports, sent);
                    if !moved.is_empty() {
                        ops.push(Op::Set {
                            handle: handle.clone(),
                            ports: moved,
                        });
                    }
                }
            }
            self.readers.insert(handle, ports);
        }
        let gone: Vec<String> = self
            .readers
            .keys()
            .filter(|handle| handle.starts_with(prefix) && !seen.contains(*handle))
            .cloned()
            .collect();
        for handle in gone {
            self.readers.remove(&handle);
            ops.push(Op::Free {
                handle,
                forget: Vec::new(),
            });
        }
    }

    fn readers(&mut self, region: u64, clip: &PlannedClip, ops: &mut Vec<Op>) {
        let mut seen = BTreeSet::new();
        for reader in &clip.readers {
            let handle = reader_handle(region, reader.channel);
            seen.insert(handle.clone());
            let ports: Ports = [
                ("at", reader.at),
                ("buf", f64::from(reader.buffer)),
                ("chan", reader.channel as f64),
                ("loop", f64::from(u8::from(reader.looping))),
                ("span", reader.span),
                ("start", reader.start),
                ("rate", reader.rate),
                ("fade_in", reader.fade_in),
                ("fade_out", reader.fade_out),
                ("fade_in_shape", f64::from(reader.fade_in_shape.0)),
                ("fade_in_curve", reader.fade_in_shape.1),
                ("fade_out_shape", f64::from(reader.fade_out_shape.0)),
                ("fade_out_curve", reader.fade_out_shape.1),
            ]
            .into_iter()
            .chain({
                // its own channel at unity, or the region's matrix
                let own = if reader.channel == 0 {
                    [1.0, 0.0]
                } else {
                    [0.0, 1.0]
                };
                let [g0, g1] = reader.gains.unwrap_or(own);
                [
                    (mixer::READER_GAINS[0], f64::from(g0)),
                    (mixer::READER_GAINS[1], f64::from(g1)),
                ]
            })
            .map(|(port, value)| (port.to_string(), Port::Number(value)))
            .collect();
            match self.readers.get(&handle) {
                None => ops.push(Op::Slot {
                    handle: handle.clone(),
                    target: clip_handle(region),
                    slot: "source".into(),
                    ports: ports.clone(),
                }),
                Some(sent) => {
                    // Every one of these is an ordinary control, `buf`
                    // included, so a box that was re-cut over a different
                    // buffer keeps sounding.
                    let moved = moved(&ports, sent);
                    if !moved.is_empty() {
                        ops.push(Op::Set {
                            handle: handle.clone(),
                            ports: moved,
                        });
                    }
                }
            }
            self.readers.insert(handle, ports);
        }
        let prefix = format!("reader:{region}:");
        let gone: Vec<String> = self
            .readers
            .keys()
            .filter(|handle| handle.starts_with(&prefix) && !seen.contains(*handle))
            .cloned()
            .collect();
        for handle in gone {
            self.readers.remove(&handle);
            ops.push(Op::Free {
                handle,
                forget: Vec::new(),
            });
        }
    }

    /// **A hand holds the parameter curve `curve` drives at `value`, or lets
    /// go with `None`.**
    ///
    /// A control and the curve over its parameter are one parameter, so while a
    /// hand is on any view of it it is the hand that sets it -- **in the curve's
    /// node** (`mixer::CURVE_HELD`, `mixer::CURVE_VALUE`), so the bus the port
    /// is mapped to carries the hand's value and every view that reads that
    /// bus follows the hand; letting go gives the bus back to the curve, where
    /// it is by then. A curve of any holder is held alike (a track's, a send's,
    /// the master's, an effect's control), named by the document's id for it.
    /// Nothing here is an edit, and a curve that is not sounding has nothing to
    /// hold.
    pub fn hold(&mut self, curve: u64, value: Option<f32>) -> Vec<Op> {
        self.held.retain(|held| self.curves.contains_key(held));
        if !self.curves.contains_key(&curve) {
            return Vec::new();
        }
        let id = curve;
        let handle = curve_handle(id);
        let ports = match value {
            Some(value) => {
                self.held.insert(id);
                [
                    (mixer::CURVE_HELD.to_string(), Port::Number(1.0)),
                    (mixer::CURVE_VALUE.to_string(), Port::from(value)),
                ]
                .into_iter()
                .collect()
            }
            None => {
                if !self.held.remove(&id) {
                    return Vec::new();
                }
                [(mixer::CURVE_HELD.to_string(), Port::Number(0.0))]
                    .into_iter()
                    .collect()
            }
        };
        vec![Op::Set { handle, ports }]
    }

    /// Put each curve's table on the server and map the port to it.
    ///
    /// A curve is **not** a member of the multitrack's graph, and that is the point:
    /// it writes a control bus, the port is mapped to that bus, and the port's
    /// own member ids stay private. The table is read at the transport's own
    /// position, so a locate costs no message at all -- which is the whole
    /// reason a curve is a table and not a stream of sets.
    fn curves(
        &mut self,
        owner: &str,
        owner_is_clip: bool,
        owner_id: u64,
        generation: u32,
        planned: &[PlannedCurve],
        ops: &mut Vec<Op>,
    ) {
        self.curves_on(
            owner,
            owner_is_clip,
            owner_id,
            generation,
            planned,
            true,
            ops,
        );
    }

    /// **The curves of `owner`**, each with its reader and its bus, and,
    /// where `maps`, its port mapped to that bus; a curve only read
    /// (`maps` false) writes its bus for the views of its parameter.
    // `curves`' own arguments and whether it maps: a struct of them would be
    // one more name for what the call already spells
    #[allow(clippy::too_many_arguments)]
    fn curves_on(
        &mut self,
        owner: &str,
        owner_is_clip: bool,
        owner_id: u64,
        generation: u32,
        planned: &[PlannedCurve],
        maps: bool,
        ops: &mut Vec<Op>,
    ) {
        for curve in planned {
            let id = curve.id.0;
            match self.curves.get(&id).cloned() {
                None => {
                    if !std::mem::replace(&mut self.curve_group, true) {
                        // before whatever follows one: the voices too
                        let first = if self.voice_group { VOICES } else { TRACKS };
                        ops.push(Op::Group {
                            handle: CURVES.into(),
                            place: Place::Before(first.into()),
                        });
                    }
                    ops.push(Op::Buffer {
                        handle: curve_buffer_handle(id, 0),
                        samples: curve.table.to_vec(),
                    });
                    ops.push(Op::Bus {
                        handle: curve_bus_handle(id),
                        channels: 1,
                    });
                    ops.push(Op::Synth {
                        handle: curve_handle(id),
                        def: mixer::curve_name().to_string(),
                        target: CURVES.into(),
                        ports: [
                            ("at".to_string(), Port::Number(curve.at)),
                            (
                                "buf".to_string(),
                                Port::Buffer {
                                    buffer: curve_buffer_handle(id, 0),
                                },
                            ),
                            (
                                "out".to_string(),
                                Port::Bus {
                                    bus: curve_bus_handle(id),
                                    offset: 0,
                                },
                            ),
                            ("step".to_string(), Port::Number(curve.step)),
                        ]
                        .into_iter()
                        .collect(),
                    });
                    if maps {
                        ops.push(Op::Map {
                            handle: owner.to_string(),
                            port: curve.port.clone(),
                            bus: curve_bus_handle(id),
                        });
                    }
                    self.curves.insert(
                        id,
                        CurveState {
                            owner: owner.to_string(),
                            owner_is_clip,
                            owner_id,
                            owner_generation: generation,
                            chain: None,
                            send_track: None,
                            master: false,
                            port: curve.port.clone(),
                            table: curve.table.clone(),
                            at: curve.at,
                            step: curve.step,
                            generation: 0,
                            shown: !maps,
                        },
                    );
                }
                Some(held) => {
                    if maps
                        && (held.owner != owner
                            || held.owner_generation != generation
                            || held.shown)
                    {
                        // **The map belongs to the node, not to the curve.** A
                        // clip whose source changed width is a new node, and
                        // the port that was mapped went away with the old one
                        // while the curve went on writing a bus nobody reads.
                        // The hand does not send that port either (`hand_ports`
                        // leaves it to the curve), so the box would come back
                        // at the def's own default -- which is how a clip
                        // dragged to another track played flat out, when that
                        // was a rebuild too.
                        ops.push(Op::Map {
                            handle: owner.to_string(),
                            port: curve.port.clone(),
                            bus: curve_bus_handle(id),
                        });
                    }
                    let mut table_generation = held.generation;
                    // **only what moved**: where the table starts and its
                    // step change with the curve's own place, never with an
                    // edit of anything else
                    let mut ports: Ports = BTreeMap::new();
                    if held.at != curve.at {
                        ports.insert("at".to_string(), Port::Number(curve.at));
                    }
                    if held.step != curve.step {
                        ports.insert("step".to_string(), Port::Number(curve.step));
                    }
                    if held.table != curve.table {
                        // A curve whose points moved is a new table, and a
                        // table is **replaced** rather than written into -- its
                        // length changes with its first and last point. `buf`
                        // is an ordinary control, so the reader follows without
                        // stopping.
                        table_generation += 1;
                        ops.push(Op::Buffer {
                            handle: curve_buffer_handle(id, table_generation),
                            samples: curve.table.to_vec(),
                        });
                        ports.insert(
                            "buf".to_string(),
                            Port::Buffer {
                                buffer: curve_buffer_handle(id, table_generation),
                            },
                        );
                    }
                    if !ports.is_empty() {
                        ops.push(Op::Set {
                            handle: curve_handle(id),
                            ports,
                        });
                    }
                    if table_generation != held.generation {
                        ops.push(Op::FreeBuffer {
                            handle: curve_buffer_handle(id, held.generation),
                        });
                    }
                    self.curves.insert(
                        id,
                        CurveState {
                            owner: owner.to_string(),
                            owner_is_clip,
                            owner_id,
                            owner_generation: generation,
                            chain: held.chain.clone(),
                            send_track: held.send_track,
                            master: held.master,
                            port: curve.port.clone(),
                            table: curve.table.clone(),
                            at: curve.at,
                            step: curve.step,
                            generation: table_generation,
                            shown: !maps,
                        },
                    );
                }
            }
        }
    }

    /// Free the curves the multitrack no longer has, and give their ports back.
    fn reap_curves(&mut self, plan: &Plan, ops: &mut Vec<Op>) {
        let mut alive = BTreeSet::new();
        alive.extend(plan.master.curves.iter().map(|curve| curve.id.0));
        for track in &plan.tracks {
            alive.extend(track.curves.iter().map(|curve| curve.id.0));
            alive.extend(track.shown.iter().map(|curve| curve.id.0));
            for clip in &track.clips {
                alive.extend(clip.curves.iter().map(|curve| curve.id.0));
            }
        }
        let gone: Vec<u64> = self
            .curves
            .keys()
            .copied()
            .filter(|id| !alive.contains(id))
            .collect();
        for id in gone {
            let curve = self.curves.remove(&id).expect("just listed");
            // **A node that is gone has nothing to give back.** Freeing it took
            // its map with it, so an unmap naming it is a message about a node
            // the server no longer has -- and in a client it is a handle whose
            // table entry went with the free, which is a lookup that has no
            // answer. The curve's own node, buffer and bus still go: those are
            // this instance's and outlive whatever the port belonged to.
            for tail in &mut self.tails {
                tail.maps.retain(|(curve, handle, port)| {
                    let stays = *curve != id;
                    if !stays {
                        ops.push(Op::Unmap {
                            handle: handle.clone(),
                            port: port.clone(),
                        });
                    }
                    stays
                });
            }
            let owner_here = match (&curve.chain, curve.send_track) {
                (Some(holder), _) => self.chains.get(holder).is_some_and(|c| {
                    c.iter()
                        .any(|(id, _)| effect_handle(holder, *id) == curve.owner)
                }),
                (None, Some(track)) => self
                    .routes
                    .get(&track)
                    .is_some_and(|r| r.sends.contains_key(&curve.owner_id)),
                (None, None) if curve.master => self.multitrack,
                (None, None) if curve.owner == instrument_handle(curve.owner_id) => {
                    self.instruments.contains_key(&curve.owner_id)
                }
                (None, None) if curve.owner_is_clip => self.clips.contains_key(&curve.owner_id),
                (None, None) => self.tracks.contains_key(&curve.owner_id),
            };
            if owner_here && !curve.shown {
                ops.push(Op::Unmap {
                    handle: curve.owner,
                    port: curve.port,
                });
            }
            ops.push(Op::Free {
                handle: curve_handle(id),
                forget: Vec::new(),
            });
            ops.push(Op::FreeBuffer {
                handle: curve_buffer_handle(id, curve.generation),
            });
            ops.push(Op::FreeBus {
                handle: curve_bus_handle(id),
            });
        }
    }

    /// The handles of every curve node, which go with the curve group.
    fn curve_handles(&self) -> Vec<Handle> {
        self.curves.keys().map(|id| curve_handle(*id)).collect()
    }

    /// The group the notes of box `region` are made in, by its track.
    pub(crate) fn voices_of(&self, region: u64) -> Option<Handle> {
        let track = self.clips.get(&region)?.track;
        (self.voicing.contains(&track)).then(|| voices_handle(track))
    }

    /// A clip leaves the table, and its readers with it. `freeing` is false
    /// when its track's group is going, since freeing a group frees what is
    /// inside it: **the handles of everything the clip held are answered**, for
    /// the group's own free to forget. One left out would read as a node
    /// something else freed.
    fn free_clip(&mut self, id: u64, freeing: bool, ops: &mut Vec<Op>) -> Vec<Handle> {
        let prefixes = [format!("reader:{id}:"), format!("clipfeed:{id}:")];
        let mut inside: Vec<Handle> = self
            .readers
            .keys()
            .filter(|handle| prefixes.iter().any(|p| handle.starts_with(p.as_str())))
            .cloned()
            .collect();
        inside.extend(self.free_chain(&clip_handle(id), false, ops));
        for handle in &inside {
            self.readers.remove(handle);
        }
        self.clips.remove(&id);
        if freeing {
            ops.push(Op::Free {
                handle: clip_handle(id),
                forget: std::mem::take(&mut inside),
            });
        } else {
            inside.push(clip_handle(id));
        }
        // The bus is not the group's, so it is given back either way.
        if self.voices.remove(&id) {
            ops.push(Op::FreeBus {
                handle: voice_bus_handle(id),
            });
        }
        inside
    }

    /// **Track `id`, about to be made again at another width, rings out as it
    /// was** where it has effects and the multitrack plays: what plays into it
    /// is freed, and its graph, its effects and its ways out stay under other
    /// names until they are silent ([`Self::end_tail`]). Freed at once where
    /// there is nothing to ring.
    fn ring_out(&mut self, id: u64, ops: &mut Vec<Op>) {
        let mine: Vec<u64> = (self.clips.iter())
            .filter(|(_, held)| held.track == id)
            .map(|(region, _)| *region)
            .collect();
        let rings = |holder: &str| {
            let chain = self.chains.get(holder).into_iter().flatten();
            chain.into_iter().any(|(_, effect)| !effect.bypass)
        };
        let ringing: Vec<u64> = (mine.iter().copied())
            .filter(|region| rings(&clip_handle(*region)) && !self.voices.contains(region))
            .collect();
        if !self.fading || (ringing.is_empty() && !rings(&track_handle(id))) {
            return self.free_track(id, ops);
        }
        let Some(track) = self.tracks.remove(&id) else {
            return;
        };
        if self.tails.len() >= MOST_TAILS {
            let oldest = self.tails.remove(0);
            self.end(oldest, ops);
        }
        let free = |handle: Handle| Op::Free {
            handle,
            forget: Vec::new(),
        };
        for region in mine.iter().filter(|region| !ringing.contains(region)) {
            self.free_clip(*region, true, ops);
        }
        let inside = |handle: &str| {
            handle.starts_with(&format!("feed:{id}:"))
                || (ringing.iter()).any(|region| {
                    handle.starts_with(&format!("reader:{region}:"))
                        || handle.starts_with(&format!("clipfeed:{region}:"))
                })
        };
        self.readers.retain(|handle, _| {
            let stays = !inside(handle);
            if !stays {
                ops.push(free(handle.clone()));
            }
            stays
        });
        if let Some(held) = self.instruments.get_mut(&id)
            && held.strip.take().is_some()
        {
            ops.push(free(instrument_strip_handle(id)));
        }
        let mut route = self.routes.remove(&id).unwrap_or_default();
        if route.input.take().is_some() {
            ops.push(free(input_handle(id)));
        }

        let mut renamed: BTreeMap<Handle, Handle> = BTreeMap::new();
        let mut name = || {
            self.tails_named += 1;
            TAILS + self.tails_named
        };
        let to = name();
        let clips: Vec<(u64, u64)> = ringing.iter().map(|region| (*region, name())).collect();
        self.rang.extend(ringing.iter().copied());
        for of in [track_handle, taps_handle, meter_bus_handle, output_handle] {
            renamed.insert(of(id), of(to));
        }
        for n in 0..2 {
            renamed.insert(meter_handle(id, n), meter_handle(to, n));
        }
        for send in route.sends.keys() {
            renamed.insert(send_handle(id, *send), send_handle(to, *send));
        }
        let chain = self.renamed_chain(&track_handle(id), &track_handle(to), &mut renamed);
        let clips = (clips.into_iter())
            .filter_map(|(region, to_region)| {
                let (was, now) = (clip_handle(region), clip_handle(to_region));
                renamed.insert(was.clone(), now.clone());
                let chain = self.renamed_chain(&was, &now, &mut renamed);
                let mut clip = self.clips.remove(&region)?;
                clip.track = to;
                Some((to_region, clip, chain))
            })
            .collect();
        let driven = (self.curves.iter()).filter(|(_, curve)| !curve.shown);
        let mut maps: Vec<(u64, Handle, String)> = driven
            .filter_map(|(curve, state)| {
                let owner = renamed.get(&state.owner)?;
                Some((*curve, owner.clone(), state.port.clone()))
            })
            .collect();
        let pan = route
            .output_pan
            .map(|c| (c, output_handle(to), "pan".into()));
        maps.extend(pan);
        // no two beside each other are called the same
        let called = format!("{} ringing:{}", track.name, to - TAILS);
        ops.push(named(&track_handle(id), &called));
        ops.extend(
            renamed
                .into_iter()
                .map(|(from, to)| Op::Rename { from, to }),
        );
        self.tails.push(Tail {
            id: to,
            of: id,
            track,
            route,
            chain,
            clips,
            maps,
        });
    }

    /// `holder`'s chain out of the table with the effects that fade out of
    /// it, and what each name of it becomes under `to`, into `renamed`.
    fn renamed_chain(
        &mut self,
        holder: &str,
        to: &str,
        renamed: &mut BTreeMap<Handle, Handle>,
    ) -> Chain {
        let mut chain = self.chains.remove(holder).unwrap_or_default();
        let (mine, leaving) = std::mem::take(&mut self.leaving)
            .into_iter()
            .partition(|(h, ..)| h == holder);
        self.leaving = leaving;
        chain.extend((mine.into_iter()).map(|(_, id, state): (Handle, _, _)| (id, state)));
        renamed.insert(dry_bus_handle(holder, None), dry_bus_handle(to, None));
        for (id, _) in &chain {
            renamed.insert(effect_handle(holder, *id), effect_handle(to, *id));
            let dry = |of: &str| dry_bus_handle(of, Some(*id));
            renamed.insert(dry(holder), dry(to));
            let said = |of: &str| reduction_bus_handle(of, *id);
            renamed.insert(said(holder), said(to));
        }
        chain
    }

    /// `tail` back among the tracks, under its own id, to be freed as one.
    fn take_back(&mut self, tail: Tail) -> u64 {
        let id = tail.id;
        self.tracks.insert(id, tail.track);
        self.routes.insert(id, tail.route);
        if !tail.chain.is_empty() {
            self.chains.insert(track_handle(id), tail.chain);
        }
        for (region, clip, chain) in tail.clips {
            self.clips.insert(region, clip);
            self.chains.insert(clip_handle(region), chain);
        }
        id
    }

    fn end(&mut self, tail: Tail, ops: &mut Vec<Op>) {
        let id = self.take_back(tail);
        self.free_track(id, ops);
    }

    /// **What rings out**: each by its number, the bus its level is written
    /// to and how many channels.
    pub(crate) fn tails(&self) -> Vec<(u64, Handle, usize)> {
        let tails = self.tails.iter();
        tails
            .map(|tail| (tail.id, meter_bus_handle(tail.id), tail.track.channels))
            .collect()
    }

    /// **Tail `id` fades out**: each of its effects to what it is given, which
    /// is nothing. Empty once it was told.
    pub(crate) fn fade_tail(&mut self, id: u64) -> Vec<Op> {
        let Some(tail) = self.tails.iter_mut().find(|tail| tail.id == id) else {
            return Vec::new();
        };
        let track = (track_handle(id), &mut tail.chain);
        let clips = (tail.clips.iter_mut()).map(|(clip, _, chain)| (clip_handle(*clip), chain));
        let mut ops = Vec::new();
        for (holder, chain) in std::iter::once(track).chain(clips) {
            for (effect, state) in chain.iter_mut().filter(|(_, state)| !state.bypass) {
                state.bypass = true;
                ops.push(Op::Set {
                    handle: effect_handle(&holder, *effect),
                    ports: [(mixer::FX_ON.to_string(), Port::Number(0.0))].into(),
                });
            }
        }
        ops
    }

    /// **Tail `id` is over**: freed.
    pub(crate) fn end_tail(&mut self, id: u64) -> Vec<Op> {
        let mut ops = Vec::new();
        if let Some(at) = self.tails.iter().position(|tail| tail.id == id) {
            let tail = self.tails.remove(at);
            self.end(tail, &mut ops);
        }
        ops
    }

    /// Freeing the group frees everything inside it, so the clips and the
    /// meters only have to leave the table -- which is what the track id in them
    /// is for. The buses are not the group's, so they are given back.
    fn free_track(&mut self, id: u64, ops: &mut Vec<Op>) {
        let chain = self.free_chain(&track_handle(id), false, ops);
        let mine: Vec<u64> = self
            .clips
            .iter()
            .filter(|(_, held)| held.track == id)
            .map(|(region, _)| *region)
            .collect();
        let mut forget = vec![meter_handle(id, 0), meter_handle(id, 1)];
        forget.extend(chain);
        if let Some(route) = self.routes.remove(&id) {
            if route.input.is_some() {
                forget.push(input_handle(id));
            }
            // what carries it anywhere is not inside it
            let output = route.output.map(|_| output_handle(id));
            let sends = route.sends.keys().map(|send| send_handle(id, *send));
            ops.extend(output.into_iter().chain(sends).map(|handle| Op::Free {
                handle,
                forget: Vec::new(),
            }));
        }
        if let Some(held) = self.instruments.get_mut(&id)
            && held.strip.take().is_some()
        {
            forget.push(instrument_strip_handle(id));
        }
        let prefix = format!("feed:{id}:");
        let feeds: Vec<String> = self
            .readers
            .keys()
            .filter(|handle| handle.starts_with(&prefix))
            .cloned()
            .collect();
        for handle in feeds {
            self.readers.remove(&handle);
            forget.push(handle);
        }
        for region in mine {
            forget.extend(self.free_clip(region, false, ops));
        }
        self.tracks.remove(&id);
        ops.push(Op::Free {
            handle: track_handle(id),
            forget,
        });
        ops.push(Op::FreeBus {
            handle: meter_bus_handle(id),
        });
        ops.push(Op::FreeBus {
            handle: taps_handle(id),
        });
    }
}

/// **A source table as JSON** -- `{"<source id>": {"buffer", "channels"}}`,
/// the shape both clients send -- read into what the plan takes. An id that is
/// not a number, or a table that is not one, reads as nothing rather than as
/// an error: a source the plan does not know is simply not playing yet.
pub fn sources_table(
    sources: &str,
) -> std::collections::HashMap<clausters_document::SourceId, SourceInfo> {
    serde_json::from_str::<std::collections::HashMap<String, SourceInfo>>(sources)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|(id, info)| {
            id.parse::<u64>()
                .ok()
                .map(|id| (clausters_document::SourceId(id), info))
        })
        .collect()
}

/// [`Instance::reconcile`] against a multitrack and a source table given as JSON,
/// which is how the two client doors carry them.
///
/// The multitrack rather than the plan: the plan is a pure function of the multitrack and
/// crossing it out and back in would carry every curve's table twice for
/// nothing. [`clausters_document::multitrack::nodes::plan`] stays a door of its
/// own because it is worth reading on its own -- this is the pair of calls a
/// client actually makes, as one.
///
/// An unreadable multitrack answers an empty list: there is no multitrack to say what
/// should be sounding, and tearing down what is would be an edit nobody made.
pub fn reconcile_json(
    instance: &mut Instance,
    multitrack: &str,
    sample_rate: f64,
    sources: &str,
    gain: f32,
    transport: i32,
) -> String {
    let Ok(multitrack) =
        serde_json::from_str::<clausters_document::multitrack::Multitrack>(multitrack)
    else {
        return "[]".into();
    };
    let table = sources_table(sources);
    let plan = clausters_document::multitrack::nodes::plan(&multitrack, sample_rate, &table);
    let ops = instance.reconcile(&plan, gain, transport);
    serde_json::to_string(&ops).unwrap_or_else(|_| "[]".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    use clausters_document::multitrack::Window;
    use clausters_document::multitrack::nodes::plan;
    use clausters_document::multitrack::{Automation, Content, Multitrack, Region, Track};
    use clausters_document::points::Point;
    use clausters_document::{Lifetime, NodeId, Opaque, Second, SourceRef};
    use serde_json::json;

    /// The transport the multitrack under test plays on.
    const PLAYS_ON: i32 = 1;

    const RATE: f64 = 48_000.0;

    /// Two tracks; the first holds one box over a mono source.
    pub(super) fn multitrack() -> Multitrack {
        let mut multitrack = Multitrack::default();
        multitrack.tracks.push(track(1, 2, vec![region(3, 77)]));
        multitrack.tracks.push(track(10, 11, Vec::new()));
        multitrack
    }

    fn track(id: u64, lane: u64, regions: Vec<Region>) -> Track {
        let mut track = Track::new(NodeId(id), NodeId(lane));
        track.channels = 1;
        track.take_lanes[0].regions = regions;
        track
    }

    fn region(id: u64, source: u64) -> Region {
        Region::new(
            NodeId(id),
            Second(0.0),
            Second(4.0),
            Content::Window {
                window: Window {
                    source: SourceRef {
                        source: clausters_document::SourceId(source),
                        lifetime: Lifetime::Session,
                        generation: 0,
                        range: None,
                    },
                    start: 0.0,
                    duration: 4.0,
                },
                playrate: 1.0,
                args: Opaque::none(),
                looping: false,
            },
        )
    }

    /// **A curve is told only what moved**: an edit of anything else (a
    /// track's level) sends its node nothing, and its box moved sends where
    /// its table starts now. *(Every reconcile used to set every curve's
    /// `at` and `step`, one message per curve for each step of a fader
    /// dragged anywhere.)*
    #[test]
    fn a_curve_is_set_only_where_it_moved() {
        let mut multitrack = multitrack();
        multitrack.tracks[0].take_lanes[0].regions[0]
            .automation
            .push(gain_curve(4, 1.0));
        let mut instance = Instance::new();
        instance.reconcile(&planned(&multitrack), 0.5, PLAYS_ON);
        let curve_ops = |ops: &[Op]| -> Vec<Op> {
            ops.iter()
                .filter(|op| matches!(op, Op::Set { handle, .. } if handle == "curve:4"))
                .cloned()
                .collect()
        };
        multitrack.tracks[0].level = 0.5;
        let ops = instance.reconcile(&planned(&multitrack), 0.5, PLAYS_ON);
        assert!(curve_ops(&ops).is_empty(), "{ops:?}");
        assert!(!ops.is_empty(), "the level was sent");

        multitrack.tracks[0].take_lanes[0].regions[0].position = Second(1.0);
        let ops = instance.reconcile(&planned(&multitrack), 0.5, PLAYS_ON);
        let set = curve_ops(&ops);
        assert!(
            matches!(set.as_slice(), [Op::Set { ports, .. }]
                if ports.get("at") == Some(&Port::Number(RATE)) && !ports.contains_key("step")),
            "{set:?}"
        );
    }

    /// A gain curve, which is the only target the plan can hear.
    fn gain_curve(id: u64, top: f64) -> Automation<Second> {
        let mut curve = Automation::new(NodeId(id), Opaque(json!({ "port": "gain" })));
        curve.points = vec![
            Point {
                at: Second(0.0),
                value: 0.0,
                data: Opaque::none(),
            },
            Point {
                at: Second(4.0),
                value: top,
                data: Opaque::none(),
            },
        ];
        curve
    }

    fn sources() -> HashMap<clausters_document::SourceId, SourceInfo> {
        [
            (
                clausters_document::SourceId(77),
                SourceInfo {
                    buffer: 12,
                    channels: 1,
                    duration: None,
                },
            ),
            (
                clausters_document::SourceId(78),
                SourceInfo {
                    buffer: 13,
                    channels: 2,
                    duration: None,
                },
            ),
        ]
        .into_iter()
        .collect()
    }

    fn planned(multitrack: &Multitrack) -> Plan {
        plan(multitrack, RATE, &sources())
    }

    /// The ops of one kind, in order.
    fn of<'a>(ops: &'a [Op], name: &str) -> Vec<&'a Op> {
        ops.iter()
            .filter(|op| {
                serde_json::to_value(op)
                    .ok()
                    .and_then(|v| v["op"].as_str().map(|s| s == name))
                    .unwrap_or(false)
            })
            .collect()
    }

    /// The whole point, and the one thing every other test rests on: a multitrack
    /// that did not move needs nothing done to it.
    #[test]
    fn a_multitrack_that_did_not_move_is_left_alone() {
        let multitrack = multitrack();
        let mut instance = Instance::new();
        let first = instance.reconcile(&planned(&multitrack), 0.5, PLAYS_ON);
        assert!(!first.is_empty());
        let again = instance.reconcile(&planned(&multitrack), 0.5, PLAYS_ON);
        assert_eq!(again, Vec::new(), "a resend is heard by nobody");
    }

    thread_local! {
        /// How many times the multitrack's defs were made.
        pub(super) static DEFS_MADE: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }

    /// **The defs are made for the widths they are of**, and not again for an
    /// edit that leaves those as they were.
    #[test]
    fn an_edit_that_moves_no_width_makes_no_def() {
        let mut multitrack = multitrack();
        let mut instance = Instance::new();
        DEFS_MADE.set(0);
        instance.reconcile(&planned(&multitrack), 0.5, PLAYS_ON);
        multitrack.tracks[0].level = 0.5;
        instance.reconcile(&planned(&multitrack), 0.5, PLAYS_ON);
        assert_eq!(DEFS_MADE.get(), 1);
        let mut wider = planned(&multitrack);
        wider.widths.push((2, 1));
        instance.reconcile(&wider, 0.5, PLAYS_ON);
        assert_eq!(DEFS_MADE.get(), 2);
    }

    /// The defs go once, the barrier goes with them, and a second pass sends
    /// neither.
    #[test]
    fn the_defs_go_once_and_the_barrier_goes_with_them() {
        let multitrack = multitrack();
        let mut instance = Instance::new();
        let ops = instance.reconcile(&planned(&multitrack), 0.5, PLAYS_ON);
        assert!(!of(&ops, "def").is_empty());
        assert_eq!(of(&ops, "barrier").len(), 1);
        let last = ops
            .iter()
            .position(|op| matches!(op, Op::Barrier))
            .expect("a barrier");
        assert!(
            ops[..last].iter().all(|op| matches!(op, Op::Def { .. })),
            "the batch is closed before anything else is sent"
        );
        assert!(
            of(
                &instance.reconcile(&planned(&multitrack), 0.5, PLAYS_ON),
                "def"
            )
            .is_empty()
        );
    }

    /// **The hand does not write a port a curve drives** *(2026-09-11)*. A
    /// mapped control is taken back by a plain set, so a multitrack reconciling on
    /// every edit was enough to silence an automation: adding a box to a track
    /// sent that track's gain and the curve went on writing a bus nobody read.
    #[test]
    fn the_hand_does_not_write_a_port_a_curve_drives() {
        let mut multitrack = multitrack();
        multitrack.tracks[0].automation.push(gain_curve(4, 1.0));
        let mut instance = Instance::new();
        let ops = instance.reconcile(&planned(&multitrack), 0.5, PLAYS_ON);

        let track = of(&ops, "graph")
            .into_iter()
            .find(|op| matches!(op, Op::Graph { handle, .. } if handle == "track:1"))
            .expect("the track");
        let Op::Graph { ports, .. } = track else {
            unreachable!()
        };
        assert!(!ports.contains_key("gain"), "the curve owns it");
        assert!(ports.contains_key("mute"), "and only it");

        // And no later pass reaches for it either.
        let mut moved = multitrack.clone();
        moved.tracks[0].level = 0.25;
        for op in instance.reconcile(&planned(&moved), 0.5, PLAYS_ON) {
            if let Op::Set { handle, ports } = op {
                assert!(
                    handle != "track:1" || !ports.contains_key("gain"),
                    "the hand reached for a driven port"
                );
            }
        }
    }

    /// The same box, re-pointed at a source of another width: another clip
    /// def, so the one change a move cannot carry.
    fn rewidened(multitrack: &Multitrack) -> Multitrack {
        let mut multitrack = multitrack.clone();
        let held = &mut multitrack.tracks[0].take_lanes[0].regions[0];
        let automation = std::mem::take(&mut held.automation);
        *held = region(3, 78);
        held.automation = automation;
        multitrack
    }

    /// **A clip that changed track is moved there, not set and not made
    /// again.** A clip is a slot inside its track's group, so the node carries
    /// no track id a set could update: a box dragged onto a muted track stayed
    /// audible and one dragged off it stayed silent (2026-09-11). It used to be
    /// freed and made again, which took with it everything hanging off the
    /// node; the server moves a slot now.
    #[test]
    fn a_clip_that_changed_track_is_moved_there() {
        let multitrack = multitrack();
        let mut instance = Instance::new();
        instance.reconcile(&planned(&multitrack), 0.5, PLAYS_ON);

        let mut moved = multitrack.clone();
        let region = moved.tracks[0].take_lanes[0].regions.remove(0);
        moved.tracks[1].take_lanes[0].regions.push(region);
        let ops = instance.reconcile(&planned(&moved), 0.5, PLAYS_ON);

        assert!(
            ops.iter().any(|op| matches!(op, Op::Move { handle, target }
                                         if handle == "clip:3" && target == "track:10")),
            "moved onto the new track: {ops:?}"
        );
        assert!(
            !ops.iter().any(|op| matches!(op,
                Op::Free { handle, .. } | Op::Slot { handle, .. } | Op::Set { handle, .. }
                    if handle == "clip:3")),
            "neither freed, made again nor set: {ops:?}"
        );
        assert_eq!(
            instance.reconcile(&planned(&moved), 0.5, PLAYS_ON),
            Vec::new(),
            "and the table says where it is now"
        );
    }

    /// The plan with region 3 named a box of notes.
    fn voiced(multitrack: &Multitrack) -> Plan {
        clausters_document::multitrack::nodes::plan_voiced(
            multitrack,
            RATE,
            &HashMap::new(),
            &BTreeSet::from([NodeId(3)]),
            &mut Default::default(),
        )
    }

    /// **A box of notes is a clip over a bus of its own.** The voices' group
    /// goes before the tracks, once; the bus is asked for before the slot
    /// that names it, a port per channel; and nothing is a reader. A second
    /// reconcile of the same plan does nothing.
    #[test]
    fn a_box_of_notes_is_a_clip_over_its_own_bus() {
        let multitrack = multitrack();
        let mut instance = Instance::new();
        let ops = instance.reconcile(&voiced(&multitrack), 0.5, PLAYS_ON);

        assert!(
            ops.contains(&Op::Group {
                handle: VOICES.into(),
                place: Place::Before(TRACKS.into()),
            }),
            "the voices' group, before the tracks: {ops:?}"
        );
        let parallel = |handle: &str| {
            ops.iter()
                .any(|op| matches!(op, Op::Parallel { handle: of } if of == handle))
        };
        assert!(parallel(VOICES), "the instruments run side by side");
        assert!(ops.contains(&Op::Group {
            handle: "voices:1".into(),
            place: Place::In(VOICES.into()),
        }));
        let bus = ops
            .iter()
            .position(|op| {
                matches!(op, Op::AudioBus { handle, channels }
                    if handle == "voicebus:3" && *channels == mixer::VOICE_CHANNELS)
            })
            .expect("the box's bus");
        let slot = ops
            .iter()
            .position(|op| {
                matches!(op, Op::Slot { handle, target, slot, ports }
                if handle == "clip:3"
                    && target == "track:1"
                    && slot == mixer::VOICE_SLOT
                    && ports.get("in1") == Some(&Port::Bus {
                        bus: "voicebus:3".into(),
                        offset: 1,
                    }))
            })
            .expect("the clip, over the bus");
        assert!(bus < slot, "the bus before the slot that names it");
        assert!(
            !ops.iter()
                .any(|op| matches!(op, Op::Slot { slot, .. } if slot == "source")),
            "and no reader: {ops:?}"
        );
        assert_eq!(
            instance.reconcile(&voiced(&multitrack), 0.5, PLAYS_ON),
            Vec::new()
        );
    }

    /// **A box of notes moves with its bus and gives it back when it goes**:
    /// dragged to another track it is moved there, not made again, and a box
    /// that is gone -- or one whose notes are -- frees its clip and its bus.
    #[test]
    fn a_box_of_notes_keeps_its_bus_across_a_move_and_gives_it_back() {
        let multitrack = multitrack();
        let mut instance = Instance::new();
        instance.reconcile(&voiced(&multitrack), 0.5, PLAYS_ON);

        let mut moved = multitrack.clone();
        let region = moved.tracks[0].take_lanes[0].regions.remove(0);
        moved.tracks[1].take_lanes[0].regions.push(region);
        let ops = instance.reconcile(&voiced(&moved), 0.5, PLAYS_ON);
        assert!(
            ops.iter().any(|op| matches!(op, Op::Move { handle, target }
                                         if handle == "clip:3" && target == "track:10")),
            "moved onto the new track: {ops:?}"
        );
        assert!(
            !ops.iter()
                .any(|op| matches!(op, Op::AudioBus { .. } | Op::FreeBus { .. })),
            "with the bus it had: {ops:?}"
        );

        // Onto a track of another width it is made again, with its bus: the
        // slot it was in is not built of the same defs there.
        let mut wider = moved.clone();
        wider.tracks[0].channels = 2;
        let mut held = instance.clone();
        held.reconcile(&voiced(&wider), 0.5, PLAYS_ON);
        let region = wider.tracks[1].take_lanes[0].regions.remove(0);
        wider.tracks[0].take_lanes[0].regions.push(region);
        let ops = held.reconcile(&voiced(&wider), 0.5, PLAYS_ON);
        assert!(
            !ops.iter().any(|op| matches!(op, Op::Move { .. })),
            "{ops:?}"
        );
        let made = ops.iter().position(
            |op| matches!(op, Op::Slot { handle, target, .. } if handle == "clip:3" && target == "track:1"),
        );
        let freed = ops
            .iter()
            .position(|op| matches!(op, Op::Free { handle, .. } if handle == "clip:3"));
        assert!(freed.is_some() && freed < made, "{ops:?}");

        // No box plays notes any more.
        let ops = instance.reconcile(&planned(&moved), 0.5, PLAYS_ON);
        assert!(
            ops.contains(&Op::Free {
                handle: "clip:3".into(),
                forget: Vec::new(),
            }),
            "the clip goes: {ops:?}"
        );
        assert!(
            ops.contains(&Op::FreeBus {
                handle: "voicebus:3".into(),
            }),
            "and its bus is given back: {ops:?}"
        );
    }

    /// **A teardown gives the voices' buses back and forgets their group**,
    /// which went with the transport's.
    #[test]
    fn a_teardown_gives_back_a_box_s_bus() {
        let mut instance = Instance::new();
        instance.reconcile(&voiced(&multitrack()), 0.5, PLAYS_ON);
        let ops = instance.teardown();
        assert!(ops.contains(&Op::FreeBus {
            handle: "voicebus:3".into(),
        }));
        assert!(
            ops.iter().any(|op| matches!(op, Op::Free { handle, forget }
                if handle == TRANSPORT && forget.iter().any(|h| h == VOICES))),
            "{ops:?}"
        );
        assert!(!instance.is_sounding());
    }

    /// **A move does not depend on which track is reached first.** A box going
    /// to an earlier track is met on the new track before the old one lets go
    /// of it, and a box going to a later one is left by the old track first --
    /// neither of which may read as the box being gone.
    #[test]
    fn a_clip_moved_to_an_earlier_track_is_moved_too() {
        let mut multitrack = multitrack();
        let region = multitrack.tracks[0].take_lanes[0].regions.remove(0);
        multitrack.tracks[1].take_lanes[0].regions.push(region);
        let mut instance = Instance::new();
        instance.reconcile(&planned(&multitrack), 0.5, PLAYS_ON);

        let mut moved = multitrack.clone();
        let region = moved.tracks[1].take_lanes[0].regions.remove(0);
        moved.tracks[0].take_lanes[0].regions.push(region);
        let ops = instance.reconcile(&planned(&moved), 0.5, PLAYS_ON);

        assert!(
            ops.iter().any(|op| matches!(op, Op::Move { handle, target }
                                         if handle == "clip:3" && target == "track:1")),
            "{ops:?}"
        );
        assert!(
            !ops.iter()
                .any(|op| matches!(op, Op::Free { handle, .. } if handle == "clip:3")),
            "{ops:?}"
        );
    }

    /// **What hangs off a moved clip stays on it**: its readers are inside its
    /// group, and a curve's map is on its port, so neither is made again -- which
    /// is the whole reason for a move rather than a rebuild.
    #[test]
    fn a_moved_clip_keeps_its_readers_and_its_curve() {
        let mut multitrack = multitrack();
        multitrack.tracks[0].take_lanes[0].regions[0]
            .automation
            .push(gain_curve(5, 1.0));
        let mut instance = Instance::new();
        instance.reconcile(&planned(&multitrack), 0.5, PLAYS_ON);

        let mut moved = multitrack.clone();
        let region = moved.tracks[0].take_lanes[0].regions.remove(0);
        moved.tracks[1].take_lanes[0].regions.push(region);
        let ops = instance.reconcile(&planned(&moved), 0.5, PLAYS_ON);

        assert!(
            !ops.iter().any(|op| matches!(op,
                Op::Free { handle, .. } | Op::Slot { handle, .. }
                    if handle.starts_with("reader:3:") || handle == "curve:5")),
            "the readers and the curve node stay: {ops:?}"
        );
        assert!(
            !ops.iter()
                .any(|op| matches!(op, Op::Map { .. } | Op::Unmap { .. })),
            "the map is still on the port: {ops:?}"
        );
    }

    /// **A clip whose source changed width is made again**: a mono take is
    /// panned into its track and a stereo one balanced, so it is another clip
    /// def -- the one change neither a set nor a move expresses.
    #[test]
    fn a_clip_of_another_width_is_made_again() {
        let multitrack = multitrack();
        let mut instance = Instance::new();
        instance.reconcile(&planned(&multitrack), 0.5, PLAYS_ON);

        let ops = instance.reconcile(&planned(&rewidened(&multitrack)), 0.5, PLAYS_ON);

        let freed = ops
            .iter()
            .position(|op| matches!(op, Op::Free { handle, .. } if handle == "clip:3"))
            .expect("the old node goes");
        let made = ops
            .iter()
            .position(|op| {
                matches!(op, Op::Slot { handle, target, slot, .. }
                                    if handle == "clip:3" && target == "track:1"
                                    && *slot == mixer::clip_slot(2))
            })
            .expect("and it is made again as a stereo clip");
        assert!(freed < made, "freed before it is made again");
    }

    /// **A rebuilt clip's readers are made again with it** *(2026-09-11)*. They
    /// are slots inside the clip's group, so freeing it frees them -- and a
    /// table that still held them would `set` a node that is gone.
    #[test]
    fn a_rebuilt_clip_s_readers_go_with_it() {
        let multitrack = multitrack();
        let mut instance = Instance::new();
        instance.reconcile(&planned(&multitrack), 0.5, PLAYS_ON);

        let ops = instance.reconcile(&planned(&rewidened(&multitrack)), 0.5, PLAYS_ON);

        assert!(
            ops.iter()
                .any(|op| matches!(op, Op::Slot { handle, target, .. }
                                         if handle == "reader:3:0" && target == "clip:3")),
            "the reader is made again inside the new clip"
        );
        assert!(
            !ops.iter()
                .any(|op| matches!(op, Op::Set { handle, .. } if handle == "reader:3:0")),
            "and never set against the node that was freed"
        );
    }

    /// **A curve whose owner was rebuilt is mapped again** *(2026-09-11)*. The
    /// map belongs to the node and not to the curve: the port that was mapped
    /// went away with the old clip while the curve went on writing a bus nobody
    /// reads, and since the hand does not send that port either, the box came
    /// back at the def's own default and played flat out.
    #[test]
    fn a_curve_whose_owner_was_rebuilt_is_mapped_again() {
        let mut multitrack = multitrack();
        multitrack.tracks[0].take_lanes[0].regions[0]
            .automation
            .push(gain_curve(5, 1.0));
        let mut instance = Instance::new();
        instance.reconcile(&planned(&multitrack), 0.5, PLAYS_ON);

        let ops = instance.reconcile(&planned(&rewidened(&multitrack)), 0.5, PLAYS_ON);

        assert!(
            ops.iter()
                .any(|op| matches!(op, Op::Map { handle, port, bus }
                                         if handle == "clip:3" && port == "gain"
                                         && bus == "curvebus:5")),
            "the new node is mapped to the bus the curve still writes: {ops:?}"
        );
        // And the curve itself was not rebuilt: it is the same node and the
        // same bus, so nothing of it stopped.
        assert!(
            !ops.iter()
                .any(|op| matches!(op, Op::Free { handle, .. } if handle == "curve:5")),
            "the curve node stays"
        );
    }

    /// A curve whose points moved is a new table, and the old buffer is given
    /// back **after** the reader has been pointed at the new one.
    #[test]
    fn a_moved_curve_gets_a_new_table_and_the_old_one_back() {
        let mut multitrack = multitrack();
        multitrack.tracks[0].automation.push(gain_curve(4, 1.0));
        let mut instance = Instance::new();
        instance.reconcile(&planned(&multitrack), 0.5, PLAYS_ON);

        let mut drawn = multitrack.clone();
        drawn.tracks[0].automation[0] = gain_curve(4, 0.25);
        let ops = instance.reconcile(&planned(&drawn), 0.5, PLAYS_ON);

        let made = ops
            .iter()
            .position(|op| matches!(op, Op::Buffer { handle, .. } if handle == "curvebuf:4:1"))
            .expect("a new table");
        let set = ops
            .iter()
            .position(|op| {
                matches!(op, Op::Set { handle, ports }
                                    if handle == "curve:4" && ports.contains_key("buf"))
            })
            .expect("the reader follows it");
        let freed = ops
            .iter()
            .position(|op| matches!(op, Op::FreeBuffer { handle } if handle == "curvebuf:4:0"))
            .expect("and the old one goes back");
        assert!(made < set && set < freed, "{ops:?}");
    }

    /// **A hand on a parameter takes over from its curve and gives it back**,
    /// in the curve's own node: held at the hand's value at every turn, so
    /// the bus every view reads carries it, and let go where the curve is by
    /// then. The port stays mapped throughout. A parameter no curve drives
    /// has nothing to hold.
    #[test]
    fn a_hand_holds_a_parameter_over_its_curve_and_gives_it_back() {
        let mut multitrack = multitrack();
        multitrack.tracks[0].automation.push(gain_curve(4, 1.0));
        let mut instance = Instance::new();
        instance.reconcile(&planned(&multitrack), 0.5, PLAYS_ON);
        let held_at = |ops: &[Op], held: f64, value: Option<f64>| {
            matches!(ops, [Op::Set { handle, ports }]
                if handle == "curve:4"
                    && ports.get(mixer::CURVE_HELD) == Some(&Port::Number(held))
                    && value.is_none_or(|v| ports.get(mixer::CURVE_VALUE) == Some(&Port::from(v as f32))))
        };
        let turned = instance.hold(4, Some(0.25));
        assert!(held_at(&turned, 1.0, Some(0.25)), "{turned:?}");
        let again = instance.hold(4, Some(0.5));
        assert!(held_at(&again, 1.0, Some(0.5)), "{again:?}");
        let gone = instance.hold(4, None);
        assert!(held_at(&gone, 0.0, None), "{gone:?}");
        assert!(
            !gone
                .iter()
                .chain(&turned)
                .any(|op| matches!(op, Op::Unmap { .. } | Op::Map { .. })),
            "the port stays mapped"
        );
        assert!(instance.hold(4, None).is_empty(), "once");
        assert!(
            instance.hold(999, Some(0.5)).is_empty(),
            "no such curve sounding"
        );
        assert_eq!(
            instance.curve_buses(),
            vec![(4, "curvebus:4".to_string())],
            "what every view of it reads"
        );
    }

    /// A curve the multitrack no longer has gives its port back. **Unmapping is not
    /// optional**: a port left mapped to a bus nobody writes holds whatever was
    /// in it, so a deleted curve would go on driving the control it drove, at
    /// the last value it happened to say.
    #[test]
    fn a_deleted_curve_gives_its_port_back() {
        let mut multitrack = multitrack();
        multitrack.tracks[0].automation.push(gain_curve(4, 1.0));
        let mut instance = Instance::new();
        instance.reconcile(&planned(&multitrack), 0.5, PLAYS_ON);

        let mut gone = multitrack.clone();
        gone.tracks[0].automation.clear();
        let ops = instance.reconcile(&planned(&gone), 0.5, PLAYS_ON);
        assert!(ops.iter().any(|op| matches!(op, Op::Unmap { handle, port }
                                            if handle == "track:1" && port == "gain")));
        assert_eq!(of(&ops, "freeBus").len(), 1);
        assert_eq!(of(&ops, "freeBuffer").len(), 1);
        // The fader is the hand's again, and this is the pass that says so.
        assert!(ops.iter().any(|op| matches!(op, Op::Set { handle, ports }
                                            if handle == "track:1" && ports.contains_key("gain"))));
    }

    /// A track that went away takes its clips out of the table with it, and
    /// gives its meter buses back -- the group frees what is inside it, the
    /// buses are not the group's.
    #[test]
    fn a_track_that_went_away_takes_its_clips_and_gives_its_buses_back() {
        let multitrack = multitrack();
        let mut instance = Instance::new();
        instance.reconcile(&planned(&multitrack), 0.5, PLAYS_ON);

        let mut gone = multitrack.clone();
        gone.tracks.remove(0);
        let ops = instance.reconcile(&planned(&gone), 0.5, PLAYS_ON);
        assert!(
            ops.iter()
                .any(|op| matches!(op, Op::Free { handle, .. } if handle == "track:1"))
        );
        assert!(
            ops.iter()
                .any(|op| matches!(op, Op::FreeBus { handle } if handle == "meterbus:1"))
        );
        assert!(
            !ops.iter()
                .any(|op| matches!(op, Op::Free { handle, .. } if handle == "clip:3")),
            "the group freed it; a second free would name a node that is gone"
        );
        // And the client is told to drop them, so its table does not grow by
        // every box a session ever removed.
        let track = ops
            .iter()
            .find(|op| matches!(op, Op::Free { handle, .. } if handle == "track:1"))
            .expect("the track");
        let Op::Free { forget, .. } = track else {
            unreachable!()
        };
        assert!(forget.contains(&"clip:3".to_string()));
        assert!(forget.contains(&"reader:3:0".to_string()));
        assert!(forget.contains(&"meter:1:0".to_string()));

        // And the multitrack is whole afterwards: nothing of the vanished track is
        // still believed to be sounding.
        assert_eq!(
            instance.reconcile(&planned(&gone), 0.5, PLAYS_ON),
            Vec::new()
        );
    }

    /// **A track is the graph its own width names**, whatever the master's is:
    /// these are mono tracks in a stereo multitrack. It is made in the tracks'
    /// group, called by its name there, and given the buses it writes.
    #[test]
    fn a_track_is_the_graph_of_its_own_width() {
        let mut multitrack = multitrack();
        multitrack.tracks[0].name = Some("lead/one".into());
        assert_eq!(multitrack.channels, 2, "a stereo master");
        let mut instance = Instance::new();
        let ops = instance.reconcile(&planned(&multitrack), 0.5, PLAYS_ON);
        for (track, called) in [("track:1", "lead-one:1"), ("track:10", "track:10")] {
            let Some(Op::Graph {
                parent,
                graph,
                ports,
                name,
                ..
            }) = ops
                .iter()
                .find(|op| matches!(op, Op::Graph { handle, .. } if handle == track))
            else {
                panic!("no {track}")
            };
            assert_eq!(parent, TRACKS);
            assert_eq!(*graph, mixer::track_name(1), "{track} is a mono track");
            assert_eq!(name.as_deref(), Some(called));
            for tap in mixer::Tap::ALL {
                let bus = track.replace("track", "taps");
                let offset = tap.offset(1);
                assert_eq!(ports[tap.bus()], Port::Bus { bus, offset });
            }
        }
        multitrack.tracks[0].name = Some("lead".into());
        assert_eq!(
            instance.reconcile(&planned(&multitrack), 0.5, PLAYS_ON),
            [named("track:1", "lead:1")],
            "a name is told alone"
        );
    }

    /// **A box given effects as it plays fades them in**, since it was heard
    /// without them, in its track's take; one made while nothing plays, or
    /// made again with its track as what it was rings out, is whole.
    #[test]
    fn the_effects_of_a_box_fade_in_where_it_was_heard_without_them() {
        use clausters_document::multitrack::Effect;
        let mut with = multitrack();
        with.tracks[0].take_lanes[0].regions[0].effects = vec![Effect::new(1, "verb")];
        let mut without = with.clone();
        without.tracks[0].take_lanes[0].regions.clear();
        let fades = |ops: &[Op]| {
            let made = ops.iter().find_map(|op| match op {
                Op::Insert { def, ports, .. } if def == "verb" => Some(ports),
                _ => None,
            });
            made.expect("made").get(mixer::FX_FROM) == Some(&Port::Number(0.0))
        };
        for plays in [false, true] {
            let mut instance = Instance::new();
            instance.reconcile(&planned(&without), 1.0, 0);
            instance.set_fading(plays);
            assert_eq!(fades(&instance.reconcile(&planned(&with), 1.0, 0)), plays);

            let mut wider = with.clone();
            wider.tracks[0].channels = 2;
            let ops = instance.reconcile(&planned(&wider), 1.0, 0);
            assert!(!fades(&ops), "{ops:?}");
            assert_eq!(instance.tails().len(), usize::from(plays));
        }
    }

    /// **No node of a track writes a bus another track writes**, which is what
    /// lets them run side by side: what goes into a bus of the session, an
    /// output or a send, is a node of that bus's own group, and the group goes
    /// with the last of them.
    #[test]
    fn what_goes_into_a_bus_is_in_the_group_of_the_bus() {
        use clausters_document::multitrack::{Bus, Output, Send};
        let mut multitrack = multitrack();
        multitrack.buses = vec![Bus::new(NodeId(50), 2)];
        multitrack.tracks[0].sends = vec![Send::new(1, NodeId(50))];
        multitrack.tracks[1].output = Output::Bus(NodeId(50));
        let mut instance = Instance::new();
        let ops = instance.reconcile(&planned(&multitrack), 0.5, PLAYS_ON);
        let sum = sum_handle(50);
        assert!(ops.contains(&Op::Group {
            handle: sum.clone(),
            place: Place::In(TRACKS.into()),
        }));
        let shared = Port::Bus {
            bus: bus_handle(50),
            offset: 0,
        };
        let mut writers = Vec::new();
        for op in &ops {
            let (handle, target, ports) = match op {
                Op::Synth {
                    handle,
                    target,
                    ports,
                    ..
                }
                | Op::Insert {
                    handle,
                    target,
                    ports,
                    ..
                }
                | Op::Slot {
                    handle,
                    target,
                    ports,
                    ..
                } => (handle, target, ports),
                _ => continue,
            };
            if ports.get("out0") == Some(&shared) {
                assert_eq!(*target, sum, "{handle}");
                writers.push(handle.clone());
            }
        }
        assert_eq!(writers, [send_handle(1, 1), output_handle(10)]);
        multitrack.tracks[0].sends.clear();
        multitrack.tracks[1].output = Output::Master;
        let ops = instance.reconcile(&planned(&multitrack), 0.5, PLAYS_ON);
        let free = |handle: &str| {
            ops.iter()
                .position(|op| matches!(op, Op::Free { handle: freed, .. } if freed == handle))
        };
        assert!(free(&writers[0]).is_some() && free(&writers[0]) < free(&sum));
        assert!(free(&writers[1]).is_some() && free(&writers[1]) < free(&sum));
    }

    /// **A track of another width is made again**, with what is on it: it is
    /// another track graph, which a `set` cannot express -- and its clip is another clip def, onto a mix bus of another width.
    #[test]
    fn a_track_of_another_width_is_made_again_with_its_clips() {
        let multitrack = multitrack();
        let mut instance = Instance::new();
        instance.reconcile(&planned(&multitrack), 0.5, PLAYS_ON);

        let mut wider = multitrack.clone();
        wider.tracks[0].channels = 2;
        let ops = instance.reconcile(&planned(&wider), 0.5, PLAYS_ON);

        let freed = ops
            .iter()
            .position(|op| matches!(op, Op::Free { handle, .. } if handle == "track:1"))
            .expect("the mono track goes");
        let made = ops
            .iter()
            .position(|op| {
                matches!(op, Op::Graph { handle, graph, .. }
                         if handle == "track:1" && *graph == mixer::track_name(2))
            })
            .expect("and it is made again as a stereo track");
        assert!(freed < made, "freed before it is made again");
        let clip = ops
            .iter()
            .position(|op| {
                matches!(op, Op::Slot { handle, target, .. }
                         if handle == "clip:3" && target == "track:1")
            })
            .expect("its clip is made again on it");
        assert!(made < clip, "the track before what is on it");
        assert!(
            ops.iter()
                .any(|op| matches!(op, Op::Bus { handle, channels }
                                         if handle == "meterbus:1" && *channels == 4)),
            "and its meters have two channels each now"
        );
        assert!(
            !ops.iter()
                .any(|op| matches!(op, Op::Free { handle, .. } if handle == "track:10")),
            "the track beside it is left alone"
        );
        // Settled: the same plan again asks for nothing.
        assert_eq!(
            instance.reconcile(&planned(&wider), 0.5, PLAYS_ON),
            Vec::new()
        );
    }

    /// **A master made wider is the master made again, and no track is**: what
    /// is freed and made is the master's graph with its meters, and what
    /// carries each track into it. What drives it is mapped on the new one,
    /// and the same plan again moves nothing.
    #[test]
    fn a_master_of_another_width_touches_no_track() {
        let mut multitrack = multitrack();
        multitrack.master.automation.push(gain_curve(6, 1.0));
        multitrack.tracks[0]
            .automation
            .push(Automation::new(NodeId(7), Opaque(json!({"port": "pan"}))));
        multitrack.tracks[0].automation[0].points = gain_curve(7, 1.0).points;
        let mut instance = Instance::new();
        instance.reconcile(&planned(&multitrack), 0.5, PLAYS_ON);
        multitrack.channels = 6;
        let plan = planned(&multitrack);
        let ops = instance.reconcile(&plan, 0.5, PLAYS_ON);
        let of_a_track = |handle: &str| {
            let kinds = ["track:", "clip:", "reader:", "curve", "taps:", "feed:"];
            kinds.iter().any(|kind| handle.starts_with(kind))
                || [TRACKS, TRANSPORT].contains(&handle)
        };
        for op in &ops {
            let said = serde_json::to_value(op).expect("JSON");
            if ["map", "def", "barrier"].contains(&said["op"].as_str().unwrap()) {
                continue;
            }
            let handle = said["handle"].as_str().unwrap();
            assert!(!of_a_track(handle), "{said}");
        }
        let at = |found: &dyn Fn(&Op) -> bool| ops.iter().position(found);
        let freed = at(&|op| matches!(op, Op::Free { handle, .. } if handle == MULTITRACK));
        let made =
            at(&|op| matches!(op, Op::Graph { graph, .. } if *graph == mixer::multitrack_name(6)));
        assert!(freed.is_some() && freed < made, "freed first");
        for track in [1, 10] {
            let way = at(&|op| {
                matches!(op, Op::Insert { handle, target, def, .. }
                    if *handle == output_handle(track) && target == MULTITRACK
                    && *def == mixer::way_out(1, 6))
            });
            assert!(way > made, "track {track} goes into it");
        }
        for (owner, port) in [(MULTITRACK, "gain"), ("out:1", "pan")] {
            assert!(
                ops.iter()
                    .any(|op| matches!(op, Op::Map { handle, port: on, .. }
                    if handle == owner && on == port)),
                "{owner}'s {port} is driven again"
            );
        }
        assert!(instance.reconcile(&plan, 0.5, PLAYS_ON).is_empty());
    }

    /// **A master wider than its outputs is folded down to them** *(2026-12-11)*:
    /// its way out writes a bus of its own and a route by the standard
    /// table, after the multitrack in the transport's group, writes the
    /// outputs; outputs as wide as the master put its channels back on the
    /// outputs of their numbers, and a teardown takes the fold with it.
    #[test]
    fn a_master_wider_than_its_outputs_is_folded_down_to_them() {
        let mut multitrack = multitrack();
        multitrack.channels = 6;
        let plan = planned(&multitrack);
        let mut instance = Instance::new();
        instance.set_outputs(Some(2));
        let ops = instance.reconcile(&plan, 0.5, PLAYS_ON);
        let route = mixer::route_name(6, 2);
        assert!(
            ops.iter()
                .any(|op| matches!(op, Op::Def { spec, .. } if spec["name"] == route)),
            "the route's def sent"
        );
        assert!(ops.iter().any(
            |op| matches!(op, Op::AudioBus { handle, channels } if handle == FOLD_BUS && *channels == 6)
        ));
        let graph = ops
            .iter()
            .position(|op| matches!(op, Op::Graph { handle, .. } if handle == MULTITRACK))
            .expect("the multitrack");
        let Some(Op::Set { ports, .. }) = ops
            .iter()
            .find(|op| matches!(op, Op::Set { handle, ports } if handle == MULTITRACK && ports.contains_key("dest5")))
        else {
            panic!("the master's way out moved: {ops:?}")
        };
        assert_eq!(
            ports["dest5"],
            Port::Bus {
                bus: FOLD_BUS.into(),
                offset: 5
            }
        );
        let fold = ops
            .iter()
            .position(|op| {
                matches!(op, Op::Synth { handle, def, target, .. }
                                      if handle == FOLD && *def == route && target == TRANSPORT)
            })
            .expect("the fold");
        assert!(
            graph < fold,
            "after the multitrack, at the tail of its group"
        );
        let Op::Synth { ports, .. } = &ops[fold] else {
            unreachable!()
        };
        assert_eq!(ports["out1"], Port::Number(1.0));
        assert!(!ports.contains_key("out2"), "two outputs");
        assert!(
            instance.reconcile(&plan, 0.5, PLAYS_ON).is_empty(),
            "settled"
        );

        // outputs as wide as the master: no fold, its channels where they were
        instance.set_outputs(Some(6));
        let ops = instance.reconcile(&plan, 0.5, PLAYS_ON);
        assert!(
            ops.iter()
                .any(|op| matches!(op, Op::Free { handle, .. } if handle == FOLD))
        );
        assert!(ops.iter().any(|op| matches!(op, Op::Set { handle, ports }
                if handle == MULTITRACK && ports.get("dest5") == Some(&Port::Number(5.0)))));
        // and a render, which states none, never folds
        let mut rendered = Instance::new();
        assert!(
            !rendered
                .reconcile(&plan, 0.5, PLAYS_ON)
                .iter()
                .any(|op| matches!(op, Op::Synth { handle, .. } if handle == FOLD))
        );
        instance.set_outputs(Some(2));
        instance.reconcile(&plan, 0.5, PLAYS_ON);
        let torn = instance.teardown();
        assert!(
            torn.iter()
                .any(|op| matches!(op, Op::Free { handle, forget }
                if handle == TRANSPORT && forget.iter().any(|f| f == FOLD)))
        );
        assert!(
            torn.iter()
                .any(|op| matches!(op, Op::FreeBus { handle } if handle == FOLD_BUS))
        );
    }

    /// **A strip metered before its fader** has its two meters in that
    /// tap's slot, over the same run, and a change of tap takes them out
    /// and makes them again there, the run untouched.
    #[test]
    fn a_meter_moves_to_the_tap_its_strip_reads() {
        let multitrack = multitrack();
        let mut instance = Instance::new();
        let mut plan = planned(&multitrack);
        instance.reconcile(&plan, 0.5, PLAYS_ON);
        plan.tracks[0].meters = mixer::meter_slot(mixer::Tap::PreFader);
        let ops = instance.reconcile(&plan, 0.5, PLAYS_ON);
        let freed: Vec<&Op> = ops
            .iter()
            .filter(|op| matches!(op, Op::Free { handle, .. } if handle.starts_with("meter:1:")))
            .collect();
        assert_eq!(freed.len(), 2, "both meters taken out");
        let made: Vec<&Op> = ops
            .iter()
            .filter(|op| matches!(op, Op::Slot { slot, .. } if slot == "meters.mix"))
            .collect();
        assert_eq!(made.len(), 2, "and made again before the fader");
        let Op::Slot { ports, target, .. } = made[0] else {
            unreachable!()
        };
        assert_eq!(target, "track:1");
        assert_eq!(
            ports.get("meter.mix/out0"),
            Some(&Port::Bus {
                bus: "meterbus:1".into(),
                offset: 0
            })
        );
        assert!(
            !ops.iter().any(|op| matches!(op, Op::Bus { .. })),
            "the run is the one it had"
        );
        assert!(
            instance.reconcile(&plan, 0.5, PLAYS_ON).is_empty(),
            "and nothing moves again"
        );
    }

    /// The meters are two slots over one run of `2 * channels`, and the run is
    /// what a host reads.
    #[test]
    fn a_track_is_metered_twice_over_one_run() {
        let multitrack = multitrack();
        let mut instance = Instance::new();
        let ops = instance.reconcile(&planned(&multitrack), 0.5, PLAYS_ON);
        assert!(
            ops.iter()
                .any(|op| matches!(op, Op::Bus { handle, channels }
                                   if handle == "meterbus:1" && *channels == 2))
        );
        let meters: Vec<&Op> = of(&ops, "slot")
            .into_iter()
            .filter(|op| {
                matches!(op, Op::Slot { slot, target, .. }
                                  if slot == "meters" && target != MULTITRACK)
            })
            .collect();
        assert_eq!(meters.len(), 4, "two per track, two tracks");
        assert_eq!(
            instance.master_meter(),
            Some((format!("meterbus:{MASTER_METER}"), 2)),
            "and the master's"
        );
        assert_eq!(
            instance.meters(),
            vec![
                (1, "meterbus:1".to_string(), 1),
                (10, "meterbus:10".to_string(), 1),
            ]
        );
        // **and the master's loudness**, its readings on one bus
        assert!(ops.iter().any(|op| matches!(op, Op::Slot { slot, .. }
                                            if slot == mixer::LOUDNESS_SLOT)));
        assert_eq!(instance.loudness_bus(), Some(LOUDNESS_BUS.to_string()));
    }

    /// Everything made is given back, and an instance torn down believes
    /// nothing is sounding.
    #[test]
    fn a_teardown_gives_back_what_it_made() {
        let mut multitrack = multitrack();
        multitrack.tracks[0].automation.push(gain_curve(4, 1.0));
        let mut instance = Instance::new();
        instance.reconcile(&planned(&multitrack), 0.5, PLAYS_ON);

        let ops = instance.teardown();
        assert!(
            ops.iter()
                .any(|op| matches!(op, Op::Free { handle, .. } if handle == TRANSPORT))
        );
        assert!(
            ops.iter()
                .any(|op| matches!(op, Op::Free { handle, .. } if handle == CURVES))
        );
        assert_eq!(
            of(&ops, "freeBus").len(),
            7,
            "two tracks' meters and their own buses into the master, the \
             master's meter, its loudness and one curve"
        );
        assert!(!instance.is_sounding());
        // The defs stay known: they are on the server whatever this holds, and
        // sending them again would be sending what is already there.
        assert!(
            instance
                .reconcile(&planned(&multitrack), 0.5, PLAYS_ON)
                .iter()
                .all(|op| !matches!(op, Op::Def { .. }))
        );
    }

    /// An op is one JSON object with `op` naming it, which is what both doors
    /// carry and what a client matches on.
    #[test]
    fn an_op_is_named_by_what_it_is() {
        let map = serde_json::to_value(Op::Map {
            handle: "clip:3".into(),
            port: "gain".into(),
            bus: "curvebus:5".into(),
        })
        .expect("JSON");
        assert_eq!(
            map,
            json!({ "op": "map", "handle": "clip:3", "port": "gain", "bus": "curvebus:5" })
        );

        let slot = serde_json::to_value(Op::Slot {
            handle: "meter:1:0".into(),
            target: "track:1".into(),
            slot: "meters".into(),
            ports: [
                (
                    "meter/out1".to_string(),
                    Port::Bus {
                        bus: "meterbus:1".into(),
                        offset: 1,
                    },
                ),
                ("meter/hold".to_string(), Port::Number(0.0)),
            ]
            .into_iter()
            .collect(),
        })
        .expect("JSON");
        assert_eq!(
            slot["ports"]["meter/out1"],
            json!({ "bus": "meterbus:1", "offset": 1 })
        );
        assert_eq!(slot["ports"]["meter/hold"], json!(0.0));
    }

    /// **A box that went takes its envelope's map with it** *(found 2026-09-12
    /// by the user, deleting a box in `edit_multitrack`)*. The curve's own
    /// node, buffer and bus still go back -- those are the instance's and
    /// outlive whatever port they drove -- but the unmap named a node that had
    /// just been freed, which is a handle whose table entry went with it.
    #[test]
    fn a_curve_whose_owner_is_gone_is_not_unmapped() {
        let mut multitrack = multitrack();
        multitrack.tracks[0].take_lanes[0].regions[0]
            .automation
            .push(gain_curve(5, 1.0));
        let mut instance = Instance::new();
        instance.reconcile(&planned(&multitrack), 0.5, PLAYS_ON);

        let mut gone = multitrack.clone();
        gone.tracks[0].take_lanes[0].regions.clear();
        let ops = instance.reconcile(&planned(&gone), 0.5, PLAYS_ON);
        assert!(
            ops.iter()
                .any(|op| matches!(op, Op::Free { handle, .. } if handle == "clip:3")),
            "the box goes"
        );
        assert!(
            !ops.iter().any(|op| matches!(op, Op::Unmap { .. })),
            "and nothing names it afterwards: {ops:?}"
        );
        // What the curve itself holds is still given back.
        assert!(
            ops.iter()
                .any(|op| matches!(op, Op::Free { handle, .. } if handle == "curve:5"))
        );
        assert!(
            ops.iter()
                .any(|op| matches!(op, Op::FreeBus { handle } if handle == "curvebus:5"))
        );

        // And a track that goes is the same case.
        let mut multitrack = super::tests::multitrack();
        multitrack.tracks[0].automation.push(gain_curve(4, 1.0));
        let mut instance = Instance::new();
        instance.reconcile(&planned(&multitrack), 0.5, PLAYS_ON);
        let mut gone = multitrack.clone();
        gone.tracks.remove(0);
        let ops = instance.reconcile(&planned(&gone), 0.5, PLAYS_ON);
        assert!(
            !ops.iter().any(|op| matches!(op, Op::Unmap { .. })),
            "{ops:?}"
        );
    }
}

#[cfg(test)]
mod chain_tests {
    use super::*;
    use clausters_document::multitrack::nodes::{LeftOut, Unfit};
    use std::collections::HashMap;

    use clausters_document::multitrack::nodes::{EffectDef, plan};
    use clausters_document::multitrack::{Automation, Effect, Multitrack, Track};
    use clausters_document::points::Point;
    use clausters_document::{NodeId, Opaque, Second};
    use serde_json::json;

    fn defs() -> HashMap<String, EffectDef> {
        let stereo = EffectDef {
            inputs: 2,
            outputs: 2,
            controls: vec!["in".into(), "out".into(), "room".into()],
            defaults: [("in", 0.0), ("out", 0.0), ("room", 0.25)]
                .map(|(name, value)| (name.to_string(), value))
                .into(),
            ..Default::default()
        };
        let mono = EffectDef {
            inputs: 1,
            outputs: 1,
            controls: vec!["in".into(), "out".into(), "freq".into()],
            ..Default::default()
        };
        HashMap::from([
            ("verb".into(), stereo.clone()),
            ("eq".into(), stereo),
            ("hp".into(), mono),
        ])
    }

    fn planned(multitrack: &Multitrack) -> Plan {
        let mut plan = plan(multitrack, 48_000.0, &HashMap::new());
        plan.fit_effects(&defs());
        plan
    }

    /// The effects inserted, each by its handle and its def; what carries a
    /// track into the master is not one.
    fn inserts(ops: &[Op]) -> Vec<(String, String)> {
        ops.iter()
            .filter_map(|op| match op {
                Op::Insert { handle, def, .. } if !handle.starts_with("out:") => {
                    Some((handle.clone(), def.clone()))
                }
                _ => None,
            })
            .collect()
    }

    /// **An effect taken out while it plays fades out**, its slot and its bus
    /// there until it is let go of; one that comes back before that is made
    /// again, and one bypassed has nothing to fade.
    #[test]
    fn an_effect_taken_out_of_what_plays_fades_out_and_is_then_freed() {
        let two = || vec![Effect::new(1, "verb"), Effect::new(2, "eq")];
        let mut instance = Instance::new();
        instance.reconcile(&planned(&with_chain(two())), 1.0, 0);
        instance.set_fading(true);
        let goes =
            |ops: &[Op], handle: &str| ops.iter().any(|op| op.frees() == Some(&handle.to_string()));

        let ops = instance.reconcile(&planned(&with_chain(vec![])), 1.0, 0);
        for id in [1, 2] {
            let handle = effect_handle(&track_handle(1), id);
            assert!(!goes(&ops, &handle), "{ops:?}");
            assert!(ops.contains(&Op::Set {
                handle,
                ports: [(mixer::FX_ON.to_string(), Port::Number(0.0))].into(),
            }));
        }
        assert!(instance.leaves() && instance.chain_handles(&track_handle(1)).is_empty());

        // the second comes back, and the first goes on fading
        let ops = instance.reconcile(&planned(&with_chain(vec![Effect::new(2, "eq")])), 1.0, 0);
        assert!(goes(&ops, &effect_handle(&track_handle(1), 2)));
        assert_eq!(inserts(&ops).len(), 1);
        let ops = instance.let_go();
        assert!(goes(&ops, &effect_handle(&track_handle(1), 1)));
        let shared = |ops: &[Op]| {
            let dry = dry_bus_handle(&track_handle(1), None);
            ops.iter()
                .filter(|op| matches!(op, Op::FreeBus { handle } if *handle == dry))
                .count()
        };
        assert_eq!(shared(&ops), 0, "the one that came back is on it");
        assert!(!instance.leaves());

        let mut off = Effect::new(2, "eq");
        off.bypass = true;
        instance.reconcile(&planned(&with_chain(vec![off])), 1.0, 0);
        let ops = instance.reconcile(&planned(&with_chain(vec![])), 1.0, 0);
        assert!(goes(&ops, &effect_handle(&track_handle(1), 2)));
        assert_eq!(shared(&ops), 1, "{ops:?}");
    }

    fn with_chain(chain: Vec<Effect>) -> Multitrack {
        let mut multitrack = Multitrack::default();
        let mut track = Track::new(NodeId(1), NodeId(2));
        track.effects = chain;
        multitrack.tracks.push(track);
        multitrack
    }

    /// **A hosted plugin that is a track's instrument is one node of it**, in
    /// the voices' group, onto a bus the track reads: a value is a set, the
    /// track made again keeps it, and with the instrument gone go the node,
    /// the strip and the bus.
    #[test]
    fn a_plugin_instrument_is_one_node_its_track_reads() {
        use clausters_document::multitrack::effects::INSTRUMENT;
        let mut multitrack = with_chain(Vec::new());
        let mut keys = Effect::new(INSTRUMENT, "keys");
        keys.plugin = serde_json::from_value(json!({"format": "clap", "path": "/keys.clap",
            "id": "keys", "inputs": [], "outputs": [{"id": 0, "channels": 1}]}))
        .ok();
        keys.values.insert("param:6".into(), 0.5);
        multitrack.tracks[0].instrument = Some(keys);
        let defs = |outputs: usize| {
            let def = EffectDef {
                outputs,
                ..EffectDef::default()
            };
            HashMap::from([("keys".to_string(), def)])
        };
        let planned = |multitrack: &Multitrack| {
            let mut plan = plan(multitrack, 48_000.0, &HashMap::new());
            assert!(plan.fit_effects(&defs(1)).is_empty());
            plan
        };
        let node = instrument_handle(1);
        let mut instance = Instance::new();
        let ops = instance.reconcile(&planned(&multitrack), 1.0, 1);
        let at = |wanted: &dyn Fn(&Op) -> bool| ops.iter().position(wanted);
        let group = at(&|op| matches!(op, Op::Group { handle, .. } if handle == VOICES));
        let made = at(&|op| {
            matches!(op, Op::Synth { handle, target, ports, .. }
                if *handle == node && target == VOICES && ports["param:6"] == Port::Number(0.5))
        });
        assert!(
            group.is_some() && group < made,
            "in the voices' group: {ops:?}"
        );
        assert!(inserts(&ops).contains(&(
            instrument_strip_handle(1),
            mixer::routing_def(1, multitrack.tracks[0].channels.max(1))
        )));
        let owner = ChainOwner::Track(NodeId(1));
        assert!(
            instance
                .effect_handles()
                .contains(&(owner, INSTRUMENT, node.clone()))
        );

        let held = multitrack.tracks[0].instrument.as_mut().unwrap();
        held.values.insert("param:6".into(), 0.8);
        let ops = instance.reconcile(&planned(&multitrack), 1.0, 1);
        assert_eq!(ops.len(), 1, "a set alone: {ops:?}");
        assert!(matches!(&ops[0], Op::Set { handle, .. } if *handle == node));

        // a curve over a control drives the node's, and leaves it to the hand
        // when it goes
        let mut driven = multitrack.clone();
        let target = json!({"owner": "fx/0", "port": "param:6"});
        let mut curve = Automation::new(NodeId(70), Opaque(target));
        curve.points = vec![Point {
            at: Second(0.0),
            value: 0.9,
            data: Opaque::none(),
        }];
        driven.tracks[0].automation.push(curve);
        let ops = instance.reconcile(&planned(&driven), 1.0, 1);
        assert!(
            ops.iter()
                .any(|op| matches!(op, Op::Map { handle, port, .. }
                    if *handle == node && port == "param:6"))
        );
        assert!(
            !ops.iter()
                .any(|op| matches!(op, Op::Set { handle, .. } if *handle == node))
        );
        let ops = instance.reconcile(&planned(&multitrack), 1.0, 1);
        assert!(
            ops.iter()
                .any(|op| matches!(op, Op::Unmap { handle, .. } if *handle == node))
        );
        assert!(ops.iter().any(|op| matches!(op, Op::Set { handle, ports }
            if *handle == node && ports["param:6"] == Port::from(0.8f32))));

        // a track of another width is made again, and its instrument is not
        multitrack.tracks[0].channels = 1;
        let ops = instance.reconcile(&planned(&multitrack), 1.0, 1);
        assert!(
            !ops.iter()
                .any(|op| matches!(op, Op::Synth { handle, .. } if *handle == node))
        );
        assert!(
            inserts(&ops)
                .iter()
                .any(|(h, _)| *h == instrument_strip_handle(1))
        );

        // one whose def is not known, or that writes nothing, is left out
        let mut silent = plan(&multitrack, 48_000.0, &HashMap::new());
        assert_eq!(
            silent.fit_effects(&defs(0)),
            [LeftOut {
                holder: ChainOwner::Track(NodeId(1)),
                effect: INSTRUMENT,
                why: Unfit::NoOutput,
            }]
        );
        let ops = instance.reconcile(&silent, 1.0, 1);
        assert!(
            ops.iter()
                .any(|op| matches!(op, Op::Free { handle, .. } if *handle == node))
        );
        assert!(ops.iter().any(|op| matches!(op, Op::FreeBus { handle }
            if *handle == instrument_bus_handle(1))));
    }

    /// **An effect that says its gain reduction is given buses to say it on**,
    /// one per channel, beside what it is given; they go with it, and one that
    /// says none has none.
    #[test]
    fn an_effect_says_its_reduction_on_buses_of_its_own() {
        let mut multitrack = with_chain(vec![Effect::new(1, "comp"), Effect::new(2, "eq")]);
        let mut defs = defs();
        let comp = EffectDef {
            reduction: 2,
            ..defs["eq"].clone()
        };
        defs.insert("comp".into(), comp);
        let planned = |multitrack: &Multitrack| {
            let mut plan = plan(multitrack, 48_000.0, &HashMap::new());
            plan.fit_effects(&defs);
            plan
        };
        let mut instance = Instance::new();
        let ops = instance.reconcile(&planned(&multitrack), 1.0, 1);
        let bus = reduction_bus_handle("track:1", 1);
        assert!(
            ops.iter()
                .any(|op| matches!(op, Op::Bus { handle, channels: 2, .. }
            if *handle == bus))
        );
        assert!(
            ops.iter()
                .any(|op| matches!(op, Op::Insert { def, ports, .. }
            if def == "comp" && ports[REDUCTION] == (Port::Bus { bus: bus.clone(), offset: 0 })))
        );
        let owner = ChainOwner::Track(NodeId(1));
        let said: HashMap<u64, _> = instance
            .effect_readings()
            .into_iter()
            .filter(|(of, _)| *of == owner)
            .map(|(_, (id, _, reduction))| (id, reduction))
            .collect();
        assert_eq!(said[&1], Some((bus.clone(), 2)));
        assert_eq!(said[&2], None);

        multitrack.tracks[0].effects.remove(0);
        let ops = instance.reconcile(&planned(&multitrack), 1.0, 1);
        assert!(
            ops.iter()
                .any(|op| matches!(op, Op::FreeBus { handle } if *handle == bus))
        );
    }

    /// **A control goes back to what its def leaves it at** when the value a
    /// hand gave it is taken away, by an undo or a snapshot, and when the
    /// curve that drove it goes: the node keeps the last value it was told. An
    /// effect inserted is told nothing its def says already.
    #[test]
    fn a_control_nothing_sets_any_more_is_told_its_def_s_value() {
        let bare = with_chain(vec![Effect::new(1, "verb")]);
        let mut instance = Instance::new();
        let ops = instance.reconcile(&planned(&bare), 1.0, 1);
        assert!(
            ops.iter()
                .all(|op| !matches!(op, Op::Insert { handle, ports, .. }
                if handle == "fx:track:1:1" && ports.contains_key("room"))),
            "{ops:?}"
        );
        let told = |ops: &[Op]| {
            ops.iter().find_map(|op| match op {
                Op::Set { handle, ports } if handle == "fx:track:1:1" => Some(ports.clone()),
                _ => None,
            })
        };
        let only = |value: f64| Some(Ports::from([("room".to_string(), Port::Number(value))]));

        let mut set = bare.clone();
        let values = &mut set.tracks[0].effects[0].values;
        values.insert("room".into(), 0.75);
        let ops = instance.reconcile(&planned(&set), 1.0, 1);
        assert_eq!(told(&ops), only(0.75));
        let ops = instance.reconcile(&planned(&bare), 1.0, 1);
        assert_eq!(told(&ops), only(0.25), "undone: {ops:?}");

        let mut driven = bare.clone();
        let mut curve =
            Automation::new(NodeId(7), Opaque(json!({"owner": "fx/1", "port": "room"})));
        curve.points = vec![Point {
            at: Second(0.0),
            value: 0.9,
            data: Opaque::none(),
        }];
        driven.tracks[0].automation.push(curve);
        let ops = instance.reconcile(&planned(&driven), 1.0, 1);
        assert_eq!(told(&ops), None, "the curve's: {ops:?}");
        let ops = instance.reconcile(&planned(&bare), 1.0, 1);
        assert_eq!(told(&ops), only(0.25), "the curve gone: {ops:?}");
    }

    /// **A chain is inserted last effect first**, so a slot added at the head
    /// of its graph leaves them in the chain's order; a value is a set, a
    /// bypass a fade, a new order a move, and one effect more or less that one
    /// alone. They share one bus for what they are given.
    #[test]
    fn a_chain_is_inserted_in_its_order_and_told_what_moves() {
        let mut verb = Effect::new(1, "verb");
        verb.values.insert("room".into(), 0.5);
        let mut multitrack = with_chain(vec![Effect::new(2, "eq"), verb]);
        let mut instance = Instance::new();
        let ops = instance.reconcile(&planned(&multitrack), 1.0, 1);
        assert_eq!(
            inserts(&ops),
            vec![
                ("fx:track:1:1".into(), "verb".into()),
                ("fx:track:1:2".into(), "eq".into())
            ]
        );
        let Some(Op::Insert { ports, .. }) = ops
            .iter()
            .find(|op| matches!(op, Op::Insert { def, .. } if def == "verb"))
        else {
            panic!("the reverb is inserted");
        };
        assert_eq!(ports["room"], Port::Number(0.5));
        assert_eq!(
            ports[mixer::FX_SLOT_ID],
            Port::Node {
                node: "fx:track:1:1".into()
            }
        );

        multitrack.tracks[0].effects[1]
            .values
            .insert("room".into(), 0.8);
        multitrack.tracks[0].effects[0].bypass = true;
        let ops = instance.reconcile(&planned(&multitrack), 1.0, 1);
        assert!(inserts(&ops).is_empty(), "nothing made again: {ops:?}");
        assert!(ops.iter().any(|op| matches!(op, Op::Set { handle, ports }
            if handle == "fx:track:1:2" && ports[mixer::FX_ON] == Port::Number(0.0))));
        assert!(ops.iter().any(|op| matches!(op, Op::Set { handle, ports }
            if handle == "fx:track:1:1" && ports["room"] == Port::from(0.8f32))));

        // unbypassed: run again and faded in
        multitrack.tracks[0].effects[0].bypass = false;
        let ops = instance.reconcile(&planned(&multitrack), 1.0, 1);
        assert!(
            ops.iter()
                .any(|op| matches!(op, Op::Run { handle, run: true } if handle == "fx:track:1:2"))
        );

        // moved: put in its place, and nothing made again
        multitrack.tracks[0].effects.reverse();
        let ops = instance.reconcile(&planned(&multitrack), 1.0, 1);
        let order = |handle: &str, place: Place| Op::Order {
            handle: handle.into(),
            place,
        };
        assert_eq!(
            ops,
            [order("fx:track:1:1", Place::Before("fx:track:1:2".into()))]
        );

        // one more, in the middle: inserted alone, bypassed until it is there
        // and faded in from what it is given
        let more = Effect::new(3, "eq");
        multitrack.tracks[0].effects.insert(1, more);
        let ops = instance.reconcile(&planned(&multitrack), 1.0, 1);
        assert_eq!(inserts(&ops), [("fx:track:1:3".into(), "eq".into())]);
        assert!(!ops.iter().any(|op| matches!(op, Op::Free { .. })));
        let fades = |ops: &[Op]| {
            ops.iter().any(|op| {
                matches!(op, Op::Insert { ports, .. }
                if ports.get(mixer::FX_FROM) == Some(&Port::Number(0.0)))
            })
        };
        assert!(fades(&ops), "{ops:?}");
        let at = |wanted: &dyn Fn(&Op) -> bool| ops.iter().position(wanted);
        let made = at(&|op| {
            matches!(op, Op::Insert { ports, .. }
                if ports[mixer::FX_ON] == Port::Number(0.0))
        });
        let put = at(&|op| *op == order("fx:track:1:3", Place::After("fx:track:1:1".into())));
        let heard = at(&|op| {
            matches!(op, Op::Set { handle, ports }
            if handle == "fx:track:1:3" && ports[mixer::FX_ON] == Port::Number(1.0))
        });
        assert!(made.is_some() && made < put && put < heard, "{ops:?}");
        assert!(!ops.iter().any(|op| matches!(op, Op::AudioBus { .. })));

        // and gone again, alone
        multitrack.tracks[0].effects.remove(1);
        let ops = instance.reconcile(&planned(&multitrack), 1.0, 1);
        assert!(
            matches!(&ops[..], [Op::Free { handle, .. }] if handle == "fx:track:1:3"),
            "{ops:?}"
        );

        // removed: freed, and its bus given back
        multitrack.tracks[0].effects.clear();
        let ops = instance.reconcile(&planned(&multitrack), 1.0, 1);
        assert!(
            ops.iter()
                .any(|op| matches!(op, Op::FreeBus { handle } if handle == "fxdry:track:1"))
        );

        // the first of an empty chain fades in too, and one made with its
        // track is whole from the start
        multitrack.tracks[0].effects.push(Effect::new(4, "eq"));
        assert!(fades(&instance.reconcile(&planned(&multitrack), 1.0, 1)));
        assert!(!fades(&Instance::new().reconcile(
            &planned(&multitrack),
            1.0,
            1
        )));
    }

    /// A mono effect on a stereo track is played on each channel by a graph
    /// of its own, sent first; one the store does not hold is not played.
    #[test]
    fn a_mono_effect_plays_on_each_channel_and_an_unknown_one_not_at_all() {
        let multitrack = with_chain(vec![Effect::new(1, "hp"), Effect::new(2, "nothing")]);
        let mut plan = plan(&multitrack, 48_000.0, &HashMap::new());
        let left = plan.fit_effects(&defs());
        assert_eq!(
            left,
            [LeftOut {
                holder: ChainOwner::Track(NodeId(1)),
                effect: 2,
                why: Unfit::Unknown,
            }]
        );
        let mut instance = Instance::new();
        let ops = instance.reconcile(&plan, 1.0, 1);
        let graph = mixer::mono_name("hp", 2);
        let sent = ops
            .iter()
            .position(|op| matches!(op, Op::Def { spec, .. } if spec["name"] == graph.as_str()));
        let inserted = ops
            .iter()
            .position(|op| matches!(op, Op::Insert { def, .. } if *def == graph));
        assert!(
            sent.is_some() && sent < inserted,
            "the graph before its slot"
        );
    }

    /// **The master's chain is the multitrack's**, and a curve over an
    /// effect's control is mapped on that effect's slot, its value left to it.
    #[test]
    fn the_master_holds_a_chain_and_a_curve_drives_an_effect() {
        let mut multitrack = with_chain(vec![Effect::new(1, "verb")]);
        multitrack.master.effects.push(Effect::new(1, "eq"));
        let mut curve =
            Automation::new(NodeId(5), Opaque(json!({"owner": "fx/1", "port": "room"})));
        curve.points = vec![
            Point {
                at: Second(0.0),
                value: 0.0,
                data: Opaque::none(),
            },
            Point {
                at: Second(1.0),
                value: 1.0,
                data: Opaque::none(),
            },
        ];
        multitrack.tracks[0].automation.push(curve);
        multitrack.tracks[0].effects[0]
            .values
            .insert("room".into(), 0.3);
        let mut instance = Instance::new();
        let ops = instance.reconcile(&planned(&multitrack), 1.0, 1);
        assert!(inserts(&ops).contains(&("fx:multitrack:1".into(), "eq".into())));
        assert!(
            ops.iter()
                .any(|op| matches!(op, Op::Map { handle, port, .. }
            if handle == "fx:track:1:1" && port == "room"))
        );
        let Some(Op::Insert { ports, .. }) = ops
            .iter()
            .find(|op| matches!(op, Op::Insert { def, .. } if def == "verb"))
        else {
            panic!("the reverb is inserted");
        };
        assert!(
            !ports.contains_key("room"),
            "the curve's port is the curve's"
        );
    }

    /// Every node the ops make, by its handle, with the one it is inside of:
    /// what is freed with a group and not forgotten is found here.
    #[derive(Default)]
    struct Nodes(std::collections::BTreeMap<Handle, Handle>);

    impl Nodes {
        fn take(&mut self, ops: &[Op]) {
            for op in ops {
                match op {
                    Op::Graph { handle, parent, .. } => {
                        self.0.insert(handle.clone(), parent.clone());
                    }
                    Op::Slot { handle, target, .. }
                    | Op::Insert { handle, target, .. }
                    | Op::Synth { handle, target, .. } => {
                        assert!(
                            self.0.contains_key(target) || !target.contains(':'),
                            "{handle} is made in {target}, which is not there"
                        );
                        self.0.insert(handle.clone(), target.clone());
                    }
                    Op::Move { handle, target } => {
                        self.0.insert(handle.clone(), target.clone());
                    }
                    Op::Free { handle, forget } => {
                        let gone: BTreeSet<&Handle> = forget.iter().chain([handle]).collect();
                        self.0.retain(|handle, _| !gone.contains(handle));
                        let left = self.0.iter().find(|(_, inside)| gone.contains(inside));
                        assert!(left.is_none(), "freed and not forgotten: {left:?}");
                    }
                    _ => {}
                }
            }
        }
    }

    /// The plan as an application makes it: a track's take and a box's with
    /// effects read apart, each of the widths `tracks` gives by track.
    fn fed(multitrack: &Multitrack, tracks: &[(u64, i32)]) -> Plan {
        use clausters_document::multitrack::nodes::{PlannedFeed, plan_fed};
        let feed = |channels: i32| PlannedFeed {
            buffers: (0..channels).collect(),
            frames: 48_000.0,
        };
        let feeds = (tracks.iter())
            .map(|(track, channels)| (NodeId(*track), feed(*channels)))
            .chain([(NodeId(3), feed(1))])
            .collect();
        let (voiced, mut tables) = (BTreeSet::new(), Default::default());
        let mut plan = plan_fed(multitrack, 48_000.0, &voiced, &feeds, &mut tables);
        plan.fit_effects(&defs());
        plan
    }

    /// A track with a box of its own, an effect on it, and an empty track.
    fn with_a_box_of_effects() -> Multitrack {
        let mut multitrack = super::tests::multitrack();
        multitrack.tracks[0].take_lanes[0].regions[0]
            .effects
            .push(Effect::new(1, "hp"));
        multitrack
    }

    /// **A track that goes forgets all that its boxes held**, their effects
    /// and what feeds them too: a handle left behind reads as a node something
    /// else freed, and the whole multitrack would be made again for it.
    #[test]
    fn a_track_freed_forgets_what_its_boxes_hold() {
        let mut multitrack = with_a_box_of_effects();
        let (mut nodes, mut instance) = (Nodes::default(), Instance::new());
        nodes.take(&instance.reconcile(&fed(&multitrack, &[(1, 1), (10, 1)]), 0.5, -1));
        for held in ["clipfeed:3:0", "fx:clip:3:1"] {
            assert!(nodes.0.contains_key(held), "{held}: {:?}", nodes.0);
        }

        // of another width, and gone
        nodes.take(&instance.reconcile(&fed(&multitrack, &[(1, 2), (10, 1)]), 0.5, -1));
        multitrack.tracks.remove(0);
        nodes.take(&instance.reconcile(&fed(&multitrack, &[(10, 1)]), 0.5, -1));
        let left = nodes.0.keys().find(|handle| handle.contains(":3"));
        assert_eq!(left, None, "{:?}", nodes.0);
    }

    /// **A box that goes on from a track made again is moved first**, with
    /// what it holds, whichever of the two tracks comes before the other.
    #[test]
    fn a_box_leaves_a_track_before_it_is_made_again() {
        for turned in [false, true] {
            let mut multitrack = with_a_box_of_effects();
            if turned {
                multitrack.tracks.reverse();
            }
            let (mut nodes, mut instance) = (Nodes::default(), Instance::new());
            nodes.take(&instance.reconcile(&fed(&multitrack, &[(1, 2), (10, 2)]), 0.5, -1));

            let (from, to) = (usize::from(turned), usize::from(!turned));
            let region = multitrack.tracks[from].take_lanes[0].regions.remove(0);
            multitrack.tracks[to].take_lanes[0].regions.push(region);
            let ops = instance.reconcile(&fed(&multitrack, &[(1, 1), (10, 2)]), 0.5, -1);
            nodes.take(&ops);
            assert!(
                !ops.iter().any(|op| matches!(op,
                    Op::Slot { handle, .. } | Op::Insert { handle, .. }
                        if handle.contains("clip:3"))),
                "{ops:?}"
            );
            assert_eq!(nodes.0["clip:3"], "track:10");
        }
    }
}
