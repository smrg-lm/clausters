//! Experimental real-time tuning, compiled only with the `rtprio` feature --
//! everything platform-specific the default build must not carry. With the
//! feature on, cpal promotes the audio callback thread to SCHED_FIFO/RR
//! (RTKit over DBus via `audio_thread_priority`); this module adds the pieces
//! around that promotion:
//!
//! - the **scheduling diagnostic**: the callback thread publishes the policy
//!   the kernel actually gave it (a promotion can fail silently) and
//!   [`spawn_diag_report`] logs it shortly after boot;
//! - the **core reservation**: while the audio thread computes, nothing but
//!   the server's own DSP runs on the other hardware thread of its core. Two
//!   programs on one core share its execution units, and a block that takes
//!   63 % of its budget alone takes 108 to 118 % beside a busy neighbour, with
//!   nothing preempting it. [`arrange`] makes the group the kernel's core
//!   scheduling keeps together, and the callback joins it;
//! - **where the DSP runs** (`--pin`, [`place`]): the fastest cores of a
//!   hybrid CPU unless something else was asked for, since the real-time
//!   scheduler places a thread for latency and not for the core's speed. The
//!   callback thread moves itself on its first callback (it is spawned deep
//!   inside cpal/PipeWire) and [`arrange`] moves the workers; the diagnostic
//!   says which CPU the callback runs on;
//! - the **SIGXCPU guard**: RTKit imposes `RLIMIT_RTTIME` on the thread it
//!   promotes, so sustained >100% load -- where the callback no longer sleeps
//!   between cycles -- makes the kernel raise SIGXCPU, which by default kills
//!   the process with a core dump. [`install_sigxcpu_guard`] replaces that
//!   with a demotion of the audio thread back to SCHED_OTHER: the audio
//!   degrades, the server survives. The device's own start arms it, in
//!   whatever program it is, through [`adopt_sigxcpu_guard`], which leaves a disposition the host process
//!   chose in place.
//!
//! Linux only; every entry point is a documented no-op elsewhere. The CPU
//! meter is deliberately *not* here: it is portable and RT-safe, and lives in
//! `Engine::process_block` unconditionally.

use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU64, Ordering};

/// CPUs the audio callback thread may run on, a bit per CPU over the first
/// 1024; all clear = anywhere. Written by [`arrange`] *before* the stream
/// exists, read by [`RtSetup`] on the thread's first callback.
static PIN_AUDIO: [AtomicU64; 16] = [const { AtomicU64::new(0) }; 16];

/// What [`place`] asked for; [`Placement::Fastest`] until it is called.
static PLACEMENT: std::sync::Mutex<Placement> = std::sync::Mutex::new(Placement::Fastest);

/// The thread that holds the core group the DSP threads share, `0` while
/// there is none (no kernel support, or [`arrange`] has not run). It is
/// parked for the life of the process, so the group outlives every stream
/// and every pool of workers.
#[cfg(target_os = "linux")]
static CORE_GROUP: AtomicI32 = AtomicI32::new(0);

/// Whether the audio callback thread is to join the core group: every worker
/// it waits for is real-time too.
#[cfg(target_os = "linux")]
static RESERVE: AtomicBool = AtomicBool::new(false);

/// The DSP workers that were promoted, for the SIGXCPU guard to demote with
/// the audio thread; `0` = no more.
#[cfg(target_os = "linux")]
static WORKER_TIDS: [AtomicI32; 64] = [const { AtomicI32::new(0) }; 64];

/// Whether the audio callback thread joined the core group.
#[cfg(target_os = "linux")]
static CORE_RESERVED: AtomicBool = AtomicBool::new(false);

/// Where the audio callback thread and the DSP workers may run (`--pin`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Placement {
    /// On the machine's fastest cores ([`fastest_cpus`]), the kernel balancing
    /// them there; anywhere, where the cores do not differ.
    #[default]
    Fastest,
    /// Wherever the kernel puts them.
    Anywhere,
    /// The audio thread on the first CPU, the workers round-robin over the
    /// others.
    Cpus(Vec<usize>),
}

/// The CPU the audio callback ran on when the diagnostic was read (`-1`
/// until then).
#[cfg(target_os = "linux")]
static AUDIO_CPU: AtomicI32 = AtomicI32::new(-1);

/// Kernel tid of the audio callback thread, published on its first callback
/// (`0` until then) -- the thread the SIGXCPU guard demotes.
#[cfg(target_os = "linux")]
static AUDIO_TID: AtomicI32 = AtomicI32::new(0);

/// Scheduling policy the audio callback thread actually got
/// (`sched_getscheduler`: `SCHED_OTHER` = 0, `SCHED_FIFO` = 1, `SCHED_RR` =
/// 2; `-1` = not yet published).
#[cfg(target_os = "linux")]
static POLICY: AtomicI32 = AtomicI32::new(-1);

/// `sched_priority` of the audio callback thread; meaningful for
/// `SCHED_FIFO`/`SCHED_RR` only.
#[cfg(target_os = "linux")]
static PRIORITY: AtomicI32 = AtomicI32::new(0);

/// RTKit promotes with this flag OR'd into the policy, and it sticks: the
/// kernel refuses an unprivileged `sched_setscheduler` that would *clear* it
/// (EPERM), so any later policy change on the thread -- the SIGXCPU demotion --
/// must keep it OR'd in, and any policy read must mask it out.
#[cfg(target_os = "linux")]
const SCHED_RESET_ON_FORK: i32 = 0x4000_0000;

/// Says where the DSP runs. Call before the backend starts.
pub fn place(placement: Placement) {
    *PLACEMENT.lock().unwrap_or_else(|e| e.into_inner()) = placement;
}

/// A thread that computes audio, as the scheduler knows it: what a DSP worker
/// says of itself when it starts, for [`arrange`] to act on.
#[cfg(target_os = "linux")]
#[derive(Clone, Copy)]
pub struct DspThread {
    tid: i32,
    /// What a promotion names the thread by; `None` if the thread could not
    /// be read, and then it is not promoted.
    info: Option<audio_thread_priority::RtPriorityThreadInfo>,
}

#[cfg(target_os = "linux")]
impl DspThread {
    /// The calling thread.
    pub fn current() -> Self {
        Self {
            tid: thread_id(),
            info: audio_thread_priority::get_current_thread_info().ok(),
        }
    }

    /// Asks for real-time scheduling for it, by the path the audio callback
    /// thread is promoted by.
    fn promote(&self) -> Result<(), String> {
        let info = self.info.ok_or("the thread could not be read")?;
        // No frame count: the budget it sets is raised by `lift_rttime`.
        audio_thread_priority::promote_thread_to_real_time(info, 0, 48_000)
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
}

/// The calling thread's kernel id.
#[cfg(target_os = "linux")]
fn thread_id() -> i32 {
    // SAFETY: gettid never fails.
    unsafe { libc::syscall(libc::SYS_gettid) as i32 }
}

/// One core-scheduling call on thread `tid` (`0` = the calling thread).
#[cfg(target_os = "linux")]
fn core_group(command: libc::c_int, tid: i32) -> bool {
    // SAFETY: a scheduling request on a thread of this process; it takes no
    // pointer.
    unsafe {
        libc::prctl(
            libc::PR_SCHED_CORE,
            command as libc::c_ulong,
            tid as libc::c_ulong,
            libc::PR_SCHED_CORE_SCOPE_THREAD as libc::c_ulong,
            0 as libc::c_ulong,
        ) == 0
    }
}

/// **Places the threads that compute the audio**, before the stream that runs
/// them exists: the DSP `workers`, now, and the callback thread, on its first
/// callback. The device's own start calls it, so a server in a program that
/// embeds it is arranged as the binary is.
///
/// **The workers are real-time as the callback is.** The callback waits for
/// them inside the block, so a worker any program can take the CPU from makes
/// the callback as late as that program likes: with ten busy processes beside
/// a graph on three workers, a block came 35 ms late.
///
/// The audio thread and its workers are **one core group**: the kernel runs
/// no other program on a core's second hardware thread while one of them is
/// on the first. They share a group rather than having one each, because a
/// worker held off its core until the callback ended would never be done. A
/// group is made only of real-time threads -- the kernel weighs an ordinary
/// one of a group against everybody else's, which takes the CPU from it more
/// than having no group does -- so a refused promotion leaves the cores
/// shared.
///
/// Only a driver paced by a device is arranged; an offline render has no
/// deadline to keep and takes no core from anybody.
#[cfg(target_os = "linux")]
pub fn arrange(workers: &[DspThread]) {
    // the stream about to be opened says its own
    POLICY.store(-1, Ordering::Relaxed);
    let refused = workers.iter().find_map(|w| w.promote().err());
    if !workers.is_empty() {
        lift_rttime();
    }
    match &refused {
        None => {
            for (slot, tid) in WORKER_TIDS
                .iter()
                .zip(workers.iter().map(|w| w.tid).chain(std::iter::repeat(0)))
            {
                slot.store(tid, Ordering::Relaxed);
            }
        }
        Some(why) => tracing::warn!(
            "the DSP workers run WITHOUT real-time scheduling ({why}): expect late blocks \
             while other programs are busy"
        ),
    }
    RESERVE.store(refused.is_none(), Ordering::Relaxed);
    let workers: Vec<i32> = workers.iter().map(|w| w.tid).collect();
    if refused.is_none() {
        share_cores(&workers);
    }
    let placement = PLACEMENT.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let (audio, pool): (Vec<usize>, Vec<usize>) = match placement {
        Placement::Anywhere => return,
        Placement::Fastest => match fastest_cpus() {
            None => return,
            Some((fast, why)) => {
                tracing::debug!("the DSP runs on {why}, CPUs {}", cpu_list(&fast));
                // More workers than fast cores have room for are left to the
                // kernel: the slower cores are what they are there to add.
                if workers.len() < fast.len() {
                    for &tid in &workers {
                        move_thread(tid, &fast);
                    }
                }
                (fast, Vec::new())
            }
        },
        Placement::Cpus(cpus) => {
            let pool = cpus.get(1..).unwrap_or_default().to_vec();
            (cpus.into_iter().take(1).collect(), pool)
        }
    };
    for (word, bits) in PIN_AUDIO.iter().enumerate() {
        let here = audio.iter().filter(|&&cpu| cpu / 64 == word);
        bits.store(
            here.fold(0, |b, cpu| b | 1 << (cpu % 64)),
            Ordering::Relaxed,
        );
    }
    if !pool.is_empty() {
        if workers.is_empty() {
            tracing::warn!("--pin: no DSP workers to pin (running with --workers 0?)");
        }
        for (i, &tid) in workers.iter().enumerate() {
            let cpu = pool[i % pool.len()];
            if move_thread(tid, &[cpu]) {
                tracing::info!("pinned DSP worker (tid {tid}) to CPU {cpu}");
            } else {
                tracing::warn!("--pin: could not pin tid {tid} to CPU {cpu}");
            }
        }
    }
}

#[cfg(not(target_os = "linux"))]
pub fn arrange() {
    if let Placement::Cpus(_) = *PLACEMENT.lock().unwrap_or_else(|e| e.into_inner()) {
        tracing::warn!("--pin is only supported on Linux");
    }
}

/// Puts `workers` in the process's core group, making it the first time.
/// Where the kernel has no core scheduling nothing changes.
#[cfg(target_os = "linux")]
fn share_cores(workers: &[i32]) {
    static MAKING: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _one = MAKING.lock().unwrap_or_else(|e| e.into_inner());
    let (done, wait) = std::sync::mpsc::channel();
    let workers = workers.to_vec();
    // A thread hands its *own* group to another, so this is a thread's work:
    // the caller's must not end up in the group.
    let spawned = std::thread::Builder::new()
        .name("clausters-core".into())
        .spawn(move || {
            let holder = CORE_GROUP.load(Ordering::Acquire);
            let joined = if holder == 0 {
                core_group(libc::PR_SCHED_CORE_CREATE, 0)
            } else {
                core_group(libc::PR_SCHED_CORE_SHARE_FROM, holder)
            };
            if joined {
                for &tid in &workers {
                    core_group(libc::PR_SCHED_CORE_SHARE_TO, tid);
                }
                if holder == 0 {
                    CORE_GROUP.store(thread_id(), Ordering::Release);
                }
            }
            let _ = done.send(());
            if joined && holder == 0 {
                loop {
                    std::thread::park();
                }
            }
        });
    if spawned.is_ok() {
        let _ = wait.recv();
    }
}

/// Restricts thread `tid` (`0` = the calling one) to `cpus`.
#[cfg(target_os = "linux")]
fn move_thread(tid: i32, cpus: &[usize]) -> bool {
    // SAFETY: a plain affinity call on one of our own threads.
    unsafe {
        let mut set: libc::cpu_set_t = std::mem::zeroed();
        for &cpu in cpus.iter().filter(|&&c| c < 1024) {
            libc::CPU_SET(cpu, &mut set);
        }
        libc::sched_setaffinity(tid, std::mem::size_of::<libc::cpu_set_t>(), &set) == 0
    }
}

/// Callback number at which the scheduling diagnostic is read: late enough
/// that cpal's real-time promotion (first cycle on the PipeWire host, thread
/// start on ALSA) has already happened.
const DIAG_AT_CALLBACK: u32 = 64;

/// One-shot per-stream setup running *on* the callback thread: tid, core
/// group and CPUs on the first callback, scheduling diagnostic at
/// `DIAG_AT_CALLBACK`, and [`lift_rttime`] after each promotion (the first
/// callback and every change of the frame count). All cold paths; after
/// that [`RtSetup::on_callback`] is two compares per callback.
pub struct RtSetup {
    calls: u32,
    frames: usize,
}

impl RtSetup {
    pub fn new() -> Self {
        Self {
            calls: 0,
            frames: 0,
        }
    }

    /// Runs on every callback of `frames` frames. cpal promotes the thread
    /// before the callback, on the first cycle and again whenever the device
    /// quantum changes, and each promotion leaves `RLIMIT_RTTIME` at one
    /// buffer: [`lift_rttime`] runs after each of them.
    #[inline]
    pub fn on_callback(&mut self, frames: usize) {
        if frames != self.frames {
            self.frames = frames;
            lift_rttime();
        }
        if self.calls > DIAG_AT_CALLBACK {
            return;
        }
        if self.calls == 0 {
            self.settle_thread();
        }
        if self.calls == DIAG_AT_CALLBACK {
            self.publish_diag();
        }
        self.calls += 1;
    }

    #[cfg(target_os = "linux")]
    fn settle_thread(&self) {
        // SAFETY: the affinity syscall targets the calling thread (tid 0).
        unsafe {
            AUDIO_TID.store(thread_id(), Ordering::Relaxed);
            let holder = CORE_GROUP.load(Ordering::Acquire);
            // Real-time only, as `arrange` says of the workers.
            let real_time = libc::sched_getscheduler(0) & !SCHED_RESET_ON_FORK > 0;
            let reserved = holder != 0
                && real_time
                && RESERVE.load(Ordering::Relaxed)
                && core_group(libc::PR_SCHED_CORE_SHARE_FROM, holder);
            CORE_RESERVED.store(reserved, Ordering::Relaxed);
            let mut set: libc::cpu_set_t = std::mem::zeroed();
            let mut any = false;
            for (word, bits) in PIN_AUDIO.iter().enumerate() {
                let bits = bits.load(Ordering::Relaxed);
                for bit in 0..64 {
                    if bits & (1 << bit) != 0 {
                        libc::CPU_SET(word * 64 + bit, &mut set);
                        any = true;
                    }
                }
            }
            if any {
                libc::sched_setaffinity(0, std::mem::size_of::<libc::cpu_set_t>(), &set);
            }
        }
    }

    #[cfg(target_os = "linux")]
    fn publish_diag(&self) {
        // SAFETY: read-only scheduling queries on the calling thread (tid 0).
        unsafe {
            AUDIO_CPU.store(libc::sched_getcpu(), Ordering::Relaxed);
            let policy = libc::sched_getscheduler(0);
            let mut param: libc::sched_param = std::mem::zeroed();
            libc::sched_getparam(0, &mut param);
            PRIORITY.store(param.sched_priority, Ordering::Relaxed);
            POLICY.store(policy, Ordering::Relaxed);
        }
    }

    #[cfg(not(target_os = "linux"))]
    fn settle_thread(&self) {}

    #[cfg(not(target_os = "linux"))]
    fn publish_diag(&self) {}
}

impl Default for RtSetup {
    fn default() -> Self {
        Self::new()
    }
}

/// `0,1,4-7`: a CPU list the way the kernel writes one.
pub fn cpu_list(cpus: &[usize]) -> String {
    let mut sorted = cpus.to_vec();
    sorted.sort_unstable();
    sorted.dedup();
    let mut parts = Vec::new();
    let mut i = 0;
    while i < sorted.len() {
        let mut j = i;
        while j + 1 < sorted.len() && sorted[j + 1] == sorted[j] + 1 {
            j += 1;
        }
        parts.push(if i == j {
            sorted[i].to_string()
        } else {
            format!("{}-{}", sorted[i], sorted[j])
        });
        i = j + 1;
    }
    parts.join(",")
}

/// Parses a kernel CPU list (`0-11`, `0,2,4-7`).
#[cfg(any(target_os = "linux", test))]
fn parse_cpu_list(text: &str) -> Option<Vec<usize>> {
    let mut cpus = Vec::new();
    for part in text.trim().split(',').filter(|p| !p.is_empty()) {
        match part.split_once('-') {
            Some((a, b)) => cpus.extend(a.parse::<usize>().ok()?..=b.parse::<usize>().ok()?),
            None => cpus.push(part.parse().ok()?),
        }
    }
    Some(cpus)
}

/// The machine's fastest CPUs, for [`Placement::Fastest`], and the reason they were
/// chosen; `None` when nothing says the CPUs differ.
///
/// On a hybrid CPU the kernel's real-time scheduler places a SCHED_FIFO/RR
/// thread for latency, not for the core's speed, so the audio thread lands
/// on an efficiency core as readily as on a performance one -- measured at
/// 53 % against 32 % CPU for the same load. Three sources, in order: the
/// performance-core list Linux publishes for a hybrid x86 CPU
/// (`/sys/devices/cpu_core/cpus`), the per-CPU capacity of an asymmetric
/// ARM system (`cpu_capacity`, the highest kept), and the CPUs' maximum
/// frequencies (those within 10 % of the highest).
#[cfg(target_os = "linux")]
pub fn fastest_cpus() -> Option<(Vec<usize>, &'static str)> {
    let read = |path: String| std::fs::read_to_string(path).ok();
    let online = read("/sys/devices/system/cpu/online".into()).and_then(|t| parse_cpu_list(&t))?;
    if let Some(cores) = read("/sys/devices/cpu_core/cpus".into()).and_then(|t| parse_cpu_list(&t))
        && !cores.is_empty()
        && cores.len() < online.len()
    {
        return Some((cores, "the performance cores"));
    }
    let per_cpu = |file: &str| -> Option<Vec<(usize, u64)>> {
        online
            .iter()
            .map(|&c| {
                let v = read(format!("/sys/devices/system/cpu/cpu{c}/{file}"))?;
                Some((c, v.trim().parse().ok()?))
            })
            .collect()
    };
    let keep = |values: Vec<(usize, u64)>, at_least: fn(u64) -> u64| {
        let max = values.iter().map(|&(_, v)| v).max()?;
        let floor = at_least(max);
        let fast: Vec<usize> = values
            .iter()
            .filter(|&&(_, v)| v >= floor)
            .map(|&(c, _)| c)
            .collect();
        (fast.len() < values.len()).then_some(fast)
    };
    if let Some(fast) = per_cpu("cpu_capacity").and_then(|v| keep(v, |max| max)) {
        return Some((fast, "the highest-capacity cores"));
    }
    per_cpu("cpufreq/cpuinfo_max_freq")
        .and_then(|v| keep(v, |max| max - max / 10))
        .map(|fast| (fast, "the cores with the highest maximum frequency"))
}

#[cfg(not(target_os = "linux"))]
pub fn fastest_cpus() -> Option<(Vec<usize>, &'static str)> {
    None
}

/// Raises the soft `RLIMIT_RTTIME` back to half of the hard one.
///
/// To obtain real-time scheduling from RTKit a process must hold an
/// `RLIMIT_RTTIME` no larger than RTKit's own maximum (200 ms by default),
/// and the promotion cpal uses sets the soft limit to the duration of *one
/// buffer* while doing so -- 2.67 ms at 128 frames and 48 kHz. Left there, a
/// single callback that overruns its period by a scheduler tick raises
/// SIGXCPU, and the guard demotes the thread for the rest of the process's
/// life: one late buffer degrades every buffer after it. The watchdog is
/// meant for a thread that has stopped yielding, so the soft limit goes back
/// to half the hard one -- 100 ms under RTKit's default -- which leaves the
/// guard room to demote the thread before the hard limit's SIGKILL. Raising
/// a soft limit up to the hard one needs no privilege. One syscall, run only
/// after a promotion.
#[cfg(target_os = "linux")]
pub fn lift_rttime() {
    // SAFETY: reads and writes the process's own resource limit through a
    // struct on the stack.
    unsafe {
        let mut limit: libc::rlimit = std::mem::zeroed();
        if libc::getrlimit(libc::RLIMIT_RTTIME, &mut limit) != 0
            || limit.rlim_max == libc::RLIM_INFINITY
        {
            return;
        }
        let soft = limit.rlim_max / 2;
        if limit.rlim_cur < soft {
            limit.rlim_cur = soft;
            libc::setrlimit(libc::RLIMIT_RTTIME, &limit);
        }
    }
}

#[cfg(not(target_os = "linux"))]
pub fn lift_rttime() {}

/// Installs the SIGXCPU guard. RTKit grants real-time scheduling under an
/// `RLIMIT_RTTIME` watchdog (the soft limit [`lift_rttime`] keeps at 100 ms
/// of *continuous* RT CPU without blocking); a server driven past sustained
/// 100% load trips it, and the
/// signal's default disposition kills the process with a core dump. The
/// handler instead demotes the audio thread back to SCHED_OTHER -- the audio
/// degrades, the server survives (a restart re-promotes it). Call once at
/// boot, before the audio stream exists. A signal disposition is
/// process-global, so only the server binary installs it unconditionally; the
/// device's own start goes through [`adopt_sigxcpu_guard`].
#[cfg(target_os = "linux")]
pub fn install_sigxcpu_guard() {
    // SAFETY: replacing the disposition of a signal only RTKit's watchdog
    // raises in this process, with a handler that is async-signal-safe.
    unsafe {
        let mut sa: libc::sigaction = std::mem::zeroed();
        sa.sa_sigaction = on_sigxcpu as *const () as usize;
        sa.sa_flags = libc::SA_RESTART;
        libc::sigemptyset(&mut sa.sa_mask);
        libc::sigaction(libc::SIGXCPU, &sa, std::ptr::null_mut());
    }
}

#[cfg(not(target_os = "linux"))]
pub fn install_sigxcpu_guard() {}

/// [`install_sigxcpu_guard`] for a process that may be somebody else's, which
/// the device's own start calls: installs the guard only while SIGXCPU still
/// has its default disposition. The process belongs to whoever embeds the
/// server, or to the application that holds the engine, so a handler it set (or an
/// explicit ignore) is left alone; what is replaced is only the default,
/// which would kill that process with a core dump.
#[cfg(target_os = "linux")]
pub fn adopt_sigxcpu_guard() {
    // SAFETY: a query of the current disposition into a zeroed struct.
    let default = unsafe {
        let mut old: libc::sigaction = std::mem::zeroed();
        libc::sigaction(libc::SIGXCPU, std::ptr::null(), &mut old) == 0
            && old.sa_sigaction == libc::SIG_DFL
    };
    if default {
        install_sigxcpu_guard();
    }
}

#[cfg(not(target_os = "linux"))]
pub fn adopt_sigxcpu_guard() {}

/// The guard itself. Async-signal-safe only: raw syscalls, no allocation, no
/// locks, no formatting. The kernel delivers `RLIMIT_RTTIME`'s SIGXCPU to the
/// process, so the audio thread, its workers and the calling thread are all
/// demoted: the callback waits for the workers, and they are over the budget
/// together. Once demoted to SCHED_OTHER the RT clock
/// no longer accrues, so the signal stops firing.
#[cfg(target_os = "linux")]
extern "C" fn on_sigxcpu(_signal: libc::c_int) {
    let other = libc::sched_param { sched_priority: 0 };
    // The RTKit-promoted thread carries SCHED_RESET_ON_FORK; demoting it
    // without re-passing the flag is EPERM for an unprivileged caller.
    let policy = libc::SCHED_OTHER | SCHED_RESET_ON_FORK;
    // SAFETY: scheduling syscalls on our own threads plus one write(2) to
    // stderr -- all async-signal-safe.
    unsafe {
        let tid = AUDIO_TID.load(Ordering::Relaxed);
        if tid > 0 {
            libc::sched_setscheduler(tid, policy, &other);
        }
        for tid in WORKER_TIDS.iter().map(|t| t.load(Ordering::Relaxed)) {
            if tid == 0 {
                break;
            }
            libc::sched_setscheduler(tid, policy, &other);
        }
        libc::sched_setscheduler(0, policy, &other);
        const MSG: &[u8] = b"clausters: RT CPU budget exceeded (SIGXCPU): \
audio threads demoted to SCHED_OTHER, expect glitches until restart\n";
        libc::write(2, MSG.as_ptr().cast(), MSG.len());
    }
}

/// Logs, a moment after a stream opens, the scheduling the audio callback thread
/// **actually** got (the callback publishes it after cpal's real-time
/// promotion attempt) -- the way to verify the server's real-time permissions:
/// SCHED_FIFO/SCHED_RR is healthy, SCHED_OTHER means the promotion failed and
/// xruns will appear well below full CPU load.
#[cfg(target_os = "linux")]
pub fn spawn_diag_report() {
    std::thread::spawn(|| {
        // The callback publishes at its 64th call: ~90 ms at 48 kHz with a
        // 64-frame quantum, a few seconds with large buffers. Poll briefly.
        for _ in 0..40 {
            std::thread::sleep(std::time::Duration::from_millis(250));
            // `sched_getscheduler` reports SCHED_RESET_ON_FORK OR'd into the
            // policy; mask the flag to read it.
            match POLICY.load(Ordering::Relaxed) {
                -1 => continue,
                0 => {
                    tracing::warn!(
                        "audio thread runs WITHOUT real-time scheduling (SCHED_OTHER): \
                         expect xruns under load. Is rtkit running? (built with `rtprio`: \
                         the promotion goes through RTKit over DBus)"
                    );
                }
                policy => {
                    let name = match policy & !SCHED_RESET_ON_FORK {
                        1 => "SCHED_FIFO",
                        2 => "SCHED_RR",
                        _ => "SCHED_?",
                    };
                    tracing::info!(
                        "audio thread is real-time: {name} priority {}",
                        PRIORITY.load(Ordering::Relaxed)
                    );
                    report_core();
                }
            }
            return;
        }
        tracing::warn!("audio thread scheduling unknown: no audio callback ran in 10 s");
    });
}

/// Says which CPU the audio callback was on and, on a machine whose cores
/// differ, whether it is one of the fast ones: the same load costs half
/// again as much on an efficiency core, and nothing else makes that visible.
#[cfg(target_os = "linux")]
fn report_core() {
    let cpu = AUDIO_CPU.load(Ordering::Relaxed);
    if cpu < 0 {
        return;
    }
    let shared = if CORE_RESERVED.load(Ordering::Relaxed) {
        "; its core is the server's while it computes"
    } else {
        "; other programs may share its core"
    };
    match fastest_cpus() {
        Some((fast, _)) if fast.contains(&(cpu as usize)) => tracing::info!(
            "audio thread on CPU {cpu}, one of the fastest ({}){shared}",
            cpu_list(&fast)
        ),
        Some((fast, _)) => tracing::info!(
            "audio thread on CPU {cpu}, a slower core of this hybrid CPU (the fastest are \
             {}){shared}",
            cpu_list(&fast)
        ),
        None => tracing::info!("audio thread on CPU {cpu}{shared}"),
    }
}

#[cfg(not(target_os = "linux"))]
pub fn spawn_diag_report() {}

#[cfg(test)]
mod tests {
    use super::{cpu_list, parse_cpu_list};

    /// The core group thread `tid` is in, `0` for none; `None` where the
    /// kernel has no core scheduling.
    #[cfg(target_os = "linux")]
    fn group_of(tid: i32) -> Option<u64> {
        let mut group = 0u64;
        // SAFETY: a query that writes the one integer it is given.
        let rc = unsafe {
            libc::prctl(
                libc::PR_SCHED_CORE,
                libc::PR_SCHED_CORE_GET as libc::c_ulong,
                tid as libc::c_ulong,
                libc::PR_SCHED_CORE_SCOPE_THREAD as libc::c_ulong,
                &mut group as *mut u64,
            )
        };
        (rc == 0).then_some(group)
    }

    /// The workers of every pool share one group, and the thread that asked
    /// is not in it.
    #[cfg(target_os = "linux")]
    #[test]
    fn the_workers_share_one_core_group_and_the_caller_stays_out() {
        if group_of(0).is_none() {
            return; // no core scheduling here: nothing is reserved
        }
        let start = || {
            let (tid, wait) = std::sync::mpsc::channel();
            let (end, ended) = std::sync::mpsc::channel::<()>();
            std::thread::spawn(move || {
                tid.send(super::thread_id()).unwrap();
                let _ = ended.recv();
            });
            (wait.recv().unwrap(), end)
        };
        let (one, _a) = start();
        let (two, _b) = start();
        super::share_cores(&[one]);
        super::share_cores(&[two]);
        let group = group_of(one).unwrap();
        assert_ne!(group, 0);
        assert_eq!(group_of(two), Some(group));
        assert_eq!(group_of(0), Some(0));
    }

    #[test]
    fn a_cpu_list_reads_and_writes_the_kernel_spelling() {
        assert_eq!(
            parse_cpu_list("0-3,6,8-9\n"),
            Some(vec![0, 1, 2, 3, 6, 8, 9])
        );
        assert_eq!(parse_cpu_list("12"), Some(vec![12]));
        assert_eq!(parse_cpu_list("0-x"), None);
        assert_eq!(cpu_list(&[9, 0, 1, 2, 3, 6, 8]), "0-3,6,8-9");
        assert_eq!(cpu_list(&[4]), "4");
    }
}
