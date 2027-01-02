//! Processing engine, independent of the audio backend.
//!
//! [`engine_pair`] returns the two halves of the server: the [`Engine`] lives
//! on the audio thread, the [`EngineHandle`] on the network thread. They talk
//! exclusively through lock-free SPSC ring buffers: commands flow in fully
//! pre-built (the audio thread only plugs them in), freed memory flows back
//! out as [`Garbage`] to be dropped on the network side, and node lifecycle
//! events flow out as [`NodeEvent`]s for `/node_start`/`/node_end` notifications.
//!
//! Timed bundles arrive as [`Cmd::Schedule`] carrying an absolute
//! target in samples; the engine keeps them in a pre-allocated queue sorted
//! by time (FIFO for equal times) and executes them **sample-accurately**,
//! splitting the block at each event's offset. The engine publishes its
//! sample counter so the network thread can convert NTP timetags.

use std::ops::Range;
use std::sync::Arc;

use crate::dsp::rand::Generators;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};

use clausters_core::timing::transport_pass::{TransportPass, TransportReading};
use rtrb::{Consumer, PushError, RingBuffer};

/// What puts samples in an engine's input ([`Engine::input_ring`]).
pub use rtrb::Producer;

pub use crate::dsp::BLOCK_SIZE;
use crate::dsp::StageMask;
use crate::dsp::buffer::{Buffer, BufferPool, empty_pool_with};
use crate::dsp::{
    Buses, ControlBuses, Limits, NUM_AUDIO_BUSES, NUM_CONTROL_BUSES, ProcessCtx, ReplyKind,
    ReplyMsg,
};
use crate::node::{
    AddAction, Birth, FreedNode, Group, NodeKind, NodeTree, Place, Reject, SynthNode,
};
use crate::server::device_epoch::Published;
use crate::server::ipc::Segment;
use crate::server::latency::Latency;
use crate::server::meters::{Meters, Phase, Role, stamp};
use crate::server::workers::{Dispatch, WorkerPool};

mod chain;
mod transport;

pub use chain::Chain;
pub use transport::{CUE_WAIT_SECS, EndMark, EventLaneTag};
use transport::{
    Edge, EventLaneEntryT, ScheduledBundleT, TransportClocks, TransportState, take_releases,
};

/// Floor for the command FIFO; scaled to `max_nodes` at boot so a burst that
/// builds a whole tree -- one `/synth_new` per node, all arriving inside one
/// block -- is bounded by the node slab and never by the queue in front of it.
const CMD_FIFO_CAPACITY: usize = 1024;
/// Floor for the garbage FIFO; scaled to `2 * max_nodes` at boot so a
/// mass-free of a full tree never spills into the leak path.
const GARBAGE_FIFO_CAPACITY: usize = 1024;
/// Local holding list for when the garbage FIFO is full.
const PENDING_GARBAGE_CAPACITY: usize = 64;
/// Floor for the node-event FIFO; scaled to `2 * max_nodes` at boot. Events
/// stay best-effort, but the id registries recycle off `/node_end`, so the
/// capacity must cover at least one full-tree turnover per drain -- a dropped
/// end event is a client-side id that never comes back.
const EVENT_FIFO_CAPACITY: usize = 2048;
/// Side-effect reply messages (`SendReply`/`SendTrig`/`Poll`) buffered from
/// the audio thread to the network thread; over capacity they drop, best-effort
/// like the node events.
const REPLY_FIFO_CAPACITY: usize = 2048;
/// Pre-allocated capacity of the scheduled-bundle queue; bundles beyond it
/// are rejected (shipped back through the garbage FIFO).
const SCHED_CAPACITY: usize = 1024;
/// Pre-allocated capacity of each transport's **lane queue**: the event-lane
/// entries fed ahead of its position. An entry beyond it is handed back, and
/// the feed offers it again on a later turn.
pub const LANE_CAPACITY: usize = 1024;

/// Commands are built **completely** on the network thread (including boxed
/// synths and pre-reserved group child lists); applying them on the audio
/// thread never allocates.
pub enum Cmd {
    /// An event written on event bus `bus` at the sample the command runs:
    /// the nodes whose `notes` control names the bus read it in the slice
    /// that starts there.
    BusEvent {
        bus: u32,
        event: crate::dsp::events::BusEvent,
    },
    /// An event for one node -- a plugin or a `Voices` node -- read as though
    /// it came from its bus, at the sample the command runs.
    NodeEvent {
        id: i32,
        event: crate::dsp::events::BusEvent,
    },
    /// One entry of a `Voices` node's voice map (`/voices_map`).
    VoiceMap {
        id: i32,
        slot: crate::node::voices::VoiceSlot,
        index: Option<u32>,
    },
    /// A fully validated event for an existing native instance generation.
    PluginEvent {
        id: i32,
        generation: u64,
        source: u128,
        event: clausters_core::wire::plugin_shm::Event,
    },
    /// The shared beat grid's tempo, converted to BPM off RT.
    PluginTempo {
        transport: usize,
        bpm: f64,
    },
    /// Swap a prepared plugin generation at a block boundary.
    RestartSynth {
        id: i32,
        expected: u64,
        synth: Box<dyn SynthNode>,
    },
    SetCompensation(Box<crate::dsp::compensation::Plan>),
    AddSynth {
        id: i32,
        target: i32,
        action: AddAction,
        synth: Box<dyn SynthNode>,
        /// Bus masks analyzed at build time; the parallel scheduler
        /// partitions stages from this engine-owned copy.
        usage: StageMask,
    },
    AddGroup {
        id: i32,
        target: i32,
        action: AddAction,
        group: Group,
    },
    FreeNode {
        id: i32,
    },
    /// `/group_freeAll`: free all children of a group; the group stays.
    FreeAllInGroup {
        id: i32,
    },
    /// `/group_deepFree`: free all synths in a group and its subgroups.
    DeepFreeGroup {
        id: i32,
    },
    /// `/node_run`: pause (`run = false`) or resume (`true`) a node -- a synth or a
    /// whole group. Makes `DoneAction::PauseSelf` non-terminal.
    RunNode {
        id: i32,
        run: bool,
    },
    /// Rolls (`rolling = true`) or stops (`false`) transport `transport`.
    /// Stopped, its clock holds and its queue cannot fall due; the device
    /// clock is untouched either way.
    ///
    /// Every transport command names its transport, an index below the
    /// server's `--transports`; the network thread refuses any other, and the
    /// engine ignores one that slips past.
    TransportRun {
        transport: usize,
        rolling: bool,
    },
    /// Binds the group transport `transport` governs; `id < 0` unbinds.
    /// Unbinding thaws the group, so no frozen ownerless subtree is left
    /// behind.
    TransportGroup {
        transport: usize,
        id: i32,
    },
    /// Has group `id` follow transport `transport` -- its nodes read it, and it
    /// is not frozen -- or ends that with `id < 0`.
    TransportFollow {
        transport: usize,
        id: i32,
    },
    /// **The cue**, an application's pre-roll: the readers of transport
    /// `transport`'s governed group fill their rings where it stands, the transport staying stopped
    /// and its clock frozen; answered by [`Garbage::TransportCued`].
    TransportCue {
        transport: usize,
    },
    /// **Transport `transport` is kept open, or no more**: an application's,
    /// while an input is heard through what the transport governs. Open, a
    /// stop freezes nothing: the group goes on running, what leaves it is at
    /// full level ([`TransportCtx::fade`](crate::dsp::TransportCtx::fade)), and
    /// the stop's ramp is the readers'
    /// ([`TransportCtx::dim`](crate::dsp::TransportCtx::dim)). Opened while it
    /// stands, what was frozen starts again on its own memory, since a tail
    /// cut short by a stop is of the pass and not of the input.
    TransportOpen {
        transport: usize,
        open: bool,
    },
    /// **What transport `transport` governs starts again on its own memory**
    /// ([`SynthNode::reset`]), an application's before a pass: an effect's
    /// tail is of the pass it was playing. Of a transport that stands, or as
    /// it freezes at the end of a stop's ramp; one that rolls is left alone,
    /// since what sounds goes on.
    TransportReset {
        transport: usize,
    },
    /// **Transport `transport` counts `speed` times as much of what it plays
    /// in each sample from here on**, an application's when the speed of a
    /// take changes: it stands on the same place of the take, whose position
    /// is another number now, and is not located. The position is converted
    /// here, on the sample the command lands on, so it is exact whatever the
    /// application last read; the loop and the end mark come with it, on the
    /// new count, and are in place at once. The new contents travel in the
    /// same batch, and a reader fades into them (`crate::dsp::stream`).
    TransportRecount {
        transport: usize,
        speed: f64,
        span: Option<Range<u64>>,
        mark: Option<EndMark>,
    },
    /// `/transport_locate`: moves the transport's position, leaving both clocks
    /// alone. One store of the anchor -- see `server::clock_axis`.
    TransportLocate {
        transport: usize,
        position: u64,
    },
    /// `/transport_loop`: the span the position wraps inside, `None` to stop
    /// looping. An empty or inverted span is not a loop and is rejected before
    /// it reaches here.
    TransportLoop {
        transport: usize,
        span: Option<Range<u64>>,
    },
    /// `/transport_chain`: the spans the position plays in their order. An
    /// empty one is none, and neither is a loop.
    TransportChain {
        transport: usize,
        chain: Chain,
    },
    /// `/transport_end`: the end mark, where a rolling transport stops, and
    /// where it is located once it has. `None` clears the mark.
    TransportEnd {
        transport: usize,
        mark: Option<EndMark>,
    },
    /// `/transport_fade`: how long a stop and a play ramp, in samples. `0`
    /// is no ramp: a stop freezes on its sample.
    TransportFade {
        transport: usize,
        samples: u64,
    },
    /// `/node_before` / `/node_after`.
    MoveNode {
        id: i32,
        target: i32,
        place: Place,
    },
    SetControl {
        id: i32,
        index: u32,
        value: f32,
    },
    /// `/node_map` (`audio = false`) / `/node_mapAudio` (`audio = true`): binds a
    /// control to a bus the synth reads at the start of every block, or
    /// `bus = -1` to unbind. RT-safe: it only flips an entry in the synth's
    /// pre-allocated mapping table.
    MapControl {
        id: i32,
        index: u32,
        bus: i32,
        audio: bool,
    },
    /// `/server_seed`: reseeds the engine's random generators from a seed,
    /// at the sample the command runs, on the thread that draws from them.
    Seed(u64),
    /// Installs (`Some`) or removes (`None`) a buffer in the pool. The
    /// buffer arrives fully built by the NRT thread; the replaced one leaves
    /// through the garbage FIFO.
    SetBuffer {
        index: usize,
        buffer: Option<Arc<Buffer>>,
    },
    /// `/bus_set` inside a timed bundle: the immediate form writes the shared
    /// atomics from the network thread, but a scheduled write must land at
    /// its exact sample, so it travels to the audio thread like any command.
    SetControlBus {
        index: usize,
        value: f32,
    },
    /// `/bus_tap`: routes audio bus `bus` into audio-tap ring `tap` of the IPC
    /// segment (the engine appends that bus's block to the ring at the end of
    /// every block); `bus = -1` stops the tap. RT-safe: it only flips an entry
    /// in the engine's pre-allocated tap table.
    SetTap {
        tap: usize,
        bus: i32,
    },
    /// `/node_set` on a control used as a bus index: ships the re-analyzed
    /// masks so the parallel scheduler stays in sync.
    SetUsage {
        id: i32,
        usage: StageMask,
    },
    /// `/group_parallel`: children of this group run in dependency stages on
    /// the worker pool.
    SetGroupParallel {
        id: i32,
        parallel: bool,
    },
    /// A timed bundle: `cmds` execute back to back when the stream reaches
    /// `time` (absolute, in samples), splitting the block at that offset.
    /// Built on the network thread; the spent `Vec` shell returns as
    /// [`Garbage::SpentBundle`].
    Schedule {
        time: u64,
        cmds: Vec<Cmd>,
    },
    /// `/sched_clear`: drop pending timed bundles. Each drained bundle's
    /// `Vec<Cmd>` (with its boxed synths) leaves through the garbage FIFO as
    /// [`Garbage::SpentBundle`], so nothing is freed on the audio thread.
    ///
    /// `only` names one transport whose queue goes **alone**, leaving the
    /// device queue and every other transport's standing: that is what a
    /// client re-cueing a plan after a locate needs, since a transport queue
    /// rides a clock that does not jump, so what was queued for the old
    /// position would otherwise sound there. `None` drops every queue.
    ClearSched {
        only: Option<usize>,
    },
    /// **One entry of an event lane**, fed ahead of the transport's position:
    /// `start` runs when the position of transport `transport` reaches
    /// `position`, and `release`, when it holds anything, goes onto that
    /// transport's clock queue `length` samples later -- a note's end. Built
    /// on the network thread like any bundle; kept sorted by position.
    EventLaneEntry {
        transport: usize,
        position: u64,
        tag: EventLaneTag,
        start: Vec<Cmd>,
        release: Vec<Cmd>,
        length: u64,
    },
    /// Drops every entry lane `lane` has on transport `transport`'s lane
    /// queue, handing each back. With `release`, the releases of the notes it
    /// started run now; without, they stay where they fall -- what an edit of
    /// the lane's data wants.
    ClearLane {
        transport: usize,
        lane: i32,
        release: bool,
    },
    /// `/node_ugenCmd`: a typed command addressed to one UGen instance inside a synth.
    /// The payload is inline (no heap), so applying it allocates nothing.
    UGenCommand {
        id: i32,
        ugen_index: u32,
        command: crate::dsp::UGenCmd,
    },
}

/// Logs one rejected node at the level its reason deserves.
///
/// A node whose **target is gone** is not a fault: the client aimed at a group
/// that was alive when the bundle was emitted and freed before it landed, which
/// is what re-cueing a pass does -- the emission headroom is a quarter second,
/// and everything queued inside it is aimed at the arrangement being replaced.
/// Dropping it is the right answer, so this says so at `debug` rather than
/// warning about an ordinary transport gesture. Everything else is somebody's
/// mistake or a real limit, and keeps its warning.
pub fn report_rejected(id: i32, why: Reject, who: &str) {
    if why.is_fault() {
        tracing::warn!("{who} rejected node {id}: {}", why.as_str());
    } else {
        tracing::debug!("{who} dropped node {id}: {}", why.as_str());
    }
}

impl Garbage {
    /// The node the engine would not take, if this is one, and why.
    pub fn rejection(&self) -> Option<(i32, Birth, Reject)> {
        match self {
            Garbage::RejectedSynth { id, synth, why } => {
                Some((*id, Birth::of_synth(synth.as_ref()), *why))
            }
            Garbage::RejectedGroup { id, group, why } => Some((*id, Birth::of_group(group), *why)),
            _ => None,
        }
    }
}

/// Heap memory leaving the audio thread to be dropped on the network side.
pub enum Garbage {
    /// A replaced endpoint, without a node death or id release.
    RetiredSynth(Box<dyn SynthNode>),
    RetiredCompensation(Box<crate::dsp::compensation::Plan>),
    FreedSynth {
        id: i32,
        synth: Box<dyn SynthNode>,
        /// What it cost while profiled, for its def's row of
        /// `/server_profile` once it is no longer in the tree to be read.
        cost: crate::node::NodeCost,
    },
    FreedGroup {
        id: i32,
        group: Group,
    },
    /// Command the engine could not apply, and **why** -- a vanished target is
    /// a race the protocol allows, the rest are faults (see `Reject`).
    RejectedSynth {
        id: i32,
        synth: Box<dyn SynthNode>,
        why: Reject,
    },
    RejectedGroup {
        id: i32,
        group: Group,
        why: Reject,
    },
    /// A buffer replaced or removed from the pool; this clone is dropped on
    /// the network side so the deallocation (if it is the last `Arc`) never
    /// happens on the audio thread.
    FreedBuffer(Arc<Buffer>),
    /// A chain a transport plays no more.
    FreedChain(Chain),
    /// A transport went from one step of its chain to the next, so a client
    /// that draws its position hears of the jump. Carried here for
    /// [`Garbage::TransportEnded`]'s reason.
    TransportJumped {
        transport: usize,
    },
    /// The drained shell of an executed scheduled bundle, or a bundle a
    /// [`Cmd::ClearSched`] dropped: either way its heap must be freed on the
    /// network side, and either way it is what the client asked for.
    SpentBundle(Vec<Cmd>),
    /// A bundle the engine **rejected** because the schedule queue was full --
    /// the one case worth a warning, and the reason a cleared bundle is not
    /// one: a clear drops what a client asked to drop, and reporting it as a
    /// rejection made a re-cue look like an overflow.
    RejectedBundle(Vec<Cmd>),
    /// **A lane entry leaving the engine**: `fired` when the position reached
    /// it (its `start` is then the drained shell and its release is on the
    /// clock queue), or handed back unrun -- cleared, or the lane queue full
    /// -- with every command still in it, so the network side forgets the
    /// nodes it would have made.
    EventLaneSpent {
        tag: EventLaneTag,
        start: Vec<Cmd>,
        release: Vec<Cmd>,
        fired: bool,
    },
    /// A transport reached its end mark and stopped there, so whoever
    /// mirrors the rolling state learns it without polling. Not garbage, and
    /// carried here for the reason a rejection is: it is the one FIFO the
    /// network thread drains on every turn, idle ticks included.
    TransportEnded {
        transport: usize,
    },
    /// **A timed bundle or a lane's entry rolled or stopped a transport**, on
    /// its sample: nobody on the network side knew when, so whoever mirrors
    /// the rolling state is told, and told of the flip after it too, which
    /// may have been sent before this was read. Carried here for
    /// [`Garbage::TransportEnded`]'s reason.
    TransportRan {
        transport: usize,
        rolling: bool,
    },
    /// A transport's cue is over: its readers hold the frames it stands at
    /// (`ready`), or the wait ran out, or the transport rolled first. Carried
    /// here for [`Garbage::TransportEnded`]'s reason.
    TransportCued {
        transport: usize,
        ready: bool,
    },
}

/// A timed bundle waiting in the engine's queue.
struct ScheduledBundle {
    time: u64,
    cmds: Vec<Cmd>,
}

/// What cuts a block next ([`Engine::next_due`]).
#[derive(Clone, Copy, Debug)]
enum Due {
    /// Transport `k` reaches an edge.
    Edge(usize, Edge),
    /// A bundle of transport `k`'s queue.
    Transport(usize),
    /// A bundle of the device queue.
    Device,
    /// An entry of transport `k`'s lane queue: its position reached.
    EventLane(usize),
}

/// The node a command acts on, if it acts on one. For a node being created it
/// is the **target** it is added relative to -- the node itself does not exist
/// yet, so it cannot be walked.
///
/// Every variant is listed: no catch-all arm, so a `Cmd` added later fails to
/// compile here rather than being silently classified as ungoverned.
pub(crate) fn cmd_target_nodes(cmd: &Cmd) -> [Option<i32>; 2] {
    match cmd {
        // A node being created does not exist yet, so the end that can be
        // walked is where it is going.
        Cmd::AddSynth { target, .. } | Cmd::AddGroup { target, .. } => [Some(*target), None],
        // A move touches **both** ends, and either one being governed governs
        // the bundle. Classifying a move by its source alone would let
        // `/node_before` splice a node into a frozen subtree while it is
        // frozen, while `/node_add` -- the same structural edit -- waited for
        // the resume: two answers to one question, decided by which command the
        // client happened to use.
        Cmd::MoveNode { id, target, .. } => [Some(*id), Some(*target)],
        Cmd::FreeNode { id }
        | Cmd::FreeAllInGroup { id }
        | Cmd::DeepFreeGroup { id }
        | Cmd::RunNode { id, .. }
        | Cmd::PluginEvent { id, .. }
        | Cmd::NodeEvent { id, .. }
        | Cmd::VoiceMap { id, .. }
        | Cmd::RestartSynth { id, .. }
        | Cmd::SetControl { id, .. }
        | Cmd::MapControl { id, .. }
        | Cmd::SetUsage { id, .. }
        | Cmd::SetGroupParallel { id, .. }
        | Cmd::UGenCommand { id, .. } => [Some(*id), None],
        // No node target: a bus write, a buffer swap, a tap route, the
        // transport's own controls, or a queue-wide operation. These carry no
        // opinion about which axis the bundle belongs to.
        Cmd::SetCompensation(_)
        | Cmd::BusEvent { .. }
        | Cmd::PluginTempo { .. }
        | Cmd::TransportRun { .. }
        | Cmd::TransportGroup { .. }
        | Cmd::TransportFollow { .. }
        | Cmd::TransportCue { .. }
        | Cmd::TransportReset { .. }
        | Cmd::TransportOpen { .. }
        | Cmd::TransportLocate { .. }
        | Cmd::TransportRecount { .. }
        | Cmd::TransportLoop { .. }
        | Cmd::TransportChain { .. }
        | Cmd::TransportEnd { .. }
        | Cmd::TransportFade { .. }
        | Cmd::SetBuffer { .. }
        | Cmd::Seed(_)
        | Cmd::SetControlBus { .. }
        | Cmd::SetTap { .. }
        | Cmd::ClearSched { .. }
        | Cmd::EventLaneEntry { .. }
        | Cmd::ClearLane { .. } => [None, None],
        // A nested bundle classifies itself when it is applied, against the
        // tree and the frozen total of that moment; deciding for it here would
        // only duplicate that, at a time when it is not yet due.
        Cmd::Schedule { .. } => [None, None],
    }
}

/// Node lifecycle event for `/node_start`/`/node_end` notifications. POD; delivery is
/// best-effort (dropped silently if the FIFO is full).
#[derive(Clone, Copy, Debug)]
pub struct NodeEvent {
    pub kind: NodeEventKind,
    pub id: i32,
    pub parent_id: i32,
    pub is_group: bool,
    /// Which node of that id it was, on its end; `None` on its start.
    pub birth: Option<Birth>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NodeEventKind {
    Go,
    End,
}

/// Counts published by the audio thread (relaxed stores) and read by the
/// network thread for `/server_status.reply`.
#[derive(Default)]
pub struct Counters {
    pub synths: AtomicU32,
    pub ugens: AtomicU32,
    pub groups: AtomicU32,
    /// Average DSP load as a fraction of the block budget
    /// (`BLOCK_SIZE / sample_rate` wall time), an EMA with a ~1 s time
    /// constant. `f32` bits in an `AtomicU32`; only meaningful in real time
    /// (NRT renders run unpaced, so the fraction is just render speed).
    pub avg_cpu: AtomicU32,
    /// Highest per-block load since the last [`Counters::take_peak_cpu`]
    /// (`f32` bits; non-negative floats order like their bit patterns, so
    /// `fetch_max` on the bits is a float max).
    pub peak_cpu: AtomicU32,
    /// Blocks that ended after their device callback's period had run out, or
    /// past their own budget where no driver says what its callback is
    /// (cumulative since boot) -- the engine-side xrun proxy.
    pub late_blocks: AtomicU32,
    /// How many times the output device ran out of samples, as it says
    /// itself: each is a gap in the sound, after which the stream goes on.
    pub output_xruns: AtomicU32,
    /// How many times the input's samples were not taken in time: each is a
    /// gap in what is heard of it.
    pub input_xruns: AtomicU32,
    /// The output device and the input one are gone: unplugged, or taken away
    /// by the system. Set where the stream says so, and taken by whoever opens
    /// another ([`Counters::take_lost`]).
    pub output_lost: AtomicBool,
    pub input_lost: AtomicBool,
    /// The longest device callback seen, in frames; zero until one runs (and
    /// always under NRT). One callback runs that many frames of blocks back to
    /// back, which is what an isolated plugin's pipeline has to cover.
    pub device_frames: AtomicU32,
}

impl Counters {
    pub fn avg_cpu(&self) -> f32 {
        f32::from_bits(self.avg_cpu.load(Ordering::Relaxed))
    }

    /// Returns the peak per-block load since the previous call and resets it,
    /// so every `/server_status` poll reports the peak of its own window.
    pub fn take_peak_cpu(&self) -> f32 {
        f32::from_bits(self.peak_cpu.swap(0, Ordering::Relaxed))
    }

    pub fn late_blocks(&self) -> u32 {
        self.late_blocks.load(Ordering::Relaxed)
    }

    /// The gaps of the output and of the input, since boot.
    pub fn xruns(&self) -> [u32; 2] {
        [&self.output_xruns, &self.input_xruns].map(|n| n.load(Ordering::Relaxed))
    }

    /// Whether the output and the input were lost since this was last asked.
    pub fn take_lost(&self) -> [bool; 2] {
        [&self.output_lost, &self.input_lost]
            .map(|lost| lost.load(Ordering::Relaxed) && lost.swap(false, Ordering::Relaxed))
    }
}

/// A [`GarbageSink`] over an engine's own FIFOs. A macro rather than a method
/// because it borrows the three fields one by one, which is what leaves the
/// tree free to be borrowed beside it; a `&mut self` method would take all of
/// the engine.
macro_rules! garbage_sink {
    ($engine:expr) => {
        GarbageSink {
            garbage_tx: &mut $engine.garbage_tx,
            pending_garbage: &mut $engine.pending_garbage,
            events_tx: &mut $engine.events_tx,
        }
    };
}

/// Routes freed nodes to the garbage and event FIFOs. Borrows the individual
/// engine fields so the tree (also a field) can stay mutably borrowed.
struct GarbageSink<'a> {
    garbage_tx: &'a mut Producer<Garbage>,
    pending_garbage: &'a mut Vec<Garbage>,
    events_tx: &'a mut Producer<NodeEvent>,
}

impl GarbageSink<'_> {
    fn consume(&mut self, freed: FreedNode) {
        match freed {
            FreedNode::Synth {
                id,
                parent_id,
                synth,
                cost,
            } => {
                let birth = Birth::of_synth(synth.as_ref());
                self.event(id, parent_id, false, birth);
                self.push(Garbage::FreedSynth { id, synth, cost });
            }
            FreedNode::Group {
                id,
                parent_id,
                group,
            } => {
                let birth = Birth::of_group(&group);
                self.event(id, parent_id, true, birth);
                self.push(Garbage::FreedGroup { id, group });
            }
        }
    }

    /// A node went in: `/node_start` for the notify clients.
    fn started(&mut self, id: i32, parent_id: i32, is_group: bool) {
        let _ = self.events_tx.push(NodeEvent {
            kind: NodeEventKind::Go,
            id,
            parent_id,
            is_group,
            birth: None,
        });
    }

    /// The tree refused a new node: it goes back through the garbage FIFO
    /// with the reason, never dropped on this thread.
    fn rejected(&mut self, id: i32, kind: NodeKind, why: Reject) {
        match kind {
            NodeKind::Synth { node: synth, .. } => {
                self.push(Garbage::RejectedSynth { id, synth, why });
            }
            NodeKind::Group(group) => self.push(Garbage::RejectedGroup { id, group, why }),
        }
    }

    fn event(&mut self, id: i32, parent_id: i32, is_group: bool, birth: Birth) {
        let _ = self.events_tx.push(NodeEvent {
            kind: NodeEventKind::End,
            id,
            parent_id,
            is_group,
            birth: Some(birth),
        });
    }

    fn push(&mut self, garbage: Garbage) {
        if let Err(PushError::Full(g)) = self.garbage_tx.push(garbage) {
            if self.pending_garbage.len() < self.pending_garbage.capacity() {
                self.pending_garbage.push(g);
            } else {
                // FIFO and holding list both full. Leaking is the only RT-safe
                // option left: dropping here would free memory on this thread.
                std::mem::forget(g);
            }
        }
    }
}

/// Per-block release factor of the published audio-bus levels: how much a
/// held peak decays each block, so a meter reading at any rate -- a display
/// frame is a dozen blocks -- sees a transient instead of missing it between
/// looks. [`LEVEL_RELEASE_DB_PER_SEC`] dB per second, the usual peak-meter
/// ballistic; a decay (rather than a max the reader clears) is what keeps it
/// correct for **several** readers of the same bus at once.
fn level_release(sample_rate: f32) -> f32 {
    let block_secs = BLOCK_SIZE as f32 / sample_rate.max(1.0);
    10.0f32.powf(-LEVEL_RELEASE_DB_PER_SEC / 20.0 * block_secs)
}

/// Release rate of a held bus level, in dB per second: the shared core's, so
/// the level a bus publishes falls at the rate every meter drawing it falls at.
pub const LEVEL_RELEASE_DB_PER_SEC: f32 = clausters_core::analysis::measure::METER_FALL_DB;

/// The level under which a bus is published as silent: -200 dB, past what any
/// meter shows.
const LEVEL_FLOOR: f32 = 1e-10;

/// Audio-thread half. `process_block` does not allocate, lock or do I/O.
pub struct Engine {
    /// The random generators every synth of this engine draws from
    /// ([`crate::dsp::rand`]), reseeded here by `Cmd::Seed`.
    generators: Arc<Generators>,
    sample_rate: f32,
    /// Per-block decay applied to the published bus levels (see
    /// [`level_release`]), computed once from the sample rate.
    level_release: f32,
    /// Which buses have a published level that is not zero: a bus nobody
    /// writes whose level has fallen costs a block one look.
    levelled: Vec<bool>,
    channels: usize,
    tree: NodeTree,
    /// DSP workers for parallel groups; empty pool = sequential.
    pool: WorkerPool,
    buses: Buses,
    buffers: BufferPool,
    /// Live hardware input: decoded interleaved frames arriving from the
    /// cpal input stream through a lock-free ring. `0` channels / `None`
    /// consumer means no input stream is open. Read at each block start into
    /// audio buses `channels..channels + input_channels`, which `In`/`In.ar`
    /// then read like any bus.
    input_channels: usize,
    input_rx: Option<Consumer<f32>>,
    /// Input frames read so far, and the fewest left waiting in the ring
    /// after a block's since the last look at it, with how many blocks that
    /// look has covered: see [`Self::trim_input`].
    input_read: u64,
    input_slack: (usize, usize),
    /// How long a sound takes out and back (`server::latency`), whose join
    /// of the two axes this engine states.
    latency: Latency,
    /// Samples processed since start; the stream clock scheduled bundles
    /// are measured against.
    now: u64,
    /// The transports, sized at boot (`--transports`) and never grown.
    /// Transport 0 is the one a server has always had.
    transports: Vec<TransportState>,
    /// **Lane releases to run now** -- taken off a clock queue by a locate or
    /// a cleared lane, and run once the command that took them is done.
    /// Pre-allocated to a queue's capacity, so taking them never allocates.
    released: Vec<ScheduledBundleT>,
    /// Block-accurate mirror of each transport's clocks and position for the
    /// network thread, indexed like `transports`.
    transport_clocks: Arc<[TransportClocks]>,
    /// How far into the current block the engine is standing, in samples.
    /// Zero outside [`Engine::process_block`]'s cut loop; see
    /// [`Engine::device_here`] for why anything reads it.
    cursor: usize,
    /// Pending timed bundles, sorted by time (stable for equal times).
    /// Pre-allocated: insertion and removal never allocate.
    sched: Vec<ScheduledBundle>,
    sample_clock: Arc<AtomicU64>,
    /// Block-accurate mirror of the sample clock into the IPC segment
    /// (one extra Release store per block); the Arc pins the mapping.
    ipc: Option<Arc<Segment>>,
    /// Which audio bus each segment tap ring records (`-1` = off), indexed by
    /// tap. Pre-allocated to the segment's tap count; `/bus_tap` flips entries.
    tap_buses: Vec<i32>,
    /// Whether this engine publishes **time** into the segment: the clocks,
    /// the taps and the per-bus levels.
    ///
    /// They belong to the process running an audio device, because they say
    /// where playback *is* -- and an on-demand session has no device and no
    /// clock, only frames it was asked to run. Two engines on one segment is
    /// the arrangement this exists for (an editor's session owns the samples,
    /// the RT server owns the devices): a session that published here would
    /// jog the playhead every time somebody applied a fade.
    publishes_time: bool,
    cmd_rx: Consumer<Cmd>,
    garbage_tx: Producer<Garbage>,
    pending_garbage: Vec<Garbage>,
    events_tx: Producer<NodeEvent>,
    reply_tx: Producer<ReplyMsg>,
    counters: Arc<Counters>,
    /// The per-role load table (`/server_load`). The audio thread adds this
    /// block's own time to `Role::Audio` from the measurement the CPU meter
    /// already takes, so metering costs no extra clock read here.
    meters: Arc<Meters>,
    /// The device's callback under way: how long it has, and what its blocks
    /// took so far, in nanoseconds; 0 and 0 where no driver names one.
    callback: std::cell::Cell<(u64, u64)>,
    /// EMA state of the CPU meter (fraction of the block budget, ~1 s time
    /// constant); published to `counters.avg_cpu` every block. Compiled out
    /// on wasm32 with the meter itself.
    #[cfg(not(target_arch = "wasm32"))]
    avg_cpu: f32,
}

/// Network-thread half: sends commands, collects garbage and events, reads
/// counters, serves the control buses directly.
pub struct EngineHandle {
    /// The engine's random generators, for the synths the network thread
    /// builds to draw from.
    generators: Arc<Generators>,
    pub sample_rate: f32,
    pub channels: usize,
    /// Configured audio bus count (after clamping to the 128 ceiling).
    pub audio_buses: usize,
    /// Live hardware input channels; `0` when no input stream is open.
    /// Set by the backend once it has negotiated the input device.
    pub input_channels: usize,
    /// Boot-time pool capacities, surfaced in `/server_query.reply` so a client
    /// can discover the server's limits instead of hardcoding them.
    pub limits: Limits,
    cmd_tx: Producer<Cmd>,
    garbage_rx: Consumer<Garbage>,
    events_rx: Consumer<NodeEvent>,
    reply_rx: Consumer<ReplyMsg>,
    control_buses: ControlBuses,
    sample_clock: Arc<AtomicU64>,
    /// Each transport's clocks and position, as the engine last published
    /// them.
    transport_clocks: Arc<[TransportClocks]>,
    counters: Arc<Counters>,
    meters: Arc<Meters>,
    /// What each synth costs while profiled, read here without asking the
    /// engine (`/server_profile`).
    node_costs: Arc<crate::node::NodeCosts>,
    /// The IPC segment when one exists -- the network thread reads the audio
    /// taps from here (`/bus_tapStream`) without an engine round-trip.
    segment: Option<Arc<Segment>>,
    /// Where the device's sample axis sits on the wall clock, published by a
    /// backend with a device callback and unknown otherwise. See
    /// `server::device_epoch`.
    device_epoch: Published,
    /// How fast the device runs, measured by whatever processes the blocks
    /// for one and unknown otherwise. See `server::device_rate`.
    device_rate: Published,
    /// How long a sound takes from the engine to the ear and from the
    /// microphone to the engine. See `server::latency`.
    latency: Latency,
}

pub fn engine_pair(sample_rate: f32, channels: usize) -> (Engine, EngineHandle) {
    engine_pair_with_workers(sample_rate, channels, 0)
}

/// Default bus counts (scsynth `-a`/`-c`), used by the simple constructors and
/// the NRT renderer. The live server can override them with `--audio-buses`/
/// `--control-buses`; both are configured resources with no cap in the code.
pub const DEFAULT_AUDIO_BUSES: usize = NUM_AUDIO_BUSES;
pub const DEFAULT_CONTROL_BUSES: usize = NUM_CONTROL_BUSES;

/// Like [`engine_pair`], plus a worker pool of `workers` DSP threads
/// for parallel groups (`/group_parallel`). `workers == 0` is fully sequential
/// -- identical behavior and output either way (stages are bit-identical to
/// sequential execution by construction).
pub fn engine_pair_with_workers(
    sample_rate: f32,
    channels: usize,
    workers: usize,
) -> (Engine, EngineHandle) {
    engine_pair_full(
        sample_rate,
        channels,
        workers,
        None,
        DEFAULT_AUDIO_BUSES,
        DEFAULT_CONTROL_BUSES,
        Limits::default(),
    )
}

/// Full form: with an IPC segment, the control buses live *inside the
/// segment* (clients on the other side write the very atomics `InCtl`
/// reads) and the engine mirrors its sample clock into it every block.
pub fn engine_pair_full(
    sample_rate: f32,
    channels: usize,
    workers: usize,
    ipc: Option<Arc<Segment>>,
    audio_buses: usize,
    control_buses: usize,
    limits: Limits,
) -> (Engine, EngineHandle) {
    engine_pair_of(EngineSpec {
        sample_rate,
        channels,
        workers,
        ipc,
        audio_buses,
        control_buses,
        limits,
        after: None,
    })
}

/// What an engine is made with.
pub struct EngineSpec {
    pub sample_rate: f32,
    pub channels: usize,
    /// DSP threads for the parallel groups; `0` is sequential.
    pub workers: usize,
    /// The shared segment its control buses, clocks and taps live in.
    pub ipc: Option<Arc<Segment>>,
    pub audio_buses: usize,
    pub control_buses: usize,
    pub limits: Limits,
    /// The engine this one takes the place of.
    pub after: Option<After>,
}

/// **What an engine that takes another's place goes on from**
/// ([`EngineHandle::after`]): the time the other had counted, its load table
/// and its random generators. Everything else an engine holds -- its nodes,
/// its schedule, its buffers -- is its own, and whoever holds the server
/// gives it again.
#[derive(Clone)]
pub struct After {
    /// The seconds it had processed. The clock goes on in **time**: at
    /// another rate the count is another number for the same instant, so
    /// `samples / rate` never jumps for whoever reads it.
    seconds: f64,
    meters: Arc<Meters>,
    generators: Arc<Generators>,
}

impl After {
    /// Where the clock of an engine at `sample_rate` starts: the block at or
    /// after the instant the other stopped, so time never goes back.
    fn samples(&self, sample_rate: f32) -> u64 {
        let samples = self.seconds * f64::from(sample_rate);
        // under a millionth of a sample is the division's rounding
        let blocks = (samples / BLOCK_SIZE as f64 - 1e-6).ceil().max(0.0);
        blocks as u64 * BLOCK_SIZE as u64
    }
}

/// **An engine of the shape `was` has, which nothing processes**: what a
/// server goes on over where there is no device to open. It is kept beside its
/// handle until another takes its place.
pub fn idle_pair(was: &EngineHandle, after: After) -> (Engine, EngineHandle) {
    engine_pair_of(EngineSpec {
        sample_rate: was.sample_rate,
        channels: was.channels,
        workers: 0,
        ipc: was.segment().cloned(),
        audio_buses: was.audio_buses,
        control_buses: was.control_buses().len(),
        limits: was.limits,
        after: Some(after),
    })
}

/// The engine `spec` describes, and its handle.
pub fn engine_pair_of(spec: EngineSpec) -> (Engine, EngineHandle) {
    let EngineSpec {
        sample_rate,
        channels,
        workers,
        ipc,
        audio_buses,
        control_buses,
        limits,
        after,
    } = spec;
    let limits = limits.clamped();
    // No ceiling: how many buses there are is a configured resource, and what
    // it costs is memory plus the per-block write checks (`tests/bus_scale.rs`
    // measures both). The floor is the hardware channels, which are buses.
    let audio_buses = audio_buses.max(channels.max(1));
    assert!(channels > 0 && channels <= audio_buses);
    let (cmd_tx, cmd_rx) = RingBuffer::new(CMD_FIFO_CAPACITY.max(limits.max_nodes));
    let (garbage_tx, garbage_rx) = RingBuffer::new(GARBAGE_FIFO_CAPACITY.max(2 * limits.max_nodes));
    let (events_tx, events_rx) = RingBuffer::new(EVENT_FIFO_CAPACITY.max(2 * limits.max_nodes));
    let (reply_tx, reply_rx) = RingBuffer::new(REPLY_FIFO_CAPACITY);
    let counters = Arc::new(Counters {
        synths: AtomicU32::new(0),
        ugens: AtomicU32::new(0),
        // The root group exists before the first tick publishes counts.
        groups: AtomicU32::new(1),
        avg_cpu: AtomicU32::new(0),
        peak_cpu: AtomicU32::new(0),
        late_blocks: AtomicU32::new(0),
        output_xruns: AtomicU32::new(0),
        input_xruns: AtomicU32::new(0),
        output_lost: AtomicBool::new(false),
        input_lost: AtomicBool::new(false),
        device_frames: AtomicU32::new(0),
    });
    // With an IPC segment the control buses live inside it, so their count is
    // whatever the segment was created with (read back from its header).
    let now = after.as_ref().map_or(0, |after| after.samples(sample_rate));
    let control_buses = match &ipc {
        Some(segment) => {
            // the counter first: a peer that reads the rate on both sides of
            // it never divides one engine's samples by the other's rate
            segment.clock().store(now, Ordering::Release);
            segment.set_sample_rate(sample_rate as f64);
            segment.control_buses()
        }
        None => ControlBuses::new(control_buses),
    };
    let meters = match &after {
        Some(after) => after.meters.after(workers),
        None => Meters::new(workers),
    };
    let sample_clock = Arc::new(AtomicU64::new(now));
    // A transport has not run in the time before this engine: its clock
    // starts at zero whatever the device's starts at.
    let transport_clocks: Arc<[TransportClocks]> = (0..limits.transports)
        .map(|_| TransportClocks::stood(now))
        .collect();
    if let Some(segment) = &ipc {
        segment.set_transports(limits.transports);
    }
    let mut tree = NodeTree::with_capacity(limits.max_nodes);
    tree.set_transports(limits.transports);
    let node_costs = Arc::clone(tree.costs());
    let tap_buses = vec![-1i32; ipc.as_ref().map_or(0, |s| s.taps())];
    let segment = ipc.clone();
    let generators = match after {
        Some(after) => after.generators,
        None => Generators::seeded(clausters_core::math::rng::entropy_seed()),
    };
    let latency = Latency::default();
    let engine = Engine {
        generators: Arc::clone(&generators),
        sample_rate,
        level_release: level_release(sample_rate),
        levelled: vec![false; audio_buses],
        channels,
        tree,
        pool: WorkerPool::new(workers, &meters),
        buses: Buses::with_event_buses(control_buses.clone(), audio_buses, limits.event_buses),
        buffers: empty_pool_with(limits.max_buffers),
        input_channels: 0,
        input_rx: None,
        input_read: 0,
        input_slack: (usize::MAX, 0),
        latency: latency.clone(),
        now,
        transports: (0..limits.transports)
            .map(|_| TransportState::stood(now))
            .collect(),
        released: Vec::with_capacity(SCHED_CAPACITY),
        transport_clocks: Arc::clone(&transport_clocks),
        cursor: 0,
        sched: Vec::with_capacity(SCHED_CAPACITY),
        sample_clock: Arc::clone(&sample_clock),
        ipc,
        tap_buses,
        publishes_time: true,
        cmd_rx,
        garbage_tx,
        pending_garbage: Vec::with_capacity(PENDING_GARBAGE_CAPACITY),
        events_tx,
        reply_tx,
        counters: Arc::clone(&counters),
        meters: Arc::clone(&meters),
        callback: Default::default(),
        #[cfg(not(target_arch = "wasm32"))]
        avg_cpu: 0.0,
    };
    let handle = EngineHandle {
        sample_rate,
        channels,
        audio_buses,
        input_channels: 0,
        limits,
        cmd_tx,
        garbage_rx,
        events_rx,
        reply_rx,
        control_buses,
        sample_clock,
        transport_clocks,
        counters,
        meters,
        node_costs,
        segment,
        generators,
        device_epoch: Published::default(),
        device_rate: Published::default(),
        latency,
    };
    (engine, handle)
}

impl Engine {
    pub fn sample_rate(&self) -> f32 {
        self.sample_rate
    }

    /// **A device callback about to fill `frames` frames begins**: the longest
    /// one is kept, and its blocks are late once together they have taken more
    /// than it lasts. Arithmetic and one relaxed atomic max: safe on the audio
    /// thread.
    pub fn note_device_callback(&self, frames: usize) {
        let span = (frames as f64 / f64::from(self.sample_rate) * 1e9) as u64;
        self.callback.set((span, 0));
        self.pool.begin(span);
        self.counters
            .device_frames
            .fetch_max(frames.min(u32::MAX as usize) as u32, Ordering::Relaxed);
    }

    /// **Puts the parallel groups under a deadline, or takes them off it**:
    /// [`Dispatch::Deadline`] for a driver a device's callback paces, which
    /// forks a stage only while the callback's load asks for it;
    /// [`Dispatch::Throughput`], the default, for a render. Either way the
    /// samples are the same (`docs/parallel.md`, "Determinism").
    pub fn set_dispatch(&mut self, mode: Dispatch) {
        let period = BLOCK_SIZE as f64 / self.sample_rate as f64 * 1e9;
        self.pool.set_dispatch(mode, period as u64);
    }

    /// **The device's callback is answered**: the parallel groups' workers
    /// park now rather than spinning into the idle time before the next
    /// callback. One relaxed store: safe on the audio thread.
    pub fn end_device_callback(&self) {
        self.pool.rest();
    }

    /// The parallel groups' worker pool, for what reads how it dispatches.
    pub fn workers(&self) -> &WorkerPool {
        &self.pool
    }

    pub fn channels(&self) -> usize {
        self.channels
    }

    /// Samples processed so far: the counter [`EngineHandle::current_samples`]
    /// mirrors, read on the thread that advances it.
    pub fn processed_samples(&self) -> u64 {
        self.now
    }

    /// How many transports this engine has (`--transports`).
    pub fn transports(&self) -> usize {
        self.transports.len()
    }

    /// The device sample **at the cursor** -- where inside the current block
    /// the engine is standing, rather than at its first sample.
    ///
    /// A locate arrives inside a timed bundle and lands on an exact sample, so
    /// anchoring it at the block's start would put the transport up to a block
    /// away from where the client asked. Same reason `frozen_total` is
    /// credited at the sample a transport flips rather than a block at a
    /// time. Outside the block-cut loop the cursor is 0 and this is the
    /// block's start.
    fn device_here(&self) -> u64 {
        self.now + self.cursor as u64
    }

    /// Wires live hardware input to this engine: `channels` interleaved
    /// input channels arrive through `rx`, filled every block into audio buses
    /// `channels..channels + input_channels` (scsynth's convention: outputs
    /// first, then inputs). Call once, before the engine starts processing. The
    /// producer end lives in the cpal input callback.
    pub fn attach_input(&mut self, channels: usize, rx: Consumer<f32>) {
        self.input_channels = channels;
        self.input_rx = Some(rx);
    }

    /// Creates the input ring, attaches its consumer to this engine, and hands
    /// back the producer to push interleaved frames -- the test-side counterpart
    /// of the cpal input stream. `capacity` is in samples (channels * frames).
    pub fn input_ring(&mut self, channels: usize, capacity: usize) -> Producer<f32> {
        let (tx, rx) = RingBuffer::new(capacity.max(1));
        self.attach_input(channels, rx);
        tx
    }

    /// Drains one block's worth of interleaved input frames into the hardware
    /// input buses. An underrun (producer behind) reads as silence for the
    /// missing samples -- never a stall. RT-safe: ring pops and bus writes only.
    fn fill_input_buses(&mut self) {
        let Some(rx) = &mut self.input_rx else { return };
        let ich = self.input_channels;
        if ich == 0 {
            return;
        }
        // whole frames only: a frame read in halves would leave every one
        // after it with its channels crossed
        let ready = rx.slots() / ich;
        let whole = ready.min(BLOCK_SIZE);
        if whole > 0 {
            self.latency.read_at(self.now, self.input_read);
            self.input_read += whole as u64;
        }
        self.input_slack.0 = self.input_slack.0.min(ready - whole);
        for f in 0..BLOCK_SIZE {
            for ch in 0..ich {
                let s = if f < whole {
                    rx.pop().unwrap_or(0.0)
                } else {
                    0.0
                };
                // The output buses are `0..channels`; inputs follow them.
                // `audio_mut` is sound here: single-threaded at block start,
                // before the parallel stage scheduler runs.
                unsafe {
                    self.buses.audio_mut(self.channels + ch)[f] = s;
                }
            }
        }
        self.trim_input();
    }

    /// Once a second, drops what has stood in the input ring all that second
    /// past one device callback's worth. A stall leaves the ring fuller for
    /// good, and every input after it later by as much; one callback's worth
    /// is kept, since the two streams' callbacks come in either order.
    fn trim_input(&mut self) {
        self.input_slack.1 += 1;
        if self.input_slack.1 * BLOCK_SIZE < self.sample_rate as usize {
            return;
        }
        let keep = self.counters.device_frames.load(Ordering::Relaxed) as usize;
        let excess = self.input_slack.0.saturating_sub(keep.max(BLOCK_SIZE));
        if let Some(rx) = &mut self.input_rx
            && excess >= BLOCK_SIZE
        {
            for _ in 0..excess * self.input_channels {
                let _ = rx.pop();
            }
            self.input_read += excess as u64;
        }
        self.input_slack = (usize::MAX, 0);
    }

    /// Stops this engine publishing **time** into the segment -- the clocks,
    /// the taps and the per-bus levels (see `publishes_time`).
    ///
    /// What it keeps publishing is the samples and the control buses, which
    /// are the data plane proper: state a peer reads and writes, rather than a
    /// report of where a device is.
    pub fn silence_time_publication(&mut self) {
        self.publishes_time = false;
    }

    /// Applies what has arrived **without advancing time**: the two steps
    /// [`Self::process_block`] begins with, and none of the rest.
    ///
    /// A pulled driver needs this because a command can only take effect
    /// through the FIFO -- installing a buffer is `Cmd::SetBuffer`, so a
    /// `/buffer_alloc` that has completed on the NRT side is still not in the
    /// pool until the engine drains. In real time the next block does that a
    /// millisecond later and nobody notices; a driver whose clock only moves
    /// during an operation (`server::nrtsession`) would otherwise have to
    /// process a block it does not want in order to load a buffer, which is
    /// exactly the clock it is defined as not having.
    ///
    /// Same RT discipline as `process_block`: no allocation, no locking. It
    /// is safe to call from the audio thread, and nothing there needs to.
    pub fn drain(&mut self) {
        self.drain_commands();
        self.flush_pending_garbage();
    }

    /// Processes one block. `out` is interleaved and its length must be
    /// `BLOCK_SIZE * channels`. Runs on the audio thread: does not allocate.
    ///
    /// Immediate commands apply at the block start; scheduled bundles whose
    /// time falls inside this block execute at their exact sample, splitting
    /// the processing into slices around each event (late ones at offset 0).
    pub fn process_block(&mut self, out: &mut [f32]) {
        debug_assert_eq!(out.len(), BLOCK_SIZE * self.channels);
        // CPU meter start. The stamp is RT-safe on the platforms we target:
        // `clock_gettime(CLOCK_MONOTONIC)` through the vDSO -- no allocation,
        // no lock, no kernel trap. On wasm32 there is no monotonic clock, so
        // the stamp is inert and both this meter and `/server_load` read 0
        // there (`server::meters`).
        let meter_start = crate::server::meters::stamp();
        // The last block's events go before this one's commands write any.
        self.buses.events_mut().clear();
        let phase = stamp();
        self.drain_commands();
        self.land_loop_cues();
        self.freeze_shut();
        self.meters
            .add_phase(Phase::Commands, phase.elapsed_nanos());
        self.flush_pending_garbage();

        self.buses.clear_audio();
        // Live input: fill the input buses after clearing, before any node
        // runs, so `In` reads this block's captured samples.
        self.fill_input_buses();
        let block_start = self.now;
        let block_end = block_start + BLOCK_SIZE as u64;
        // The block is cut by the union of every queue: a transport entry is
        // projected onto the device axis with its transport's frozen total
        // known at this instant, and a stopped transport can never reach its
        // own queue.
        let mut offset = 0usize;
        // Where inside this block each transport's current frozen run began,
        // if it is stopped. Frozen time is credited **at the sample the
        // transport flips**, not a whole block at a time: a stop and a resume
        // both land mid-block, and crediting a flat `BLOCK_SIZE` whenever the
        // transport happened to be stopped at the boundary loses (stop offset
        // - resume offset) samples on every cycle, an error that accumulates
        // without bound. Crediting at the flip also keeps `frozen_total`
        // correct *during* the block, which is what the transport-queue
        // projection below reads.
        for t in &mut self.transports {
            t.frozen_from = if t.rolling { None } else { Some(0) };
        }
        while let Some((due_time, due)) = self.next_due(block_start, offset, block_end) {
            let at = due_time.saturating_sub(block_start) as usize;
            if at > offset {
                self.process_slice_metered(offset, at - offset);
                offset = at;
            }
            self.cursor = offset;
            self.settle_frozen(offset);
            let phase = stamp();
            match due {
                Due::Edge(k, edge) => self.cross_edge(k, edge, offset),
                Due::Transport(k) => self.apply_due_bundle(Some(k), offset),
                Due::EventLane(k) => self.apply_due_lane(k),
                Due::Device => self.apply_due_bundle(None, offset),
            }
            self.meters
                .add_phase(Phase::Commands, phase.elapsed_nanos());
        }
        self.cursor = 0;
        self.process_slice_metered(offset, BLOCK_SIZE - offset);
        // The block ends with a transport still stopped: credit the tail.
        for t in &mut self.transports {
            if let Some(from) = t.frozen_from.take() {
                t.frozen_total += (BLOCK_SIZE - from) as u64;
            }
        }

        #[cfg(all(
            any(feature = "plugin-clap", feature = "plugin-vst3"),
            target_os = "linux"
        ))]
        self.tree.finish_block();
        // Buses 0..channels are the hardware outputs.
        for (f, frame) in out.chunks_exact_mut(self.channels).enumerate() {
            for (ch, s) in frame.iter_mut().enumerate() {
                *s = self.buses.audio(ch)[f];
            }
        }

        self.cue_transports();
        let phase = stamp();
        self.publish_block(block_end);
        self.meters.add_phase(Phase::Publish, phase.elapsed_nanos());
        for k in 0..self.transports.len() {
            if std::mem::take(&mut self.transports[k].ended) {
                self.push_garbage(Garbage::TransportEnded { transport: k });
            }
            if std::mem::take(&mut self.transports[k].jumped) {
                self.push_garbage(Garbage::TransportJumped { transport: k });
            }
            if let Some(rolling) = self.transports[k].ran.take() {
                self.push_garbage(Garbage::TransportRan {
                    transport: k,
                    rolling,
                });
            }
        }
        self.store_counters();
        self.apply_done_actions();
        self.drain_replies();
        self.meter_block(meter_start);
    }

    /// What cuts the block next, and at which device sample: the earliest of
    /// the device queue, every rolling transport's queue, and every
    /// transport's edge, each taken only inside `block_end`.
    fn next_due(&self, block_start: u64, offset: usize, block_end: u64) -> Option<(u64, Due)> {
        let device_due = self.sched.first().map(|b| b.time);
        // The earliest entry of any rolling transport's queue. A
        // transport entry's device time only exists while it rolls: a
        // stopped transport can never reach it. Read afresh on every
        // iteration, because a bundle applied below may have carried a
        // `TransportRun` -- a stop scheduled mid-block freezes that queue
        // from that sample on, which is the wanted behaviour. Ties between
        // transports go to the lower id.
        let transport_due = self
            .transports
            .iter()
            .enumerate()
            .filter_map(|(i, t)| t.bundle_due().map(|due| (i, due)))
            .min_by_key(|&(_, due)| due);
        let take_transport = match (device_due, transport_due) {
            (_, None) => false,
            (None, Some(_)) => true,
            // Ties go to the device queue: a fixed preference, because
            // cross-queue enqueue order is not recoverable at fire time
            // (a transport entry's device time is not fixed when it is
            // enqueued). Device-first is the right side, since it makes
            // an empty transport queue indistinguishable from a single
            // queue over the device axis.
            (Some(d), Some((_, t))) => t < d,
        };
        let queue_due = if take_transport {
            transport_due.map(|(_, due)| due)
        } else {
            device_due
        };
        let queue_due = queue_due.filter(|t| *t < block_end);
        // A transport's edge -- its loop's end, or its end mark -- is the
        // third thing that cuts a block, and it is cut for the same reason
        // the other two are: the wrap or the stop lands on an exact
        // sample. Cutting there is also what keeps each position *linear
        // inside every slice*, so a reader following it ramps by one per
        // sample and never has to know a loop exists.
        //
        // `<= block_end`, where a bundle is `<`: a bundle at the boundary
        // belongs to the next block, but a wrap there belongs to *this*
        // one, because the position published at the end of a block is
        // what the next block's first sample plays -- and that sample is
        // the loop's start. Reading it a block late is a playhead that
        // overshoots the loop by a block, once per pass.
        let here = block_start + offset as u64;
        let edge_due = self
            .transports
            .iter()
            .enumerate()
            .filter_map(|(i, t)| t.edge_due(here).map(|(edge, due)| ((i, edge), due)))
            .min_by_key(|&(_, due)| due)
            .filter(|&(_, due)| due <= block_end);
        // An edge ties with a bundle by yielding to it: the queues keep the
        // device-first preference they already had among themselves, and
        // an edge that stays due is taken on the next turn of the loop.
        let take_edge = match (edge_due, queue_due) {
            (None, _) => false,
            (Some(_), None) => true,
            (Some((_, w)), Some(q)) => w < q,
        };
        // **A lane entry is due when the position reaches it**, the way a
        // loop's end is: the first entry at or after where a rolling transport
        // stands, projected through its anchor. One behind the position is not
        // due -- it waits for a locate or a wrap to bring the position back.
        // It yields to an edge and to a bundle on the same sample, so a wrap
        // lands first and the entry is looked for again from the loop's start.
        let lane_due = self
            .transports
            .iter()
            .enumerate()
            .filter_map(|(i, t)| t.lane_due(here).map(|due| (i, due)))
            .min_by_key(|&(_, due)| due)
            .filter(|&(_, due)| due < block_end);
        let first = match (take_edge, edge_due, queue_due) {
            (true, Some((_, w)), _) => Some(w),
            (false, _, q) => q,
            _ => None,
        };
        if let Some((k, due)) = lane_due
            && first.is_none_or(|f| due < f)
        {
            return Some((due, Due::EventLane(k)));
        }
        if take_edge {
            return edge_due.map(|((k, edge), due)| (due, Due::Edge(k, edge)));
        }
        let due = queue_due?;
        Some(match transport_due.filter(|_| take_transport) {
            Some((k, _)) => (due, Due::Transport(k)),
            None => (due, Due::Device),
        })
    }

    /// The bundle due on sample `offset`, from `transport`'s queue or the
    /// device's, applied -- then every transport's frozen run opened or
    /// closed on that sample, since the bundle may have stopped or started
    /// one.
    fn apply_due_bundle(&mut self, transport: Option<usize>, offset: usize) {
        // Vec::remove on the pre-allocated queue: memmove, no (de)alloc.
        let mut cmds = match transport {
            Some(k) => self.transports[k].sched.remove(0).cmds,
            None => self.sched.remove(0).cmds,
        };
        for cmd in cmds.drain(..) {
            self.apply_timed(cmd);
        }
        self.push_garbage(Garbage::SpentBundle(cmds));
        self.settle_frozen(offset);
    }

    /// **A command a queue ran on its sample**: applied as any, and a
    /// transport it rolls or stops is told to the network side
    /// ([`Garbage::TransportRan`]).
    fn apply_timed(&mut self, cmd: Cmd) {
        let ran = match &cmd {
            Cmd::TransportRun { transport, .. } => Some(*transport),
            _ => None,
        };
        self.apply(cmd);
        if let Some(t) = ran.and_then(|k| self.transports.get_mut(k)) {
            t.ran = Some(t.rolling);
            t.tells_next = true;
        }
    }

    /// **What a queue ran on sample `offset` may have rolled or stopped any
    /// transport**: each frozen run is closed or opened at this exact sample,
    /// and one that goes on is credited up to it, so a stopped transport's
    /// clock stands still for what reads it inside the block.
    /// A bundle holding both a stop and a resume nets to no frozen time, which
    /// is right: they land on the same sample.
    fn settle_frozen(&mut self, offset: usize) {
        for t in &mut self.transports {
            match (t.frozen_from, t.rolling) {
                (Some(from), true) => {
                    t.frozen_total += (offset - from) as u64;
                    t.frozen_from = None;
                }
                (Some(from), false) => {
                    t.frozen_total += (offset - from) as u64;
                    t.frozen_from = Some(offset);
                }
                (None, false) => t.frozen_from = Some(offset),
                (None, true) => {}
            }
        }
    }

    /// Publishes the block that ends at `block_end`: the engine's own clocks,
    /// and -- when this engine publishes time -- the taps, the per-bus levels
    /// and the clocks of the shared segment.
    fn publish_block(&mut self, block_end: u64) {
        self.now = block_end;
        // `frozen_total` was already credited to the sample inside the
        // block-cut loop above; here the clocks are only published. The
        // position is published at the block's end like the clocks, and read
        // there too: the position at `block_end` is where the next block
        // starts playing.
        for (t, clocks) in self.transports.iter().zip(self.transport_clocks.iter()) {
            let now = t.at(block_end);
            clocks.clock.store(now.get(), Ordering::Release);
            clocks.frozen.store(t.frozen_total, Ordering::Release);
            clocks
                .position
                .store(t.position.at(now).get(), Ordering::Release);
            clocks.speed.store(t.speed.to_bits(), Ordering::Release);
            clocks.step.store(t.step as u64, Ordering::Release);
            for (word, value) in clocks.pass.iter().zip(t.pass().to_words()) {
                word.store(value, Ordering::Release);
            }
        }
        self.sample_clock.store(block_end, Ordering::Release);
        if let Some(segment) = self.ipc.as_ref().filter(|_| self.publishes_time) {
            // Audio taps first, then the clock: a reader that sees clock N
            // sees every tap sample of block N. One memcpy + one Release
            // store per active tap -- no allocation, no lock (RT-safe).
            for (i, &bus) in self.tap_buses.iter().enumerate() {
                if bus >= 0 && (bus as usize) < self.buses.audio_count() {
                    segment.tap_write(i, self.buses.audio(bus as usize));
                }
            }
            // Then the per-bus level a meter reads: this block's peak, held
            // against the decaying previous one. The hold is what makes the
            // number correct for a reader running slower than the engine -- a
            // display frame is a dozen blocks -- and the decay (rather than a
            // max the reader clears) keeps it correct for several readers of
            // the same bus at once. One pass over the block per bus, one load
            // and one relaxed store: no allocation, no lock.
            let published = self.buses.audio_count().min(segment.audio_buses());
            for (bus, levelled) in self.levelled.iter_mut().enumerate().take(published) {
                let written = self.buses.audio_written(bus);
                if !written && !*levelled {
                    continue;
                }
                let peak = if written {
                    self.buses
                        .audio(bus)
                        .iter()
                        .fold(0.0f32, |acc, s| acc.max(s.abs()))
                } else {
                    0.0
                };
                let level = peak.max(segment.level(bus) * self.level_release);
                *levelled = level > LEVEL_FLOOR;
                segment.set_level(bus, if *levelled { level } else { 0.0 });
            }
            // The transport clocks go out before the device clock, for the
            // same reason the taps do: a reader that sees device clock N has
            // seen everything block N published.
            for (i, t) in self.transports.iter().enumerate() {
                let now = t.at(block_end);
                if let Some(cell) = segment.transport_clock(i) {
                    cell.store(now.get(), Ordering::Relaxed);
                }
                if let Some(cell) = segment.transport_position(i) {
                    cell.store(t.position.at(now).get(), Ordering::Relaxed);
                }
                segment.set_transport_pass(i, t.pass());
            }
            segment.clock().store(block_end, Ordering::Release);
        }
    }

    /// The node counts `/server_status` reads.
    fn store_counters(&self) {
        self.counters
            .synths
            .store(self.tree.synth_count() as u32, Ordering::Relaxed);
        self.counters
            .ugens
            .store(self.tree.ugen_count() as u32, Ordering::Relaxed);
        self.counters
            .groups
            .store(self.tree.group_count() as u32, Ordering::Relaxed);
    }

    /// The engine's facts for this slice's UGens; the tree sets the node.
    fn server_facts(&self) -> crate::dsp::ServerFacts {
        crate::dsp::ServerFacts {
            node_id: 0,
            output_channels: self.channels as u32,
            input_channels: self.input_channels as u32,
            running_synths: self.tree.synth_count() as u32,
        }
    }

    fn apply_done_actions(&mut self) {
        // Apply the freeing done actions collected during this block's walk
        // (`PauseSelf` was applied inline in the tree). Read id + action and act
        // one at a time so the tree is never borrowed twice at once; a `free` of
        // an already-gone id (a split block can queue one twice, or two synths
        // in a group both request `FreeGroup`) is a harmless no-op.
        let n_done = self.tree.take_done_count();
        for k in 0..n_done {
            let mut sink = garbage_sink!(self);
            self.tree.apply_queued(k, &mut |f| sink.consume(f));
        }
    }

    fn drain_replies(&mut self) {
        // Drain the side-effect replies buffered this block (`SendReply`/
        // `SendTrig`/`Poll`) into the reply FIFO for the network thread to
        // turn into OSC. Disjoint field borrows: the tree walk reads the synths,
        // the producer takes the messages.
        let tree = &mut self.tree;
        let reply_tx = &mut self.reply_tx;
        let block = self.now - BLOCK_SIZE as u64;
        tree.drain_replies(&mut |mut msg| {
            if msg.kind == ReplyKind::MidiOut {
                msg.push_sample(block);
            }
            let _ = reply_tx.push(msg);
        });
    }

    /// Closes the block's CPU meter, begun at `meter_start`.
    fn meter_block(&mut self, meter_start: crate::server::meters::Stamp) {
        // CPU meter end: this block's wall time as a fraction of its real-time
        // budget (`BLOCK_SIZE / sample_rate`). Only meaningful when the caller
        // is paced by an audio device; NRT renders just measure render speed.
        // The same measurement feeds the per-role table, so the block's share
        // of `/server_load` costs no second clock read.
        let elapsed_nanos = meter_start.elapsed_nanos();
        self.meters.add(Role::Audio, 0, elapsed_nanos);
        self.pool.end_block(elapsed_nanos);
        #[cfg(not(target_arch = "wasm32"))]
        {
            let budget = BLOCK_SIZE as f64 / self.sample_rate as f64;
            let busy = (elapsed_nanos as f64 / 1e9 / budget) as f32;
            // EMA with a ~1 s time constant: alpha = block duration / 1 s.
            self.avg_cpu += (busy - self.avg_cpu) * budget as f32;
            self.counters
                .avg_cpu
                .store(self.avg_cpu.to_bits(), Ordering::Relaxed);
            // Non-negative floats order like their bit patterns: a bitwise
            // `fetch_max` is a float max.
            self.counters
                .peak_cpu
                .fetch_max(busy.to_bits(), Ordering::Relaxed);
            // **A block is late once its callback has run out**, which is when
            // the device is left waiting: one slow block of many is taken up by
            // the others. A block no driver named a callback for has its own
            // budget alone.
            let (span, spent) = self.callback.get();
            let late = if span > 0 {
                self.callback.set((span, spent + elapsed_nanos));
                spent + elapsed_nanos > span
            } else {
                busy > 1.0
            };
            if late {
                self.counters.late_blocks.fetch_add(1, Ordering::Relaxed);
            }
        }
    }

    /// [`process_slice`](Self::process_slice), accounted to
    /// [`Phase::Nodes`].
    fn process_slice_metered(&mut self, offset: usize, frames: usize) {
        let phase = stamp();
        self.process_slice(offset, frames);
        self.meters.add_phase(Phase::Nodes, phase.elapsed_nanos());
    }

    /// Runs the node tree over `offset..offset+frames` of the current block.
    fn process_slice(&mut self, offset: usize, frames: usize) {
        if frames == 0 {
            return;
        }
        // Where every transport stands at this slice's **first** frame. The
        // block is cut at every loop wrap, so each position advances by
        // exactly one per sample for the whole slice and a UGen reading it
        // only has to ramp -- no wrap arithmetic, and nothing needs to know the
        // loop points but the engine. The tree hands each governed subtree
        // its own transport's row; everything else reads transport 0's.
        let device = self.now + offset as u64;
        for (i, t) in self.transports.iter().enumerate() {
            self.tree.set_plugin_tempo(i, t.bpm);
            self.tree.set_transport_view(
                i,
                Self::view_of(t, device, t.loop_cue.as_ref().map(|(span, _)| span.clone())),
            );
        }
        let ctx = ProcessCtx {
            // The two agree at the engine boundary: a node runs at the engine
            // rate, and the per-UGen rate is derived inside the synth.
            sample_rate: self.sample_rate,
            full_sample_rate: self.sample_rate,
            buses: &self.buses,
            buffers: &self.buffers,
            local_buffers: &[],
            offset,
            frames,
            transport: self.tree.transport_view(0),
            server: self.server_facts(),
        };
        #[cfg(all(
            any(feature = "plugin-clap", feature = "plugin-vst3"),
            target_os = "linux"
        ))]
        self.tree.prepare_slice(&ctx);
        self.tree.process(&ctx, &self.pool);
    }

    fn push_garbage(&mut self, garbage: Garbage) {
        let mut sink = garbage_sink!(self);
        sink.push(garbage);
    }

    /// **A loop or a chain asked of `transport`**, `span` the jump ahead of it.
    ///
    /// **A rolling transport over disk readers cues the change**: its readers
    /// read the new loop's frames first, and it is put in place once they hold
    /// them. Anything else takes it at once.
    fn set_loop(&mut self, transport: usize, here: u64, span: Option<Range<u64>>, chain: Chain) {
        let Some(t) = self.transports.get(transport) else {
            return self.free_chain(chain);
        };
        let cued = t.rolling
            && t.looping != span
            && t.group.is_some_and(|g| {
                let view = Self::view_of(t, here, Some(span.clone()));
                self.tree.looped_subtree(g, &view).is_some()
            });
        let t = &mut self.transports[transport];
        let cue = std::mem::take(&mut t.chain_cue);
        let was = if cued {
            t.loop_cue = Some((span, 0));
            t.chain_cue = chain;
            Chain::default()
        } else {
            t.loop_cue = None;
            Self::put_loop(t, here, span, chain)
        };
        self.free_chain(cue);
        self.free_chain(was);
    }

    fn drain_commands(&mut self) {
        while let Ok(cmd) = self.cmd_rx.pop() {
            self.apply(cmd);
        }
    }

    /// Applies one command. Called when draining the FIFO at block start and
    /// when a scheduled bundle fires mid-block.
    fn apply(&mut self, cmd: Cmd) {
        // Classified here rather than in the arm below because the garbage
        // sink borrows three of our fields for the whole `match`, and the
        // classification wants `&self`. A discriminant test per command.
        let governed = match &cmd {
            Cmd::Schedule { cmds, .. } => self.governing_transport(cmds),
            _ => None,
        };
        let here = self.device_here();
        if let Cmd::SetCompensation(plan) = &cmd {
            let late = plan.heard_late(self.channels) as u64;
            for t in &mut self.transports {
                t.late = late;
            }
        }
        {
            let mut sink = garbage_sink!(self);
            let Some(cmd) = apply_to_tree(&mut self.tree, &self.buses, &mut sink, cmd, self.cursor)
            else {
                return;
            };
            match cmd {
                Cmd::BusEvent { bus, event } => {
                    self.buses.events_mut().write(bus, self.cursor, event);
                }
                Cmd::PluginTempo { transport, bpm } => {
                    if let Some(t) = self.transports.get_mut(transport)
                        && bpm.is_finite()
                        && bpm > 0.0
                    {
                        t.bpm = bpm;
                    }
                }
                Cmd::TransportRun { transport, rolling } => {
                    let Some(t) = self.transports.get_mut(transport) else {
                        return;
                    };
                    // With a ramp, a stop only starts the stopping phase and
                    // the freeze is an edge of the block; a play during one
                    // calls it off, and the group never froze.
                    // **A stop releases what the lanes are sounding**, as a
                    // DAW's stop sends its note-offs: a voice is not a reader,
                    // and one frozen with its note held would sound again,
                    // mid-release, wherever the next play starts. The notes
                    // live where the transport does not freeze them, so their
                    // releases ring out.
                    if !rolling && t.rolling && t.stopping.is_none() {
                        self.tree.release_transport_notes(transport, self.cursor);
                        if let Some(group) = t.group {
                            self.tree.release_notes(Some(group), None, self.cursor);
                        }
                        take_releases(&mut t.sched, &mut self.released, None);
                    }
                    let flipped = if rolling { t.play(here) } else { t.stop(here) };
                    if std::mem::take(&mut t.tells_next) {
                        t.ran = Some(rolling);
                    }
                    if flipped && let Some(group) = t.group.filter(|_| !t.open) {
                        self.tree.set_paused(group, !rolling);
                        if rolling {
                            // **Playback comes back where the transport is, not
                            // where it stopped.** The subtree saw none of the
                            // time that passed, so every smoother in it still
                            // holds the value the music ended on while the
                            // curves driving them have long since moved --
                            // see `SynthNode::resume`.
                            self.tree.resume_subtree(group);
                        }
                    }
                }
                Cmd::TransportGroup { transport, id } => {
                    let Some(t) = self.transports.get_mut(transport) else {
                        return;
                    };
                    // Thaw whatever it governed before letting it go, and
                    // freeze the new one if it is already stopped.
                    if let Some(previous) = t.group.take() {
                        self.tree.set_paused(previous, false);
                        self.tree.set_governing(previous, None);
                    }
                    if id >= 0 && self.tree.set_governing(id, Some(transport)) {
                        t.group = Some(id);
                        if !t.rolling && !t.open {
                            self.tree.set_paused(id, true);
                        }
                    }
                }
                Cmd::TransportFollow { transport, id } => {
                    let Some(t) = self.transports.get_mut(transport) else {
                        return;
                    };
                    if let Some(previous) = t.follow.take() {
                        self.tree.set_following(previous, None);
                    }
                    if id >= 0 && self.tree.set_following(id, Some(transport)) {
                        t.follow = Some(id);
                    }
                }
                Cmd::TransportCue { transport } => {
                    // A cue asked again waits afresh; the next block's end
                    // runs it.
                    if let Some(t) = self.transports.get_mut(transport) {
                        t.cue = Some(0);
                    }
                }
                Cmd::TransportOpen { transport, open } => {
                    let Some(t) = self.transports.get_mut(transport) else {
                        return;
                    };
                    if t.open == open {
                        return;
                    }
                    t.open = open;
                    let level = if open { 1.0 } else { 0.0 };
                    t.opened = t.opened.toward(here, level, t.fade_len);
                    if t.rolling {
                        return;
                    }
                    let frozen = !std::mem::replace(&mut t.shutting, !open);
                    if let (true, true, Some(group)) = (open, frozen, t.group) {
                        self.tree.reset_subtree(group);
                        self.tree.set_paused(group, false);
                    }
                }
                Cmd::TransportReset { transport } => {
                    // open, what it governs never stopped, and its tails rang
                    if let Some(t) = self.transports.get_mut(transport).filter(|t| !t.open) {
                        t.reset = t.stopping.is_some();
                        if let (false, Some(group)) = (t.rolling, t.group) {
                            self.tree.reset_subtree(group);
                        }
                    }
                }
                Cmd::TransportLocate {
                    transport,
                    position,
                } => {
                    // One store, at the sample the locate lands on: the
                    // position is anchored rather than accumulated, so this
                    // is the whole of a seek on the audio thread.
                    // During a stopping phase the locate is where the
                    // position rests once it freezes: the ramp goes on
                    // fading what was playing.
                    if let Some(t) = self.transports.get_mut(transport) {
                        match t.stopping.as_mut() {
                            Some(stopping) => stopping.back = Some(position),
                            None => {
                                t.put_at(position, t.at(here));
                                // standing, what the delays hold was played
                                // from where it stood before
                                if !t.rolling
                                    && let Some(group) = t.group
                                {
                                    self.tree.silence_compensation(group);
                                }
                            }
                        }
                        self.tree.release_transport_notes(transport, self.cursor);
                        if let Some(group) = t.group {
                            self.tree.release_notes(Some(group), None, self.cursor);
                        }
                        // **A jump releases what the lanes were sounding**, as
                        // a DAW does: those notes belong where the position was.
                        take_releases(&mut t.sched, &mut self.released, None);
                    }
                }
                Cmd::TransportRecount {
                    transport,
                    speed,
                    span,
                    mark,
                } => {
                    if let Some(t) = self.transports.get_mut(transport) {
                        t.recount(here, speed, span.filter(|s| s.start < s.end), mark);
                        // counted on the old one, it is no pass of this
                        for chain in [&mut t.chain, &mut t.chain_cue] {
                            let was = std::mem::take(chain);
                            if !was.is_empty() {
                                sink.push(Garbage::FreedChain(was));
                            }
                        }
                    }
                }
                Cmd::TransportLoop { transport, span } => {
                    let span = span.filter(|s| s.start < s.end);
                    self.set_loop(transport, here, span, Chain::default());
                }
                Cmd::TransportChain { transport, chain } => {
                    let span = self.transports.get(transport).and_then(|t| {
                        let at = t.position.at(t.at(here)).get();
                        chain.jump(chain.step_of(t.step, at, t.rolling))
                    });
                    self.set_loop(transport, here, span, chain);
                }
                Cmd::TransportEnd { transport, mark } => {
                    if let Some(t) = self.transports.get_mut(transport) {
                        t.end = mark;
                    }
                }
                Cmd::TransportFade { transport, samples } => {
                    // The next stop and play take it; one already ramping
                    // keeps the line it started on.
                    if let Some(t) = self.transports.get_mut(transport) {
                        t.fade_len = samples;
                    }
                }
                Cmd::Seed(seed) => self.generators.reseed(seed),
                Cmd::SetBuffer { index, buffer } => {
                    if let Some(slot) = self.buffers.get_mut(index) {
                        if let Some(old) = std::mem::replace(slot, buffer) {
                            sink.push(Garbage::FreedBuffer(old));
                        }
                    } else if let Some(buffer) = buffer {
                        // Out-of-range index (the network thread validates,
                        // so this is belt and braces): ship it back.
                        sink.push(Garbage::FreedBuffer(buffer));
                    }
                }
                Cmd::SetControlBus { index, value } => {
                    self.buses.control.set(index, value);
                }
                Cmd::SetTap { tap, bus } => {
                    // Out-of-range indices were rejected on the network side.
                    if let Some(slot) = self.tap_buses.get_mut(tap) {
                        let previous = *slot;
                        *slot = bus;
                        // Publish the inverse in the segment, so a reader looks
                        // the bus up instead of being told a ring index. One
                        // relaxed-path store each, no allocation (RT-safe).
                        if let Some(segment) = &self.ipc {
                            if previous >= 0 {
                                segment.set_tap_of_bus(previous as usize, None);
                            }
                            if bus >= 0 {
                                segment.set_tap_of_bus(bus as usize, Some(tap));
                            }
                        }
                    }
                }
                Cmd::Schedule { time, cmds } => {
                    if let Some(t) = governed.and_then(|k| self.transports.get_mut(k)) {
                        // The stamp arrives on the device axis (the network
                        // thread built it against the device clock); convert
                        // here, once, where the frozen total is known.
                        let at = t.at(time);
                        if t.sched.len() == t.sched.capacity() {
                            sink.push(Garbage::RejectedBundle(cmds));
                        } else {
                            // Sorted insert, after equal times, exactly as the
                            // device queue does.
                            let pos = t.sched.partition_point(|b| b.time <= at);
                            t.sched.insert(
                                pos,
                                ScheduledBundleT {
                                    time: at,
                                    cmds,
                                    lane: None,
                                },
                            );
                        }
                    } else if self.sched.len() == self.sched.capacity() {
                        sink.push(Garbage::RejectedBundle(cmds));
                    } else {
                        let pos = self.sched.partition_point(|b| b.time <= time);
                        self.sched.insert(pos, ScheduledBundle { time, cmds });
                    }
                }
                Cmd::ClearSched { only } => {
                    // `drain` keeps the queue's capacity (no dealloc here); each
                    // bundle's heap is freed on the network side.
                    //
                    // A bare `/sched_clear` drops *every* pending bundle, the
                    // transports' included: a governed one left behind would
                    // fire on the next resume with nothing left to explain
                    // it. Asked for one transport, only its queue goes.
                    if only.is_none() {
                        for bundle in self.sched.drain(..) {
                            sink.push(Garbage::SpentBundle(bundle.cmds));
                        }
                    }
                    // A lane's releases are the server's and stay: dropping one
                    // would leave its note sounding for good.
                    for (i, t) in self.transports.iter_mut().enumerate() {
                        if only.is_none_or(|k| k == i) {
                            let mut j = 0;
                            while j < t.sched.len() {
                                if t.sched[j].lane.is_some() {
                                    j += 1;
                                } else {
                                    let bundle = t.sched.remove(j);
                                    sink.push(Garbage::SpentBundle(bundle.cmds));
                                }
                            }
                        }
                    }
                }
                Cmd::EventLaneEntry {
                    transport,
                    position,
                    tag,
                    start,
                    release,
                    length,
                } => {
                    let Some(t) = self.transports.get_mut(transport) else {
                        sink.push(Garbage::EventLaneSpent {
                            tag,
                            start,
                            release,
                            fired: false,
                        });
                        return;
                    };
                    if t.lanes.len() == t.lanes.capacity() {
                        sink.push(Garbage::EventLaneSpent {
                            tag,
                            start,
                            release,
                            fired: false,
                        });
                    } else {
                        let pos = t.lanes.partition_point(|e| e.position <= position);
                        t.lanes.insert(
                            pos,
                            EventLaneEntryT {
                                position,
                                tag,
                                start,
                                release,
                                length,
                            },
                        );
                    }
                }
                Cmd::ClearLane {
                    transport,
                    lane,
                    release,
                } => {
                    self.tree.release_notes(None, Some(lane), self.cursor);
                    if let Some(t) = self.transports.get_mut(transport) {
                        let mut j = 0;
                        while j < t.lanes.len() {
                            if t.lanes[j].tag.lane == lane {
                                let entry = t.lanes.remove(j);
                                sink.push(Garbage::EventLaneSpent {
                                    tag: entry.tag,
                                    start: entry.start,
                                    release: entry.release,
                                    fired: false,
                                });
                            } else {
                                j += 1;
                            }
                        }
                        if release {
                            take_releases(&mut t.sched, &mut self.released, Some(lane));
                        }
                    }
                }
                // Named rather than left to a `_`, so the compiler still
                // refuses a `Cmd` variant that neither this match nor
                // `apply_to_tree` handles -- a wildcard here would turn that
                // omission into a panic on the audio thread.
                Cmd::SetCompensation(_)
                | Cmd::PluginEvent { .. }
                | Cmd::NodeEvent { .. }
                | Cmd::VoiceMap { .. }
                | Cmd::RestartSynth { .. }
                | Cmd::AddSynth { .. }
                | Cmd::AddGroup { .. }
                | Cmd::FreeNode { .. }
                | Cmd::FreeAllInGroup { .. }
                | Cmd::DeepFreeGroup { .. }
                | Cmd::RunNode { .. }
                | Cmd::MoveNode { .. }
                | Cmd::SetControl { .. }
                | Cmd::MapControl { .. }
                | Cmd::SetUsage { .. }
                | Cmd::SetGroupParallel { .. }
                | Cmd::UGenCommand { .. } => {
                    debug_assert!(false, "apply_to_tree returned a node command");
                }
            }
        }
        self.run_released();
    }

    /// Runs the lane releases a locate or a cleared lane took off a clock
    /// queue, each bundle's shell leaving through the garbage FIFO.
    fn run_released(&mut self) {
        if self.released.is_empty() {
            return;
        }
        // Taken out and put back rather than drained in place, since running
        // a command needs `&mut self`; neither step allocates.
        let mut released = std::mem::take(&mut self.released);
        for mut bundle in released.drain(..) {
            for cmd in bundle.cmds.drain(..) {
                self.apply(cmd);
            }
            self.push_garbage(Garbage::SpentBundle(bundle.cmds));
        }
        self.released = released;
    }

    fn flush_pending_garbage(&mut self) {
        while let Some(g) = self.pending_garbage.pop() {
            if let Err(PushError::Full(g)) = self.garbage_tx.push(g) {
                self.pending_garbage.push(g);
                break;
            }
        }
    }
}

/// The node-tree half of [`Engine::apply`] -- every command whose only engine
/// state is the tree itself, which is twelve of the nineteen.
///
/// A free function taking the things it touches, rather than a method:
/// `sink` borrows three of the engine's fields for the whole match, so a
/// `&mut self` helper could not coexist with it. Returns the command back when
/// it is not one of these, so the caller matches the remaining seven and no
/// command is classified twice.
#[inline]
fn apply_to_tree(
    tree: &mut NodeTree,
    buses: &Buses,
    sink: &mut GarbageSink,
    cmd: Cmd,
    offset: usize,
) -> Option<Cmd> {
    match cmd {
        Cmd::SetCompensation(plan) => {
            if let Some(old) = tree.set_compensation(plan) {
                sink.push(Garbage::RetiredCompensation(old));
            }
        }
        Cmd::VoiceMap { id, slot, index } => {
            if let Some(node) = tree.synth_mut(id) {
                node.voice_map(slot, index);
            }
        }
        Cmd::NodeEvent { id, mut event } => {
            event.offset = offset as u32;
            tree.note_event(id, &event);
        }
        Cmd::PluginEvent {
            id,
            generation,
            source,
            mut event,
        } => {
            if let Some(node) = tree.synth_mut(id)
                && node.incarnation() == generation
            {
                event.offset = offset as u32;
                node.plugin_event(source, event);
            }
        }
        Cmd::RestartSynth {
            id,
            expected,
            synth,
        } => {
            sink.push(Garbage::RetiredSynth(
                tree.replace_synth(id, expected, synth),
            ));
        }
        Cmd::AddSynth {
            id,
            target,
            action,
            mut synth,
            usage,
        } => {
            // Every add path funnels here, so this is the one place a
            // synth learns its id (arithmetic only -- RT-safe). See
            // `SynthNode::set_node_id`.
            synth.set_node_id(id);
            match tree.insert(
                id,
                NodeKind::Synth { node: synth, usage },
                target,
                action,
                &mut |f| sink.consume(f),
            ) {
                Ok(parent_id) => sink.started(id, parent_id, false),
                Err((kind, why)) => sink.rejected(id, kind, why),
            }
        }
        Cmd::SetUsage { id, usage } => tree.set_usage(id, usage),
        Cmd::SetGroupParallel { id, parallel } => {
            // Unknown or non-group IDs are ignored, like /node_set.
            let _ = tree.set_parallel(id, parallel);
        }
        Cmd::AddGroup {
            id,
            target,
            action,
            group,
        } => {
            match tree.insert(id, NodeKind::Group(group), target, action, &mut |f| {
                sink.consume(f)
            }) {
                Ok(parent_id) => sink.started(id, parent_id, true),
                Err((kind, why)) => sink.rejected(id, kind, why),
            }
        }
        Cmd::FreeNode { id } => {
            // Unknown IDs are silently ignored here; the network
            // thread already replied /fail where it could tell.
            tree.free(id, &mut |f| sink.consume(f));
        }
        Cmd::FreeAllInGroup { id } => {
            tree.free_all(id, &mut |f| sink.consume(f));
        }
        Cmd::DeepFreeGroup { id } => {
            tree.deep_free(id, &mut |f| sink.consume(f));
        }
        Cmd::RunNode { id, run } => {
            tree.set_paused(id, !run);
        }
        Cmd::MoveNode { id, target, place } => {
            tree.move_node(id, target, place);
        }
        Cmd::SetControl { id, index, value } => {
            if let Some(synth) = tree.synth_mut(id) {
                synth.set_control(index, value);
            }
        }
        Cmd::MapControl {
            id,
            index,
            bus,
            audio,
        } => {
            if let Some(synth) = tree.synth_mut(id) {
                // **What a control bus gives as its map is undone is what the
                // control stays at**, which is what `/synth_get` answers: a
                // synth that ran no block since the bus changed has not read
                // it. One undone at once was told it already.
                if bus < 0
                    && let Some((_, was)) = synth.control_state(index as usize)
                    && was.bus >= 0
                    && !was.audio
                {
                    synth.set_control(index, buses.control_value(was.bus as usize));
                }
                synth.map_control(index, bus, audio);
            }
        }
        Cmd::UGenCommand {
            id,
            ugen_index,
            command,
        } => {
            if let Some(synth) = tree.synth_mut(id) {
                synth.ugen_command(ugen_index, &command);
            }
        }
        other => return Some(other),
    }
    None
}

/// **What an engine publishes, read without its handle**
/// ([`EngineHandle::reading`]): shared atomics, so a read never waits and
/// never reaches the audio thread.
#[derive(Clone)]
pub struct EngineReading {
    control_buses: ControlBuses,
    sample_clock: Arc<AtomicU64>,
    transport_clocks: Arc<[TransportClocks]>,
    sample_rate: f32,
    segment: Option<Arc<Segment>>,
}

impl EngineReading {
    /// **The newest samples of audio bus `bus`**, `out.len()` of them, and
    /// where they end in its stream; `None` for a bus nobody asked the engine
    /// to record (`/bus_tap`), or an engine with no segment.
    pub fn audio(&self, bus: usize, out: &mut [f32]) -> Option<u64> {
        let segment = self.segment.as_ref()?;
        segment.tap_read_latest(segment.tap_of_bus(bus)?, out)
    }

    /// The most samples one [`Self::audio`] answers: half a ring, past which
    /// a read races the engine round it.
    pub fn audio_window(&self) -> usize {
        self.segment.as_ref().map_or(0, |s| s.tap_frames() / 2)
    }

    /// Audio bus `bus`'s level, its last block's peak.
    pub fn level(&self, bus: usize) -> f32 {
        self.segment.as_ref().map_or(0.0, |s| s.level(bus))
    }

    /// Control bus `index`'s value, `0.0` past the table.
    pub fn control(&self, index: usize) -> f32 {
        self.control_buses.get(index)
    }

    /// Samples processed so far, as of the last completed block.
    pub fn current_samples(&self) -> u64 {
        self.sample_clock.load(Ordering::Relaxed)
    }

    /// Where transport `transport` stands, as of the last completed block;
    /// 0 past the table.
    pub fn transport_position(&self, transport: usize) -> u64 {
        self.transport_clocks
            .get(transport)
            .map_or(0, |c| c.position.load(Ordering::Relaxed))
    }

    /// Transport `transport`'s clock, position and pass as of the last
    /// completed block, read together: what a play cursor carried on between
    /// blocks is placed by. `None` past the table.
    pub fn transport_reading(&self, transport: usize) -> Option<TransportReading> {
        let c = self.transport_clocks.get(transport)?;
        let read = || TransportReading {
            clock: c.clock.load(Ordering::Acquire),
            position: c.position.load(Ordering::Acquire),
            pass: TransportPass::from_words(c.pass.each_ref().map(|w| w.load(Ordering::Acquire))),
            speed: c.speed(),
        };
        // **One block's**: they are words of their own, and one published
        // between two of them is told by reading them again
        let mut last = read();
        for _ in 0..8 {
            let again = read();
            if again == last {
                break;
            }
            last = again;
        }
        Some(last)
    }

    /// The step transport `transport` is in of the chain it plays, for
    /// [`Chain::step_of`].
    pub fn transport_step(&self, transport: usize) -> usize {
        (self.transport_clocks.get(transport))
            .map_or(0, |c| c.step.load(Ordering::Acquire) as usize)
    }

    /// The engine's rate.
    pub fn sample_rate(&self) -> f32 {
        self.sample_rate
    }
}

impl EngineHandle {
    /// **What an engine taking this one's place goes on from**, read once
    /// this one has stopped being processed ([`EngineSpec::after`]).
    pub fn after(&self) -> After {
        After {
            seconds: self.current_samples() as f64 / f64::from(self.sample_rate),
            meters: Arc::clone(&self.meters),
            generators: Arc::clone(&self.generators),
        }
    }

    /// Enqueues a command. Returns it back if the FIFO is full so the caller
    /// can retry or report failure.
    // A command is as wide as a synth's stage mask (`Cmd::AddSynth`), which
    // the audio thread keeps in the node it makes; boxed, it would be freed
    // there.
    #[allow(clippy::result_large_err)]
    pub fn send(&mut self, cmd: Cmd) -> Result<(), Cmd> {
        self.cmd_tx.push(cmd).map_err(|PushError::Full(c)| c)
    }

    /// Publishes a complete off-thread command batch with one release store.
    /// Failure returns every command: routing and its compensation plan cannot
    /// be split by a full FIFO or observed halfway through publication.
    pub fn send_batch(&mut self, cmds: Vec<Cmd>) -> Result<(), Vec<Cmd>> {
        match self.cmd_tx.write_chunk_uninit(cmds.len()) {
            Ok(chunk) => {
                chunk.fill_from_iter(cmds);
                Ok(())
            }
            Err(_) => Err(cmds),
        }
    }

    /// Pops one item of garbage, if any. The caller drops it (we are on the
    /// network thread) and may use the ID for bookkeeping.
    pub fn pop_garbage(&mut self) -> Option<Garbage> {
        self.garbage_rx.pop().ok()
    }

    /// Pops one node lifecycle event, if any.
    pub fn pop_event(&mut self) -> Option<NodeEvent> {
        self.events_rx.pop().ok()
    }

    /// Pops one side-effect reply message (`SendReply`/`SendTrig`/`Poll`),
    /// if any. The network thread turns each into an OSC reply / console line.
    pub fn pop_reply(&mut self) -> Option<ReplyMsg> {
        self.reply_rx.pop().ok()
    }

    /// Drops everything the audio thread discarded. Returns how many items
    /// were collected.
    pub fn collect_garbage(&mut self) -> usize {
        let mut n = 0;
        while let Some(g) = self.pop_garbage() {
            if let Garbage::RejectedSynth { id, why, .. } | Garbage::RejectedGroup { id, why, .. } =
                &g
            {
                report_rejected(*id, *why, "engine");
            }
            drop(g);
            n += 1;
        }
        n
    }

    /// Control buses are shared atomics: `/bus_set`/`/bus_get` are served right
    /// here on the network thread, no command round-trip.
    pub fn control_buses(&self) -> &ControlBuses {
        &self.control_buses
    }

    /// **What the engine publishes, readable from any thread** without this
    /// handle: its control buses, its sample clock, each transport's position
    /// and the audio buses it records. What a window drawing the engine's meters and playheads
    /// holds, where the handle itself is its owner's.
    pub fn reading(&self) -> EngineReading {
        EngineReading {
            control_buses: self.control_buses.clone(),
            sample_clock: Arc::clone(&self.sample_clock),
            transport_clocks: Arc::clone(&self.transport_clocks),
            sample_rate: self.sample_rate,
            segment: self.segment.clone(),
        }
    }

    /// The IPC segment when one exists. The audio taps are read from here
    /// (`/bus_tapStream` snapshots), like the control buses: shared memory, no
    /// engine round-trip.
    pub fn segment(&self) -> Option<&Arc<Segment>> {
        self.segment.as_ref()
    }

    /// The engine's stream clock: samples processed so far, published once
    /// per block. Timetag->sample conversion anchors on this.
    pub fn current_samples(&self) -> u64 {
        self.sample_clock.load(Ordering::Relaxed)
    }

    /// Where the device's sample axis sits on the wall clock: the shared
    /// estimate a device callback publishes and the network thread places
    /// wall-clock timetags with.
    pub fn device_epoch(&self) -> &Published {
        &self.device_epoch
    }

    /// **How fast the device runs**, in hertz: the card's own rate against
    /// the system's clock, a little off [`Self::sample_rate`], which the
    /// engine computes at and every conversion goes by. That one until it is
    /// measured, and where no device is.
    pub fn actual_sample_rate(&self) -> f64 {
        (self.device_rate.get()).unwrap_or_else(|| f64::from(self.sample_rate))
    }

    /// **What measures it** ([`Self::actual_sample_rate`]), for whoever hands
    /// the engine's blocks to a device.
    pub fn rate_meter(&self) -> crate::server::device_rate::RateMeter {
        crate::server::device_rate::RateMeter::new(
            f64::from(self.sample_rate),
            self.device_rate.clone(),
        )
    }

    /// How long a sound takes out to the device and back in through its
    /// input, as the two callbacks and the engine state it.
    pub fn latency(&self) -> &Latency {
        &self.latency
    }

    /// How many transports the engine has (`--transports`).
    pub fn transports(&self) -> usize {
        self.transport_clocks.len()
    }

    /// Transport `transport`'s clock as of the last completed block; 0 past
    /// the table.
    pub fn current_transport_samples(&self, transport: usize) -> u64 {
        self.transport_clocks
            .get(transport)
            .map_or(0, |c| c.clock.load(Ordering::Relaxed))
    }

    /// Where transport `transport` stands, as of the last completed block.
    /// Unlike the two clocks this one jumps: a locate moves it and a loop
    /// wraps it. 0 past the table.
    pub fn current_transport_position(&self, transport: usize) -> u64 {
        self.transport_clocks
            .get(transport)
            .map_or(0, |c| c.position.load(Ordering::Relaxed))
    }

    /// Total samples transport `transport` has spent stopped, as of the last
    /// completed block -- the whole of the device <-> transport axis
    /// conversion. 0 past the table.
    pub fn current_frozen_total(&self, transport: usize) -> u64 {
        self.transport_clocks
            .get(transport)
            .map_or(0, |c| c.frozen.load(Ordering::Relaxed))
    }

    /// The per-role load table, for `/server_load`.
    pub fn meters(&self) -> &Arc<Meters> {
        &self.meters
    }

    /// The engine's random generators: what the synths built for this
    /// engine draw from, and the seed in force ([`Generators::seed`]).
    pub fn generators(&self) -> &Arc<Generators> {
        &self.generators
    }

    /// The per-synth cost table, for `/server_profile`.
    pub fn node_costs(&self) -> &Arc<crate::node::NodeCosts> {
        &self.node_costs
    }

    pub fn counters(&self) -> &Counters {
        &self.counters
    }

    /// The counters, shared with whoever has to read them after this
    /// handle has moved (the translator reads the device callback length).
    pub fn shared_counters(&self) -> Arc<Counters> {
        Arc::clone(&self.counters)
    }
}
