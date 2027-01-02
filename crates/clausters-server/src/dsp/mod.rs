//! UGens, buses and DSP algorithms.
//!
//! A UGen processes one block through `process`: inputs are slices that are
//! either a full block (a wire from an earlier UGen) or a single sample (a
//! constant or a control). Use [`at`] to read them uniformly. The context
//! carries the global buses; only I/O UGens touch them. Everything here runs
//! on the audio thread: no allocation.

// Engine-core submodules, built with every feature set: the buffer pool
// (`/buffer_*` serves any def family), denormal control, and the `/buffer_gen`
// wavetable/generator commands (pure buffer math).
pub mod buffer;
pub mod compensation;
pub mod denormals;
pub mod event_bus;
pub mod events;
pub mod pcm;
pub mod pvprog;
#[cfg(unix)]
pub mod region;
pub mod wavetable;

// The UGen library -- the SynthDef family (`synth` feature). A Faust-only or
// core-only build carries none of it; Faust synths implement `node::SynthNode`
// directly and only touch the core types above.
#[cfg(feature = "synth")]
pub mod ambi;
#[cfg(feature = "synth")]
pub mod analytic;
#[cfg(feature = "synth")]
pub mod banks;
#[cfg(feature = "synth")]
pub mod beat;
#[cfg(feature = "synth")]
pub mod binop;
pub mod bound;
#[cfg(feature = "synth")]
pub mod buf;
#[cfg(feature = "synth")]
pub mod chaos;
#[cfg(feature = "synth")]
pub mod check;
// `conv` is listed with the core modules below: its kernel layout is data
// the `/buffer_gen prepare_partconv` routine (feature-independent) writes; only
// the UGen inside it is synth-gated.
pub mod conv;
#[cfg(feature = "synth")]
pub mod delay;
#[cfg(feature = "synth")]
pub mod demand;
#[cfg(feature = "synth")]
pub mod fifo;
// Streaming disk I/O, in two implementations of one surface. Natively each
// UGen owns a background file thread and races the audio thread through a
// lock-free ring. In a page there is neither a thread nor a filesystem the
// engine can reach, so the ring stays and the **host** fills it -- same UGens,
// same underrun behaviour, a different reader.
// A file decoded from its top, which both halves of `DiskIn` stream and a
// buffer is read from.
pub(crate) mod decode;
#[cfg(all(feature = "synth", not(target_arch = "wasm32")))]
pub mod disk;
#[cfg(all(feature = "synth", target_arch = "wasm32"))]
#[path = "disk_web.rs"]
pub mod disk;
// An I/O thread's account and its waits, where the engine has threads: natively,
// and in a page whose engine shares its memory with its threads.
#[cfg(feature = "synth")]
pub mod dynamics;
#[cfg(feature = "synth")]
pub mod envgen;
#[cfg(feature = "synth")]
pub mod features;
pub mod fed;
#[cfg(feature = "synth")]
pub mod filter;
#[cfg(feature = "synth")]
pub mod fused;
#[cfg(feature = "synth")]
pub mod gendy;
#[cfg(feature = "synth")]
pub mod grains;
#[cfg(feature = "synth")]
pub mod harmonic;
#[cfg(feature = "synth")]
pub mod impulse;
#[cfg(feature = "synth")]
pub(crate) mod interp;
#[cfg(feature = "synth")]
pub mod io;
#[cfg(all(
    feature = "synth",
    any(not(target_arch = "wasm32"), target_feature = "atomics")
))]
pub(crate) mod io_thread;
#[cfg(feature = "synth")]
pub mod ladder;
#[cfg(feature = "synth")]
pub mod lag;
#[cfg(feature = "synth")]
pub mod lfo;
#[cfg(feature = "synth")]
pub mod line;
#[cfg(feature = "synth")]
pub mod lines;
#[cfg(feature = "synth")]
pub mod local;
#[cfg(feature = "synth")]
pub mod localbuf;
#[cfg(feature = "synth")]
pub mod maps;
pub mod measure;
#[cfg(feature = "synth")]
pub mod nodectl;
#[cfg(feature = "synth")]
pub mod noise;
#[cfg(feature = "synth")]
pub mod onsets;
#[cfg(feature = "synth")]
pub mod osc;
#[cfg(feature = "synth")]
pub mod pan;
#[cfg(feature = "synth")]
pub mod phase;
#[cfg(feature = "synth")]
pub mod physical;
#[cfg(feature = "synth")]
pub mod pitch;
#[cfg(feature = "synth")]
pub mod pv;
pub mod rand;
#[cfg(feature = "synth")]
pub mod random;
#[cfg(feature = "synth")]
pub mod randop;
pub mod rangemap;
#[cfg(feature = "synth")]
pub mod rates;
#[cfg(feature = "synth")]
pub mod registry;
#[cfg(feature = "synth")]
pub mod reply;
#[cfg(feature = "synth")]
pub mod reverb;
#[cfg(feature = "synth")]
pub mod running;
#[cfg(feature = "synth")]
pub mod scalar;
#[cfg(feature = "synth")]
pub mod sections;
#[cfg(feature = "synth")]
pub mod sine;
#[cfg(feature = "synth")]
pub mod spectral;
// The reader of a fed buffer, which follows the transport: one and the same
// in every build, natively and in a page.
#[cfg(feature = "synth")]
pub mod stream;
#[cfg(feature = "synth")]
pub mod tables;

/// **How many frames a list replaced while it plays fades out over, and the
/// new one in** (`TransportDiskIn`): under three
/// milliseconds at 48 kHz, which a cut heard while looping reads as the cut
/// and not as a click.
pub const LIST_CROSS: usize = 128;

/// **How many frames a reading fades out over, and the new one in, where the
/// transport was recounted** (`TransportDiskIn`): 21 ms at 48 kHz. The two
/// read the same take at two speeds, so they are never in phase, and a fade
/// as short as [`LIST_CROSS`] is heard as a step.
pub const LIST_RECOUNT_CROSS: usize = 1024;

/// **How many samples of the old reading a list replaced while it plays
/// keeps** to play while the new one is read (`TransportDiskIn`): 340 ms of stereo at 48 kHz, which a refill and the lead
/// it lands with are well inside.
pub const LIST_KEPT: usize = 32768;

/// **How far past the frame it takes over at a replacing reading holds
/// before it takes over**, in frames: 43 ms at 48 kHz, more than a device's
/// callback plays in one burst, so the reader that took over is not starved
/// before its I/O has run again. Where the kept frames run out sooner, it
/// takes over with what it holds.
pub const LIST_LAND_LEAD: usize = 2048;

/// **How much of a list a cued reader holds before it says it is ready**
/// (the engine's cue), in frames: 85 ms at 48 kHz, the lead its refills
/// then keep ahead of the playhead -- or less, where the list ends sooner.
pub const CUE_LEAD: usize = 4096;

/// **A transport's loop, in the frames of a list a reader plays**: the
/// reader that reaches frame `to` goes on at frame `from`, so the disk side
/// renders the loop straight through and a wrap costs no refill. The jump out
/// of a chain's step is one more, whose `from` may be past its `to`. What
/// `TransportDiskIn` and its owner share.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ListWrap {
    /// The first frame after a wrap.
    pub from: u64,
    /// The frame a wrap happens at, never read: the loop is half-open.
    pub to: u64,
}

impl ListWrap {
    /// The loop `looping` of the transport's axis, over a list of `frames`
    /// frames whose frame is the position plus `delta`. Clamped to the list:
    /// a loop that starts before it wraps to its first frame (the reader
    /// waits there while the transport is before the list), and one that
    /// ends after it wraps at its end (the frames past it are silence).
    /// `None` when the loop does not cross the list, and for a jump on past
    /// its end, after which there is nothing to read.
    pub fn of(looping: Option<(u64, u64)>, delta: f64, frames: u64) -> Option<Self> {
        let (start, end) = looping?;
        let frame = |p: u64| (p as f64 + delta).floor();
        let from = frame(start).max(0.0) as u64;
        let to = frame(end).clamp(0.0, frames as f64) as u64;
        let reads = match start < end {
            true => from < to,
            false => from > to && from < frames,
        };
        reads.then_some(Self { from, to })
    }

    /// The frame `by` frames after `frame`, wrapped when it crosses `to` from
    /// before it: a frame already past the loop runs on, as the transport
    /// does.
    pub fn advance(wrap: Option<Self>, frame: u64, by: u64) -> u64 {
        let next = frame + by;
        match wrap {
            Some(w) if frame < w.to && next >= w.to => match w.to.checked_sub(w.from) {
                Some(length) if length > 0 => w.from + (next - w.to) % length,
                _ => w.from + (next - w.to),
            },
            _ => next,
        }
    }

    /// The frames a read from `frame` may render before it wraps, or `None`
    /// when no wrap is ahead of it.
    pub fn before(wrap: Option<Self>, frame: u64) -> Option<u64> {
        wrap.filter(|w| frame < w.to).map(|w| w.to - frame)
    }

    /// **How many frames from `frame` a reading through `old` and one
    /// through `new` read alike**: up to the first of their wraps ahead, past
    /// which one goes back and the other goes on. `None` when they wrap alike
    /// or neither wraps ahead: the two read the same frames as far as they go.
    pub fn agree(old: Option<Self>, new: Option<Self>, frame: u64) -> Option<u64> {
        if old == new {
            return None;
        }
        match (Self::before(old, frame), Self::before(new, frame)) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
    }
}
#[cfg(feature = "synth")]
pub mod trig;
#[cfg(feature = "synth")]
pub mod unop;
#[cfg(feature = "synth")]
pub mod vdisk;

use std::cell::UnsafeCell;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

/// Frames per processing block, like scsynth.
pub const BLOCK_SIZE: usize = 64;

/// One block of samples, aligned to a cache line: a block is exactly
/// four full 64-byte lines, so SIMD loads/stores never straddle a line and
/// autovectorization stays stable. Wires and audio buses use this; access
/// the samples through `.0`.
#[repr(C, align(64))]
#[derive(Clone, Copy)]
pub struct Block(pub [f32; BLOCK_SIZE]);

impl Block {
    pub const SILENCE: Block = Block([0.0; BLOCK_SIZE]);
}
/// Audio buses (scsynth `-a`); buses `0..channels` are the hardware outputs.
///
/// The default count, not a ceiling -- `--audio-buses` takes any power of two
/// and the idle cost is memory plus per-block write-marker checks
/// (`tests/bus_scale.rs` measures it). Written buses are cleared at the next
/// block. It is 4096 because of a multitrack: a stereo track takes six buses
/// (what it is given, its mix and what it gives) and two more with effects,
/// out of the half that is a client's, which an application and a program
/// attached to it halve again. That is over a hundred tracks in the worst of
/// those cases, for about 1.5 us more a block than 1024 were.
pub const NUM_AUDIO_BUSES: usize = 4096;
/// Control buses (scsynth `-c`).
pub const NUM_CONTROL_BUSES: usize = 16384;
/// Hard ceiling on inputs per UGen: the synth builds its input list on a
/// fixed stack array of this width (see `synthdef::instance`), so it is a
/// compile-time invariant, not a tunable. EnvGen needs `9 + 4 * segments`: 21
/// for an ADSR, and it was 32 until an envelope drawn by hand with seven
/// segments could not be played -- at 256 one of 61 segments can. The array is
/// only that wide for a UGen with more than [`USUAL_UGEN_INPUTS`], so the
/// ceiling costs the common case nothing per block, and it stays within the
/// `u8` a `Dshuf`'s order is kept in. The boot-time `--max-ugen-inputs` (see
/// [`Limits`]) is a *runtime* limit clamped to this ceiling; `--audio-buses`,
/// by contrast, has no ceiling at all -- it is a configured resource and
/// nothing in the code caps it.
pub const MAX_UGEN_INPUTS: usize = 256;

/// The inputs almost every UGen fits in: the width of the input list a synth
/// builds per UGen per block when the UGen has no more, so a block does not
/// clear [`MAX_UGEN_INPUTS`] slots for a two-input oscillator.
pub const USUAL_UGEN_INPUTS: usize = 32;

/// The inputs most of those fit in, an arithmetic's two or a filter's four,
/// for which the list is cleared shorter still: a graph of small UGens spends
/// as much on clearing it as on its samples.
pub const SHORT_UGEN_INPUTS: usize = 8;

/// Boot-time capacities for the pre-allocated pools (scsynth's `-n`/`-b`/...).
///
/// Every one of these sizes a slab or `Vec` built **once at server startup**:
/// they are fixed at runtime by the CLI/config, never at compile time. The
/// defaults match the historical compile-time constants. `max_ugen_inputs` is
/// clamped to the [`MAX_UGEN_INPUTS`] hard ceiling by [`Limits::clamped`]
/// (that one *is* a compile-time array width; the runtime knob can only make
/// it stricter, like audio buses cap at 128).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// Node slab capacity, root included (`--max-nodes`, scsynth `-n`).
    pub max_nodes: usize,
    /// Buffer pool capacity (`--max-buffers`, scsynth `-b`).
    pub max_buffers: usize,
    /// Pre-reserved child capacity of a non-root group (`--max-graph-children`).
    pub max_group_children: usize,
    /// Accepted inputs per UGen when compiling a def (`--max-ugen-inputs`),
    /// clamped to [`MAX_UGEN_INPUTS`].
    pub max_ugen_inputs: usize,
    /// Independent transports (`--transports`), each with its own governed
    /// group, clocks, position, loop, end mark and scheduling queue. Clamped
    /// to `1..=`[`clausters_core::wire::shm::MAX_TRANSPORTS`]; transport 0 is the
    /// one a server has always had.
    pub transports: usize,
    /// Event buses (`--event-buses`): the notes and channel messages a
    /// `notes` control reads, numbered from 0.
    pub event_buses: usize,
}

/// Transports a server is booted with when nobody says otherwise: transport
/// 0 and fifteen for what plays on its own -- a sequence each, an audio
/// editor, a GUI host's take monitor -- which a client sharing the server
/// with a GUI host has seven of.
pub const DEFAULT_TRANSPORTS: usize = 16;

impl Default for Limits {
    fn default() -> Self {
        Self {
            // The documented defaults are those consts; these read them rather
            // than a second copy of their values.
            max_nodes: crate::node::MAX_NODES,
            max_buffers: buffer::NUM_BUFFERS,
            max_group_children: crate::node::MAX_GROUP_CHILDREN,
            max_ugen_inputs: MAX_UGEN_INPUTS,
            transports: DEFAULT_TRANSPORTS,
            event_buses: events::DEFAULT_EVENT_BUSES,
        }
    }
}

impl Limits {
    /// Transport `id` of a server with these limits, or why there is none.
    pub fn transport(&self, id: i32) -> Result<usize, String> {
        usize::try_from(id)
            .ok()
            .filter(|k| *k < self.transports)
            .ok_or_else(|| {
                format!(
                    "no transport {id} (this server has {}, from 0)",
                    self.transports
                )
            })
    }

    /// Clamps each field to a usable minimum and the ugen-input hard ceiling,
    /// so an out-of-range CLI/config value degrades instead of panicking. The
    /// node slab keeps at least the root; a group keeps room for one child.
    #[must_use]
    pub fn clamped(self) -> Self {
        Self {
            max_nodes: self.max_nodes.max(1),
            max_buffers: self.max_buffers,
            max_group_children: self.max_group_children.max(1),
            max_ugen_inputs: self.max_ugen_inputs.clamp(1, MAX_UGEN_INPUTS),
            transports: self
                .transports
                .clamp(1, clausters_core::wire::shm::MAX_TRANSPORTS),
            event_buses: self.event_buses.max(1),
        }
    }
}

/// Control buses are single floats shared between threads: the network
/// thread serves `/bus_set`/`/bus_get` directly, the audio thread reads them via
/// the `InCtl` UGen. Plain atomic bit-cast stores -- lock-free on both sides.
///
/// The backing storage is abstract: a heap array by default, or
/// the control-bus region of a shared-memory segment (`server::ipc`), where
/// other *processes* read and write the same atomics. `_owner` keeps the
/// backing alive (the `Vec` or the mapped segment).
pub struct ControlBuses {
    ptr: *const AtomicU32,
    len: usize,
    _owner: Arc<dyn std::any::Any + Send + Sync>,
    /// A count per bus of the server's writes to it ([`ControlBuses::set`]):
    /// what tells `InTrig` a bus was set, even to the value it held. In this
    /// process, beside the values, which may be a segment other processes
    /// map; their writes change a value and leave the count.
    stamps: Arc<Vec<AtomicU32>>,
}

// SAFETY: the pointee is a fixed array of atomics kept alive by `_owner`;
// atomics are Sync by nature.
unsafe impl Send for ControlBuses {}
unsafe impl Sync for ControlBuses {}

impl Clone for ControlBuses {
    fn clone(&self) -> Self {
        Self {
            ptr: self.ptr,
            len: self.len,
            _owner: Arc::clone(&self._owner),
            stamps: Arc::clone(&self.stamps),
        }
    }
}

impl Default for ControlBuses {
    fn default() -> Self {
        Self::new(NUM_CONTROL_BUSES)
    }
}

impl ControlBuses {
    pub fn new(count: usize) -> Self {
        let storage: Arc<Vec<AtomicU32>> = Arc::new(
            (0..count)
                .map(|_| AtomicU32::new(0.0f32.to_bits()))
                .collect(),
        );
        let ptr = storage.as_ptr();
        Self {
            ptr,
            len: count,
            _owner: storage,
            stamps: Self::stamps(count),
        }
    }

    fn stamps(count: usize) -> Arc<Vec<AtomicU32>> {
        Arc::new((0..count).map(|_| AtomicU32::new(0)).collect())
    }

    /// Control buses backed by external memory (the IPC segment).
    ///
    /// # Safety
    /// `ptr` must point to `count` initialized `AtomicU32`s that stay valid
    /// and pinned for as long as `owner` is alive.
    pub unsafe fn from_raw(
        ptr: *const AtomicU32,
        count: usize,
        owner: Arc<dyn std::any::Any + Send + Sync>,
    ) -> Self {
        Self {
            ptr,
            len: count,
            _owner: owner,
            stamps: Self::stamps(count),
        }
    }

    /// Number of control buses backing this view.
    #[inline]
    pub fn len(&self) -> usize {
        self.len
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    #[inline]
    fn slot(&self, index: usize) -> Option<&AtomicU32> {
        // SAFETY: in-range offsets into the array `_owner` keeps alive.
        (index < self.len).then(|| unsafe { &*self.ptr.add(index) })
    }

    pub fn get(&self, index: usize) -> f32 {
        self.slot(index)
            .map_or(0.0, |b| f32::from_bits(b.load(Ordering::Relaxed)))
    }

    pub fn set(&self, index: usize, value: f32) {
        if let Some(b) = self.slot(index) {
            b.store(value.to_bits(), Ordering::Relaxed);
            self.stamps[index].fetch_add(1, Ordering::Relaxed);
        }
    }

    /// How many times the server has set bus `index`: a count that moves on
    /// every [`set`](Self::set), the same value included.
    pub fn stamp(&self, index: usize) -> u32 {
        self.stamps
            .get(index)
            .map_or(0, |s| s.load(Ordering::Relaxed))
    }
}

/// **Which buses a node reads and writes**, audio and control apart, exactly,
/// however many buses the server was configured with.
///
/// Computed on the network thread from the def and the node's current control
/// values (`osc::graph`), where allocating is free. Two things read it and
/// they want different guarantees, which is why there are two types: **order**
/// is decided from this one and has to be exact (a bus that looks used when it
/// is not moves a node past another for no reason), while the engine's
/// parallel staging is decided from [`StageMask`], where over-stating a use
/// costs parallelism and nothing else.
///
/// The bit vector grows to whatever bus is marked, so nothing here caps the
/// bus count -- a cap in a mask's *type* is what held the server at 128 audio
/// buses, and the count is a configured resource like every other.
#[derive(Clone, Default, Debug, PartialEq, Eq)]
pub struct BusUsage {
    reads: Vec<u64>,
    /// Those of the read ones it hears only in the block they are written in:
    /// every read but an `InFeedback`'s, which hears the block before's.
    due: Vec<u64>,
    writes: Vec<u64>,
    /// Those of the written ones whose content the node replaces and does not
    /// sum into (`ReplaceOut`).
    replaces: Vec<u64>,
    /// The **control** buses read and written (`InCtl`, a control mapped to
    /// a bus, `OutCtl`): a dependency as real as an audio one, since a node
    /// reading a control bus before its writer ran reads the last block's
    /// value.
    control_reads: Vec<u64>,
    control_writes: Vec<u64>,
    /// A bus index fed by a computed signal: the node may touch *any* bus,
    /// so it keeps its position and never runs in parallel with anything.
    pub dynamic: bool,
    /// The random generators the node draws from, one bit each
    /// ([`crate::dsp::rand`]): two nodes drawing from one generator draw in
    /// the tree's order, so they never share a parallel stage.
    pub generators: u64,
}

/// The most buses of a kind a server can be booted with. A bus index comes
/// from a control, which can hold any number, and the sets of buses are as
/// long as the highest index in them.
pub const MOST_BUSES: usize = 1 << 20;

fn bit_set(bits: &mut Vec<u64>, index: usize) {
    let index = index.min(MOST_BUSES - 1);
    let word = index / 64;
    if word >= bits.len() {
        bits.resize(word + 1, 0);
    }
    bits[word] |= 1 << (index % 64);
}

fn bits_overlap(a: &[u64], b: &[u64]) -> bool {
    a.iter().zip(b).any(|(x, y)| x & y != 0)
}

fn bits_union(into: &mut Vec<u64>, from: &[u64]) {
    if into.len() < from.len() {
        into.resize(from.len(), 0);
    }
    for (slot, word) in into.iter_mut().zip(from) {
        *slot |= word;
    }
}

fn bits_list(bits: &[u64]) -> impl Iterator<Item = usize> + '_ {
    bits.iter().enumerate().flat_map(|(word, &value)| {
        (0..64).filter_map(move |bit| (value & (1 << bit) != 0).then_some(word * 64 + bit))
    })
}

impl BusUsage {
    /// Resolve the same last-bus clamp used by Buses before dependency and
    /// worker-stage analysis. Allocates only on the command-producing thread.
    pub fn clamp_audio(&self, count: usize) -> Self {
        let mut usage = Self {
            control_reads: self.control_reads.clone(),
            control_writes: self.control_writes.clone(),
            dynamic: self.dynamic,
            generators: self.generators,
            ..Self::default()
        };
        let last = count.max(1) - 1;
        for bus in self.reads() {
            usage.mark_feedback(bus.min(last));
        }
        for bus in bits_list(&self.due) {
            usage.mark_bus(bus.min(last), true, false);
        }
        for bus in self.writes() {
            usage.mark_bus(bus.min(last), false, true);
        }
        for bus in bits_list(&self.replaces) {
            usage.mark_replaced(bus.min(last));
        }
        usage
    }

    /// Every bus read, ascending.
    pub fn reads(&self) -> impl Iterator<Item = usize> + '_ {
        bits_list(&self.reads)
    }

    /// Every bus written, ascending.
    pub fn writes(&self) -> impl Iterator<Item = usize> + '_ {
        bits_list(&self.writes)
    }

    /// Every control bus read, ascending.
    pub fn control_reads(&self) -> impl Iterator<Item = usize> + '_ {
        bits_list(&self.control_reads)
    }

    /// Every control bus written, ascending.
    pub fn control_writes(&self) -> impl Iterator<Item = usize> + '_ {
        bits_list(&self.control_writes)
    }

    /// Whether what `self` writes is read by `other` -- an audio bus or a
    /// control bus -- the dependency an auto-ordered group is sorted by.
    pub fn feeds(&self, other: &Self) -> bool {
        bits_overlap(&self.writes, &other.reads)
            || bits_overlap(&self.control_writes, &other.control_reads)
    }

    /// Whether `other` reads what `self` writes and hears it only after it:
    /// an audio read that is not a feedback one. A control bus keeps its
    /// value, so reading one early is the last block's.
    pub fn feeds_now(&self, other: &Self) -> bool {
        bits_overlap(&self.writes, &other.due)
    }

    /// Whether it reads some bus and writes some: what a node on a cycle does.
    pub fn reads_and_writes(&self) -> bool {
        (self.reads().next().is_some() || self.control_reads().next().is_some())
            && (self.writes().next().is_some() || self.control_writes().next().is_some())
    }

    /// Everything both of them touch: a group's usage is its children's.
    pub fn union_with(&mut self, other: &Self) {
        bits_union(&mut self.reads, &other.reads);
        bits_union(&mut self.due, &other.due);
        bits_union(&mut self.writes, &other.writes);
        bits_union(&mut self.replaces, &other.replaces);
        bits_union(&mut self.control_reads, &other.control_reads);
        bits_union(&mut self.control_writes, &other.control_writes);
        self.dynamic |= other.dynamic;
    }

    /// Whether the node replaces what audio bus `bus` holds.
    pub fn replaces(&self, bus: usize) -> bool {
        bits_overlap(&self.replaces, &{
            let mut one = Vec::new();
            bit_set(&mut one, bus);
            one
        })
    }

    /// Marks one audio bus as replaced, which is a write.
    pub fn mark_replaced(&mut self, bus: usize) {
        bit_set(&mut self.writes, bus);
        bit_set(&mut self.replaces, bus);
    }

    /// Marks one control bus by index.
    pub fn mark_control(&mut self, bus: usize, read: bool, write: bool) {
        if read {
            bit_set(&mut self.control_reads, bus);
        }
        if write {
            bit_set(&mut self.control_writes, bus);
        }
    }

    /// Marks one bus, converting like `dsp::io::audio_bus` does at run time.
    pub fn mark(&mut self, value: f32, read: bool, write: bool) {
        self.mark_bus(value.max(0.0) as usize, read, write);
    }

    /// Marks one bus as read whatever wrote it last, this block or the one
    /// before (`InFeedback`).
    pub fn mark_feedback(&mut self, bus: usize) {
        bit_set(&mut self.reads, bus);
    }

    /// Marks one bus by index.
    pub fn mark_bus(&mut self, bus: usize, read: bool, write: bool) {
        if read {
            bit_set(&mut self.reads, bus);
            bit_set(&mut self.due, bus);
        }
        if write {
            bit_set(&mut self.writes, bus);
        }
    }
}

/// **How many lanes a stage folds the audio buses into** ([`StageMask`]): as
/// many as a server has by default, so on one of that shape every audio bus
/// is a lane of its own and no two nodes conflict on a bus neither touches.
pub const AUDIO_LANES: usize = NUM_AUDIO_BUSES;
/// **How many lanes it folds the control buses into**, apart from the audio
/// buses': a meter's control bus and a track's audio bus of the same index
/// are two buses, and folded together they serialized the tracks of a
/// multitrack that touch neither of each other's.
pub const CONTROL_LANES: usize = 512;

/// How many words of 64 lanes a node's own mask holds of each kind
/// ([`Few`]). A node's buses come in runs, each a channel count long, so
/// these are that many places of the bus space apart from each other.
const FEW: usize = 6;

/// **The lanes one node touches**, out of `N` words of 64: the words that
/// have any, each with its index. A node touches few, and its mask travels
/// inside a command and sits beside the node, so it is as long as what it
/// says and not as the bus space.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
struct Few<const N: usize> {
    words: [u64; FEW],
    at: [u8; FEW],
    len: u8,
}

impl<const N: usize> Few<N> {
    /// The lane `bus` folds into, set; `false` where there is no word left
    /// for it.
    #[must_use]
    fn set(&mut self, bus: usize) -> bool {
        let lane = bus % (N * 64);
        let (word, bit) = ((lane / 64) as u8, 1 << (lane % 64));
        let len = usize::from(self.len);
        if let Some(i) = self.at[..len].iter().position(|at| *at == word) {
            self.words[i] |= bit;
            return true;
        }
        if len == FEW {
            return false;
        }
        (self.at[len], self.words[len]) = (word, bit);
        self.len += 1;
        true
    }

    fn words(&self) -> impl Iterator<Item = (usize, u64)> + '_ {
        let held = self.at.iter().zip(&self.words).take(usize::from(self.len));
        held.map(|(at, word)| (usize::from(*at), *word))
    }
}

/// **The lanes several nodes touch**, `N` words of 64 (64 of them at most),
/// and which of the words have any: a stage is read and grown by those and
/// not by the whole bus space.
#[derive(Clone, Copy)]
struct Lanes<const N: usize> {
    words: [u64; N],
    used: u64,
}

impl<const N: usize> Default for Lanes<N> {
    fn default() -> Self {
        const { assert!(N <= 64) };
        Lanes {
            words: [0; N],
            used: 0,
        }
    }
}

impl<const N: usize> Lanes<N> {
    fn add(&mut self, few: &Few<N>) {
        for (at, word) in few.words() {
            self.words[at] |= word;
            self.used |= 1 << at;
        }
    }

    /// The indices of the words of `used`.
    fn each(mut used: u64) -> impl Iterator<Item = usize> {
        std::iter::from_fn(move || {
            let at = (used != 0).then(|| used.trailing_zeros() as usize)?;
            used &= used - 1;
            Some(at)
        })
    }

    /// Whether `self` and `other` share a lane.
    fn meets(&self, other: &Self) -> bool {
        Self::each(self.used & other.used).any(|at| self.words[at] & other.words[at] != 0)
    }

    fn join(&mut self, other: &Self) {
        for at in Self::each(other.used) {
            self.words[at] |= other.words[at];
        }
        self.used |= other.used;
    }

    fn clear(&mut self) {
        for at in Self::each(self.used) {
            self.words[at] = 0;
        }
        self.used = 0;
    }
}

/// What the engine packs a parallel stage from: a **conservative summary** of
/// a node's [`BusUsage`], its audio buses folded into [`AUDIO_LANES`] lanes
/// and its control buses into [`CONTROL_LANES`] of their own.
///
/// It is `Copy` and allocation-free because the audio thread gathers these over
/// a subtree on every block ([`Stage`]), and the audio thread does not
/// allocate. Two buses that land in one lane are treated as the same bus, and a
/// node that touches more places of the bus space than its mask holds is one
/// that may touch any, so two nodes that do not actually collide may be put in
/// different stages: **parallelism lost, never correctness** -- the
/// scheduler's job is to prove disjointness, and a summary that over-states a
/// use can only refuse to run things together.
///
/// The exact sets stay on the network thread, where order is decided. Shipped
/// to the engine inside `Cmd::AddSynth`, so the scheduler partitions from
/// engine-owned data and safety never depends on possibly stale mirror state.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct StageMask {
    reads: Few<{ AUDIO_LANES / 64 }>,
    writes: Few<{ AUDIO_LANES / 64 }>,
    control_reads: Few<{ CONTROL_LANES / 64 }>,
    control_writes: Few<{ CONTROL_LANES / 64 }>,
    /// A bus index fed by a computed signal, or buses in more places than the
    /// mask holds: the node may touch *any* bus, so it keeps its position and
    /// never runs in parallel with anything.
    pub dynamic: bool,
    /// The random generators the node draws from ([`BusUsage::generators`]):
    /// a stage holds at most one node per generator, so a parallel render
    /// draws what a sequential one does.
    pub generators: u64,
}

/// **What the nodes of a stage, or of a subtree, touch together**: the
/// masks of each gathered into one the audio thread keeps on its stack.
#[derive(Clone, Copy, Default)]
pub struct Stage {
    reads: Lanes<{ AUDIO_LANES / 64 }>,
    writes: Lanes<{ AUDIO_LANES / 64 }>,
    control_reads: Lanes<{ CONTROL_LANES / 64 }>,
    control_writes: Lanes<{ CONTROL_LANES / 64 }>,
    /// One of them may touch any bus ([`StageMask::dynamic`]).
    pub dynamic: bool,
    generators: u64,
}

impl Stage {
    /// A node more.
    pub fn add(&mut self, node: &StageMask) {
        self.reads.add(&node.reads);
        self.writes.add(&node.writes);
        self.control_reads.add(&node.control_reads);
        self.control_writes.add(&node.control_writes);
        self.dynamic |= node.dynamic;
        self.generators |= node.generators;
    }

    /// Everything `other` touches too.
    pub fn join(&mut self, other: &Self) {
        self.reads.join(&other.reads);
        self.writes.join(&other.writes);
        self.control_reads.join(&other.control_reads);
        self.control_writes.join(&other.control_writes);
        self.dynamic |= other.dynamic;
        self.generators |= other.generators;
    }

    /// Nothing touched, for the next.
    pub fn clear(&mut self) {
        self.reads.clear();
        self.writes.clear();
        self.control_reads.clear();
        self.control_writes.clear();
        self.dynamic = false;
        self.generators = 0;
    }

    /// **Whether this cannot run beside `stage`**: it writes a bus the
    /// stage reads or writes, reads one the stage writes, or draws from a
    /// generator a member draws from.
    pub fn conflicts(&self, stage: &Self) -> bool {
        self.writes.meets(&stage.reads)
            || self.writes.meets(&stage.writes)
            || self.reads.meets(&stage.writes)
            || self.control_writes.meets(&stage.control_reads)
            || self.control_writes.meets(&stage.control_writes)
            || self.control_reads.meets(&stage.control_writes)
            || self.generators & stage.generators != 0
    }
}

impl StageMask {
    /// The summary of an exact usage.
    pub fn of(usage: &BusUsage) -> Self {
        let mut mask = Self {
            dynamic: usage.dynamic,
            generators: usage.generators,
            ..Self::default()
        };
        let mut held = true;
        for bus in usage.reads() {
            held &= mask.reads.set(bus);
        }
        for bus in usage.writes() {
            held &= mask.writes.set(bus);
        }
        for bus in usage.control_reads() {
            held &= mask.control_reads.set(bus);
        }
        for bus in usage.control_writes() {
            held &= mask.control_writes.set(bus);
        }
        mask.dynamic |= !held;
        mask
    }

    /// [`Stage::conflicts`] between two nodes.
    pub fn conflicts(&self, other: &Self) -> bool {
        let [mut one, mut two] = [Stage::default(), Stage::default()];
        one.add(self);
        two.add(other);
        one.conflicts(&two)
    }

    /// Marks one audio bus, converting like `dsp::io::audio_bus` does at run
    /// time.
    pub fn mark(&mut self, value: f32, read: bool, write: bool) {
        let bus = value.max(0.0) as usize;
        let held = (!read || self.reads.set(bus)) && (!write || self.writes.set(bus));
        self.dynamic |= !held;
    }
}

/// Global buses. Audio buses live on the audio thread and are cleared every
/// block; control buses persist and are shared (see [`ControlBuses`]).
///
/// Each audio bus sits in its own [`UnsafeCell`] so the worker threads
/// can write **disjoint** buses concurrently through a shared `&Buses`: the
/// stage scheduler (`node::NodeTree::process`) guarantees, from the
/// [`BusUsage`] masks, that no two nodes of a parallel stage touch
/// overlapping buses (and that nothing reads what the stage writes).
pub struct Buses {
    audio: Vec<UnsafeCell<Block>>,
    audio_written: Vec<AtomicBool>,
    /// Each bus as the last block left it, and whether it was written then:
    /// what `InFeedback` reads of a bus not yet written this block -- a
    /// signal a block late, as scsynth's buses keep it. Kept only for the
    /// buses written, so it costs a copy where the clear already costs a fill.
    previous: Vec<UnsafeCell<Block>>,
    previous_written: Vec<bool>,
    pub control: ControlBuses,
    /// This block's events, every event bus's ([`events::EventBuses`]).
    events: events::EventBuses,
    view: Option<(*const Buses, *mut compensation::NodeDelay)>,
}

// SAFETY: concurrent access to `audio` only happens during a parallel stage,
// where the scheduler proves per-bus disjointness; everything else is
// single-threaded on the audio thread.
unsafe impl Send for Buses {}
unsafe impl Sync for Buses {}

impl Buses {
    pub fn new(control: ControlBuses, audio_count: usize) -> Self {
        Self::with_event_buses(control, audio_count, events::DEFAULT_EVENT_BUSES)
    }

    /// [`Buses::new`] with `event_count` event buses.
    pub fn with_event_buses(control: ControlBuses, audio_count: usize, event_count: usize) -> Self {
        Self {
            audio: (0..audio_count.max(1))
                .map(|_| UnsafeCell::new(Block::SILENCE))
                .collect(),
            audio_written: (0..audio_count.max(1))
                .map(|_| AtomicBool::new(false))
                .collect(),
            previous: (0..audio_count.max(1))
                .map(|_| UnsafeCell::new(Block::SILENCE))
                .collect(),
            previous_written: vec![false; audio_count.max(1)],
            control,
            events: events::EventBuses::new(event_count),
            view: None,
        }
    }

    /// This block's events, read by the nodes that read an event bus.
    #[inline]
    pub fn events(&self) -> &events::EventBuses {
        match self.view {
            // SAFETY: a view lives inside its parent's node visit.
            Some((parent, _)) => unsafe { &(*parent).events },
            None => &self.events,
        }
    }

    /// The events, for the engine that writes them.
    pub fn events_mut(&mut self) -> &mut events::EventBuses {
        &mut self.events
    }

    /// Number of audio buses (the hardware outputs are buses `0..channels`).
    #[inline]
    pub fn audio_count(&self) -> usize {
        self.view.map_or(self.audio.len(), |(parent, _)| unsafe {
            (*parent).audio_count()
        })
    }

    pub fn clear_audio(&mut self) {
        let buses = self.audio.iter_mut().zip(&mut self.audio_written);
        let previous = self.previous.iter_mut().zip(&mut self.previous_written);
        for ((bus, written), (prev, prev_written)) in buses.zip(previous) {
            if *written.get_mut() {
                prev.get_mut().0.copy_from_slice(&bus.get_mut().0);
                *prev_written = true;
                bus.get_mut().0.fill(0.0);
                *written.get_mut() = false;
            } else if *prev_written {
                prev.get_mut().0.fill(0.0);
                *prev_written = false;
            }
        }
    }

    /// What `InFeedback` reads of `bus`: this block's samples if it has been
    /// written this block, else the last block's (silence where it was not
    /// written then either) -- the bus read whatever the order of the nodes.
    #[inline]
    pub fn audio_feedback(&self, bus: usize) -> &[f32; BLOCK_SIZE] {
        if let Some((parent, _)) = self.view {
            // written, it is delayed as any read of it is
            return match unsafe { (*parent).audio_written(bus) } {
                true => self.audio(bus),
                false => unsafe { (*parent).audio_feedback(bus) },
            };
        }
        let bus = bus.min(self.audio.len() - 1);
        if self.audio_written[bus].load(Ordering::Relaxed) {
            unsafe { &(*self.audio[bus].get()).0 }
        } else {
            unsafe { &(*self.previous[bus].get()).0 }
        }
    }

    /// **`bus` as the last block left it**, whatever has been written this
    /// block: what `InPrevious` reads.
    #[inline]
    pub fn audio_previous(&self, bus: usize) -> &[f32; BLOCK_SIZE] {
        if let Some((parent, _)) = self.view {
            return unsafe { (*parent).audio_previous(bus) };
        }
        let bus = bus.min(self.audio.len() - 1);
        unsafe { &(*self.previous[bus].get()).0 }
    }

    /// Whether this block requested writable samples on `bus`. Untouched
    /// buses are silent, so publishing their levels need not scan samples.
    pub fn audio_written(&self, bus: usize) -> bool {
        match self.view {
            Some((parent, _)) => unsafe { (*parent).audio_written(bus) },
            None => self.audio_written[bus.min(self.audio.len() - 1)].load(Ordering::Relaxed),
        }
    }

    /// Shared read of one audio bus. The index is clamped to the configured
    /// bus count, so an out-of-range index degrades to the last bus instead
    /// of an out-of-bounds panic (the same safety net as the `min` clamps at
    /// the call sites, but here it also covers a reduced `--audio-buses`).
    ///
    /// During a parallel stage this may race only with writes to *other*
    /// buses (scheduler invariant), so the plain reference is sound.
    #[inline]
    pub fn audio(&self, bus: usize) -> &[f32; BLOCK_SIZE] {
        if let Some((parent, delay)) = self.view {
            let bus = bus.min(unsafe { (*parent).audio_count() } - 1);
            return unsafe { (*delay).read(bus).unwrap_or_else(|| (*parent).audio(bus)) };
        }
        let bus = bus.min(self.audio.len() - 1);
        unsafe { &(*self.audio[bus].get()).0 }
    }

    /// **What a control bus holds, for the node reading it**: the value now,
    /// or the one of when its input was played where that input is late.
    pub fn control_value(&self, bus: usize) -> f32 {
        let late = self
            .view
            .and_then(|(_, delay)| unsafe { (*delay).control(bus) });
        late.unwrap_or_else(|| self.control.get(bus))
    }

    /// Mutable access to one audio bus through a shared reference.
    ///
    /// # Safety
    /// The caller must be the only thread touching `bus` for the lifetime
    /// of the returned reference. Inside `process` this holds because the
    /// stage scheduler only runs nodes with disjoint bus usage in
    /// parallel; single-threaded callers hold it trivially.
    #[inline]
    #[allow(clippy::mut_from_ref)]
    pub unsafe fn audio_mut(&self, bus: usize) -> &mut [f32; BLOCK_SIZE] {
        if let Some((parent, delay)) = self.view {
            let bus = bus.min(unsafe { (*parent).audio_count() } - 1);
            if let Some(output) = unsafe { (*delay).write(bus, false) } {
                return output;
            }
            return unsafe { (*parent).audio_mut(bus) };
        }
        let bus = bus.min(self.audio.len() - 1);
        self.audio_written[bus].store(true, Ordering::Relaxed);
        unsafe { &mut (*self.audio[bus].get()).0 }
    }
    /// Mutable overwrite access, preserving ReplaceOut through compensation.
    ///
    /// # Safety
    /// The caller exclusively owns this bus for the returned reference.
    #[allow(clippy::mut_from_ref)]
    pub unsafe fn audio_replace(&self, bus: usize) -> &mut [f32; BLOCK_SIZE] {
        if let Some((parent, delay)) = self.view {
            let bus = bus.min(unsafe { (*parent).audio_count() } - 1);
            if let Some(output) = unsafe { (*delay).write(bus, true) } {
                return output;
            }
        }
        unsafe { self.audio_mut(bus) }
    }

    /// **`from` written to audio bus `bus`, from sample `offset` on**, by a def
    /// that names its output bus and not how it writes it (a FaustDef, a
    /// plugin's): added to what is there, or in its place where the node is
    /// an `insert`, whose own input that is.
    ///
    /// # Safety
    /// As [`Buses::audio_mut`].
    #[cfg(any(
        feature = "faust",
        all(
            target_os = "linux",
            any(feature = "plugin-clap", feature = "plugin-vst3")
        )
    ))]
    pub(crate) unsafe fn put(&self, bus: usize, offset: usize, from: &[f32], insert: bool) {
        let span = offset..offset + from.len();
        if insert {
            let held = unsafe { self.audio_replace(bus) };
            held[span].copy_from_slice(from);
        } else {
            let held = unsafe { self.audio_mut(bus) };
            for (d, s) in held[span].iter_mut().zip(from) {
                *d += s;
            }
        }
    }

    /// A stack-local view; pointers cannot outlive the exclusive node visit.
    pub(crate) unsafe fn compensated(parent: &Buses, delay: &mut compensation::NodeDelay) -> Self {
        Self {
            audio: Vec::new(),
            audio_written: Vec::new(),
            previous: Vec::new(),
            previous_written: Vec::new(),
            control: parent.control.clone(),
            events: events::EventBuses::none(),
            view: Some((parent, delay)),
        }
    }
}

/// One processing slice. Normally a whole block (`offset` 0, `frames` =
/// [`BLOCK_SIZE`]), but scheduled bundles split the block at the
/// event's sample: synths then process the sub-range `offset..offset+frames`
/// of the current block, and bus I/O must index buses at `offset`.
/// `buses` is a shared reference: bus *writes* go through
/// [`Buses::audio_mut`] under the parallel scheduler's disjointness rule.
/// The struct is `Copy` so every worker carries its own.
#[derive(Clone, Copy)]
pub struct ProcessCtx<'a> {
    /// **The rate of the UGen currently running**, in samples per second -- not
    /// necessarily the engine's. An [`Rate::Ar`] UGen sees the engine rate; a
    /// [`Rate::Kr`] one sees its own, `full_sample_rate / frames`, because one
    /// of its samples covers the whole slice. Anything that turns seconds into
    /// samples -- a phase increment, a filter coefficient, an envelope segment,
    /// a delay time -- divides by *this*, and is then correct at either rate
    /// with no branch. For the engine's own rate as a **fact** (`SampleRate`,
    /// an FFT's Hz-per-bin), read [`full_sample_rate`](Self::full_sample_rate).
    pub sample_rate: f32,
    /// The engine's audio sample rate, the same for every UGen and every
    /// slice. Read it only where the quantity really is the hardware rate;
    /// timing belongs to [`sample_rate`](Self::sample_rate).
    pub full_sample_rate: f32,
    pub buses: &'a Buses,
    /// The engine's buffer pool; read-only on the audio thread (see
    /// [`buffer`] for the immutability contract).
    pub buffers: &'a [Option<Arc<buffer::Buffer>>],
    /// The buffers of the synth running, `LocalBuf`'s: numbered after the
    /// pool, so a buffer index past it names the synth's own. Empty outside
    /// a synth that has any. Read through [`ProcessCtx::buffer`].
    pub local_buffers: &'a [Option<Arc<buffer::Buffer>>],
    /// First frame of this slice within the block.
    pub offset: usize,
    /// Slice length in frames.
    pub frames: usize,
    /// Where the transport is, for a UGen that follows it.
    pub transport: TransportCtx,
    /// The server around the slice: the node it runs in and the engine's
    /// counts, for the information UGens (`NodeID`, `NumRunningSynths`,
    /// `NumOutputBuses`, ...). A context built outside an engine has the
    /// default, a node 0 in an engine of none.
    pub server: ServerFacts,
}

impl<'a> ProcessCtx<'a> {
    /// The buffer an index names: one of the pool's, or past the pool one
    /// of the synth's own (`LocalBuf`), scsynth's numbering. `None` for an
    /// index that names nothing, or an empty slot.
    #[inline]
    pub fn buffer(&self, index: usize) -> Option<&'a buffer::Buffer> {
        match self.buffers.get(index) {
            Some(slot) => slot.as_deref(),
            None => self
                .local_buffers
                .get(index - self.buffers.len())
                .and_then(|b| b.as_deref()),
        }
    }
}

/// The facts of the server a UGen runs in that no signal carries: the node
/// it runs in, the hardware channels and how many synths are running. The
/// engine fills them each slice and the tree sets the node as it walks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ServerFacts {
    /// The id of the node the UGen runs in.
    pub node_id: i32,
    /// Hardware output channels: audio buses `0..outputs`.
    pub output_channels: u32,
    /// Hardware input channels: the audio buses after the outputs.
    pub input_channels: u32,
    /// The synths in the tree.
    pub running_synths: u32,
}

/// The transport, as a slice sees it: where it stands, and whether it is
/// moving.
///
/// One struct rather than two fields of [`ProcessCtx`] because they are only
/// ever read together -- a position means something different depending on
/// whether it is advancing -- and because it keeps the cost of the next
/// transport fact one line at each construction site instead of one per fact.
/// `Default` is a stopped transport at its start, which is what
/// every non-engine caller (an offline render of a graph, a UGen test) wants.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TransportCtx {
    /// Where the transport stands at this slice's first frame, in samples of
    /// its own axis (`server::clock_axis::TransportPosition`).
    ///
    /// It advances by one per sample across the whole slice -- the engine cuts
    /// its block at a loop's wrap, so no slice ever straddles one. A UGen
    /// following it therefore ramps and nothing more; the loop points, the
    /// locate and the freeze are all the engine's.
    ///
    /// Not a clock: it jumps where a locate puts it, so nothing schedules on
    /// it. While the transport is stopped it is still *correct* -- it is where
    /// the transport is standing -- it simply does not advance, which is what
    /// [`rolling`](Self::rolling) says.
    pub position: u64,
    /// Whether the transport is rolling.
    ///
    /// A **governed** node is frozen and does not run at all while it is not,
    /// so a node that sees this false is one outside the governed group, or
    /// one on a server with no group bound. It still has to hold its position
    /// rather than ramp: the transport is not moving, whoever is asking.
    pub rolling: bool,
    /// **The declick level** at this slice's first frame: `1` while the
    /// transport rolls, `0` while it is stopped, and a straight ramp across a
    /// stop's stopping phase and a play (`/transport_fade`). What
    /// `TransportFade` outputs.
    pub fade: f32,
    /// How much [`fade`](Self::fade) moves per sample across this slice: `0`
    /// unless it is ramping. A ramp that ends inside the slice overshoots
    /// here, and the reader clamps to `[0, 1]`: the engine cuts the block
    /// where a falling one ends (the freeze), and a rising one ends at `1`.
    pub fade_step: f32,
    /// **How far down a reader plays** at this slice's first frame: `0` but
    /// for a transport kept open (`Cmd::TransportOpen`), whose stop and play
    /// ramp what is read and not what leaves the mix: there it is `1` less
    /// the ramp.
    pub dim: f32,
    /// How much [`dim`](Self::dim) moves per sample across this slice.
    pub dim_step: f32,
    /// **The span the position wraps inside**, `[start, end)`, while the
    /// transport loops, or the jump out of the step it is in of a chain, whose
    /// `start` may be past its `end`. A disk reader reads it straight through
    /// ([`ListWrap`]), so its wrap is in the ring before the position gets
    /// there; nothing else needs it, since the engine cuts the block at the
    /// wrap.
    pub looping: Option<(u64, u64)>,
    /// **A loop asked for and not yet in place**, `[start, end)` or `None`
    /// to loop no more: a change of [`looping`](Self::looping) while the
    /// transport rolls over disk readers is cued, and the engine puts it in
    /// place once every reader holds the reading it asks for
    /// ([`UGen::looped`]). `None` when nothing is waiting.
    pub pending_looping: Option<Option<(u64, u64)>>,
    /// **Where the transport stood on its old count, in the slice that
    /// begins where it was recounted** (the engine's recount): the position
    /// jumped and what it plays did not, so a reader goes on from there
    /// rather than reading it as a locate. `None` in every other slice.
    pub recounted: Option<u64>,
}

impl TransportCtx {
    /// **`read`, what a reader of this transport read, as far down as it is
    /// to play** ([`dim`](Self::dim)); `step` is how many of the engine's
    /// samples one of `read` is.
    #[inline]
    pub fn dimmed(&self, read: &mut [f32], step: f32) {
        if self.dim == 0.0 && self.dim_step == 0.0 {
            return;
        }
        for (i, sample) in read.iter_mut().enumerate() {
            *sample *= 1.0 - (self.dim + self.dim_step * i as f32 * step).clamp(0.0, 1.0);
        }
    }
}

/// A UGen's request on another node of the tree, by its id: what `Free` and
/// `Pause` ask, applied with the done actions at the end of the block. An id
/// the tree does not hold is ignored, as scsynth ignores it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NodeRequest {
    /// Free the node.
    Free(i32),
    /// Run (`true`) or pause (`false`) the node.
    Run(i32, bool),
}

/// What a UGen (via [`UGen::done`]) asks the engine to do when it finishes --
/// scsynth's full done-action set (`Done.schelp`, values 0-15). `None`/
/// `PauseSelf` are applied inline on the audio thread; every other action frees
/// this node (and possibly a sibling or the group) and is queued for the drain
/// after the block. The relative actions resolve the node's previous/next
/// sibling and head/tail-of-group; see `node::NodeTree::apply_done_action`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum DoneAction {
    /// Do nothing (the envelope just holds its final level).
    None = 0,
    /// Pause this synth (skip it from now on; it stays in the tree). Cleared by
    /// `/node_run 1`.
    PauseSelf = 1,
    /// Free this synth.
    FreeSelf = 2,
    /// Free this synth and the preceding node.
    FreeSelfAndPrev = 3,
    /// Free this synth and the following node.
    FreeSelfAndNext = 4,
    /// Free this synth; if the preceding node is a group, free all its children
    /// (else free it).
    FreeSelfAndFreeAllInPrev = 5,
    /// Free this synth; if the following node is a group, free all its children.
    FreeSelfAndFreeAllInNext = 6,
    /// Free this synth and every preceding node in its group.
    FreeSelfToHead = 7,
    /// Free this synth and every following node in its group.
    FreeSelfToTail = 8,
    /// Free this synth and pause the preceding node.
    FreeSelfPausePrev = 9,
    /// Free this synth and pause the following node.
    FreeSelfPauseNext = 10,
    /// Free this synth; if the preceding node is a group, deep-free it (free its
    /// synths, keep the groups); else free it.
    FreeSelfAndDeepFreePrev = 11,
    /// Free this synth; if the following node is a group, deep-free it.
    FreeSelfAndDeepFreeNext = 12,
    /// Free this synth and every other node in its group.
    FreeAllInGroup = 13,
    /// Free the enclosing group (this synth included).
    FreeGroup = 14,
    /// Free this synth and resume (unpause) the following node.
    FreeSelfResumeNext = 15,
}

impl DoneAction {
    /// Maps a wire/UGen integer (an `EnvGen` `doneAction` input, or a queued
    /// action code) to the enum; out-of-range is [`DoneAction::None`].
    pub fn from_u8(v: u8) -> DoneAction {
        use DoneAction::*;
        match v {
            1 => PauseSelf,
            2 => FreeSelf,
            3 => FreeSelfAndPrev,
            4 => FreeSelfAndNext,
            5 => FreeSelfAndFreeAllInPrev,
            6 => FreeSelfAndFreeAllInNext,
            7 => FreeSelfToHead,
            8 => FreeSelfToTail,
            9 => FreeSelfPausePrev,
            10 => FreeSelfPauseNext,
            11 => FreeSelfAndDeepFreePrev,
            12 => FreeSelfAndDeepFreeNext,
            13 => FreeAllInGroup,
            14 => FreeGroup,
            15 => FreeSelfResumeNext,
            _ => None,
        }
    }

    /// As [`from_u8`](Self::from_u8) but from the `i32`/`f32`-derived value a
    /// UGen carries; negative or too-large values are [`DoneAction::None`].
    pub fn from_i32(v: i32) -> DoneAction {
        if (0..=15).contains(&v) {
            DoneAction::from_u8(v as u8)
        } else {
            DoneAction::None
        }
    }
}

/// Calculation rate of a UGen output -- scsynth's four rates, made an
/// explicit, validated property of every UGen. It decides how much of the
/// UGen's output wire is meaningful and when the UGen runs:
/// - [`Ar`](Rate::Ar): one value per sample -- a full [`Block`] wire, run every
///   block. The default for signal UGens, and the only shape there was
///   before the rate became an explicit property.
/// - [`Kr`](Rate::Kr): one value per block -- a length-1 wire computed once per
///   block (read back through [`at`] as a constant across the block).
/// - [`Ir`](Rate::Ir): one value computed at synth init and held for the
///   node's life -- also a length-1 wire, but written once (`SampleRate.ir`,
///   `BufFrames.ir`, `Rand.ir`).
/// - [`Dr`](Rate::Dr): demand rate -- values *pulled* by a driver (`Demand`),
///   not run in block order at all (see [`UGen::demand`]/[`UGen::drive`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rate {
    /// Initial/scalar rate: computed once at synth init, then held.
    Ir,
    /// Control rate: one value per block.
    Kr,
    /// Audio rate: one value per sample.
    Ar,
    /// Demand rate: pulled on demand by a driver, off the block schedule.
    Dr,
}

impl Rate {
    /// Coercion rank over the block-producing rates: `ir < kr < ar`. A lower
    /// rate widens into a higher-rate input for free (a constant broadcast, a
    /// block-constant read); the reverse cannot be frozen. `dr` sits off this
    /// axis (it only flows through a demand driver), so it ranks highest and
    /// is handled by dedicated compiler rules rather than by this order.
    pub fn rank(self) -> u8 {
        match self {
            Rate::Ir => 0,
            Rate::Kr => 1,
            Rate::Ar => 2,
            Rate::Dr => 3,
        }
    }

    /// The wire name used in the def format (`"ir"`/`"kr"`/`"ar"`/`"dr"`).
    pub fn parse(name: &str) -> Option<Rate> {
        match name {
            "ir" => Some(Rate::Ir),
            "kr" => Some(Rate::Kr),
            "ar" => Some(Rate::Ar),
            "dr" => Some(Rate::Dr),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Rate::Ir => "ir",
            Rate::Kr => "kr",
            Rate::Ar => "ar",
            Rate::Dr => "dr",
        }
    }
}

/// A demand UGen's view of its own inputs -- the whole `dr` protocol from
/// the UGen's side.
///
/// A demand input is not a buffer of samples: it is a *stream*, and reading it
/// means asking the UGen behind it for one more value. Since that UGen may in
/// turn read streams of its own, the recursion has to happen where the graph
/// is -- in `crate::synthdef::instance` -- which is why a source is handed this
/// trait object instead of `&[&[f32]]`. From inside a source, a plain constant
/// and a nested `Dseq` differ only in what [`is_demand`](Self::is_demand)
/// answers.
///
/// The synth's implementation is a stack value with no allocation, and the
/// recursion it performs is bounded at compile time (`MAX_DEMAND_DEPTH`), so
/// every method here is audio-thread safe.
pub trait DemandInputs {
    /// Number of inputs this UGen has.
    fn len(&self) -> usize;

    /// Whether the input list is empty (a variadic source with no values).
    fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Whether input `k` is a demand-rate stream -- scsynth's `ISDEMANDINPUT`.
    /// The list sources branch on this: a stream is drained until it yields
    /// `NaN`, a value is taken once.
    fn is_demand(&self, k: usize) -> bool;

    /// The next value of input `k`: pulled if it is a stream, read at the
    /// current frame if it is not. `NaN` means an exhausted stream (and an
    /// out-of-range `k` reads as `NaN` too -- nothing to yield).
    fn pull(&mut self, k: usize) -> f32;

    /// Restarts input `k`'s stream from its beginning. A no-op for an input
    /// that is not a stream.
    fn reset(&mut self, k: usize);

    /// Input `k` read as an ordinary value at the current frame, *without*
    /// pulling -- what a driver reads for its own `trig`/`reset`/`done_action`.
    /// A demand input has no samples and reads `0`.
    fn at(&self, k: usize) -> f32;

    /// Moves the view to sample `frame` of the slice, for the `ar` inputs.
    /// Drivers call this once per sample; a source inherits the frame its
    /// driver was on, so a modulated `dur` is read at the sample it is used.
    fn seek(&mut self, frame: usize);
}

pub trait UGen: Send {
    /// Writes one block into `output`. `inputs` are full-block or length-1
    /// slices, already resolved by the synth. `output.len()` reflects the
    /// UGen's rate: [`Rate::Ar`] fills the whole slice, [`Rate::Kr`]/
    /// [`Rate::Ir`] a length-1 slice.
    fn process(&mut self, ctx: &mut ProcessCtx, inputs: &[&[f32]], output: &mut [f32]);

    /// Called after `process` to signal completion (e.g., EnvGen reaching its end).
    fn done(&self) -> DoneAction {
        DoneAction::None
    }

    /// Whether this UGen has **finished** -- scsynth's per-unit *done flag*,
    /// which is what `Done` and `FreeSelfWhenDone` read.
    ///
    /// Deliberately separate from [`done`](Self::done): that one says what
    /// should happen to the *node* and is `None` for an envelope whose
    /// `doneAction` is 0, while this one is raised by any envelope that has
    /// played out, whatever it asked the node to do. Reading the action would
    /// therefore make `Done` silent exactly where it is most used -- watching a
    /// ramp that is not meant to free anything.
    fn is_done(&self) -> bool {
        false
    }

    /// Hands this UGen the done flag of the UGen its first input names, read
    /// just before `process` by `ExecMode::DoneQuery`.
    /// Only the two kinds that watch another UGen implement it; for everyone
    /// else it is never called.
    fn set_done_flag(&mut self, _done: bool) {}

    /// Intrinsic latency in samples: how far this UGen's output lags its
    /// input by construction (the partitioned convolver reports its
    /// partition length; almost everything else is 0, the default). Reported
    /// through `SynthNode::latency` to the general server compensation pass.
    /// Authored musical delays do not contribute to this declaration.
    fn latency(&self) -> usize {
        0
    }

    /// **The node is coming back after time it did not see.** Called on every
    /// UGen of every synth under the transport's group when the transport
    /// rolls again, and nowhere else.
    ///
    /// A transport stop is not a node pause. A paused node is a node holding
    /// still, and resuming it should find it exactly as it was; a stopped
    /// transport is a multitrack that is **not there**, while everything that
    /// drives it -- the position, the curves writing the buses its ports are
    /// mapped to -- goes on moving without it. So the state that spans a stop
    /// is a picture of a moment that has passed, and a smoother that glides
    /// out of it puts out a value nothing asked for: the click at a box whose
    /// envelope begins in silence, and the level a meter shows before the
    /// transport has played a sample.
    ///
    /// Only *smoothing* resets -- a state whose whole job is to remember where
    /// the input was. A filter's memory, a delay line and an oscillator's phase
    /// are the signal itself and stay. Runs on the audio thread, so it is
    /// arithmetic and nothing else.
    fn resume(&mut self) {}

    /// **Whether a reader that streams from disk holds the frames it stands
    /// at** (the engine's cue, `Cmd::TransportCue`): `None` for a UGen that streams nothing, which
    /// is every kind but `TransportDiskIn`. Read after a cue has run the
    /// synth standing, so its next play starts on frames already in the ring.
    fn cued(&self) -> Option<bool> {
        None
    }

    /// **Whether a reader that streams from disk holds the reading a loop
    /// change asks for** (`transport.pending_looping`), so the engine may put
    /// the loop in place now: `None` for a UGen that streams nothing, which
    /// is every kind but `TransportDiskIn`. Read at the start of a block,
    /// after the block before ran, which is when the reader asked for it.
    fn looped(&self, transport: &TransportCtx) -> Option<bool> {
        let _ = transport;
        None
    }

    /// **The voice starts again**: return to the state the constructor left,
    /// on the memory the UGen already owns, so the next block sounds as a
    /// freshly built instance's first block would. A `Voices` node calls it
    /// on every UGen of a voice it hands to a new note.
    ///
    /// Required, so no kind can carry the last note's state into the next by
    /// forgetting it: a phase, a filter's memory, a delay line, an envelope's
    /// stage, a latched trigger -- everything a constructor sets. Two things
    /// stay: a random generator's stream, which goes on (a voice restarted
    /// on the seed it was built with would draw the same numbers for every
    /// note), and what the constructor allocated, which is cleared and not
    /// rebuilt. Runs on the audio thread: arithmetic and fills, nothing else.
    fn reset(&mut self);

    /// Tells the UGen which node it lives in, once, when the node enters the
    /// tree. The only consumer today is `FFT`'s hop-phase stagger, which
    /// derives a deterministic per-instance offset from the id -- same id, same
    /// offset, so RT and NRT renders of the same score stay sample-identical.
    /// Runs on the audio thread -- must stay allocation-free (arithmetic only).
    fn set_node_id(&mut self, _id: i32) {}

    /// Demand-rate pull: a demand *source* (the `D*` family) returns its
    /// next value when it is pulled, or `NaN` once its stream is exhausted.
    /// Non-demand UGens never see this. Runs on the audio thread --
    /// allocation-free, like `process`.
    ///
    /// `inputs` is a [`DemandInputs`] rather than a slice of buffers because a
    /// demand input may itself be a stream: `pull` on it yields *its* next
    /// value, recursively. Everything a source reads goes through that
    /// one call, so a plain number and a nested stream are the same code path.
    fn demand(&mut self, _ctx: &ProcessCtx, _inputs: &mut dyn DemandInputs) -> f32 {
        f32::NAN
    }

    /// Restarts a demand source's stream (a driver's `reset` edge, or a parent
    /// source coming back around to this one). A kind that owns nested streams
    /// propagates the reset through `inputs`; whether it does is part of its
    /// definition, not a blanket rule -- see `src/dsp/demand.rs`.
    fn reset_demand(&mut self, _inputs: &mut dyn DemandInputs) {}

    /// Demand *driver* (`Demand`, `Duty`, `TDuty`): fills `output` for one
    /// slice, pulling its demand inputs whenever its own clock says to.
    /// `inputs.seek(i)` moves the view to sample `i` first, so an ordinary
    /// (`ar`) input is read at the sample the pull happens on. Default: the
    /// UGen is not a driver, so this is never called.
    fn drive(&mut self, _ctx: &ProcessCtx, _inputs: &mut dyn DemandInputs, _output: &mut [f32]) {}

    /// Receives a typed out-of-band command addressed to this instance
    /// (`/node_ugenCmd`). The mechanism the future FFT/streaming UGens use to take
    /// parameters that are neither audio nor control inputs. Runs on the audio
    /// thread -- the payload is inline, so this must stay allocation-free. The
    /// default ignores every command (an unknown selector is a no-op).
    fn command(&mut self, _cmd: &UGenCmd) {}

    /// Runs a spectral-chain UGen (`FFT`/`PV_*`/`IFFT`) with access to its
    /// synth-private [`SpectralChain`](spectral::SpectralChain) -- state the plain
    /// `process` path cannot reach, since the chain is shared across UGens. The
    /// synth calls this (instead of `process`) for
    /// [`ExecMode::Spectral`](registry::ExecMode::Spectral) UGens, resolving the
    /// compile-assigned chain slot. Runs on the audio thread: the transform
    /// reuses pre-allocated scratch and never allocates.
    /// Non-spectral UGens never see this.
    #[cfg(feature = "synth")]
    fn process_spectral(
        &mut self,
        _ctx: &mut ProcessCtx,
        _inputs: &[&[f32]],
        _output: &mut [f32],
        _chain: &mut spectral::SpectralChain,
    ) {
    }

    /// Two-chain variant of [`process_spectral`](Self::process_spectral) for a
    /// combiner (`SpectralRole::Filter2`): reads chains `a` (input 0) and
    /// `b` (input 1), writes the result into `a`. The compiler guarantees the
    /// two are distinct slots of equal window size. Same audio-thread rules.
    /// Only combiner UGens ever see this.
    #[cfg(feature = "synth")]
    fn process_spectral_pair(
        &mut self,
        _ctx: &mut ProcessCtx,
        _inputs: &[&[f32]],
        _output: &mut [f32],
        _a: &mut spectral::SpectralChain,
        _b: &mut spectral::SpectralChain,
    ) {
    }

    /// Whether this is a side-effect UGen (`SendReply`/`SendTrig`/`Poll`)
    /// that emits reply messages instead of (or besides) audio. The synth uses
    /// it to enqueue itself for the reply drain after each block. Default: not
    /// a reply UGen.
    fn is_reply(&self) -> bool {
        false
    }

    /// Whether this UGen may act on **another node** of the tree (`Free`,
    /// `Pause`): the synth asks [`node_request`](Self::node_request) after
    /// each block only when one of its UGens says so. Default: never.
    fn requests_nodes(&self) -> bool {
        false
    }

    /// What this UGen asks of another node for the block just processed --
    /// scsynth's `NodeEnd` and `NodeRun` on a node by id -- applied with the
    /// done actions at the block's end. Default: nothing.
    fn node_request(&self) -> Option<NodeRequest> {
        None
    }

    /// Drains the side-effect messages this UGen buffered during the block into
    /// `sink`, each stamped with `node_id`. Called after the block on the audio
    /// thread -- allocation-free (the buffer is a fixed inline array). Default:
    /// nothing to drain.
    fn drain_replies(&mut self, _node_id: i32, _sink: &mut dyn FnMut(ReplyMsg)) {}
}

/// Max side-effect messages a reply UGen (`SendReply`/`SendTrig`/`Poll`)
/// buffers within one block before the synth drains it. Extra triggers in the
/// same block are dropped -- best-effort, like the node-event FIFO. Inline and
/// `Copy`, so buffering a trigger on the audio thread never allocates.
pub const REPLY_BUFFER_LEN: usize = 8;

/// Max float values one [`ReplyMsg`] carries (a `SendReply` value list).
pub const REPLY_MAX_VALUES: usize = 16;

/// Max bytes of a reply's name (a `SendReply` command name or a `Poll` label),
/// stored inline so the message stays `Copy` and heap-free.
pub const REPLY_NAME_MAX: usize = 31;

/// Which side-effect UGen produced a [`ReplyMsg`] -- decides how the network
/// thread turns it into an OSC reply or console line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReplyKind {
    /// Native parameter/gesture feedback, carrying a checked plugin incarnation.
    PluginControl,
    /// Internal release of a translated persistent MIDI note identity.
    PluginNoteEnd,
    /// A message a `midi_out` node sends: its bytes are the id's, and its
    /// values the offset in the block and the block's sample
    /// ([`ReplyMsg::push_sample`]).
    MidiOut,
    /// `SendTrig` -- a `/node_trigger nodeID trigID value` message.
    Trig,
    /// `SendReply` -- a `cmdName nodeID replyID value...` message.
    Reply,
    /// `Poll` -- a console line `label: value`, plus a `/node_trigger` when its trigid >= 0.
    Poll,
    /// `CheckBadValues` -- a console line saying what kind of number a
    /// signal carried: the id is the check's own, the values the class, and
    /// the previous class and how long it lasted when the check counts runs.
    /// `bad_value_line` writes it.
    BadValue,
    /// A UGen refusing what it was given -- a configuration it cannot honour
    /// exactly, so it plays silence instead of a wrong result. The name is
    /// the UGen's kind, the id a fault code of that kind and the values its
    /// numbers; [`describe_fault`] turns them into a sentence on the network
    /// thread. The live server logs it and sends `/node_fault nodeID kind
    /// code sentence` to every `/server_notify` client; an offline render
    /// fails with it.
    Fault,
}

/// The console line a [`ReplyKind::Poll`] posts: `label: value`. One function
/// for the live server and the offline render, so a `Poll` reads the same in
/// both.
pub fn poll_line(msg: &ReplyMsg) -> String {
    format!(
        "{}: {}",
        msg.name(),
        msg.values().first().copied().unwrap_or(0.0)
    )
}

/// The console line a [`ReplyKind::BadValue`] posts, for the live server and
/// the offline render alike.
#[cfg(feature = "synth")]
pub fn bad_value_line(msg: &ReplyMsg) -> String {
    let v = msg.values();
    let name = |i: usize| check::class_name(v.get(i).copied().unwrap_or(0.0) as u8);
    let head = format!(
        "CheckBadValues: {} found in node {}, id {}",
        name(0),
        msg.node_id,
        msg.id
    );
    match v.get(2) {
        Some(count) => format!(
            "{head} (the {} values before were {})",
            *count as u64,
            name(1)
        ),
        None => head,
    }
}

/// The sentence for a [`ReplyKind::Fault`], built off the audio thread from
/// the kind, the code and the values the UGen could carry inline.
pub fn describe_fault(msg: &ReplyMsg) -> String {
    match msg.name() {
        name if conv::NAMES.contains(&name) => conv::describe_fault(name, msg.id, msg.values()),
        #[cfg(feature = "synth")]
        name if name.starts_with("PV_") => spectral::describe_fault(msg),
        "Plugin" => describe_plugin_fault(msg.id),
        name => format!("{name}: fault {} {:?}", msg.id, msg.values()),
    }
}

/// The sentence for an isolated plugin's latched failure, by its
/// `plugin_shm::Failure` code. Every one leaves the node silent until
/// `/plugin_restart`.
fn describe_plugin_fault(code: i32) -> String {
    let what = match code {
        1 => "capacity: a bounded event list or queue overflowed",
        2 => {
            "starved: eight results in a row missed their block -- the helper \
             died or hung, or the device callback grew past the pipeline"
        }
        3 => "process: the plugin failed to process or returned invalid output",
        4 => "protocol: an invalid event or a changed surface",
        _ => "unknown failure",
    };
    format!("Plugin: fault {code} ({what}); silent until /plugin_restart")
}

/// A side-effect message a UGen emits on a trigger (`SendReply`/`SendTrig`/
/// `Poll`): the payload that leaves the audio thread through the reply FIFO
/// and becomes an OSC reply (or a console post) on the network thread. Fully
/// inline and `Copy` -- buffering and draining one allocates nothing.
#[derive(Clone, Copy, Debug)]
pub struct ReplyMsg {
    /// Emitting node; stamped by the synth when it drains the UGen.
    pub node_id: i32,
    /// Trigger/reply id (`SendTrig` id, `SendReply` replyID, `Poll` trigid).
    pub id: i32,
    pub kind: ReplyKind,
    /// Command name (`SendReply`) or label (`Poll`); empty for `SendTrig`.
    name: [u8; REPLY_NAME_MAX],
    name_len: u8,
    values: [f32; REPLY_MAX_VALUES],
    num_values: u8,
}

impl ReplyMsg {
    /// A message with no node id yet (the synth stamps it on drain), the given
    /// kind, id and inline name (truncated past [`REPLY_NAME_MAX`]). Append
    /// values with [`push_value`](Self::push_value).
    pub fn new(kind: ReplyKind, id: i32, name: &str) -> ReplyMsg {
        let mut bytes = [0u8; REPLY_NAME_MAX];
        let n = name.len().min(REPLY_NAME_MAX);
        bytes[..n].copy_from_slice(&name.as_bytes()[..n]);
        ReplyMsg {
            node_id: 0,
            id,
            kind,
            name: bytes,
            name_len: n as u8,
            values: [0.0; REPLY_MAX_VALUES],
            num_values: 0,
        }
    }

    /// Appends a sample of the engine's clock, which no `f32` holds: its four
    /// 16-bit parts, the lowest first.
    pub fn push_sample(&mut self, sample: u64) {
        for part in 0..4 {
            self.push_value((sample >> (16 * part) & 0xFFFF) as f32);
        }
    }

    /// The sample [`Self::push_sample`] appended after the first `at` values.
    pub fn sample_at(&self, at: usize) -> u64 {
        let parts = self.values().iter().skip(at).take(4);
        (parts.enumerate()).fold(0, |sample, (i, part)| sample | (*part as u64) << (16 * i))
    }

    /// Appends one value; dropped once [`REPLY_MAX_VALUES`] is reached.
    #[inline]
    pub fn push_value(&mut self, v: f32) {
        let n = self.num_values as usize;
        if n < REPLY_MAX_VALUES {
            self.values[n] = v;
            self.num_values = (n + 1) as u8;
        }
    }

    /// The reply's name (command name / label); empty for `SendTrig`.
    pub fn name(&self) -> &str {
        std::str::from_utf8(&self.name[..self.name_len as usize]).unwrap_or("")
    }

    /// The value list carried by this reply.
    pub fn values(&self) -> &[f32] {
        &self.values[..self.num_values as usize]
    }
}

impl Default for ReplyMsg {
    fn default() -> Self {
        ReplyMsg::new(ReplyKind::Trig, 0, "")
    }
}

/// Max inline float args a [`UGenCmd`] carries. Sized for realistic UGen
/// commands (a selector plus a few scalar params); keeps the payload `Copy` and
/// heap-free, so applying a `/node_ugenCmd` on the audio thread allocates nothing.
pub const MAX_UGEN_CMD_ARGS: usize = 8;

/// A typed command addressed to one UGen instance (`/node_ugenCmd`) -- the discoverable
/// replacement for scsynth's untyped `/node_ugenCmd` blob. The command name is hashed
/// to a stable `selector` on the network thread (so both sides agree without a
/// shared table); `args` are inline floats. Consumers are future UGens; today
/// every UGen's default [`UGen::command`] ignores it.
#[derive(Clone, Copy, Debug)]
pub struct UGenCmd {
    /// Stable hash of the command name (see [`ugen_cmd_selector`]).
    pub selector: u32,
    pub args: [f32; MAX_UGEN_CMD_ARGS],
    pub num_args: u8,
}

/// FNV-1a hash of a `/node_ugenCmd` command name into its selector. Deterministic and
/// shared by the network thread (which resolves the name) and any consumer
/// UGen (which matches `ugen_cmd_selector("myCommand")` in its `command`).
pub fn ugen_cmd_selector(name: &str) -> u32 {
    let mut hash: u32 = 0x811c_9dc5;
    for byte in name.bytes() {
        hash ^= byte as u32;
        hash = hash.wrapping_mul(0x0100_0193);
    }
    hash
}

/// Reads input `i` from a block or a single-sample slice: the core's, which
/// the client's value functions broadcast a slice with too.
pub use clausters_core::math::builtins::at;

/// scsynth's interpolation of a **control-rate parameter** across an audio
/// slice: where a UGen derives something from a control (a gain from a pan
/// position, an increment from a frequency), the derived value moves in a
/// straight line from what it was at the end of the last slice to what the
/// control asks for now, rather than jumping at the slice's first sample. It
/// is `CALCSLOPE` in scsynth's plugins, and it is why a control-rate pan or
/// cutoff sweep does not step audibly at the block rate.
///
/// The first slice starts at its target: there is nothing to move from.
#[derive(Clone, Copy, Debug, Default)]
pub struct Ramp {
    value: f64,
    primed: bool,
}

impl Ramp {
    /// Where the line starts and how far it moves per sample, to reach
    /// `target` after `frames` samples. Leaves the ramp at `target`.
    #[inline]
    pub fn toward(&mut self, target: f64, frames: usize) -> (f64, f64) {
        if !self.primed {
            self.value = target;
            self.primed = true;
        }
        let start = self.value;
        self.value = target;
        (start, (target - start) / frames.max(1) as f64)
    }

    /// The value the ramp ended the last slice at.
    #[inline]
    pub fn value(&self) -> f64 {
        self.value
    }

    /// Whether the ramp has seen a target yet.
    #[inline]
    pub fn primed(&self) -> bool {
        self.primed
    }

    /// Sets the value without moving to it: the next slice starts here.
    #[inline]
    pub fn set(&mut self, value: f64) {
        self.value = value;
        self.primed = true;
    }
}
