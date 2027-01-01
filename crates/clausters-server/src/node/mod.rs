//! Node tree: groups and synths with their execution order.
//!
//! Everything here runs on the audio thread, so the tree is fully
//! pre-allocated: a fixed slab of [`MAX_NODES`] slots plus pre-reserved child
//! lists (inserts are rejected when a list is at capacity, never grown).
//! Slot 0 is the root group (node ID 0), which always exists and cannot be
//! freed or moved. Freed nodes are handed to a caller-provided sink, which
//! must route them to the garbage FIFO -- nothing heap-allocated is dropped
//! here.

use std::cell::UnsafeCell;
use std::sync::atomic::{AtomicI32, AtomicU8, AtomicU32, AtomicUsize, Ordering};

mod costs;
mod index;
pub mod midi_out;
pub mod voices;

use crate::dsp::{DoneAction, NodeRequest, ProcessCtx, ReplyMsg, Stage, StageMask, TransportCtx};
use crate::server::workers::WorkerPool;
pub use costs::{NodeCost, NodeCosts};
use index::IdIndex;

/// The done-queue codes of a UGen's requests on other nodes, above every
/// done action's.
const REQUEST_FREE: u8 = 0xF0;
const REQUEST_RUN: u8 = 0xF1;
const REQUEST_PAUSE: u8 = 0xF2;

/// What the tree processes. Implemented by `synthdef::instance::UGenSynth`
/// and, in the F fork, by `FaustSynth` -- both built off the audio thread
/// and shipped in as `Box<dyn SynthNode>`.
pub trait SynthNode: Send {
    /// Processes one block. Output happens through `Out` UGens writing to the
    /// buses in `ctx`. Runs on the audio thread: must not allocate, lock or
    /// do I/O.
    fn process(&mut self, ctx: &mut ProcessCtx);
    /// **Settles what its controls move before it plays**, off the audio
    /// thread and offline: a plugin's latency. Answers the instance that
    /// plays it from here on, when it is another.
    #[cfg(all(
        any(feature = "plugin-clap", feature = "plugin-vst3"),
        target_os = "linux"
    ))]
    fn settle(&mut self) -> Option<std::sync::Arc<crate::plugin::PluginAdmin>> {
        None
    }
    /// Prepare a slice, including a frozen slice, without writing shared buses.
    fn prepare_slice(&mut self, _ctx: &ProcessCtx, _active: bool) {}
    /// Publish completed block staging after all DSP workers have joined.
    fn finish_block(&mut self) {}
    /// A native event arriving at the engine's exact current sample offset.
    fn plugin_event(&mut self, _source: u128, _event: clausters_core::wire::plugin_shm::Event) {}
    /// Whether this node reads notes -- a plugin or a `Voices` node: the tree
    /// lists it so a lane's or a transport's notes can be released on it.
    fn reads_notes(&self) -> bool {
        false
    }
    /// **An event addressed to this node** (`Cmd::NodeEvent`), at its
    /// `offset` in the block: played as one read from its event bus.
    /// Runs on the audio thread -- allocation-free. Default: ignored.
    fn note_event(&mut self, _event: &crate::dsp::events::BusEvent) {}
    /// Release the notes lane `lane` started -- or, with `None`, every note
    /// held, whoever started it: the node is under a group its transport
    /// froze -- at `offset` in the block.
    fn release_notes(&mut self, _lane: Option<i32>, _offset: usize) {}
    /// Release the notes the lanes of `transport` started, at `offset`.
    fn release_transport_notes(&mut self, _transport: usize, _offset: usize) {}
    /// One entry of a `Voices` node's voice map (`/voices_map`). Default:
    /// ignored -- only a `Voices` node has one.
    fn voice_map(&mut self, _slot: voices::VoiceSlot, _index: Option<u32>) {}
    /// Governing transport tempo, kept separate from the UGen transport surface.
    fn plugin_tempo(&mut self, _bpm: f64) {}
    fn incarnation(&self) -> u64 {
        0
    }
    /// Current writable controls and mappings, without allocation.
    fn control_state(&self, _index: usize) -> Option<(f32, ControlMap)> {
        None
    }
    /// The value of control `index` the processor behind this node was last
    /// told, for one told of changes alone: a plugin.
    fn told(&self, _index: usize) -> Option<f32> {
        None
    }
    /// Restore controls from the actual processor at the replacement boundary.
    fn restore_controls_from(&mut self, _prior: &dyn SynthNode) {}
    /// Unknown indices must be ignored, like scsynth.
    fn set_control(&mut self, index: u32, value: f32);
    /// Maps control `index` to a bus read at the start of every block:
    /// `/node_map` (a control bus, `audio = false`) or `/node_mapAudio` (an audio bus
    /// sampled at control rate, `audio = true`). `bus < 0` removes the
    /// mapping. Unknown indices are ignored, like scsynth. A later
    /// [`set_control`](Self::set_control) on the same index clears the mapping.
    fn map_control(&mut self, index: u32, bus: i32, audio: bool);
    /// How many UGens this synth contributes to `/server_status.reply`.
    fn ugen_count(&self) -> usize;
    /// The maximum done action returned by any of this synth's UGens
    /// The requests this synth's UGens make of other nodes for the block just
    /// processed (`Free`, `Pause`), handed to `sink`. Default: none.
    fn node_requests(&self, _sink: &mut dyn FnMut(NodeRequest)) {}

    fn done_action(&self) -> DoneAction {
        DoneAction::None
    }
    /// Routes a `/node_ugenCmd` payload to the UGen at `index`. Out-of-range indices
    /// are ignored. The default has no addressable UGens (e.g. a Faust synth is
    /// one opaque block). Runs on the audio thread -- allocation-free.
    fn ugen_command(&mut self, _index: u32, _cmd: &crate::dsp::UGenCmd) {}

    /// Intrinsic latency of this synth in samples -- the sum of its UGens'
    /// intrinsic latencies: how far its output lags its input by
    /// construction, e.g. a partitioned convolver's partition length.
    /// Consumed by the general server compensation plan for admitted automatic
    /// bus paths. Authored musical delays must not report this latency.
    fn latency(&self) -> usize {
        0
    }

    /// **The transport rolled again**: hand every UGen its
    /// [`resume`](crate::dsp::UGen::resume), which is where a smoother forgets
    /// the value it was holding when the transport stopped. Called only on the
    /// subtree the transport governs, and only when it thaws. Default:
    /// ignored (a Faust synth's smoothing is its own and not reachable from
    /// here). Runs on the audio thread -- allocation-free.
    fn resume(&mut self) {}

    /// **A cue of the transport standing over this synth**
    /// (`Cmd::TransportCue`): a synth that streams from disk runs one standing
    /// block, so its readers fill their rings where the transport stands,
    /// and answers whether they hold it. `None` for a synth that streams
    /// nothing, which is not run: a cue moves nothing but the readers.
    /// Runs on the audio thread -- allocation-free.
    fn cue(&mut self, _ctx: &mut crate::dsp::ProcessCtx) -> Option<bool> {
        None
    }

    /// **Whether this synth's disk readers hold the reading a loop change
    /// asks for** (`transport.pending_looping`): `None` for a synth that
    /// streams nothing. Asks each reader ([`UGen::looped`]) and runs nothing.
    /// RT-safe.
    ///
    /// [`UGen::looped`]: crate::dsp::UGen::looped
    fn looped(&self, transport: &crate::dsp::TransportCtx) -> Option<bool> {
        let _ = transport;
        None
    }

    /// **The synth starts again on its own memory** -- what a `Voices` node
    /// does to a voice it hands to a new note: every piece of signal state
    /// back to where a fresh instance's first block finds it (each UGen's
    /// [`reset`](crate::dsp::UGen::reset), Faust's `instanceClear`), while
    /// its controls and their bus maps stay as set. Runs on the audio thread
    /// -- allocation-free. A native plugin is asked to clear its own on its
    /// thread. Default: nothing to reset.
    fn reset(&mut self) {}

    /// Tells the synth its node id, once, when the engine inserts it into the
    /// tree (every path funnels there: OSC, NRT scores, graphdef and MIDI
    /// voices, direct embedding). `UGenSynth` forwards it to its UGens -- the
    /// consumer is `FFT`'s hop-phase stagger. Runs on the audio thread --
    /// must stay allocation-free. Default: ignored (e.g. a Faust synth).
    fn set_node_id(&mut self, _id: i32) {}

    /// Whether this synth contains any side-effect UGen (`SendReply`/`SendTrig`/
    /// `Poll`). The tree enqueues such synths for the after-block reply
    /// drain. Default: no reply UGens.
    fn has_replies(&self) -> bool {
        false
    }

    /// Drains the reply messages this synth's UGens buffered during the block
    /// into `sink`, each stamped with `node_id`. Runs on the audio thread after
    /// the block -- allocation-free. Default: nothing to drain.
    fn drain_replies(&mut self, _node_id: i32, _sink: &mut dyn FnMut(ReplyMsg)) {}
}

/// One control's bus mapping (`/node_map`/`/node_mapAudio`), stored per synth parallel
/// to its controls. `bus < 0` is unmapped; `audio` selects the audio-bus
/// space (sampled at control rate, one frame per block) over the control-bus
/// space. The synth applies live mappings at the start of every block.
#[derive(Clone, Copy)]
pub struct ControlMap {
    pub bus: i32,
    pub audio: bool,
}

impl ControlMap {
    pub const UNMAPPED: Self = Self {
        bus: -1,
        audio: false,
    };
}

/// Default capacity of the node slab (scsynth's `-n`). The live server sizes
/// its tree at boot from `--max-nodes` (see [`NodeTree::with_capacity`]); this
/// is the fallback for [`NodeTree::new`], the NRT renderer and tests.
pub const MAX_NODES: usize = 8192;
/// Default pre-reserved child capacity of non-root groups (`--max-graph-children`).
pub const MAX_GROUP_CHILDREN: usize = 512;
/// Root node ID, like scsynth.
pub const ROOT_NODE_ID: i32 = 0;

const ROOT_SLOT: usize = 0;
const NO_PARENT: usize = usize::MAX;

/// Where to insert a new node, with the same numbering as scsynth's
/// `addAction` argument.
#[derive(Clone, Copy, Debug)]
pub enum AddAction {
    /// 0: first child of the target group.
    Head,
    /// 1: last child of the target group.
    Tail,
    /// 2: just before the target node, same parent.
    Before,
    /// 3: just after the target node, same parent.
    After,
    /// 4: take the target node's place; the target (and its subtree) is freed.
    Replace,
}

impl AddAction {
    pub fn from_i32(v: i32) -> Option<Self> {
        match v {
            0 => Some(Self::Head),
            1 => Some(Self::Tail),
            2 => Some(Self::Before),
            3 => Some(Self::After),
            4 => Some(Self::Replace),
            _ => None,
        }
    }
}

/// Where to move an existing node. `Before`/`After` place it relative to a
/// sibling (`/node_before`, `/node_after`); `Head`/`Tail` place it as the first/last
/// child of a group (`/group_head`, `/group_tail`) -- for those two the `target` is the
/// destination **group** itself, not a sibling. `/node_order` uses all four.
#[derive(Clone, Copy, Debug)]
pub enum Place {
    Before,
    After,
    Head,
    Tail,
}

/// Why `NodeTree::insert` refused a node.
///
/// The three causes the one message used to lump together are not the same
/// kind of event, and a log that cannot tell them apart makes an ordinary race
/// read as a fault: a node **scheduled** against a group that is freed before
/// it lands is what re-cueing a pass looks like from here, and dropping it is
/// the right answer rather than a failure. The rest are the caller's mistakes
/// or a real limit reached.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reject {
    /// A node already lives under this id (or it is the root's).
    DuplicateId,
    /// The target is not in the tree. Ordinary for a timed bundle whose target
    /// was freed inside the emission headroom, which is why it is the one this
    /// enum exists to name.
    TargetGone,
    /// No free slot in the node table.
    TableFull,
    /// The target of a head/tail insert is a synth, not a group.
    TargetNotAGroup,
    /// The parent group cannot hold another child.
    GroupFull,
    /// The root group has no siblings and cannot be replaced.
    TargetIsRoot,
}

impl Reject {
    /// The reason, as the log and the `/fail` write it.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::DuplicateId => "the id is already a node",
            Self::TargetGone => "the target is gone",
            Self::TableFull => "the node table is full",
            Self::TargetNotAGroup => "the target is not a group",
            Self::GroupFull => "the target group is full",
            Self::TargetIsRoot => "the target is the root group",
        }
    }

    /// Whether this is somebody's mistake rather than a race the protocol
    /// allows. A vanished target is the second: the client aimed at a live
    /// group and the free won, which is exactly what stopping a pass does.
    pub fn is_fault(self) -> bool {
        !matches!(self, Self::TargetGone)
    }
}

// A synth's stage mask is most of its size (`StageMask`) and read on the audio thread every block a parallel group runs; boxed,
// it would be freed on the audio thread with its node.
#[allow(clippy::large_enum_variant)]
pub enum NodeKind {
    Synth {
        node: Box<dyn SynthNode>,
        /// Bus usage analyzed by the network thread at build time:
        /// the parallel scheduler partitions stages from this.
        usage: StageMask,
    },
    Group(Group),
}

pub struct Group {
    /// Slot indices of the children, in execution order. Pre-allocated; the
    /// tree rejects inserts that would grow it.
    pub children: Vec<usize>,
    /// `/group_parallel`: children run in dependency stages on the worker
    /// pool instead of strictly in order.
    pub parallel: bool,
    /// Which of the groups its id has named this is ([`Birth`]).
    pub serial: u64,
}

/// **Which node this is, of those its id has named.** An id is given again as
/// soon as its node is freed, while the old one is still on its way out of the
/// audio thread, so what comes back about a node says which it was. A synth is
/// told by where it lives, which no other has while it does; a group, by the
/// serial it was made with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Birth {
    Synth(usize),
    Group(u64),
}

impl Birth {
    pub fn of_synth(synth: &dyn SynthNode) -> Self {
        Birth::Synth(std::ptr::from_ref(synth).cast::<()>().addr())
    }

    pub fn of_group(group: &Group) -> Self {
        Birth::Group(group.serial)
    }
}

impl Group {
    /// A non-root group with the **default** child capacity
    /// ([`MAX_GROUP_CHILDREN`]), for tests and for callers that genuinely want
    /// the default rather than a configured one.
    ///
    /// Not public: every caller that has a [`crate::dsp::Limits`] must go
    /// through [`Group::with_capacity`] with its `max_group_children`, and a
    /// constructor that silently answers 512 makes forgetting that invisible --
    /// the group simply rejects the 513th child, and only a client watching for
    /// the rejection notices. The live server (`osc::translate`) and the
    /// offline renderer both pass their configured limit.
    #[cfg(test)]
    pub(crate) fn new() -> Self {
        Self::with_capacity(MAX_GROUP_CHILDREN)
    }

    /// A non-root group pre-reserving `capacity` child slots. Inserts past it
    /// are rejected, never grown (growth would allocate on the audio thread).
    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            children: Vec::with_capacity(capacity.max(1)),
            parallel: false,
            serial: 0,
        }
    }
}

/// A node leaving the tree, reported through the free sink. Carries the
/// parent's node ID for `/node_end` notifications.
pub enum FreedNode {
    Synth {
        id: i32,
        parent_id: i32,
        synth: Box<dyn SynthNode>,
        /// What it cost while profiled (`NodeCosts`).
        cost: NodeCost,
    },
    Group {
        id: i32,
        parent_id: i32,
        group: Group,
    },
}

/// An ancestor whose **presence in the tree has already been established** --
/// see [`NodeTree::is_under`].
///
/// It carries the id and not a slot index, which is the whole finding behind
/// it: the walk up the parent links compares *ids*, so an index would be
/// carried and never read. What the repeated lookup actually bought was one
/// bit -- that the ancestor is in the tree at all -- for a full scan of the
/// slots, once per question.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Anchor(i32);

/// How far a walk of the live tree is along a plan: the first row the next
/// planned node may have, and the late nodes met.
#[derive(Default)]
struct Found {
    next: usize,
    late: usize,
}

struct NodeSlot {
    id: i32,
    parent: usize,
    kind: NodeKind,
    /// Paused by `DoneAction::PauseSelf`, a `FreeSelfPause{Prev,Next}`, or
    /// `/node_run 0`: the node stays in the tree and keeps its state but is skipped
    /// during processing (silent). A paused **group** skips its whole subtree.
    /// Cleared by `/node_run 1` (or `FreeSelfResumeNext` on the next sibling).
    paused: bool,
    /// The transport this group is bound to, or [`NO_TRANSPORT`]. Every node
    /// under it reads that transport's [`TransportCtx`] -- the nearest tagged
    /// ancestor wins -- and a node under none reads transport 0's.
    transport: u16,
    /// Whether that binding **governs** the group (`/transport_group`: frozen
    /// with the transport, and its timed bundles on the transport's queue) or
    /// only has it **follow** the transport (`/transport_follow`: its nodes
    /// read it and nothing more).
    governs: bool,
}

/// A slot no transport governs.
const NO_TRANSPORT: u16 = u16::MAX;

impl Default for NodeTree {
    fn default() -> Self {
        Self::new()
    }
}

// SAFETY: the `UnsafeCell`s in `slots` are only accessed concurrently
// during `process`, where the stage scheduler hands **disjoint
// subtrees** to the workers -- each slot is reached by exactly one thread
// per slice. Every other method takes `&mut self`.
unsafe impl Sync for NodeTree {}

pub struct NodeTree {
    compensation: Option<Box<crate::dsp::compensation::Plan>>,
    compensation_valid: bool,
    slots: Vec<UnsafeCell<Option<NodeSlot>>>,
    /// Which slot each live id is in, kept beside the slab by every write
    /// that fills or empties a slot ([`Self::find`]).
    index: IdIndex,
    /// Pre-allocated stack for the depth-first processing traversal.
    dfs_stack: Vec<usize>,
    /// Pre-allocated stack for recursive frees: (slot, parent node ID at the
    /// time of unlinking -- the parent slot may already be gone by then).
    free_stack: Vec<(usize, i32)>,
    synth_count: usize,
    group_count: usize,
    ugen_count: usize,
    /// Lock-free queue of nodes that finished this block with a freeing/relative
    /// done action (everything but `None`/`PauseSelf`); `done_actions` is the
    /// parallel action code per entry, applied by `apply_done_action` in the
    /// drain. `PauseSelf` is applied inline, not queued.
    done_nodes: Vec<AtomicI32>,
    done_actions: Vec<AtomicU8>,
    done_count: AtomicUsize,
    /// Lock-free queue of slot indices whose synth buffered reply messages this
    /// block (`SendReply`/`SendTrig`/`Poll`). Written during the walk (like
    /// `done_nodes`, so the parallel workers can push while holding their slot)
    /// and drained after it by [`Self::drain_replies`]. Slot indices, not node
    /// IDs, so the drain reaches the synth without a linear lookup.
    reply_slots: Vec<AtomicUsize>,
    reply_count: AtomicUsize,
    /// What each transport looks like in the slice being processed, indexed by
    /// transport. Sized once by [`Self::set_transports`] and written by the
    /// engine before every slice ([`Self::set_transport_view`]); the walk hands
    /// a governed subtree its own row.
    transport_views: Vec<TransportCtx>,
    plugin_tempos: Vec<f64>,
    plugin_nodes: Vec<usize>,
    /// The slots whose node reads notes ([`SynthNode::reads_notes`]): where a
    /// lane's or a transport's notes are released.
    note_nodes: Vec<usize>,
    /// What each synth costs while profiled, one entry per slot; shared with
    /// the network thread, which reads it and flips the switch.
    costs: std::sync::Arc<NodeCosts>,
    /// **What each unit of a parallel group took** the last time a thread of
    /// the pool ran it, in nanoseconds, by its slot: the order the pool takes a
    /// stage in, and nothing that is heard.
    unit_costs: Vec<AtomicU32>,
}

impl NodeTree {
    /// **Installs a prepared plan** where it lands, inside a block too: what
    /// a node reads and writes is delayed one slice at a time. The delays the
    /// plan leaves as they were keep what they hold. Answers the plan it
    /// replaces, which is retired off the audio thread.
    pub fn set_compensation(
        &mut self,
        mut plan: Box<crate::dsp::compensation::Plan>,
    ) -> Option<Box<crate::dsp::compensation::Plan>> {
        if let Some(old) = &mut self.compensation {
            plan.retain_history(old);
        }
        self.compensation.replace(plan)
    }

    /// A tree with the default node-slab capacity ([`MAX_NODES`]). The live
    /// server uses [`NodeTree::with_capacity`] with its `--max-nodes`.
    pub fn new() -> Self {
        Self::with_capacity(MAX_NODES)
    }

    /// A tree whose slab holds exactly `max_nodes` nodes, root included. Every
    /// pre-allocated structure (the slab, the DFS/free stacks, the done-action
    /// queue) is sized to it once here; nothing grows on the audio thread.
    pub fn with_capacity(max_nodes: usize) -> Self {
        let max_nodes = max_nodes.max(1);
        let mut slots: Vec<UnsafeCell<Option<NodeSlot>>> =
            (0..max_nodes).map(|_| UnsafeCell::new(None)).collect();
        *slots[ROOT_SLOT].get_mut() = Some(NodeSlot {
            id: ROOT_NODE_ID,
            parent: NO_PARENT,
            kind: NodeKind::Group(Group {
                children: Vec::with_capacity(max_nodes),
                parallel: false,
                serial: 0,
            }),
            paused: false,
            transport: NO_TRANSPORT,
            governs: false,
        });
        let mut index = IdIndex::with_capacity(max_nodes);
        index.insert(ROOT_NODE_ID, ROOT_SLOT);
        Self {
            compensation: None,
            compensation_valid: false,
            slots,
            index,
            dfs_stack: Vec::with_capacity(max_nodes),
            free_stack: Vec::with_capacity(max_nodes),
            synth_count: 0,
            group_count: 1,
            ugen_count: 0,
            done_nodes: (0..max_nodes).map(|_| AtomicI32::new(0)).collect(),
            done_actions: (0..max_nodes).map(|_| AtomicU8::new(0)).collect(),
            done_count: AtomicUsize::new(0),
            reply_slots: (0..max_nodes).map(|_| AtomicUsize::new(0)).collect(),
            reply_count: AtomicUsize::new(0),
            transport_views: vec![TransportCtx::default(); 1],
            plugin_tempos: vec![120.0; 1],
            plugin_nodes: Vec::with_capacity(max_nodes),
            note_nodes: Vec::with_capacity(max_nodes),
            costs: std::sync::Arc::new(NodeCosts::new(max_nodes)),
            unit_costs: (0..max_nodes).map(|_| AtomicU32::new(0)).collect(),
        }
    }

    /// What the unit in slot `idx` took the last time the pool ran it, in
    /// nanoseconds.
    pub(crate) fn unit_cost(&self, idx: usize) -> u32 {
        self.unit_costs[idx].load(Ordering::Relaxed)
    }

    /// Keeps what the unit in slot `idx` took.
    pub(crate) fn set_unit_cost(&self, idx: usize, nanos: u64) {
        self.unit_costs[idx].store(nanos.min(u32::MAX.into()) as u32, Ordering::Relaxed);
    }

    /// The per-synth cost table (`/server_profile`).
    pub fn costs(&self) -> &std::sync::Arc<NodeCosts> {
        &self.costs
    }

    /// Sizes the per-transport views to `count` transports. At boot, off the
    /// audio thread: it allocates.
    pub fn set_transports(&mut self, count: usize) {
        self.transport_views = vec![TransportCtx::default(); count.max(1)];
        self.plugin_tempos = vec![120.0; count.max(1)];
    }

    /// Set a transport's plugin tempo without allocation.
    pub fn set_plugin_tempo(&mut self, transport: usize, bpm: f64) {
        if let Some(row) = self.plugin_tempos.get_mut(transport) {
            *row = bpm;
        }
    }
    /// Release the notes held under a group, or a lane's across the tree, on
    /// every node that reads notes.
    pub fn release_notes(&mut self, group: Option<i32>, lane: Option<i32>, offset: usize) {
        for position in 0..self.note_nodes.len() {
            let idx = self.note_nodes[position];
            let id = self.id_of(idx);
            if group.is_some_and(|group| !self.is_descendant_of(id, group)) {
                continue;
            }
            if let Some(NodeSlot {
                kind: NodeKind::Synth { node, .. },
                ..
            }) = self.slot_mut(idx)
            {
                node.release_notes(lane, offset);
                // one the walk does not reach, frozen with its group, says it
                // now or never
                if node.has_replies() {
                    self.enqueue_reply(idx);
                }
            }
        }
    }
    /// Release the notes a transport's lanes started, on every node that
    /// reads notes, governed or not.
    pub fn release_transport_notes(&mut self, transport: usize, offset: usize) {
        for position in 0..self.note_nodes.len() {
            let idx = self.note_nodes[position];
            if let Some(NodeSlot {
                kind: NodeKind::Synth { node, .. },
                ..
            }) = self.slot_mut(idx)
            {
                node.release_transport_notes(transport, offset);
                // one the walk does not reach, frozen with its group, says it
                // now or never
                if node.has_replies() {
                    self.enqueue_reply(idx);
                }
            }
        }
    }
    /// Gives `event` to node `id` as though read from its bus.
    pub fn note_event(&mut self, id: i32, event: &crate::dsp::events::BusEvent) {
        let Some(idx) = self.find(id) else { return };
        if let Some(NodeSlot {
            kind: NodeKind::Synth { node, .. },
            ..
        }) = self.slot_mut(idx)
        {
            node.note_event(event);
            if node.has_replies() {
                self.enqueue_reply(idx);
            }
        }
    }
    /// What transport `transport` looks like in the next slice. RT-safe: one
    /// store into the pre-sized table; out of range is ignored.
    #[inline]
    pub fn set_transport_view(&mut self, transport: usize, view: TransportCtx) {
        if let Some(row) = self.transport_views.get_mut(transport) {
            *row = view;
        }
    }

    /// Transport `transport`'s view in the current slice -- what a node under
    /// no governed group reads for transport 0.
    #[inline]
    pub fn transport_view(&self, transport: usize) -> TransportCtx {
        self.transport_views
            .get(transport)
            .copied()
            .unwrap_or_default()
    }

    /// Tags group `id` as governed by `transport`, or clears the tag with
    /// `None`. Returns `false` for an unknown id or a synth. RT-safe: a lookup
    /// and a store.
    pub fn set_governing(&mut self, id: i32, transport: Option<usize>) -> bool {
        self.bind_transport(id, transport, true)
    }

    /// Tags group `id` as **following** `transport` -- its nodes read it, and
    /// it neither freezes them nor routes their bundles -- or clears the tag
    /// with `None`. Returns `false` for an unknown id or a synth. RT-safe.
    pub fn set_following(&mut self, id: i32, transport: Option<usize>) -> bool {
        self.bind_transport(id, transport, false)
    }

    /// The one store behind both bindings. Clearing clears only a tag of the
    /// same kind, so unbinding one never takes the other away.
    fn bind_transport(&mut self, id: i32, transport: Option<usize>, governs: bool) -> bool {
        let Some(idx) = self.find(id) else {
            return false;
        };
        if self.group_of(idx).is_none() {
            return false;
        }
        if let Some(slot) = self.slot_mut(idx) {
            match transport {
                Some(t) => {
                    slot.transport = t as u16;
                    slot.governs = governs;
                }
                None if slot.governs == governs => slot.transport = NO_TRANSPORT,
                None => {}
            }
        }
        true
    }

    /// The transport governing `id`: the one bound to the nearest governed
    /// group above it, `id` itself included, or `None` when nothing above it
    /// is governed. A group that only follows a transport is walked past. A
    /// walk up `parent`, bounded like [`Self::is_under`], so it is safe on the
    /// audio thread.
    pub fn governing(&self, id: i32) -> Option<usize> {
        let mut idx = self.find(id)?;
        for _ in 0..=self.slots.len() {
            let slot = self.slot(idx)?;
            if slot.transport != NO_TRANSPORT && slot.governs {
                return Some(slot.transport as usize);
            }
            if slot.parent == NO_PARENT {
                return None;
            }
            idx = slot.parent;
        }
        None
    }

    pub fn synth_count(&self) -> usize {
        self.synth_count
    }

    pub fn group_count(&self) -> usize {
        self.group_count
    }

    pub fn ugen_count(&self) -> usize {
        self.ugen_count
    }

    /// Resets the finished-node queue and returns how many IDs it holds; read
    /// each with [`Self::done_node`]. Two accessors rather than a draining
    /// closure so the caller can `free` each node between reads without a
    /// second borrow of the tree. The count may exceed [`MAX_NODES`] if a
    /// split block re-queued a node -- the extra reads just miss (a `free` of an
    /// already-gone id is a no-op), so it is clamped here.
    ///
    /// Relaxed is enough: the queue is written under the parallel scheduler and
    /// drained only after the worker pool's join, whose happens-before edge
    /// publishes every store; the atomics just keep the concurrent
    /// index-reservation (`fetch_add`) race-free.
    pub fn take_done_count(&mut self) -> usize {
        self.done_count
            .swap(0, Ordering::Relaxed)
            .min(self.done_nodes.len())
    }

    /// One finished-node ID from the queue captured by [`Self::take_done_count`].
    pub fn done_node(&self, i: usize) -> i32 {
        self.done_nodes[i].load(Ordering::Relaxed)
    }

    /// The freeing action for queue entry `i` (any freeing/relative action; not
    /// `None`/`PauseSelf`, which are applied inline).
    pub fn done_action_at(&self, i: usize) -> DoneAction {
        DoneAction::from_u8(self.done_actions[i].load(Ordering::Relaxed))
    }

    /// Records a node that finished with a freeing action, for the engine to
    /// drain after the walk. Takes `&self` (interior-mutable atomics) so the
    /// concurrent workers can push while holding their slot.
    #[inline]
    fn enqueue_done(&self, id: i32, action: DoneAction) {
        let c = self.done_count.fetch_add(1, Ordering::Relaxed);
        if c < self.done_nodes.len() {
            self.done_nodes[c].store(id, Ordering::Relaxed);
            self.done_actions[c].store(action as u8, Ordering::Relaxed);
        }
    }

    /// Records a UGen's request on another node (`Free`, `Pause`) in the done
    /// queue, under a code no done action takes, for the drain to apply with
    /// them ([`Self::apply_queued`]).
    #[inline]
    fn enqueue_request(&self, request: NodeRequest) {
        let (id, code) = match request {
            NodeRequest::Free(id) => (id, REQUEST_FREE),
            NodeRequest::Run(id, true) => (id, REQUEST_RUN),
            NodeRequest::Run(id, false) => (id, REQUEST_PAUSE),
        };
        let c = self.done_count.fetch_add(1, Ordering::Relaxed);
        if c < self.done_nodes.len() {
            self.done_nodes[c].store(id, Ordering::Relaxed);
            self.done_actions[c].store(code, Ordering::Relaxed);
        }
    }

    /// Applies done-queue entry `i`: a done action on its node, or a UGen's
    /// request on the node it names.
    pub fn apply_queued(&mut self, i: usize, sink: &mut dyn FnMut(FreedNode)) {
        let id = self.done_node(i);
        match self.done_actions[i].load(Ordering::Relaxed) {
            REQUEST_FREE => {
                self.free(id, sink);
            }
            REQUEST_RUN => {
                self.set_paused(id, false);
            }
            // An effect the others are delayed for goes on running: paused,
            // what passes it by would come out early by its latency.
            REQUEST_PAUSE => {
                if !(self.compensation_valid && self.find(id).is_some_and(|idx| self.is_late(idx)))
                {
                    self.set_paused(id, true);
                }
            }
            code => self.apply_done_action(id, DoneAction::from_u8(code), sink),
        }
    }

    /// Records `slot` as having a reply-producing synth this block, for the
    /// reply drain after the walk. Same interior-mutable pattern as
    /// [`Self::enqueue_done`], so a worker can push while holding the slot. A
    /// slot may be enqueued more than once (a scheduled bundle splits the block
    /// into slices, each re-walking the tree); the drain clears the UGen buffer
    /// on the first visit, so later ones simply find nothing.
    #[inline]
    fn enqueue_reply(&self, slot: usize) {
        let c = self.reply_count.fetch_add(1, Ordering::Relaxed);
        if c < self.reply_slots.len() {
            self.reply_slots[c].store(slot, Ordering::Relaxed);
        }
    }

    /// Drains the reply messages buffered by every enqueued synth this block
    /// into `sink`, each stamped with its node ID, and resets the queue. Called
    /// once after the block's walk (after the worker pool's join publishes every
    /// store), on the audio thread. Allocation-free.
    pub fn drain_replies(&mut self, sink: &mut dyn FnMut(ReplyMsg)) {
        let n = self
            .reply_count
            .swap(0, Ordering::Relaxed)
            .min(self.reply_slots.len());
        for k in 0..n {
            let idx = self.reply_slots[k].load(Ordering::Relaxed);
            if let Some(slot) = self.slot_mut(idx) {
                let id = slot.id;
                if let NodeKind::Synth { node, .. } = &mut slot.kind {
                    node.drain_replies(id, sink);
                }
            }
        }
    }

    /// Shared view of a slot. Sound outside `process` (no concurrency);
    /// during `process` only on slots the calling thread owns.
    #[inline]
    fn slot(&self, idx: usize) -> Option<&NodeSlot> {
        unsafe { (*self.slots[idx].get()).as_ref() }
    }

    #[inline]
    fn slot_mut(&mut self, idx: usize) -> Option<&mut NodeSlot> {
        self.slots[idx].get_mut().as_mut()
    }

    #[inline]
    fn take_slot(&mut self, idx: usize) -> Option<NodeSlot> {
        let slot = self.slots[idx].get_mut().take()?;
        self.index.remove(slot.id);
        if matches!(slot.kind, NodeKind::Synth { .. }) {
            let transport = self.governing(self.id_of(slot.parent));
            if let Some(plan) = &mut self.compensation {
                plan.freed(slot.id, transport);
            }
        }
        if matches!(&slot.kind, NodeKind::Synth { node, .. } if node.incarnation() != 0)
            && let Some(position) = self.plugin_nodes.iter().position(|node| *node == idx)
        {
            self.plugin_nodes.swap_remove(position);
        }
        if matches!(&slot.kind, NodeKind::Synth { node, .. } if node.reads_notes())
            && let Some(position) = self.note_nodes.iter().position(|node| *node == idx)
        {
            self.note_nodes.swap_remove(position);
        }
        Some(slot)
    }

    /// The slot node `id` lives in, through the id index: constant time,
    /// whatever the tree holds.
    #[inline]
    fn find(&self, id: i32) -> Option<usize> {
        self.index.get(id)
    }

    fn id_of(&self, idx: usize) -> i32 {
        self.slot(idx).map_or(-1, |s| s.id)
    }

    fn group_of(&self, idx: usize) -> Option<&Group> {
        match &self.slot(idx)?.kind {
            NodeKind::Group(g) => Some(g),
            NodeKind::Synth { .. } => None,
        }
    }

    fn group_of_mut(&mut self, idx: usize) -> Option<&mut Group> {
        match &mut self.slot_mut(idx)?.kind {
            NodeKind::Group(g) => Some(g),
            NodeKind::Synth { .. } => None,
        }
    }

    /// Removes `idx` from its parent's child list.
    fn unlink(&mut self, idx: usize) {
        let Some(parent) = self.slot(idx).map(|s| s.parent) else {
            return;
        };
        if parent == NO_PARENT {
            return;
        }
        if let Some(g) = self.group_of_mut(parent)
            && let Some(pos) = g.children.iter().position(|&c| c == idx)
        {
            g.children.remove(pos);
        }
    }

    /// True if `a` is `b` or an ancestor of `b`.
    fn is_ancestor_or_self(&self, a: usize, mut b: usize) -> bool {
        loop {
            if a == b {
                return true;
            }
            match self.slot(b) {
                Some(s) if s.parent != NO_PARENT => b = s.parent,
                _ => return false,
            }
        }
    }

    /// Frees the subtree rooted at `idx` (already unlinked from its parent),
    /// reporting every node to `sink` parent-first -- the order `/node_end`
    /// notifications go out in.
    fn free_subtree(&mut self, idx: usize, parent_id: i32, sink: &mut dyn FnMut(FreedNode)) {
        debug_assert!(self.free_stack.is_empty());
        self.free_stack.push((idx, parent_id));
        while let Some((idx, parent_id)) = self.free_stack.pop() {
            let Some(slot) = self.take_slot(idx) else {
                continue;
            };
            match slot.kind {
                NodeKind::Synth { node: synth, .. } => {
                    self.synth_count -= 1;
                    self.ugen_count -= synth.ugen_count();
                    sink(FreedNode::Synth {
                        id: slot.id,
                        parent_id,
                        synth,
                        cost: self.costs.end(idx),
                    });
                }
                NodeKind::Group(group) => {
                    self.group_count -= 1;
                    for &c in &group.children {
                        self.free_stack.push((c, slot.id));
                    }
                    sink(FreedNode::Group {
                        id: slot.id,
                        parent_id,
                        group,
                    });
                }
            }
        }
    }

    /// Inserts a node relative to `target` according to `action`. On success
    /// returns the parent group's node ID (for `/node_start`). On failure
    /// returns the node back -- with the `Reject` saying which failure it was --
    /// so the caller can dispose of it RT-safely and report it for what it is.
    /// A `Replace` frees the target's subtree through `sink`.
    // The node handed back is a whole `NodeKind`, its wide stage mask in it:
    // boxing it would allocate on the audio thread.
    #[allow(clippy::result_large_err)]
    pub fn insert(
        &mut self,
        id: i32,
        kind: NodeKind,
        target: i32,
        action: AddAction,
        sink: &mut dyn FnMut(FreedNode),
    ) -> Result<i32, (NodeKind, Reject)> {
        if id == ROOT_NODE_ID || self.find(id).is_some() {
            return Err((kind, Reject::DuplicateId));
        }
        let Some(tidx) = self.find(target) else {
            return Err((kind, Reject::TargetGone));
        };
        let Some(free) = (0..self.slots.len()).find(|&i| self.slot(i).is_none()) else {
            return Err((kind, Reject::TableFull));
        };

        // Resolve parent and position, validating capacity before mutating.
        let (parent_idx, pos, replaces) = match action {
            AddAction::Head | AddAction::Tail => {
                let Some(g) = self.group_of(tidx) else {
                    return Err((kind, Reject::TargetNotAGroup));
                };
                if g.children.len() >= g.children.capacity() {
                    return Err((kind, Reject::GroupFull));
                }
                let pos = match action {
                    AddAction::Head => 0,
                    _ => g.children.len(),
                };
                (tidx, pos, None)
            }
            AddAction::Before | AddAction::After => {
                let parent = self.slot(tidx).map(|s| s.parent).unwrap();
                if parent == NO_PARENT {
                    return Err((kind, Reject::TargetIsRoot));
                }
                let g = self.group_of(parent).unwrap();
                if g.children.len() >= g.children.capacity() {
                    return Err((kind, Reject::GroupFull));
                }
                let at = g.children.iter().position(|&c| c == tidx).unwrap();
                let pos = match action {
                    AddAction::After => at + 1,
                    _ => at,
                };
                (parent, pos, None)
            }
            AddAction::Replace => {
                let parent = self.slot(tidx).map(|s| s.parent).unwrap();
                if parent == NO_PARENT {
                    return Err((kind, Reject::TargetIsRoot));
                }
                let g = self.group_of(parent).unwrap();
                let pos = g.children.iter().position(|&c| c == tidx).unwrap();
                (parent, pos, Some(tidx))
            }
        };

        if let Some(tidx) = replaces {
            let parent_id = self.id_of(parent_idx);
            self.unlink(tidx);
            self.free_subtree(tidx, parent_id, sink);
        }

        match &kind {
            NodeKind::Synth { node, .. } => {
                self.synth_count += 1;
                self.ugen_count += node.ugen_count();
                if node.incarnation() != 0 {
                    self.plugin_nodes.push(free);
                }
                if node.reads_notes() {
                    self.note_nodes.push(free);
                }
            }
            NodeKind::Group(_) => self.group_count += 1,
        }
        // After a Replace, `free` may have opened up earlier slots; the one
        // found above is still vacant either way.
        if matches!(kind, NodeKind::Synth { .. }) {
            self.costs.begin(free, id);
        }
        *self.slots[free].get_mut() = Some(NodeSlot {
            id,
            parent: parent_idx,
            kind,
            paused: false,
            transport: NO_TRANSPORT,
            governs: false,
        });
        self.index.insert(id, free);
        let g = self.group_of_mut(parent_idx).unwrap();
        let pos = pos.min(g.children.len());
        g.children.insert(pos, free);
        Ok(self.id_of(parent_idx))
    }

    /// Frees a node and (for groups) its whole subtree. Returns `false` if
    /// the ID does not exist or is the root group.
    pub fn free(&mut self, id: i32, sink: &mut dyn FnMut(FreedNode)) -> bool {
        if id == ROOT_NODE_ID {
            return false;
        }
        let Some(idx) = self.find(id) else {
            return false;
        };
        let parent = self.slot(idx).unwrap().parent;
        let parent_id = self.id_of(parent);
        self.unlink(idx);
        self.free_subtree(idx, parent_id, sink);
        true
    }

    /// `DoneAction::FreeGroup` (scsynth 14): frees the group that encloses node
    /// `id` (and its whole subtree, `id` included). If the enclosing group is
    /// the un-freeable root, frees just the node itself as a fallback. Returns
    /// `false` if the node does not exist.
    pub fn free_enclosing_group(&mut self, id: i32, sink: &mut dyn FnMut(FreedNode)) -> bool {
        let Some(idx) = self.find(id) else {
            return false;
        };
        let parent = self.slot(idx).unwrap().parent;
        let parent_id = self.id_of(parent);
        if parent == NO_PARENT || parent_id == ROOT_NODE_ID {
            return self.free(id, sink);
        }
        self.free(parent_id, sink)
    }

    /// `/group_freeAll`: frees every child of the group (recursively); the group
    /// itself stays.
    pub fn free_all(&mut self, group_id: i32, sink: &mut dyn FnMut(FreedNode)) -> bool {
        let Some(idx) = self.find(group_id) else {
            return false;
        };
        if self.group_of(idx).is_none() {
            return false;
        }
        loop {
            let Some(child) = self.group_of_mut(idx).unwrap().children.pop() else {
                return true;
            };
            self.free_subtree(child, group_id, sink);
        }
    }

    /// `/group_deepFree`: frees every synth in the group and its subgroups; the
    /// groups all stay.
    pub fn deep_free(&mut self, group_id: i32, sink: &mut dyn FnMut(FreedNode)) -> bool {
        let Some(idx) = self.find(group_id) else {
            return false;
        };
        if self.group_of(idx).is_none() {
            return false;
        }
        debug_assert!(self.dfs_stack.is_empty());
        self.dfs_stack.clear();
        self.dfs_stack.push(idx);
        while let Some(gidx) = self.dfs_stack.pop() {
            let gid = self.id_of(gidx);
            let mut i = 0;
            while let Some(&child) = self.group_of(gidx).unwrap().children.get(i) {
                match self.slot(child).map(|s| &s.kind) {
                    Some(NodeKind::Synth { .. }) => {
                        self.group_of_mut(gidx).unwrap().children.remove(i);
                        let slot = self.take_slot(child).unwrap();
                        if let NodeKind::Synth { node: synth, .. } = slot.kind {
                            self.synth_count -= 1;
                            self.ugen_count -= synth.ugen_count();
                            sink(FreedNode::Synth {
                                id: slot.id,
                                parent_id: gid,
                                synth,
                                cost: self.costs.end(child),
                            });
                        }
                    }
                    Some(NodeKind::Group(_)) => {
                        self.dfs_stack.push(child);
                        i += 1;
                    }
                    None => i += 1,
                }
            }
        }
        true
    }

    /// **What the compensation holds for the synths under `group_id` is not
    /// heard**: their transport, stopped, was put somewhere else, and it was
    /// played from where it was. The walk
    /// [`resume_subtree`](Self::resume_subtree) makes, and RT-safe.
    pub fn silence_compensation(&mut self, group_id: i32) {
        if !(self.compensation.as_ref()).is_some_and(|p| p.has_delays() || p.has_tails()) {
            return;
        }
        let Some(idx) = self.find(group_id).filter(|&i| self.group_of(i).is_some()) else {
            return;
        };
        if let (Some(transport), Some(plan)) = (self.governing(group_id), &mut self.compensation) {
            plan.silence_tails(transport);
        }
        self.dfs_stack.clear();
        self.dfs_stack.push(idx);
        while let Some(gidx) = self.dfs_stack.pop() {
            let mut i = 0;
            while let Some(&child) = self.group_of(gidx).unwrap().children.get(i) {
                i += 1;
                if self.group_of(child).is_some() {
                    self.dfs_stack.push(child);
                } else if let Some(plan) = &mut self.compensation {
                    let id = self.slots[child].get_mut().as_ref().map_or(0, |s| s.id);
                    plan.silence(id);
                }
            }
        }
    }

    /// Calls [`SynthNode::resume`] on every synth at or under `group_id`.
    ///
    /// The transport's thaw, and the one caller. The same depth-first walk
    /// [`deep_free`](Self::deep_free) makes, over the same pre-allocated
    /// stack, so it is RT-safe: it visits nodes and changes nothing about the
    /// tree.
    pub fn resume_subtree(&mut self, group_id: i32) -> bool {
        self.each_synth(group_id, |node| node.resume())
    }

    /// Calls [`SynthNode::reset`] on every synth at or under `group_id`, a
    /// clone kept by what it sounded included, and silences what the
    /// compensation of its paths holds. RT-safe, by the same walk.
    pub fn reset_subtree(&mut self, group_id: i32) -> bool {
        self.silence_compensation(group_id);
        self.each_synth(group_id, |node| node.reset())
    }

    /// Calls `act` on every synth at or under group `group_id`; whether it is
    /// a group.
    fn each_synth(&mut self, group_id: i32, act: impl Fn(&mut dyn SynthNode)) -> bool {
        let Some(idx) = self.find(group_id) else {
            return false;
        };
        if self.group_of(idx).is_none() {
            return false;
        }
        debug_assert!(self.dfs_stack.is_empty());
        self.dfs_stack.clear();
        self.dfs_stack.push(idx);
        while let Some(gidx) = self.dfs_stack.pop() {
            let mut i = 0;
            while let Some(&child) = self.group_of(gidx).unwrap().children.get(i) {
                i += 1;
                match self.slot_mut(child).map(|s| &mut s.kind) {
                    Some(NodeKind::Synth { node, .. }) => act(node.as_mut()),
                    Some(NodeKind::Group(_)) => self.dfs_stack.push(child),
                    None => {}
                }
            }
        }
        true
    }

    /// **Cues the subtree of group `group_id`**, which its transport holds
    /// frozen: every synth under it that streams from disk runs one standing
    /// block ([`SynthNode::cue`]), reading the transport the group is bound
    /// to, and the answer is whether all of them hold the frames they stand
    /// at. The group's own freeze is what a cue looks past; a node paused on
    /// its own (`/node_run 0`) is skipped, with its subtree, as a block
    /// skips it. An unknown id or a synth is ready: there is nothing to cue.
    ///
    /// The walk [`resume_subtree`](Self::resume_subtree) makes, so it is
    /// RT-safe.
    pub fn cue_subtree(&mut self, group_id: i32, ctx: &ProcessCtx) -> bool {
        let Some(idx) = self.find(group_id) else {
            return true;
        };
        if self.group_of(idx).is_none() {
            return true;
        }
        let transport = self.slot(idx).map_or(NO_TRANSPORT, |s| s.transport);
        let mut ctx = ProcessCtx {
            transport: if transport == NO_TRANSPORT {
                ctx.transport
            } else {
                self.transport_view(transport as usize)
            },
            ..*ctx
        };
        let mut ready = true;
        debug_assert!(self.dfs_stack.is_empty());
        self.dfs_stack.clear();
        self.dfs_stack.push(idx);
        while let Some(gidx) = self.dfs_stack.pop() {
            let mut i = 0;
            while let Some(&child) = self.group_of(gidx).unwrap().children.get(i) {
                i += 1;
                match self.slot_mut(child) {
                    Some(slot) if slot.paused => {}
                    Some(NodeSlot {
                        kind: NodeKind::Synth { node, .. },
                        ..
                    }) => ready &= node.cue(&mut ctx) != Some(false),
                    Some(NodeSlot {
                        kind: NodeKind::Group(_),
                        ..
                    }) => self.dfs_stack.push(child),
                    None => {}
                }
            }
        }
        ready
    }

    /// **Whether every disk reader under group `group_id` holds the reading a
    /// loop change asks for** (`transport.pending_looping`), each asked
    /// without running it: `None` when nothing under it streams from disk,
    /// which is a change nothing has to read ahead for. RT-safe: a walk of the
    /// subtree on the tree's own stack.
    pub fn looped_subtree(
        &mut self,
        group_id: i32,
        transport: &crate::dsp::TransportCtx,
    ) -> Option<bool> {
        let idx = self.find(group_id)?;
        self.group_of(idx)?;
        let mut asked = None;
        debug_assert!(self.dfs_stack.is_empty());
        self.dfs_stack.clear();
        self.dfs_stack.push(idx);
        while let Some(gidx) = self.dfs_stack.pop() {
            let mut i = 0;
            while let Some(&child) = self.group_of(gidx).unwrap().children.get(i) {
                i += 1;
                match self.slot(child) {
                    Some(NodeSlot {
                        kind: NodeKind::Synth { node, .. },
                        ..
                    }) => {
                        if let Some(ready) = node.looped(transport) {
                            asked = Some(asked.unwrap_or(true) && ready);
                        }
                    }
                    Some(NodeSlot {
                        kind: NodeKind::Group(_),
                        ..
                    }) => self.dfs_stack.push(child),
                    None => {}
                }
            }
        }
        asked
    }

    /// The node ID of the sibling `delta` positions from node `id` within its
    /// parent group (`-1` = preceding, `+1` = following), or `None` at an edge
    /// or for the root. RT-safe: index arithmetic over the child list.
    fn sibling_id(&self, id: i32, delta: isize) -> Option<i32> {
        let idx = self.find(id)?;
        let parent = self.slot(idx)?.parent;
        if parent == NO_PARENT {
            return None;
        }
        let g = self.group_of(parent)?;
        let pos = g.children.iter().position(|&c| c == idx)?;
        let target = pos.checked_add_signed(delta)?;
        g.children.get(target).map(|&c| self.id_of(c))
    }

    fn is_group(&self, id: i32) -> bool {
        self.find(id)
            .is_some_and(|idx| self.group_of(idx).is_some())
    }

    /// Pauses (`paused = true`) or resumes (`false`) a node -- a synth or a
    /// whole group. `/node_run` and the pause/resume done actions route here.
    /// Returns `false` if the ID is unknown. Never allocates.
    pub fn set_paused(&mut self, id: i32, paused: bool) -> bool {
        match self.find(id).and_then(|idx| self.slot_mut(idx)) {
            Some(slot) => {
                slot.paused = paused;
                true
            }
            None => false,
        }
    }

    /// Whether `id` sits at or under `ancestor` -- the query that routes a
    /// scheduled bundle to the transport queue or the device one. A walk up
    /// `parent`, so it allocates nothing and is safe to call while draining
    /// commands on the audio thread. `id == ancestor` counts: a message to
    /// the governed group itself is governed. `false` if either id is
    /// unknown. The walk is bounded by the slot count: the tree never forms
    /// a parent cycle, but a bound here is cheap and turns any future bug
    /// that did into a wrong answer instead of a hang on the audio thread.
    pub fn is_descendant_of(&self, id: i32, ancestor: i32) -> bool {
        match self.anchor(ancestor) {
            Some(anchor) => self.is_under(id, anchor),
            None => false,
        }
    }

    /// Establishes that `ancestor` is in the tree, once -- see
    /// [`NodeTree::is_under`]. `None` when no node carries that id, which is
    /// the caller's cue to answer `false` without walking anything.
    pub fn anchor(&self, ancestor: i32) -> Option<Anchor> {
        self.find(ancestor).is_some().then_some(Anchor(ancestor))
    }

    /// [`NodeTree::is_descendant_of`] with the ancestor **already established**.
    ///
    /// The lookup behind an id is a linear scan of the slots, and
    /// `is_descendant_of` does two of them: one to find `id`, and one whose
    /// only purpose is to answer *is the ancestor there at all* -- repeated for
    /// every message of a bundle, about a node that had not moved. The caller
    /// asks that once ([`NodeTree::anchor`]) and this walks up from `id` alone,
    /// which halves what a bundle's classification costs.
    ///
    /// The walk itself is unchanged, and compares **ids**: that is why an
    /// anchor is an id and not an index, and why nothing here can be fooled by
    /// a slot being freed and reused under it.
    pub fn is_under(&self, id: i32, anchor: Anchor) -> bool {
        let Anchor(ancestor) = anchor;
        let Some(mut idx) = self.find(id) else {
            return false;
        };
        for _ in 0..=self.slots.len() {
            let Some(slot) = self.slot(idx) else {
                return false;
            };
            if slot.id == ancestor {
                return true;
            }
            if slot.parent == NO_PARENT {
                return false;
            }
            idx = slot.parent;
        }
        false
    }

    /// Applies a queued freeing/relative [`DoneAction`] (everything except
    /// `None`/`PauseSelf`, which are handled inline during the walk): frees this
    /// node and, per the action, its previous/next sibling, the run of nodes to
    /// the group's head/tail, or the enclosing group -- or pauses/resumes/
    /// deep-frees a neighbour. Runs on the audio thread during the done drain,
    /// so it only reuses the allocation-free `free`/`free_all`/`deep_free`
    /// machinery (the pre-allocated stacks). Neighbours are resolved *before*
    /// self is freed, since freeing shifts positions.
    pub fn apply_done_action(
        &mut self,
        id: i32,
        action: DoneAction,
        sink: &mut dyn FnMut(FreedNode),
    ) {
        use DoneAction::*;
        match action {
            None | PauseSelf => {} // applied inline, never queued
            FreeSelf => {
                self.free(id, sink);
            }
            FreeGroup => {
                self.free_enclosing_group(id, sink);
            }
            FreeAllInGroup => {
                // Free this node and every other node in its group.
                if let Some(idx) = self.find(id) {
                    let parent_id = self.id_of(self.slot(idx).unwrap().parent);
                    self.free_all(parent_id, sink);
                }
            }
            FreeSelfAndPrev => {
                let prev = self.sibling_id(id, -1);
                self.free(id, sink);
                if let Some(p) = prev {
                    self.free(p, sink);
                }
            }
            FreeSelfAndNext => {
                let next = self.sibling_id(id, 1);
                self.free(id, sink);
                if let Some(n) = next {
                    self.free(n, sink);
                }
            }
            FreeSelfToHead => {
                while let Some(prev) = self.sibling_id(id, -1) {
                    self.free(prev, sink);
                }
                self.free(id, sink);
            }
            FreeSelfToTail => {
                while let Some(next) = self.sibling_id(id, 1) {
                    self.free(next, sink);
                }
                self.free(id, sink);
            }
            FreeSelfPausePrev => {
                let prev = self.sibling_id(id, -1);
                self.free(id, sink);
                if let Some(p) = prev {
                    self.set_paused(p, true);
                }
            }
            FreeSelfPauseNext => {
                let next = self.sibling_id(id, 1);
                self.free(id, sink);
                if let Some(n) = next {
                    self.set_paused(n, true);
                }
            }
            FreeSelfResumeNext => {
                let next = self.sibling_id(id, 1);
                self.free(id, sink);
                if let Some(n) = next {
                    self.set_paused(n, false);
                }
            }
            FreeSelfAndFreeAllInPrev => {
                let prev = self.sibling_id(id, -1);
                self.free(id, sink);
                if let Some(p) = prev {
                    self.free_or_free_all(p, sink);
                }
            }
            FreeSelfAndFreeAllInNext => {
                let next = self.sibling_id(id, 1);
                self.free(id, sink);
                if let Some(n) = next {
                    self.free_or_free_all(n, sink);
                }
            }
            FreeSelfAndDeepFreePrev => {
                let prev = self.sibling_id(id, -1);
                self.free(id, sink);
                if let Some(p) = prev {
                    self.free_or_deep_free(p, sink);
                }
            }
            FreeSelfAndDeepFreeNext => {
                let next = self.sibling_id(id, 1);
                self.free(id, sink);
                if let Some(n) = next {
                    self.free_or_deep_free(n, sink);
                }
            }
        }
    }

    /// A neighbour node: if it is a group, free its children (`free_all`); else
    /// free the node itself.
    fn free_or_free_all(&mut self, id: i32, sink: &mut dyn FnMut(FreedNode)) {
        if self.is_group(id) {
            self.free_all(id, sink);
        } else {
            self.free(id, sink);
        }
    }

    /// A neighbour node: if it is a group, deep-free it; else free the node.
    fn free_or_deep_free(&mut self, id: i32, sink: &mut dyn FnMut(FreedNode)) {
        if self.is_group(id) {
            self.deep_free(id, sink);
        } else {
            self.free(id, sink);
        }
    }

    /// Swap a prepared processor without changing the node's tree identity.
    pub fn replace_synth(
        &mut self,
        id: i32,
        expected: u64,
        mut synth: Box<dyn SynthNode>,
    ) -> Box<dyn SynthNode> {
        if let Some(idx) = self.find(id)
            && let Some(NodeSlot {
                kind: NodeKind::Synth { node, .. },
                ..
            }) = self.slot_mut(idx)
            && expected != 0
            && synth.incarnation() != 0
            && node.incarnation() == expected
        {
            synth.set_node_id(id);
            synth.restore_controls_from(node.as_ref());
            std::mem::swap(node, &mut synth);
        }
        synth
    }

    /// `/node_before` / `/node_after` / `/group_head` / `/group_tail`: moves a node, possibly
    /// under a different parent. For `Before`/`After`, `target` is a sibling;
    /// for `Head`/`Tail`, `target` is the destination group and the node lands
    /// first/last in it. Rejects moves of/into the node's own subtree, of the
    /// root, and into a full group.
    pub fn move_node(&mut self, id: i32, target: i32, place: Place) -> bool {
        if id == ROOT_NODE_ID || id == target {
            return false;
        }
        let Some(idx) = self.find(id) else {
            return false;
        };
        // Resolve the destination group and, for sibling moves, the insert
        // anchor (the target's slot index).
        let (new_parent, anchor) = match place {
            Place::Before | Place::After => {
                let Some(tidx) = self.find(target) else {
                    return false;
                };
                let parent = self.slot(tidx).unwrap().parent;
                if parent == NO_PARENT {
                    return false; // cannot be a sibling of the root group
                }
                (parent, Some(tidx))
            }
            Place::Head | Place::Tail => {
                // The target must itself be a group to move into.
                let Some(gidx) = self.find(target) else {
                    return false;
                };
                if self.group_of(gidx).is_none() {
                    return false;
                }
                (gidx, None)
            }
        };
        if self.is_ancestor_or_self(idx, new_parent) {
            return false; // would create a cycle
        }
        let old_parent = self.slot(idx).unwrap().parent;
        if new_parent != old_parent {
            let g = self.group_of(new_parent).unwrap();
            if g.children.len() >= g.children.capacity() {
                return false;
            }
        }
        self.unlink(idx);
        let g = self.group_of_mut(new_parent).unwrap();
        let pos = match place {
            Place::Head => 0,
            Place::Tail => g.children.len(),
            Place::Before | Place::After => {
                let Some(at) = g.children.iter().position(|&c| c == anchor.unwrap()) else {
                    return false; // unreachable: target verified above
                };
                if matches!(place, Place::After) {
                    at + 1
                } else {
                    at
                }
            }
        };
        g.children.insert(pos, idx);
        self.slot_mut(idx).unwrap().parent = new_parent;
        true
    }

    pub fn synth_mut(&mut self, id: i32) -> Option<&mut dyn SynthNode> {
        let idx = self.find(id)?;
        match &mut self.slot_mut(idx)?.kind {
            NodeKind::Synth { node, .. } => Some(node.as_mut()),
            NodeKind::Group(_) => None,
        }
    }

    /// Updates a synth's bus-usage masks (`Cmd::SetUsage`, after an `/node_set`
    /// on a control used as a bus index).
    pub fn set_usage(&mut self, id: i32, usage: StageMask) {
        if let Some(idx) = self.find(id)
            && let Some(slot) = self.slot_mut(idx)
            && let NodeKind::Synth { usage: u, .. } = &mut slot.kind
        {
            *u = usage;
        }
    }

    /// Flags a group as parallel (`/group_parallel`). Returns `false` when the
    /// ID is missing or not a group.
    pub fn set_parallel(&mut self, id: i32, parallel: bool) -> bool {
        let Some(idx) = self.find(id) else {
            return false;
        };
        match self.slot_mut(idx).map(|s| &mut s.kind) {
            Some(NodeKind::Group(g)) => {
                g.parallel = parallel;
                true
            }
            _ => false,
        }
    }

    /// Depth-first traversal in execution order; synths write to the buses in
    /// `ctx` through their I/O UGens. Runs on the audio thread: no
    /// allocation. Children of groups flagged parallel (`/group_parallel`) run
    /// in dependency **stages** on the worker pool.
    pub fn process(&mut self, ctx: &ProcessCtx, pool: &WorkerPool) {
        self.compensation_valid = self.compensation.as_ref().is_some_and(|plan| {
            let mut found = Found::default();
            plan.has_delays()
                && self.compensation_matches(ROOT_SLOT, plan, &mut found)
                && found.late == plan.late()
        });
        if let Some(plan) = self.compensation.as_mut().filter(|plan| plan.has_tails()) {
            let views = &self.transport_views;
            plan.sound_tails(ctx, |transport| {
                (views.get(transport)).is_some_and(|view| !view.rolling && view.fade == 0.0)
            });
        }
        // SAFETY: entry point -- this thread owns the whole tree; the pool
        // only ever receives disjoint subtrees.
        unsafe { self.process_index(ROOT_SLOT, ctx, pool) }
    }

    /// Prepare only isolated endpoints, including those under paused groups.
    #[cfg(all(
        any(feature = "plugin-clap", feature = "plugin-vst3"),
        target_os = "linux"
    ))]
    pub fn prepare_slice(&mut self, ctx: &ProcessCtx) {
        for position in 0..self.plugin_nodes.len() {
            let idx = self.plugin_nodes[position];
            let mut ancestor = idx;
            let mut active = true;
            let mut transport = None;
            while let Some(slot) = self.slot(ancestor) {
                active &= !slot.paused;
                if transport.is_none() && slot.transport != NO_TRANSPORT {
                    transport = Some(slot.transport as usize);
                }
                if slot.parent == NO_PARENT {
                    break;
                }
                ancestor = slot.parent;
            }
            let transport = transport.unwrap_or(0);
            let ctx = ProcessCtx {
                transport: self.transport_view(transport),
                ..*ctx
            };
            let tempo = self.plugin_tempos[transport];
            if let Some(NodeSlot {
                kind: NodeKind::Synth { node, .. },
                ..
            }) = self.slot_mut(idx)
            {
                node.plugin_tempo(tempo);
                node.prepare_slice(&ctx, active);
            }
        }
    }
    /// Publish isolated jobs once and queue failures, even while frozen.
    #[cfg(all(
        any(feature = "plugin-clap", feature = "plugin-vst3"),
        target_os = "linux"
    ))]
    pub fn finish_block(&mut self) {
        for position in 0..self.plugin_nodes.len() {
            let idx = self.plugin_nodes[position];
            if let Some(NodeSlot {
                kind: NodeKind::Synth { node, .. },
                ..
            }) = self.slot_mut(idx)
            {
                node.finish_block();
                if node.has_replies() {
                    self.enqueue_reply(idx);
                }
            }
        }
    }

    /// Whether every node of the plan that is in the tree is the one it was
    /// prepared for, in the order it counted on. The nodes it is not about
    /// are walked past.
    fn compensation_matches(
        &self,
        idx: usize,
        plan: &crate::dsp::compensation::Plan,
        found: &mut Found,
    ) -> bool {
        let Some(slot) = self.slot(idx) else {
            return false;
        };
        match &slot.kind {
            NodeKind::Synth { node, usage } => {
                let Some((row, late)) = plan.planned(slot.id) else {
                    return true;
                };
                if row < found.next || !plan.matches_node(row, slot.id, node.as_ref(), *usage) {
                    return false;
                }
                found.next = row + 1;
                found.late += usize::from(late);
                true
            }
            NodeKind::Group(group) => group
                .children
                .iter()
                .all(|&child| self.compensation_matches(child, plan, found)),
        }
    }

    /// Whether the plan counts on the latency of a node at or under `idx`.
    fn is_late(&self, idx: usize) -> bool {
        let (Some(slot), Some(plan)) = (self.slot(idx), &self.compensation) else {
            return false;
        };
        match &slot.kind {
            NodeKind::Synth { .. } => plan.planned(slot.id).is_some_and(|(_, late)| late),
            NodeKind::Group(group) => group.children.iter().any(|&child| self.is_late(child)),
        }
    }

    /// Processes the subtree rooted at slot `idx`, dispatching parallel
    /// stages to the pool.
    ///
    /// # Safety
    /// During the current slice, `idx`'s subtree must be visited by exactly
    /// one thread (the stage scheduler guarantees this for workers).
    pub(crate) unsafe fn process_index(&self, idx: usize, ctx: &ProcessCtx, pool: &WorkerPool) {
        // SAFETY: per the contract, no other thread touches this slot now.
        let Some(slot) = (unsafe { &mut *self.slots[idx].get() }).as_mut() else {
            return;
        };
        // A paused node is skipped whole -- a synth stays silent, a group skips
        // its entire subtree.
        if slot.paused {
            return;
        }
        // A governed group hands its subtree its own transport.
        let governed;
        let ctx = if slot.transport == NO_TRANSPORT {
            ctx
        } else {
            governed = ProcessCtx {
                transport: self.transport_view(slot.transport as usize),
                ..*ctx
            };
            &governed
        };
        match &mut slot.kind {
            NodeKind::Synth { node, .. } => {
                let mut ctx = *ctx;
                ctx.server.node_id = slot.id;
                let opened = self.costs.open();
                if self.compensation_valid
                    && let Some(plan) = &self.compensation
                {
                    unsafe { plan.process(slot.id, node.as_mut(), &ctx) };
                } else {
                    node.process(&mut ctx);
                }
                self.costs.close(idx, opened);
                match node.done_action() {
                    DoneAction::None => {}
                    DoneAction::PauseSelf => slot.paused = true,
                    action => self.enqueue_done(slot.id, action),
                }
                node.node_requests(&mut |r| self.enqueue_request(r));
                if node.has_replies() {
                    self.enqueue_reply(idx);
                }
            }
            NodeKind::Group(group) if group.parallel => unsafe {
                self.process_parallel(&group.children, ctx, pool);
            },
            NodeKind::Group(group) => {
                for &child in &group.children {
                    unsafe { self.process_index(child, ctx, pool) };
                }
            }
        }
    }

    /// Sequential variant for worker threads: identical traversal, but
    /// nested parallel groups run inline (no nested fork-join on one pool).
    ///
    /// # Safety
    /// Same single-visitor contract as [`Self::process_index`].
    pub(crate) unsafe fn process_index_seq(&self, idx: usize, ctx: &ProcessCtx) {
        // SAFETY: per the contract, no other thread touches this slot now.
        let Some(slot) = (unsafe { &mut *self.slots[idx].get() }).as_mut() else {
            return;
        };
        if slot.paused {
            return;
        }
        let governed;
        let ctx = if slot.transport == NO_TRANSPORT {
            ctx
        } else {
            governed = ProcessCtx {
                transport: self.transport_view(slot.transport as usize),
                ..*ctx
            };
            &governed
        };
        match &mut slot.kind {
            NodeKind::Synth { node, .. } => {
                let mut ctx = *ctx;
                ctx.server.node_id = slot.id;
                let opened = self.costs.open();
                if self.compensation_valid
                    && let Some(plan) = &self.compensation
                {
                    unsafe { plan.process(slot.id, node.as_mut(), &ctx) };
                } else {
                    node.process(&mut ctx);
                }
                self.costs.close(idx, opened);
                match node.done_action() {
                    DoneAction::None => {}
                    DoneAction::PauseSelf => slot.paused = true,
                    action => self.enqueue_done(slot.id, action),
                }
                node.node_requests(&mut |r| self.enqueue_request(r));
                if node.has_replies() {
                    self.enqueue_reply(idx);
                }
            }
            NodeKind::Group(group) => {
                for &child in &group.children {
                    unsafe { self.process_index_seq(child, ctx) };
                }
            }
        }
    }

    /// Greedy stage partition of a parallel group's children, in order:
    /// a child joins the current stage while it writes nothing the stage
    /// reads or writes, reads nothing the stage writes and draws from no
    /// random generator a member draws from; conflicts close
    /// the stage (those children run after -- sequential semantics
    /// preserved); a `dynamic` child (signal-driven bus index) always runs
    /// alone. Since stage members touch pairwise disjoint buses and stages
    /// run in child order, the output is **bit-identical** to sequential
    /// execution regardless of worker interleaving.
    ///
    /// # Safety
    /// Single-visitor contract on the subtree (see [`Self::process_index`]).
    unsafe fn process_parallel(&self, children: &[usize], ctx: &ProcessCtx, pool: &WorkerPool) {
        let (mut stage, mut child) = (Stage::default(), Stage::default());
        let mut i = 0;
        while i < children.len() {
            stage.clear();
            let mut j = i;
            while j < children.len() {
                child.clear();
                self.gather_usage(children[j], &mut child);
                if child.dynamic {
                    if j == i {
                        j += 1; // the dynamic child is its own stage
                    }
                    break;
                }
                if j > i && child.conflicts(&stage) {
                    break;
                }
                stage.join(&child);
                j += 1;
            }
            if j - i >= 2 {
                pool.run_stage(self, &children[i..j], ctx);
            } else {
                // SAFETY: contract propagates to the single child.
                unsafe { self.process_index(children[i], ctx, pool) };
            }
            i = j;
        }
    }

    /// A node's bus usage into `of`; a group's is its whole subtree's. Pure
    /// bitops over engine-owned masks -- RT-safe.
    fn gather_usage(&self, idx: usize, of: &mut Stage) {
        match self.slot(idx).map(|s| &s.kind) {
            Some(NodeKind::Synth { usage, .. }) => of.add(usage),
            Some(NodeKind::Group(g)) => {
                for &child in &g.children {
                    self.gather_usage(child, of);
                }
            }
            None => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A structural-only synth: it never produces sound, it just carries a done
    /// action so the tree tests can drive `apply_done_action`.
    struct MockSynth {
        done: DoneAction,
    }

    impl SynthNode for MockSynth {
        fn process(&mut self, _ctx: &mut ProcessCtx) {}
        fn set_control(&mut self, _index: u32, _value: f32) {}
        fn map_control(&mut self, _index: u32, _bus: i32, _audio: bool) {}
        fn ugen_count(&self) -> usize {
            1
        }
        fn done_action(&self) -> DoneAction {
            self.done
        }
    }

    fn add_synth(tree: &mut NodeTree, id: i32, parent: i32) {
        let kind = NodeKind::Synth {
            node: Box::new(MockSynth {
                done: DoneAction::None,
            }),
            usage: StageMask::default(),
        };
        assert!(
            tree.insert(id, kind, parent, AddAction::Tail, &mut |_| {})
                .is_ok(),
            "insert synth {id}"
        );
    }

    fn add_group(tree: &mut NodeTree, id: i32, parent: i32) {
        let kind = NodeKind::Group(Group::new());
        assert!(
            tree.insert(id, kind, parent, AddAction::Tail, &mut |_| {})
                .is_ok(),
            "insert group {id}"
        );
    }

    fn alive(tree: &NodeTree, id: i32) -> bool {
        tree.find(id).is_some()
    }

    /// The `Reject` a failed insert answers, for the tests that check the
    /// reason rather than the failure.
    fn refuse(tree: &mut NodeTree, id: i32, target: i32, action: AddAction) -> Reject {
        let kind = NodeKind::Synth {
            node: Box::new(MockSynth {
                done: DoneAction::None,
            }),
            usage: StageMask::default(),
        };
        match tree.insert(id, kind, target, action, &mut |_| {}) {
            Ok(_) => panic!("insert {id} was supposed to fail"),
            Err((_, why)) => why,
        }
    }

    fn is_paused(tree: &NodeTree, id: i32) -> bool {
        tree.find(id)
            .and_then(|idx| tree.slot(idx))
            .is_some_and(|s| s.paused)
    }

    /// Fires a queued done action from `id` and returns the freed node IDs.
    fn fire(tree: &mut NodeTree, id: i32, action: DoneAction) -> Vec<i32> {
        let mut freed = Vec::new();
        tree.apply_done_action(id, action, &mut |f| {
            freed.push(match f {
                FreedNode::Synth { id, .. } => id,
                FreedNode::Group { id, .. } => id,
            });
        });
        freed
    }

    /// Root with three sibling synths 1, 2, 3 (2 is the usual actor).
    fn tree_1_2_3() -> NodeTree {
        let mut t = NodeTree::new();
        add_synth(&mut t, 1, ROOT_NODE_ID);
        add_synth(&mut t, 2, ROOT_NODE_ID);
        add_synth(&mut t, 3, ROOT_NODE_ID);
        t
    }

    #[test]
    fn free_self_leaves_siblings() {
        let mut t = tree_1_2_3();
        let freed = fire(&mut t, 2, DoneAction::FreeSelf);
        assert_eq!(freed, vec![2]);
        assert!(alive(&t, 1) && alive(&t, 3) && !alive(&t, 2));
    }

    #[test]
    fn free_self_and_prev_and_next() {
        let mut t = tree_1_2_3();
        fire(&mut t, 2, DoneAction::FreeSelfAndPrev);
        assert!(alive(&t, 3) && !alive(&t, 1) && !alive(&t, 2));

        let mut t = tree_1_2_3();
        fire(&mut t, 2, DoneAction::FreeSelfAndNext);
        assert!(alive(&t, 1) && !alive(&t, 2) && !alive(&t, 3));
    }

    #[test]
    fn free_self_to_head_and_to_tail() {
        // [1,2,3,4]; from 3 to head frees 3,2,1 -> only 4 remains.
        let mut t = tree_1_2_3();
        add_synth(&mut t, 4, ROOT_NODE_ID);
        fire(&mut t, 3, DoneAction::FreeSelfToHead);
        assert!(alive(&t, 4) && !alive(&t, 1) && !alive(&t, 2) && !alive(&t, 3));

        // [1,2,3,4]; from 2 to tail frees 2,3,4 -> only 1 remains.
        let mut t = tree_1_2_3();
        add_synth(&mut t, 4, ROOT_NODE_ID);
        fire(&mut t, 2, DoneAction::FreeSelfToTail);
        assert!(alive(&t, 1) && !alive(&t, 2) && !alive(&t, 3) && !alive(&t, 4));
    }

    #[test]
    fn free_all_in_group_clears_the_group() {
        let mut t = tree_1_2_3();
        fire(&mut t, 2, DoneAction::FreeAllInGroup);
        assert!(!alive(&t, 1) && !alive(&t, 2) && !alive(&t, 3));
        assert_eq!(t.synth_count(), 0);
    }

    #[test]
    fn free_group_frees_the_enclosing_group() {
        // root -> group 10 -> [1,2,3]; FreeGroup from 2 frees 10 and its subtree.
        let mut t = NodeTree::new();
        add_group(&mut t, 10, ROOT_NODE_ID);
        add_synth(&mut t, 1, 10);
        add_synth(&mut t, 2, 10);
        add_synth(&mut t, 3, 10);
        fire(&mut t, 2, DoneAction::FreeGroup);
        assert!(!alive(&t, 10) && !alive(&t, 1) && !alive(&t, 2) && !alive(&t, 3));
    }

    #[test]
    fn free_self_pause_next_then_resume() {
        let mut t = tree_1_2_3();
        fire(&mut t, 2, DoneAction::FreeSelfPauseNext);
        assert!(!alive(&t, 2) && alive(&t, 1) && alive(&t, 3));
        assert!(is_paused(&t, 3) && !is_paused(&t, 1));
        // A later FreeSelfResumeNext from 1 unpauses its next sibling (3).
        fire(&mut t, 1, DoneAction::FreeSelfResumeNext);
        assert!(!alive(&t, 1) && alive(&t, 3) && !is_paused(&t, 3));
    }

    #[test]
    fn free_all_in_next_group_when_neighbour_is_a_group() {
        // root -> [synth 1, group 10 -> {11, 12}]; from 1, free self and freeAll
        // the next group: 11, 12 gone, group 10 stays (empty).
        let mut t = NodeTree::new();
        add_synth(&mut t, 1, ROOT_NODE_ID);
        add_group(&mut t, 10, ROOT_NODE_ID);
        add_synth(&mut t, 11, 10);
        add_synth(&mut t, 12, 10);
        fire(&mut t, 1, DoneAction::FreeSelfAndFreeAllInNext);
        assert!(!alive(&t, 1) && alive(&t, 10) && !alive(&t, 11) && !alive(&t, 12));
    }

    #[test]
    fn deep_free_next_group_keeps_subgroups() {
        // root -> [synth 1, group 10 -> subgroup 11 -> synth 12]; from 1,
        // deep-free the next group: synth 12 gone, groups 10 and 11 stay.
        let mut t = NodeTree::new();
        add_synth(&mut t, 1, ROOT_NODE_ID);
        add_group(&mut t, 10, ROOT_NODE_ID);
        add_group(&mut t, 11, 10);
        add_synth(&mut t, 12, 11);
        fire(&mut t, 1, DoneAction::FreeSelfAndDeepFreeNext);
        assert!(!alive(&t, 1) && alive(&t, 10) && alive(&t, 11) && !alive(&t, 12));
    }

    #[test]
    fn set_paused_round_trips_and_rejects_unknown() {
        let mut t = tree_1_2_3();
        assert!(t.set_paused(2, true) && is_paused(&t, 2));
        assert!(t.set_paused(2, false) && !is_paused(&t, 2));
        assert!(!t.set_paused(999, true)); // unknown id
    }

    /// Root with sibling synth 1 and group 2, group 2 holding synth 3.
    fn tree_with_group_2_holding_synth_3() -> NodeTree {
        let mut t = NodeTree::new();
        add_synth(&mut t, 1, ROOT_NODE_ID);
        add_group(&mut t, 2, ROOT_NODE_ID);
        add_synth(&mut t, 3, 2);
        t
    }

    #[test]
    fn is_descendant_of_walks_up_to_the_ancestor() {
        let t = tree_with_group_2_holding_synth_3();
        assert!(t.is_descendant_of(3, 2), "a child is a descendant");
        assert!(t.is_descendant_of(2, 2), "a node is its own ancestor here");
        assert!(!t.is_descendant_of(2, 3), "and not the other way round");
        assert!(!t.is_descendant_of(1, 2), "the root is not under the group");
    }

    /// **The hoisted ancestor answers the same question as the plain one.**
    ///
    /// Resolving the group once and walking up from each target is what keeps
    /// a bundle's classification from scanning the tree twice per message
    /// (`Engine::bundle_is_governed`). It is the same walk, so it has to give
    /// the same answers -- including the two `false`s an unknown id earns.
    #[test]
    fn an_anchored_ancestor_answers_as_the_plain_one_does() {
        let t = tree_with_group_2_holding_synth_3();
        let group = t.anchor(2).expect("the group is in the tree");
        for id in [1, 2, 3, 999] {
            assert_eq!(
                t.is_under(id, group),
                t.is_descendant_of(id, 2),
                "the hoisted walk disagreed about node {id}"
            );
        }
        assert_eq!(
            t.anchor(999),
            None,
            "an unknown ancestor anchors to nothing"
        );
    }

    /// **An anchor holds an id, so a reused slot cannot be mistaken for it.**
    ///
    /// This is the property that let the anchor stay this simple. Freeing the
    /// group and letting another node take its slot is the case an *index*
    /// would have got wrong -- it would have answered for whoever moved in, and
    /// routed a bundle to the wrong queue in silence. The walk compares ids, so
    /// there is nothing to invalidate and no snapshot to keep in step.
    #[test]
    fn an_anchor_holds_an_id_so_a_reused_slot_is_not_it() {
        let mut t = tree_with_group_2_holding_synth_3();
        let group = t.anchor(2).expect("the group is in the tree");
        assert!(t.is_under(3, group));

        t.free(2, &mut |_| {});
        assert!(!t.is_under(3, group), "the group and its child are gone");

        // Another group lands where that one was.
        add_group(&mut t, 7, ROOT_NODE_ID);
        add_synth(&mut t, 8, 7);
        assert!(
            !t.is_under(8, group),
            "the node that took the slot is not the anchored group"
        );
        assert!(t.is_under(8, t.anchor(7).unwrap()), "its own group is");
    }

    #[test]
    fn is_descendant_of_is_false_for_unknown_ids() {
        let t = tree_with_group_2_holding_synth_3();
        assert!(!t.is_descendant_of(999, 2));
        assert!(!t.is_descendant_of(3, 999));
    }

    #[test]
    fn a_refused_insert_says_which_refusal_it_was() {
        // One message for three unrelated causes made an ordinary race read as
        // a fault: a node scheduled against a group that is freed before it
        // lands is what re-cueing a pass looks like from the engine, and it is
        // the only one of these that is nobody's mistake.
        let mut t = tree_1_2_3();
        assert_eq!(
            refuse(&mut t, 1, ROOT_NODE_ID, AddAction::Tail),
            Reject::DuplicateId
        );
        assert_eq!(refuse(&mut t, 9, 404, AddAction::Tail), Reject::TargetGone);
        assert_eq!(
            refuse(&mut t, 9, 2, AddAction::Tail),
            Reject::TargetNotAGroup
        );
        assert_eq!(
            refuse(&mut t, 9, ROOT_NODE_ID, AddAction::Before),
            Reject::TargetIsRoot
        );

        assert!(!Reject::TargetGone.is_fault(), "a lost target is a race");
        assert!(Reject::DuplicateId.is_fault());
        assert!(Reject::TableFull.is_fault());
    }

    #[test]
    fn a_full_table_and_a_full_group_say_so() {
        let mut t = NodeTree::with_capacity(2); // the root, and room for one
        add_synth(&mut t, 1, ROOT_NODE_ID);
        assert_eq!(
            refuse(&mut t, 2, ROOT_NODE_ID, AddAction::Tail),
            Reject::TableFull
        );

        let mut t = NodeTree::new();
        let kind = NodeKind::Group(Group::with_capacity(1));
        assert!(
            t.insert(2, kind, ROOT_NODE_ID, AddAction::Tail, &mut |_| {})
                .is_ok(),
            "the group goes in"
        );
        add_synth(&mut t, 3, 2);
        assert_eq!(refuse(&mut t, 4, 2, AddAction::Tail), Reject::GroupFull);
    }

    // ---- the engine's tree against the network's mirror ----

    use crate::osc::graph::{MirrorBody, TreeMirror};

    /// One step of a walk both trees take.
    #[derive(Debug, Clone, Copy)]
    enum Step {
        Group(i32, i32, AddAction),
        Synth(i32, i32, AddAction),
        Move(i32, i32, Place),
        Free(i32),
        FreeAll(i32),
        DeepFree(i32),
    }

    /// The engine's tree as `(id, parent, children)` rows, the root first and
    /// each group's children in execution order.
    fn engine_rows(tree: &NodeTree) -> Vec<(i32, i32, Vec<i32>)> {
        let mut rows = Vec::new();
        let mut pending = vec![tree.find(ROOT_NODE_ID).unwrap()];
        while let Some(idx) = pending.pop() {
            let slot = tree.slot(idx).unwrap();
            let children: Vec<usize> = match &slot.kind {
                NodeKind::Group(group) => group.children.clone(),
                NodeKind::Synth { .. } => Vec::new(),
            };
            // the root is its own parent in the mirror, and has none here
            let parent = if slot.id == ROOT_NODE_ID {
                ROOT_NODE_ID
            } else {
                tree.id_of(slot.parent)
            };
            rows.push((
                slot.id,
                parent,
                children.iter().map(|&c| tree.id_of(c)).collect(),
            ));
            pending.extend(children.into_iter().rev());
        }
        rows
    }

    /// The mirror's tree in the same rows.
    fn mirror_rows(mirror: &TreeMirror) -> Vec<(i32, i32, Vec<i32>)> {
        let mut rows = Vec::new();
        let mut pending = vec![ROOT_NODE_ID];
        while let Some(id) = pending.pop() {
            let children = mirror.children(id).map_or_else(Vec::new, <[i32]>::to_vec);
            rows.push((id, mirror.get(id).unwrap().parent, children.clone()));
            pending.extend(children.into_iter().rev());
        }
        rows
    }

    /// Applies `step` to both trees and answers whether each took it.
    fn take(tree: &mut NodeTree, mirror: &mut TreeMirror, step: Step) -> (bool, bool) {
        let synth = || NodeKind::Synth {
            node: Box::new(MockSynth {
                done: DoneAction::None,
            }),
            usage: StageMask::default(),
        };
        let body = || MirrorBody::Synth {
            def_name: String::new(),
            controls: Vec::new(),
            usage: Default::default(),
            bus_controls: Vec::new(),
            maps: Vec::new(),
        };
        match step {
            Step::Group(id, target, action) => (
                tree.insert(
                    id,
                    NodeKind::Group(Group::new()),
                    target,
                    action,
                    &mut |_| {},
                )
                .is_ok(),
                mirror
                    .insert(id, MirrorBody::group(false), target, action)
                    .is_ok(),
            ),
            Step::Synth(id, target, action) => (
                tree.insert(id, synth(), target, action, &mut |_| {})
                    .is_ok(),
                mirror.insert(id, body(), target, action).is_ok(),
            ),
            Step::Move(id, target, place) => (
                tree.move_node(id, target, place),
                mirror.move_node(id, target, place).is_some(),
            ),
            Step::Free(id) => {
                let known = mirror.get(id).is_some() && id != ROOT_NODE_ID;
                mirror.remove(id);
                (tree.free(id, &mut |_| {}), known)
            }
            Step::FreeAll(id) => {
                let group = mirror.children(id).is_some();
                mirror.free_all(id);
                (tree.free_all(id, &mut |_| {}), group)
            }
            Step::DeepFree(id) => {
                let group = mirror.children(id).is_some();
                mirror.deep_free(id);
                (tree.deep_free(id, &mut |_| {}), group)
            }
        }
    }

    /// **The network's mirror and the engine's tree are one tree.** They are
    /// two implementations of the same rules, on two threads, and nothing else
    /// holds them together: the same walk is put to both -- every add action,
    /// every place of a move, the three frees, over ids that exist, that are
    /// gone and that were never there -- and after each step both took it or
    /// both refused it, and the two trees read the same, row for row.
    #[test]
    fn the_mirror_and_the_engine_s_tree_take_the_same_walk() {
        const ACTIONS: [AddAction; 5] = [
            AddAction::Head,
            AddAction::Tail,
            AddAction::Before,
            AddAction::After,
            AddAction::Replace,
        ];
        const PLACES: [Place; 4] = [Place::Head, Place::Tail, Place::Before, Place::After];
        // A fixed sequence: the same walk on every run, and a failure names
        // its step.
        let mut state = 0x2545_f491_4f6c_dd1d_u64;
        let mut next = |below: u64| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state % below) as i32
        };
        let mut tree = NodeTree::new();
        let mut mirror = TreeMirror::new();
        // Few ids, and most picks among what the tree holds (or, for a new
        // node, among what it does not): a step mostly lands, and now and then
        // names a node that is gone, a synth where a group is wanted, an id in
        // use, or the node itself.
        const IDS: u64 = 24;
        let mut taken = 0;
        for n in 0..4000 {
            let live: Vec<i32> = mirror_rows(&mirror).iter().map(|row| row.0).collect();
            let gone: Vec<i32> = (0..IDS as i32).filter(|id| !live.contains(id)).collect();
            let mut among = |ids: &[i32]| {
                if ids.is_empty() || next(8) == 0 {
                    next(IDS)
                } else {
                    ids[next(ids.len() as u64) as usize]
                }
            };
            let (id, target, fresh) = (among(&live), among(&live), among(&gone));
            let step = match next(12) {
                0..=2 => Step::Group(fresh, target, ACTIONS[next(5) as usize]),
                3..=5 => Step::Synth(fresh, target, ACTIONS[next(5) as usize]),
                6..=8 => Step::Move(id, target, PLACES[next(4) as usize]),
                9 => Step::Free(id),
                10 => Step::FreeAll(id),
                _ => Step::DeepFree(id),
            };
            let (engine, mirrored) = take(&mut tree, &mut mirror, step);
            assert_eq!(engine, mirrored, "step {n}, {step:?}: taken by one only");
            taken += usize::from(engine);
            assert_eq!(
                engine_rows(&tree),
                mirror_rows(&mirror),
                "step {n}, {step:?}: the trees differ"
            );
            // the ancestor walk, over every pair of ids: live, gone and never there
            for a in 0..IDS as i32 {
                for b in 0..IDS as i32 {
                    assert_eq!(
                        tree.is_descendant_of(a, b),
                        mirror.is_descendant_of(a, b),
                        "step {n}, {step:?}: whether {a} is at or under {b}"
                    );
                }
            }
        }
        // the walk is of steps both took, not of four thousand refusals
        assert!(taken > 1000, "only {taken} of 4000 steps were taken");
    }

    #[test]
    fn sibling_resolution_at_the_edges() {
        let t = tree_1_2_3();
        assert_eq!(t.sibling_id(2, -1), Some(1));
        assert_eq!(t.sibling_id(2, 1), Some(3));
        assert_eq!(t.sibling_id(1, -1), None); // first child: no prev
        assert_eq!(t.sibling_id(3, 1), None); // last child: no next
        assert_eq!(t.sibling_id(ROOT_NODE_ID, -1), None); // root has no siblings
    }
}
