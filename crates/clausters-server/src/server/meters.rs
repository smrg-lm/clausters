//! Where the server's time goes: a load meter per **role**.
//!
//! `/server_status` reports one number for the whole engine -- the audio
//! thread's per-block load. That answers *is the server keeping up* and not
//! *what is it spending the time on*, which is the question a slow session
//! actually asks: a def compiling, a file loading, a burst of commands and the
//! DSP itself all cost, and only one of them shows in that number.
//!
//! **The server times itself; it does not ask the operating system.** Each
//! piece of work brackets itself with [`stamp`] and adds the elapsed nanos to
//! its slot, so the measurement is the same on every platform and needs no
//! per-OS thread-inspection API. [`std::time::Instant`] is
//! `clock_gettime(CLOCK_MONOTONIC)` through the vDSO on Linux,
//! `mach_absolute_time` on macOS and `QueryPerformanceCounter` on Windows --
//! no allocation, no lock, no kernel trap, so a bracket is legal on the audio
//! thread (the same reasoning the engine's own CPU meter is built on). On
//! `wasm32` `Instant::now` panics, so there the stamp is inert and every slot
//! reports zero, exactly as the engine's meter does.
//!
//! **A table that cannot time says so.** Zero seconds reads as *idle*, which
//! is the one direction a meter must not be wrong in, so a table knows whether
//! it has a clock ([`Meters::timed`]) and the replies built from it carry
//! **no value** where there is none rather than a zero -- `/server_load`'s
//! seconds, `/server_status`'s CPU figures. What an untimed table still knows
//! is how many times each role ran, which is counted and not timed. An engine
//! in a page is the case: it runs inside an AudioWorklet, whose scope has no
//! clock fine enough to time a block (`clients/web/PLAN.md`, "An engine in a
//! page has no clock").
//!
//! **A role, not a thread.** What is measured is the work, not the thread that
//! happened to run it: the callback's block, one stage of a parallel group, a
//! serving turn, an NRT job, a Faust compilation. That is what makes the
//! reading portable -- a build where one of those runs somewhere else reports
//! the same roles -- and it is why the wire says `dsp 2` rather than a thread
//! name or a thread id. It is also what lets a role be **several threads**: a
//! `DiskIn` or `DiskOut` node owns an I/O thread of its own, there are as many
//! as there are such nodes, and all of one kind add to one slot -- the table
//! says how much time went into streaming, not which node spent it.
//!
//! **Busy over wall time, not per cent of a core.** A slot accumulates the
//! time work was *in progress*. A DSP worker spinning for the next stage is
//! burning a core and is not busy here, which is the honest reading for the
//! question this answers (how much of the block budget the stage took); a
//! system-level profiler is the tool for the other one.
//!
//! **Cumulative, and the window belongs to the reader.** Slots only ever grow,
//! so any number of clients can each measure their own interval by
//! differencing two reports -- unlike `Counters::take_peak_cpu`, whose reset
//! makes two pollers steal each other's window.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

/// What a slot measures. Roles with several *slots* (only `Dsp` today) carry
/// an index; the rest are always index `0`, however many threads add to them.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Role {
    /// The audio callback's whole block: draining commands, running the tree
    /// and handing back garbage. The conductor's share of a parallel group is
    /// here and not in [`Role::Dsp`], since it is the same thread doing it.
    Audio,
    /// One DSP worker thread, by index: the stages it took off the conductor.
    Dsp,
    /// The serving turn -- decoding a packet, translating it, pumping the
    /// subscriptions, collecting what finished. Never the blocking wait for
    /// the next packet.
    Net,
    /// The NRT job queue: reading and writing soundfiles, `/buffer_gen`, the
    /// writes into a buffer.
    Nrt,
    /// Compiling a FaustDef.
    Faust,
    /// Streaming soundfiles off the disk: the decoding every `DiskIn` node's
    /// reader thread does, all of them together.
    DiskIn,
    /// Streaming to soundfiles: the writing every `DiskOut` node's writer
    /// thread does, all of them together.
    DiskOut,
}

impl Role {
    /// The name the wire and both clients use.
    pub fn as_str(self) -> &'static str {
        match self {
            Role::Audio => "audio",
            Role::Dsp => "dsp",
            Role::Net => "net",
            Role::Nrt => "nrt",
            Role::Faust => "faust",
            Role::DiskIn => "disk-in",
            Role::DiskOut => "disk-out",
        }
    }
}

/// A part of one role's work, metered beside the role so a profile can say
/// where inside the block, or inside the serving turn, the time went.
///
/// Unlike a per-node reading these cost a few clock reads per block and per
/// turn, so they are always on: a profile differences them like any other
/// cumulative figure.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Phase {
    /// Applying commands: the drained FIFO at the block start and the timed
    /// bundles, lanes and transport edges that cut the block.
    Commands,
    /// Running the node tree, every slice of the block.
    Nodes,
    /// Publishing the block: the clocks, the taps and the per-bus levels.
    Publish,
    /// Feeding the event lanes.
    Lanes,
    /// The control and audio bus streams (`/bus_stream`).
    Streams,
    /// The audio tap streams (`/bus_tapStream`).
    TapStreams,
    /// The buffer streams (`/buffer_stream`).
    BufferStreams,
    /// Collecting what finished: garbage, node events, replies and async
    /// results.
    Collect,
}

impl Phase {
    /// Every phase, in wire order.
    pub const ALL: [Phase; 8] = [
        Phase::Commands,
        Phase::Nodes,
        Phase::Publish,
        Phase::Lanes,
        Phase::Streams,
        Phase::TapStreams,
        Phase::BufferStreams,
        Phase::Collect,
    ];

    /// The role whose work this is part of.
    pub fn role(self) -> Role {
        match self {
            Phase::Commands | Phase::Nodes | Phase::Publish => Role::Audio,
            _ => Role::Net,
        }
    }

    /// The name the wire and both clients use.
    pub fn as_str(self) -> &'static str {
        match self {
            Phase::Commands => "commands",
            Phase::Nodes => "nodes",
            Phase::Publish => "publish",
            Phase::Lanes => "lanes",
            Phase::Streams => "streams",
            Phase::TapStreams => "tap-streams",
            Phase::BufferStreams => "buffer-streams",
            Phase::Collect => "collect",
        }
    }
}

/// One phase's reading, as [`Meters::phases`] renders it.
#[derive(Clone, Copy, Debug)]
pub struct PhaseLoad {
    pub phase: Phase,
    /// Seconds of work since boot.
    pub busy: f64,
    pub calls: u64,
}

/// Roles past the audio slot and the workers: net, nrt, (with the feature)
/// faust, and the two disk roles. A build without `faust` has no compiler
/// thread, so it reports no such role rather than a row that can only ever
/// read zero.
#[cfg(feature = "faust")]
const TAIL_ROLES: [Role; 5] = [
    Role::Net,
    Role::Nrt,
    Role::Faust,
    Role::DiskIn,
    Role::DiskOut,
];
#[cfg(not(feature = "faust"))]
const TAIL_ROLES: [Role; 4] = [Role::Net, Role::Nrt, Role::DiskIn, Role::DiskOut];

#[derive(Debug)]
struct Slot {
    role: Role,
    index: u32,
    /// Nanoseconds of work, since boot. Relaxed: a reader wants a recent
    /// value, not a synchronized one.
    busy_nanos: AtomicU64,
    /// Times the work ran -- blocks, stages, turns, jobs, compilations.
    calls: AtomicU64,
}

impl Slot {
    fn new(role: Role, index: u32) -> Self {
        Self {
            role,
            index,
            busy_nanos: AtomicU64::new(0),
            calls: AtomicU64::new(0),
        }
    }

    fn add(&self, nanos: u64, calls: u64) {
        self.busy_nanos.fetch_add(nanos, Ordering::Relaxed);
        self.calls.fetch_add(calls, Ordering::Relaxed);
    }
}

/// One role's reading, as [`Meters::report`] renders it.
#[derive(Clone, Copy, Debug)]
pub struct Load {
    pub role: Role,
    pub index: u32,
    /// Seconds of work since boot.
    pub busy: f64,
    pub calls: u64,
}

/// The server's load table. Built at boot with one slot per role (and one per
/// DSP worker), never resized, never locked.
#[derive(Debug)]
pub struct Meters {
    /// The audio block's slot and the workers', by index.
    slots: Box<[Slot]>,
    /// The slots of the threads that are the server's and not the engine's,
    /// in [`TAIL_ROLES`] order: shared with the table of an engine that takes
    /// this one's place ([`Meters::after`]), so a thread started over one
    /// table is read in the next.
    tail: Arc<[Slot]>,
    /// One slot per [`Phase`], in [`Phase::ALL`] order.
    phases: Box<[Slot]>,
    workers: usize,
    /// Whether this build has a clock to bracket work with.
    timed: bool,
    /// Samples a stream reader played as silence because its ring was empty
    /// where it needed a frame (`dsp::stream`). Counted, never timed.
    starved: AtomicU64,
    #[cfg(not(target_arch = "wasm32"))]
    epoch: std::time::Instant,
}

impl Meters {
    /// The table for a server with `workers` DSP worker threads.
    pub fn new(workers: usize) -> Arc<Self> {
        Self::build(workers, cfg!(not(target_arch = "wasm32")))
    }

    /// The table of a build with no clock -- what [`Meters::new`] is on
    /// `wasm32`, here so a native test reads the replies such a server gives.
    /// It counts every run and times none.
    pub fn untimed(workers: usize) -> Arc<Self> {
        Self::build(workers, false)
    }

    fn build(workers: usize, timed: bool) -> Arc<Self> {
        Arc::new(Self {
            slots: Self::engine_slots(workers),
            tail: TAIL_ROLES.iter().map(|&role| Slot::new(role, 0)).collect(),
            phases: Phase::ALL
                .iter()
                .map(|phase| Slot::new(phase.role(), 0))
                .collect(),
            workers,
            timed,
            starved: AtomicU64::new(0),
            #[cfg(not(target_arch = "wasm32"))]
            epoch: std::time::Instant::now(),
        })
    }

    fn engine_slots(workers: usize) -> Box<[Slot]> {
        std::iter::once(Slot::new(Role::Audio, 0))
            .chain((0..workers).map(|i| Slot::new(Role::Dsp, i as u32)))
            .collect()
    }

    /// **The table of an engine with `workers` DSP threads taking the place
    /// of this one's**: everything counted so far carried on, the server's
    /// own threads sharing their slots with it, and a worker there was not
    /// before starting at nothing.
    pub fn after(&self, workers: usize) -> Arc<Self> {
        let carried = |slots: Box<[Slot]>, from: &[Slot]| {
            for (slot, was) in slots.iter().zip(from) {
                slot.add(
                    was.busy_nanos.load(Ordering::Relaxed),
                    was.calls.load(Ordering::Relaxed),
                );
            }
            slots
        };
        let phases = Phase::ALL
            .iter()
            .map(|phase| Slot::new(phase.role(), 0))
            .collect();
        Arc::new(Self {
            slots: carried(Self::engine_slots(workers), &self.slots),
            tail: Arc::clone(&self.tail),
            phases: carried(phases, &self.phases),
            workers,
            timed: self.timed,
            starved: AtomicU64::new(self.starved()),
            #[cfg(not(target_arch = "wasm32"))]
            epoch: self.epoch,
        })
    }

    /// A table nobody reads -- for the engines and worker threads that tests
    /// and offline renders build, where there is no `/server_load` to answer.
    pub fn detached() -> Arc<Self> {
        Self::new(0)
    }

    fn slot_of(&self, role: Role, index: u32) -> Option<&Slot> {
        match role {
            Role::Audio => self.slots.first(),
            Role::Dsp => {
                if index as usize >= self.workers {
                    return None;
                }
                self.slots.get(1 + index as usize)
            }
            other => self.tail.iter().find(|slot| slot.role == other),
        }
    }

    /// Adds `samples` played as silence by a stream reader that ran out of
    /// lead. An atomic add: legal on the audio thread.
    pub fn starve(&self, samples: u64) {
        self.starved.fetch_add(samples, Ordering::Relaxed);
    }

    /// The samples stream readers played as silence for want of a frame,
    /// since boot.
    pub fn starved(&self) -> u64 {
        self.starved.load(Ordering::Relaxed)
    }

    /// Whether the seconds this table reports were measured. `false` for a
    /// build with no clock, whose every `busy` and whose `uptime` are not a
    /// reading of zero but no reading at all.
    pub fn timed(&self) -> bool {
        self.timed
    }

    /// Accounts one run of `role`'s work. Allocation-free and lock-free: two
    /// relaxed read-modify-writes, so the audio thread may call it. An untimed
    /// table counts the run and keeps no time for it.
    pub fn add(&self, role: Role, index: u32, nanos: u64) {
        if let Some(slot) = self.slot_of(role, index) {
            if self.timed {
                slot.busy_nanos.fetch_add(nanos, Ordering::Relaxed);
            }
            slot.calls.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// Accounts one run of a [`Phase`], as [`add`](Self::add) does a role's.
    pub fn add_phase(&self, phase: Phase, nanos: u64) {
        let slot = &self.phases[phase as usize];
        if self.timed {
            slot.busy_nanos.fetch_add(nanos, Ordering::Relaxed);
        }
        slot.calls.fetch_add(1, Ordering::Relaxed);
    }

    /// Every phase, in [`Phase::ALL`] order. Allocates.
    pub fn phases(&self) -> Vec<PhaseLoad> {
        Phase::ALL
            .iter()
            .zip(self.phases.iter())
            .map(|(&phase, s)| PhaseLoad {
                phase,
                busy: s.busy_nanos.load(Ordering::Relaxed) as f64 / 1e9,
                calls: s.calls.load(Ordering::Relaxed),
            })
            .collect()
    }

    /// Seconds since the table was built -- the wall time the busy figures are
    /// a fraction of. `0.0` for a table that is not [`timed`](Self::timed).
    pub fn uptime(&self) -> f64 {
        if !self.timed {
            return 0.0;
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.epoch.elapsed().as_secs_f64()
        }
        #[cfg(target_arch = "wasm32")]
        {
            0.0
        }
    }

    /// Every slot, in wire order: audio, the workers by index, then net, nrt,
    /// faust and the two disk roles. Allocates, so it is the network thread's
    /// call and not the audio thread's.
    pub fn report(&self) -> Vec<Load> {
        self.slots
            .iter()
            .chain(self.tail.iter())
            .map(|s| Load {
                role: s.role,
                index: s.index,
                busy: s.busy_nanos.load(Ordering::Relaxed) as f64 / 1e9,
                calls: s.calls.load(Ordering::Relaxed),
            })
            .collect()
    }
}

/// The start of a bracket. Read it back with [`Stamp::elapsed_nanos`] and hand
/// that to [`Meters::add`].
#[derive(Clone, Copy)]
pub struct Stamp {
    #[cfg(not(target_arch = "wasm32"))]
    at: std::time::Instant,
}

/// Opens a bracket. RT-safe (see the module docs); inert on wasm32.
pub fn stamp() -> Stamp {
    Stamp {
        #[cfg(not(target_arch = "wasm32"))]
        at: std::time::Instant::now(),
    }
}

impl Stamp {
    /// Nanoseconds since the bracket opened; `0` on wasm32.
    pub fn elapsed_nanos(self) -> u64 {
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.at.elapsed().as_nanos() as u64
        }
        #[cfg(target_arch = "wasm32")]
        {
            0
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_report_lists_every_role_and_one_slot_per_worker() {
        let meters = Meters::new(3);
        let report = meters.report();
        assert_eq!(report.len(), 4 + TAIL_ROLES.len());
        assert_eq!(report[0].role, Role::Audio);
        assert_eq!(report[3].index, 2);
        assert!(report.iter().all(|l| l.busy == 0.0 && l.calls == 0));
    }

    #[test]
    fn adding_accumulates_on_the_named_slot_only() {
        let meters = Meters::new(2);
        meters.add(Role::Dsp, 1, 1_000_000);
        meters.add(Role::Dsp, 1, 500_000);
        let report = meters.report();
        let dsp1 = report
            .iter()
            .find(|l| l.role == Role::Dsp && l.index == 1)
            .unwrap();
        assert_eq!(dsp1.calls, 2);
        assert!((dsp1.busy - 0.0015).abs() < 1e-9);
        assert!(report.iter().filter(|l| l.calls > 0).count() == 1);
    }

    #[test]
    fn several_threads_add_to_one_role() {
        // A disk role is one slot however many nodes stream: each thread adds
        // its own stretches and the row is their sum.
        let meters = Meters::new(0);
        let threads: Vec<_> = (0..3)
            .map(|_| {
                let meters = Arc::clone(&meters);
                std::thread::spawn(move || meters.add(Role::DiskIn, 0, 2_000_000))
            })
            .collect();
        for t in threads {
            t.join().unwrap();
        }
        let report = meters.report();
        let row = report.iter().find(|l| l.role == Role::DiskIn).unwrap();
        assert_eq!(row.calls, 3);
        assert!((row.busy - 0.006).abs() < 1e-9);
        let out = report.iter().find(|l| l.role == Role::DiskOut).unwrap();
        assert_eq!(out.calls, 0, "the other direction is its own row");
    }

    #[test]
    fn an_untimed_table_counts_runs_and_keeps_no_time() {
        let meters = Meters::untimed(0);
        assert!(!meters.timed());
        assert!(Meters::new(0).timed(), "a native build has a clock");
        meters.add(Role::Audio, 0, 5_000_000);
        meters.add(Role::Audio, 0, 0);
        let audio = meters.report()[0];
        assert_eq!(audio.calls, 2, "the runs are counted");
        assert_eq!(audio.busy, 0.0, "and no time is kept for them");
        assert_eq!(meters.uptime(), 0.0);
    }

    #[test]
    fn a_phase_accumulates_on_its_own_row() {
        let meters = Meters::new(0);
        meters.add_phase(Phase::Publish, 3_000);
        meters.add_phase(Phase::Publish, 1_000);
        let phases = meters.phases();
        assert_eq!(phases.len(), Phase::ALL.len());
        let publish = phases.iter().find(|p| p.phase == Phase::Publish).unwrap();
        assert_eq!(publish.calls, 2);
        assert!((publish.busy - 4e-6).abs() < 1e-12);
        assert_eq!(publish.phase.role(), Role::Audio);
        assert!(phases.iter().filter(|p| p.calls > 0).count() == 1);
        assert!(
            meters.report().iter().all(|l| l.calls == 0),
            "no role moved"
        );
    }

    #[test]
    fn the_next_engines_table_goes_on_from_this_one() {
        let was = Meters::new(1);
        was.add(Role::Audio, 0, 1_000);
        was.add(Role::Dsp, 0, 1_000);
        was.starve(7);
        let next = was.after(3);
        // a thread of the server's still holds the first table
        was.add(Role::Nrt, 0, 1_000);
        next.add(Role::Dsp, 2, 1_000);
        let calls = |role: Role| {
            let report = next.report();
            let of = report.iter().filter(|l| l.role == role);
            of.map(|l| l.calls).collect::<Vec<_>>()
        };
        assert_eq!(calls(Role::Audio), [1]);
        assert_eq!(calls(Role::Dsp), [1, 0, 1]);
        assert_eq!(calls(Role::Nrt), [1], "read in the table in use");
        assert_eq!(next.starved(), 7);
    }

    #[test]
    fn a_worker_index_the_server_does_not_have_is_dropped() {
        let meters = Meters::new(1);
        meters.add(Role::Dsp, 7, 1_000);
        assert!(meters.report().iter().all(|l| l.calls == 0));
    }
}
