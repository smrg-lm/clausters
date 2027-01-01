//! Worker pool: fork-join execution of parallel-group stages.
//!
//! The conductor (the audio thread, inside `Engine::process_block`)
//! publishes one stage at a time; the workers and the conductor race
//! through it with an atomic cursor (work stealing), then the conductor
//! waits for completion and moves on. Stages never overlap, so a stage's
//! raw pointers are only dereferenced while the conductor's stack frame --
//! the owner of tree, buses and buffers -- is pinned in `run_stage`.
//! Publishing is seqlock-style (odd epoch = job being rewritten) and a
//! worker validates the epoch *after* registering in `active`, so a
//! late-waking worker can never read a job mid-rewrite.
//!
//! The hot path is syscall- and allocation-free: publishing is a handful
//! of atomic stores, waiting is bounded spinning. Workers that find no
//! work for a while park themselves (their `unpark` is the only syscall,
//! paid when transitioning from idle to busy, never per stage while hot).
//!
//! Correctness of concurrent access relies on the stage scheduler
//! (`node::NodeTree::process_parallel`): stage members are disjoint
//! subtrees touching pairwise disjoint buses, so any interleaving produces
//! the same samples as sequential execution -- parallel rendering is
//! **bit-identical** to single-threaded rendering.
//!
//! **When to fork is the pool's to decide** ([`Dispatch`]). A render forks
//! every stage: it has no deadline and wants the throughput. A driver with a
//! deadline (a device's callback, an embedder's) puts the pool in
//! [`Dispatch::Deadline`], where a stage is forked only while the callback's
//! load asks for it, over as many workers as the load needs: a worker waiting
//! for a stage spins through everything the conductor does alone, so a graph
//! one core carries pays for the workers in CPU and gets nothing back. The
//! load is what a block would cost on one thread -- its wall time, with each
//! forked stage's wall replaced by the work every thread did in it -- added
//! over the callback, which is what has the deadline. The pool rises when a
//! callback ends past its share, or inside one projected to run out of its
//! period once a part of it has gone by ([`PROJECT_AFTER`]), and comes down only after the load has stayed lower for
//! [`FALL_AFTER_NANOS`], so a load near a threshold does not flap. When the
//! driver's callback is answered ([`WorkerPool::rest`]) and leaves a long
//! idle, the workers park at once instead of spinning into it.
//!
//! **A stage's costliest units are taken first** ([`WorkerPool::run_stage`]),
//! by what each took the last time: one heavy unit left for the end is done by
//! one thread while the others wait for it.

use std::cell::{Cell, UnsafeCell};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, AtomicUsize, Ordering};
use std::thread::{self, JoinHandle};

use crate::dsp::buffer::Buffer;
use crate::dsp::{Buses, ProcessCtx, TransportCtx};
use crate::node::NodeTree;
use crate::server::meters::{Meters, Role, stamp};

const STATE_HOT: u8 = 0;
const STATE_PARKED: u8 = 1;

/// Spins before yielding, yields before parking.
const SPINS_BEFORE_YIELD: u32 = 4_000;
const YIELDS_BEFORE_PARK: u32 = 64;

/// **A thread's share of a callback's period the pool forks for**, rising:
/// a callback whose load is more than this share of its period forks, over
/// one worker for each further share it takes. Measured over the callback
/// rather than a block, since the deadline is the callback's and one slow
/// block inside a light callback misses nothing.
const RISE_SHARE: f64 = 0.7;
/// **A thread's share the pool comes down to**: fewer workers once the load
/// would fit them at this share. Below [`RISE_SHARE`], so between the two the
/// count stays where it is.
const FALL_SHARE: f64 = 0.5;
/// **The share of its period a callback is projected to pass before the pool
/// rises inside it**, without waiting for its end: a load that jumps.
const URGENT_SHARE: f64 = 0.9;
/// **The part of a callback that goes by before its finish is projected.**
/// Between two long callbacks a processor lowers its clock, and the first
/// blocks of the next one take twice what the rest will: judged by them, a
/// load one thread carries called for workers on every callback. A rise a
/// quarter into the period has the other three to catch up in.
const PROJECT_AFTER: f64 = 0.25;
/// The units of a stage that are ordered by their cost; the ones past them are
/// taken in the order they stand.
const ORDERED_UNITS: usize = 256;
/// **How long the load stays lower before the pool comes down**, in
/// nanoseconds of callbacks: half a second.
pub const FALL_AFTER_NANOS: u64 = 500_000_000;
/// **The idle a callback has to leave for its workers to park**, in
/// nanoseconds. A parked worker the next callback needs is woken late, and
/// a callback of a block or two has no time to lose to it: measured on
/// callbacks of 64 frames whose load came and went, parking into their
/// idle of about a millisecond made 12 of 2250 late where spinning through
/// it made none.
const REST_AFTER_NANOS: u64 = 2_000_000;
/// **The blocks the pool decides after when no callback is said to end.**
const WINDOW_BLOCKS: u64 = 64;

/// **How a pool decides to fork a stage.**
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Dispatch {
    /// Every stage of two units or more is forked over every worker: a
    /// render, which has no deadline and wants the throughput.
    #[default]
    Throughput,
    /// A stage is forked only while the callback's load asks for it, over
    /// the workers the load needs: a driver with a deadline, whose callback
    /// gets nothing from the CPU spent on workers once one core carries it.
    Deadline,
}

thread_local! {
    /// Marks pool worker threads (diagnostics; workers run the sequential
    /// traversal directly, so they never re-enter the pool).
    static IS_WORKER: Cell<bool> = const { Cell::new(false) };
}

/// One published stage, type-erased to raw pointers. Only dereferenced
/// between the epoch publish and stage completion, both inside the
/// conductor's `run_stage` frame, which keeps every pointee alive.
#[derive(Clone, Copy)]
struct Job {
    tree: *const NodeTree,
    stage: *const usize,
    stage_len: usize,
    buses: *const Buses,
    buffers: *const Option<Arc<Buffer>>,
    buffers_len: usize,
    sample_rate: f32,
    offset: usize,
    frames: usize,
    /// Carried so a worker's `ProcessCtx` is the conductor's: a stage runs in
    /// the same slice, so it is at the same place on the transport's axis.
    transport: TransportCtx,
    /// The conductor's server facts, likewise.
    server: crate::dsp::ServerFacts,
}

impl Job {
    const EMPTY: Job = Job {
        tree: std::ptr::null(),
        stage: std::ptr::null(),
        stage_len: 0,
        buses: std::ptr::null(),
        buffers: std::ptr::null(),
        buffers_len: 0,
        sample_rate: 0.0,
        offset: 0,
        frames: 0,
        transport: TransportCtx {
            position: 0,
            rolling: false,
            fade: 0.0,
            fade_step: 0.0,
            dim: 0.0,
            dim_step: 0.0,
            looping: None,
            pending_looping: None,
            recounted: None,
        },
        server: crate::dsp::ServerFacts {
            node_id: 0,
            output_channels: 0,
            input_channels: 0,
            running_synths: 0,
        },
    };
}

struct Shared {
    /// Written by the conductor strictly before the `epoch` Release store.
    job: UnsafeCell<Job>,
    /// The order the stage's first units are taken in, as places in it, written
    /// with `job`.
    order: UnsafeCell<[u16; ORDERED_UNITS]>,
    epoch: AtomicU64,
    /// Work-stealing cursor into the stage slice.
    cursor: AtomicUsize,
    /// Stage items not yet fully processed; the conductor waits on 0.
    remaining: AtomicUsize,
    /// Workers currently inside the grab loop. The conductor also waits on
    /// 0 so a straggler can never touch `cursor`/`job` across a republish.
    active: AtomicUsize,
    states: Box<[AtomicU8]>,
    /// How many workers the published stage is for: a worker at or past it
    /// lets the epoch go by. Written before the epoch's publish.
    wanted: AtomicUsize,
    /// The workers' busy nanoseconds in the stage, added before each leaves
    /// `active`, so the conductor reads them whole once `active` drains.
    work: AtomicU64,
    /// Set when the driver's callback is answered: a waiting worker parks
    /// at once rather than spinning. Cleared by the next publish.
    rest: AtomicBool,
    shutdown: AtomicBool,
    /// Each worker's thread as the scheduler knows it, set once it has
    /// started: what `server::rt` promotes and places the workers by.
    #[cfg(all(feature = "rtprio", target_os = "linux"))]
    started: Box<[std::sync::OnceLock<crate::server::rt::DspThread>]>,
}

// SAFETY: the raw pointers in `job` are only dereferenced under the
// publish/complete protocol described in the module docs.
unsafe impl Send for Shared {}
unsafe impl Sync for Shared {}

/// The pool. `WorkerPool::new(0, ...)` is a no-op pool: every stage runs
/// inline, sequentially -- the default for `engine_pair` and the whole test
/// suite.
pub struct WorkerPool {
    shared: Option<Arc<Shared>>,
    threads: Vec<JoinHandle<()>>,
    load: Load,
}

/// **The conductor's account of the load**, read and written on the audio
/// thread alone (cells: the workers never see the pool, only `Shared`).
#[derive(Default)]
struct Load {
    mode: Cell<Dispatch>,
    /// One block's period, in nanoseconds; 0 until a deadline is set.
    period: Cell<u64>,
    /// The workers a stage is forked over, in [`Dispatch::Deadline`].
    forking: Cell<usize>,
    /// Nanoseconds of callbacks in a row whose load asked for fewer than
    /// `forking`, and the most any of them asked for.
    lower: Cell<u64>,
    lower_peak: Cell<usize>,
    /// This block's forked stages: their wall time, and the work every
    /// thread did in them.
    forked_wall: Cell<u64>,
    forked_work: Cell<u64>,
    /// The last block's load, in nanoseconds (what it would cost on one
    /// thread).
    last: Cell<u64>,
    /// The callback under way: its blocks so far, their load and their wall
    /// time, in nanoseconds.
    blocks: Cell<u64>,
    used: Cell<u64>,
    wall: Cell<u64>,
    /// How long the callback under way has, in nanoseconds, where its driver
    /// said how many frames it is for; 0 where it did not.
    span: Cell<u64>,
    /// The load of the block before the last.
    before: Cell<u64>,
}

impl Load {
    /// The workers beside the conductor that carry `per_block` nanoseconds
    /// of load a block, each thread taking `share` of the period, at most
    /// `workers`.
    fn needs(&self, per_block: f64, share: f64, workers: usize) -> usize {
        let period = self.period.get().max(1) as f64;
        let threads = (per_block / (share * period)).ceil() as usize;
        threads.saturating_sub(1).min(workers)
    }

    /// Rises to `rise` workers if that is more than it forks over now.
    fn rise(&self, rise: usize) -> bool {
        if rise > self.forking.get() {
            self.forking.set(rise);
            self.lower.set(0);
            true
        } else {
            false
        }
    }

    /// **Closes the callback under way** and decides from its load: a rise
    /// at once, a fall once the load has stayed lower for
    /// [`FALL_AFTER_NANOS`]. Answers the time it left idle before its
    /// period ran out, in nanoseconds.
    fn close(&self, workers: usize) -> u64 {
        let blocks = self.blocks.replace(0);
        self.span.set(0);
        let used = self.used.replace(0);
        let wall = self.wall.replace(0);
        if blocks == 0 {
            return 0;
        }
        let span = blocks * self.period.get();
        let per_block = used as f64 / blocks as f64;
        if !self.rise(self.needs(per_block, RISE_SHARE, workers)) {
            let fall = self.needs(per_block, FALL_SHARE, workers);
            if fall >= self.forking.get() {
                self.lower.set(0);
            } else {
                let peak = if self.lower.get() == 0 {
                    fall
                } else {
                    self.lower_peak.get().max(fall)
                };
                let lower = self.lower.get() + span;
                if lower >= FALL_AFTER_NANOS {
                    self.forking.set(peak);
                    self.lower.set(0);
                } else {
                    self.lower.set(lower);
                    self.lower_peak.set(peak);
                }
            }
        }
        span.saturating_sub(wall)
    }
}

impl WorkerPool {
    /// `meters` gets one `Role::Dsp` slot per worker: what a worker took off
    /// the conductor, bracketed per stage. The conductor's own share of a
    /// stage is not counted here -- it is already inside the block the audio
    /// slot measures.
    pub fn new(workers: usize, meters: &Arc<Meters>) -> Self {
        if workers == 0 {
            return Self {
                shared: None,
                threads: Vec::new(),
                load: Load::default(),
            };
        }
        let shared = Arc::new(Shared {
            job: UnsafeCell::new(Job::EMPTY),
            order: UnsafeCell::new([0; ORDERED_UNITS]),
            epoch: AtomicU64::new(0),
            cursor: AtomicUsize::new(0),
            remaining: AtomicUsize::new(0),
            active: AtomicUsize::new(0),
            states: (0..workers).map(|_| AtomicU8::new(STATE_HOT)).collect(),
            wanted: AtomicUsize::new(workers),
            work: AtomicU64::new(0),
            rest: AtomicBool::new(false),
            shutdown: AtomicBool::new(false),
            #[cfg(all(feature = "rtprio", target_os = "linux"))]
            started: (0..workers).map(|_| Default::default()).collect(),
        });
        let threads = (0..workers)
            .map(|i| {
                let shared = Arc::clone(&shared);
                let meters = Arc::clone(meters);
                thread::Builder::new()
                    .name(format!("clausters-dsp-{i}"))
                    .spawn(move || worker_main(&shared, &meters, i))
                    .expect("failed to spawn DSP worker")
            })
            .collect();
        Self {
            shared: Some(shared),
            threads,
            load: Load::default(),
        }
    }

    pub fn worker_count(&self) -> usize {
        self.threads.len()
    }

    /// The workers' threads, once every one of them has started. Waits for
    /// them, so never on the audio thread.
    #[cfg(all(feature = "rtprio", target_os = "linux"))]
    pub fn dsp_threads(&self) -> Vec<crate::server::rt::DspThread> {
        let started = self.shared.iter().flat_map(|s| s.started.iter());
        started.map(|thread| *thread.wait()).collect()
    }

    /// **Sets how stages are forked**, and the period of one block a deadline
    /// is measured against (`BLOCK_SIZE / sample_rate`, in nanoseconds). A
    /// pool starts in [`Dispatch::Throughput`]; a deadline starts over no
    /// workers, until a callback's load asks for some.
    pub fn set_dispatch(&self, mode: Dispatch, period_nanos: u64) {
        let load = &self.load;
        load.mode.set(mode);
        load.period.set(period_nanos);
        load.forking.set(0);
        load.lower.set(0);
        load.lower_peak.set(0);
        load.blocks.set(0);
        load.used.set(0);
        load.wall.set(0);
        load.span.set(0);
    }

    /// **A driver's callback begins**, with `span_nanos` to be answered in.
    pub fn begin(&self, span_nanos: u64) {
        self.load.span.set(span_nanos);
    }

    /// How stages are forked.
    pub fn dispatch(&self) -> Dispatch {
        self.load.mode.get()
    }

    /// **The workers a stage is forked over now**: every one in
    /// [`Dispatch::Throughput`], what the load asks for in
    /// [`Dispatch::Deadline`].
    pub fn forking(&self) -> usize {
        match self.load.mode.get() {
            Dispatch::Throughput => self.threads.len(),
            Dispatch::Deadline => self.load.forking.get().min(self.threads.len()),
        }
    }

    /// **What the last block would have cost on one thread**, in
    /// nanoseconds: its wall time with each forked stage's wall replaced by
    /// the work every thread did in it.
    pub fn last_load(&self) -> u64 {
        self.load.last.get()
    }

    /// **Closes a block whose wall time was `wall_nanos`**: its load is
    /// reckoned and, in [`Dispatch::Deadline`], added to the callback under
    /// way. One that would end past `URGENT_SHARE` of its period, going on as
    /// its last two blocks did, rises at once rather than at its end, once
    /// `PROJECT_AFTER` of it has gone by. A driver that does not say how
    /// long its callback is ([`Self::begin`]) is judged by the blocks there
    /// were: two that average past that share. Arithmetic on cells -- RT-safe.
    pub fn end_block(&self, wall_nanos: u64) {
        let load = &self.load;
        let used =
            wall_nanos.saturating_sub(load.forked_wall.replace(0)) + load.forked_work.replace(0);
        let before = load.last.replace(used);
        load.before.set(before);
        if load.mode.get() != Dispatch::Deadline || self.threads.is_empty() {
            return;
        }
        let blocks = load.blocks.get() + 1;
        load.blocks.set(blocks);
        load.used.set(load.used.get() + used);
        load.wall.set(load.wall.get() + wall_nanos);
        let per_block = load.used.get() as f64 / blocks as f64;
        let (span, wall) = (load.span.get() as f64, load.wall.get() as f64);
        // what the blocks to come take: the last one alone may be a slow one
        let (per_block, urgent) = if span > 0.0 {
            let going = if blocks == 1 { used } else { used.min(before) } as f64;
            let left = (span / load.period.get().max(1) as f64 - blocks as f64).max(0.0);
            let ends = wall + left * going;
            (
                going,
                wall >= PROJECT_AFTER * span && ends > URGENT_SHARE * span,
            )
        } else {
            // one block alone may be a cold one; two that average past the
            // share are a load
            let share = if blocks == 1 { 1.0 } else { URGENT_SHARE };
            (per_block, per_block > share * load.period.get() as f64)
        };
        if urgent {
            load.rise(load.needs(per_block, RISE_SHARE, self.threads.len()));
        }
        if blocks >= WINDOW_BLOCKS {
            // a driver that never says its callback is answered is decided
            // for all the same, and its workers spin as before
            load.close(self.threads.len());
        }
    }

    /// **The driver's callback is answered**. In [`Dispatch::Deadline`] the
    /// callback's load is decided on, and when it leaves more than
    /// `REST_AFTER_NANOS` idle before its period runs out the workers park
    /// now instead of spinning into it; the next fork unparks those it needs.
    /// A shorter idle is spun through: waking a worker would cost the next
    /// callback more than the spin costs this one. Arithmetic and one relaxed
    /// store -- RT-safe.
    pub fn rest(&self) {
        let Some(shared) = &self.shared else {
            return;
        };
        if self.load.mode.get() == Dispatch::Deadline
            && self.load.close(self.threads.len()) < REST_AFTER_NANOS
        {
            return;
        }
        shared.rest.store(true, Ordering::Relaxed);
    }

    /// Runs one stage of a parallel group. Inline and sequential without
    /// workers; otherwise fork-join with the conductor participating.
    ///
    /// RT-safe on the conductor: atomics, bounded spinning and (at worst)
    /// `unpark` -- no allocation, no locks.
    pub(crate) fn run_stage(&self, tree: &NodeTree, stage: &[usize], ctx: &ProcessCtx) {
        let forking = self.forking();
        let Some(shared) = self.shared.as_ref().filter(|_| forking > 0) else {
            for &idx in stage {
                // SAFETY: sequential fallback -- single visitor by trivially
                // running one subtree at a time.
                unsafe { tree.process_index(idx, ctx, self) };
            }
            return;
        };
        let forked = stamp();

        // Publish, seqlock style. The odd epoch marks "writing": a worker
        // that observed the previous epoch but has not yet registered in
        // `active` re-validates the epoch after registering and backs off,
        // so `job` is never read while it is being rewritten. The bump and
        // the `active` drain below are SeqCst because they form a Dekker
        // pair with the worker's register-then-validate sequence.
        shared.epoch.fetch_add(1, Ordering::SeqCst);
        while shared.active.load(Ordering::SeqCst) != 0 {
            std::hint::spin_loop();
        }
        unsafe {
            *shared.job.get() = Job {
                tree,
                stage: stage.as_ptr(),
                stage_len: stage.len(),
                buses: ctx.buses,
                buffers: ctx.buffers.as_ptr(),
                buffers_len: ctx.buffers.len(),
                sample_rate: ctx.sample_rate,
                offset: ctx.offset,
                frames: ctx.frames,
                transport: ctx.transport,
                server: ctx.server,
            };
            costliest_first(tree, stage, &mut *shared.order.get());
        }
        shared.cursor.store(0, Ordering::Relaxed);
        shared.remaining.store(stage.len(), Ordering::Relaxed);
        shared.wanted.store(forking, Ordering::Relaxed);
        shared.rest.store(false, Ordering::Relaxed);
        shared.epoch.fetch_add(1, Ordering::SeqCst); // even: published
        // SeqCst against the worker's flag-then-check before it parks: one
        // of the two sees the other, so a worker never sleeps through this.
        for (i, t) in self.threads.iter().take(forking).enumerate() {
            if shared.states[i].load(Ordering::SeqCst) == STATE_PARKED {
                t.thread().unpark();
            }
        }

        // The conductor works the same queue.
        let working = stamp();
        loop {
            let k = shared.cursor.fetch_add(1, Ordering::AcqRel);
            if k >= stage.len() {
                break;
            }
            // SAFETY: the cursor hands each subtree to exactly one thread, and
            // the order was written before the publish.
            unsafe { run_unit(tree, taken(stage, &*shared.order.get(), k), ctx) };
            shared.remaining.fetch_sub(1, Ordering::Release);
        }
        let worked = working.elapsed_nanos();
        // Wait for the stage, then for stragglers to leave the grab loop --
        // only then may `cursor`/`job` be reused.
        while shared.remaining.load(Ordering::Acquire) != 0 {
            std::hint::spin_loop();
        }
        while shared.active.load(Ordering::Acquire) != 0 {
            std::hint::spin_loop();
        }
        // Every worker that joined added its work before leaving `active`.
        let load = &self.load;
        let work = worked + shared.work.swap(0, Ordering::Relaxed);
        load.forked_wall
            .set(load.forked_wall.get() + forked.elapsed_nanos());
        load.forked_work.set(load.forked_work.get() + work);
    }
}

impl Drop for WorkerPool {
    fn drop(&mut self) {
        if let Some(shared) = &self.shared {
            shared.shutdown.store(true, Ordering::Relaxed);
            shared.epoch.fetch_add(1, Ordering::Release); // wake spinners
            for t in &self.threads {
                t.thread().unpark();
            }
        }
        for t in self.threads.drain(..) {
            let _ = t.join();
        }
    }
}

/// **The stage's units in the order they are taken**, the costliest first by
/// what each took the last time it ran ([`NodeTree::unit_cost`]), into `order`.
/// A sort in place of the numbers on the stack -- RT-safe.
fn costliest_first(tree: &NodeTree, stage: &[usize], order: &mut [u16; ORDERED_UNITS]) {
    let mut by_cost = [0u64; ORDERED_UNITS];
    let n = stage.len().min(ORDERED_UNITS);
    for (at, (slot, &unit)) in by_cost.iter_mut().zip(stage).enumerate() {
        // the least first is the most first of what is left of the cost
        *slot = (u64::from(u32::MAX - tree.unit_cost(unit)) << 16) | at as u64;
    }
    by_cost[..n].sort_unstable();
    for (at, packed) in order.iter_mut().zip(&by_cost[..n]) {
        *at = (*packed & 0xffff) as u16;
    }
}

/// The unit taken `k`th of `stage`.
#[inline]
fn taken(stage: &[usize], order: &[u16; ORDERED_UNITS], k: usize) -> usize {
    stage[order.get(k).map_or(k, |&at| at as usize)]
}

/// Runs unit `unit` and keeps what it took.
///
/// # Safety
/// Single visitor of the subtree, as [`NodeTree::process_index_seq`].
unsafe fn run_unit(tree: &NodeTree, unit: usize, ctx: &ProcessCtx) {
    let took = stamp();
    unsafe { tree.process_index_seq(unit, ctx) };
    tree.set_unit_cost(unit, took.elapsed_nanos());
}

fn worker_main(shared: &Shared, meters: &Meters, me: usize) {
    IS_WORKER.set(true);
    // Workers process DSP in both RT and NRT renders: same FPU mode as the
    // conductor, or parallel renders would not be sample-identical.
    crate::dsp::denormals::flush_to_zero();
    #[cfg(all(feature = "rtprio", target_os = "linux"))]
    let _ = shared.started[me].set(crate::server::rt::DspThread::current());

    let mut seen = 0u64;
    'outer: loop {
        // Wait for a new epoch: spin hot, then yield, then park.
        let mut spins = 0u32;
        let epoch = loop {
            let e = shared.epoch.load(Ordering::Acquire);
            if e != seen && e.is_multiple_of(2) {
                if me < shared.wanted.load(Ordering::Relaxed) {
                    break e; // odd = the conductor is writing the next job
                }
                // a stage forked over fewer workers: let it go by, and keep
                // counting towards parking
                seen = e;
            }
            if shared.shutdown.load(Ordering::Relaxed) {
                return;
            }
            spins += 1;
            let resting = shared.rest.load(Ordering::Relaxed);
            if !resting && spins < SPINS_BEFORE_YIELD {
                std::hint::spin_loop();
            } else if !resting && spins < SPINS_BEFORE_YIELD + YIELDS_BEFORE_PARK {
                thread::yield_now();
            } else {
                shared.states[me].store(STATE_PARKED, Ordering::SeqCst);
                // Re-check after flagging to close the lost-wakeup window:
                // SeqCst against the conductor's publish-then-check.
                if shared.epoch.load(Ordering::SeqCst) == seen
                    && !shared.shutdown.load(Ordering::Relaxed)
                {
                    thread::park();
                }
                shared.states[me].store(STATE_HOT, Ordering::Relaxed);
                spins = 0;
            }
        };
        if shared.shutdown.load(Ordering::Relaxed) {
            return;
        }

        // Register, then re-validate. The conductor rewrites `job` only
        // behind an odd epoch after draining `active`, so an epoch still
        // unchanged *after* registering pins the job until we deregister;
        // a changed one means a republish slipped in -- back off and
        // retry. SeqCst: Dekker pair with the conductor's publish.
        shared.active.fetch_add(1, Ordering::SeqCst);
        if shared.epoch.load(Ordering::SeqCst) != epoch {
            shared.active.fetch_sub(1, Ordering::Release);
            continue 'outer;
        }
        seen = epoch;
        // SAFETY: `job` was written before the epoch publish observed
        // above, and cannot be rewritten while `active` holds our count.
        let job = unsafe { *shared.job.get() };
        if job.tree.is_null() {
            shared.active.fetch_sub(1, Ordering::Release);
            continue 'outer;
        }
        // SAFETY: pointees pinned by the conductor's `run_stage` frame.
        let tree = unsafe { &*job.tree };
        let stage = unsafe { std::slice::from_raw_parts(job.stage, job.stage_len) };
        let buffers = unsafe { std::slice::from_raw_parts(job.buffers, job.buffers_len) };
        let ctx = ProcessCtx {
            sample_rate: job.sample_rate,
            full_sample_rate: job.sample_rate,
            buses: unsafe { &*job.buses },
            buffers,
            local_buffers: &[],
            offset: job.offset,
            frames: job.frames,
            transport: job.transport,
            server: job.server,
        };
        // The bracket is the stage, not the subtree: two clock reads per
        // stage this worker joins, and what it measures is work rather than
        // the spinning and parking around it.
        let busy = stamp();
        loop {
            let k = shared.cursor.fetch_add(1, Ordering::AcqRel);
            if k >= stage.len() {
                break;
            }
            // SAFETY: the cursor hands each subtree to exactly one thread;
            // bus disjointness comes from the stage scheduler. The order is
            // the job's, pinned with it.
            unsafe { run_unit(tree, taken(stage, &*shared.order.get(), k), &ctx) };
            shared.remaining.fetch_sub(1, Ordering::Release);
        }
        let busy = busy.elapsed_nanos();
        meters.add(Role::Dsp, me as u32, busy);
        shared.work.fetch_add(busy, Ordering::Relaxed);
        shared.active.fetch_sub(1, Ordering::Release);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One block at 48 kHz, in nanoseconds.
    const PERIOD: u64 = 1_333_333;
    /// A callback of 1024 frames, in blocks.
    const CALLBACK: u64 = 16;

    fn pool(workers: usize) -> WorkerPool {
        let pool = WorkerPool::new(workers, &Meters::new(workers));
        pool.set_dispatch(Dispatch::Deadline, PERIOD);
        pool
    }

    /// Runs `callbacks` callbacks of [`CALLBACK`] blocks, each block `share`
    /// of its period, and wall time the same.
    fn load(pool: &WorkerPool, share: f64, callbacks: u64) {
        for _ in 0..callbacks {
            for _ in 0..CALLBACK {
                pool.end_block((share * PERIOD as f64) as u64);
            }
            pool.rest();
        }
    }

    /// The callbacks the pool waits before it comes down.
    const FALL: u64 = FALL_AFTER_NANOS.div_ceil(PERIOD * CALLBACK);

    /// **A load one thread carries forks nothing**, and a callback past the
    /// rising share forks from the next one, over the workers it needs.
    #[test]
    fn a_deadline_rises_by_the_callback_s_load() {
        let pool = pool(4);
        assert_eq!(pool.forking(), 0, "a deadline starts over no workers");
        load(&pool, 0.65, 100);
        assert_eq!(pool.forking(), 0, "under the share");
        load(&pool, 0.75, 1);
        assert_eq!(pool.forking(), 1, "one callback past it");
        load(&pool, 1.5, 1);
        assert_eq!(pool.forking(), 2, "past the period: two shares more");
        load(&pool, 9.0, 1);
        assert_eq!(pool.forking(), 4, "never past the pool");
    }

    /// **One slow block in a light callback forks nothing**, and a callback
    /// running out of its period rises inside it, at its second block.
    #[test]
    fn a_deadline_rises_inside_a_callback_only_when_it_runs_out() {
        let pool = pool(4);
        pool.end_block(PERIOD * 95 / 100);
        for _ in 1..CALLBACK {
            pool.end_block(PERIOD / 4);
        }
        assert_eq!(pool.forking(), 0, "a cold block");
        pool.rest();
        assert_eq!(pool.forking(), 0, "a light callback");

        pool.end_block(PERIOD * 95 / 100);
        assert_eq!(pool.forking(), 0, "one block may be cold");
        pool.end_block(PERIOD * 95 / 100);
        assert_eq!(pool.forking(), 1, "two are a load");
        pool.end_block(PERIOD * 3);
        assert_eq!(pool.forking(), 2, "and more of it");
    }

    /// **The cold blocks of a long callback fork nothing**, and a load that
    /// would end past its period does once a quarter of it has gone by.
    #[test]
    fn a_cold_clock_is_not_a_load() {
        let long = || {
            let pool = pool(4);
            pool.begin(32 * PERIOD);
            pool
        };
        let cold = long();
        for block in 0..32 {
            let share = if block < 6 { 130 } else { 60 };
            cold.end_block(PERIOD * share / 100);
            assert_eq!(cold.forking(), 0, "block {block}");
        }
        cold.rest();
        assert_eq!(cold.forking(), 1, "the callback whole was past its share");

        let heavy = long();
        let mut at = None;
        for block in 0..32 {
            heavy.end_block(PERIOD * 130 / 100);
            if heavy.forking() > 0 {
                at.get_or_insert(block);
            }
        }
        assert_eq!(at, Some(6), "a quarter in");
    }

    /// **The costliest unit is taken first**, and a stage of more units than
    /// are ordered takes each of them once.
    #[test]
    fn the_costliest_is_taken_first() {
        let tree = NodeTree::new();
        for (unit, cost) in [(3, 50), (4, 900), (5, 200)] {
            tree.set_unit_cost(unit, cost);
        }
        let mut order = [0; ORDERED_UNITS];
        let stage = [3, 4, 5];
        costliest_first(&tree, &stage, &mut order);
        let all: Vec<usize> = (0..3).map(|k| taken(&stage, &order, k)).collect();
        assert_eq!(all, [4, 5, 3]);
        let many: Vec<usize> = (0..ORDERED_UNITS + 40).collect();
        costliest_first(&tree, &many, &mut order);
        let mut all: Vec<usize> = (0..many.len()).map(|k| taken(&many, &order, k)).collect();
        assert_eq!(all[..3], [4, 5, 3]);
        all.sort_unstable();
        assert_eq!(all, many);
    }

    /// **The pool comes down only after the load has stayed lower**, to the
    /// most any callback of that while asked for, and a load between the
    /// two shares keeps the count it has.
    #[test]
    fn a_deadline_comes_down_after_a_while() {
        let pool = pool(4);
        load(&pool, 1.5, 1);
        assert_eq!(pool.forking(), 2);
        load(&pool, 0.9, FALL - 1);
        assert_eq!(pool.forking(), 2, "not yet");
        load(&pool, 0.9, 1);
        assert_eq!(pool.forking(), 1, "a while lower");

        // between the shares: neither rises nor falls
        load(&pool, 0.6, 10 * FALL);
        assert_eq!(pool.forking(), 1, "inside the band");

        // a lower while broken by one callback that asks for the count again
        load(&pool, 0.2, FALL - 1);
        load(&pool, 0.9, 1);
        load(&pool, 0.2, FALL - 1);
        assert_eq!(pool.forking(), 1, "the while starts over");
        load(&pool, 0.2, 1);
        assert_eq!(pool.forking(), 0, "a while lower again");
    }

    /// **The workers rest only after a callback that leaves a long idle**:
    /// a short one is spun through.
    #[test]
    fn a_deadline_rests_only_into_a_long_idle() {
        let pool = pool(2);
        let rest = |pool: &WorkerPool| {
            pool.shared
                .as_ref()
                .unwrap()
                .rest
                .swap(false, Ordering::Relaxed)
        };
        pool.end_block(PERIOD / 2);
        pool.rest();
        assert!(
            !rest(&pool),
            "a block's callback leaves under a millisecond"
        );
        for _ in 0..CALLBACK {
            pool.end_block(PERIOD / 2);
        }
        pool.rest();
        assert!(rest(&pool), "a long callback half idle");
    }

    /// **A render forks over every worker**, whatever its load, and rests
    /// when it is told to.
    #[test]
    fn a_render_forks_over_every_worker() {
        let pool = WorkerPool::new(3, &Meters::new(3));
        assert_eq!(pool.dispatch(), Dispatch::Throughput);
        for _ in 0..10 {
            pool.end_block(PERIOD / 100);
        }
        assert_eq!(pool.forking(), 3);
        assert_eq!(pool.last_load(), PERIOD / 100);
    }
}
