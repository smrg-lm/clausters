//! Off-thread latency planning and allocation-free, per-node bus views.
//!
//! A writer's contribution is delayed before mixing, never the already mixed
//! bus. Input delays align every input of an opaque processor, including its
//! sidechains. Musical delays are absent from SynthNode::latency().
//!
//! **A bus is as many sums as it is overwritten times** (`sums`): an insert
//! that reads a bus and replaces it reads one and writes the next, so a chain
//! of them on one bus is a path like any other.
//!
//! **A control waits for the sound it is for**: a node that reads its input
//! late reads as late the control buses a node of the same order writes, so a
//! curve that follows the transport is applied to what was played where the
//! curve is. No sound waits for a control.
//!
//! **What is heard live is not made late** ([`AnalyzedNode::live`]): an input
//! somebody plays by is not kept waiting for an effect of another path, and
//! what it meets is not hurried for it.
//!
//! **A node freed is heard to its end**: what it wrote and is still waiting to
//! be heard sounds after it (`Tail`), so a node shorter than its delay is
//! heard whole.
//!
//! **A plan is held to the nodes it is about**, and not to the whole tree: a
//! note that starts or ends beside them, or that the producer has built ahead
//! of its time, leaves the delays as they are.

use std::cell::UnsafeCell;
use std::collections::BTreeMap;

use super::{BLOCK_SIZE, Block, BusUsage, Buses, ProcessCtx, StageMask};
use crate::node::SynthNode;

/// Maximum aggregate delay history per published plan, in samples (64 MiB).
pub const MAX_HISTORY: usize = 16 * 1024 * 1024;

/// One statically analyzed synth in execution order, prepared outside RT.
pub struct AnalyzedNode {
    pub id: i32,
    pub usage: BusUsage,
    pub latency: usize,
    pub automatic: bool,
    pub domain: i32,
    pub runtime_usage: StageMask,
    pub identity: u64,
    /// **It brings what somebody hears as they play it**: that is as late as
    /// its own path makes it and no later. Where it is summed with what is
    /// later, it goes in as it comes, and the sum goes on as the later one.
    pub live: bool,
}

#[derive(Clone, Default, Debug, PartialEq, Eq)]
pub struct DelaySpec {
    pub id: i32,
    pub identity: u64,
    pub latency: usize,
    pub reads: Vec<(usize, usize)>,
    pub writes: Vec<(usize, usize)>,
    /// The control buses it reads later than they are written.
    pub controls: Vec<(usize, usize)>,
}

impl DelaySpec {
    /// Whether it delays anything it reads or writes.
    fn delays(&self) -> bool {
        let delayed = |at: &[(usize, usize)]| at.iter().any(|&(_, delay)| delay != 0);
        delayed(&self.reads) || delayed(&self.writes) || delayed(&self.controls)
    }
}

/// A routing control or mapping in the producer snapshot.
#[derive(Clone, Default, Debug, PartialEq, Eq)]
pub struct RouteState {
    pub index: usize,
    pub value: Option<u32>,
    pub bus: i32,
    pub audio: bool,
}

/// Immutable report, kept by the translator as well as the runtime plan.
#[derive(Clone, Default, Debug, PartialEq, Eq)]
pub struct Report {
    pub nodes: Vec<DelaySpec>,
    pub excluded: Vec<(i32, &'static str)>,
    pub graph: Vec<(i32, usize, StageMask)>,
    pub objects: Vec<usize>,
    pub routes: Vec<Vec<RouteState>>,
    /// **How late what each bus holds is**, in samples, once every node ran:
    /// the buses an aligned node writes, ascending.
    pub arrivals: Vec<(usize, usize)>,
}

impl Report {
    /// Whether anything in it is delayed.
    pub fn delays(&self) -> bool {
        self.nodes.iter().any(DelaySpec::delays)
    }

    /// **The rows a runtime plan is about**: the nodes it delays, and the
    /// ones whose latency it counts on, each said to be one or not. A node
    /// that is neither (a note on a track with no latency) comes and goes
    /// without a plan.
    fn rows(&self) -> Vec<(usize, &DelaySpec, bool)> {
        let specs: BTreeMap<i32, &DelaySpec> = self.nodes.iter().map(|s| (s.id, s)).collect();
        let planned = |(row, (id, ..)): (usize, &(i32, usize, StageMask))| {
            let spec = *specs.get(id)?;
            let late = spec.latency > 0;
            (late || spec.delays()).then_some((row, spec, late))
        };
        self.graph.iter().enumerate().filter_map(planned).collect()
    }

    /// **What a runtime plan is made of**, to say whether two reports make
    /// the same one: nothing where nothing is late.
    pub fn planned(&self) -> impl PartialEq + '_ {
        let rows = if self.delays() {
            self.rows()
        } else {
            Vec::new()
        };
        let rows = rows.into_iter().map(|(row, spec, _)| {
            let state = (self.objects.get(row), self.routes.get(row));
            (self.graph[row], state, spec)
        });
        (
            rows.collect::<Vec<_>>(),
            self.late_buses().collect::<Vec<_>>(),
        )
    }

    /// How late what a device of `outputs` outputs is given is, in samples.
    pub fn late(&self, outputs: usize) -> usize {
        latest(self.arrivals.iter().copied(), outputs)
    }

    /// The buses what is on them is late, and by how much.
    fn late_buses(&self) -> impl Iterator<Item = (usize, usize)> + '_ {
        self.arrivals.iter().copied().filter(|(_, late)| *late > 0)
    }

    /// A report that delays nothing, for `reason`.
    fn none(nodes: &[AnalyzedNode], reason: &'static str) -> Report {
        Report {
            graph: graph(nodes),
            excluded: nodes.iter().map(|n| (n.id, reason)).collect(),
            ..Report::default()
        }
    }
}

/// The latest of the first `outputs` buses of `arrivals`.
fn latest(arrivals: impl Iterator<Item = (usize, usize)>, outputs: usize) -> usize {
    arrivals
        .filter(|(bus, _)| *bus < outputs)
        .map(|(_, late)| late)
        .max()
        .unwrap_or(0)
}

fn graph(nodes: &[AnalyzedNode]) -> Vec<(i32, usize, StageMask)> {
    nodes
        .iter()
        .map(|n| (n.id, n.latency, n.runtime_usage))
        .collect()
}

/// **What a bus holds from one overwrite to the next**: who summed into it
/// and who read that sum. A bus is one of these until a node replaces what is
/// on it, as an insert does with the bus it is on, and then another.
#[derive(Default)]
struct Sum {
    bus: usize,
    writers: Vec<usize>,
    readers: Vec<usize>,
}

/// The sums each node reads and writes, in execution order.
struct Sums {
    all: Vec<Sum>,
    /// By node: the sums it reads, and the ones it writes.
    reads: Vec<Vec<usize>>,
    writes: Vec<Vec<usize>>,
    /// The nodes that read a sum before all of it was there: a feedback path,
    /// or an order that is not the signal's.
    early: Vec<usize>,
}

fn sums(nodes: &[AnalyzedNode]) -> Sums {
    let mut all: Vec<Sum> = Vec::new();
    let mut current: BTreeMap<usize, usize> = BTreeMap::new();
    let (mut reads, mut writes) = (Vec::new(), Vec::new());
    let mut early = Vec::new();
    let begin = |all: &mut Vec<Sum>, current: &mut BTreeMap<usize, usize>, bus: usize| {
        all.push(Sum {
            bus,
            ..Sum::default()
        });
        current.insert(bus, all.len() - 1);
        all.len() - 1
    };
    for (i, node) in nodes.iter().enumerate() {
        reads.push(Vec::new());
        for bus in node.usage.reads() {
            let sum = current
                .get(&bus)
                .copied()
                .unwrap_or_else(|| begin(&mut all, &mut current, bus));
            all[sum].readers.push(i);
            reads[i].push(sum);
        }
        writes.push(Vec::new());
        for bus in node.usage.writes() {
            let standing = current.get(&bus).copied();
            let sum = match standing {
                // what was read before anything was written on it is what the
                // block before left, whichever way it is written after
                Some(sum) if all[sum].writers.is_empty() && !all[sum].readers.is_empty() => sum,
                Some(sum) if !node.usage.replaces(bus) => sum,
                _ => begin(&mut all, &mut current, bus),
            };
            if !all[sum].readers.is_empty() {
                early.extend(all[sum].readers.iter().chain(&all[sum].writers));
                early.push(i);
            }
            all[sum].writers.push(i);
            writes[i].push(sum);
        }
    }
    Sums {
        all,
        reads,
        writes,
        early,
    }
}

/// Computes a global plan over the admitted execution order. Unknown boundaries
/// taint their connected audio paths: compensation must not guess their timing.
///
/// **A sum nobody reads joins no path to another**: what a device plays, above
/// all. An excluded writer of one is heard when it is written and the others
/// are still aligned, whichever group sorts each, since no order between them
/// is counted on. **Nor does a bus nobody writes**, a device's input: each
/// reader of it takes what is there as it is, and what one of them does is
/// nothing to another. **Nor does one that only reads a sum** change what is in
/// it: a recorder or a meter outside the group hears what was aligned, and what
/// it writes in turn is a boundary of its own.
pub fn analyze(nodes: &[AnalyzedNode]) -> Report {
    if nodes.iter().any(|n| n.usage.dynamic) {
        return Report::none(nodes, "dynamic bus boundary");
    }
    let mut excluded = BTreeMap::new();
    for (i, node) in nodes.iter().enumerate() {
        if !node.automatic {
            excluded.insert(i, "manual boundary");
        }
    }
    let Sums {
        all,
        reads,
        writes,
        early,
    } = sums(nodes);
    for i in early {
        excluded
            .entry(i)
            .or_insert("feedback or execution-order boundary");
    }
    let read = |sum: &&Sum| !sum.readers.is_empty() && !sum.writers.is_empty();
    for sum in all.iter().filter(read) {
        let domain = nodes[sum.writers[0]].domain;
        let outside = |i: &&usize| nodes[**i].domain != domain;
        let mixed = sum.writers.iter().any(|i| outside(&i));
        let on = sum.writers.iter().chain(&sum.readers);
        for &i in on.filter(|i| mixed || outside(i)) {
            excluded.entry(i).or_insert("manual group boundary");
        }
    }
    // Also taint parallel contributions on the same bus: an unknown writer
    // invalidates the arrival time of their sum.
    loop {
        let before = excluded.len();
        for sum in all.iter().filter(read) {
            if sum.writers.iter().any(|i| excluded.contains_key(i)) {
                for &i in sum.writers.iter().chain(&sum.readers) {
                    excluded
                        .entry(i)
                        .or_insert("uncompensated connected boundary");
                }
            }
        }
        if excluded.len() == before {
            break;
        }
    }
    let mut arrivals = vec![0usize; all.len()];
    let mut outputs = vec![0usize; nodes.len()];
    // each control bus as whoever wrote it last left it, and how late
    let mut controls: BTreeMap<usize, usize> = BTreeMap::new();
    let mut waits: Vec<Vec<(usize, usize)>> = vec![Vec::new(); nodes.len()];
    // how late what is live in each sum is, and the nodes that carry it
    let mut lives: Vec<Option<usize>> = vec![None; all.len()];
    let mut live = vec![None; nodes.len()];
    for (i, node) in nodes.iter().enumerate() {
        if excluded.contains_key(&i) {
            for bus in node.usage.control_writes() {
                controls.remove(&bus);
            }
            continue;
        }
        let input = reads[i].iter().map(|&sum| arrivals[sum]).max().unwrap_or(0);
        let Some(output) = input.checked_add(node.latency) else {
            return Report::none(nodes, "delay storage capacity");
        };
        outputs[i] = output;
        // a sum with something later in it is of that, and live no more
        let carried = (reads[i].iter())
            .filter_map(|&sum| lives[sum].filter(|&at| at == arrivals[sum]))
            .max();
        live[i] = carried.or(node.live.then_some(input));
        // and so is a node that waits for something later than what is live
        let goes_on = live[i] == Some(input);
        waits[i] = (node.usage.control_reads())
            .filter_map(|bus| Some((bus, input.saturating_sub(*controls.get(&bus)?))))
            .filter(|&(_, wait)| wait > 0)
            .collect();
        controls.extend(node.usage.control_writes().map(|bus| (bus, output)));
        for &sum in &writes[i] {
            arrivals[sum] = arrivals[sum].max(output);
            if goes_on {
                lives[sum] = lives[sum].max(Some(output));
            }
        }
    }
    let mut history = 0usize;
    let mut specs = Vec::new();
    for (i, node) in nodes.iter().enumerate() {
        if excluded.contains_key(&i) {
            continue;
        }
        let input = outputs[i] - node.latency;
        // what is live waits only for what is live too
        let read = |sum: usize| match live[i] {
            Some(at) if lives[sum] == Some(arrivals[sum]) => at - arrivals[sum],
            _ => input - arrivals[sum],
        };
        let written = |sum: usize| match lives[sum] {
            Some(at) if live[i] == Some(input) => at - outputs[i],
            _ => arrivals[sum] - outputs[i],
        };
        let spec = DelaySpec {
            id: node.id,
            identity: node.identity,
            latency: node.latency,
            reads: reads[i]
                .iter()
                .map(|&sum| (all[sum].bus, read(sum)))
                .collect(),
            writes: writes[i]
                .iter()
                .map(|&sum| (all[sum].bus, written(sum)))
                .collect(),
            controls: std::mem::take(&mut waits[i]),
        };
        for &(_, delay) in (spec.reads.iter())
            .chain(&spec.writes)
            .chain(&spec.controls)
        {
            history = history.saturating_add(delay);
        }
        specs.push(spec);
    }
    if history > MAX_HISTORY {
        return Report::none(nodes, "delay storage capacity");
    }
    let mut held = BTreeMap::new();
    for (sum, late) in all.iter().zip(&arrivals) {
        if sum.writers.iter().any(|i| !excluded.contains_key(i)) {
            held.insert(sum.bus, *late);
        }
    }
    Report {
        graph: graph(nodes),
        nodes: specs,
        excluded: excluded
            .into_iter()
            .map(|(i, reason)| (nodes[i].id, reason))
            .collect(),
        arrivals: held.into_iter().collect(),
        ..Report::default()
    }
}

struct Channel {
    bus: usize,
    samples: Block,
    history: Vec<f32>,
    position: usize,
    replace: bool,
    modes: Vec<bool>,
    initialized: bool,
    /// How many of the samples to come out next are not heard.
    silent: usize,
}
impl Channel {
    fn new(bus: usize, delay: usize) -> Self {
        Self {
            bus,
            samples: Block::SILENCE,
            history: vec![0.0; delay],
            position: 0,
            replace: false,
            modes: vec![false; delay],
            initialized: false,
            silent: 0,
        }
    }
    fn delay(&mut self, sample: f32, replace: bool) -> (f32, bool) {
        if self.history.is_empty() {
            return (sample, replace);
        }
        if !self.initialized {
            self.modes.fill(replace);
            self.initialized = true;
        }
        let mut result = (self.history[self.position], self.modes[self.position]);
        if self.silent > 0 {
            self.silent -= 1;
            result.0 = 0.0;
        }
        self.history[self.position] = sample;
        self.modes[self.position] = replace;
        self.position = (self.position + 1) % self.history.len();
        result
    }
}

/// **A control bus read later than it is written**: its value at each sample
/// of the delay, and the one that stands at the start of this slice.
struct Control {
    bus: usize,
    value: f32,
    history: Vec<f32>,
    position: usize,
    /// Whether the history is of the sound that is heard. It is not at first,
    /// nor after a jump, where nothing sounds until the delay is over: the
    /// first value read then stands for all of it, so what smooths the
    /// control has nothing to come from.
    begun: bool,
}
impl Control {
    fn new(bus: usize, delay: usize) -> Self {
        Self {
            bus,
            value: 0.0,
            history: vec![0.0; delay],
            position: 0,
            begun: false,
        }
    }
    /// The value for a slice of `frames` samples in which the bus holds `now`.
    fn advance(&mut self, now: f32, frames: usize) {
        if !self.begun {
            self.history.fill(now);
            self.begun = true;
        }
        self.value = self.history[self.position];
        for _ in 0..frames {
            self.history[self.position] = now;
            self.position = (self.position + 1) % self.history.len();
        }
    }
}

/// One exclusive synth visit owns all of these mutable channels.
pub struct NodeDelay {
    spec: DelaySpec,
    reads: Vec<UnsafeCell<Channel>>,
    writes: Vec<UnsafeCell<Channel>>,
    controls: Vec<Control>,
}
impl NodeDelay {
    fn new(spec: DelaySpec) -> Self {
        Self {
            reads: spec
                .reads
                .iter()
                .map(|&(bus, delay)| UnsafeCell::new(Channel::new(bus, delay)))
                .collect(),
            writes: spec
                .writes
                .iter()
                .map(|&(bus, delay)| UnsafeCell::new(Channel::new(bus, delay)))
                .collect(),
            controls: (spec.controls.iter())
                .map(|&(bus, delay)| Control::new(bus, delay))
                .collect(),
            spec,
        }
    }
    /// One that delays nothing, in the place of one that went. It holds no
    /// memory, so making it is legal on the audio thread.
    fn spent() -> Self {
        Self {
            spec: DelaySpec::default(),
            reads: Vec::new(),
            writes: Vec::new(),
            controls: Vec::new(),
        }
    }
    pub(crate) fn read(&self, bus: usize) -> Option<&[f32; BLOCK_SIZE]> {
        self.reads.iter().find_map(|cell| {
            let channel = unsafe { &*cell.get() };
            (channel.bus == bus).then_some(&channel.samples.0)
        })
    }
    pub(crate) fn control(&self, bus: usize) -> Option<f32> {
        let late = self.controls.iter().find(|control| control.bus == bus);
        late.map(|control| control.value)
    }
    #[allow(clippy::mut_from_ref)] // Each write channel has its own UnsafeCell.
    pub(crate) fn write(&self, bus: usize, replace: bool) -> Option<&mut [f32; BLOCK_SIZE]> {
        self.writes.iter().find_map(|cell| {
            let channel = unsafe { &mut *cell.get() };
            if channel.bus == bus {
                channel.replace |= replace;
                Some(&mut channel.samples.0)
            } else {
                None
            }
        })
    }
    fn process(&mut self, node: &mut dyn SynthNode, ctx: &ProcessCtx) {
        let range = ctx.offset..ctx.offset + ctx.frames;
        for cell in &mut self.reads {
            let channel = cell.get_mut();
            for frame in range.clone() {
                channel.samples.0[frame] =
                    channel.delay(ctx.buses.audio(channel.bus)[frame], false).0;
            }
        }
        for control in &mut self.controls {
            control.advance(ctx.buses.control.get(control.bus), ctx.frames);
        }
        for cell in &mut self.writes {
            let channel = cell.get_mut();
            channel.samples.0[range.clone()].fill(0.0);
            channel.replace = false;
        }
        // SAFETY: this stack-local view exists only for the exclusive synth
        // visit; the scheduler still uses the original global bus masks.
        let view = unsafe { Buses::compensated(ctx.buses, self) };
        node.process(&mut ProcessCtx {
            buses: &view,
            ..*ctx
        });
        drop(view);
        for cell in &mut self.writes {
            let channel = cell.get_mut();
            for frame in range.clone() {
                let (sample, replace) = channel.delay(channel.samples.0[frame], channel.replace);
                // SAFETY: the stage scheduler grants this node exclusive
                // access to every global bus it writes.
                let output = unsafe { ctx.buses.audio_mut(channel.bus) };
                if replace {
                    output[frame] = sample;
                } else {
                    output[frame] += sample;
                }
            }
        }
    }
}

/// How many nodes freed a plan holds what is left of. One more is cut short.
pub const TAILS: usize = 64;

/// **What a node freed left to be heard**: its delays, and how many samples
/// the longest of them has yet to give. An output that replaced its bus gives
/// nothing: what it stood over is there by itself.
struct Tail {
    delay: NodeDelay,
    /// The transport that governed the node, whose stop holds this too.
    transport: Option<usize>,
    left: usize,
}
impl Tail {
    fn sound(&mut self, ctx: &ProcessCtx) {
        let frames = ctx.frames.min(self.left);
        for cell in &mut self.delay.writes {
            let channel = cell.get_mut();
            // SAFETY: the tails sound before any node is visited, on the
            // thread that owns the tree.
            let output = unsafe { ctx.buses.audio_mut(channel.bus) };
            for sample in &mut output[ctx.offset..ctx.offset + frames] {
                let (held, replaces) = channel.delay(0.0, false);
                *sample += if replaces { 0.0 } else { held };
            }
        }
        self.left -= frames;
    }
}

/// Allocated outside RT. The scheduler grants one visitor per node id.
pub struct Plan {
    nodes: BTreeMap<i32, UnsafeCell<NodeDelay>>,
    /// The nodes it is about, by id: the row of each below, and whether its
    /// latency is counted on.
    planned: BTreeMap<i32, (usize, bool)>,
    late: usize,
    /// What the nodes freed left to be heard, [`TAILS`] at most.
    tails: Vec<Tail>,
    /// How late what each bus holds is ([`Report::arrivals`]).
    arrivals: Vec<(usize, usize)>,
    graph: Vec<(i32, usize, StageMask)>,
    objects: Vec<usize>,
    routes: Vec<Vec<RouteState>>,
}
// SAFETY: mutable access is restricted to the corresponding exclusive synth
// visit; installation and retirement happen only outside a processing stage.
unsafe impl Send for Plan {}
unsafe impl Sync for Plan {}
impl Plan {
    pub fn new(report: &Report) -> Self {
        let rows = report.rows();
        Self {
            nodes: rows
                .iter()
                .filter(|(_, spec, _)| spec.delays())
                .map(|(_, spec, _)| (spec.id, UnsafeCell::new(NodeDelay::new((*spec).clone()))))
                .collect(),
            planned: rows
                .iter()
                .map(|&(row, spec, late)| (spec.id, (row, late)))
                .collect(),
            tails: Vec::with_capacity(TAILS),
            arrivals: report.late_buses().collect(),
            late: rows.iter().filter(|(.., late)| *late).count(),
            graph: report.graph.clone(),
            objects: report.objects.clone(),
            routes: report.routes.clone(),
        }
    }

    pub(crate) fn has_delays(&self) -> bool {
        !self.nodes.is_empty()
    }

    /// How late what a device of `outputs` outputs is given is, in samples.
    pub(crate) fn heard_late(&self, outputs: usize) -> usize {
        latest(self.arrivals.iter().copied(), outputs)
    }

    /// What the delays of node `id` hold is not heard.
    pub(crate) fn silence(&mut self, id: i32) {
        let Some(delay) = self.nodes.get_mut(&id).map(UnsafeCell::get_mut) else {
            return;
        };
        for cell in delay.reads.iter_mut().chain(&mut delay.writes) {
            let channel = cell.get_mut();
            channel.silent = channel.history.len();
        }
        for control in &mut delay.controls {
            control.begun = false;
        }
    }

    /// **Node `id` is freed**, governed by `transport`: what its outputs hold
    /// goes on to be heard.
    pub(crate) fn freed(&mut self, id: i32, transport: Option<usize>) {
        let Some(delay) = self.nodes.get_mut(&id).map(UnsafeCell::get_mut) else {
            return;
        };
        let lasts = |cell: &UnsafeCell<Channel>| {
            // SAFETY: `delay` is borrowed for writing here, so no visit is on.
            let channel = unsafe { &*cell.get() };
            channel.initialized.then_some(channel.history.len())
        };
        let left = delay.writes.iter().filter_map(lasts).max().unwrap_or(0);
        if left > 0 && self.tails.len() < TAILS {
            let delay = std::mem::replace(delay, NodeDelay::spent());
            self.tails.push(Tail {
                delay,
                transport,
                left,
            });
        }
    }

    /// Whether there is anything left of the nodes freed.
    pub(crate) fn has_tails(&self) -> bool {
        self.tails.iter().any(|tail| tail.left > 0)
    }

    /// Sounds what the nodes freed left, those of a transport for which
    /// `holds` says so excepted.
    pub(crate) fn sound_tails(&mut self, ctx: &ProcessCtx, holds: impl Fn(usize) -> bool) {
        let left = self.tails.iter_mut().filter(|tail| tail.left > 0);
        for tail in left.filter(|tail| !tail.transport.is_some_and(&holds)) {
            tail.sound(ctx);
        }
    }

    /// What the nodes freed under `transport` left is not heard.
    pub(crate) fn silence_tails(&mut self, transport: usize) {
        for tail in &mut self.tails {
            if tail.transport == Some(transport) {
                tail.left = 0;
            }
        }
    }

    /// How many nodes' latency it counts on: a tree that lacks one of them is
    /// not the one its delays are for.
    pub(crate) fn late(&self) -> usize {
        self.late
    }

    /// The row of a node it is about, and whether its latency is counted on.
    pub(crate) fn planned(&self, id: i32) -> Option<(usize, bool)> {
        self.planned.get(&id).copied()
    }

    /// Checks an exclusive live node against its prepared routing snapshot.
    /// Object identity and routing controls guard information a folded stage
    /// mask cannot distinguish, including future edits and reused node IDs.
    pub fn matches_node(
        &self,
        index: usize,
        id: i32,
        node: &dyn SynthNode,
        usage: StageMask,
    ) -> bool {
        if self.graph.get(index).copied() != Some((id, node.latency(), usage)) {
            return false;
        }
        let object = node as *const dyn SynthNode as *const () as usize;
        if self
            .objects
            .get(index)
            .is_some_and(|&expected| expected != object)
        {
            return false;
        }
        self.routes.get(index).is_none_or(|routes| {
            routes.iter().all(|route| {
                node.control_state(route.index).is_some_and(|(value, map)| {
                    route
                        .value
                        .is_none_or(|expected| value.to_bits() == expected)
                        && map.bus == route.bus
                        && (map.bus < 0 || map.audio == route.audio)
                })
            })
        })
    }

    /// Preserve delay history when an unrelated topology change leaves a
    /// channel's specification intact. Old storage is retired outside RT.
    pub fn retain_history(&mut self, old: &mut Self) {
        for tail in old.tails.iter_mut().filter(|tail| tail.left > 0) {
            if self.tails.len() < TAILS {
                self.tails.push(Tail {
                    delay: std::mem::replace(&mut tail.delay, NodeDelay::spent()),
                    ..*tail
                });
            }
        }
        for (id, next) in &mut self.nodes {
            if let Some(prior) = old.nodes.get_mut(id) {
                let (next, prior) = (next.get_mut(), prior.get_mut());
                if next.spec == prior.spec {
                    std::mem::swap(next, prior);
                }
            }
        }
    }
    /// # Safety
    /// Exactly one visitor owns this node, and the plan is not being replaced.
    pub unsafe fn process(&self, id: i32, node: &mut dyn SynthNode, ctx: &ProcessCtx) {
        if let Some(delay) = self.nodes.get(&id) {
            let delay = unsafe { &mut *delay.get() };
            // A declaration changed without a published plan: never apply
            // stale compensation. The next off-thread rebuild supplies it.
            if delay.spec.latency == node.latency() {
                delay.process(node, ctx);
                return;
            }
        }
        let mut local = *ctx;
        node.process(&mut local);
    }
}
