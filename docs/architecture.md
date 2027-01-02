# Architecture (developer documentation)

How Clausters is built, where everything lives, and the invariants a change must not break. User-facing documentation (wire formats, OSC commands) is in [`schemas.md`](schemas.md); the design decisions and upstream-bug findings are in [`decisions.md`](decisions.md), and the forward roadmap is `crates/clausters-server/PLAN.md`.

## Threads

```text
         OSC/UDP+TCP           cmd FIFO (SPSC, pre-built commands)
 client ◄────────► network ─────────────────────────► audio (cpal callback)
                   thread  ◄───────────────────────── Engine::process_block
                     │   garbage FIFO + event FIFO
          ┌──────────┴──────────┐
          ▼                     ▼
      NRT thread          Faust compiler thread   (feature `faust`)
   (disk I/O, buffers)    (libfaust JIT, ~10 ms/def)
```

- **Network thread** (`osc::server::OscServer::run`): owns the UDP socket (100 ms read timeout — the idle tick, which collects garbage and async results; 2 ms when an IPC ring is attached, which it also drains every iteration). The tick is housekeeping and not the latency of a reply: a thread that finishes work off this one — a TCP or MIDI reader, the NRT runner, the Faust compiler — ends the blocking recv with a **zero-length UDP datagram** to the server's own address (`osc::wake`), so a job that took 2 ms is reported in 2 ms. The one queue whose producer
  cannot do that is the **audio thread's**: `/node_start`/`/node_end` are posted
  from it and it may not send, lock or allocate, so promptness there is a poll
  rate instead — while any client holds a `/server_notify` registration the tick
  is 10 ms (`NOTIFY_INTERVAL`, the same cadence a subscribed stream gets), and
  the 100 ms idle tick is what a server nobody is listening to falls back to. It
  parses every packet — datagram or ring — through `osc::decode_packet`, builds commands *fully allocated* — boxed synths, pre-reserved group child lists — and pushes them into the command FIFO. It also owns all lookup tables: the def tables, the node-ID→def mirror, the buffer mirror, and the **tree mirror** (`osc::graph::TreeMirror` inside `osc::translate::CmdTranslator`) — topology, per-node control values and bus usage, fed by the same `Cmd` stream the engine gets and rolled back by rejection garbage; it answers `/group_queryTree`, `/node_query` (per-node detail) and `/group_dumpGraph`, and drives the auto-sorted groups without touching the audio thread. **Group names live here and only here** (`/group_name`, resolved by path with `/group_query`): a name is a referenceable label on top of the node ID, useful to a client and meaningless to the engine, so `node::Group` never grew a field for one and naming a group costs the audio thread nothing. The mirror drops a node when its command is *translated*, while `/node_end` only goes out once the engine confirms the death, so a departing group's name is kept as an **epitaph** (a bounded queue in the mirror) for exactly that gap — which is what lets a death notice name what died. All replies (`/done`, `/fail`, `/node_start`/`/node_end`, queries) are sent from here.
- **Audio thread** (the cpal callback, `server::backend`): runs `Engine::process_block` on 64-frame blocks. Per block: drain the command FIFO, fire scheduled bundles whose time falls inside the block (splitting it at the exact sample), walk the node tree in depth-first order, push dead memory to the garbage FIFO. It never allocates, locks or does I/O, and re-arms `dsp::denormals::flush_to_zero()` on every callback. Each block is **timed** for the CPU meter, and with the default `rtprio` feature it runs under **real-time scheduling** (SCHED_FIFO/RR) — see [Real-time health](#real-time-health-scheduling-cpu-meter-affinity).
- **Audio input thread** (the cpal *input* callback, `server::backend`, opt-in via `--inputs N`): a second cpal stream on the default input device. Its callback runs on **its own real-time thread** and only pushes the decoded interleaved f32 frames into a lock-free ring; at the top of each block `Engine::process_block` pops one block's worth into audio buses `outputs..outputs+inputs` (before any node runs), where `In` reads them like any bus. The two streams are decoupled by the ring: an overrun drops input samples on the callback side, an underrun reads as silence on the engine side — neither ever blocks. The output-channel count (`--outputs`) is negotiated with the host the same way as the sample rate (requested first, device default as fallback).
- **NRT thread** (`server::nrt`): all `/buffer_*` work — allocation, file reading (WAV via hound, compressed/other formats via symphonia), WAV writing via hound, zeroing. One queue, so commands on the same buffer complete in submission order. Produces buffers the network thread installs with `Cmd::SetBuffer`; their **shape** is fixed there and then, while their contents stay writable for good.
- **Disk I/O threads** (`dsp::disk`, `DiskIn`/`DiskOut`): one background thread per streaming UGen instance, spawned at `/synth_new` (build) and joined when the synth's `Box` is dropped on the network thread (via the garbage FIFO). It decodes (symphonia) or encodes (hound) between disk and a lock-free `rtrb` ring the audio thread pops/pushes; the audio thread never does disk I/O. Self-contained: no engine, OSC or `ProcessCtx` involvement. In a page there is no thread to spawn from the engine: the ring is filled and drained by whoever turns the engine and reaches the storage (`dsp::disk::Streams`: an offline render, an application's engine in `AppEngine::pump`), or by the page's files worker.
  `TransportDiskIn` (`dsp::stream`) is the same ring, **positioned**, with its I/O half moved to whoever embeds the engine: it plays a **fed stream** (`dsp::fed`, a buffer `Buffer::fed_by` makes) at the transport's position, and nothing else -- over a buffer that is not fed it is silent. The engine knows no file, list or part: an application that holds its engine reads its takes itself (`clausters_app_engine::take`, its parts through `PartSpan::read_with` of `clausters_core::takes::segments`, the same read the GUI host draws its lists through) and renders them into the ring. The buffer holds the reader's halves of two rings; the reader takes them once with an atomic swap (kept in the boxes they came in, so nothing is freed on the audio thread). The audio thread works out the frame each sample plays and pops it while it is the ring's head; anything else is a refill, sent to the owner as a request with a new **epoch** through a second small ring (and a wake). The owner publishes the epoch together with the samples it had pushed before the new frames (one `AtomicU64`), after the first of them are in, and the audio thread throws the stale ones away in one commit; the owner bumps a generation when its contents change, which the reader fades into as new contents while it plays on. A ring that runs dry plays counted silence (`Meters::starve`, reported in `/server_status`), and so does a reader that falls short of a transport playing on: a replacement whose kept frames run out before its refill lands, or a ring fallen a whole ring behind; the silence a locate or a play from a stop lands on is not a shortage and is not counted. **The transport's loop reaches the reader** (`TransportCtx::looping`, as a `dsp::ListWrap` of the stream's frames): the owner renders from the loop's end on at its start and the head wraps with the position, so a wrap is in the ring before it is played. A replacement fades only while the position **continues** from the block before: a play after a stop, a locate or a thaw elsewhere lands on silence, never on what the ring held. **A replacement keeps the old reading aside**: as it is asked for, the reader copies the old reading's next frames out of the ring (`LIST_KEPT` samples, allocated with the reader) and empties it, so the ring holds one reading at a time, and the new one takes over once it holds `LIST_LAND_LEAD` frames past where it lands, crossfaded over the kept frames. **A loop changed is spliced, and cued**: the same stream read through another loop is the same frames up to where the two readings part (`ListWrap::agree`), so the new reading is asked for from there and goes on with no fade. A `/transport_loop` while the transport rolls over such readers waits in the engine (`TransportState::loop_cue`, seen by the readers as `TransportCtx::pending_looping`) until every reader says it holds the new reading (`UGen::looped`, asked by `NodeTree::looped_subtree` at the start of a block), or `CUE_WAIT_SECS`; a splice reached before the loop is in place plays the kept frames on and reads the old loop again from their end. A change asked while the kept frames of the one before still play counts them toward being ready where they read the loop asked (`kept_reads`), and otherwise first keeps what the loop in force plays, the kept frames to their splice and the ring after it (`keep_in_force`), so the kept frames are always a reading of the loop the transport wraps by until the new one is in place. **A change of speed is a recount, and never a locate** (`Cmd::TransportRecount`, from an application that holds the engine): in one batch with the take read at the new speed, the engine expresses the position, the loop and the end on the new count at the sample the command lands, the readers play the old reading on until the new one is faded in over it (`TransportCtx::recounted`), and the transport's published reading carries its `speed`, which the GUI host scales the play cursor by. **A cue** (`Cmd::TransportCue`, which only an engine an application holds is sent) is the engine running, after each block's output, the synths of a stopped transport's governed group that hold a reader (`SynthNode::cue`, through `NodeTree::cue_subtree`), standing, until every reader's `UGen::cued` says it holds the standing frame and `CUE_LEAD` past it or `CUE_WAIT_SECS` has passed; the engine then pushes `Garbage::TransportCued`, which the application takes. **Files past 4 GB** are `dsp::pcm`'s (`clausters_core::formats::pcm`): one body in three containers (WAV, W64, RF64), a `header` per container and a `Writer` that streams the body and rewrites the header with the sizes at the close, a WAV's header keeping an RF64's room (a `JUNK` chunk) so that one which outgrew 4 GB is closed as an RF64 in place; `DiskOut`, an offline render's output, `/buffer_write` and the page's worker (through `clausters-nrt-web`'s `soundHeader`/`soundShape`, a run at a time at its offset through an OPFS sync handle, with a recording's header written again after each run) write and frame with it, and `/buffer_read`, `DiskIn` and an application's reader read it. **Offline the streams wait**: `BuildCtx::offline`, set by the render and by an NRT session, turns the stream UGens' underrun and overrun into a wait (`dsp::disk::wait_for`), which is scsynth's NRT reading. **An offline render in a page** is `server::render::OfflineRender` driven a run of frames at a time (`render` drives the same one in one call): a Worker of the render's own opens the files the score reads (`OscScore::files`) with sync access handles and hands the engine a synchronous reader of them (`dsp::disk::PageFiles`), so in a render the input streams read inside the block that needs them, as a native render's wait for their threads, and the Worker writes each run where the output's body ends and drains the outputs between runs (`clients/web/src/engine/file-render.ts`, through `fs` under node).
- **DSP workers** (`server::workers`, opt-in via `--workers N`): a fork-join pool the audio thread conducts to process the stages of `/group_parallel` groups. Atomic work stealing, bounded spinning, park/unpark only across idle gaps; each worker arms flush-to-zero at spawn. When to fork is the pool's: a render forks every stage, and a device's callback (`Dispatch::Deadline`) only while the callback's load asks for it, over the workers it needs, parking them when the callback is answered with a long idle left (`docs/parallel.md`, "Workers and the real-time path"). With 0 workers (the default and the whole test suite) the pool is inert and everything is sequential.
- **Faust compiler thread** (`faust::compiler`, feature `faust`): JIT compilation of `/def_send faust` defs. libfaust does not tolerate concurrent compilation in one process (SIGSEGV), so every compiling FFI call holds the process-wide `ffi_lock()`. An instance made or freed writes the same global factory table, so it holds the lock too; the network thread, which makes and frees them, takes it only when no compile does, builds a synth from one of its def's idle instances otherwise, and leaves what it frees to the lock's next holder (`faust::lock`).
- **TCP I/O threads** (`clausters_net::tcp`, on by default at the OSC port; `--no-tcp` disables, `--tcp [[addr:]port]` moves it, and every carrier binds loopback until its flag names an interface): an acceptor thread plus one reader thread per connection turn each TCP byte stream into whole, length-prefixed OSC frames and hand them to the network thread over an `mpsc` channel — drained every loop iteration like the IPC ring. The command processing stays single-threaded; these threads only do I/O. A reader pings the network thread's own UDP socket with a **zero-length datagram** after queuing a frame, so the loop wakes immediately instead of waiting for the GC tick. Replies write back through the connection's write half (the network thread owns it; `&TcpStream` is `Write`, so a reply needs only a shared borrow). No async runtime, no new dependency.

  The TCP and WebSocket fronts share the **edge guards** (`clausters_net::ClientSlots` and the crate's constants), and so does the GUI host, which links the same crate: the `--max-clients` ceiling on live connections (one shared slot pool, a `SlotGuard` per connection thread, refusal at accept), **bounded** inbound channels (`sync_channel` — a flooding client blocks its own reader and TCP flow control pushes back to the sender, so the queue bounds server memory instead of growing; the GUI host's windowed front hands frames to a winit event-loop proxy, whose queue has no ceiling, so its UDP, TCP and WebSocket legs admit each frame through one shared `clausters_net::Inflight` of the same size, which the event loop releases as it handles the frame), and slow-consumer eviction on the reply path (TCP: a socket write timeout so a client that stopped reading cannot stall the network thread; WebSocket: a bounded per-connection reply queue whose overflow drops the connection). The single decode door these fronts share, `osc::decode_packet`, has a fuzz harness in `audit/fuzz/` (see the contributing chapter).
- **MIDI input thread** (`midi::live`, feature `midi`, on by default; `--midi [name|n]`, repeatable, names the ports, which are fixed at boot, and `--no-midi` opens none): `midir` opens each as a virtual ALSA-seq input port and runs the input callback on **its own thread**, which hands each channel-voice message's bytes to the network thread over an `mpsc` channel — drained every loop iteration, exactly like the TCP frames, with the same zero-length-datagram wake. The network thread does the decoding and the actuation (`CmdTranslator::translate_midi_bytes` runs the bytes through the MPE zones' decoder, then translates each per-note message, or each message it passed through as a plain channel's, into the equivalent `/synth_new`/`/node_set`/`/node_free`); the MIDI thread only forwards, with the time each message came in. The audio thread is never involved.

**Offline rendering** (`server::render`, the `--nrt` CLI mode) uses no threads at all: one thread drives both halves of `engine_pair`, runs NRT jobs and Faust compilations synchronously between blocks (scsynth NRT semantics), and arms flush-to-zero once at the start. Because scheduled commands go through the same engine queue as in real time, an offline render is sample-identical to a perfectly timed live take.

**The offline session** (`server::nrtsession`) is the same engine taking **operations on demand** instead of a score — the mode an editor works in, since interaction answers a document rather than a timeline. Its front is the embedded server's, reused rather than rebuilt: an in-memory IPC segment with a headless `OscServer` at one end of the ring and an `IpcPeer` at the other, which is where the replies, `/server_sync` and the whole `/buffer_*` family come from. What is different is only who owns the clock.

**There is no server clock here**: nothing advances between commands, and only `NrtSession::run` moves time, by exactly the frames it was asked for. That needs one thing from the engine — `Engine::drain`, which is `process_block`'s first two steps and none of the rest — because a completed `/buffer_alloc` only reaches the pool as a command the engine installs, and without a next block a session would have to process one nobody wanted in order to load a buffer. A **timetag is still meaningful**, though, and that is not a contradiction: an operation *is* a score, so a bundle inside its span lands at its exact sample exactly as in a batch render, and one past the end simply waits for the next operation.

The driver owns the engine, because only whoever calls `process_block` can run a graph, and the session says so to its server (`OscServer::drive_offline`), so the streams wait for their threads rather than for a clock. In this mode a pool buffer may also be **mutated in place**, the immutability contract being a real-time rule rather than a property of a buffer.

The realtime backend (cpal) sits behind the `realtime` feature (on by default); the engine itself knows nothing about cpal, which is what makes the offline mode and the integration tests possible.

## Real-time health (scheduling, CPU meter, affinity)

The portable, always-on part is the **CPU meter**; the default `rtprio` feature adds the Linux-specific scheduling around it. Together they answer "how many voices fit before the audio breaks", reliably (see `crates/clausters-server/examples/stress.rs` for the harness that asks it).

- **CPU meter** (`Engine::process_block`, always on, portable): every block is timed with `Instant::now` (`clock_gettime(CLOCK_MONOTONIC)` through the vDSO — no allocation, no lock, no kernel trap, so it is RT-safe) and published through the `Counters` atomics as a fraction of the block budget: an average (EMA, ~1 s time constant), a peak (bitwise `fetch_max`; non-negative floats order like their bits) that resets on every read so each `/server_status` poll sees its own window, and a cumulative **late-block** counter (block wall time > budget — the engine-side xrun proxy; conservative when the device quantum spans several blocks). `/server_status.reply` reports all three (avg/peak as percentages in the scsynth fields that were previously zero, the late count appended). **What the device itself says it missed** is counted beside them (`Counters::xruns`, the output's and the input's): the audio's thread counts the gap and writes nothing, and the server's own thread logs how many there were, at most once a second. Offline renders run the same code and just measure render speed.
- **The load table** (`server::meters`, always on, portable): the CPU meter says whether the audio thread is keeping up; the table says *where the server's time goes*, which is what a session that has grown heavy actually asks. One slot per **role** — `audio` (the block, fed by the measurement the CPU meter already takes, so it costs no second clock read), `dsp` *i* (one worker thread: the stages it took off the conductor, bracketed per stage), `net` (a serving turn, never the blocking recv), `nrt` (a job), `faust` (a compilation) and `disk-in`/`disk-out` (what the I/O threads of the `DiskIn` and `DiskOut` nodes spend, every node of a kind adding to the one slot) — each a pair of relaxed atomics holding cumulative nanoseconds and a call count. The disk threads are spawned while a synth is built, so the table reaches them through the build context (`BuildCtx::meters`), which the server's translator fills with its own. `/server_load.reply` reports them in seconds since boot, and the client differences two replies into a window of its own, which is what lets several clients poll at once (the peak in `/server_status` cannot: reading it resets it). Two things the numbers are not: a **thread** (a role is the work, so a build that runs one elsewhere reports the same rows) and a **per cent of a core** (a worker spinning for its next stage is burning a core and is idle here — `top -H`/`perf` answer that question). A build with no clock keeps the counts and no time (`Meters::timed`), and the replies built from it say so: `/server_load`'s seconds and `/server_status`'s CPU figures go out as OSC nil rather than zero, which would read as idle. An engine in a page is that build — `wasm32` has no `Instant`, and the AudioWorklet it runs in has no clock fine enough to hand it one.
- **The profile** (`/server_profile`; `server::meters::Phase`, `node::NodeCosts`, `osc::server::profile`): what inside a role the time went to, read without anybody watching the server while it happens. Three tables feed it, each where its work is done. The **phases** are slots beside the roles in the same table: the block brackets its command application, its tree slices and its publication, and the serving turn its lanes, streams and collection. They cost a few clock reads per block and per turn, and are always on. The **synths** are one entry per slot of the node slab, allocated with the slab: the walk opens a bracket around each synth's `process` only while the table's switch is on, the entry is reset when a synth takes the slot, and a synth that leaves carries its totals home in its `FreedSynth` garbage, where the network side files them under its def. The tree mirror still names that def for one gap after a command removed the synth, the way it keeps a group's name for its `/node_end`. The switch is on while any client has asked (`/server_profile 1`, dropped on disconnect), because two clock reads per synth per block are not free in a large tree. The **network tables** are the serving turn's own: a bracket and a size per received message (computed from the decoded message, not re-encoded), a count and the encoded size of every reply at the one door replies leave through, and every NRT job's run and queue wait, stamped when the job was queued and carried back in its result. All of it is cumulative and differenced by the reader, as the load table is.
- **Real-time scheduling** (`rtprio` feature, default): cpal promotes the callback thread to SCHED_FIFO/RR through `audio_thread_priority` — **RTKit over DBus**, the same unprivileged path every PulseAudio/PipeWire client uses, so no `RLIMIT_RTPRIO` configuration is needed on a desktop. It is the default because it is the standard operating mode of every production audio client on Linux: without the promotion the DSP thread runs as SCHED_OTHER and competes with every normal process, and scheduling jitter — not throughput — breaks the audio well below 100% CPU (typically around half the theoretical single-core capacity; the callback must fit its *worst* block, and unscheduled peaks run at 2–3× the average). Because a promotion can fail silently, the callback publishes the policy the kernel **actually** gave it (one-shot syscalls on its 64th callback — a cold path) and the device's start logs it shortly after the stream opens: `audio thread is real-time: SCHED_RR priority 10`, or a warning naming the likely fix. RTKit promotes with `SCHED_RESET_ON_FORK` OR'd into the policy; the log masks it. Everything the feature compiles is isolated in `server::rt` (no-op stubs off Linux), so portability is unaffected. The engine the applications hold is opened by the same code with the same features, PipeWire's included: cpal gives no real-time thread to an ALSA device another program answers for, which is every default device of a PipeWire desktop. Dropping the feature yields a build with no DBus dep and no RT watchdog — at the SCHED_OTHER capacity cost above.
- **The workers are real-time too** (`server::rt::arrange`, called by the backend before the stream exists): the callback waits for its workers inside the block, so a worker that any program can take the CPU from makes the callback late. They are promoted by the same path as the callback thread, and the SIGXCPU guard demotes them with it. Measured with ten busy processes beside eight chains of 300 synths on three workers, 128-frame callbacks: 595 late blocks of about 6000 with ordinary workers, none with real-time ones.
- **The core is reserved while the audio computes**: the callback thread and its workers form one core-scheduling group (`prctl(PR_SCHED_CORE)`), and the kernel then runs no other program on a core's second hardware thread while one of them is on the first. Two programs on one core share its execution units, so a block that takes 63 % of its budget alone took 108 to 118 % beside a busy neighbour, with no preemption, fault or migration to show for it. A parked thread (`clausters-core`) holds the group for the life of the process, so it outlives every stream and pool. The group is made only when every thread of it is real-time, and only for an engine a device paces: an offline render takes no core from anybody. A kernel without core scheduling leaves things as they were, and the boot log (`-v`) says which it is.
- **Where the DSP runs** (`--pin`, part of `rtprio`): on a hybrid CPU, the machine's fastest cores (`server::rt::fastest_cpus`: the performance-core list Linux publishes, else the highest `cpu_capacity`, else the CPUs within 10 % of the highest maximum frequency), with the kernel balancing inside that set. The real-time scheduler places a thread for latency and not for the core's speed, and the block that took 63 % of its budget on a performance core took 145 to 175 % on an efficiency core at its working frequency. More workers than there are fast CPUs are left to the kernel. `--pin off` leaves every thread to it, and `--pin cpu[,cpu...]` pins the callback thread to the first CPU and the workers round-robin to the rest. The callback thread moves itself on its first callback (it is spawned deep inside cpal/PipeWire, so nobody else can reach it earlier); the workers say who they are when they start and are moved from the network side.

Real-time privileges cut both ways: RTKit imposes `RLIMIT_RTTIME` on the thread it promotes (a limit on *continuous* real-time CPU without blocking; RTKit's maximum is 200 ms). The promotion cpal uses sets the soft limit to the duration of one buffer, so a single callback overrunning its period would already raise the signal; the callback raises it back to half the hard limit after each promotion (`server::rt::lift_rttime`, on the first callback and whenever the quantum changes), which leaves the watchdog for a thread that has stopped yielding. With that, a server driven past 100% sustained load — where the callback no longer sleeps between cycles — gets **SIGXCPU from the kernel**, whose default disposition kills the process with a core dump. That is the watchdog working as designed (a runaway SCHED_FIFO thread would otherwise freeze the machine); small device quanta (`PIPEWIRE_QUANTUM=64/48000`) reach that regime sooner because there is less slack per cycle. The `rtprio` binary therefore arms a **SIGXCPU guard** at boot, before the stream exists (`server::rt::install_sigxcpu_guard`): the handler demotes the audio thread back to SCHED_OTHER with async-signal-safe syscalls and writes one line to stderr — the audio degrades, **the server survives** (a restart re-promotes it). The device's own start arms the same guard in whatever program it runs in (the C ABI, the Python embed, the GUI host and its applications, the code editor), through `server::rt::adopt_sigxcpu_guard`, which replaces only the default disposition and leaves a handler the host process set in place. The overload rule is thus the same in every build: **overload breaks the sound, never the process**. Keep stress ramps below 100% anyway (the harness's default `--limit 90` exists for this). Note also that the real deadline is the **device quantum**, not the 64-frame engine block: the engine's late-block counter measures against the block budget, so with a large quantum it is a conservative early warning, and with quantum = 64 it is nearly the ground truth.

Two measured facts to keep in mind when reading the meter (numbers from a desktop at 48 kHz, release build): applying a **burst of node insertions** inside one block costs real budget (~5–10 µs per `/synth_new` apply, plus the new synth's first-touch page faults — the wire buffers are allocated on the network thread but first *written* on the audio thread), so a client that adds hundreds of nodes at once can make that one block late without any sustained overload; and the **peak sits naturally at 2–3× the average** at low load (per-cycle wake-up cost, cache refill, frequency scaling), converging toward the average as the core saturates — capacity planning must budget for the peak.

**Logging** (`crates/clausters-server/src/logging.rs`) uses `tracing`. The **binary** installs the subscriber (`logging::init`, stderr, level from `-v`/`-vv`/`-q` or `RUST_LOG`); the library and embed users do not, so the macros are no-ops for them. The filter is a runtime-reloadable `EnvFilter`, so the OSC commands `/server_verbosity` (set the level/directive) and `/server_dumpOsc` (overlay `clausters::osc=trace`) let a *client* retune the server's logs live. The audio thread never calls a `tracing` macro: every condition it detects (a rejected command, a dropped bundle) leaves through the garbage FIFO and is logged by the network thread, so logging stays clear of the real-time path.

## Module map

| Path | Contents |
|---|---|
| `crates/clausters-server/src/server/engine.rs` | The core: `Engine` (audio half), `EngineHandle` (network half), `Cmd`, `Garbage`, the FIFOs, the schedule queue, the sample clock, and the block loop that cuts a block at whatever is due next |
| `crates/clausters-server/src/server/engine/transport.rs` | The transports as the audio thread holds them: each one's rolling state, clock, position, loop, end mark and queues, the edges that cut a block, the cues that wait for disk readers, the lane entries a position fires |
| `crates/clausters-server/src/server/backend.rs` | cpal glue: `BlockAdapter` slices arbitrary callback sizes into 64-frame engine blocks (feature `realtime`) |
| `crates/clausters-server/src/server/nrt.rs` | NRT thread, `NrtJob`/`run_job` (also called synchronously by the renderer), audio reading (`read_audio`: WAV via hound, other formats via symphonia) and WAV write helpers |
| `crates/clausters-server/src/server/workers.rs` | worker pool: stage publish/steal/wait protocol for parallel groups |
| `crates/clausters-server/src/server/ipc.rs` | the versioned shared segment — data plane (clock, control buses, the per-audio-bus directory and levels, the sample rings) + OSC byte rings (`--shm` and embed transports) |
| `crates/clausters-server/src/embed.rs` | the embed C ABI (feature `embed`, exported by the cdylib) |
| `crates/clausters-server/src/logging.rs` | `tracing` setup: `init` (binary-only subscriber, stderr), runtime-reloadable filter behind `/server_verbosity` and `/server_dumpOsc` |
| `crates/clausters-server/src/server/render.rs` | Offline mode: `OscScore` (binary scsynth score format), `render`/`render_to_vec`/`render_to_wav` |
| `crates/clausters-server/src/node/mod.rs` | `NodeTree` (fixed slab), `SynthNode` trait, groups, add actions, moves |
| `crates/clausters-server/src/dsp/mod.rs` | `UGen` trait, `ProcessCtx`, buses, the cache-line-aligned `Block`, block/bus-count constants |
| `crates/clausters-server/src/dsp/<ugen>.rs` | One file per UGen family (`sinosc`, `binop`, `io`, `noise`, `buf`) |
| `crates/clausters-server/src/dsp/registry/` | The UGen catalog as data: one `UGenDescriptor` per kind (name, arity, rates, bus role, exec mode, constructor), one module per family concatenated in table order |
| `crates/clausters-server/src/dsp/buffer.rs` | Immutable sample buffers and the engine-side pool |
| `crates/clausters-server/src/dsp/denormals.rs` | Per-thread flush-to-zero (x86-64 MXCSR, aarch64 FPCR) |
| `crates/clausters-server/src/synthdef/` | SynthDef JSON wire format, validation/compilation, `UGenSynth` instance |
| `crates/clausters-server/src/osc/mod.rs` | `decode_packet` — the only entry point for incoming OSC bytes |
| `crates/clausters-server/src/osc/server/` | The network thread: transports, dispatch, the immediate handlers (`commands/`, one module per resource family), the push subscriptions and the NRT/Faust pipelines |
| `crates/clausters-net` | the stream carriers, shared with the GUI host: TCP (on by default; length-prefixed framing) and WebSocket, their acceptor and connection threads, the client ceiling (`ClientSlots`), the `Hub` the network thread drains and the `Waker` that ends its recv |
| `crates/clausters-server/src/osc/translate/` | `CmdTranslator`: OSC message → `Cmd`, shared by the live server and the renderer; owns the tree mirror. Beside it: GraphDef instancing (`graph.rs`), MIDI bindings and voices (`midi.rs`), the reply payloads it reports (`queries.rs`), the `/buffer_*` commands parsed into NRT jobs (`buffers.rs`) |
| `crates/clausters-server/src/osc/graph.rs` | bus-usage analysis, the network-side `TreeMirror`, the stable topological sort behind `/group_sortMode` |
| `crates/clausters-server/src/osc/graphdef.rs` | GraphDef spec/instance types + the private-bus `RangeAllocator`; instantiation lives in `translate/graph.rs` |
| `crates/clausters-server/src/midi/` | standard channel-voice MIDI actuation — message-type conversions (`convert.rs`), bindings/voice state (per-channel bindings, MPE zones and their per-note voices), MIDI 1.0→2.0 widening; live input via `midir`/ALSA (`live.rs`, feature `midi`). `CmdTranslator::translate_midi_bytes` decodes a message and translates it into the equivalent `/synth_new`/`/node_set`/`/node_free` on the **network thread** (the audio thread is untouched). **MPE's decoder is not here**: the zone layout, the RPN parse and the per-note state machine are `clausters_midi::mpe`, shared with the GUI host and the clients, and the server holds one `Decoder` in its bindings. `recording.rs` is a MIDI recording, each message at its transport's clock, and the Standard MIDI File it is written as (`/midi_record`) |
| `crates/clausters-server/src/faust/` | libfaust embedding: hand-written FFI, compiler thread, JSON→Box interpreter (`boxes.rs`), `FaustDef`/`FaustSynth`; `soundfile("<bufnum>", n)` is filled from a server buffer at instantiation (`SoundfileData` in `synth.rs`) |
| `crates/clausters-server/src/main.rs` | CLI: realtime server (default) or `--nrt` renderer |

## The crates and their levels

The crates sit in levels, and **a crate depends only on crates of a lower level**. Cargo already refuses a cycle among ordinary dependencies; what it does not refuse is a dev-dependency that points up, which is how a crate's tests come to exercise the layer above it and drag that layer into its build. `crates/clausters-checks/tests/levels.rs` reads this table and every manifest, and fails on an edge that points up or sideways (dev- and build-dependencies included), on a crate the table does not name, and on a row that names a crate that is gone.

| Level | Crates | What the level is |
|---|---|---|
| 0 | `clausters-core`, `clausters-net`, `clausters-checks`, `clausters-gui-draw` | rules and formats every program shares, the GUI host's drawing base, and the repository's checks on itself; no crate of the project under them |
| 1 | `clausters-notation`, `clausters-midi`, `clausters-plugin-host` | one model or one device each, over the core |
| 2 | `clausters-document`, `clausters-verovio`, `clausters` | the document, which reads the notation model; the engraver's binding; the server |
| 3 | `clausters-editing` | the projections over the document |
| 4 | `clausters-apps` | the applications, each written once |
| 5 | `clausters-app-engine` | the applications joined to an engine |
| 6 | `clausters-ffi`, `clausters-core-web`, `clausters-web`, `clausters-nrt-web`, `clausters-gui` | the bindings and the hosts: what a client loads or runs |
| 7 | `clausters-editor` | a program built on a host: the code editor, which links the GUI host on the desktop and is a client of it in its process, and in a page is a client of the page's host (`crates/clausters-editor/page`) |

A new crate takes the lowest level its dependencies allow, and its row is added here in the same commit. A dependency that would point up is a sign the code is in the wrong crate: a test of two layers together belongs to the crate that joins them (`clausters-app-engine` for the server and the applications), not to the lower of the two.

The test keeps a list of the edges that break the rule today. It may only shrink: an entry that no longer matches a manifest fails the test too, so the list cannot outlive what it excuses.

## One implementation of each thing

A rule, a format, a view, a gesture or a tool exists once, and every place
that needs it calls that one. Two implementations of one thing are how the same
data comes to look or sound different in two places, and no compiler finds
them. This section is the working form of `AGENTS.md`'s rules on it ("What is
built is adapted, never written again", "A replacement replaces, in the same
change"), and it is the page to read **before writing** anything new.

**The rules:**

- **One owner per concept.** Each concept the project has is implemented by
  one module, the one the table below names. A change that needs it calls that
  module; where the module does not fit, it is extended (a parameter, a window
  onto it, a hook). A change that adds a concept adds its row.
- **Knowledge, not text.** What would change together is one thing, however
  differently it is spelled. Code that looks alike and would change apart is
  not a duplicate (the elements' conformance to one trait, a function's wasm
  and C ABI wrappers, a re-export list), and joining it is the wrong
  abstraction.
- **Dependencies point down.** Between crates, the levels above; inside the
  GUI host and the applications' crate, the layers of their own tables
  ("The host's modules and their layers", "The applications' modules and their
  layers").
- **Search before writing.** A new module, element, public function or script
  says in its commit which existing one was considered and why it was not
  extended. The table below is the first place searched, the code the second.
- **A replacement replaces.** The callers of what is written anew move to it
  and the old one is deleted in the same commit; a plan never leaves the
  callers for later.
- **A platform's difference goes through a trait.** What differs between a
  desktop and a page, or between two operating systems, sits behind a seam
  (the host's `Transport` and `DefStore`, the code editor's `Platform`), never
  in a copy of the code per platform.
- **A refactoring keeps behaviour.** Moving callers and deleting copies
  changes nothing a hand, a client or a file sees, and the existing suites
  prove it with no test edited. Where two copies disagree, which one is right
  is decided, and the change is a bug fix or a design error named as one, in
  a commit of its own, with a test that fails on the old behaviour.
- **A rule a script can read is a check.** It runs at zero, or with a list of
  the cases that break it today that only shrinks: an entry nothing matches
  any more fails too, so the list cannot outlive what it excuses.

**Who owns what.** The third column names the copies that still exist; the
plans' track "One implementation of each thing" removes them, and a row whose
third column is empty is a concept with one implementation.

| Concept | Its one implementation | Written again today in |
|---|---|---|
| A PCM sound file (WAV, RF64, W64) read and written | `clausters_core::formats::pcm` | |
| A compressed sound file decoded | `dsp::decode` (symphonia, one door: `Probed` for a header, `Decoded` for a buffer and a stream) | |
| A MIDI 1.0 message taken apart | `clausters_core::wire::midi::Message` (`parse`, and `played` for a note-on of velocity 0; the clients through `clausters_core_midi_parse` / `midiParse`) | |
| What a dynamic is worth, as an amplitude and as a velocity, and the way from one to the other | `clausters_core::events::event::dynamics` (`DYNAMICS`, `Scale`); a reading's own amplitudes through `Interpretation::velocities` | |
| OSC encoded and decoded | `clausters_core::wire::osc` (`decode_packet`, the encoders and `bundle_of`; the C ABI's typed flat doors and the wasm ones over them) | |
| An OSC score file | `clausters_core::wire::osc::score` (`read`, `write`, and `frame` for bundles already encoded) | |
| The platform's folders (configuration, data, cache, home) | `clausters_core::platform::folders` (over `dirs`; the Python client asks for its configuration file through `clausters_core_config_user_path`) | |
| Which project a program is in, and where its `clausters.toml` is searched from | `clausters_core::formats::project` (`Place`; the clients through `clausters_core_project`, and a page through `project_candidates`, `project_text` and `project_problem`) | |
| A named def kept on disk | `server::defstore`, over `clausters_core::platform::records` (a record's file, its write, its directory read back, and `Layers`, a project's folder over the user's); which folders is `formats::project::Data`. The host's GuiDefs go through the same records (`host::native::store`, `host::web::store`), opened over the project it is in by what `Host::keep_defs` was given | |
| A file written whole or not at all, in the place of the one there | `clausters_core::platform::files` (`Whole`, and `write`, `copy` and `replace` over it; `platform::records::atomic_write` for a record, which the disk is not waited for, and `formats::pcm::Writer` for a sound file). A client that writes a file itself: `clausters.base._files.write_file`, and `clients/web/src/base/whole.ts` under node, `engine/opfs.ts` in a page | |
| The name of a file to be written, which nobody else is given meanwhile | `clausters_core::platform::files` (`claim`, and `Claims` for several) |
| The calendar and the local time of the machine, and the stamp a file made now is named by | `clausters_core::platform::dates`; how a date is worded in a list is the host's (`host::dates`) |
| Which application reads which file, and what a surface of one takes when a file is dropped on it | `clausters_apps::kinds` (`opens`, `imported`, `applications`, `takes`, `is_of`), over `clausters_apps::files::of_kinds`, the extension test the host's choosers and `takes` read too | |
| What an application does with a drop on one of its surfaces | `clausters_apps::turn::Converse::dropped`, asked by `turn` before the window's verbs, never stale | |
| What a control shows, with a hand, its owner, a script and a bus writing it, and which reports of a queue are moot | `clausters_editing::parameter` (`Parameter`, `moot`), kept for every control of the host by `host::parameters`, which tells the element (`Element::show`) and is written by each road at the one place it passes: a set in `Host::set_props`, a hand in `gestures::effects`, an answer in `Host::settle`, a bus in the fronts' tick | |
| What a hand holds of a list its owner may state again under it (boxes, notes, points, markers, changes, spans), and a selection found again in it | `host::held` (`Thing`, `Hold`, `carried`), which the multitrack, the roll, the curve and the ruler hold by; let go of at the answer (`Element::answered`, from `Host::settle`). A run of drawn samples is held by `PendingEdit`, which draws it over the take | |
| A parameter a document holds: its name as text, its value read and written, what a link carries of it | `clausters_document::multitrack::parameters` (`Parameter`, `Values`, `with_links`), over the edit `SetParameters` | |
| A curve sampled into the table it is heard through, and when it is made again | `clausters_document::multitrack::nodes::tabulate`, kept from plan to plan by `multitrack::tables` (`Table`, `Tables`), which compares what a table was made of | |
| What an edit of a multitrack reaches: the plan, the takes, the notes, the chains, the parts of the picture | `clausters_document::multitrack::reach` (`Reach`), read by the window's corrections and by what sounds it, of an edit as of a step of the history (`editing::reached` in `clausters-apps`); which tracks' boxes and curves, `reach::tracks`, and what moved of them, `clausters_editing::multitrack::traces` before and after and `moved`, which makes whole the props that did; every kind of edit is held against making everything again in `crates/clausters-apps/src/editing/multitrack_operations/tests/reaches.rs` | |
| What an edit of a sequence changes, and what puts it back | `clausters_document::events::amend` (`between`, `Amendment`), the two directions of every edit (`Change`); what a roll is told of it, `clausters_editing::notes::Projection::moved` against what its window was last told; every kind of edit is held against drawing and sounding everything again in `crates/clausters-apps/src/editing/multitrack_operations/tests/reaches.rs` | |
| The id an application's parameter has at the host, what it is worth as the host is told it, and which of its gestures is one entry | `clausters_apps::parameters` (`Ids`, `Worth`, `Gestures`), over the history's `Entry::of_gesture`; which ones the multitrack declares and what a gesture on one is, `multitrack::editor::parameters` | |
| Whether a document is saved over the file it came from | `clausters_apps::kinds::saved_over` (the windows through `FileWindow::own_file`, both clients through the document door's `saved_over`) | |
| What kinds of file a sequence is written as, which of them is a copy, and what each leaves out | `clausters_apps::notes::file` (`saves`, `is_copy`, `write_as`, `left_out`), over `EventSequence::left_out_in_midi` and `events::conversion::left_out_on_a_page`; both clients through the document door (`sequence_write`, `sequence_left_out`) | |
| A file of a page's storage, read and written by a path | `clausters_core::platform::files`, one door with three ways behind it: the calling thread waits for the worker that has the storage (the applications' threads), the program gives its own bridge (the offline render), or, on a thread that may wait for nothing (the engine in an AudioWorklet), a copy in memory of its data folders answers (`platform::mirror`), which the page reads first and writes after (`clients/web/src/engine/worklet.ts`, `keep`) | |
| An effect's settings kept by name for its def, and which folder has them | `clausters_document::multitrack::presets` (`Preset`, `Presets`, over the def store's data folders), read and written through the engine an application holds (`HeldEngine::presets`, `keep_preset`); what lists, loads and names them for every application, `clausters_apps::effects` | |
| A def's second input of audio, and what an effect listens to by it | declared in `clausters_core::graphs::plugin_catalog` (`Sidechain`, read off each family by the server's `def_entry`), named in the document by `Effect::sidechain`, fitted and ordered by `clausters_document::multitrack::nodes` (`PlannedEffect::key`, `fit_chain`, and `mixer::fitted_graph` where the widths differ); what reaches a bus for a solo track's render or a group's sum, `routing::trace_back` | |
| A second-order section: its coefficients as scsynth's `BPeakEQ` family has them, and what it does to a frequency | `clausters_core::dsp::biquad` (`Biquad::scsynth`, `Biquad::magnitude`), which the server's filters run and a curve of them is computed from | |
| An equalizer's bands: which control of a def is what of which band, a band's values and their ranges, and the response they make together | `clausters_core::graphs::bands` (`declared`, `of_controls`, `Band`, `Response`), shown by `clausters_apps::effects` and drawn and moved by the host's `spectrum` (`elements::signal::bands`) | |
| What an effect takes away, its gain reduction | declared in `clausters_core::graphs::plugin_catalog` (`REDUCTION`, `PluginInfo::reduction`; read off each family by the server's `def_entry`), its buses made with the chain by `clausters_editing::instance` (`chain_readings`) and shown by `clausters_apps::effects` as the host's `meter` with `origin: "top"` | |
| A persisted FaustDef's record | `faust::record` (the source, read and written by every build), and `faust::cache` for the compiled bitcode beside it, which only the LLVM backend has | |
| A Faust def compiled in a page, and linked into the engine that plays it | the compiler is the NRT worker's (`clients/web/src/engine/nrt-worker.ts`, asked by the worklet or through `faust-compiler.ts`), the link `engine/faust-link.ts`, and the functions a def imports `faust::math`; an engine that runs on several threads links a def in each (`faust::shared`) | |
| The engine the applications play on | `clausters_app_engine::AppEngine`: on an `EngineDevice` (`device::Machine`, the machine's output, by `open_at`; a page's, `host::web::apps_engine`; a test's) or processed by whoever holds its other half (`detached`), with the same limits, buses and taps | |
| A lost audio device: noticing it, opening another, saying so | the stream's word is a mark of the engine's counters (`server::backend::stream_said`), taken by `OscServer::watch_device` over a `HoldsDevice` in a server of its own, and by `AppEngine::lost` and `go_on` in the applications' engine; both say it through `OscServer::say_device` | |
| What that engine runs with, and booting it again with something else | what may be chosen is `clausters_apps::preferences::engine`, what is asked of a device `clausters_app_engine::device::EngineConfig`, the boot `App::reopen` over `AppEngine::reopen`, asked by `host::preferences` alone; under it `OscServer::change_engine` gives a server another engine | |
| The samples a stroke writes between its points | `clausters_editing::samples::ramp` (the host's stroke as the pointer moves, `host::gestures::nav::extend_stroke`) and `samples::stroke` (a script's, through the points it names) | |
| A prop read as a flag | `clausters_editing::intake::truthy` | |
| A wire value read as a number or a text | `clausters_editing::intake` (`number`, `text`) | |
| What was used recently | `host::recent` | |
| What a reader may prefer for each application, what each preference is until chosen, and the window they are chosen in | `clausters_apps::preferences` (`Row`, `Section`, `Preferences`, `Shown`), every application's gathered by `clausters_apps::editing::preferences`; kept, shown over a window and put in force at the space bar by `host::preferences`; the code editor composes the same window over sections of its own | |
| The view brought to a position cursor that no pointer on it put | `gestures::nav::show_place` on a time axis and `gestures::focus::reveal` through the planes that pan a page, where `Host::cursor_in_view` says so | An application says where it put the cursor (the `placed` effect) and moves no view |
| The position cursor and a selection's edge moved by keys: the step, its speed while a key is held, which edge moves | `gestures::walk` in the host, over the view `Gestures::addressed` picks for Home and End too | |
| The look in force, light, dark or the system's, and the reader's choice of it | `host::look`, followed from the desktop by the native shell and from `prefers-color-scheme` by the page's | |
| The colors and the sizes a window is drawn in, out of the look, the theme in force, the configuration, a script's tables and each application's own | `host::style` | |
| A theme's file, read and written, and the two tables it is laid as | `clausters_core::formats::theme`, which the host and both clients call | |
| Which themes a reader keeps, which is in force in every window and in each application, and the menu's list of them | `host::themes` | |
| A color a script names, its own or a theme's role | `clausters_gui_draw::theme::Tint` | |
| What a status bar shows: its sections, the history and which a reader hid | `host::status`, a dock's one bar its footer's | |
| The lanes of a time ruler: which kinds of thing a strip carries beside its ticks (markers, changes, spans), how thick it is for them and where each lane stands | `host::ruler::lanes` (`thickness`, `split`), asked through `EditorProps::lanes`, `strip_h` and `split_strip` by the layout, the drawing, the hit test and the gestures; an application's strip as tall through `clausters_apps::ruler::TimeRuler::height` | |
| A marker on a ruler: where it stands, its numbered tag, its colour and the line it draws down the views of its group, what a press finds of it, its tab | `host::markers`, which every ruler of every view draws and hits its markers through, and whose line the frame draws down the members of the ruler's group (`frame::draw::draw_marker_lines`); its card and a span's, opened by a double click on it or its menu's entry, are a form, `clausters_apps::ruler::card` (its fields, its colours, how a time is read and kept), put up as the host's own popover over the ruler's window by `host::ruler_card`, which finds what it edits again by what it was and reports the list as a Ctrl+click does (`markers::report`, `markers::spans_report`); a drag of a tag, of a span's edge or of an end of the punch is the gesture machine's (`gestures::nav::Grip`). An application reads both lists back through one door: `clausters_editing::markers::read`, and `clausters_editing::multitrack`'s reading of `"spans"` into its sections | |
| A change of the tempo or the meter on a ruler: its tag, its wedge where it ramps, what a press finds of it, its menu | `host::changes`, over the axis' `changes`; carried by the gesture machine as a marker is (`gestures::nav::Grip`). The list is the Tempo and Meter panel's rows, stated by `clausters_apps::tempo_panel::Counted::changes`, and what a hand did there is read by `TempoPanel::on_ruler` into the panel's own verbs, in the multitrack and the notes editor | |
| The grid of an axis in beats: where a placement lands, which lines are drawn and how they thin out | `clausters_core::timing::counting::BeatGrid`, counted from each bar, asked by every placement of the host (`host::structures::boxes::Grid`), by a quantize and a split at the grid (`clausters_apps::grid::of`) and by the lines down a view (`host::grid`, drawn by the multitrack and the roll) | |
| A marker: its record, and where it goes when time is taken out of its holder or put in | `clausters_document::marker` (`Marker`, on seconds or on beats; `close`, `open`), held by a multitrack, a take (`parts::Take::markers`) and a sequence (`events::EventSequence::markers`) | |
| An application's markers stated on its time ruler and read back as changes | `clausters_editing::markers` (`ruler`, `read`, through an `Axis` between the holder's unit and the strip's samples), stated through `clausters_apps::ruler::TimeRuler::mark` by the multitrack, the audio editor and the notes editor | |
| A ruler's markers as a list, chosen, gone to, named, timed and removed there | `host::elements::marker_list`, the `table` that `shows` them, over its rows (`table::Rows`) and what it asks of the ruler (`widget::element::OnRuler`); its panel in the applications is `clausters_apps::ruler::list` | |
| A tempo or a meter changed at one place of a timeline: written, moved, taken away, and what the changes after it do | `clausters_document::multitrack::counted`, which the sequence's own (`events::counted`) reads for its tempo map; its panel and its verbs in the applications are `clausters_apps::tempo_panel` | |
| The history as a list: its entries, the state it is in and the one saved, a row chosen gone to | `clausters_apps::history_list`, the panel every application composes and the rows of it, filled by the context (`Editing::window_history`) and told by the host when they move; the walk to a state is `clausters_document::history::Direction::To` | |
| Which tracks are out of sight (a track hidden, and what it holds), and tracks moved among the rows | `clausters_document::multitrack::routing` (`out_of_sight`, `move_before`), read by the projection (`tracks_hidden`), the mixer's strips and the list of the tracks (`clausters_apps::multitrack`, `tracks_panel`) | |
| What reaches a group, as a job to render, and whether a measured sum still holds | `clausters_document::multitrack::render::measured`, read by `clausters_apps::multitrack` (`editor/sums`), which keeps the renders and says which rows show them | |
| A marker in a file: a WAV, RF64 or W64's cue points, a Standard MIDI File's Marker events | `clausters_core::formats::pcm` (`cue_points`, `write_cue_points`); `clausters_midi` (`read_smf`, `write_smf_with_tempo`, and `merge` for a file saved over), read into a sequence by `EventSequence::read_midi_markers` | |
| A strip of tools of an element: where its tools and its trail stand, drawn and pressed, and the same tools as a menu's entries | `host::strip`, over what the element declares (`Element::strip_tools`); where the strip is, its own top, its window's header or a row under its panel's tabs, is `host::header`, as the dock says it (`Dock::docked`); a panel's menu leads with the entries (`Host::header_entries`) and a pick is performed by the element (`gestures::header_command`) | |
| A name typed in place over a label: its keys, the window's verbs and actions on it, the pointer on it, the focus leaving it | `host::elements::in_place::InPlace`, which an owner keeps and draws (a track's header, a file list's entry), or draws itself as a line of its own text and says where it stands (`InPlace::drawn_as_line`: a text of an engraved page), seen below the elements as `host::widget::in_place::InPlaceField` and driven by `host::gestures::in_place` | |
| An undo pile | `clausters_document::history` | `host::graphics::textedit::Steps`, a text's own while it is typed in (the field's and the code element's) |
| What changed in a window since its picture was drawn | `host::damage` (`Damage`), marked by the host's doors (`Host::widget_kind_mut` a widget, `Host::window_def_mut` the whole window) and read by the frame of parts (`frame::parts`), which adds what reads the host's state that changed (`parts::Seen`) | |
| What is being written, drawn as it comes: a take, notes, a curve | the `growing` and `grown` props, whose pieces `elements::notes::played` reads (`Run`, a run of notes) for the roll and for `elements::multitrack::growing`; the frame draws where they were added (`Element::grows` and `grown`, `Damage::grew`). What is told is the application's: `notes::recorded::Coming` for the notes of a pass, `multitrack::editor::automation_writing` for a curve | |
| A signal of values made into the few points that draw it, as it comes | `clausters_core::math::simplify` (`Simplifier`) | |
| How a control's value lies along its travel (a curve, a ratio, a fader's law) | `clausters_core::math::warp` (`Warp`), which the host's controls and the automation both read | |
| The trees of the windows, and the sizes a layout measured of them, kept from one layout to the next until the tree, the size table or a face changes | `host::trees` (`Trees`: every mutable door forgets the sizes but `unmarked` and `each_unmarked`, for what moves no size), over `host::widget::size::measuring` | |
| Asking a window for a frame | `crate::gpu::ask_redraw`, through `Gpu::request_redraw` on the desktop and the page's canvases alike: a window is asked once until its frame is drawn, and the answer is `gpu::Answering`, the handler every event loop runs its own inside, which lets the next ask through on a `RedrawRequested` before the handler draws (`crates/clausters-checks/tests/redraws.rs` reads that every loop is run so); winit does not promise that its asks come together, and in a page each one cancelled the animation frame waiting | |
| What a track's header shows, and in which order | `clausters_apps::track_headers`: the controls with their verbs, laid out in that order by `graphics::track::header_parts`, the first with no room ending the row; the edges a hand drags are `Multitrack::edge_at` |
| A window following what is written, or the playing cursor | `Host::move_timeline_view` (`host::concerns::follow`): the paging while a take is written and the follow of a group's view (`Host::follow_heads` on the tick, `Host::follow_frame` before each frame with the clock it draws by; the axis' `follow`); a hand's pan or zoom goes through `Host::pan_timeline` and `Host::zoom_timeline`, the edge scroll too: a press holds the follow while the button is down (`Host::hold_follow_under`, let go by `Host::let_go_follows` on the release) and nothing else does, and a zoom keeps it, anchored at the cursor it follows (`Host::following_head`) | |
| The window over a whole axis: a strip that shows everything, its rectangle and its hand | `graphics::overview` (the keyboard's strip and the time axis' `field` are both it); an application's strip and its verb are `clausters_apps::overview` | |
| A scrolled view | `host::scroll` (an axis is a `Span`: its clamp, a notch, a reveal; `notch` reads the modifiers), the bar `controls::ScrollBar` | |
| A render pipeline built | `view::Target::pipeline` | |
| A sheet packed by shelves (glyphs, pictures) | `clausters_gui_draw::sheet` | |
| A windowed front over winit | `host::front`: a window's hand, the host's effects read once, the input handed to the gesture machine; `host::front::dock`: a shell's routing to its panes and chrome, what a pane is told as the layout moves, `/gui_dock`; `host::front::leg`: what a front sends the audio server and the replies' questions answered over a window's slots; `host::front::window`: what a window draws with (`WindowRender`), one frame of it and its live tick (`tick_window`), both over what it reads (`window_source`: its own source, an application's engine, or the front's bus); each shell implements its platform's part (`gui::front`, `gui::dock`, `gui::serverleg`, `web::front`, `web::dock`, `web::serverleg`) | each shell's event loop and what it schedules on it |
| A dock: its layout of splits and groups of tabs, its measures, the hand on its dividers, bars and tabs, the fold, a panel's menu | `host::dock` (`tree`, `Dock`), over whole windows at the host's root (`--dock`, each drawn into a texture and composed by `Composer`) or over the subtrees of one window (`dock` in a GuiDef, `dock::within`, held by the tree through `widget::docked::Docked` and handed the hand by `gestures::dock`) | |
| A server's reply parsed (a node tree, a def, a buffer) | `clausters_core::wire::replies` (the host calls it typed, both clients through `clausters_core_reply_read` / `reply_read`) | |
| A transport's arithmetic (anchor, latency, pause, loop) | `clausters_core::timing::timeline` for both clients' `Timeline` (its items' order by beat, a pass's next onset, its loop's wrap) and `PlayheadSync` (the line's anchor, its tail, a pass's end); `clausters_apps::transport` and `clausters_editing::pass` for an application, which plays on a server transport | |
| Where a transport is, with a locate on its way | `clausters_core::timing::transport_pass` (`TransportReading`, what one block published; `Locate`, sent and counted as made until the position leaves the run it was on, a stop's fade included), read by the server's replies and lanes and by `clausters_app_engine`'s | |
| The order a transport plays spans of its axis in | `clausters::server::engine::Chain`: the step a position is in and the jump out of it, asked by the audio thread that walks it and by whoever feeds the event lanes ahead (`osc::server::lanes::Standing`). A reader reads through the jump as through a loop's wrap (`dsp::ListWrap`), and which spans is a pass's to say (`clausters_editing::pass::Pass::Chain`, over `multitrack::sections::spans`) |
| A metronome's clicks and the count before a recording | `clausters_editing::metronome` (where the beats are, `Counts`; the clicks as a lane of the editor's transport; the count as a transport that rolls the editor's), over the click of `clausters_core::graphs::metronome` |
| The MIDI ports of a program: the fixed ones, one each way for every device, what each is called and who hears it | `clausters_midi::live::Ports` (the fixed ports it is asked to `keep`, the devices, what comes in and what is sent, in one client of ALSA's sequencer on Linux), `clausters_midi::inputs` (`names`, `hears`; a page's Web MIDI names its own by them); which are fixed, `clausters_apps::preferences::midi` for the applications and `--midi` for the server | |
| Notes that play out of a MIDI output | `clausters_editing::outputs` (`player`: the node that takes a box's or a roll's notes in place of an instrument), `MidiOut` in the server's `node::midi_out` (what its event bus says as MIDI messages, each at its sample), `clausters_app_engine::AppEngine::midi_sent` (each with the instant it is heard), and the host's front, which sends it | |
| A recording: what is written of the device, and where it lands | `clausters_core::graphs::recorder` (the two defs), `clausters_editing::recorder` (the files begun on a lane message at one sample, the inputs heard and metered), `clausters_apps::editing::multitrack_recording` (one recording from the verb to its regions), `clausters_apps::editing::roll_recording` (one into a roll's sequence), `clausters_apps::editing::stretch` (when either begins, how long it rolled and when it is over) and `clausters_document::multitrack::recording` (the passes a transport made, and the regions and lanes they are); the MIDI that comes in is kept by the engine (`midi::recording` in the server's crate) and read and laid into a sequence by `clausters_apps::notes::recorded` |
| How long a sound takes to the ear, and from the microphone to the engine | `clausters::server::latency` (`Latency`: the two device callbacks' stamps, joined by where the engine reads each captured frame), read by `/server_status` and by an application over its own engine |
| The document's value types as JSON | `clausters-document` (serde): read whole and written through `clausters_document::value`, and a multitrack's structures read whole through its handle's `"whole": true`, so both clients' `document` modules name their fields and default none; a multitrack session's views and its end through `clausters_apps::values`, the same door |
| A component bundle | `clausters_core::formats::bundle` reads, validates and writes it (`bundle::write`, which both clients' `Bundle` hand their declarations to) | |
| The command line | `clausters_core::formats::config::cli` (the shared flags and the one parse, over `clap`) | |
| The log of a program that opens the host's windows (its level, what it mutes, where it writes) | `clausters_gui::logging` (the server's own is `clausters::logging`, reloaded live by `/server_verbosity`) | |
| A tuplet: what the tuplets of a voice are, how a value is distributed over what follows, what writing over a stretch of a voice leaves, one made and taken away | `clausters_notation::tuplet` (`spans`, `spread`, `overwrite`, `divide`, `dissolve`): note entry, a paste (`clausters_notation::passage`), an item given another value and one moved to another voice all write through its `overwrite`, and the MEI is written and read by its units | |
| Which notes are under a beam: the groups a meter gives a measure or the score says, the beams they give, and what of them a hand wrote | `clausters_notation::beams` (`by_hand` before an edit and `settle` after it, in `ops::apply_all`; a sequence's section keeps the first, and a page read from a sequence ends with the second) | |
| A score written out as it is played: its repeats, endings and jumps as measures of their own, each with its meter, key and marks | `clausters_notation::played` (`written_out`), over the order `unroll` says; what a sequence rendered from a score says of its page | |
| A key signature and its tonic | `clausters_core::events::event::notation` (`TONICS`, `fifths_of`, `key_of`); its MEI spelling `clausters_notation::mei::key_sig` | |
| The key a note of a sequence is in, its changes counted | `EventSequence::key_at` (`clausters_document::events::counted`); on a page, `Sheet::key_at` | |
| The four-point cubic | `dsp::interp` (`cubic`; `coefficients` and `at` for a curve read many times), in `f32` or `f64` | |
| A slice's input read, a value folded into a range | `clausters_core::math::builtins` (`at`, `fold`) | |
| A PNG | the `png` crate (`host::picture` reads one, `host::png` writes one) | |
| A menu bar and a toolbar of an application, and which verbs a window with no file takes (`NEEDS_NO_FILE`) | `clausters_apps::chrome` | |
| A dock's layout kept by what lasts: its panes renamed (a pane's role, a panel's name) and back, the groups their tabs and folds, a split its shares | `clausters_apps::dock_layout` (`rename`, `beside`, `panes`), read by the code editor for its window's arrangement and by the host's dock for a window composed again (`Dock::carry`) and for an application's panels kept with the project (`Dock::kept`, `Dock::lay`, the host entry's `panels`) | |
| A window's panels by name: where each stands at first (beside its work or in a band over it), the verbs that show, hide and switch one (`show_panel`, `hide_panel`, `toggle_panel`, the View menu's entries), a close mark's report, and what a client reads of them | `clausters_apps::panels` (`Panel`, declared by each application and stood in its window's dock by `dock` and `dock_work`; `Panels`, which each application implements by saying its panels and showing one, and `turn`, `checked`, `read`, `reported`, written once); the dock places, folds, closes and moves them (`host::dock`); the clients' `HostedEditor.show_panel` and its kin call the window's verb | |
| A window or a dialog of the host's own, defined and freed | `Host::define_own`, `Host::free_own` (`host::define`), from `ClientId::own` | |
| Where a dialog stands over its window: centred, or a popover where the press that asked for it was | `host::layout` (`place_all`; `place_at`, a card at a point, which the popup layer's context menus are placed by too), the point recorded by `Host::pressed` and given to a popover as it comes up by `host::dialogs` | |
| Snapping to a grid | `host::structures::boxes::snap`, over `TempoMap::snap_beats` | |
| The steps a window's grid is chosen among, in its menu, its toolbar and the preferences | `clausters_apps::grid` | |
| An edit of a region of a spectrum (its level, an erasure, a fill), the region alone, and the mask of a free-hand region | `clausters_core::dsp::spectral`, run by the server's `/buffer_spectral`; the region selected and its verbs are the audio editor's (`audio::editor::region`), hearing, copying and measuring it alone `audio::editor::alone`, the tools and their settings `audio::spectral` | |
| A forward FFT, an analysis window | `clausters_core::dsp::fft`, `clausters_core::dsp::window` | |
| A random stream | `clausters_core::math::rng` | |
| What a def is to a hand inserting one (its kind, its tags, its width), and the browse over a catalog of them | `clausters_core::graphs::plugin_catalog` (`DefEntry`, read by the server from a def's declared `in` and `out` and its author's `metadata` (a FaustDef's global `declare`s, through `Declared::declare`), `effects_catalog` and `browse`); the engine an application holds lists its store through `HeldEngine::defs` | |
| The widget a def's control is set with, and its value as text | `clausters_core::graphs::node_editor` (`widget`, `text`), which the generic node editor binds to a node and an application's effects panel reports to its owner | |
| A chain of effects in an application: the browser, the chain and the effect's panel | `clausters_apps::effects`, composed by the multitrack over its tracks', regions' and master's chains, and by the audio editor over its processes' list | |
| An effect inserted on a strip (its dry copy, the effect in place, the blend a bypass fades) | `clausters_core::graphs::mixer` (`fx_members`, `with_effects`, over the server's open slot, `"open": true`); an effect of another width than its bus is `fitted_graph` | |
| A multitrack's routing: buses, a track's feed and output, its sends at their taps, folders, and what a solo silences | `clausters_document::multitrack::routing` (`solo_muted`, `silenced`, `output_of`; a folder's containment and the rows' order, `put_in_folder`, `contain_by_place`, `tree_order`; which tracks play regions and take boxes, `plays_regions`, checked where every edit applies by `check_boxes`); planned by `nodes::plan` into each track's `input`, `output` and `sends`, made by `clausters_editing::instance` in the track graph's open `input`, `output` and `send.<tap>` slots | |
| A downmix between widths (the standard table, ITU-R BS.775, for 5.1 and quad to stereo and mono) | `clausters_core::dsp::channel_matrix::ChannelMatrix::downmix` | |
| A region heard at a pitch that is not its speed: kept at its pitch, transposed, its formants kept; the phase vocoder in its two variants (real time and offline, `vocoder`), and WSOLA, the simpler real-time algorithm (`grains`) | `clausters_core::dsp::stretch`, read per region by `clausters-app-engine`'s `PlacedRead` at the tier its list names (`PlacedList::tier`, a render's `Render::tier`) and, in real time, by the multitrack's choice (`Defaults::real_time_stretch`) | |
| A signal read at any position through a windowed sinc | `clausters_core::dsp::resample::Sinc` | |
| A whole signal taken to another sample rate (a take resampled, a file saved at another rate) | `clausters_core::dsp::resample::Converter`, run by a render's step on its way to the file (`Render::to_rate`) | |
| Samples rounded to 16 or 8 bits through a dither, and its noise shaped | `clausters_core::dsp::dither` (`Quantizer`, `Dither::applies`), run by a render's step after its rate (`Render::dither`); the words a form shows are `clausters_apps::kinds::DITHERS` | |
| The mixer of an application: a strip per track and the master's, the routing grid | `clausters_apps` multitrack editor's `mixer_panel`, over the document's tracks, buses and master | |
| Link sets: edit links, mix links, quick links and the VCA (what a moved member carries, the boxes a held one takes, the gain a VCA resolves to) | `clausters_document::multitrack::links` (`propagate`, `linked_regions`, `vca_of`), carried by `SetTracks`, planned into each member's `vca` port; the groups' list is the multitrack editor's `link_groups` | |
| What a tempo change moves: a region's axis, its own or its track's | `clausters_document::multitrack::beats` (`retempo`, `timebase_of`) | |
| Mix snapshots: the strips' values taken and recalled, whole or by attribute | `clausters_document::multitrack::snapshots` (`take`, `recall`), set whole by `SetSnapshots` | |
| Track templates: a track with nothing placed and the buses it names, made again in any multitrack | `clausters_document::multitrack::templates` (`template_of`, `instantiate`) | |
| Trim curves: a second curve on a port, added to the first and folded into it | `clausters_document::multitrack::trims` (`folded`, `played`, `coalesce`), folded by the node plan before it tabulates | |
| Curve regions: spans of a curve that are objects, copied, linked and dissolved | `clausters_document::multitrack::curve_regions` (`make`, `copy`, `link`, `linked_points`), moved by the area's splice | |
| Comping: a take lane's span promoted into the comp, a seam moved, lanes exploded, collapsed and cropped, alternates matched | `clausters_document::multitrack::comping` | |
| Sections and the chain: named spans copied and deleted with what they cover, and the chain flattened into the timeline | `clausters_document::multitrack::sections` (`copy`, `delete`, `flatten`), set whole by `SetSections`, moved by a rippled insert or delete | |
| A peak pyramid | `clausters_core::analysis::peaks` | |
| A take measured while it is recorded | `clausters_app_engine::following` (`Followed`: one thread for every file being written, over `peaks::measure::Measure`), which an application reaches by `Caller::follow` | |
| A signal's statistics (peak, true peak, DC offset, RMS, loudness) | `clausters_core::analysis::statistics`, folded over a whole file by `formats::pcm::fold_blocks` (the one block reader the peaks' measure shares), and asked of the engine as a `Step::Measure` or a render's `statistics` | |
| A signal drawn against time, at the level a placement plays it, and a group's row as the sum of what reaches it | `host::graphics::signal::trace::draw_channel`, the one renderer, over a `Trace`: a box's fades, level and gain curve are `signal::gain` applied to the column it read, and a group's row is `signal::sum`, the columns of its parts added | |
| A picture kept in parts: a part copied while its key stands, and cut into a narrower clip than it was built under | `clausters_gui_draw::paint::KeptParts`, over `Mesh::append_cut` | |
| What a drawing asks of more than one rect of it, asked once a frame (a trace's level over its span, a multitrack's boxes on screen) | `host::graphics::once` (`answering_once`, `once`) | |
| Where a placed widget draws past its rect (its focus ring, its fringe, the header's slot it owns) | `host::frame::parts::draws_in`, read by what a frame of parts draws again and by what a rect asks | |
| A sound file's tags | `clausters_core::formats::pcm::tags` for a PCM file's INFO list, `dsp::decode::Probed::tags` for a compressed one; carried by `SoundInfo.tags` and a take's `Header.tags` | |
| A list of sound files in an application (its columns, its marks, its carry) | `clausters_apps::file_list`, which the audio editor's open files and the multitrack's sources are derived from | |
| What a sound file is, and its statistics, shown beside a list | `clausters_apps::inspector` | |
| The fields of a selection: the value several things held share, or how far they are moved where they differ, each field a parameter of the window, and a value written on each thing, one for all or by the same amount as far as the first limit | `clausters_apps::fields`, with the parameter's name from `clausters_apps::parameters` (`held_name`), which the notes editor's inspector of the notes marked and the multitrack's of the boxes held are each over their own things | |
| A copy, a cut and a paste of notes with their keys, curves and joins, and what a format they land in cannot say | `clausters_editing::notes::copies` (the clipboard's `events` kind, whose flat `notes` a roll with no owner pastes); fresh ids are `EventSequence::numbered` |
| A copy, a cut and a paste of regions, whole or cut at an area's edges, with their curves' spans by port, and where they land | `clausters_document::multitrack::copy` (the clipboard's `regions` kind); the multitrack element keeps the landing and the fit refusal | |
| An area of a multitrack and the edit policies (ripple, overlap, automation follows, paste mode): delete, insert and crop over an area, regions taken out, and what an overlap or a moved region does to what is behind it | `clausters_document::multitrack::area`; the policies are arguments of the verbs that produce intents, never fields of an intent; the window keeps the ones it passes (`clausters_apps::multitrack::editor::policy`) | |
| What each verb does to each property of a region | `clausters_document::multitrack::behaviour`, checked against the type by a test | |
| The standard verbs over regions (nudge, spot, repeat, trim, slip, align, split at instants, strip, reverse, channels, normalize, attributes, replace, groups, links, timebase), each over what a region is to the others | `clausters_document::multitrack::regions`, which the multitrack window's Region menu (`clausters_apps::multitrack::editor::region_verbs`) and a script's `relate` call | |
| What a region's lock holds, and an edit it refuses | `clausters_document::multitrack::lock` (`check`, asked by the one applier; `editable` for the verbs over many regions) | |
| What a tempo change does to the regions fixed on beats | `clausters_document::multitrack::beats::retempo`, which every writer of the tempo map goes through (an import's tempo, both clients' `set_tempo`) | |
| A take's amplitude envelope read off its peaks: its peak, its silences, its onsets | `clausters_core::analysis::envelope`, over `analysis::peaks` | |
| What a port of the channel strip is (its value domain, unit, range and initial value), which shapes a curve of it takes, and where a value between a stepped port's values lands | `clausters_core::graphs::mixer::ports`, beside the strip it describes; the document's rule over curves (`multitrack::target`), the host's dials and stepped lanes and both clients (`strip_ports`, `stripPorts`) read it | |
| What a curve of the multitrack drives: an owner inside its holder and a port | `clausters_document::multitrack::target`, which a hand's menu and a script's `add` ask for a port's curve through (`add_curve`) | |
| OSC over TCP and WebSocket | `clausters-net` | |
| Seconds and samples | `clausters_core::timing::tempoclock` | |
| A time written, read and turned in a ruler's unit: clock time, bars and beats, samples, a timecode; a place or a length | `clausters_core::timing::counting`, which a ruler's labels, a view's reading at the pointer and the time field (`host::elements::number`, a `number` that names its ruler) all use; the field is told the unit by `Host::sync_times` | |
| What a window's clock and its selection's figures read, and the tempo and the meter at the play cursor: a mark of an axis shown in a field or a label, and moved by a time typed there | `host::concerns::times` (`Host::stand_times`, before each frame) and `gestures::nav::put_mark`, which reports as the ruler does; the toolbar's fields are `clausters_apps::times`, which the audio editor, the multitrack and the roll compose | |
| A file dialog, and a page's storage managed (the same dialog choosing nothing, the host's `opfs` verb) | `host::file_dialog` | |
| A sound file heard on its own, before any document holds it | `clausters_app_engine::listening`, over the audio editor's playback and its reader of a take, asked by `clausters_apps::takes::Listen`; the file dialog's row is `host::file_dialog::sound` | |
| What a reader deletes on the disk, moved to the desktop's trash or left where it is | `host::trash` (the `trash` crate on Linux and macOS, the shell's own operation on Windows), which a chooser's `remove` and the code editor's environments go through | a program's own files (a render no list names, a working folder, a cache), which each owner removes |
| Type-ahead over a list | `host::type_ahead` | |
| A date written for a reader | `host::dates` | |
| An application's dialogs, closing and quitting (what a quit asks; the host goes over the documents, `host::quit`, in the order of `Dock::tour`) | `clausters_apps::forms`, `closing`, `quitting` | |
| A window's file as it was read or written: what changed on disk, what a window that comes back does of it (`on_disk::back`: read again, or `on_disk::CHANGED` or `GONE_FILES` asked), what a save over it would lose, the question it asks (`closing::OVER`) | `clausters_apps::on_disk` | the code editor's, which reads through its `Platform` and keeps the file's text |
| A sequence written over the MIDI file it was read from, keeping what a sequence has no place for | `clausters_midi::merge`, through `clausters_apps::notes::file::write_over` | |
| What an application's window holds, read whole by a client | `clausters_apps::editing::Editing::read` (an audio member's take written by its `write` action, `Command::Write`) | |
| Which client holds an application's window, its take and its release | `AudioHost::hold` and `Host::release_app_window` (`host::audio_editor`); the application thread's version its clients know, `App::tell` (`host::audio_app`) | |
| A gesture | `host::gestures` | |
| What is under the pointer, for a press and for the shape said before it | `host::gestures::under` | |
| What is under the pointer, said: a view's reading and a control's name and value, on the status bar and nowhere else | `Element::reading` and `Element::held`, said through `host::status::control_said`; a time view's through `frame::draw::draw_editor_overlay`; a symbolic score's element by `clausters_notation::said` | |
| What floats over the host's windows, one at a time: the last list, note or card opened takes the others down, and nothing passive opens under a menu | `Host::floated` and `Host::menu_open` in `host::concerns::popup` (`Element::take_opened`, `close_own_popups`) | |
| A drag that carries something from one element to another (drag and drop), its proxy beside the pointer and the drop | `host::gestures::carry` (`Element::carry_over`, `carry_dropped`) | |
| What a window and its widgets are left as, kept for the next time it is defined (the application's layer of kept state) | `host::remember` (the memory, by the window's `remember` key, kept through a `Record`: a file natively, `web::remember` in a page), `host::widget::kept` (what a widget keeps: its element's `Element::kept`, required, and what every widget has), and the host's taking and laying over in `host::concerns::kept`; a view asked for before its extent is known waits in `TimelineGroups::wanted`. The document's layer is the window's owner's (`"kept"`, `Host::kept_to_tell`, and the window's `kept` prop, `Host::lay_kept`); the project's layer is `host::remember::Projects` (`/gui_keep`, by the project's folder, among the user's data) and the host's own entry of it in `host::project` | |
| Which program holds a project, one at a time, and asking the holder to the front | `host::holder` (the `Holders` a host is handed: `host::native::holder`, a lock of the data directory and a loopback port, and `host::web::holder`, a lock of the browser's and a channel between tabs); the host asks before it starts in a project or goes to one, in `host::project` | |
| What is unsaved, kept against an end nobody asked for and opened again by the next run | `host::recovery` (when, and the platform's `Recovery`: `DiskRecovery`, and `host::web::recovery`), over a record in the window's working folder (`host::kept`, which also says what a sweep spares); what each application keeps is `clausters_apps::recovery` (`Editing::kept`) | |
| A lock of the browser's, held for as long as a tab lives | `host::web::locks`, for a project's hold and a working folder's | |
| Whether there is memory for something as large as somebody asks, before it is made | `clausters_core::platform::memory` (`vec_for`, `room_for`), for the server's buffers, a file read whole and what a page brings into its module | |
| A widget that takes a carry by what it declares (`takes`), its mark and its drop | `host::widget::takes`, found by `interact::taker` and asked by `host::gestures::carry` after the element under the pointer; the mark is `controls::drop_place`, which a chooser's folder is drawn with too | |
| Files dragged in from outside the host's windows, made that carry | `host::front::outside`, fed by `host::gui::dropped` (winit's drag) and `host::web::dropped` (the browser's) | |
| Files brought into a multitrack: what an import makes and reads | `clausters_apps::multitrack::import` (`audio`, `midi`: a copy, a decode, a MIDI file read whole or track by track) | |
| Where an import's boxes go | `clausters_document::multitrack::import::place` | |
| A render of a multitrack over its axes (scope, tap, destination, originals, tail), a freeze and a region's offline processes: the jobs, what each sounds, and what lands | `clausters_document::multitrack::render` (`plan`, `freeze`, `process`, `land`, and `played`, which the node plan and the reads take a frozen track through) | |
| A render job as the score an offline server sounds | `clausters_editing::render`: the steps the multitrack's playback answers on a server (`MultitrackPlayback` in an `Applier`), its tracks read as they play (`Read::placed`), the defs a store keeps sent first (the server's `def_sends`) | |
| A render asked of a multitrack's window, as one operation | `clausters_apps::multitrack::rendering` (prepared, carried as `Command::Render`, landed in one entry by the editing context); its form and verbs are the window's `renders` | |
| Where a multitrack keeps its own files, and how it names any file | `clausters_apps::multitrack::sources::Place`, for the window's save and the clients' | |
| A sequence's file: read, written, and which of a multitrack's sequences a save writes where | `clausters_apps::multitrack::sequences` (`open`, `externalized`) over `clausters_apps::notes::file`; both clients' `EventSequence.open`/`save` and their `DocumentFile.save` through `clausters_apps::values` | |
| A MIDI file read track by track | `clausters_midi::read_smf_tracks`, beside `read_smf` over one parse | |

**What is checked** (`crates/clausters-checks`): the crates' levels and the
two crates' layers (above and in their sections); that an open plan never
leaves a replacement's callers for later (`plans`); that the archive of
closed plans holds no item left open beyond the ones it already holds, each
with where it was taken (`plans`); that every tracked script is named by
something, a document, a workflow, another script or an import (`tools`);
that no two crates define a free function of one name and one list of
parameter types (`names`); that no two sources share a run of ten lines
that say something (`copies`); that what deletes a file is listed with what
it deletes (`deletes`); and that `AGENTS.md` and the skills cite only
paths that exist, and the skills no milestone and no date (`skills`). `names` and `copies` read a list beside them: what
is alike and is not a copy, with why, and the copies there are today, each
with where it is joined, a list that only shrinks.

## Memory lifecycle

The rule behind everything: **memory is allocated on the network (or NRT / compiler) thread, used on the audio thread, and freed back on the network thread.** The audio thread only moves pointers.

1. A command arrives over OSC. The network thread builds the complete object — e.g. `/synth_new` boxes a `UGenSynth` with its UGens and wires, `/group_new` pre-reserves the child list — and pushes a `Cmd` into the command FIFO.
2. `process_block` drains the FIFO and plugs the object into the tree: O(1), no allocation.
3. When a node dies (`/node_free`, replace actions, or an `EnvGen` done action — see below), the boxed synth leaves through the **garbage FIFO** as a `Garbage` variant; the network thread drops it (`collect_garbage`), updating its mirrors.
4. Rejected commands (duplicate ID, unknown target, full slab/group) come back as `Garbage::RejectedSynth`/`RejectedGroup` so the memory still dies off the audio thread.

Two shared structures cross threads without the FIFOs:

- **Control buses**: `--control-buses` atomics, 16384 by default (`dsp::ControlBuses`). Immediate `/bus_set` and `/bus_get` are served directly on the network thread; the audio thread reads them through `InCtl`. A *scheduled* `/bus_set` must land on its exact sample, so it travels as `Cmd::SetControlBus` instead. With an IPC segment the backing array lives in shared memory: other processes write the same atomics.
- **Watching an audio bus**: a control bus lives in the segment permanently, but an audio bus is engine memory one block at a time, so the segment carries single-channel **sample rings** (`--taps` × `--tap-frames`) the server copies a bus into on request. `/bus_tap bus watch` is refcounted on the **network thread**, which picks a free ring and sends `Cmd::SetTap`; the engine flips an entry in its pre-allocated table and publishes the inverse — a **bus → ring directory** in the segment (ABI v4) — so every reader looks the bus up and no API above ever names a ring. At the end of every block the audio thread appends each recorded bus's block to its ring (one `memcpy` plus one Release store per ring), then the per-bus **levels**, then the clock store, so a reader that sees clock N sees block N of both. Readers (the GUI host's oscilloscope over shared memory, `/bus_tapStream` on the network thread) copy the newest window lock-free with a cursor double-check; `crates/clausters-server/tests/rt_safety.rs` guards the writes.
- **Bus levels**: one `f32` per audio bus in the same segment, the block's peak held with a 20 dB/s decay (`engine::level_release`). That decay is what makes a meter correct for a reader an order of magnitude slower than the engine — a display frame is a dozen blocks — and, being a decay rather than a max the reader clears, correct for *several* readers of one bus at once. A meter therefore needs no ring at all, which is what lets a mixer's worth of meters exist. Preallocated atomic write markers track which audio buses received writable access in a block, including parallel DSP workers. The next block clears only those buses; level publication scans samples only on buses written in the current block and still decays every bus's held level. Unused capacity therefore costs marker checks rather than full sample clears and peak scans.
- **Buffers**: `Arc<Buffer>` whose **shape is fixed and whose contents are not**. Frames, channels and sample rate are settled when the NRT thread builds it and `Cmd::SetBuffer` swaps it into the engine pool (the replaced `Arc` returns as `Garbage::FreedBuffer`); every sample is an `AtomicU32` holding `f32` bits, read with relaxed loads and written through `&self`, so a UGen can write while anything else reads. What that guarantees is per-element atomicity and **no ordering between elements** — a reader crossing a writer sees old samples and new, never half of one. The shape needs no synchronisation at all, being the part that cannot change. The `/buffer_*` commands still build a **replacement** rather than writing in place (`/buffer_zero`, `/buffer_read` into an existing buffer, `/buffer_gen`): that is a property of those commands, not of the buffer, and `crates/clausters-server/PLAN.md` records the in-place write it now makes possible. The network thread keeps a mirror for `/buffer_query`/`/buffer_write` and for validation.

### Done actions (self-freeing nodes)

A UGen can ask for its node to be freed, paused or resumed once it finishes: the `UGen` trait has a `done(&self) -> DoneAction` hook, checked right after `process`. `EnvGen` is the first user — it returns its `doneAction` when its last segment ends, one of scsynth's full **0–15** set (`DoneAction::from_i32` maps the float; see the table in `schemas.md`). The synth aggregates its UGens' actions (`UGenSynth::done_action` takes the strongest). The tree walk handles them by kind: **`None`** does nothing; **`PauseSelf`** is applied inline — the node's `paused` flag is set and it is skipped (silent, state kept) from the next block on. A paused node (synth **or** group — a paused group skips its whole subtree) is resumed by clearing that flag: the **`/node_run`** command (`Cmd::RunNode` → `NodeTree::set_paused`), which makes `PauseSelf` non-terminal, and the `freeSelfResumeNext` action. **Every other action** — `FreeSelf`, `FreeGroup`, and the relative ones — is recorded (id plus action code) into a **lock-free finished-node queue** (`NodeTree`'s `done_nodes`/`done_actions`/`done_count`, index reservation by `fetch_add` so the parallel workers can push concurrently), drained **once per block, after the whole tree has run** (`Engine::process_block` → `NodeTree::apply_done_action`). Freeing after the full walk (not mid-traversal) keeps the tree stable while it is being read, and makes a re-queue from a mid-block schedule split — or two synths both freeing the same group — harmless (freeing an already-gone id is a no-op). The queue's atomics only need to be race-free for the concurrent reservation; visibility to the drain is provided by the worker pool's join. A slice's `ProcessCtx` carries `ServerFacts` beside the signal context — the node the UGen runs in (set by the tree as it walks), the hardware channels and the synth count — for the information UGens; and the audio buses keep each written bus's last block, which `InFeedback` reads of a bus not yet written this block (`Buses::audio_feedback`). The same queue carries what a UGen asks of **another** node by its id — `Free` frees it, `Pause` runs or pauses it — through the `UGen::requests_nodes`/`node_request` hooks (`NodeRequest`), recorded under codes no done action takes and applied in the same drain (`NodeTree::apply_queued`).

Two further sources feed the same hook (U4). `FreeSelf`/`PauseSelf` watch a **signal** and report their action for the block just processed, without latching — a latched `PauseSelf` would re-pause the instant `/node_run 1` resumed the node, which is why the action is recomputed per block rather than remembered. `Done`/`FreeSelfWhenDone` watch another UGen's **done flag**, a second and deliberately separate hook: `UGen::is_done` says only that a UGen ran out, and is raised even by an envelope whose `doneAction` is 0 — reading the *action* instead would make `Done` blind exactly where it is most used. The flag is not on any wire (a finished envelope sits at its final level, which is just a number), so these two run in `ExecMode::DoneQuery`: the synth resolves input 0's **wire index**, reads that UGen's flag and hands it over through `set_done_flag` before `process`. Topological order guarantees the source ran first, so the flag is the one it raised this very slice; the compiler requires input 0 to be a wire to a kind whose descriptor sets `has_done_flag`, which turns "reads zero for the node's whole life" into an error naming the kind. This is the same shape as a demand driver reaching its streams — a UGen that needs another UGen's *identity* rather than its value.

The **relative actions** (`freeSelfAndPrev`/`Next`, `freeSelfToHead`/`Tail`, `freeSelfPause`/`Resume` a neighbour, `freeSelfAndFreeAllIn`/`DeepFree` a neighbour group, `freeAllInGroup`) act on the finishing node's siblings. `apply_done_action` resolves the previous/next sibling (and, for the head/tail runs, iterates them) from the parent group's ordered child list — **before** freeing self, since freeing shifts positions — then reuses the ordinary `free`/`free_all`/`deep_free`/`set_paused` paths. All of that runs in the drain on the audio thread, so it stays allocation-free: sibling resolution is index arithmetic and the frees reuse the tree's pre-allocated `free_stack`/`dfs_stack`. Everything leaves on the garbage FIFO exactly like an `/node_free`, never dropped on the audio thread.

### Side-effect replies (`SendReply`/`SendTrig`/`Poll`)

A UGen can emit an **OSC reply or a console post** from the audio thread — `SendTrig` (`/node_trigger`), `SendReply` (a custom address) and `Poll` (a console line, plus `/node_trigger`). These carry a payload out (a node id, a reply id, a value list, a name), so unlike the POD node events they need a message type: `dsp::ReplyMsg`, a fully **inline, `Copy`** struct (a fixed name buffer + a fixed value array, no heap) so buffering and shipping one never allocates. Two hops keep it RT-safe and off the parallel-scheduler hot path: (1) during `process` each reply UGen detects triggers (a crossing from `≤ 0` to `> 0`) and buffers up to 8 messages in a fixed inline array of its own; (2) the tree marks any synth that ran a reply UGen into a **lock-free slot queue** (`NodeTree`'s `reply_slots`/`reply_count`, the same `fetch_add` index-reservation as the done-action queue, so the M13 workers can push while holding their slot), and `Engine::process_block` drains it **once after the whole block** — `NodeTree::drain_replies` walks the marked synths, stamps each message with the node id, and pushes it into the **reply FIFO** (`ReplyMsg`, SPSC, drained on the network thread). This mirrors the done-action discipline exactly: buffer on the audio thread, publish through the worker join, drain after the walk (a synth re-marked by a mid-block schedule split is harmless — the first drain empties its buffer, later ones find nothing). On the network thread `collect_garbage` turns each `ReplyMsg` into OSC: `Trig` → `/node_trigger nodeID id value` to every `/server_notify` client, `Reply` → the custom address with `nodeID replyID value…`, `Poll` → a `tracing` console line (and a `/node_trigger` when its trigid is set). The console post lands on the network thread, never the audio thread — the same reason the audio thread never calls a `tracing` macro. A def with only these UGens and no `Out` is valid (the compiler requires ≥1 UGen, never an `Out`); `UGenSynth` precomputes a `has_reply_ugens` flag so a synth without them is never marked or drained.

### Control/bus mapping (`/node_map`, `/node_mapAudio`)

`/node_set` writes a control once; `/node_map`/`/node_mapAudio` make a control **follow a bus**, re-read at the start of every block. Each synth carries a `ControlMap` table parallel to its controls (`node::ControlMap`, pre-allocated at build — `map_control` only flips an entry, never grows it). At the top of `process`, before any UGen runs, the synth pulls each live mapping into its control/zone: a control bus value (`/node_map`), or one frame of an audio bus sampled at control rate (`/node_mapAudio` — controls are one value per block, and Faust zones are scalar, so there is no audio-rate control). Writing straight to the control storage, never through `set_control`, keeps the mapping intact; a `/node_set` *does* go through `set_control`, which clears the mapping first, so an explicit set always wins (scsynth semantics). `Cmd::MapControl` carries it to the engine and is schedulable in bundles like `/node_set`.

This feeds the bus analysis: the network-side mirror records each node's live maps, and `fold_maps_into_usage` adds an audio map's bus to the node's `reads` and marks the node a dynamic barrier when a mapped control is used as a bus index — so auto/parallel groups stay correct under mappings.

### Typed controls (`tr`/`ir`/lag)

A control carries a **type** (`SynthDef::control_types`, from the def's `"rate"`) that shapes how the engine treats it. Two are handled inside `UGenSynth`, RT-safe:

- **Trigger (`tr`).** After the UGen loop, `process` resets every trigger control to `0`. A `/node_set` therefore holds for exactly the one block it landed in, so a UGen watching for a rising edge (an `EnvGen` gate) fires once. No extra state — the reset is unconditional and cheap.
- **Scalar (`ir`).** `set_control` ignores a write to a scalar control once `initialized` is set (the same S1 flag). The initial `/synth_new` values are applied on the network thread before the first block, so they take; a later `/node_set` is dropped, matching scsynth. In the compiler an `ir` control counts as `Rate::Ir`, so it may feed an `ir` UGen input.

**Lag is not a control type — it is an inserted UGen.** A control with a `"lag"` compiles to a real `Lag` (or `LagUD` with `lag_down`) prepended to the graph, reading the raw control; every reference to that control is rewritten to the smoother's wire (`synthdef::compile`, the `lagged` pass, which shifts the original UGens down by the number of inserted smoothers and remaps their wire indices). This keeps **one** lag implementation shared with the client-facing `Lag` UGen — no bespoke control-smoothing path. The inserted smoothers run at audio rate, so a stepped control glides per sample toward its block-constant target.

### Node moves and the auto-order guard

`/node_before`/`/node_after`/`/group_head`/`/group_tail`/`/node_order` all lower to `Cmd::MoveNode { id, target, place }`, and `Place` (`node::Place`) is the four-way position: `Before`/`After` place next to a sibling (`target` is that sibling), `Head`/`Tail` place first/last in a group (`target` **is** that group). Both `NodeTree::move_node` (audio thread) and its `TreeMirror` twin resolve the destination group from `place` — the target's parent for sibling moves, the target itself for head/tail — then do the same reject checks (root, cycle, full group). `/node_order addAction target id...` places its first node relative to `target` and chains each following node `After` the previous one, so the listed order is preserved. The network thread rejects any manual move whose destination is an **auto-sorted group** (`TreeMirror::is_auto_group`) with `/fail`, since there the order is recomputed from the bus DAG — `/node_order` is therefore only meaningful in manual groups, where it is a batch of the pairwise moves.

### Range and query commands (`/node_setRange`, `/bus_getRange`, `/synth_get`, …)

The `-n`/range commands add no new engine `Cmd`s: `/node_setRange`/`/node_fill` expand to `SetControl` per index, `/node_mapRange`/`/node_mapAudioRange` to `MapControl` per index (buses advancing with the control), `/bus_setRange`/`/bus_fill` to atomic writes (or `SetControlBus` in a bundle) per bus — all reusing the group-propagation and re-sort machinery of their scalar forms. The **query** commands are pure network-thread reads of the mirrors: `/synth_get`/`/synth_getRange` read the node mirror's control values (a control the mirror records as mapped to a control bus is read from that bus's atomic instead) and reply `/node_set`; `/bus_getRange` reads the control-bus atomics and replies `/bus_getRange.reply`; `/node_trace` logs a node's mirror state. `/synth_forgetId` and `/buffer_close` are compatibility acknowledgements (Clausters does not reuse node IDs, and has no open streaming soundfiles yet).

### Group `/node_set`/`/node_map` and GraphDef

Both live entirely on the network thread, in `CmdTranslator`, and lower into the same `Cmd`s as a hand-written `/synth_new`/`/node_set`/`/node_map` would — the audio thread learns nothing new.

- **Group propagation.** `/node_set`/`/node_map`/`/node_mapAudio` addressed to a group walk the `TreeMirror` subtree (`control_targets` → `collect_subtree_synths`, recursing through subgroups, stopping at synths) and emit one `SetControl`/`MapControl` per descendant that has a control of that name (resolved through `node_defs`). Engine `SetControl`/`MapControl` on an unknown id are no-ops, so the fan-out is safe even against a node freed concurrently.

- **GraphDef.** `osc::graphdef` holds the `GraphDefSpec`/`GraphInstance`/`GraphVoice` types; the reserved private-bus ranges (the upper half of each space, `registry::graph_audio_reserved`) are `clausters_core::wire::registry::Registry` occupancy maps (see "Finite-resource registries" below). `/def_send graph` parses, validates structurally and stores the spec (persisted by `defstore` as `defs/graphdefs/<name>.json`, reloaded after the synth/faust defs). `/graph_new` instantiates the **shared** members: a **fallible phase** first (pre-build the member synths via `make_synth`, allocate the private buses, then the node ids — each step handing everything back on a shortfall) so the **infallible phase** — `AddGroup` (auto-sorted, so the sort orders members by their bus wiring), member `AddSynth`s with their bus-selecting controls set to the allocated buses, `/node_map` wiring, then the resolved surface — never leaves a partial instance. The shared steps factor into `alloc_graph_buses`/`build_members`/`resolve_ports`, reused by `/graph_newVoice`, which spawns the **per-voice** members as a sub-group at the head of the instance (the sort then orders it before the shared mixer via the sub-group's aggregate `usage_of`). A resolved surface (`port → [(node_id, control_index, mul, add)]`) lives per instance and per voice; `/node_set` on an instance or a voice id is intercepted (`graph_set`) and routed through that surface, never the member ids. `/graph_moveSlot` moves a slot sub-group into another instance and re-wires it there (`rewire`: its members' bus controls and maps, and the buses handed to its nested graphs and their slots, resolved again against the new instance's `bus_index`), which is why a `GraphVoice` keeps its member nodes. `/node_free` of a voice forgets it (`free_graph_node`); of an instance reclaims its private buses and drops its voices. A GraphDef bound to MIDI (`/midi_bind`) spawns the shared instance at bind time and each note becomes a `/graph_newVoice`. All of it also runs in NRT scores (the renderer shares `translate`).

### Preallocated capacities and what happens when they fill

Audited: `crates/clausters-server/tests/offline/capacity.rs` overflows each structure on purpose and pins the behavior below.

| Structure | Capacity (default) | Boot flag | When full |
|---|---|---|---|
| Command FIFO | 1024, scaled to `max_nodes` at boot | (follows `--max-nodes`) | reply `/fail … command FIFO full` (render mode: abort with the event time) |
| Garbage FIFO | 1024, scaled to `2 × max_nodes` at boot | (follows `--max-nodes`) | spills into a 64-slot holding list retried next block; if that also fills, the memory is **leaked** (`mem::forget`) — leaking is the only RT-safe option left |
| Event FIFO (`/node_start`/`/node_end`) | 2048, scaled to `2 × max_nodes` at boot | (follows `--max-nodes`) | events are POD and best-effort: dropped silently — the scaling keeps a full-tree mass-free deliverable, since the id registries recycle off `/node_end` |
| Reply FIFO (`SendReply`/`SendTrig`/`Poll`) | 2048 | — | POD reply messages, best-effort: dropped silently (plus a per-block per-UGen buffer of 8) |
| Schedule queue (timed bundles) | 1024 | — | the bundle is rejected and returned whole as a non-empty `Garbage::SpentBundle` (render mode: abort) |
| Node slab | 8192 (`node::MAX_NODES`) | `--max-nodes` | command rejected → `Garbage::Rejected*` |
| Node-id ranges (client / auto / MIDI) | 4× / 2× / 2× `max_nodes` (`registry::NodeIdPartition`) | `--max-nodes` | allocation refused with an explicit error; ids recycle on node end — see "Finite-resource registries" below |
| Children per non-root group | 512 (`node::MAX_GROUP_CHILDREN`) | `--max-graph-children` | command rejected → `Garbage::Rejected*` |
| Buffer pool | 4096 (`buffer::NUM_BUFFERS`) | `--max-buffers` | `/buffer_*` validates the index up front and replies `/fail` |
| Inputs per UGen | 256 (`dsp::MAX_UGEN_INPUTS`, hard ceiling) | `--max-ugen-inputs` | `/def_send synth` rejects the def with `/fail` |
| Audio buses | 4096 (`dsp::NUM_AUDIO_BUSES`) | `--audio-buses` | bus-index inputs are clamped per block |
| Control buses | 16384 | `--control-buses` | out-of-range reads return 0.0, writes are ignored |
| Event buses | 64 buses sharing 1024 events a block (`dsp::events::EventBuses`) | `--event-buses` | events past the block's list are dropped and counted; a bus note-on past 256 held notes is dropped |
| `Voices` node | 1–256 voices, built with the node (`osc::translate::voices::MAX_VOICES`) | — | every voice busy: the oldest released voice is stolen, else the oldest held |
| IPC rings | 64 KiB each | `--shm` | backpressure: `push` fails, the producer retries; nothing is dropped (an answer a full *reply* ring has no room for waits in the server) |

The **boot-flag** column marks what is configurable at server start (S7): the four pool sizes plus the buses and the hardware I/O channels (`--outputs`/`--inputs`). Every one sizes a slab or `Vec` built **once at startup** — fixed at runtime, never at compile time — fed by the same config-file → flag precedence as the other options (`[server]` keys `max_nodes`, `max_buffers`, `max_graph_children`, `max_ugen_inputs`, `outputs`, `inputs`). One carries a compile-time hard ceiling the flag clamps to, because it sizes a fixed-width structure the audio thread relies on: UGen inputs at 256 (the per-UGen input list is a stack array in `synthdef::instance`, only that wide for a UGen with more than 32). The bus counts had one too — audio buses at 128, because a node's usage mask was a `u128` — and it is gone: a node's exact usage is a bit vector built on the network thread (`dsp::BusUsage`) and what the engine packs parallel stages from is a conservative summary of it, the audio buses folded into 4096 lanes and the control buses into 512 of their own (`dsp::StageMask`, which holds the few words of lanes a node touches, and `dsp::Stage`, which gathers them), where two buses landing in one lane cost parallelism and never correctness. Both counts must be powers of two, and what a bus costs is memory plus the per-block clear (`crates/clausters-server/tests/bus_scale.rs` measures it). A client discovers the live values with `/server_query` (see `schemas.md`). `crates/clausters-server/tests/offline/capacity.rs` overflows the configurable slabs at both the default and a small custom size.

### Finite-resource registries (node ids, buses, buffers)

Ids over the pools above are themselves a finite resource, and every allocator of them — server- or client-side — is a **registry**: an occupancy map over a bounded range, in `clausters_core::wire::registry` (one implementation, shared through the core FFI). The invariants: every released id is allocatable again; no monotonically increasing counter anywhere; no operation loses track of an id (a bad release is refused and reported, exhaustion is an explicit error, never a wrap). The node-id space is partitioned by `NodeIdPartition::from_max_nodes` — client range, `/synth_new -1`/GraphDef auto range, MIDI voice range, all scaled from the node table's capacity — and the wire contract is in `schemas.md` ("Node ids are a finite, boot-partitioned resource").

Who holds which registry, and when ids come back:

- **`CmdTranslator.auto_ids`** (network thread) — the auto range. Released when the node's `End` event (or `Rejected*` garbage) drains in `OscServer::collect_garbage` / the NRT renderer's `collect`, both via `CmdTranslator::release_node_id`, which routes the id to the auto or MIDI registry by range.
- **`MidiBindings.ids`** (network thread) — the MIDI voice range, released through the same path as voices die.
- **GraphDef private buses** (`graph_audio_buses`/`graph_control_buses`) — reclaimed when the instance is freed; a refused release there is logged, because it means an instance lost track of a bus.
- **Clients** hold the client range plus their bus/buffer registries (the Python allocators wrap the same core `Registry` over ctypes) and recycle node ids from the `/node_end` notifications — which is why an engine rejection also broadcasts a `/fail` carrying the id: no `/node_end` will ever come for it. Several clients on one server split every client-side space between them by taking equal slices in a fixed order (an *id share*: client `i` of `n`, the last taking the remainder), which is disjoint by arithmetic and so needs no channel between them — see `schemas.md`.

NRT is the sanctioned exception: an offline score has no real-time bound on ids over its length and no live `/node_end` stream, so a score client's node-id registry is unbounded (`Registry::unbounded`); the server-side ranges recycle in NRT exactly as live (the renderer drains the same events). `crates/clausters-server/tests/offline/registry.rs` pins the recycling, the explicit exhaustion and the no-leak rollback of failed instantiations; the rationale for the model is in `docs/decisions.md`.

**No wire-buffer or RT-memory pool (vs scsynth).** scsynth builds the synth graph *on the audio thread*, so it cannot allocate there and instead pre-sizes global pools at boot: wire buffers (`-w`), real-time memory for UGen-internal buffers like delay lines (`-m`), plus max-nodes/-buffers/-buses (`-n`/`-b`/`-a`/`-c`). Clausters builds each synth on the **network thread** (off the audio thread) and ships the finished node over the command FIFO, so the per-graph memory is owned per synth and freed per synth through the garbage FIFO: the inter-UGen **wires** are a `Vec<Block>` sized to the UGen count in `synthdef::instance` (cache-line-aligned via `Block`'s `#[repr(C, align(64))]`), and any future buffer-owning UGen (a delay line, say) allocates its ring in `new()` the same way. There is therefore **no `-w` and no `-m`** to size — that memory scales with the synths actually running, is contiguous and aligned, never fragments a pool, and never touches the audio thread. Only the counts in the table above are fixed at boot; of those, the **buses** are the meaningful synthesis capacity (the rest are throughput/headroom limits).

### Def persistence (`server::defstore`, `faust::cache`)

Loaded defs optionally outlive the process: when a data directory is configured (default on, `--data-dir`/`--no-persist`/`$CLAUSTERS_DATA_DIR`, resolved by `clausters_core::formats::project::Data`: one folder, or a project's read over the user's and written alone, `platform::records::Layers`), `/def_send synth` and `/def_send faust` write the def to disk and the server reloads everything on startup. The wire format and layout are in [`schemas.md`](schemas.md#persisting-defs-across-restarts); the mechanics:

- **What is restored, and when** (`osc::server::restore`). A server reads every record as the store is attached. An engine an application holds also reads one by name when a play names it, told by the record's file, its length and its time, so a name with nothing new reads nothing.
- **Source of truth is the definition, never a compiled artifact.** A `FaustDef`'s factory is opaque LLVM JIT state and is *not* serialized. `defs/synthdefs/<name>.json` stores the `SynthDefSpec` verbatim; `defs/faustdefs/<name>.json` stores a `FaustRecord` (original source/JSON + libfaust version + payload SHA-256). Reloading recompiles from that — the same path a fresh `/def_send` takes.
- **The Faust bitcode (`<name>.<sha>.bc`) is a non-authoritative speed cache** (layer "A"). On reload `faust::cache::try_restore` re-creates the factory from bitcode — skipping Faust's front-end — only if the libfaust version matches and the file reads cleanly; any miss falls back to a full compile and rewrites the cache. So a libfaust upgrade invalidates every `.bc`, and a corrupt cache can never serve a wrong def. The `.bc` is named by the payload's SHA so a stale file (interrupted overwrite) is never paired with a fresher record.
- **Threading.** Writes happen on the network thread (`/def_send synth`) or the compiler thread (`/def_send faust`, which holds the factory); both are non-RT. Reloads are queued on the compiler thread with `client = None` (no reply) and drained by `collect_faust_results`, so the socket serves immediately and a large library loads incrementally. All disk writes are atomic (temp file + rename).
- **MIDI-standalone.** `midi.json` persists the MIDI bindings, zones included (rewritten on every `/midi_bind`/`/midi_bindZone`/`/midi_unbind`/`/midi_map`); `boot.json` is a user-authored preset of standalone GraphDefs. `attach_store` reloads in a fixed **boot order — defs → graphdefs → bindings → boot preset** — so a binding's instrument and a boot graph's name already resolve; restoring a GraphDef binding re-instantiates its shared instance (`CmdTranslator::restore_binding`). All of it runs at boot on the network thread, emitting the same pre-built commands as the live path, so the server comes up playable from a controller with no client.
- **In a page the same store runs where nothing waits for the storage.** The engine is in an AudioWorklet, so its data folders are read first by the NRT worker and held in memory (`platform::mirror`): the store reads and writes there at once, packets wait until it is loaded, and what changed goes back to the worker after each serving turn. A reply made while a write is out is held behind it, so a `/done` says the def is kept, as natively. A Faust def keeps its record and no bitcode.

## Clocks and scheduling

The engine publishes its **sample clock** — samples processed since start — as an `AtomicU64` (`EngineHandle::current_samples`). The conversion from an OSC NTP timetag to an absolute sample position happens on the **network thread**; the engine itself never looks at wall time. It goes through the **device epoch** (`server::device_epoch`): the audio callback stamps, once per callback, the frame it is about to hand the device with the system clock, and publishes the lower edge of `stamp − frame / rate` — the Unix instant sample 0 falls on — so a timetag `T` lands on sample `(T − epoch) × rate` whenever its packet was handled. The counter alone would not do: it moves once per callback, and pairing it with the wall clock *now* is off by how far into the callback the packet arrived, a different amount for every bundle, which is a device buffer of jitter on timing the timetags carry exactly. The same stamps measure **how fast the device runs** (`server::device_rate`, the `actual_sr` of `/server_status.reply`): a delay-locked loop predicts the next one and takes the card's rate from what it misses by. It is a reading and converts nothing; a page's engines take it from the wall clock beside each block. A host that drives the engine itself (headless, NRT, wasm) publishes no epoch; its time *is* the counter, so it keeps delta × rate from the published count. For the same reason `backend::start` does not return until the device has called back twice: the socket is bound after it, so a server that answers is one whose stream is sounding and whose epoch has settled, and the first bundle of a client that booted it lands on the same line as every later one. A timed bundle becomes `Cmd::Schedule { time, cmds }` in a pre-allocated, stably-sorted queue; when its sample falls inside a block, the block is genuinely **split** at that frame — `ProcessCtx` carries `offset` + `frames`, and every UGen/synth processes the sub-range — unlike scsynth, which quantizes to block boundaries and needs `OffsetOut`. The spent `Vec` shell of an executed bundle returns through the garbage FIFO (`Garbage::SpentBundle`) to be freed on the network side.

The NTP conversion is one of **two front-ends** to the same queue: `/sched_at` carries an absolute sample target directly — no wall clock involved — and `/clock_query` exposes the counter so clients can model the sample clock as their master timebase (see `docs/sample-clock.md`). In offline rendering, score timetags are seconds from render start, and the renderer pushes the same `Cmd::Schedule` commands — that single shared code path is the sample-identity guarantee, and it is why scheduling fixes must never fork between the two modes.

**`/sched_clear`** (`Cmd::ClearSched`) flushes the whole queue: the engine `drain`s the schedule `Vec` (keeping its capacity — no dealloc on the audio thread) and ships each bundle's `Vec<Cmd>`, with its boxed synths, back as `Garbage::SpentBundle` to be freed on the network side. So even the panic button stays RT-safe.

### The transport: two clocks and two queues

A transport that *stops time* (`/transport_group`) puts a second counter beside `Engine::now`. `now` is the **device** clock — monotonic, one block per callback, feeding `sample_clock`, the taps, the streams and the meters, so a stopped transport leaves the GUI, the monitoring and the live input alive. `transport_now` is the **transport** clock, and it is derived, not independent: `transport_now = now - frozen_total`. It advances 1:1 with the device clock or not at all, so it cannot drift and costs a branch and a store. This is `continuousTimeSamples` / `projectTimeSamples` of VST3, with the same rule — every consumer declares which one it reads. `server::clock_axis` makes that declaration a *type*: `DeviceSample` and `TransportSample` do not add to or compare with each other, and the only bridge takes `frozen_total` explicitly, because two `u64`s that mean different things get swapped eventually and a swapped axis does not fail — it plays audio in the wrong place.

**Frozen time is credited at the sample the transport flips**, inside the block-cut loop, not a whole block at a time at the block boundary. A stop and a resume both land mid-block, so flat-block accounting loses `(stop offset - resume offset)` samples per cycle and the error accumulates without bound. Crediting at the flip also keeps `frozen_total` correct *during* a block, which is what the transport queue's projection reads.

**A clock is not a position, and the third quantity is the one an editor wants.** Both counters above are monotonic — that is what makes them clocks, and what the transport queue needs, since "due" only means anything on an axis that cannot jump. Neither of them says where the transport *is*: `/transport_locate` must be able to move that, and moving a clock is not a thing. So `TransportPosition` sits beside the two in `server::clock_axis`, a type again for the same reason they are, and it is **anchored rather than accumulated** — `PositionAnchor` holds the position a locate put it at and the transport sample that locate landed on, so a read is one add, a seek is one store, and the per-sample path costs nothing. A loop is the same store: the engine cuts its block at the wrap exactly as it cuts at a scheduled bundle, which keeps the position linear inside every slice, so the `TransportPos` UGen a buffer reader follows just ramps and never has to know a loop exists. A wrap landing on the block boundary belongs to *that* block, because the position published at a block's end is what the next block's first sample plays.

**An application keeps a transport open while an input is heard through what it governs** (`Cmd::TransportOpen`, `Op::TransportOpen`). Open, a stop freezes no group: `TransportCtx::fade` stays at one, so what leaves the mix is heard, and the stop's ramp is `TransportCtx::dim`, which the readers of the transport (`TransportDiskIn`, `TransportBufRd`) apply to what they read. Opened or shut with the transport stopped, it ramps as a stop does, and the group starts on its own memory (`Engine::freeze_shut`).

**There are several transports, and all of the above is per transport.** `Engine::transports` is a table sized at boot (`--transports`, `Limits::transports`) and never grown: each `TransportState` holds its own rolling state, `frozen_total`, position anchor, loop, end mark, governed group and queue, and each has its own clock — the device clock minus what *it* has spent stopped — so a stop on one moves nothing about another. Every transport command carries the index. The block-cut loop takes the union of all of them: the earliest entry of any rolling transport's queue, the earliest loop wrap or end mark of any of them, and the device queue, each resolved to device samples; ties between transports go to the lower id. **Which transport a node reads** is the tree's: binding a group tags its slot with the transport (`NodeTree::set_governing`), the engine writes each transport's `TransportCtx` for the slice into a table on the tree (`set_transport_view`), and the walk swaps `ProcessCtx::transport` for the tagged row on entering a tagged group, so a node reads the transport of the nearest bound group above it and everything else reads transport 0's. A group can also be bound to **follow** a transport (`NodeTree::set_following`): it reads it and is neither frozen by it nor routed to its queue, since the routing walk skips a tag that does not govern. A scheduled bundle is routed the same way (`NodeTree::governing`), so it waits on the queue of the transport governing its first governed target. **A stop can be a phase rather than a sample** (`/transport_fade`): with a ramp set, `TransportState::stop` leaves the transport rolling and records a `Stopping` edge a ramp's length ahead, the declick level (`TransportState::fade`, a straight `Ramp` over device samples published per slice as `TransportCtx::fade`/`fade_step`, read by `TransportFade`) falls to zero across it, and the freeze is that edge of the block-cut loop — so everything the freeze does happens there, on a sample, as it does for the end mark. The end mark's own edge becomes the ramp's length before it (`Edge::EndRamp`), which starts a stopping phase that ends on the mark.

Each transport keeps a queue of its own beside the device one, whose entries live on its axis; the block is cut by whichever queue falls due first, compared in device samples, and a stopped transport can never reach its own queue — **the pause freezes the queue by never letting it fall due, without rewriting anything in it**. Ties go to the device queue: a fixed preference, since cross-queue enqueue order is not recoverable at fire time (a transport entry's device time is not fixed when it is enqueued), and device-first makes an empty transport queue indistinguishable from a single queue over the device axis.

**Event lanes are a third queue per transport, keyed by position** (`crates/clausters-server/src/osc/server/lanes.rs`, `TransportState::lanes`). A lane holds notes and messages as data on the network thread, which each turn builds what falls within `lanes::LOOKAHEAD_SECS` ahead of the position — in playback order, through a loop's wrap, never past an end mark — with the ordinary translator and ships it as `Cmd::LaneEntry`. The engine keeps the entries sorted by position and the block-cut loop takes the first one at or after where a rolling transport stands as one more due point (`Due::Lane`), projected through the position anchor as a wrap is; it yields to an edge or a bundle on the same sample. Firing runs the start and moves a note's release onto the transport's clock queue a note's length later, tagged with its lane (`ScheduledBundleT::lane`), so a locate or a pass going back to its mark can take the lanes' releases off and run them at once (`take_releases`, into the pre-allocated `Engine::released`), and a client's `/sched_clear` leaves them standing. The network side clears and refeeds a lane on a locate, a loop set or cleared, a pass that ended, and new data, whole or an amendment of some notes (`ClearLane`); every entry that leaves the engine comes back as `Garbage::LaneSpent`, and one that never ran has its nodes forgotten and its auto ids returned (`forget_unrun`, which does the same for a cleared timed bundle).

**A note that curves shape plays in a graph.** A sequence's curves act on a channel (its automation) or on one note (the note's own), and the client makes the two scopes two GraphDefs, one inside the other (`clausters_core::events::event_graph`, planned by `clausters_editing::note_curves`): an instance per channel, whose shared members read the channel's curves onto private control buses, and a slot of it per note, a nested graph holding the note's def beside the readers of its own curves and, when either scope bends it, a node that makes its pitch. The lane's note names that slot (`{"graph": id, "slot": name}`) rather than a def, and firing it is a `/graph_addSlot`. The voice is marked `ends`, so when its envelope frees it the network thread frees the slot around it (`CmdTranslator::member_ended`, on `/node_end`) and its readers go with it. The readers are `ev.curve` rather than the multitrack's: a note's graph is in the group that follows the transport, where a stop freezes nothing, so the reader itself holds its value while the transport is stopped (`TransportFade` gating it) — else the locate after a stop would move every curve a releasing note reads. Nothing new runs on the audio thread: a graph is groups, synths and maps, as always.

**The sustain pedal is a length, held by whoever ends the note.** A `Voices` node keeps the gates of the notes let go under controller 64, as a hosted plugin's node does, by the source and channel of its writer; a lane's note that is a synth or a slot is given the pedal's length when the lane's data is written, and a lane's note on a node is left as written, with the controller sent to the node beside it (`clausters_editing::pedal`). A voice of a GraphDef bound to MIDI is the translator's to end, so it holds it (`MidiBindings::pedals`), and a lane's MIDI keeps both lengths of a note for whichever the binding asks (`Reading`; `docs/decisions/time.md`, "The sustain pedal is held by whoever ends the note").

**A multitrack's notes sound into their tracks.** A box over a sequence is a clip of its track, as a box of samples is: `clausters_core::graphs::mixer::voices_graph` is the clip's strip over a bus where `clip_graph` is one over readers, and a track declares a slot of it (`VOICE_SLOT`). The bus is the client's — `clausters_document::multitrack::nodes::plan_voiced` plans the clip for each region its caller names, `clausters_editing::instance` allocates the bus (`Op::AudioBus`) and hands it to the slot's `in0`/`in1` ports — and the notes are told it as their `out`, the control an event's `out` key already sets, by `MultitrackPlayback::notes`, which is also what says which boxes play notes: the document names a source and not what is behind it, so the clip is planned from the placed notes, against the multitrack the last `sync` was of. The voices are made in a group **before** the tracks (`instance::VOICES`), inside the transport's so they read it and outside the tracks' so a stop releases rather than freezes them: a voice has to have written its bus by the block its clip reads it. Nothing in the server is new for it but two things the built-in `default` needed to be a voice of this: an `out` control, and a bus analysis that reads `out + 1` as the static index it is (`osc::graph::static_value`) rather than as a barrier. A MIDI message and a command on a lane are not routed: they go where they name.

**A region's edges are its own, and the reader plays them.** A region's `fade_in`/`fade_out` is a property of its edge and never its gain envelope; one that states none takes the multitrack's default (`Multitrack.defaults.fade`, 15 ms unless the file says otherwise, `null` for none in the session), and a butt edge is a fade of length 0. Each fade is an envelope segment with a shape (`Fade::shape`, an `envshape` number, `wel` — equal power — by default), so a region's two fades are a trapezoid over the box. `Region::edges` is the one reading of that rule: the node plan hands its result to each reader (`mixer::FADE_IN`/`FADE_OUT` and their shapes, read through `EnvShape` — an `EnvGen` segment evaluated at the box's position off `TransportPos`, so a locate jumps it and a stop holds it), the picture draws it (the box's `fade:` layer, edited as a trapezoid, and a veil traced through the same `shape_value`), two regions that overlap crossfade through their own fades, which the hand's edit that made the overlap wrote (`picture::read` asks `TakeLane::crossfaded`, which writes only an edge on the default or one the crossfade wrote before — marked `Fade::crossfade`, so it follows the overlap and goes with it — and keeps a fade a hand or a script states; only while `Multitrack.defaults.crossfade` is on — the document's state, set by an undoable `SetDefaults` from a client's `Multitrack.crossfade` or from the multitrack editor's `crossfade` verb, which its Edit menu calls — and turning it off changes no region, since what sounds is the fades as they are), and a join carries the fades its boxes have at a seam into the parts that meet there, in the shape each edge was drawn with (the application's reader plays a part's fade as an envelope segment), and invents none. A cut where nothing moved leaves butt edges — `SplitRegion`, and a cut a window reports as a shortened box and a new one reading on from it — so cutting a recording does not change how it sounds; a cut inside a fade is the exception, whose half keeps it shortened and whose two new edges take the default (`multitrack::edit::cut_fades`, the one rule of every cut). A box of notes fades as a box of samples does: its voice bus enters its clip through the same envelope (`mixer::input_def`, handed the box's `at`, `span` and fades by the plan's `PlannedClip::edges`), and its `fade:` layer is drawn and edited the same way. The default fade is set from both clients as `Multitrack.default_fade`/`defaultFade`, the same `SetDefaults` edit.

**A track is as wide as the document says, whatever the master's width.** `Track.channels` picks the graph a track is (`mixer::track_name`, one per width, as a track has a clip slot per source width), and the plan names it (`PlannedTrack::graph`). The track's mix bus, its fader and its meter are that wide, and nothing of it says where it goes, so a track whose width changes is made again, with its clips, and a track beside it is not.

**A connection is a node of what it goes into, never of the track.** A track writes buses the instance gives it (`mixer::Tap`: before its effects, before its fader, after it), and what carries it anywhere reads one of them: into the master, a node of the master's graph (`mixer::RETURN_SLOT`, filled with `mixer::way_out`); into a bus of the session, an output or a send alike, a node of that bus's own group (`instance::sum_handle`). The change of width is the connection's — the pan law for one channel into more (`mixer::way_out_pans`), the sum for two into one. Two things follow, and each was a fault of the shape before it (`docs/decisions/apps.md`, "A connection is a node of its destination"). **No two tracks write one bus**, so the tracks' group (`instance::TRACKS`), which the server sorts and runs in parallel, runs them side by side however many share a reverb or a group, each bus being summed in one place of its order (`docs/parallel.md`). And **what changes at a destination is made again there**: another width of the master frees and makes the master's graph and the connections in it, and no track, clip or reader. A loop of sends is heard a block late at the track that reads the loop's bus, through the `InFeedback` copy of its input slot.

**Every group an application makes has a name** (`/group_name`), so the tree of a server is read as paths: `multitrack:1000/tracks/Lead:12/fx:3`. An endpoint names a group by its handle (`apply::Handles::called`), with its id after it where it stands at the top of the tree, since another window's playback has one of the same name there; `Op::Name` says it where the document has a better word, a track's being its name and its id.

**A played event's curves build nothing.** That graph is the lane's, which reads every event of its sequence beforehand. An event a client plays — from a pattern, a routine, a timeline — knows which of its controls have a curve only when it is played, so its note is the plain synth it always was and the client **sets** the controls: `clausters_editing::event_curves::window` gives the `/node_set`s of each instant of a stretch of time (a note's own curve over its channel's, a bend adding the two, a channel's curve glided as the lane's reader glides it), and one emitter per server (`clausters.seq.curves`, `seq/curves.ts`) wakes on the clock the notes play on and sends the next stretch, one bundle per instant. It stays two wakes ahead and no further, because the engine keeps a bounded queue of timed bundles and drops what does not fit; and a curve reaches a note from its start to its off, the last instant a client knows the node is there. `docs/decisions.md`, "A played event's curves are values the client sends".

Routing happens in `drain_commands`, engine-side, because the engine is the only one that sees the tree and membership is dynamic. It is a walk up `parent` to the nearest governed group (`NodeTree::governing`), allocation-free and bounded. A bundle is atomic, so one governed message takes the whole bundle with it; a **move** counts by *either* end, since splicing a node into a frozen subtree is the same structural edit as creating one there. The stamp itself arrives on the device axis (the network thread built it against the device clock) and is converted at drain, where the frozen total is known.

Two things fall out for free and are worth knowing. A **UGen's internal time** — `Sweep`, `Timer`, `Phasor`, `EnvGen`, the delay lines — advances per *processed* sample, so a frozen node's time freezes with it, with no code at all; that is the underlying reason the whole freeze is coherent. And the **seam** is already right: a frozen subtree's audio bus goes silent (audio buses are cleared every block and nobody refills one) while its control bus **holds** its last value (control buses are not cleared) — a signal against a value, and a control bus falling to zero would make every parameter mapped to it jump on each pause.

## Event buses and the `Voices` node

Notes travel the way audio does. An **event bus** is a numbered list of
`dsp::event_bus::BusEvent`s for the current block -- a note-on,
note-off, choke, expression, controller, bend, pressure, program or control,
each with its source, sample offset, channel, key and note id -- held in one
preallocated list every bus shares (`dsp::events::EventBuses`, inside
`dsp::Buses`). The engine clears it at the start of each block, before it
drains the command FIFO, so everything written for a block is written before
any node reads it.

**Writers are never nodes.** The MIDI input (`/midi_bind` is routing: a
channel or an MPE zone writes a bus, `osc::translate::midi`), an event lane
(`osc::server::lanes`, from its own `lane_source`) and a client
(`/bus_event`) all reach the audio thread as `Cmd::BusEvent`; `/node_event`
(`Cmd::NodeEvent`) gives events to one node without a bus. The source
travels with every event, so a transport stop, a lane replacement or a free
releases only the notes its source started.

**Readers are nodes with a `notes` control**, which names the bus as `in`
names an audio bus. A `SynthNode` that `reads_notes` takes its bus in
`note_event`, and is on the tree's `note_nodes` list so a stop can call its
`release_notes`/`release_transport_notes`. A plugin node converts each event
to its note port's dialect (`PluginSynth::read_bus_event`); a **`Voices`
node** (`node::voices`) holds N instances of one SynthDef or FaustDef, all
built on the network thread with the node, and gives them to notes on the
audio thread: a note takes a free voice, `reset`s it on its own memory (every
UGen implements `UGen::reset`, a Faust instance is cleared) and sets what its
voice map says (`VoiceMap`, the old MIDI binding's control table, now the
node's); a voice whose def frees itself returns to the pool. A note never
makes a node, so no node is created or freed on the event path.

The client's `Event` reaches the same readers: an `instrument` that is a node
is rendered by the core (`clausters_core::events::event::render::node_note`) as the
`/node_event` messages of one note, and a lane note whose destination is
`{"node": id}` writes the same events from the lane's source. A voice's legato
(`pvoice`) is one held voice on both paths: a joined note-on carries the note
id it `joins`, and a lane note carries the index of the note it joins.

## Feedback (`LocalIn`/`LocalOut`)

A SynthDef graph is a **DAG by construction**: the compiler rejects any input that references a UGen at index `>= i` (`crates/clausters-server/src/synthdef/mod.rs`), and UGens exchange whole blocks through wires processed in topological order. So a feedback loop cannot be wired directly — and intra-block, multi-UGen feedback is impossible in any block-processing engine, because the wire between two UGens only carries a *finished* block.

`LocalIn`/`LocalOut` give the SuperCollider answer: a synth-private feedback bus with **one control block (64 samples) of delay**. `LocalOut` writes a signal into `UGenSynth::locals[channel]` — a `Vec<Block>` that, unlike the per-UGen `wires`, **persists across `process_block` calls**. `LocalIn` reads that buffer. Because the compiler requires `LocalIn` to precede `LocalOut` for a channel, within a block `LocalIn` reads the buffer *before* `LocalOut` overwrites it — so it sees the previous block's value. That read-before-write order is the entire delay mechanism; no double buffering. It holds under mid-block schedule splits too: each slice reads then writes its own `[offset..offset+frames]` sub-range.

These two are the one place a UGen needs **synth-private** state that `ProcessCtx` (global, shared by the parallel scheduler) cannot carry, so `UGenSynth::process` handles them inline (matching on `def.ugens[i].kind`) instead of through the `UGen` trait; `crates/clausters-server/src/dsp/local.rs` holds only placeholder structs. They touch no global bus, so `osc::graph::ugen_usage` gives them an empty `BusUsage` and feedback synths still parallelize safely (private state, nothing shared). The channel index must be a constant (so the buffer is sized at compile time, `SynthDef::num_locals`).

The delay is **block-rate**, not sample-accurate: a one-channel loop is a comb resonating at `sampleRate / 64`. For a sample-accurate recursive filter (one-pole, biquad) or sub-block feedback, the loop must be fused into a single node — a recursive UGen written as one `process` with internal state (the `Sine` pattern), or a Faust def, whose `~` operator (`CboxRec`) compiles the whole loop into one `compute` with the state inside the instance. That fusion is exactly why `FaustSynth` exists.

## The frequency-domain chain (`FFT`/`PV_*`/`IFFT`)

Spectral processing (`crates/clausters-server/src/dsp/spectral.rs`) is the second consumer of synth-private state, and a second kind of "not every block": the **frame rate (`fr`)**. An `FFT` opens a chain, `PV_*` UGens transform the frame, an `IFFT` closes it back to audio. Like the demand (`dr`) sub-list, this is not block-execution as usual — but where `dr` is a *pull*, `fr` is a **hop gate**: `FFT` emits one spectral frame every hop's worth of input samples, and the `PV_*`/`IFFT` only do work on the slices where a fresh frame is ready.

The chain UGens share one **`SpectralChain`** — the packed complex frame (`[dc, nyquist, re₁, im₁, …]`, the `clausters_core::dsp::fft::rfft_into` layout), a `ready` flag, and the frame's `pos` (where it ends, in the synth's own input samples). It is synth-private scratch in `UGenSynth::chains`, allocated at instantiation and persistent across blocks, exactly like the feedback `locals`. Each spectral UGen carries a compile-assigned **chain slot**: the `FFT` (`SpectralRole::Source`) gets a fresh slot, recorded in `SynthDef::spectral_sizes`; each `PV_*`/`IFFT` (`Filter`/`Sink`) follows its input-0 wire back to the upstream spectral UGen and **inherits** that slot, and takes the chain's window size, hop and window from the slot's record (so they are given only on the `FFT`, and a combiner's two chains must agree on all three). `UGenSynth::process` special-cases `ExecMode::Spectral` — it resolves the slot and calls `UGen::process_spectral(ctx, inputs, output, &mut self.chains[slot])`; the wire between the UGens only enforces topological order (`chains` is a distinct field from `ugens`, so both borrow mutably at once). This is the same "synth-coordinated execution" mechanism as `LocalIn`/`LocalOut` and the demand driver, generalized: the small closed set of `ExecMode`s the engine special-cases.

The transform stays RT-safe by construction: `FFT` keeps a sliding input buffer, `IFFT` an overlap-add ring two windows long, all sized at build (network thread); the per-hop `rfft_with`/`irfft_with` run in pre-allocated scratch (an `FftScratch` of the transform's size: `microfft` is zero-allocation, and no transform up to 32768 points puts its working memory on the audio thread's stack). **Framing is sample-exact.** The engine cuts a block at every timed event of any node, and a synth may start mid-block, so a chain sees slices of any length: `FFT` counts its own input samples and takes a frame at exactly every `hop` samples, at the sample the hop closes on, and the chain carries that position; `IFFT` overlap-adds each frame there and reads its output exactly one window behind the synth's time, when every frame covering that position has been added. A frame placed by slice (the earlier design) drifted with every block split, and the overlap-add then scaled it by the wrong denominator. The hop is at least one block, which keeps it to at most one frame per slice; any hop in range works, not only whole blocks. The `IFFT` overlap-add is **window-normalized**: it divides each output sample by a **precomputed steady-state overlap (COLA) denominator** — `Σ window[phase + i·hop]²`, one value per hop phase — so a bare `FFT`→`IFFT` reconstructs the input exactly, one frame late (reported through `UGen::latency`), and a spectrally *modified* frame or a gated stretch fades cleanly instead of over-amplifying where the window is small (dividing by a *running* partial window sum would blow up those edges). The chain's positions count from one frame before the synth started, so the first frame ends one hop in and holds that silence: every sample of the input is covered by the full overlap from the first one on, as scsynth's zero-filled first frames cover it. A chain an `FFTTrigger` opened carries frames nobody windowed, so its `IFFT` sums the window to the first power instead of the second. The window is the chain's: an `FFT` accepts a live `/node_ugenCmd window <wintype>` (the first consumer of the per-UGen command surface) through `UGen::command`, applies it at a frame at most once per window length, and records it on the `SpectralChain` with the frame it took effect at and the window before it; the `IFFT` follows it frame by frame, and for the samples whose frames straddle the change it adds the denominator up frame by frame, each with the window that frame used. A combiner whose two chains' windows differ writes silence and reports a `ReplyKind::Fault`.

**Hop-phase stagger (S11).** A chain concentrates its whole per-hop cost on the block where the hop closes — a sawtooth load that averages (and the EMA CPU meter) underreport, and chains instantiated on the same block would all hop on the same block, stacking their spikes. So each `FFT` defers its *first* frame by a deterministic sub-hop offset — the node id modulo the hop's block count, in whole blocks — delivered through `SynthNode::set_node_id`/`UGen::set_node_id` when the engine inserts the node (the one point every add path funnels through: OSC, NRT scores, graphdef and MIDI voices, direct embedding; the call is arithmetic only, so it is RT-safe). Only the first fire shifts: the per-hop cadence, the analysis discipline and the chain's latency-to-content are untouched (`crates/clausters-server/tests/offline/spectral.rs::hop_stagger_shifts_only_the_first_frame` asserts the exact onset shift and steady-state sample equality), and the same score yields the same node ids, so RT and NRT renders stay sample-identical — the stagger is part of the deterministic output, not a scheduling heuristic. The `crates/clausters-server/examples/bench.rs` spectral section measures both scenarios (ids congruent modulo blocks-per-hop reproduce the aligned worst case).

**Bin-expression programs (`PV_Kernel`, M29).** The general per-frame mechanism: instead of one registered row per spectral operation, `PV_Kernel` interprets a pair of **user-authored postfix programs** (magnitude and phase) over every bin of each fresh frame — `clausters::dsp::pvprog`, whose opcodes are the shared `builtins` operator discriminants plus per-bin loads (`mag`, `phase`, `bin`, `nbins`, `binfreq`, `p0`…). The RT discipline is split exactly like the rest of the engine: the def carries the programs as wire token lists (`mag_expr`/`phase_expr`), the SynthDef compiler resolves and validates them on the network thread (`pvprog::compile` — stack discipline, parameter arity against the UGen's variadic inputs, the 256-op length cap), and the audio thread runs `PvProgram::eval` as a fixed loop over a build-time stack — no allocation, pure `f32`, so RT ≡ NRT bit-exactly on every feature combination. Two cost-shaping details: an identity phase program keeps each bin's phase by *scaling* the complex pair (the same arithmetic as the curated magnitude filters — a kernel reimplementing one renders sample-identically, which `crates/clausters-server/tests/offline/spectral.rs` asserts), and the polar `atan2` runs only when some program actually reads `phase`. A program is a pure per-bin map by design; cross-frame state, bin remaps and two-chain reads stay curated rows (the ADR: "The spectral frame is user-programmable through a bin-expression program").

**Analysis over the chain.** The measures of a frame (`dsp::features`), the onset detectors (`dsp::onsets`) and `BeatTrack` (`dsp::beat`) are `Sink`s: they read each fresh frame, leave it as it was and hold their value between frames, so a chain feeds any number of them. The compiler copies the chain's geometry into each one's `UGenConfig` (`fft_size`, `winsize`, `hop`, `wintype`), which is what lets a measure build its tables at `build` for the chain's transform and the engine's rate instead of carrying scsynth's tables for one transform at two rates. `BeatTrack` and `BeatTrack2` spread a search over the control blocks after each analysis, one step a block, taken on the slice with `ProcessCtx::offset` 0, so the steps fall on the same blocks however timed events cut them. `BeatTrack2` reads a run of control buses, the first bus role that is a range (`BusRole::ReadControls`: input 0 the first, input 1 the count, for the stage scheduler's bus analysis). `Pitch` (`dsp::pitch`) reads a signal, and reads a control-rate one once a block, which it knows at build from `UGenConfig::audio_inputs`.

**Partitioned convolution (`Conv`).** Convolution lives **outside** the `fr` chain (`crates/clausters-server/src/dsp/conv.rs`): fast convolution's zero-padded rectangular segments, with a hop fixed by the partition size, are incompatible with the chain's windowed COLA discipline — a spectral multiply inside the chain would be *circular* convolution. The design is uniformly partitioned overlap-save with a frequency-domain delay line, shaped by two RT constraints. First, **the audio thread never transforms a kernel**: `/buffer_gen prepare_partconv` computes every partition's spectrum on the NRT queue into an ordinary pool buffer (`dsp::conv::layout`), and a kernel swap is just the `kernel` input moving to another prepared buffer (one-partition crossfade; the FDL holds *input* history, which is kernel-agnostic, so nothing rebuilds). Second, **the load is flat**: the `p ≥ 1` partition MACs of the upcoming hop only involve spectra that already exist, so they are spread across the blocks between hops (a fair share per `process` call, sample-exact under block splits), leaving the hop block only the input FFT/IFFT pair and the fresh-spectrum MAC — the bench's conv section measures the resulting steady-vs-hop phase profile. `Conv` is also the first UGen with **intrinsic latency** (one partition), reported through the new `UGen::latency`/`SynthNode::latency` hook (`UGenSynth` sums its UGens') that the canonical graph form anticipated — consumed by the general server delay-compensation pass (see below).

**Why not scsynth's buffer.** scsynth's chain threads the frame through a client-allocated buffer the audio thread mutates in place. Clausters keeps the frame in synth-private scratch instead — no `/buffer_alloc`, and the chain is freed with the synth (the `LocalBuf` model). *This was originally justified by the pool's immutability, which no longer holds — pool buffers are writable* — and the design is kept on the two reasons that survive it: a spectral frame is scratch belonging to one synth, so making the client allocate and free one is a lifetime the graph can own instead; and a frame is a **spectrum in an internal layout**, not samples, so putting it where `/buffer_write` and the readers can reach it invites reading it as audio. Copying a frame into a pool buffer for inspection stays a possible extension, and is now a copy rather than a hole.

## Invariants — do not break these

1. **The audio thread never allocates, frees, locks or does I/O.** `Engine::process_block` and everything it calls — including the parallel dispatch (atomics, bounded spins, at worst an `unpark`) and the CPU meter (`Instant::now` is a vDSO clock read, not a syscall). Guarded by `crates/clausters-server/tests/rt_safety.rs` (`assert_no_alloc`); new processing code must stay under that umbrella. The only exception (`rtprio` builds only) is deliberate, one-shot and *before* steady state: the first callbacks run `server::rt::RtSetup` (optional self-pinning, one scheduling read), a handful of syscalls that never recur.
2. **Commands arrive fully built.** If a handler needs the audio thread to "finish" constructing something, the design is wrong.
3. **All incoming OSC bytes decode through `osc::decode_packet`.** Whatever the transport — UDP datagrams and IPC ring contents are equally untrusted, and one entry point keeps decoding (and any future hardening) in one place. It is a thin wrapper over `rosc::decoder::decode_udp`.
4. **RT and NRT render sample-identically.** Same engine, same schedule queue, same FPU mode — flush-to-zero is armed in the cpal callback, in `render()` *and* in every DSP worker at spawn, and Faust factories get `-ftz 2`. Keep all the call sites (`crates/clausters-server/tests/denormals.rs`, Faust tail test in `crates/clausters-server/tests/offline/golden.rs`). One deliberate exception: the Faust **compiler** runs inside `dsp::denormals::normal_precision` — libfaust's front-end does real double math (interval typing, LLVM folding) that must see IEEE semantics even when the NRT renderer compiles scored defs on its armed render thread (its interval assertions abort the process on a flushed bound); the guard restores the armed mode on exit, so the processing invariant is untouched. Corollary: **parallel execution is bit-identical to sequential** — a stage only batches children with pairwise disjoint bus usage, verified by the engine against its own masks (`crates/clausters-server/tests/parallel.rs`). Never weaken the stage partition rule: concurrent same-bus access is not just wrong ordering, it is the unsafe contract of `Buses::audio_mut` and of the per-slot `UnsafeCell`s in `NodeTree`.
5. **A buffer's shape is fixed and its contents are not.** Frames, channels and sample rate are settled at allocation and never change — that is the invariant readers' bounds rest on, and the one to protect. Contents are `AtomicU32` cells any UGen may write through `&self` (`RecordBuf`, `BufWr`, the `BufDelay*` family), guaranteeing per-element atomicity and nothing about ordering between elements. Read them through `Buffer`'s own accessors, never by casting the storage back to `&[f32]`: a concurrent write behind such a reference is a data race, and therefore undefined behaviour, whatever the generated code happens to do.
6. **Synth output goes only through `Out`/`ReplaceOut`** (and the Faust reserved `out` mapping). There is no implicit output.
7. **The core builds and tests with any combination of the def-family features** — `synth` (SynthDefs/UGens, default) and `faust` (FaustDefs) are independent and combinable, and the engine core builds with neither (and without libfaust installed, and without `realtime`/cpal: the renderer and the whole test suite run deviceless). Everything Faust hides behind `#[cfg(feature = "faust")]`; the UGen library, the def compiler and `UGenSynth` hide behind `#[cfg(feature = "synth")]`. The node tree only knows `dyn SynthNode`, which is what keeps the families symmetrical.
8. **Binary boundaries are versioned.** The IPC segment layout and the embed C ABI share one version constant (`ipc::ABI_VERSION`), checked on attach/load; `crates/clausters-server/tests/ipc.rs` pins the layout size. Any layout or C-ABI change bumps it — never ship an unversioned boundary (the scsynth plugin-ABI lesson).
9. **Determinism in tests.** Golden scenes must be reproducible: no wall-clock, and **any scene with a stochastic UGen pins `RenderConfig::seed`** — a render with no seed draws a fresh one on purpose (see `docs/decisions.md`), so a test that wants the same take twice has to say so. The same holds for any test comparing two renders for bit-identity (worker counts, native↔wasm parity), even when today's scene has no noise in it. Tolerances per `crates/clausters-server/tests/offline/golden.rs` (1e-4: libm differs across platforms, same machine is bit-exact).

## How to add a UGen

Using a hypothetical `Lag` (one-pole smoother, inputs `in` and `time`):

1. **DSP** — new file `crates/clausters-server/src/dsp/lag.rs` (or extend a family file):

   ```rust,ignore
   use crate::dsp::{ProcessCtx, UGen, at};

   pub struct Lag {
       y: f32, // state lives in the struct, initialized in new()
   }

   impl Lag {
       pub fn new() -> Self { Self { y: 0.0 } }
   }

   impl UGen for Lag {
       fn process(&mut self, ctx: &mut ProcessCtx, inputs: &[&[f32]], output: &mut [f32]) {
           for i in 0..output.len() {
               let x = at(inputs[0], i);          // block or single-sample input
               let t = at(inputs[1], i).max(0.0);
               let coeff = coeff_for(t, ctx.sample_rate);
               self.y += coeff * (x - self.y);
               output[i] = self.y;
           }
       }
   }
   ```

   Rules: no allocation/locks/I/O in `process` (the struct is built on the network thread — allocate there, in `new()`); read inputs with `at()` so constants, controls and wires all work; `output.len()` is the slice length, **not** `BLOCK_SIZE` — scheduled bundles split blocks. Only bus-touching UGens need `ctx.offset` (see `crates/clausters-server/src/dsp/io.rs`): bus slices must be indexed at `offset..offset+frames`.
2. **Register** — `crates/clausters-server/src/dsp/registry/`: add **one row to the family's `UGENS` table** (`osc`, `filter`, `delay`, `buf`, `trig`, … — the catalog is their concatenation, in file order), a `UGenDescriptor` giving the wire `name`, `arity`, `default_rate`, the allowed `rates`, its `exec` mode, `bus` role, whether it `needs_path`, and a `build` closure. Declare the module in `crates/clausters-server/src/dsp/mod.rs`. That is the whole registration — there is no central `match kind`: the compiler and the bus analysis read the descriptor fields, so a def with the wrong input count, an unknown kind or a disallowed rate already fails in `/def_send synth` with a pointed error, generically. A **variable-arity** UGen (like `EnvGen`, whose envelope array grows with the segment count) uses `Arity::Variadic`; the compiler then skips the exact-count check but still rejects a def whose inputs exceed `MAX_UGEN_INPUTS` (the per-synth input array is stack-sized to that bound). For a plain signal processor you copy a `Sine`-style row and change the name/arity/build; the rate fields default to audio-or-control rate (see the next section).
   A UGen that **frees its own node** (an envelope reaching its end) also implements the `done(&self) -> DoneAction` trait method; it is polled after every `process`, and `FreeSelf` routes the node to the tree's finished-node queue and out through the garbage FIFO (see "Done actions" above). Default is `DoneAction::None`.
   A UGen that takes **out-of-band commands** (an FFT setting a buffer, a streaming reader seeking) implements the `command(&mut self, cmd: &UGenCmd)` trait method: `/node_ugenCmd nodeID ugenIndex name args...` validates the target on the network thread, hashes `name` to a stable `selector` (`dsp::ugen_cmd_selector`), packs the numeric args inline (no heap crosses to the audio thread), and `Cmd::UGenCommand` routes them to `SynthNode::ugen_command` → `ugens[index].command`. Match `self`'s selectors against `ugen_cmd_selector("myCommand")`; unknown selectors are a no-op. Default ignores every command. It runs on the audio thread — stay allocation-free.
   A UGen that emits an **OSC reply or console post** (like `SendReply`/`SendTrig`/`Poll`) returns `true` from `is_reply()` and buffers `ReplyMsg`s during `process` into a fixed inline array, draining them in `drain_replies(node_id, sink)`; the tree marks such synths and the engine ships the messages out through the reply FIFO after the block (see "Side-effect replies" above). Both defaults are no-ops, so a normal UGen ignores this. Stay allocation-free — the `ReplyMsg` is `Copy` and inline for exactly that reason.
   A UGen in a **spectral chain** (`FFT`/`PV_*`/`IFFT`) sets `exec: ExecMode::Spectral` and a `spectral` role (`Source`/`Trigger`/`Copy`/`Filter`/`Filter2`/`Sink`), and implements `process_spectral(ctx, inputs, output, chain)` instead of `process`: it reads/writes the synth-private `SpectralChain` the synth resolves by its compile-assigned slot (see "The frequency-domain chain" above). Only the UGen that opens a chain -- `FFT` (a `Source`) or `FFTTrigger` (a `Trigger`, whose frames are written, not analysed) -- declares a window size, a frame and a hop (`config.fft_size`/`winsize`/`hop`, sized at `build`); the compiler propagates them and the slot to the downstream filters/sink. A `Copy` (`PV_Copy`) opens a new slot of its source's shape and runs as a pair, the copy as chain A; a `Sink`'s output (`IFFT`'s audio, `Unpack1FFT`'s value) is never a chain. A **two-chain combiner** (`Filter2`, M27) takes chain wires as inputs 0 and 1 and implements `process_spectral_pair(…, a, b)` instead: the compiler validates equal window sizes and distinct slots (recording the second as `chain_slot_b`), and the synth split-borrows the two chains; the result lands in chain A, whose slot the combiner passes downstream. Before adding a new `PV_*` name at all, read the curated-set stance in `docs/decisions.md` ("The PV set is curated and parameterized") — an operation is a *parameter* of an existing implementation wherever possible, and one outside the curated set that is a pure per-bin map is a **`PV_Kernel` bin expression** (M29, the general mechanism — no new row at all); only an operation that genuinely needs new state or access patterns joins the catalog.
3. **Builders** — a kind the clients cannot write does not exist for them, so every row has a builder in both, or a declared reason it has none. Where the builder only mirrors the row (its parameters are the wire's inputs, in order, and it returns one node), it is **generated**: add a `[[ugen]]` to `crates/clausters-server/src/dsp/registry/builders/<module>.toml`, the client family module it belongs to — `kind`, the Python `builder` name, the leading inputs that are `required`, a `rate` where the client chooses one, and its `doc` in Markdown, written once for both clients — and regenerate with `CLAUSTERS_BLESS=1 cargo test -p clausters --test ugen_builders`. That writes `clients/python/clausters/defs/ugens/_generated/<module>.py` and `clients/web/src/defs/ugens/_generated/<module>.ts`, which the family modules re-export; the test reads the signature from the registry and fails while a generated file is stale. A builder that is more than the row (a value list that leads, a static field, one row per output channel) is written by hand in both clients' `<module>` and declared as a `[[hand]]` there, with its reason; a kind an operator on a graph node builds is an `[[operator]]`. The same test fails while a kind of the registry is in none of those lists. The format is in the test's own documentation (`crates/clausters-server/tests/ugen_builders.rs`).
4. **Tests** — a kind with scsynth's name gets **reference cases**: a few small graphs in `crates/clausters-server/tests/sc_reference/cases.py` that drive it the way it is used (constants, a modulated input, both rates), regenerated with `python3 crates/clausters-server/tests/sc_reference/gen.py <SuperCollider checkout>`; `tests/offline/sc_reference.rs` then holds the row against scsynth's own code, sample by sample, and a case that allows more than the default tolerance says why. Then a signal-level unit test (render offline, assert on the numbers: frequency by zero crossings, RMS, impulse/step response — see `crates/clausters-server/tests/offline/synthdef.rs` and the `audio-testing` skill). If the UGen has state, also assert it behaves across block splits (see `crates/clausters-server/tests/scheduling.rs` patterns). RT-safety is covered as long as `process` follows rule 1 — `crates/clausters-server/tests/rt_safety.rs` exercises the tree with `assert_no_alloc`, extend its scene if the UGen does something novel (first buffer reader, first bus feedback, …). Add a golden scene only if the UGen is meant to be regression-pinned (then regenerate with `cargo run --example render_golden` and **listen** before committing).
5. **Document** — the UGen kinds table in `docs/schemas.md` (name, inputs, output semantics), and an `examples/` entry if it adds audible behavior worth checking by ear — the examples are the manual-test surface.

**Adding an arithmetic operator, not a UGen.** Math operations (`min`, `clip2`, `midicps`, …) are *not* new kinds — they are entries in the two generic op UGens, `BinaryOpUGen`/`UnaryOpUGen` (`crates/clausters-server/src/dsp/binop.rs`, `crates/clausters-server/src/dsp/unop.rs`), which carry the operator by **name** in their `op` field. To add one you add a variant (its scalar formula, and a `name()`/`from_name` spelling) to the `BinaryOp`/`UnaryOp` enums in **`clausters_core::math::builtins`** — the shared crate — and nothing else: the compiler resolves the wire name to the op, the server's op UGens compute it, and the client's value FFI computes the same op off the RT path, so the two agree bit-for-bit (guarded by `crates/clausters-server/tests/offline/core_parity.rs`, which drives the whole table through the real `UGen::process`). This is the C0 "single source of truth for native ops" discipline; the registry's `op_family` field marks the two op-UGen rows so the compiler validates the operator name. Each op also has a stable integer id for the C ABI (`from_u32`), but that never crosses the wire — defs and clients use names. The fused `MulAdd`/`Sum3`/`Sum4` (`crates/clausters-server/src/dsp/fused.rs`) are ordinary fixed kinds that compose the core operators. Prefer an operator over a new kind for anything expressible as a pure per-sample function of its inputs.

**The range maps take the same shape one arity out.** `RangeMapUGen` (`crates/clausters-server/src/dsp/rangemap.rs`) is a third `op_family` row, carrying a `clausters_core::math::warp::MapOp` by name over the inputs `in, in_lo, in_hi, out_lo, out_hi[, curve]` plus a static `clip`. It computes nothing of its own: the formula is `warp::Map`, the same one the client's value functions run, which is what keeps a mapped signal and a mapped control equal. Its one bit of engineering is that a map's *bounds* decide part of the arithmetic — `ln(hi/lo)`, `exp(curve)`, the bend's terms — so a block whose bounds are all constants builds one `Map` and every sample pays only `Map::at`; a bound that is a signal falls back to preparing per sample, which is what modulating a range costs.

### Calculation rates (`ir`/`kr`/`ar`/`dr`)

Every UGen output carries an explicit **rate**, the same four scsynth uses, decided per instance in the def (`"rate": "kr"`) or by the kind's default. The rate is what makes the output wire's shape and schedule explicit instead of implied:

| rate | wire | when it runs | example |
|---|---|---|---|
| `ar` | full [`Block`] (one value/sample) | every block | `Sine`, `Out` |
| `kr` | length-1 (one value/block) | every block, once | a control-rate `Mul` |
| `ir` | length-1 (one value, then held) | **once, at synth init** | `SampleRate`, `Rand`, `BufFrames.ir` |
| `dr` | none — pulled | on demand by a driver, or by another `dr` UGen | `Dseq` under `Duty` |

Downstream this is invisible: a `kr`/`ir` wire is a length-1 slice, which `at()` broadcasts as a constant, so an `ar` consumer reads it the same as a constant. The synth (`synthdef::instance`) sizes each output slice by the producer's rate, and reads `ir` wires straight back on later blocks.

Each UGen's rate metadata is data on its descriptor: **`default_rate`** (the rate when the def omits one) and **`rates`** (which rates the UGen implements). There is no central rate switch — a **new oscillator/filter/math UGen just sets `default_rate: Rate::Ar` and `rates: R_KR_AR`** (audio-or-control rate), the same as `Sine`. Only the exceptions differ in their row: the scalar `ir` UGens (`SampleRate`, `Rand`) and the `dr` sources (the `D*` family) *widen or move* the set, and the whole-block I/O UGens *narrow* it to `ar` only (a length-1 wire would drop the block they read/write).

**A rate is a time base, not just a decimation.** A `kr` UGen emits one sample per slice, so one of its samples *lasts* the whole slice — and everything that turns seconds into samples (a phase increment, a filter coefficient, an envelope segment, a delay time) has to divide by that longer sample. The synth therefore hands each UGen its **own** sample rate in `ProcessCtx::sample_rate`: the engine's for `ar`/`ir`, and `full_sample_rate / frames` for `kr`. This is scsynth's `unit->mRate->mSampleRate`, and it is what makes `Impulse.kr(10)` ten impulses a second rather than one. A UGen never branches on its rate; it divides by `ctx.sample_rate` and is right either way.

Deriving the control rate from `frames` rather than from `BLOCK_SIZE` is deliberate: a scheduled bundle splits a block, and every slice runs the whole tree, so a `kr` UGen ticks once per *slice*. A shorter tick then covers proportionally less time and the two cancel exactly — control time does not run fast in a block full of events. (`FFT` is `kr` for a different reason and is unaffected: it consumes its `ar` input frame by frame, and reads the engine's rate for its Hz-per-bin.)

The engine's rate remains available as **`ProcessCtx::full_sample_rate`**, for the two quantities that really are hardware facts rather than time bases: the `SampleRate` UGen — `SampleRate.kr` reports 48 kHz, not the 750 Hz it runs at — and a spectral chain's bin spacing.

The compiler infers each output rate, checks it against the descriptor's `rates`, and validates coercion generically: lower rates widen into higher-rate inputs for free, so the only rejections are an **`ir` UGen fed anything non-`ir`** (it is frozen at init — a varying source can't be), and `dr` crossing the block boundary (below).

**The `ir` init pass.** `ir` UGens are computed **once**, on the first `process` block; their wire then holds the value for the node's life (wires persist across blocks) and the UGen is skipped from then on (an `initialized` flag). This runs on the audio thread — not in `UGenSynth::new` — because the value often needs `ctx` (the sample rate, the buffer pool), which only exists there; it stays RT-safe because an `ir` `process` allocates nothing (the two that write, `SetBuf` and `ClearBuf`, store into a buffer's cells). `Rand.ir` is the sharp test: recomputing it would give a new number every block, so it only stays constant because the pass runs it exactly once. **On that first block every `ir` UGen runs before the rest**, in def order, as scsynth's constructors all run before its first block: an `ir` UGen reads only `ir` inputs, so it can, and what one does to the synth at its start — a `SetBuf` filling a `LocalBuf` — is there for every reader, wherever the def placed it.

**A synth's own buffers.** Each `LocalBuf` of a def is a buffer the compiler counts and shapes (`SynthDef::local_buffers`, from its two constant inputs) and the instance allocates at build, on the network thread, zeroed; a reset zeroes them again. They are numbered after the pool, scsynth's numbering: `UGenSynth::process` hands its UGens a context whose `local_buffers` are the synth's, and `ProcessCtx::buffer` resolves an index past the pool to one of them, so every buffer UGen reads and writes a local buffer as it does a pool one. They leave with the synth, through the garbage FIFO like the rest of it.

**The `dr` sub-graph contract.** A demand UGen is **not** in block-execution order. It is a sub-graph its *driver* owns: the driver (`Demand`, `Duty`, `TDuty`) decides when a value is needed and pulls one through `UGen::demand`; the source (`Dseq`, `Dwhite`, …) yields the next item of its stream, or `NaN` once it has none left. `UGenSynth::process` special-cases `ExecMode::DemandDriver` the way it does `LocalIn`/`LocalOut`: the sources are skipped in block order and reached **only** through the pull.

What makes the family more than a driver plus a source is that **a source's own inputs may be streams too**, so the pull has to recurse — and the recursion belongs where the graph is, which is why a demand UGen is handed a **`DemandInputs`** trait object (`crates/clausters-server/src/dsp/mod.rs`) instead of `&[&[f32]]`. From inside a source a plain constant and a nested `Dseq` differ only in what `is_demand` answers; `pull` yields the next value either way, `reset` restarts a stream, `at` reads an ordinary input without pulling, and `seek` moves the view to the sample a driver is on. The synth's implementation is `Pull` (`crates/clausters-server/src/synthdef/instance.rs`), a stack value that borrows the **prefix** of the UGen vector before the UGen it serves. That prefix is what makes the recursion sound with no runtime bookkeeping: a UGen's inputs are always earlier UGens, so each nested `Pull` splits a strictly shorter prefix, the borrows form a strictly decreasing chain of indices, no UGen can be reached twice and no `&mut` ever aliases. Nothing on the path allocates.

Depth is bounded at **compile** time, not on the audio thread: `compile` carries a `demand_depth` per UGen and rejects a def nesting past `MAX_DEMAND_DEPTH` (16), because each level costs a real stack frame inside the callback. The rate rule generalizes with it — a `dr` wire may feed a demand driver **or another demand UGen**, and nothing else; the compiler rejects a `dr` output anywhere it would cross into block order, where a stream has no samples to offer.

Resetting is a per-kind decision rather than a blanket rule, and the trait is what lets it be one: `reset_demand` receives the same `DemandInputs`, so a kind propagates the reset to exactly the inputs its own semantics say to restart (a list source restarts the slot it moves to, and lazily — marked when the slot is left, performed just before it is read again, so a child the parent never returns to is never restarted). The whole family shares its "not evaluated every block" idea with FFT's frame-rate chains; the algorithms themselves are documented kind by kind in `crates/clausters-server/src/dsp/demand.rs`.

## Faust integration notes

The lifecycle is factory (compiler thread, `ffi_lock`, `-single -ftz 2`, stdlib include) → `FaustDef` (factory + params probed once with `UIGlue`) → `FaustSynth` instance (taken from the def's idle instances or created, and `init`ed, on the network thread, only `compute` runs on the audio thread, dies through the garbage FIFO holding its `Arc<FaustDef>` so the factory outlives every instance, and gives its instance back to the def's idle ones). Details and traps: the `faust-embedding` skill and `crates/clausters-server/src/faust/*` module docs.

**Why Faust UI labels are the control names** (a deliberate decision, not a leftover): a def's parameters are named by whoever writes the def — exactly like the `controls` array in the UGen JSON format. Inventing a second naming layer (renaming, indices-only, a Clausters-side mapping table) would add a translation step for zero expressiveness: the label *is* the parameter's name in both def families, and `/synth_new`/`/node_set` address both identically. Group paths (`hgroup`/`vgroup`) are ignored on purpose — bare labels, first declaration wins on collision. The two reserved names `out`/`in` (first output/input bus) come *after* the def's own params, and a def that declares its own `out`/`in` control wins over the reserved meaning. UI elements are plain values written by `/node_set` (zone stores, RT-safe) and can also be **bound to a bus** with `/node_map`/`/node_mapAudio` — the same mechanism unifies UGen controls and Faust zones (see *Control/bus mapping* above). The two reserved `out`/`in` routing controls are not mappable.

## The client's time structures: what is a value, and what is a process

Everything below is **client-side** and lives in `clausters.base` (mirrored in
`clients/web/src/base`). It is here because "where does this belong" keeps
being asked of new work, and the answer is almost always visible from this
table rather than derived again. The arrangement layer in the next section is
**one particular organization on top of these**, not a peer of them.

| Relation | Structure | Kind |
|---|---|---|
| machine ↔ seconds | `Timebase`, and `SampleClockModel` behind the sample one | a value (the fit) plus a reader |
| seconds ↔ beats | `TempoMap` | a value |
| the shape of one segment | `clausters_core::math::warp` and `envshape` | a value, *below* the map |
| beats → items, random access, with their own map | `Timeline` | a value, which plays itself on a clock of its own |
| beats → items, forward only | `Stream` / a pattern | a value |
| a position that advances | `TempoClock` | a **process** over the others; offline, on a `LogicalTimebase` shared by the run's clocks |
| a position that does not | `Moment` | a value |
| what is ready, and what is due | `EventLoop` (`base/loop.py`); the page itself | a **process** over sources and timers |
| the application's own seconds | `AppClock` (`base/appclock.py`, `base/appclock.ts`) | a **process**, the clock face over that loop |

**There are two clocks, and they are not two implementations of one thing.**
`TempoClock` keeps musical time (beats, on its own thread, the music plays on it);
`AppClock` keeps the application's (seconds, on the event loop's thread, and
everything that touches a window belongs there). sclang draws the same line, and
the part worth taking from it is that the loop's timer source *is* the clock: an
animation is a routine that waits, not an animation API. The two share what
would otherwise be written twice — the queue is
`clausters_core::timing::tempoclock::Scheduler` in both (beats in one, seconds in the
other) and resuming a routine is `base.stream.resume` in both — so what is
per-clock is exactly the unit and the drive. What that shared resumption also
fixes is **where the driving clock is remembered**: a routine's `clock` is the
musical one, because everything that reads it (a `Moment`, the session a random
draw belongs to) reads it for a beat or a tempo; the application's clock is
remembered apart, in `app_clock`, and `pause` reaches whichever is holding the
routine.

`EventLoop` under it is the ordinary machine (sources, one wait bounded by the
nearest timer, a wake pipe, fixed phases, `run` or `iterate`), and it is
deliberately ignorant of the GUI: a `GuiHost` registers itself as a source and
gets a loop per host, since there is one inbound carrier per host. **What must
not be re-derived per client is the schedule, not the loop**: the wait, the
thread and the GIL are the language's, which is why the browser has no
`EventLoop` at all — the page is one — and the web client's `AppClock`
(`base/appclock.ts`) is the same surface over `setTimeout`.

The same seam decides **how a caller waits for a window to close**. Opening a
window starts the delivery in both, so what is left is the wait, and a wait is
exactly where the two runtimes differ: a Python *script* must not exit while a
window is on screen, so `wait` blocks its thread; a page never exits and must
never block, so the same verb answers a promise. One verb, one meaning — "tell
me when the window is gone" — and two shapes, which is the ordinary way a
surface crosses.

Three things this makes visible that no single type does:

**The axis is a chain**, machine ↔ seconds ↔ beats, and `TempoMap` owns only
its right half. `SampleClockModel` — the least-squares fit behind
`SampleClockTimebase` — is a value of the *same shape* as the map: an affine
relation with a slope and an anchor, fitted rather than written. Everything
`Server.sample_timebase` hands a clock is that left arrow, fixed when the clock
is made.

**The beat axis has two structures, not one**, and the difference is random
access against forward-only. The project vocabulary already names it — a
*generated* element against a *generator* element — and the consequence is
concrete: a `Timeline` has a position it can be located to and a transport can
follow, and a pattern player has none.

**`TempoClock` is the only process here.** Everything else is a value: shared,
saved, compared, and read with nothing running. A `TempoMap` answers the same
for the same beat forever and is meaningful for a structure that has never been
played. A `Timeline` is a plan in logical time and holds **its own** map beside
its `(beat, item)`, so it plays itself: a hidden clock born on its beat 0, and
one engine per tree of timelines that wakes children in their own units
(`docs/decisions.md`, "A timeline holds its tempo map and plays itself, and
offline time is one logical clock").

**Physical time is one per run, live and offline.** Live it is the monotonic
clock (or the server's sample clock); offline it is a `LogicalTimebase` every
clock of the session shares, advanced by waking what is due across all of them
in seconds. Every clock has its origin on that time in both, so `start`, `stop`,
`freeze` and `TempoClock.locate` are one operation on the origin, and a script
renders as it plays.

## The arrangement layer: where it lives

The arrangement model and its multitrack editor are **client-side** — the server
knows nothing of them, and nothing in this section runs on the audio thread. What
makes the layer thin is that every one of its concepts is a name for something the
system already had; this is the map, for when you have to change one and want to
know what else it touches. (The user-facing explanation is the document chapter
of the Python client's book; the reasoning behind it is in
[Design decisions](decisions.md).)

| Concept | What it already was | Where |
|---|---|---|
| FormElement (onset, duration) | a placed item on a timeline | `clients/python/clausters/form/formelement.py`, `seq/timeline.py` |
| Aggregate, concrete | a `Timeline` (client) projected onto server groups and timetagged bundles | `form/aggregate.py`, `seq/timeline.py`, `crates/clausters-server/src/node/mod.rs` |
| Aggregate, logical | a `GraphDef` — the bus-wired configuration the server already expresses | `form/aggregate.py` (`to_graphdef`), `defs/graphdef.py`, `crates/clausters-server/src/osc/graphdef.rs` |
| Clang | `seq.Event` (parameters in one action) | `seq/event.py` |
| List (order, no concrete time) | a Python list, or a `Pattern` | `seq/pattern.py` |
| Vector (a list at constant time) | `defs.Buffer` over the server's pool buffers | `defs/buffer.py`, `crates/clausters-server/src/dsp/buffer.rs` |
| A window onto contents, and a run of them | what a **cut** makes and a **join** assembles — over samples (`BufferSegments`) or over a timeline of events (`NoteSegments`); **not** the arrangement's, which is why it is not in `form` | `clients/python/clausters/segments.py`, `clients/web/src/segments.ts` |
| Set (mixed placement — a track) | `seq.Timeline` | `seq/timeline.py` |
| Function (a process) | a def (`SynthDef`/`FaustDef`/`GraphDef`) **or** a `pbind`/`Routine` | `defs/`, `seq/pattern.py`, `base/stream.py` |
| Automation (a curve) | an envelope in two bases -- `Env` (segment times) and `Bpf` (absolute) -- played by `EnvGen`, and, on a multitrack, sampled into a table a lane synth reads onto a control bus; a sequence's lanes and a note's own curves the same way, in the graphs a note plays in; and, for an event a client plays, as values the client sets on the note's controls | `defs/ugens/env.py`, `crates/clausters-core/src/graphs/mixer.rs` (`curve_def`), `crates/clausters-document/src/multitrack/nodes.rs`, `crates/clausters-core/src/events/event_graph.rs`, `crates/clausters-editing/src/event_curves.rs`, `crates/clausters-server/src/dsp/io.rs` (`OutCtl`) |
| Change of state (generator → generated) | evaluating a def or bouncing an event pattern | `render.py`, `session.py`, `crates/clausters-server/src/server/render.rs` |
| Rendering (in time) | timetagged bundles (RT) or an `OscScore` (NRT) — one flattening, two destinations | `form/render.py`, `seq/timeline.py` (`Timeline.play`), `crates/clausters-server/src/server/render.rs` |
| The editor driver (data ↔ view) | — the one part that is new, and the only one that knows both | `clients/python/clausters/gui/editing/`, `clients/web/src/gui/editing/` |
| Graphic unit (a clip: length = duration) | the placed rectangle, and its bodies as the child elements they are | `crates/clausters-gui/src/host/graphics/track.rs` |
| Base level (coarser or finer) | the LOD rule, and a group collapsed to a summary or resolved into lanes | `crates/clausters-gui/src/{waveform,spectrogram}.rs`, `gui/editing/formeditor.py` |
| Shared time axis, playhead, cursor | the navigation groups (linked views), grown to hold lanes | `crates/clausters-gui/src/host/timeline.rs` (the model), `host/concerns/timeline.rs` (what the host does with it) |

Two boundaries hold this together, and both are worth defending: `clausters.form`
imports **nothing** from the GUI (it is pure and transport-agnostic), and the
driver is the **only** converter between the arrangement's units and the view's
timeline samples.

**And a third, which is about what this layer is *for*.** The arrangement is a
**secondary, specific module**: it places structures in time, and those
structures exist, are edited and are drawn without it (`edit(x)` opens a buffer,
a timeline or a curve with no tree anywhere). So the visual abstractions are
independent of it -- a clip, a lane, a roll, a waveform are **views configured
by what they hold**, and what a view draws and what edits it admits are derived
from the structure inside it, never from the class `form` happens to have built.
Gating an *edit action* on an arrangement type is the defect this rule exists to
name; the question such an action asks is the contents' (*is there an
addressable time axis here?*), which samples, notes, events and segments all
answer yes. See "A view is configured by what it holds, and the arrangement is
not the norm" in [Design decisions](decisions.md).

**The arrangement has two units, and which one a number is in is derived, never
stored.** An onset — a member's offset, an element's own — is in **beats**: a
placement is a musical decision and takes the unit of what contains it. A
duration is in the unit of the element's own data: **seconds** for what
references samples (`Vector`, `Segments`, and a curve, whose times are an `Env`'s)
and **beats** for what is made of events (`Clang`, `Sequence`, `Track`). The body
says which — `Element.duration_unit` in Python, `Element.durationUnit` in the
web client, `clausters_document::Body::duration_unit` in the crate — so a writer
cannot
disagree with a reader about the number it just wrote. Two consequences follow
and are load-bearing: the conversion belongs to the **flattening**
(`form.render.flatten`, which takes the tree's tempo map), because a timeline is
ordered by one number and cannot hold two bases; and the editor's bridge crosses
on **two different things** rather than one ratio — the time map for an onset,
`units_per_second` for a length in seconds — which is what makes a take drawn
exactly as wide as it sounds at any tempo. The host draws by the ratio pair
(`tree::Look`'s `units_per_beat`/`units_per_second`), and the crate's `Mapping`
carries the two things themselves: the time map and the frames per second, so
a selection that starts before a tempo change and ends after it reads each
edge off the map, and no length is ever multiplied by a tempo.

**The onset side is a map, not a ratio** (`clausters_core::timing::tempomap::TempoMap`).
A beat is a logical coordinate, and the second it falls on is the integral of
`1/tempo` over the beat axis — so under a tempo that changes, `Δbeats` has no
length until it is told where it sits. The map holds the tempo as ordered
segments with the seconds cached at each breakpoint, which makes a query a binary
search plus one closed-form evaluation (a constant tempo divides; a ramp is
`ln(T₁/T₀)/k`). One implementation in the core, bound by both clients through
`clausters_tempomap_*` / `JsTempoMap`, so what an editor draws and what a clock
plays come from the same function.

Its relation to `TempoClock` is that the clock **is** one segment of it: the
clock's `base_seconds + (beats − base_beats) / tempo` is the map's closed form
for a single constant-tempo segment, term for term, so adopting a map changed no
result. What changed is that `set_tempo` appends a breakpoint instead of
overwriting the one anchor there was, which is what keeps the beats *before* a
tempo change convertible — the clock never asks, but a view of the structure asks
constantly. The clock reads its own *now*, always inside the last segment, and
caches that segment's affine triple, so the hot path never searches.

**The map does not reach the server.** `/transport_set` is an origin and one
tempo — a grid clients phase-align on, affine by construction — so joining a
server transport *declares the map affine* (`TempoClock.join_transport`
replaces the map with that single segment). A map whose tempo changes aligns
by **sample** instead: `follow_transport` reads the transport's
`position_sample` and converts it through its own map, which is the same seam
`/transport_locateSample` already exists for.

**Reopening a multitrack gives back structures, not a description.** A document
names a source by number and deliberately says nothing about where it is; the
multitrack's **source table** says that, so opening one into a running system
is two steps. `form.document.session_resolver` (`sessionResolver` in the web
client) is the second: a `resolve` built over the table, which reads each file
onto the server **once per source id** — two clips over one take are two windows
onto one buffer, and reading it twice gives them two buffers that drift apart on
the first edit — leaves a *volatile* source frozen, because it existed only in
the run that wrote it, and looks a generator's code up in whatever store the
caller passes, leaving what nothing supplies frozen with its last `rendered` as
the floor. The multitrack application resolves the same table from the files
themselves (`clausters_apps::multitrack::sources`).
The other direction is `sources_of`, which builds the table from the arrangement
itself: each take's buffer is asked where it is (a `Buffer` read from a file
knows its `path`; one allocated in this run is written volatile), and a
`FrozenSource` reports what the document it came from said — which is what keeps
a multitrack opened with no resolver from being saved back with its own contents
marked volatile.

**Mixing is the document's; height is the view's.** An element carries
`mute`, `solo` and `level`, all three inherited down the tree, honoured by
`form.render.flatten` (a muted branch contributes nothing; one soloed element
anywhere silences every branch not on a soloed path; a level multiplies into the
`amp` of the events below it) and carried in the node's **configuration**, which
is the same opaque door a leaf's code and a track's restrictions use — so a
a multitrack reopens mixed the way it was left, and an editor's `Configure` starts from
`leaf_config` and cannot silently unmute a track. Drawing reads the tree
**unmixed** (`flatten(..., mixed=False)`): a muted track keeps its clips, its
notes and its length, or the picture would report silence as absence. A track's
`height`, which a hand sets by the edge of its header, is deliberately in no document: it
says nothing about what the multitrack is, and the editor answers it as the screen
state it is.

**The editor is four collaborators, and the split is what the names say.**
`clausters.gui.editing` holds `Editor` — the generic one, over a single
structure, importing nothing from the arrangement. Around it: `View` (the `GuiDef` of one structure, and the registry from widget
id to what it shows — the only per-domain thing on the graphic side), `Domain`
(gesture → payload, payload → the client object, the label and the coalesce key
— it does not know how an edit inverts, which is `history::Editable` in the
crate, and it does not draw), `Echo` (the acknowledgement protocol: the stamp,
the version, the floor, the corrections and the reason — generic enough to be
tested with no structure at all) and `Editing`, the editing context, which the
editor **asks the data for and never builds**. The TypeScript side is the same
files at `clients/web/src/gui/editing/`. `Editing` itself is not among those
files: it needs no window, so it is the document's
(`clausters/document/_history.py`, `clients/web/src/document/history.ts`), beside the `UndoHistory` a script reaches it
through — `seq.history` — and a script's change to a sequence that has a
context is a turn of it, recorded and told to every view, exactly as a gesture
is.

**A multitrack is not among them, and that is recent.** It was, as a `FormEditor`
projected out of the client's own `clausters.form` tree, and it was removed on
2026-09-06 with the module demoted to a frozen set of data structures. The
reason is structural rather than a defect count: a multitrack's own state — which
track a thing is on, its order within the track, its placement and its identity —
is authored, durable and undoable, and projecting it out of a general tree left
it nowhere to live but the widget tree, which is drawn, and drawing frees. It is
being rebuilt as a **multitrack** in `clausters-document` — source, region,
take lane, track, automation — with the three classic applications (audio editor,
multitrack editor, score editor) over that one document. **The model landed on
2026-09-06** (`clausters_document::multitrack`); what has not is the host
binding it, which is where the picture gets its single owner. See
`crates/clausters-document/PLAN.md`.

**`edit(x)` is the verb, and the three domains under it are where the seam pays
for itself.** `clausters.gui.edit` dispatches on what the structure holds —
`AudioEditor` over a `Buffer` and a `pane` holding its signal body, `PointsEditor` over a curve
(anything answering `to_points`/`set_points`: a `Bpf`, an `Env`, a
`multitrack.Automation`) and a `bpf`, `NotesEditor` over an `EventSequence`
(a `Timeline` is rendered into one first) and a `pianoroll` —
the notes editor, like the audio and the multitrack editors, being the shared
crate's application (`clausters_apps::notes`), run in the GUI host with the
client's handle a remote one while a window has the sequence, and the points
editor, the crate's too, editing the client's curve in place
(`clausters_apps::points`: the automation editor seen on its own, over the
document's `Automation`, whose points each client writes back onto the curve
object it holds) —
and each is the generic `Editor` with a `Domain` and a `View` in it and nothing
else. The inverse is the crate's, through `clausters_domain_edit`: the state
goes in with the payload and comes back as what the structure now is *plus* what
puts it back, in one call because the inverse has to be read before the edit
lands. A gesture of several edits goes through `clausters_domain_edit_all`,
which applies them all or none: an edit refused refuses the gesture and hands
the state back unchanged, so no handler — the applications' or a client's —
leaves a gesture half applied, and an undo step lands on each structure the
same way. Two domains answer nothing there and both for a stated reason — the
arrangement's tree needs a version to check against and a grid to snap to (it
has `clausters_document_apply`), and a span of samples is a **borrowed view**
whose frames are in a server buffer, so its inverse rides on the wire instead
(`"draw"` and `"sample"` carry what they replaced). One thing this forced into
the crate: a `points::Point` grew a `data` field, because a client's curve
carries a shape per segment and a vocabulary that dropped it made an undo put
back a straight line.

**Composing editors rather than reimplementing them is the pattern that
survives.** A view over part of a structure is not a mode with a private draw:
it builds the editor `edit(x)` would build over that part — a `NotesEditor` over
a timeline, an `AudioEditor` over a buffer — and joins it to the same `Editing`
context. What that gives is the thing a mode could not have: **one undo order
across vocabularies**. A history step is handed round the context
(`Editor.project_legs` / `reflect_step`), so an entry naming several structures
is projected by whoever holds each, and Ctrl+Z in any window walks the one
order.

The paths above are the Python client's, and the model now exists **twice**: the
web client carries the same layer at mirrored paths (`clients/web/src/form/`
— `formelement.ts`, `aggregate.ts`, `render.ts`, `document.ts`), so a rule changed
in one is changed in both. What holds them together is not review: the two
things that leave the layer — the **document** a tree is written as and
the **flattened timeline** it renders to — are frozen from the Python side
(`clients/web/tests/gen-form-vectors.py`) and asserted from the TypeScript one
(`form-parity.test.ts`), so a rule that drifts into one client fails a test
instead of reaching a multitrack. The multitrack editor is still the Python
client's alone.

### The document: the model under the arrangement

`crates/clausters-document` is the language-agnostic half of the layer above —
the tree, what an edit *means*, and what an edit's inverse is. It exists because
the arrangement had one implementation, in Python, and three deployments need
it: client + host + server, a `standalone` host with no language attached, and a
headless client. The alternative was a second implementation in another
language, which is the parity problem the shared core exists to avoid.

Four ideas fix everything in it, and the crate's own `PLAN.md` carries the
reasoning:

- **The four layers.** *Sources* (samples, never overwritten) / *the document*
  (the description of what plays when — the only thing that is "the model", and
  where undo lives) / *presentation* (derived; invalidated, never synchronized)
  / *screen state* (zoom, scroll, a selection in flight; never persisted, never
  logged). A destructive edit is not an exception to "an edit never writes a
  source": it writes a **temporary** source of its own. Which `/gui_event` tags
  are screen state is the crate's own list
  (`clausters_apps::view::NOT_AN_EDIT`, bound as
  `clausters_view_not_an_edit` / `viewNotAnEdit`), because an editor routes by
  it: those tags are answered generically and never reach a domain, and a
  client holding its own copy would edit with a gesture the other one merely
  looks at. The **catalogue views** are the crate's the same way
  (`clausters_apps::view::catalogue`, bound as `clausters_view_props` /
  `viewProps`): which widget draws a take, a curve or a roll — and the gesture
  plan and pitch window that go with them — is one answer, and the standalone
  host, the Python client and the web client are its three callers. The window
  around the picture, the widget's id and where a number came from stay each
  caller's. A **history walk** is one call for the same
  reason (`History::walk`, `clausters_history_walk` / `JsHistory.walk`): moving
  the cursor is the crate's, and so are the two rules a caller used to add — which
  side of an entry a direction reads, and which legs a structure owns. What comes
  back is routed per structure, and what stays each client's is finding the
  objects that hold those structures and redrawing, which is object handling and
  not a rule.
- **A leaf is opaque.** The document holds a leaf as an id, a kind and a
  configuration blob it never interprets — never the samples and never the
  algorithm. A generator *is code*, in the language of whoever wrote it, so no
  crate in any language can own one.
- **A node id names a *placement*.** A clip is a window onto samples, so what
  an intent addresses is the window: the client stamps the id on the member
  handle, and one element placed twice is two nodes naming one source. What may
  be placed twice is what the node *references* (a buffer, a generator, a
  pattern); an element carrying its samples inside the node is refused, because
  two of those are two copies that diverge.
- **The arrangement is beside the tree, not projected out of it.** *(New
  2026-09-06.)* `arrangement::Arrangement` holds what a multitrack actually is —
  tracks, each with several `TakeLane`s and playing one, each take lane an ordered list
  of `Region`s — plus the timeline they sit on: the tempo map, the meter map,
  the markers, the loop and punch spans, which are the **multitrack's** and which no
  two tracks can therefore disagree about. A `Region` is **one object**, its
  span on the timeline (position, length, fades, layer, mute) with a typed
  `Content` for what fills it — a window onto a source with its playrate and the
  arguments of its own evaluation, or a **composite** carrying the general tree
  unchanged. A model could split that into a slot and the takes that fill it;
  we do not, because a track holding several take lanes is already the comping
  mechanism. The timebases are types
  (`timebase::Second`, `Beat`, `TimelineFrame`, `ContentFrame`, `ContentBeat`)
  with no conversion between them. **The multitrack is placed in `Second`s** —
  physical time, the way the server and the clients measure — so a region, a
  fade, a curve point, a marker and a span cross to frames by the rate alone,
  and nothing that plans or draws a multitrack takes a tempo. `Beat` belongs to
  the structures organized by tempo and meter that the document holds: the
  tempo and meter maps (which a ruler and a snap read, and which move nothing)
  and a node's own time. A multitrack written before this, in beats (format 2), is
  migrated on reading by `file::migrate`.
- **A window is onto samples or onto a node, and the second is why
  `Document::content` exists.** The rule above holds for contents the document
  does not carry — samples live outside it, so two windows are two references
  and nothing is copied. It does not hold for contents whose parts are *nodes*:
  a timeline of notes carries its notes inside the node, so cutting one in two
  and writing both halves writes the notes twice, with the same ids in each,
  which is the divergence that bullet refuses. `SegmentSource` therefore has a
  second shape — `{"node": id}` — and the node it names lives in
  **`Document::content`**, beside the tree rather than in it: the tree is
  *placement*, content is what placements read, and both are one id space so a
  window and an intent name a node the same way. It is the arrangement's own
  answer to what a multitrack's source table does for samples, and it is empty (and
  unwritten) in every document that shares nothing. The clients' half of the rule is
  one line: **a timeline more than one element holds is written as content and
  each reader as a window naming it**, and one a single element holds is written
  exactly as before — the table is for sharing, not for tracks. Reading gives
  every window over one node the same object, which is what makes a reopened cut
  behave like the cut that made it.
- **A multitrack's window is onto a source and nothing else.** The bullet above
  is the general tree's, whose document holds content for a window to read. A
  multitrack holds none: what a region reads is in its file's source table
  — a recording, a buffer, a sequence of notes — so a region's window is a type
  of its own (`multitrack::Window`, over a `SourceRef`) and not the tree's
  `SegmentRef`. A region never places a tree and never reads a node of one: the
  general tree and the multitrack are two models a file carries side by
  side. A `composite` fill and a window onto a node, which the multitrack once
  held, are read as fills this build does not know — carried whole, drawn as a
  named box, played by nothing — so a multitrack that wrote either still opens.
- **An id names one node, and the door checks it.** An intent addresses a node
  by its id, so an id that names two *different* nodes is applied to whichever
  the lookup reaches first while the sender's own index keeps the other — one
  gesture, two destinations. `Document::duplicate_id` runs on deserialization,
  which is the one point every writer passes through. A repeated id whose nodes
  are **identical** is carried rather than refused: that is one element placed
  twice, which is ambiguous and consistent, and what an id identifies there is
  an open question the check must not settle (see [Design
  decisions](decisions.md)).
- **A node has a name, and a set carries its writer's restrictions.** The name
  is a referenceable label and not a second identity (the server's own rule for
  a group's name), so a reopened multitrack can still label its tracks. And there is
  one set kind: a multitrack's track is a set *with the restrictions of a view*,
  and those restrictions ride in the set's opaque `config` — carried, never
  read — rather than becoming a variant of the tree.
- **One document, held, and both directions of the history are projections.**
  An editor opens one `Document` for the multitrack's life and applies every
  edit to it, so a gesture costs the edit rather than the document (107 ms →
  0.020 ms on a 10240-event multitrack). Undo *and* redo hand back the intents they
  applied (`undone` / `redone`), so a client projects both the same way and
  never adopts a whole document to find what moved. The price is that a script
  editing the arrangement behind an open editor must say so — `Editor.refresh()`
  — instead of being absorbed by a rebuild that used to happen per gesture.
- **An intent is absolute, and applying one happens in exactly one place.** An
  edit states the resulting value, never an increment, which makes it idempotent
  and makes replay unnecessary. `intent::apply` is the only implementation of
  what an edit does; a client hands over the document and the intent and gets
  back the new document plus an outcome, rather than applying and then
  reporting.
- **Two counters, and staleness is detected rather than rebased.** The document
  carries a monotonic version and each source its own generation; an edit names
  the state it was made against (`Against`), and one made against a superseded
  state is refused with the value that holds. Merging is deliberately not done:
  an edit-back payload is absolute *and* whole, so applying a stale one drops
  whatever arrived in between.

Undo is two modules, and the split is the interesting part. **`history` is the
pile, and it knows no vocabulary at all** — not even the arrangement's. One
`History` is one *editing context*: the structures registered in it, one ordered
list of entries over them, and one cursor. That is what lets it serve the three
shapes an editor actually has — a structure the client built with no multitrack
behind it (a curve, a buffer, a roll) has a working undo with no `Document`
anywhere; an application composing several editable views registers them all in
one history, and the interleaved order its undo walks *is* the list; and two
views of one structure are two views of one history, which is the arrangement
the whole module exists to make the only expressible one. An entry's payload is
therefore an `Opaque` and each of its legs names its structure, so a caller
routes what comes back to whatever reads that vocabulary. What decides what
shares a history is which history a structure was registered in, never which
view is looking at it: a structure belongs to exactly one, and a history refuses
an entry naming an identity it did not mint.

The alternative — a pile per structure, and a view filtering one shared order
down to what it shows — is *selective undo*, and it writes states nobody was in.

**One gesture may be one entry over several structures**, applied in order and
inverted in reverse, atomically: a leg that refuses puts back the legs that
already landed and records nothing, because a transaction that half unwinds is
the failure atomicity exists to prevent. And three things a history says rather
than pretends. An act with **no inverse** — a normalize whose old samples nobody
kept — is recorded, marked, and walked past in *both* directions, with the walk
naming it: a hole that announces itself is what lets a person understand why an
undo did not go where they expected. **Deleting** a structure invalidates the
entries that name it and defers the free, since undoing a deletion has to be able
to give the data back; the history says when the last entry holding it has
retired, and the rule a person meets is that undoing a deletion returns the data,
not its history. And the **save mark** is the pile's, because a save is an event
of the whole editing context: crossing it backwards is allowed and announced,
crossing forward returns to clean, and editing from before it truncates the redo
— at which point the saved state stops being reachable at all, which is the case
the warning earns its place for.

**`log` is that pile's arrangement-shaped face**: a `Log` is a `History` with one
structure in it, stating its halves as `Intent`s. It sits here rather than in the
host for the reason the host kept fighting: a view's log sees only the gestures
that view made, so a script, a second editor or a re-render leaves it describing
a document that moved on. Its one asymmetry is worth knowing before you read it —
**going back is always data** (undoing a normalize is the old samples, and no
algorithm reconstructs them) while **going forward need not be**, since a
deterministic operation can store its parameters and be re-run. That is only
possible with the log beside the document, because the owner has the algorithm
and the host never did. Bulk payloads leave through a `Spill` store behind a
trait (memory in a page, a temporary directory natively), content-addressed so an
undo/redo pair naming the same span holds one copy.

**A domain is a vocabulary plus how it inverts**, and there are four:
`log::Tree` (the arrangement), `points` (a break-point curve), `samples` (a span
of one channel) and `events` (a timeline). Each implements `history::Editable`
— apply a payload, and state what the payload's inverse would be, read *before*
anything lands — and each decides as little as it can: `points` fixes no
interpolation shape, `samples` no rate, `events` nothing about what an event is,
because the only thing a domain owes the seam is how an edit inverts. `samples`
is the one that holds nothing: it is a **borrowed view** over whoever owns the
memory, so the crate does the arithmetic of a strided span without ever carrying
a second copy of a take.

The two that came after the curve are what a destructive edit and a bare roll
needed. `Intent::WriteSamples` names a *node*, so writing samples used to require
a document to hold one, and what it applies is only a **generation bump** — the
document describes where samples are and never what they hold — so the
destructive edit had no inverse anywhere. A stroke over a placed take is now one
entry with a leg in each: the tree's, saying the samples moved, and the samples'
own, saying what they hold and what they held.

What no vocabulary can be left to spell twice is the **coalesce key** — "the same
thing done the same way" is a sentence *in* a vocabulary, so the pile cannot
compute it and a caller recording its own entry has to state it. `domain` is that
table: the domain names in one place and `domain::coalesce_key(domain, payload)`
answering for any of them, reached across both seams
(`clausters_domain_coalesce_key`, `domainCoalesceKey`) so neither client writes a
rule of its own. A domain the crate does not speak answers nothing, which is also
what catches a misspelled name that `register` would otherwise take in silence.

The wire the crate never touches is `docs/gui-protocol.md`: the host produces
intents from gestures and draws what comes back, and the crate knows no widget.
What joins them is the intent vocabulary, which both depend on and neither owns.

### The projections: what a structure owes its endpoints

`crates/clausters-editing` sits over the document and answers the questions the
three endpoints ask about one structure: **the props a host draws it with**, the
payloads an edit becomes, and the operations that make a server sound it. One
implementation of each, bound by every client through the same two doors the
core and the document use, and linked directly by a `standalone` host.

It is a crate rather than a module of `clausters-document` because of that
crate's own rule: **the wire stays out of it.** The document defines intents and
outcomes and does not encode them, and a projection's answer is exactly an
encoding — the props of a `/gui_*` message, the arguments of an OSC one. And it
is not `clausters-core` either, because the projections that follow are over the
document's types and the core does not depend on the document. The numeric and
drawing *rules* stay in the core and are asked rather than restated: the axis a
curve is drawn against is `clausters_core::math::envshape::curve_axis`, and the
projection is the step after it, assembling that answer into the payload an
endpoint reads.

**The edit ingestion is one door for every domain.** A host reports a gesture
the same way whatever it is over — a tag and a flat list of values — so what
reads one is one call, `clausters_editing_intake` / `editingIntake`, with the
structure's vocabulary named as the `domain`. What comes back is the payloads
the gesture is, what an undo menu calls it, and — where there is one — the
inverse the gesture carried or the sentence saying why it cannot be written.
Three things about one report, off one reading, because reading it three times is
how they come to be three answers. A domain nobody answers for comes back empty:
**a fifth vocabulary has nowhere to grow**, which is the point of the door being
one.

What a client still owns on this side is the wire's own framing — a stroke's
little-endian blob is a `memoryview` in one and an `ArrayBuffer` in the other —
and `apply_payload`, writing an applied payload back onto its own objects. Those are
the two halves that are genuinely per-language; everything between them is the
crate's.

**Playing a multitrack is one object, and it sends nothing.**
`clausters_editing::playback::MultitrackPlayback` holds a multitrack's instance (the
difference between what a server holds and what the multitrack says), its applier
(every operation as the messages it is, allocating from the endpoint's
`IdSpaces`) and its transport: the tempo a multitrack that states none is read at
(`DEFAULT_BPM`), the sample a beat is when the transport is located, what play,
pause, stop and cue send, and the zeroed meters of a paused multitrack. Every verb
answers **steps** — a message, a `/done` the rest waits for, a barrier, or an
offline render into a file (`Step::Render`, the score the endpoint renders on
an offline instance of its own: a `--nrt` process from Python, a Worker of the
render's own in a page, and refused by a standalone host for now) — and the
endpoint sends them and waits where they say. The multitrack application holds
it over the engine it plays on (`EngineMedium`, in `clausters-app-engine`), which
carries an op out as a command rather than a message; the clients hold it through `clausters_editing_playback_*` / `MultitrackPlayback`, behind
their own `Playback`. So a session edited with no script behind it and a multitrack
edited from a script are played by the same program, and the only thing each
endpoint writes is its socket.

**The audio editor is played the same way, over defs of its own.**
`clausters_core::graphs::audio_editor` is its node system, kept apart from the
multitrack's (`ae` against `mt`): an `ae.play` graph per open file — one
`ae.reader` per channel onto a private bus, whose window is the take (a gate on
`span`, so past the end the output is exactly zero), and a pass onto the
editor's bus — and one `ae.output` reading that bus, which meters it onto
control buses and sends it to the hardware through a declick (`TransportFade`).
`clausters_editing::audio_playback::AudioEditorPlayback` makes them with the
same applier: an editor group that **follows** the editor's own transport
(one it takes from the endpoint's id spaces, never the multitrack's), a group
inside it that the transport **governs** and holds the files, and the output after it, so a stop
freezes the readers and not the meter or the declick. The transport is given a
ramp (`/transport_fade`), which is what lets the declick run across a stop.
Every file but the one in focus is paused with `/node_run`, and the editor's bus
reaches both graphs as port values, since a graph instantiated at the top has no
parent to hand it one. **A selection redrawn while a take loops is the
playback's to follow** (`AudioEditorPlayback::follow`): the editor answers every
move of the sweep with the span and the locate it is let go with as the moment
to put the head on the span's start — a transport past its loop's end runs on
and never wraps — and the playback acts only for the file in focus, rolling, on
a pass that loops. In a window its owner plays, the host's own sweep leaves the
monitor's transport alone.

**The instance projection is the one with memory, and it is a reconciler.** The
other two are functions of a structure alone; this one is a function of the
structure *and* of what a server already holds, because a multitrack plays itself
from the transport and the nodes have to stay. `Instance` holds what was made of
the last plan and answers the **difference** as a list of operations — send this
def, add this slot, set these ports, free that node. It opens no socket, awaits
nothing and allocates nothing, which is what makes it testable with no server in
the room, identical under NRT, and usable by a standalone host.

An operation names what it acts on by a **handle** — a string minted from the
document's own ids — and never by a node id, a bus index or a buffer number:
those are a running session's facts, and allocating them is the client's. That
is React's host config with the names changed, and it leaves a client with
exactly three things: a socket, an allocator, and one table from handle to
whatever it made.

**The conversation is the fourth, and it is not a projection of a structure at
all.** It is the *protocol* every editor speaks, whatever it edits: a host draws
what a hand did and reports it, the owner reads the report, checks it against
the version it was made on, applies it, and answers. `conversation_read` says
what kind of turn a message is — a close, a history step, an edit made against a
picture that is gone, or an edit to route — and `conversation_answer` says what
to send back. Two pure functions, because the whole state this protocol has is
**two integers**: the floor, and the version the last answered event left
behind.

The floor is the whole of the staleness rule. A host stamps every event with the
version it was last told, and it is told only when an acknowledgement reaches
it — a round trip a hand outruns — so an edit naming a version the owner has
already moved past is *the ordinary case*, not a collision. What is not ordinary
is the data moving by a route the host never saw, and the floor is what records
that: it rises when the version moved without an event moving it, and nothing
else moves it.

What crosses is the **envelope and never the payload**: what a report means is
the edit ingestion's and already crosses once, so a drag reporting a thousand
boxes costs the decision nothing.

The line it does not cross is the one the whole layering rests on, and the
instance projection bends it exactly once: **a projection is a function.** The
first two keep nothing. The third keeps what a server holds, which is not view
state and not the model — it is the third endpoint's own, and there is nowhere
else for it to live. It keeps nothing. Where a picture's own state
lives — the axis a view settled on, the zoom, the selection — is the endpoint's
question, and the answer is that the host owns view state; a projection holding
it would be a fourth place for it to live. The track that fills the crate out is
`crates/clausters-document/PLAN.md`, "The projections: one implementation per
question, whoever asks it".

### The applications: what an editor opens

`crates/clausters-app-engine` is **the engine an editing application holds**:
the server's engine served by the server's own loop, taken as a library
(`OscServer::embedded`), so a client that reaches the engine and the
application share one translator, one mirror of the node tree, one set of
transports and lanes and one collection of what the engine hands back. The
application speaks to it with built commands through the engine's FIFO and
never with OSC: `AppEngine` holds that server, whose translator's typed
doors build the commands (`CmdTranslator::new_synth`, `new_graph`,
`add_slot`, `set_node`, `define_synth`, ...; the OSC commands decode their
arguments and call the same doors), and, with `realtime`, the device; it
tells the server what its commands moved of a transport (`observe_sent`),
and `pump` is one turn of the server's loop on the application's turn,
after which it takes what the engine handed back for it (a cue over, a
transport stopped on its end mark, its own lanes' spent entries, a client's
roll or stop of a transport, the groups at the top of the tree a client's
free reached: `take_handed`). The last two are how an application learns
what a client did to it, a panic above all: `Editing::recover` asks each
playback's medium whether it lost a node (`Medium::lost`), and the one that
did is cleared and made again. **Its defs are the store's**
(`AppEngine::keep_defs`, over the folders of the host's project): the engine
restores them as a server does, without the MIDI bindings and the boot graphs,
and a play looks its lanes' defs up again as it starts
(`OscServer::refresh_defs`), reading the ones whose record moved. A play that
needs a Faust def still being compiled waits for it as it waits for a cue
(`Hold`), and the names nobody has go to the window's status line
(`Editing::unfound`). An application's own defs are marked as such
(`own_def`), so no record is read over them. The applications allocate from their half of the engine's
ids (`APPS_SHARE`), and a client of the engine from the other
(`CLIENT_SHARE`). `EngineMedium` is a playback's
medium over it (`clausters_editing::apply::Medium`, whose other implementation
is the OSC `Applier`): a playback written once answers ops, and this carries
them out at once, so it answers no steps. Both keep what an instance's
handles became in the same table (`clausters_editing::apply::Handles`), and
differ only in what an op becomes. It is the first piece of the apps
plan's second turn ("an editing application holds its engine"). **The
application reads its takes** (`take`): a `ReadList` is a take's tree of
parts as the editor holds it (`parts::FileList`) over its files' layouts, a
part placed as the core's `PartSpan` where a read descends to it, so a read
from any frame costs the tree's height; at a rate other than its files' a
node's frames are counted once and kept by its identity (`take::Counts`,
held by the engine across the takes an edit hands it). A `TakeFeed` is a mono
fed stream per channel (`dsp::fed`) with one thread
of the application rendering the list into them as each reader asks, through
`pcm::Reader` and `PartSpan::read_with`; `TakeFeed::set` puts an edited list
in place and the readers fade into it. **Where other nodes come to play a part
of what plays** (`HeldTake::lands_on`: a region given its first effect, or its
last one gone, a track of another width) the take is read ahead into rings of
its own from where the transport is (`TakeFeed::ahead`, `fed::ReadAhead`), and
what the application asks next waits behind it (`Hold::Takes`), so the nodes and
what they read change on one sample with nothing missing. `AppEngine::install_take` puts the
streams in the pool, and `AudioEditorPlayback::sync_streams` points each
channel's reader at its own. No list, stitch or file is in the engine.
**The audio editor's coordinator plays on it** (`held`): an editing context
told `Editing::hold_engine` asks the engine it holds
(`clausters_apps::editing::held::HeldEngine`, which `held::Readers` answers) for
its playback's medium, hands it each file's take as a `HeldTake` under the
reader it names it by (the file's identity; a multitrack's track would be
another reader), with its tree by reference, the rate it is read at and the
revision it is of, and plays
the buffers it answers, and asks it whether a transport rolls instead of awaiting a client.
The editor stitches nothing then, and after each step of a run the files
whose revision moved are handed over again. **A play waits for its cue**:
`AppEngine::push` sends a transport's cue and holds what follows it, pushed
with it or after it, until `pump` takes the cue's `Garbage::TransportCued`,
as a client waits for the cue's `/done` before it rolls a server's
transport; so the first frame a play sounds is the frame it starts on.
**The runs are carried in the application** (`app::App`): each action of
a member is driven by the context (`Editing::start`, which hands an audio
member's to its coordinator) and the application does what the context asks
of it (`editing::Caller`), renders and moves included (`steps::carry`, the
core's offline render in a thread of the application's, resumed by
`App::landed` in whichever order they land),
a file's header probed, a history step carried and a copy published through
the context's clipboard exchange, and only the window's effects come back.
**The GUI host owns the audio editor** (`host::audio_editor`, natively and
in a cross-origin isolated page): `Host::open_audio` starts the application
on a thread of its own (`host::audio_app`), which makes its `AppEngine` the
first time, on the machine's output or, in a page, with its processing half
in an AudioWorklet over the memory the page shares (`host::web::apps_engine`).
**The engine is booted again in place** when what it runs with is changed
(`App::reopen`): the playbacks are cleared, the device closes the engine, opens
another over the same segment with its clock at the same second, and the server
goes on with it (`OscServer::change_engine`), its defs loaded into it, its
buffers and its clients kept; then every playback is made again at the new rate
and located where it was. `AppEngine` is the same object throughout, so nobody
who holds it is told, and a device that refuses is given back the
configuration it had.
The host numbers the editor's window with ids of its own and hands its
gestures to that thread, which answers with what the window draws; the
thread wakes the front's loop when it has said something (`Host::set_app_wake`),
and the answers are applied in `Host::take_effects`. Its renders run on
threads of their own, which in a page serve their file streams through
`clausters_core::platform::files` (`server::render`). The window's meters and
play cursor read the engine the application holds, not a server's segment:
a window may have a bus source of its own (`Host::source_of`, an
`EngineReading` the engine's handle hands out), which its tick and its
frame both read, by one rule written once for both fronts
(`host::front::window`, `window_source`: the window's own source at its
rate, the front's bus otherwise; so what an element reads only while it
draws, as a track header's meter does, reads the same engine as what it
reads on the tick), and which `Host::head_clocks` reads, with each
source's counters glided apart; a page subscribes no stream and polls no counter of the server for
such a window. `clausters-gui --audio [file]` opens it with nobody behind it.

`crates/clausters-apps` sits over the projections and holds the **applications**
the project is built around — the multitrack editor today, the audio and score
editors after it. A projection is a function of one structure; an application is
what puts a structure beside the controls that act on it, and what each thing a
hand does in that window is answered with.

**An application draws nothing.** It speaks the GUI protocol like any client: a
window is a GuiDef, a correction is props, and the host draws them and reports
the gestures back. That is what lets one application run in three places — a
script and a page bind it (`clausters_apps_*` / `apps*`) and carry its answers
over their socket, and a standalone host links it and hands its answers to
itself. It never depends on the host, because a client cannot link a renderer.

What it composes today is the multitrack editor's window
(`clausters_apps::multitrack::window`): a time ruler above the multitrack on its
own axis, the `multitrack` widget, and — when the multitrack can be heard —
the transport row, whose widgets are addressed by name. The ids are the caller's:
both clients number id-less widgets as they send a window, and a host composing
one for itself numbers the row through `Transport::Numbered`. A script's own
widgets are appended by the client, since a widget over a live source keeps a
binding no JSON carries.

The **window a take is drawn in** is `clausters_apps::samples`: one `waveform`
over a server buffer on a time ruler, with the catalogue's three-gesture plan,
the visual layers its picture stacks (checked by `clausters_apps::view::layers`), a
label from the take's name or its buffer, and `reload` as the correction a change
from the other side answers with. The turn's words — `Kind`, `Leg`, `Record`,
`Event` — are the applications' own and live in `clausters_apps::turn`.

The audio application owns its visual stack in `clausters_apps::view::layers`. The View menu presets and both clients' layer methods call the same Rust verbs. Each result carries the canonical stack and an ordinary `Outcome` correction of the signal element's existing `layers` prop; clients apply that answer rather than constructing a second correction. The host retains tolerant parsing for forward-compatible GuiDefs, while authored application stacks use the shared strict validator and refuse conflicting axis domains.

The **audio editor** is the second application (`clausters_apps::audio`), and
what it opens is a file -- read where it is -- or a server buffer, which the open
writes to the editor's working folder (`/buffer_write`); nothing it was handed is
written but by a save. The take is a list of parts over immutable files
(`clausters_document::parts`, the arithmetic a multitrack's join is minted with
too), the files in a table of the editor's own (`audio::editor::sources`: path,
shape, peaks, and whether the file is a render) keyed by a hash of the path.
**The list is held as a tree whose nodes are shared** (`parts::Tree`, a
balanced tree of parts): a span, a paste and a cut make the nodes on the paths
to their seams and share the rest, so a copy pasted many times is the same
nodes many times, and an edit costs the tree's height rather than its parts.
What holds a take holds a reference to it: a copy is kept by the application
and its clipboard document names it by number (`HeldCopy`), a history entry
names the take before and after by number (`audio::shared`, let go of when the
history lets go of the entry, as it lets go of a render), and the window is
handed the tree itself (below). What is kept by number is the editing
context's (`audio::shared::Shared`, one per context and handed to each audio
editor it holds), so it goes with the context and a member that leaves lets
go of what only it named. A cut is a new list and a copy is the span's
tree; a paste of a block, a mix, a pencil stroke, a gain apply and a reverse each are an
**offline render** (`Step::Render`, scored by `audio::renders`) into a new file of
the working folder, which reads the list through the application's reader of
takes (fed into `TransportDiskIn`) and whose output the application measures
as it writes it (`clausters_core::analysis::peaks::measure`), so a file a history entry
names is never written again. A file opened without peaks is measured once by
reading it in blocks (`Step::Measure`), into the
working folder, and its peaks go with its renders when it closes. The working
folder is the host's (`clausters_gui::host::workspace`): under the user's cache, on
disk, since a render of hours is tens of gigabytes and the temporary directory
is memory on many machines; held by a lock file beside it while its session
lives, removed when it ends, and swept by the next editor to open where the
process was killed. The folder is the application's, so it is the GUI host's
wherever the host runs: in a page it is a folder of the origin's storage held
by a Web Lock (`clausters_gui::host::workspace`'s page side, through the file
layer), swept when no tab holds it. A sweep spares a folder with something
unsaved kept in it, and every folder such a record names (`host::kept`). A batch that fails deletes the renders it had written
there (the editor's `scratch` verb names which are its own). A turn answers the renders over the new list, which the
application's own reader feeds its engine, and the window draws the list itself, from its
files (`segments`): the application hands the host its tree with the answer
that names it (`FromApp::Lists`, `host::disk::receive`), and the host composes
a column from the nodes the column holds whole, each one's summary kept by the
node's identity, so a picture costs its columns and not the take's parts. The editing context gives back what nothing reaches: after
every turn and step, the renders no entry, no member and no clipboard names, as
files to delete (`Freed::files`). A save renders the list into its target; over
a file a list reads, the render lands in the working folder and takes the
file's place, the file kept in the folder (`Step::Replace`), and every take of
the context that reads it, by the file's id, names it where it is kept
(`audio::shared::Shared::moved`, `AudioEditor::follow_moves`) -- and the file is
held until the save lands, while a save elsewhere lets edits go on. What the
rest of the context has of the files on disk is asked before each save
(`Editing::elsewhere`).

The edited take is `parts::Take`: parts plus the same `Automation<Second>`
a region holds. The gain body's props and intake use `clausters_editing::points`;
its edits use `SetAutomation` and snapshots include both parts and curves.
`Editing::act` records a scripted edit through the same history as a gesture.
Apply renders the list through the curve (`renders::gain`, an `EnvGen` over the
shared envelope shapes) into a new file and resets the curve to unity in one
entry. No samples enter the history.

**The process in hand** (`audio::editor::in_hand`) is the curve or the
processes' list, whichever has its panel shown, with one head and one Apply.
It is heard before it is applied, and neither way writes anything: the curve
by the application's own reading of the take (`HeldTake::gain`, multiplied in
`ReadList` as `nodes::values_over` reads it), the list by the chain a track
has (`mixer::with_effects` over the play graph's `dry`), which
`AudioEditorPlayback::set_chain` reconciles with the multitrack's
`Instance::chain` and `fit_chain`. The coordinator brings both up to date
wherever a run stops (`coordinator::hearing`).

**The editor's turns are here too** (`clausters_apps::multitrack::editor`). One
`MultitrackEditor` holds one view's end of the conversation with the host and
answers every message as an `Outcome`: the gesture read and applied with the
inverse read before it lands, the acknowledgement with its corrections and its
reason, the entry to record, a source the edit minted, where the cursor was
placed, a box that was entered, and what the transport is asked to do — the
transport row's buttons and the window's space bar are the editor's, so a click,
a key and a script's `toggle` are one path. It answers rather than performs what
belongs to a running system: the editing context records the entry in the one
history it holds, and a client or the host makes the minted source and sends the
transport's steps. Each subject is a module under it: how an edit lands and
what the window is corrected with is `landing`, which verb or edit a gesture is
`gestures`, the multitrack held `document`, the sources its regions read
`sources`, the window's files `files`, and what it draws `picture`. The
application the GUI host holds opens it as a member of
an editing context (`clausters_apps::editing`, run by
`clausters_app_engine::app::App`), where a roll opened from a box is a notes
member beside the multitrack, so a box moved and a note edited in its roll undo
in one order; a client is its handler through the application door, and a
script's multitrack reads and edits the member's while the window is open
(`handle`, recorded in the same history).

**An edit of a sequence says what it changed, and is told to the windows that
show it.** What puts one back, and what a redo makes again, is an *amendment*
(`EventsIntent::Amend`, `clausters_document::events::amend`): the events that go
and the ones that stand, each at its place, and of everything beside them what
differs. An edit of a note is an entry of that note, whatever the sequence
holds, and its two directions come with the edit (`Change`), so no client works
out what a redo applies. The edit made, `Editing::sequence_told` corrects every
window over the sequence, whoever made it and by a step of the history as by a
gesture: a roll with the lists that differ from what it was last told or a hand
left it (`NotesEditor::moved`, over `Projection::moved`), a page with what it
says now, a multitrack with the notes of its boxes over it
(`MultitrackEditor::sequence_moved`), and any other window with the version
alone. `Editing::hear_sequence` hands what plays it again: the rolls over it and
the boxes of it, on the plan the multitrack already made. None is drawn whole,
and a script's block, left with `record: false`, is told and heard once, by the
`record` that closes it.

**The page keeps a copy** of what a window holds, since its calls are promises,
and makes a change there before the window does, by the same function; the copy
is read again only where the two may differ. A multitrack says so itself: an
edit is answered with its `version`, which is the copy's where both took the
same edits. A sequence has no version, and its handle is asked `versioned`: the
answer carries the editing context's version before the change and after it
(`{"answer", "from", "version"}`), and a change made on the version the copy is
at leaves both the same (`SequenceHandler.change`,
`clients/web/src/gui/editing/events.ts`). What says nothing of what it left, a
hand's edit or a step, makes the copy read again.

Each multitrack file has an identity of its own, distinct from the window's
binding generation and conversation version, and a window holds one multitrack
file at a time. `DocumentState` groups a multitrack's contents, resolved
takes, joined sources, sequences and file checkpoint. A new multitrack, an open
or a Close file lets the previous one go (`Released`): its undo order is
closed with it, a history leg or a late reply naming it reaches nothing
(`MultitrackEditor::over_document` answers only the multitrack the window holds),
and the window says `released` with its snapshot. Pending operations also
capture the binding generation, so reopening a view cannot accept an earlier
measurement or save reply. A window with no multitrack selects no history.

A client that opened the window is handed the multitrack it was let go of
(`/gui_app_released`), and on close the one the window holds (`/gui_closed`'s
third argument): its source locations, destination and confirmed checkpoint.
After a release the window is the host's own work: it asks before a close
loses it, and its close tells the opener with nothing to hand back. A reopen sends the snapshot through the same
source resolver and typed open operation; local edits made after closing are
preserved. Content comparison ignores monotonic revision counters and event-id
watermarks, while storage preserves those counters.

A window whose document is one file -- a score window's MEI, and a roll's
MIDI or MEI file when the host holds it alone -- goes through the same
runtime, written once for both (`clausters_apps::file`, its runs in the
editing context's `file_runs`): a Save stores one prepared revision and
confirms it, so a pending close or Close file waits for the store and goes
only over what it wrote; a replacement in the meantime is not confirmed as
that file. New, Open and Close file change which document the window holds, by
the rule a window's multitrack changes by (`closing::change_file`): no
entry of a history, the old document's order gone, what would be lost asked
about first. What is each editor's is said through `file::FileWindow`: how
its document is written to its file and read from one (the roll's by its
format, `notes::file`), and which form asks where. A store carries bytes, so a
MIDI file is written as one. A script's `Score.load(mei)` is an edit.

The **score editor** (`clausters_apps::score`, behind the crate's `notation`
feature) opens a symbolic score and edits it **in place**: what it holds is the
core's `Score` over `AnyEngraver` — any engraver behind a box, so the score a
script opened natively, the one a page opened over wasm and the one a
standalone host read itself are one type, and the crate links no engraver. Its
window is the page in a scroll over a status line; a gesture on the page (a
press, a pitch drag, a press on empty staff) and a **verb** a client calls over
the selection (`score::verbs`: a move, a length, a mark, a voice, a spanner, a
transformation over the measures it covers)
are each read into model operations, applied to the shared score and recorded
with the MEI before them as the inverse — a state, which a step loads back
whole. A verb crosses through the context's `act`, which records it as a
gesture is recorded. **The menu bar is the application's**
(`score::menu`): the window's `menu` value, whose entries that edit carry the
editor's verb itself as their verb, so a pick is read by the same code a
client's method call is; what is the window's own (the layout, entry, the value
in hand, a step of the history) is a word, and the bar is sent again whenever
the state it shows moved. **The toolbar is the application's too**
(`score::tools`): a row of the host's light controls, named by the crate and
numbered by whoever opens the window, as every widget id is. A tool that holds
state reports its value and one that acts reports a click, and both are read
into the same verbs; the *input state* they set -- the value, its dot, a rest,
an armed accidental -- is the editor's, so a press on the page writes it
whichever client is driving. **A tool is drawn with the engraver's symbol.**
The engraver has no door that hands a glyph out, but it draws any codepoint
asked of it as a notehead, so `Score::outlines` engraves a *specimen*
(`notation::specimen`: one note per codepoint) and reads the glyph table every
page carries, then puts the document back -- the same call under the native
engraver and the wasm one. The window carries those outlines as its `glyphs`,
and the host's font module draws a character that has one as a shape on the
line, stepping by its own width (`font::outline`), which is all an icon ever
was there. **What the engraver's face does not hold, the crate draws**
(`score::icons`): a slur and a tie are curves the engraver computes, a barline
a line it rules, and a face may leave out glyphs the standard has, so the
table is *completed* before the window carries it -- each drawing an outline
in the same form, under SMuFL's codepoint where the standard names the symbol
(a face that has it wins) and under one of the editor's own, in a private
plane, where it names none. A drawing that reuses a glyph (a grace note is the
face's eighth, smaller) is written from that glyph's outline. A tool sets the
size its symbol is drawn at as its `text_size`. **A
dialog is in the window from the start** (`score::dialogs`): an editor answers
with props, never with nodes, so the three forms -- the page's text, a
transformation's parameter, the margins and the staff -- are each a dialog
held closed beside the window's contents, out of its flow, and opening one
is its `open` set with its fields corrected to what the score holds. A
field reports its text as it is typed and the editor keeps it
(`editor/forms.rs`); nothing reaches the score until `OK`, which is one entry
of the history however many fields changed, and a form that cannot be read
stays up and says why. **The palettes are what can be written**
(`score::palettes`): a column beside the page, one folding group to a kind of
element -- under the names MEI gives them, since the elements are the
engraver's and the model is ours -- where an entry is a verb over the
selection and its tip the element in a sentence. Only what the model holds
has an entry, and the column is a `plane` that flows its groups, so it
scrolls when they are taller than the window. The three sets of ids a caller
numbers -- tools, dialogs,
palette entries -- are one `score::Chrome`, and whatever is left empty in it
is chrome the window does not have.

**What an event says about its page is one table.** The notation keys are
`clausters_core::events::event::notation::KEYS`: each key with what it holds, its unit
and which way it is read, reserved so none reaches a synth, crossed to every
client by one symbol and pinned to each client's own list by a test. Two are
the written form of something the event also sounds -- `pitches` against
`midinote`, `value` against `dur` -- and the table says which is the source; an
event that states no sounding pitch sounds the first it is written with, in the
render and in each client's own reading alike. What is not any note's -- the
grid, the key, the clefs, the page, and whatever has two ends -- is the
sequence's `notation` section (`clausters_document::events::EventSequence`),
kept as it was written and read by nothing a sequence does.

**A score is rendered into a sequence in one place**
(`clausters_document::events::score::render`, behind the crate's `notation`
feature): the interpreter's notes as events that keep their notation keys, a
channel to a voice, and the section above. The interpreter also reads a
staff's dynamics and hairpins **as a function of time**
(`notation::levels`), which the render writes as a controller lane per
channel -- the curve's three scopes being the note's own (nothing in the model
yields one yet), a channel's, and a **group** of channels, which is the same
lane on each channel of a staff with several voices, each naming the group in
its target so that everything that plays a lane by its channel needs to learn
nothing. Both clients' `to_timeline` and `to_sequence` are this render, and a
score's `render_events` is `to_sequence` of its sheet.

**And a sequence is read into a score in one place too**
(`clausters_document::events::transcription::read`), which decides only what
the events do not say: an event's notation keys are written as they say, and
the section above — which the render fills with the staves as they are
written, what has two ends and what stands at a point by event id, the rests
as they are written, and the marks no key says — makes a rendered score read back as it was written.
Everything else is a rule there rather than in a client: an onset snapped to
its beat's grid, a staff to a channel (one staff to an MPE zone, where a
channel is a note's) or, where the sequence states its parts, to its part's
staves by the channels the part is played on, a voice found where notes
overlap (as many a staff as the part writes) or, for a part written with
ties, one voice of chords cut and tied where a note starts or ends, a number spelled by
the key on the line of fifths, a level read back as a dynamic or a hairpin
where a curve is made of steps and straight ramps. The sequence is never
changed by it — how finely it is read is the `Transcription` that crosses
with it — and both clients' `sheet_from_events` and `Score.from_events` are
this reading. What a sequence is as plain data (`events::rows`: rows by the
keys chosen, a line played back to back, the sequence in parts by voice,
staff or channel, and the MIDI specification that says what it holds) is in
the same crate, behind the door a sequence already had.

**A sequence is edited on its page without becoming a score.** The score
editor opened over a sequence (`clausters_apps::score::editor::ScoreEditor::over`)
loads its score with the reading and joins the editing context **under the
sequence's key**, so it is one structure in the order with every roll over
it. An edit of the page is written back by
`clausters_document::events::writeback::write_back` — the page rendered
before the edit and after it, compared item by item, and only the difference
applied to the sequence's own events — and recorded as an edit of the
sequence, put back by restoring it. The score is derived state there: it is
the reading of the sequence, made again after each of the page's own edits and
when the sequence has changed under it, which every verb of the editor checks
before it answers. An item that stands where one did before keeps its id
(`Transcribed::numbered_as`), so a selection holds. What the
sequence sounds can also be written again whole from what it says
(`clausters_document::events::realize`, the `Realize` edit): the page read,
rendered, and each note's held length, level and joins, and the curves of its
lines, taken from its render, with what is written left as it is.

**A roll shows its sequence's page the same way**
(`clausters_apps::notes::editor`, its `mode` module). In notation mode the
sequence is read into its page (`EventSequence::notated`), the gesture is read
and made on that, and `EventSequence::page_edited` writes the difference back
with the same comparison; one whose notes all stand where they are written
(`EventSequence::stands_written`) is its own page and is edited directly. The
pages read are kept by the sequence they are of, so a frame reads none.

**The chrome is optional, and it is absent rather than hidden.** A standalone
host opens the window whole, since with no holder beside it the window is the
only way to reach what the editor does. A client has the handle, and may open
the editor *bare* (`"chrome": false` in the open request,
`ScoreEditor::set_bare`): the crate then names no tool, no palette entry and no
dialog for the caller to number, and composes no menu bar — the window is the
page in its scroll over the status line, so none of the rest is engraved for,
sent or corrected. The status line stays because it is where a verb a client
called says why it was refused: no gesture asked for it, so the host has no
edit of its own to say the reason on. The window's `keys` are not chrome: they are bindings of the
host's key table in the scopes the window names, so every key verb is still
the editor's -- and the scopes themselves, their default chords and their
words, ride the window's `verbs` whether it is bare or whole
(`score::keys`), so F1 lists them in either. The switch is in the crate
because the composition is; a client passes one option through and adds
nothing of its own.

**A window is closed by one rule, every application's** (`closing`). Whether a
close asks depends only on who holds the work: a client keeps the structure an
editor edits in its own objects, so its window closes at once -- by the close
mark, Escape or a File menu's Close -- and the data stays with the handle, to
save, read or open again; a standalone host's window is the work's only
holder, so it says so when it opens the editor (`asksToClose`), and there a
close with changes not saved asks in the close form the module builds. The
shared turn reads the window's `close` for every editor (`Converse::unsaved`,
`asks_to_close`, `ask_to_close` are what an application adds); the window
carries `ask_close` only where it asks, so the host holds its close mark for
the answer; and every holder -- each client's `Editor`, the standalone host --
frees the window on any editor's `close`. An application with no dialogs of
its own holds the form as a dialog held closed (`closing::held`), which is
how the standalone host's multitrack asks about its file. **A window opened from inside another depends on it**
(`Host::depend`): the outer application governs, so the multitrack's window
takes the rolls opened from it along whichever way it closes, and only the
outer window asks.

**A file is its holder's to read and write.** The score editor never touches
one: a save or an open is a turn whose outcome names the path (`save`,
`open`), and whoever drives the editor -- the native host with the disk, a
client with the disk or a page's own storage -- writes the score's MEI there,
or reads the file and hands its text back as the `open` verb, which is the
edit and one entry of the history. The editor keeps the path a save goes to,
so Ctrl+S, the menu's Save and a client's method are one path.

**The score editor holds no transport either.** A play -- the space bar,
which the window says is its owner's (`plays`), the toolbar's transport or the
menu's -- is a turn whose outcome is the **pass** it asks for: where it starts
(where the selection starts), the stretch a loop repeats, whether it loops.
What plays is the score rendered (`ScoreEditor::rendered`, the door's `render`)
as the interpreter reads it (`notation::performance`: its repeats played out,
its tempo marks its tempo map), and the page's cursor is drawn over the same
reading -- a page written from the model is timed by it rather than by the
engraver's timemap, which knows no repeat; each client plays that sequence with the playback a notes
editor uses -- an event lane on a transport of the server's -- keeps the one
sequence and hands it the next render after every edit, and binds the
window's head clock to that transport so the cursor is drawn from its
position with no message per frame. **The paper is the document's and the layout the
window's** (`notation::layout`): a `PageSetup` — the paper as it is turned, the
margins, the staff — is a field of the sheet, written into the MEI's score
definition, and a `View` is how one window looks at it; the two come to the
engraver as its options through one function, and the editor lays the score
out again only when one of them changed. A page view draws every page one
under another in one display list (`DisplayList::stacked`), so a selection and
a cursor run across a page turn without a widget per page. **The page's text**
(`notation::pagetext`) is the header's fields, each in a cell of the page's
head or foot: written as the score definition's running elements, every block
under an id that names its field (`t-title`), so the page a press lands on says
which text it was and the reader gets every field and its place back. **The
selection is the editor's**: a press names one
element and how it was pressed (alone, with Ctrl, with Shift), and the editor
answers with every element that is now selected — a range in time, a measure
named by the id the emitter gives each staff of it (`m3s1`), an item as every
part it is drawn as — which the page then highlights. **A verb means what the
selection makes it mean** (`score::selection`): what is written beside the
notes — a line between two items, a mark of one, a sign at one — is written
under an id that names it in the model (`a-slur-2-11`, `a-dynamic-n3`;
`notation::attachment_id` reads it back), so a press on a slur selects the slur,
Delete takes it away and not its notes, and a verb that asks for notes reads the
ones it is attached to. The keys of the window's scope act on the selection, and
note entry's own scope, read first while the window is in it, gives the same
keys to the cursor. The score editor is an application of the GUI host's (`host/audio_app.rs`), as
the roll is: its document, its engraver and its playback are there, and a client's
`Score` is a remote handle while a window has it. Natively the host links
libverovio (the `score` feature), and in a page the application's thread asks the
pinned verovio in a worker (`gui/apps-engraver.ts`). The standalone host opens the
same application with `--score`. It plays as a roll does: the score's render on
an event lane of a transport of its own on the application's engine, the page's
cursor bound to that transport.

### The applications' modules and their layers

`clausters-apps` is one crate, so cargo checks nothing between its modules. The applications are modules of it and not crates, because they are composed of components written once and what they share is the larger half; what keeps them apart is an order, and **a module refers only to modules of its own layer or a lower one**. `crates/clausters-checks/tests/apps_layers.rs` reads this table and the crate's source the way the host's check does (below, "The host's modules and their layers"), and fails on a reference that points up, on a module the table does not name and on a row whose module is gone. A test is not read: one that drives an editor through the editing context is how an editor is tested, and it shapes nothing.

| Layer | What it is | Modules |
|---|---|---|
| 0 | the components every window is composed of, a dock's layout kept by names, the presentation every view shares, the list of sound files and the inspector two applications derive theirs from, the fields an inspector of several things held shows, the ids and the gestures of the parameters a window declares, the effects a chain holds and the panel that edits it, what an editor says of its takes, the kinds of file each application opens, what a hand does to a folder's files, the marks a note carries, what a track's header shows, how a view follows the playing cursor, the strip with everything on the time axis, a window's file as it is on disk, the times on its toolbar, the steps a grid is chosen among, the list of a window's history, and the model of a reader's preferences and the window they are chosen in | `ruler`, `times`, `follow`, `overview`, `preferences`, `panels`, `parameters`, `dock_layout`, `turn`, `closing`, `chrome`, `transport`, `forms`, `kinds`, `files`, `file_list`, `inspector`, `fields`, `effects`, `marks`, `track_headers`, `view`, `samples`, `takes`, `on_disk`, `grid`, `history_list`, `tempo_panel` |
| 1 | the runtime an application runs over, and a window whose document is a file | `application`, `file` |
| 2 | the editors another application places inside itself: an envelope, a roll | `points`, `notes` |
| 3 | the applications over one structure | `audio`, `score` |
| 4 | the multitrack, whose boxes are the audio editor's view of a take and the notes editor's roll, and the door a client reads its file's values through | `multitrack`, `values` |
| 5 | the editing context: the one order every application open in it walks, which opens them all and gathers what each declares a reader may prefer, and the quit asked once over all of them | `recovery`, `editing`, `quitting` |

An application that places another's view refers down to it, which is the rule that a view is used and never written again read as an order: the audio editor's envelope is the points editor's, a box of samples is the audio editor's take. What an editor hands the engine the context holds (`takes`) sits at the bottom, so no editor names the context that opened it.

### The application in each client, and the picture the host owns

On the client side an **application** (`clausters.gui.editing.Application` and
its web twin) owns a window set: the host and how it is resolved, the widget-id
space, the socket drain and the wait and close surface. An editor is one
structure bound to a `Domain` and a `View` and owns nothing global. The
acknowledgement stays each view's (`Echo`), because a staleness floor is one
view's end of the conversation, and the undo order is the editing context's
above, reached through the data (`Editing.of`), so two windows over one thing
walk one order.

A widget that draws part of a structure takes an id **named** after what it
draws — the structure's identity, its role and a key — through
`clausters_core::wire::widgetids::WidgetIds`, and keeps it for as long as it is drawn;
a tree built by hand takes an anonymous lease from the same map. That is what the
host **reconciles** a def by (`widget::reconcile`): a `/gui_def` over a tree it
already draws is matched widget to widget — by id wherever a widget moved, by
position for the bodies the wire does not address — and the host's own state
(the window on the axis, the selection, the active layer, what is hidden, and
what an element keeps of its own view through `Element::carry_view`, such as a
multitrack's row heights and scroll) is carried across, with `"data": "keep"` carrying the bulk. So no client keeps a
copy of the picture, and a redraw publishes the widget its edit touched rather
than the window. `docs/decisions.md` records why for each of the three.

### Application state and services: implementation contract

This is the contract every editing application follows, and the record of
who owns each piece of state. It started as an audit of the audio editor
(2026-10-18) and was carried through every application: the audio editor
first, as the reference, then the multitrack, the notes editor, the curve
and the score editor, and last a GuiDef window that is no application at all
(a panel of a synth's controls). The apps plan's application track
(`crates/clausters-apps/PLAN.md`, `X15`-`X27`) holds the milestones; what
the audit found to change is in the git history.

#### Who owns what

Paths are relative to the repository root. A resource owner decides when a
resource is retained or freed; an adapter executing `/buffer_free` is not
thereby that owner. Each row has one owner and one implementation of its
policy; the clients execute effects and project state onto their language
objects, and hold no copy of a rule.

| State or service | Owner | Identity and lifetime |
|---|---|---|
| An application | `clausters_app_engine::app::App` on the GUI host's application thread (`crates/clausters-gui/src/host/audio_app.rs`, `AppKind`: audio, multitrack, roll, score); a curve (`points`) is the one editor a client's context runs, with no engine | One per window; the clients are handlers that reach it through `/gui_app_call` |
| Open audio contents | `AudioFileState` in `crates/clausters-apps/src/audio/editor.rs`: the take as a list over files on disk, its format, target and saved revision | `FileId`, independent of a path, buffer or widget; retained while the application, an external handle or an operation holds it |
| Open files and focus | `AudioFiles`: the ordered files and the focused `FileId` | Switching selects a file; no window, context or service moves |
| A file's presentation | `AudioFileViewState`: cursor, selection, folds, layers, views | Belongs to a window/file binding; transient and outside undo |
| Window and conversation | `AudioWindowState` (widget ids, dialogs, `Conversation`); each other editor its own window state | A rebind advances its binding generation; each view keeps its own acknowledgement |
| Undo orders | `clausters_apps::application::histories::Histories` over `clausters_document::history::History`, selected by `Editing` | One order per editing unit (a file, a multitrack, a symbolic score) unless a caller composes a shared one (`sharedHistory`); a view joins its document's order (`Editing::join_view`) |
| A panel's undo order | `crates/clausters-gui/src/host/panel.rs`, one `History` per window with `history: true`, over the parameters its controls write | The window's lifetime; kept across a redefinition, fresh after `/gui_load` |
| Pending operations | `application::runtime::Runtime<Commit, Outcome>` per application, over the shared `Services` | Operation identity, dependencies, commit and cleanup; a late result addresses its original object |
| The audio coordinator | `clausters_apps::editing::coordinator`, one per audio member | Owns the member's `AudioEditorPlayback` and the transport facts a script and a hand share |
| Resources | `application::resources::Resources`: one graph of sources and retention roots | `ResourceId` = server instance + local id; roots are contents, history, clipboard, playback and pending work |
| Clipboard | The host's `Clip` (`crates/clausters-gui/src/host/clipboard.rs`: the typed document, its blobs, the system-text mirror) and `application::clipboard::Exchange` (publications and pending-reader leases) | One host-wide clipboard; a publication outlives its source window and is scoped to one connection incarnation |
| Actions | `clausters_editing::verbs` (one row per verb: kind, keys, label) and each editor's `actions` reading (`ActionState`), resolved by the host (`crates/clausters-gui/src/host/actions.rs`) | Computed on each call; published as the window's `actions` prop only when it moves |
| File selection and forms | The front lists, `host::files::Chooser` holds the listing, `clausters_apps::forms::Dialogs` the choice | Late listings are refused by ticket |
| Changing a window's document | `clausters_apps::closing` (`change_file`, the save/discard/cancel rule) | Which document a window holds has no history |
| Host interaction and demand | `crates/clausters-gui/src/host` (navigation, focus, gestures, GPU) and `host::activity` | Equivalent in both fronts; demand follows visible consumers and playback |
| Client window set | Python and TypeScript `gui/editing/application`: host resolution, widget-id allocation, event draining | Language and platform adapters only |

An object, an undo context, a window and a server have different identities.
A `FileId` is allocated once per open object and never recycled while an
operation can still name it. A view binding carries that id plus a generation;
a resource reference carries the server-instance identity, connection
generation and resource id. `StructureId` and `MemberId` keep their existing
editing roles; they are not replaced by widget ids. A reconnect does not
validate old leases merely because a server reused the same integer.

The ordinary audio window starts with its own editing context, and every file
it holds -- the first included -- keeps an independent undo order
(`Editing::open_independent`). An explicitly shared context can still span
structures, as `Editing::join` supports, but a caller asks for it
(`sharedHistory`); opening order never selects it. Two views of the same edited
object observe the same contents/history. Separate windows keep their own
navigation, selection and interaction. This clarifies the ordinary-window
rule in [Application behavior](app-behavior.md) without removing explicit
shared contexts.

#### Audio files and window bindings

`AudioEditor` now composes `AudioFileState`, `AudioFileViewState`,
`AudioWindowState` and `AudioFiles`. The active file occupies one slot and the
other file states are indexed by `FileId`; none contains another editor or a
window. Changing focus moves only a file state into the active slot. The
conversation, widget ids, dialogs, scratch configuration and playback
association stay on the window, with no copied list of window fields.

Each file receives an instance-local identity distinct from its display
buffer. The existing JSON `binding` answer carries `id` and `generation`
alongside `display`, and file-list entries use that id. The clients pass the
object id to playback and continue using `display` for the samples. Changing
a buffer or save path cannot change the object's identity. Bindings advance a
generation on focus changes; the editing context also advances its version,
so a gesture from an old file is refused by the existing conversation.
Redraw does not advance the binding generation or recreate file resources.
Window components use the allocator's drawer identity in their names, so two
windows over one object have distinct component ids. File focus keeps those
ids; the context version rejects events from the previous binding. Its
corrections wait until the replacement tree has been published, and cursor
corrections address only lanes that composition actually includes.

| Component | Observes | Rebinding and demand |
|---|---|---|
| Waveform, spectrogram and take pane | Focused file's display, rate, length, channel rows and visualization/edit layers | Same window role ids, new source props and explicit cursor/selection corrections; time shared through the pane/navigation group, vertical state remains each view's |
| Gain envelope | Focused file's automation on the take's time axis | Points and extent projected from that file; no separate history or sample ownership |
| Processes' list, and whether the process in hand is heard | The audio editor's window | No history; what a render of it leaves has |
| File list | Ordered open-object ids, focus and playing mark | Window identity stays fixed; choosing a row resolves its object id and does not apply content-edit staleness rules |
| Playhead | Playback's playing object and the viewed object's time axis | Shared Rust corrections address every picture and pane; a playing object's line is hidden over any other file |
| Output meter | Playing file's playback-output channels, or the viewed file's layout when stopped | Existing meter id receives `bus`/`channels` corrections in both directions; stopped buses are negative and read as zero. Allocated routing capacity remains private to playback |
| Client event subscription | Window's event route | One subscription for the window lifetime, not one observer per file; switching does not retain a callback over the previous buffer |

The host's existing source/fetch reconciliation handles a changed source
binding; the adapters update their current structure and layers, publish the
window and send the explicit corrections. Host-local navigation remains
host-local. This separation does not implement a new operation scheduler,
clipboard service or persistent workspace.

#### Implemented editing, playback and resource services

`application::services::Services` is a non-generic composition of `Histories`, one `Resources` graph and a clipboard `Exchange`. Services are injected explicitly. Each application keeps a typed `application::runtime::Runtime<Commit, Outcome>` and borrows those same services; audio and another application can therefore retain sources in one graph without sharing a commit enum or using `Any`.

`Application::prepare` takes `&self` and `&Services`. The composition
synchronizes source metadata before preparation and decodes host events at its
boundary, including the leased `ResourceId` for paste/mix.
`AudioEditor::command_for` owns classification of operation-producing
gestures; navigation and dialog setup remain ordinary events. Editing supplies
clipboard leases to the typed paste command without maintaining a second
gesture whitelist. Audio drafts clone only the edited file's take and
metadata. They never checkpoint the history, reload spilled payloads or
snapshot other members. The resulting `Operation<C>` declares its original
object/server, batches, allocations, reads, access policy and unpublished
delta. `Pending` retains its sources before any I/O. Content/history commit
follows successful waits and revision validation. A save uses an immutable
snapshot; releasing its write dependency allows further edits while preserving
the saved revision captured at preparation.

Repair discovery is scoped to a participating member through `pendingRepairs`; it reports the original ticket, reason and whether an executor already holds the repair. `retryRepair` claims an idle failed repair once. `retry_pending()` in Python and `retryPending()` in TypeScript execute those repairs without repeating the rejected edits. A failed attempt retains its sources and object lock; a successful attempt reports `repaired`, releases ownership and permits new work, while the original operation remains uncommitted. The original gesture receipt is answered at most once across repair failures and retries. Server invalidation removes both repair metadata and executor claims.

Audio content confirmation preserves each existing curve's current visibility by identity. Visibility changes made during pending sample I/O are presentation changes, and neither the prepared content delta nor a history payload may restore an older visibility.

The common runtime handles batch identity and ordering, cancellation, commit refusal, repair, retry and connection invalidation. `application::walks` confirms an entire history entry or aborts its typed participants; the composition supplies domain routing through `WalkHost`. A successful transport result is not necessarily an accepted commit. Either kind of refusal keeps the pending root and object lock until repair succeeds. Invalidation retires operations, repairs and their locks without addressing the replacement server. A late completion updates the original file's playback projection and only corrects the view binding it was prepared against. The core also stamps versions and originating gesture acknowledgements; the adapters execute the same steps and report their results.

`Runtime::prepare` registers an application's typed command against those
services. `Runtime::settle_turn` confirms its delta and version or keeps its
refusal as a repair; `Runtime::repaired_turn` publishes that refusal after
recovery. Their `Settled<Outcome>` carries the common protocol, the published
domain outcome and the original endpoint's recovery or returned ids. Audio
adds its destination, binding and playback results after this decision.
History walks still use `WalkHost` and `walks::finish`. Collection remains
with `Editing`, after the application has retained contents and history.

The multitrack supplies another real application to those services.
`multitrack::operations` prepares typed open, measurement, save and
history deltas. `editing::multitrack_operations` drives their runtime through
the existing `Caller`, `start` and `land` doors. `multitrack_action` decodes
client actions before choosing an editing order or starting work;
`multitrack::calls::Call` and the document's `handle::Request` carry typed
editor calls and handle intents within the process. Handle edits return their
typed inverse to history recording; only the client reply is serialized.
The JSON doors remain adapters for the C ABI and wasm. Each dispatched batch gets a
distinct run id; duplicate landings cannot consume the next batch. A multitrack
binding changes before its sources are published, and a delta of an earlier
binding cannot attach peaks or confirm a save on the replacement. Measurements
publish their peaks together after all sources succeed; partial caches remain
reusable files and do not become document edits. A multitrack's work hands
back no recovery steps, so a refused turn is repaired at once, as an audio
operation's is, and leaves no repair to retry.

A multitrack's save captures its contents, source table and shared sequences.
`Step::Store` writes that immutable UTF-8 document through `clausters_core::platform::files`
on the application worker, over disk or OPFS. Confirmation updates the original
binding's destination and content checkpoint; it does not mark later edits
clean. Conversation versions do not decide whether a multitrack is dirty.
`editing::multitrack_walks` supplies `WalkHost` for the multitrack's typed
runtime; it uses `walks::finish` and the existing atomic history application.
`editing::reached` gathers what the step's edits reach, by window, and tells and
sounds that.
`crates/clausters-apps/check-features.sh` tests, lints and documents this crate
outside the workspace, with and without notation, so feature unification
cannot hide a notation dependency. The lint CI job runs the same check.

Resource collection transfers an unreferenced owned source into retiring storage within `Resources`. A `ReleaseTicket` identifies the exact buffer incarnation and release attempt. Cleanup uses the existing `/buffer_free` wait, or no server effects for stored samples; only a successful acknowledgement returns its id to the allocator. A refused cleanup retains the reservation and error for an explicit retry. Duplicate tickets cannot return an id twice or acknowledge a later reuse. Closing a file commits its removal from the open list, then executes these tracked cleanups; playback and clipboard roots can defer collection. Closing a view leaves the application object intact and prevents a later completion from recreating its playback graph. Execution adapters serialize application batches and cleanup per endpoint, checking the incarnation after waiting for their turn.

`clausters_apps::application::histories::Histories` maps an `Object` (member plus stable object id) to an undo `ScopeId` and the structure registered in that order. `Editing::with_services` accepts this service and `application::resources::Resources` explicitly; its default constructor supplies independent instances. The history engine remains `clausters_document::history::History`. `Editing::join` registers a member's initial object in the context's order under a shared key; `Editing::open_independent` (the default of an audio editor and of a multitrack's session) and every further object get an independent order. `Editing::join_view` takes a member into the order of another member's open object, under a key of that order (`Histories::join_with`): a roll opened from a multitrack's box (`Editing::open_notes_in`) is a view of that session, and one key under two editors names two structures. Selection changes the order being walked without exchanging histories or cloning them into a window. Closing its last observer, whichever structure it is in, removes an independent order; shared orders retain the history engine's existing forgotten-structure semantics.

A step resolves each structure back to the object that was registered, including an inactive audio file. The audio composition applies to that file's contents while retaining the focused file, binding generation and conversation. Its `Effect::Audio` includes both ordered server steps and the edited file's playback projection. Both adapters execute the steps and update that file's playback graph; they do not infer the target from whatever is now focused. Whole-step rollback also restores the original target object.

`Resources` records a `ResourceId` as a `ServerInstance` plus a local buffer number, its byte size, release endpoint and resident/stored location. `RootKind` separates contents, history, clipboard, playback and pending operations. For takes on disk the same three roots are the document's own (`clausters_document::workspace`): a render is a temporary source in a `Workspace` -- the audio editor's temporary folder, or a multitrack's session folder -- and `Session::release_renders` hands back the files no document node, no held history entry and no clipboard part names, while `Session::for_saving` writes a session that names no temporary file. Replacing one root does not drop another consumer's lease; invalid acquisitions leave the previous root intact. Collection reports each unreferenced owned source once, and never frees a borrowed source. History roots include inactive orders. The audio adapters retain playback roots after their graph updates and drop them after closing the graph, so trimming a history or closing a file cannot free a source playback still holds. Clipboard publications and paste readers use those resource leases through `application::clipboard::Exchange`, and a publication is an operation of the runtime like any other.

The byte limit applies independently to each undo order, with endpoint-aware accounting that excludes sources held by another service. An audio editor's takes are files and hold no buffer, so it bounds nothing of theirs: a render no entry names is deleted, and the history holds lists. The working folder is the client's: a folder of the user's cache on disk natively and under node, a folder of the page's storage in a tab, made when the editor opens and removed when it closes but for what the clipboard still names.

Each adapter supplies a random connection identity and an allocator incarnation. Reattaching with reconciled allocators advances that incarnation; old editors and playback handles refuse work before addressing the replacement endpoint, and the resource service invalidates the old leases without sending frees to the replacement. This is conservative connection identity: two handles are not assumed to be the same endpoint merely because their addresses or local buffer ids match. A server restarted without reattaching has not established a new valid application connection. Operation admission, cancellation and cleanup validate that same incarnation.

The services need no renderer of their own: a render is a step the endpoint carries out offline, natively on an `--nrt` process and in a page on the NRT worker over the page's storage. Playback remains `clausters_editing::audio_playback::AudioEditorPlayback`, held by the member's coordinator, with one transport per editor; injecting an editing context does not share a transport.

`application::clipboard::Exchange` is independent of open documents and receives endpoint identity through its port. The application that holds the editor calls it typed, in process (`Editing::exchange_event`, `exchange_publish`, `exchange_release`); no client keeps a handle to it. After copy steps complete, a publish installs a fresh immutable publication; a paste or a mix resolves its reference and acquires a pending-reader lease, which its completion or failure releases. Replacement drops only the publication root, so a pending paste can finish using the old snapshot. Invalidating an incarnation forgets it without freeing ids on the replacement. A source window's close does not close the exchange.

The host `Clip` continues to own the typed document, blobs and system-text mirror. Typed publication updates the mirror; changed external text becomes `Content::Text`, rather than implicitly trusting JSON as a live reference. The application observes replacement on its next clipboard action and releases its previous publication, unless a paste still holds it. There is no background poll and retention is bounded to one unused publication per endpoint. Cross-connection buffer transfer is explicitly refused; matching addresses do not establish identity. Bulk `Samples` may travel with a complete payload. Resampling is never implicit: insertion preserves source rate through the existing parts ratio, and mixing requires matching rates. A block of another width goes by the paste's rule (`clausters_core::dsp::channel_matrix::ChannelMatrix::fit`): a routing (a mono block duplicated, channels laid in one by one) is written into the parts' maps and reads nothing, and a mix into a mono take is rendered, since a part's picture is composed from its file's peaks one channel at a time. A cut first prepares and publishes a copy, then validates the original file and contents before recording removal. Destination-owned paste buffers use the existing history budgets and disk/OPFS spill path; the publication never becomes an undo entry.

#### The audio coordinator

Every action of an audio member enters one place,
`clausters_apps::editing::coordinator`, reached through
`Editing::start` (with the engine's id spaces): a
gesture or a menu entry (`event`), a script's edit (`act`) or member verb
(`verb`), the transport (`play`, `pause`, `stop`, `locate`, `span`,
`looping`, `playing`), opening and saving, the window closing. The
coordinator owns the member's `AudioEditorPlayback` and the transport facts a
script and a hand share (the span, the loop switch, a script's pause), and
decides the order of everything an action leads to through the context's
typed calls, so the editor's rules stay in the editor. Its caller is the application that
holds the editor's engine (`clausters_app_engine::app::App`, on the
GUI host's application thread); the coordinator plays only on that engine,
whose readers read each file's list, and nothing is stitched on a server.

An action is a **run**. It answers its **effects** in order (an answer to
the window, props on a widget, the window drawn again, a binding projected,
takes released) and stops on an **await** when what follows depends on something
outside the context: steps carried out, a file's header read, the files on
disk, a history step carried out, a clipboard document published. Its driver
answers each in place through what the application does
(`editing::Caller`: the disk and steps carried out on its turn), and only
a render is handed back (`Ran::render`), which the application runs on a
thread of its own and lands with `Editing::land`. A failed await
unwinds the run through the cleanups and handlers it passed (a copy that
never reached the clipboard tells the window why) and ends it for the caller
to raise what failed. Runs stack, so an operation a history step starts
while a run waits is a run of its own, carried inline, renders included.

The clients are the editor's handler and run nothing of this: their verbs
reach the application through the host's door (`/gui_app_call`).

**One copy of each state.** Whether a file is dirty is the editor's reading
(its content revision against the saved one), asked through the binding when a
client reads `dirty`, and never projected onto the language object. The span
the space bar plays and the loop switch are the focused file's selection and
switch: the coordinator reads them from the editor and writes them through its
`span` and `looping` verbs, so a script, a hand and the menu's check read one
state, and a file brought back into focus brings back its own. Opening, saving,
a history step and a spill are operations of the context and nothing else: the
editor's JSON door has no verb that writes or marks a file clean, a stored take
always carries its spill operation, and a save from the window only names its
destination for the operation it becomes, which commits the saved revision once
the write has succeeded.

**A step reaches the window after it lands.** A step of a shared order can
restore a file another editor holds, and that editor carries the walk out on
its own queue. A page tells the window that asked for the step where the step
left the context only once every member's queued work has landed
(`Editing.landed`); told sooner, the window names a version the walk's commit
moves past, and its next gesture is refused as stale. A script performs the
walk inside the call, so the order is the same there by construction.

**How the contract is checked.** The coordinator's tests drive it with a
client that holds, fails and reorders awaits over an engine that plays
nothing (an edit while a save's write is out, a refused write and its retry,
two files' completions in the other order, a duplicate completion, a close
while a write is out, a render refused before its edit lands);
`crates/clausters-app-engine/tests/coordinator.rs` drives the application
that holds the engine, its renders on its own threads, and reads the samples
back after cut, paste, mix, undo, redo, a save read back from its WAV, a
refused write and renders kept or let go by the history. The paired example
`editors/audio_files` is the manual walk over the same contract.

#### Activity: what an open application keeps doing

An application's state decides what its window needs on a period, and the
host's demand machinery does the rest; nothing in an application or a client
schedules a timer of its own. The audio editor projects its state onto two
props its coordinator already corrects, and the host derives the tick from
them (`crates/clausters-gui/src/host/activity.rs`, the same rule in both fronts):

| State | Meter `bus` | Playhead | What recurs |
|---|---|---|---|
| Stopped | negative: reads nothing | transport, stands | nothing once a transport push has settled |
| Playing the viewed file | the playback's meter bus | transport, rolls | the tick: one segment read natively, the bus stream and a `/transport_query` a frame in a page |
| Playing another file | negative | hidden over the viewed file (`playhead_at` -1) | nothing: the window shows nothing that moves |
| Processing (a run awaits) | unchanged | unchanged | the awaited replies; a download keeps the tick while in flight |
| Hidden | unchanged | unchanged | nothing: an occluded window (reported by the platform, or on Wayland a window whose frame requests the compositor has left unanswered for 500 ms) or a canvas out of view is not ticked, read back or queried for, and playback goes on |
| Closing | released with the window | released | nothing: the window's demand and counters go with it |

Reactivation draws the window whole.
What each window did and why is counted by the host and answered by
`/gui_activity` (`docs/gui-protocol.md`, "What a window ticks for"), with
each drawn frame's cost by phase: `frame::render` times its layout, its
mesh building, its uploads, its pass and its presentation with one clock
(`web_time`) in the code both fronts share, keeps them as the batches'
`FrameCost`, and the front counts it against the window. The profile a client
takes is two of those readings differenced. While a window can be seen and a
playhead over it moves (`Host::paced_by_display`), each drawn frame asks for
the next live frame, so the presentation and not the tick paces the cursor.

#### Composition and extension

Use `clausters_apps::application` for shared services, the `Application` lifecycle trait and typed operation/repair support. The existing audio editor supplies its domain commands, state deltas and completion effects. Its file/window state stays in the audio module; no universal state enum or mandatory `AppState` wrapper is required to use the services. JSON decoding and endpoint scheduling belong at the boundary.

Every composition supplies stable identity, action routing, view bindings,
operation tracking and disposal. Capabilities are explicit constructor
inputs: editing contexts, clipboard access, file selection/storage, playback
and activity are optional dependencies. A parameter panel can omit document,
audio, playback and undo altogether. There is no process-wide service
locator, runtime plugin registry or required external framework.

Domain operations stay with the structure that admits them. Audio cut and
mix attach through the audio composition and existing edit vocabulary;
notes and symbolic-score edits attach through theirs. Shared routing asks a
capability whether an action is understood and available. It never tests an
application-class list to decide whether contents can be edited.

**Composing an application.** An application is an editor over one
structure, a member of an editing context, and a window the host draws:

1. **The editor** (`crates/clausters-apps/src/<name>/editor.rs`) holds the
   domain state and answers the window (`window`: the GuiDef tree, its
   widgets named after what they draw through `WidgetIds`), its events (a
   gesture becomes an edit of the existing vocabulary, or a typed command
   when it produces samples or touches storage) and its readings
   (`actions`). Reuse the contents and edit semantics that exist (a
   `Segment`, a sequence, a curve, the document's `Edit`) before adding a
   representation.
2. **The member**: a variant of `editing::Member`, opened by `Editing`
   with an order of its own (`open_independent`), in a shared one
   (`join`) or in another document's (`join_view`). The context records its
   edits, walks its history and publishes its readings
   (`Editing::action_states`); nothing in the editor keeps a history.
3. **The work that waits**: a typed `Application` (`application::services`:
   `Command`, `Commit`, `Outcome`, `prepare`, `commit`, `abort`) run by an
   `application::runtime::Runtime` over the shared `Services`. Opening,
   saving and anything that renders or reads a file go through it, so a
   late, failed or duplicate result is settled by one implementation.
4. **The host's application** (`AppKind` in
   `crates/clausters-gui/src/host/audio_app.rs`) opens it for `/gui_app_open` and
   `--<name>` and carries its effects out; both clients get a handler
   (`HostedEditor`) whose verbs are calls through `/gui_app_call`, the
   same in Python and TypeScript, with an example pair.
5. **Only what it needs.** Capabilities are explicit: a curve's editor runs
   with no engine (`a_points_editor_runs_with_no_engine`), and a panel of a
   synth's controls is no application at all: a GuiDef window with
   `history: true` gets an undo order from the host
   (`crates/clausters-gui/src/host/panel.rs`) and nothing else.

**Adding an action.** One row in `clausters_editing::verbs` (the window's
table, or the application's scope: kind, default keys, label); the editor's
`actions` reading says what it addresses, whether it is available and why
not, a switch's state or a choice's value; the editor performs it where its
events are answered. The menu (`chrome`), the key table, the key sheet, a
tool and a script's `verb` read that one definition, and the host refuses a
disabled reading the same way whoever asked. A script's named method for it
is one line over `verb` in each client (`reverse()` is `verb("reverse")`);
the clients hold no rule of it. The audio editor's spectrogram settings,
added after its migration, are the check: the change is the application
crate (a settings module, the editor's readings and door, one menu row in
`chrome`) and, in each client, a property and three methods that call the
handler's door; no client or host lifecycle code moved.

**Adding a view.** A view is a widget the host draws, named in the editor's
window tree; a picture that does not exist yet is a host element, added by
the recipe in "Adding a widget" below and the `gui-widgets` skill, in both
clients' builders. What a view shows is projected from the editor's state
and corrected through the window's conversation; it keeps no copy of the
document, and a redraw keeps what the host owns (navigation, selection,
layers) by reconciling ids.

**Adding a service capability.** A service is a field of
`application::services::Services`, constructed explicitly and passed to
every runtime: extend the contract there, with every consumer, rather than
giving one application a private mechanism. Its state is per context,
server or object, never global; a resource it holds is a root of the one
`Resources` graph; its results re-enter the runtime that asked for them.

**What a change must not add**: a client-side copy of a rule, a timer in an
application or a client (demand is the host's activity), a history or a
clipboard of a component's own, or a test of an application-class list to
decide whether an edit exists.

Reusable components compose existing `chrome`, `forms`, `closing` and the
host's `files`/table elements. A file chooser owns transient navigation,
selection and request state; the filesystem port lists disk/OPFS; the
application interprets chosen paths. No component gains its own clipboard,
undo order or server connection implicitly.

File selection is three layers, each with one owner:

| Layer | Owner | Holds |
|---|---|---|
| Listing service | the front: `host::files::list_dir` (disk), `host::web::files` (OPFS) | nothing; answers an `Ask` (ticket, path) |
| Chooser state | `host::files::Chooser`, drawn by the `files` element | directory, filter, the ask it waits on, entries or error |
| Choice | the application, through `clausters_apps::forms::Dialogs` | the form up, the paths chosen, the directory each chooser reopens in |

Every ask carries a process-unique ticket and the chooser takes only the
answer to its current ask, so navigation while a listing is in flight, a
chooser re-pathed when its form reopens, and a window redrawn with a new
element all refuse late answers, including one naming the same directory.
A freed widget or window takes nothing. A form field becomes a chooser by
`forms::Spec::chooser` (filter, multiple selection, size); `forms::read`
reports `Chosen`, `Picked` and `Entered`, and `Dialogs` keeps them. Opening
a form sets the chooser's `path` (a fresh listing, nothing selected) and
gives it keyboard focus. Cancel and accept forget the selection and keep
the last directory; a redraw with a form up rebuilds its dialog open, with
its typed values and directory, forgetting the selection the new
chooser lacks; a closed window drops the form. Reading a chosen file is not
the chooser's: the audio editor answers `openFile` and its client reads
through `SoundFile`. The clients' `file_dialog` builders compose the same
host element for scripts and stay a GuiDef composition.

#### Action, effect and completion

The coordinator has one update path for an action, a view event or a service
completion. Its answer contains state changes, view corrections and ordered
effects. It performs no socket, filesystem, renderer or blocking work.
Reuse `turn`, `Outcome`, `Conversation` and `Step`; migrate their policy
rather than introducing a parallel event path.

- **Action:** identifies application, target object/context, originating view
  and binding generation when applicable, verb and typed arguments. Resolve
  its target on admission; a later focus change cannot retarget queued work.
  Content edits keep conversation/version validation. File-list navigation
  keeps its existing navigation semantics and is not refused as an old edit.
- **Effect:** identifies its operation, destination service/server generation,
  inputs, retained resources and required predecessor results. Its execution
  cannot commit application state independently. Existing OSC `Step` lists
  remain a suitable effect payload, rather than becoming domain policy.
- **Completion:** identifies the operation and effect plus success, refusal,
  cancellation or connection loss, with produced resource metadata or error.
  The coordinator validates identity and generation before advancing. A
  duplicate result cannot commit twice; a stale result cannot update the
  focused file and still must release any resource it produced.

An operation moves through admitted, preparing and waiting to committed,
failed or cancelled, followed by cleanup. Synchronous edits can pass directly
to committed. Dependent edits on one object are queued or refused explicitly;
operations on other objects need not be blocked by a dialog or a slow write.
Cancellation after an irreversible external write means stop waiting or
closing, not an assertion that the written file was rolled back.

Preparation may reserve ids and build private samples. Publication commits
only after required effects succeed; failure preserves the previous valid
contents and history, and frees only resources the operation created. Keep
the existing server's DSP and storage semantics: this is an application
transaction, not a new server transaction command.

Saving captures the content revision, target and format and retains the
samples until the write completes. Only successful completion updates the
committed target/format and saved revision. Dirty compares current contents
with that saved revision, independently of the view's acknowledgement
version. Editing during a save leaves newer contents dirty; undoing to the
saved revision is clean. A failed save preserves the previous target and
clean checkpoint. Close-after-save waits for this completion, and closes only
if no newer unsaved work would be lost. Existing external holders still allow
a window to close without discarding the object or asking needlessly.

Clipboard copy prepares owned immutable storage and publishes only after it
is ready. Cut publishes a valid copy before committing removal. A paste
acquires a snapshot/lease and creates destination-owned contents; subsequent
clipboard replacement or source-window close cannot invalidate the paste or
its undo. System text import is an explicit clipboard publication with its
own kind; an incompatible paste reports a refusal. Copy must not clear a
valid previous entry merely because preparation failed.

The audio presentation separates the transport's playing object from the
window's focused object. The playhead is visible only over the playing file.
The audio meter measures the editor's playback output and follows the playing
file while rolling; stopped, it shows the viewed file's channel layout with
zero levels. Spare bus capacity is never a visible channel count. This keeps
the meaning of a meter separate from the channel rows of the viewed file.

#### Server operations and protocol limits

The audit follows `crates/clausters-server/src/osc/translate/buffers.rs`, the audio editor's step
builders, `clausters_editing::{samples,gain,audio_playback,run}`, both audio
adapters and the standalone owner's source/runner path. The wire reference
remains [Schemas](schemas.md); the following assigns application responsibility.

| Existing operation | Consumers and meaning | Ordering and failure contract |
|---|---|---|
| `/buffer_alloc`, `/buffer_allocRead` | Open/new, private edit storage and spill restore; shape/rate come from allocation or file | Await `/done` before shape-dependent commands. `/fail` leaves the operation uncommitted; free successful partial allocations |
| `/buffer_gen` with `copy` | Audio copy/save-to-buffer; a general sample operation, not a clipboard command | Await allocation/copy/source restores before publishing; failed preparation must retain the old published take |
| `/buffer_setRange` | Drawing samples in owned destinations | Await completion before exposing the new result. These writes are not inherently undoable: the application retains old sources and records the edit |
| `/buffer_write` | File save and history spill; WAV output, no session or clipboard semantics | Await `/done` for success; a failed write cannot mark clean or release the resident spill source |
| `/buffer_free` | Closing, trimming history, replacing clipboard storage, retiring preview/playback resources | Free only after every retention root releases it; await completion before returning the id to its allocator |
| `/buffer_attach` | Standalone player's access to samples published by the sample session | Existing shared-segment operation, with `/done`/failure; not a cross-server clipboard transfer protocol |
| `/def_send`, node/bus and `/transport_*` operations | Playback/effect graph and transport, via playback/applier | Preserve def barriers and graph ordering. Commands without a per-command completion cannot be reported as acknowledged merely because they were sent; use existing barrier/query semantics where applicable |
| Queries, bus/tap streams | Metadata, display and measurement in adapters/host | Replies and subscriptions update their requesting binding; visibility and release determine demand, not undo history |

`Runner` orders steps and checks the replying server. It releases its wait on
a matching `/fail` and leaves later queued steps available; it does not abort
an application transaction. The coordinator must cancel dependent work and
schedule cleanup instead of blindly draining that tail. `/done` for buffer
jobs identifies command/buffer, but `/fail` generally identifies only command
and reason. Concurrent indistinguishable waits on one connection must be
serialized by the adapter/shared runner. `/server_sync` is an ordering barrier,
not proof that every preceding command succeeded.

`Content::Buffer` carries server identity, connection generation and a publication nonce through its optional location. The host stores the typed document while the owning composition retains its source. Publication refuses a source retained as mutable contents. The existing C/wasm JSON entry points adapt typed operation and cleanup contracts, without new ABI symbols or server commands. Cross-server paste refuses without changing the destination. Insertion preserves source rate, mixing requires matching rates, and a block of another width goes by the paste's channel rule.

#### Regression cases, and where each is checked

The audit named structural risks (whole-editor swapping, premature save
metadata, split clipboard ownership, duplicated effect policy, a runner that
is not a transaction manager) without claiming which caused a reported
symptom. Each scenario it derived is now a test; the paired examples
`editors/audio_files` and `panels/instrument` walk the same contract by hand.

| Scenario | Checked by |
|---|---|
| Copy/cut A, paste B, copy again, external text between copies | `application::clipboard` (`publishing_mutable_contents_preserves_the_previous_clipboard`, `a_copy_of_segments_stays_named_while_it_is_pasted`); `a_render_the_clipboard_names_outlives_the_entry_that_made_it` in `crates/clausters-app-engine/tests/coordinator.rs` |
| Close A's view, paste B; replace the clipboard while a paste is pending | `replacement_readers_and_foreign_incarnations_are_independent`, `clipboard_and_history_retain_the_same_source_in_one_graph` |
| Two servers allocate the same id; reconnect one | `server_incarnations_disambiguate_ids_and_invalidation_sends_no_frees`, `invalidation_retires_failed_repairs_and_late_replies_without_freeing_on_replacement` |
| Play A while showing B; mono, stereo and multichannel files | `a_pass_goes_on_while_the_window_shows_another_file`, `meters_follow_the_viewed_file_and_only_read_its_playback`, `redraw_keeps_the_playhead_bound_to_the_playing_file` |
| Save A, focus B, edit A, the write completes or fails | `an_edit_during_a_save_stays_dirty_and_its_undo_is_clean`, `a_failed_save_keeps_the_target_and_a_retry_writes_it`, `a_delayed_save_reports_the_original_snapshots_destination_and_shape` |
| Close with pending work; late and duplicate results after a rebind | `a_duplicate_completion_is_refused_and_changes_nothing`, `a_closed_view_cannot_be_repopulated_by_a_late_measurement`, `saves_of_different_applications_land_each_on_its_own`, and the `faults` traces both clients replay (`clients/web/tests/audio-trace-vectors.json`) |
| A failed step before the steps that depend on it | `distinct_application_types_share_services_and_rejected_commit_repairs_once`, `a_lost_endpoint_refuses_its_step_without_blocking_unrelated_context_edits` |
| Idle windows, hidden and shown, played and stopped, closed | `a_settled_stopped_editor_asks_for_nothing`, `a_stopped_or_closed_window_of_any_application_asks_for_nothing`; the CPU baseline recorded in the apps plan, `X23` |
| A non-audio application, and a parameter panel | `a_points_editor_runs_with_no_engine`; a window's own undo order in `crates/clausters-gui/src/host/gestures/panel_tests.rs` |

What stays outside this contract has its own entry at the end of the apps
plan, under Future directions: a multi-file workspace that persists ("Persist
an application's multi-file workspace") and an undo that outlives a close
("Persistent undo, and the peaks of a file kept across opens"). An application
persists one document's contents, format and path; its open files, focus,
view state, clipboard, history, temporary resources and pending work are
transient, but for a copy of what is unsaved (`clausters_apps::recovery`). Applications use the server connection they are given and
supervise no server.

### Playback time in a session: read, never computed

A standalone host that edits a session sounds its takes through a monitor of its own, and the rule that shapes it is the server's: **the server is the only thing that manages playback time.** The monitor's readers follow the transport's position (`TransportBufRd`, which reads a buffer at it) inside a group bound with `/transport_group` — the audio editor's structure, on the monitor's own transport — so the three things an editor wants are transport commands rather than properties of a def — seeking is `/transport_locateSample`, looping a selection is `/transport_loop`, and pausing is `/transport_stop`, which freezes the readers with their state intact so playing again *continues* -- all of it but the smoothing, which is re-primed on the thaw so a fader under an automation comes back where the automation is rather than gliding there from where the music stopped (see [`schemas.md`](schemas.md)). The host computes no time at all: it sends a locate and reads a position back.

The **playhead** is that position, read each frame with no messages. Natively the host maps the server's shared segment — for an embedded server, its own in-memory one, borrowed rather than mapped (`SharedSegment::borrowed`, holding the owner's handle so the memory cannot go out from under it) — and **which counter a window's head draws is a property of that source, not a prop on a widget**: `HeadClock::Transport` for an editor, whose time is the transport's, and `HeadClock::Device` for a host watching a live server, whose meters and taps are all on that axis. The sweep anchor is then simply 0, and everything else falls out: a stopped transport holds the position, so the line holds; a locate moves it, so the line jumps; a loop wraps it in the engine, so the line wraps with no client in the loop.

Which is also why what a transport governs is **a group of its own** and never the root: the root would freeze every sound the session has. And why the sweep gestures that move a transport are gated on `Host::owns_transport` — the host that was given the session's server is the one driving it, and a host that is a guest on somebody else's server leaves the transport to the script that owns it.

### The segment: one definition, three ways of getting the memory

The shared-memory segment's layout is **`clausters_core::wire::shm`** — the header, the rings, the buffer directory, every offset derived from the header, and a `View` carrying the data plane (clocks, the control-plane claim, buses and levels, the tap rings, the directory's seqlock, the ring framing). The server, the GUI host and the Python client all read *that*, and what each keeps for itself is only how it obtains the memory: `mmap` of a file, a heap allocation, Python's `mmap` plus the `clausters_core_shm_*` C door. `docs/decisions.md` records why (a version number cannot check a layout, and twice it did not), and `docs/ipc.md` is the reader's reference.

### The editor's processes: who owns the samples, who holds the devices

The audio and multitrack editors do not take this path any more: the application the host holds plays on an engine of its own and reads its takes from their files. What follows is the split a host attached to a segment keeps, which a score opened with `--score` still starts.

An editor that owns its samples through a real-time server holds an audio device it does not need, cannot be restarted without taking the samples with it, and pays the whole real-time surface to run three verbs. So the standalone editor is **three roles**, and the split is by what each one holds:

| Role | Holds | Where it lives |
|---|---|---|
| The **editor** | the document, and the gestures on it | `clausters-gui` over an embedded session (`--standalone`) |
| The **on-demand session** | the **samples**: the segment and every take in it | in the editor's process (`ClaustersSession`, an `NrtSession` on its own thread) |
| The **player** | the machine's **input and output** | another process: `clausters --shm <path>` |

What decides the split is the one thing a segment cannot have twice. Its rings are **SPSC** — one pair, one drainer — so the first server on a segment claims the command plane (a pid in the header) and owns the samples; any later one attaches to the data plane, maps what the owner published, and serves its own clients over its own sockets. That claim is why `--shm` **attaches** to a segment that exists instead of truncating it, and a claim whose pid no longer answers is stale and is taken over, so killing a server is recoverable rather than terminal.

Three consequences worth stating before they are discovered:

- **The clocks belong to the device.** The sample clock, the transport counters, the taps and the per-bus levels are published by the process running an audio device; a session has none and publishes none, or a fade applied to a take would jog the playhead the player is drawing.
- **Capture belongs to whoever holds the input device**, so a session cannot record. The split is not "the player plays and the session works" — it is *the player owns the devices*.
- **Attaching restores the samples and not the routing.** Ports and the connections a person made to them live with the process, so a restart is recovery. It is only cheap if the ports come back under the same name, which is what `--client-name` (and `--device` under JACK) is for.

The editor's own path follows from it: allocation and the writes go to the session that owns the samples; playing, sounding a key, the transport and the bus taps go to the player (`Host::server` and `Host::player`). Takes reach the player as **`/buffer_attach`** and never as samples. And with the take mapped, the editor draws it by reading the region and edits it by **storing into the cells** — no `/buffer_query`, no chunked `/buffer_getRange`, no blob out and no reconciliation.

**The picture reads the samples rather than a copy of it.** A view over a mapped take holds one source per channel (`peaks::Source`, the core's own door) and its peak pyramid is summarized over the region, so opening a ten-minute take allocates the summary and a bounded read window — not the take. Two things follow. A write is only ever a **summary** update over the span that moved, because the samples were already stored where they live; and a zoom finer than a bucket reads the cells themselves, so an edit by anybody is in the picture with nothing told to it. What still has to be told is the overview: this host sends `/buffer_touch` after its own write (the span, so a Python or web client holding a picture of the same take learns it changed) and **consumes `/buffer_touched`** for everybody else's, re-summarizing that span in every view of that buffer. A client that cannot map — a page above all — holds its own samples and has to fetch the span back instead, which is the same split every bulk path has.

**A host that cannot map reads a server buffer back and summarizes it.** A take that stands still reaches such a host — a page, a host attached to a remote server — as its samples, read with `/buffer_getRange` in chunks of which three may be in the air at once (`fetch::CHUNKS_IN_FLIGHT`, the reply ring's bound), and the host builds its pyramid itself with the core's (`Front::place_samples`): the server keeps no summary and measures no peaks (`docs/decisions.md`, "The server keeps no command an application's editing made"). A take being recorded into is drawn from the `/buffer_stream` reports, and a write another peer announces is read back by its span, so an edit costs what it touched. An application's takes are not server buffers: they are lists the host draws from their files (below), which is where a take of hours is. **At the level it is drawn at, and handed over whole**: a view told a list's shape keeps the picture it holds and is *owed* the summary (`Samples::owed_summary`); after the next draw, which is what says how wide it is (`Element::note_width`, noted where the frame is collected), the leg asks the host's own `/buffer_summary` at the coarsest bucket that still gives every column one (`fetch::summary_level`), and the fetch machine collects the replies into one grid (`fetch::PeaksAsk`) that replaces the picture in every view waiting at that level, extent included (`Front::place_level`). A detail grid is the same conversation for one view's span. So an edit, which the owner announces with `reload`, never blanks a view or fills it in from the left, and a ten-minute take costs its window's width. `fills` says only what it means: the samples are being written, so the summary is pushed rather than asked for.

**A take that is a list of segments over files is drawn with no server** (`host::disk`). A `signal` naming `segments` gets a **take key** from the host, a buffer number below every one a server allocates (`disk::is_list_key`), and its views ask about it exactly as about a buffer: the same fetch machine, the same `/buffer_query` and `/buffer_getRange` and the host's own `/buffer_summary`, answered in the server's reply formats. Only where a message goes differs: both fronts send a list key's to the host's `DiskLink` (`Host::ask_disk`) instead of to a server, so the asking at the drawn level, the picture placed whole and kept across an edit, and the asking again after a lost reply are one code for a buffer and a list. The answerer (`disk::answer::Answerer`) does no I/O: it says what it needs read (a file's size and age, its header, its peaks file's header, a block of one level of the peaks, a block of samples) and is handed the bytes, so the native front's thread (`disk::native`, reading the disk at offsets) and a page drive the same one. It composes a list's summary through the core's walk (`clausters_core::analysis::peaks::compose`, the server's for a join), folding a coarse column from the peaks alone with its edges rounded to a level a thirty-second of the column wide, and reading a part's own edges and its fades exactly. What it holds is blocks, dropped oldest first past 64 MB. A new list for the same widget keeps the key (`Samples::carry_resolved`, a `segments` set), so an edit is a take told to read again (`Host::sync_lists`, run on every def, free and `segments` set). **A list's spectrogram is analyzed where it is looked at** (`host::columns`): its texture slot holds **tiles** of the take's transform (`spectrogram::tiles`), the draw pass notes the ones the view lies over, or is about to, and does not hold (`frame::tiles_owed`), and the leg asks the answerer for them with `/buffer_spectrum`, a run at a time and only the bins of its bands, each handed over as its last column comes. An ask is let go at its next answer once nothing of it is what its view is owed next, and what came of it stays. A view holds the tiles of the whole take at the coarsest level beside the ones of the span shown, and draws a pixel from the finest it has there. **A column is what happened in the frames it stands for**, each bin the largest it was there: one at least a column of a file's **spectral summary** wide is folded from that summary's levels and reads no sample (`clausters_core::analysis::spectra`, which the application's measure of the file writes beside its peaks); a narrower one wider than the view's own hop is the largest of the windows on that hop inside it; a narrower one still is the window at its start, analyzed by the core's `stft::column_into`. A window that lies inside one part, clear of its fades and at the list's rate, is that part's **file's** window at the nearest point of a grid laid over the file, kept by the answerer as a file's peaks are, so an edit and a zoom find their windows again and only a window over a seam, a fade or a resampled part is read through the parts and analyzed anew.

**Long samples with no header are a list of one part** (`host::disk::long`). A view that draws only the span it shows (`SignalElement::reads_spans`) and names or carries `LONG_BYTES` of samples or more asks for them as `Bulk::Long` instead of whole, and the host answers with a list over the file (`Host::settle_long`), under a take key of its own, so everything above holds for a plot. The front finds the file: natively by its size and age, in a page in its storage or fetched into it; samples a message carried are written first. The summaries are measured in one pass off the frame (`disk::measure`: a thread natively, blocks between frames in a page), and an ask for the samples waits for them. **What the host writes is in a folder it made for that alone** (`disk::long::Folder`, by `DiskLink::folder`), inside a working folder held by a lock, and goes when the last list or view naming it does. A copy of a span too long to be held reads it through the same answerer.

**A view that keeps its analysis is drawn from a summary of it** (`host::disk::build`). The answerer finds a file whose summary of the analysis a view asks for (`keep_analysis`) is missing and hands it over, once; the native front makes it on a thread of its own and a page between its frames, both reading the file a block at a time with the answerer's own reads, and the answerer then reads it as it reads the spectral summary (`docs/decisions/gui.md`, "An analysis a view keeps is summarized beside the take's peaks"). An ask as long to analyze as a quarter of the summary waits for it instead (`Answer::Wait`), and the driver tells it how far the summary is (`/buffer_spectrum.wait key start done total`, every 100 ms natively and after every block in a page), which keeps it under way (`ColumnAsks::on_wait`) and is drawn as a bar over a picture that has nothing to show yet (`SpectrogramSlot::empty`), with the same painter as the `progress` element.

**A picture outlives the window's being composed again.** A redefine builds the tree anew, and the front moves each view's slots over (`frame::carry_slots`, `carry_spectrograms`): a view's own by the buffer it reads, and a multitrack's boxes' by the key each box keeps across it (`Multitrack::carry_views`) and the list its spectrogram is begun over (`SpectrogramSlot::of`), so the tiles of a file that did not change are neither asked for nor analyzed again.

**And a recording is drawn as it fills**, which is the one write nobody announces: a `RecordBuf` filling a take says nothing on the wire, correctly. What it publishes instead is a **write frontier** in the buffer's directory row — how far the samples now goes — and the host compares it against the frontier each view was last summarized at, re-reading only the frames between. A window redraws only if something grew, and only a take whose frontier is past zero and short of its end keeps the window awake, so a session of loaded takes still sleeps.

**The picture grows at the frame, and what makes that affordable is that a step costs the step.** Re-reading a summary used to cost a *copy* of the whole take — the pyramid is shared with whatever slot is drawing it, so it could not be written in place — and a copy does not shrink with the block, which is why the block had to grow instead (one second, and a take that jumped a second at a time). The holder **gives the samples back before the write** (`WaveformView::release_data`, called by the leg that follows the frontier) and takes it again on the next fill, which a repaint runs first; in between the element is the sole owner and `Arc::make_mut` hands it `&mut` with no copy at all. Summarizing a span touches the buckets over it and their parents, so a step is about five microseconds a channel whatever the take's length, and following at the frame costs a millisecond a second with eight takes recording. The rest of the shape stays: every channel of a take is refreshed together (the frontier is the buffer's), and the tick is **one for every view** rather than a wait each view keeps, so any number of takes repaint a window once. `--follow-block` is still there for the case where even that is too much, defaulting to zero (the frame). Over the wire the same thing is `/buffer_stream`, which carries the *summary* of what was written (min, max and mean square per bucket) rather than the audio, at about a hundredth of the bandwidth.

**And the host takes that wire when it has no mapping to read**, which is the page's ordinary case and a native host's whenever the server shares no segment. The rule is the element's: a view whose samples are its **own copy** and whose client set `fills` asks to be told (`Element::stream_want`), the host keeps **one** subscription covering every such view of every window (`Host::sync_buffer_streams` — the server keeps one per client, so a second call would cancel the first), and each report is folded into the pyramid the view already holds (`Element::write_buckets` → `WaveformData::write_buckets` → `peaks::Pyramid::write_buckets`, the core door both clients bind). Nothing is measured on the receiving side, so the picture a page grows is the picture the samples would have built — asserted across the language seam by the web client's parity vectors. What it is not is the samples — so a view zoomed finer than its summary asks for **the span it is showing**, and a page resolves to the sample exactly where a mapping host reads the cells. **In one of two shapes, and the zoom is what chooses**, because what a picture needs is one min/max pair per pixel column and there are two ways to be sent it. Between the summary's bucket and about thirty-two samples a pixel the answer is a **finer grid** over that span, for a list (the host's `/buffer_summary` at a bucket sized so a column holds two of them, `Detail` beside the channel's pyramid, `Element::set_detail`): a few kilobytes, one reply, and no samples move at all; a server keeps no summary, so a server buffer reads the span's samples instead. Finer than that the answer is the **samples** (`/buffer_getRange` over that run, `Samples::Window` under the pyramid, `Element::set_window`), which is where a grid would carry three floats to describe a handful and where the trace becomes the polyline through the samples anyway. The grid is replaced rather than extended, like the window beside it — one grid at a time per view, because what it is for is where the eye is — and its bucket is a power of two, so zooming out is free and zooming in asks again only after a factor of two. That holds **while the take is still recording**: the write frontier is a ceiling on the span and not a refusal of it, since the frames the report counts were written before it was measured and a recorder writes forward and does not come back, while past the frontier the buffer still holds the zeros it was allocated with and a run over them would claim measured silence over audio that has not arrived. The draw pass is what notices, because it is the only place that knows the zoom, the span and the frontier at once (`frame::owed`, whose `Owed` says which of the two shapes would settle it); the leg turns that note into a request, one download per buffer at a time and one grid per view, and nothing is asked while the summary is the right answer.

## The GUI host: structure, and how to add a widget

The GUI (`crates/clausters-gui`) is a **separate process**, not code linked into the audio
server — it is a peer that speaks the `/gui_*` protocol to the language clients
and, with its own client leg, speaks the audio protocol to the server (see
[Clients and language bindings](clients.md) for the why). Its internals follow one
split, and every rule below falls out of it:

| Path | Contents |
|---|---|
| `src/host/mod.rs` and its concern modules | The protocol core, one concern per file: `mod.rs` holds the `Host`, `HostEffect` and the `/gui_*` vocabulary; `wire.rs` the dispatch (`/gui_def`/`/gui_set`/`/gui_free`/`/gui_query`/`/gui_bind`) and the one way arguments are read; `define.rs` a definition, a free and what a missing widget leaves behind; `set.rs` a live set; `answer.rs` a gesture answered by the owner of the document; `takes.rs` the samples a widget draws and the one walk over the pictures of a buffer; `clocks.rs` the counter a playhead reads; `replies.rs` the audio server's buffer replies, read once for both fronts through its `Front` trait, which the one front answers for every shell (`host::front::leg`); `winit_keys.rs` the key both shells read |
| `src/host/widget/` | `WidgetKind` — the typed tree the renderer reads — plus its four passes, each one arm per widget type: the JSON parse (`build`), the `/gui_set` mutation (`apply`), the **natural size** (`size`, how big each kind wants to be) and the **query** (`query`, what a widget currently is — its event value, the bus it reads, the editor chrome it carries, which body of a clip owns the data). `props.rs` is the fifth child and the only one that is not a pass: the prop bundles several kinds share (`EditorProps`, `GestureMap`, `ScrollView`, `Place`, `Flow`, `Range`), which are a detail of a variant's payload rather than part of the model's shape — so `mod.rs` is the enum and the tree walk, and nothing else. `Widget::descendants` is the tree's one traversal (pre-order, parent before the children it contains): what a pass wants from the tree — the live buses of a window, the views on an axis, the groups the server leg queries — is a filter over it, not a recursion of its own |
| `src/host/widget/axes.rs` | The **axis pair**: the chrome of a two-axis container (`ruler`, the navigation window, the selection, the playhead, the value range) rides the wire nested under one `axes` key — not bare `x`/`y`, which are already the free-placement props — and is **flattened at the door**, once, before anything records the node. Inside the host the chrome is one flat prop per key, which is what `EditorProps` parses, what a `/gui_set` addresses and what a `/gui_info` can answer at all (an OSC reply is flat arguments) |
| `src/host/elements/multitrack/` | **The one element that is an application**, and the only leaf with a directory of its own for that reason rather than for a product's sake (`signal/`'s children are the trait's own questions). It was 4650 lines holding a model, its props, its picture, its hit-testing, its gestures, its verbs and its tests, and it is split the way `interact` and `gestures` are: by the **question a reader arrives with**, since that is what a reader has one of at a time. `mod.rs` is the type, what it holds, and the *table* of what it answers — a trait method longer than a few lines delegates to an inherent one in the module that holds its question; `props` is the wire's lists becoming the widget's own and every payload a gesture leaves (one module, because it is one contract read from either end); `rows` is the vertical model (where a row is, which row a `y` is in, how tall each is once a reader has zoomed one) and the time axis beside it; `draw` is the composition; `hand` is every phase of a gesture and the state a press claims; `verbs` is what the multitrack can be asked to do and what it refuses with; `summary` is a group's and a folder's row, each box of the tracks it holds shown there and taken as that box. `nest` is the nesting band down the headers: each track's numbered column, a folder's running over what it holds, and the fold toggle in it. What is *general* to an application over the document is deliberately not hoisted out of it yet: there is one application, and a shared module with one user is a guess — see `crates/clausters-gui/PLAN.md` |
| `src/host/elements/` | The leaves that have **moved behind the trait**: one type per widget in its own file with its tests beside it, and one row in `elements::builtin` — the table the schema consults *before* the shared registry, so a built-in name can never be shadowed by a registration. A leaf here is not an arm anywhere: `set` is its apply, `natural` its size, `draw` its frame pass, `needs` its whole declaration to the tree collectors, `hit_area` the shape it answers the pointer on (the placement rectangle by default; a disc or an ellipse for one drawn smaller or rounder than its cell, filtered once by the gesture machine rather than guarded per leaf). What is **not** on that trait is as deliberate: a picture of samples owes nineteen answers nothing else in the catalog has (what shape they are, which buffer they came from, what a span is worth, how a write lands, what the view wants next), an element on the **shared time axis** eleven more (how far its content reaches, what it reserves beside the axis, how many rows it stacks, the navigation chrome it carries and is written through), one with a **measured axis of its own** four, and one whose picture is a **texture** five — so those are **facets**: `Samples`, `OnAxis`, `Measured` and `Slotted`, reached through `Element::samples`/`on_axis`/`measured`/`slotted` and through `WidgetKind::as_samples` and its kin at the call sites, each answering `None` by default. A capability is then *stated* rather than declined thirty-nine times (the trait is **41 methods where it was 75**), and the families the audio and score editors grow add to a facet instead of to every leaf's interface. What stayed is what a control *is*: the hand — press, drag, release, the keys, the focus — is not a facet, because the median element here is a control and a facet is worth its accessor only where the capability is the exception |
| `src/host/layers.rs` | **Which of a container's layered contents a hand is editing** — the one rule that decides between claimants over the same pixels: one layer is active at a time, and it is the only one that acts or offers an affordance. The stack is read off whatever children fill a body role, so it names no widget type and grows with the container; the active layer is a field of the `Widget` node rather than of a `Clip`, because a clip is the first container that layers editable things and deliberately not the last (an audio editor's view is the same picture). Selecting one is an operation of its own (`Selection`) with three callers and no privileged one: the pointer rule (`under_pointer`), `/gui_set layer`, and whatever asks next. An element contributes one answer, `Element::layer_hit` — whether the pointer is on its **own samples**, never on the rectangle it shares with its container, which is what leaves a clip's background and its grips to the clip. `visible`/`hidden` is the same question about *drawing*, and the two meet in one rule: what is not drawn is not edited either |
| `src/host/structures/` | **The structures a hand edits, and the verbs over them** — apart from what draws them. `boxes.rs` is one geometry for every box that lives on a time axis: a note's rectangle in a roll and a clip's on a lane are the same object with respect to editing and positioning (a span on a **row**, grabbed by one of three `Part`s, snapped, floored at one sample, bounded by its contents and by its domain), so the arithmetic is written once and both call it. What is unified is the **behaviour, never the storage** — a note stays five numbers in a contiguous `Vec<Note>` and a clip stays a widget in the tree, which is why the accessor is `Placements` over an *index* rather than a common item type (a `Widget` is 13.5x a `Note`, and the layout that places one runs per frame and per pointer event). The **verbs over a selection** are the layer above it: `Holder` is `Placements` plus the two questions a verb asks and a drag never does — make another one, take these away — and `split`, `discard` and `rebased` are written over it once, where a clip's `e` and a note's `e` had been two implementations that had already drifted. Beside it, one module per structure: `notes.rs` (a note and a roll's list verbs), `clips.rs` (a lane, a box on it, a curve over either, and the payload each list reports as), `points.rs` (a break-point, its value axis and the edits that move one). The boundary is stated negatively, which is what makes the layer worth separating: **nothing here names a `Rect`, a `View`, a `Draw` or a `Metrics`** — a module that took one would be a drawing again. It exists because three applications are being built over one document and the *structures* are the part they share, where the pictures are not: they were written under `graphics/`, beside whoever drew them first, so the module whose name says drawing held the model, its edits and its picture |
| `src/host/world.rs` | The **world**: the read-only per-frame facts no widget owns — the bus source, the queried node trees, `server_attached`, the sample rate and clock, the pointer, the timeline groups — handed to every element beside its `Draw`. It grows when the host learns a new fact about the outside, never when a widget is added; a widget's own interaction state is not in it and lives in the widget |
| `src/host/frame/` | The one frame renderer: places the tree (`layout`), builds the flat-geometry mesh and uploads the heavy GPU views. **Both fronts call it**, so the browser is pixel-faithful by construction. Split by direction: `items.rs` snapshots each data-driven widget out of the tree in one walk, `draw.rs` runs the three mesh passes over those snapshots, `mod.rs` holds the GPU slots and `render` **A window keeps its picture, and a tick draws what moves.** A frame is five batches (`base`, `over`, `live`, `standing`, `top`: `standing.rs` cuts what stands over the widgets, a scroll bar or the hand on a dock, in two, the part over a live layer drawn after it and the rest in `over`), and all but `live` are a function of the tree, the host's state and the world *minus* what moves on its own: the clock and the fed values. Everything an element draws from those is on its **live layer** (`Element::draw_live`, declared by `Needs::live`): a playhead, a track's meters, a page's cursor, a control that reads a bus (`reads`, drawn on its live layer whole), a reading written many times a second (a `label` with `live`, whose `text` is a live prop; the status bar's figures of the server, a `live` section as wide as its widest digits, which the bar under it leaves to that layer, so a reply draws the live layers alone and a figure that grew a digit asks for a whole frame). So a front says what each redraw was asked for (`Batches::want_whole` for a reply, a resize or a change of the whole window, `want_parts` for a set or a gesture that changed some widgets, or `want_live` for a tick and a live prop) and `render` draws the least it may: asked for what moves alone, over a picture it kept (`Kept`: the placements of the live elements and the heavy views' snapshots), it rebuilds the live mesh, uploads that, and has the card copy the picture it keeps under the live layers (`underlay.rs`: everything but the live layers, in a texture of the window's own, drawn when a whole frame changed it) and draw the live layers over it, multisampled in the boxes they cover through a small atlas (the boxes packed into it, and it about the size they need), so the card's work follows what moved and not the window's size; a pane's texture keeps its pixels between frames, so there the copy goes only into the boxes the live layers were in and are in now (`Underlay::changed`, the one list of the rects a frame changed in its target), and only a surface, which keeps nothing past a present, is copied whole; and when the live mesh is where it was to a quarter of a pixel, it draws nothing, so a window's frame rate follows how far its lines moved. **A view the host moves is a frame of its own** (`Batches::want_scroll`, `scroll.rs`): a group that follows the playing cursor continuously is held to whole device pixels of its axis (`Follow::start_for`, from the width the frame noted, `TimelineGroups::note_px`), each member says which part of its own drawing moves with the axis and how near its ends the picture is pinned to the rect (`Element::scrolls`), the frame cuts that by the member's clip and draws again every row a widget off the axis reaches (`items::uncovered`, kept with the picture as `Moving`), and, over the layout the picture was drawn in and no other, it moves the kept picture by those pixels into a second texture, draws the strips the move uncovered as rects of the picture drawn again (`rects.rs`: each rect the window drawn with every clip narrowed to it, `picture_of`, so a widget that draws nothing in a rect (`parts::draws_in`) is cut away and never asked, a rect asks only what it draws (what a scroll moves and where a hand holds are a whole frame's to ask), and what a widget asks of more than its rect, the sizes its layout measured, a trace's answer over its whole span and a multitrack's boxes on screen, is asked once a frame (`graphics::once`); every rect packed into one atlas, drawn in one pass multisampled and copied into place) and swaps the two textures; a body whose move is not whole pixels is drawn again; a zoom, a layout changed, a member that cannot say, a dialog or a band over what moves draws a whole frame (the rules are a decision, "A moved picture moves what changes with the view alone, decided by the frame"), and a test compares a scrolled frame with the whole one (`a_scrolled_frame_is_the_whole_frame`). **A change of a few widgets is a frame of parts** (`Batches::want_parts`, `parts.rs`): the host's doors mark what they change (`host::damage`: `Host::widget_mut` and `Host::widget_kind_mut`, the doors a gesture, a focus and a hover take, mark the widget; a door whose answer says what it changed marks only that (a sweep marks the element whose own selection it changed); a set of a widget's props marks it only for what differs from where the widget stands, and a set of a group's key (`cursor` with the rest) reaches the group alone, its document as last set under what a hand left it at, so an owner that corrects a whole panel after an edit draws again what moved; `Host::window_def_mut`, a def and a theme mark the whole window; `Host::tree_unmarked`, a tick's door, marks nothing, and a tick answers what it moved), the frame adds the widgets that read what changed of the host's state since the picture was drawn (`parts::Seen`: the focus and its ring, a caret's blink, a group's view, cursor and selection, the pointer, what the hand lights, a marquee, the status line; how long a group's axis runs past what is shown is drawn by nothing), and a drag's step marks its element held (`Host::widget_held_mut`), drawn again where what the hand holds was and is (`Element::in_hand`, asked of every element after each frame, kept with the picture and moved with it) rather than whole, and not again for the pointer it reads; a view on a group whose selection or position cursor moved, and one under a pointer that moved, is drawn again where the change reaches it (`Element::reached`, handed what its picture was drawn reading: the columns of its body an edge or a line moved through, `graphics::selection::moved_columns`, and what it lights under the pointer), the frame answering for a pane and a ruler, and a group changed past its marks draws its members whole; an element that answers nothing is drawn whole, and, over the layout the picture was drawn in, draws the rects they cover again into the kept picture through the same rects as a scroll's strips; marks of the whole window, a placement moved, a dialog, a change of what no one widget reads, rects over most of the window or under a band draw a whole frame, and a test compares a frame of parts with the whole one (`a_frame_of_parts_is_the_whole_frame`). A scroll frame draws what changed beside the move the same way (`parts::changed`), so a drag held against an edge moves the picture by whole pixels of the axis and draws the strips and the boxes in hand; the rects of a frame are cut apart before they are drawn (`scroll::pixel_boxes`: of two that meet, the one cut in fewer pieces gives way), since each is cut out of one mesh of all of them and what is translucent where two met would be drawn twice; and each rect is a picture of its own, so the fewer the better. A group's view is held to whole pixels of its largest body (a body of another width moves by part of a pixel and is drawn whole, so that one is a thin ruler and not the tracks), and the desktop's edge scroll steps by the time since its last step, as the page's by its period, however often the loop wakes. What the bar says under the pointer is the window's and no rect's, asked once a frame of rects of a picture of the pixel under it (`rects::prepare`), and the bar is drawn again with whatever else a frame draws and whenever the pointer moved. Whole wins and silence is whole: a frame nobody of the host asked for (the platform's) is drawn whole, a dialog keeps nothing (its window's lines are under the scrim), and a picture drawn before the glyph atlas was packed again is not kept. An element that reads a bus, a level or a tap and does not say `live` draws its window whole on a tick that moved it, and only then: the tick answers which layer each element that moved is drawn on (`live::Moved`), so a meter moving beside a still element in the picture draws the live layers alone (`live::tick_frame`). **Inside a whole frame, an element that draws much from little keeps its picture in parts** (`paint::KeptParts`): each part is a mesh built once and copied while the key it was drawn from (where it is, its ink, the theme, the sizes, the text's generation and the part's own state) stays the same, so a whole frame costs what changed; a part is kept with the clip it was built under, and a rect of the window, whose clip is narrower, copies it cut (`Mesh::append_cut`) and leaves it kept. The score keeps its ink a staff to a part, with the selection and the edit cursor drawn fresh under it, so a press that selects copies the page and a drag draws its own staff again; the multitrack keeps each box, its frame and its body (a roll or a page), so a drag draws the box under the hand again. The measurement and what it was against are in `crates/clausters-gui/PLAN.md`, "A window repaints whole for a line that moves in one view". |
| `src/host/dock.rs` | **The dock**: several windows drawn into one surface, each a **pane** in a rectangle of it (`--dock`, `GuiBridge.dock`). A pane is a window with no surface of its own: `Gpu::pane` gives it the dock's device and a texture its frames are drawn into by the same `frame::render`, and `Composer` copies every pane into the surface with the copy the kept picture uses (`frame::Copier`), so a pane's picture is the window's by construction. What a pane holds of its own size on the card is made by the frame that draws it (`Gpu::fit`) and let go when it goes behind another's tab (`WindowRender::rest`), so a pane out of sight costs its data and no picture, and several sizes said between two frames make one set of textures. `dock::tree` is the layout as data — splits whose leaves are groups of tabs, the moves over it (`join`, `split`, `select`), its JSON — and `Dock` measures it and holds the hand: the pane under the pointer, the one a press holds until its release, a divider or a tab being dragged and where it would land, the pane the keyboard goes to; it draws its own chrome (`dock/chrome.rs`: a group's strip is a `choice`'s row of tabs). `dock/bar.rs` is a panel's bar (grip, title or tabs, menu button, close mark) and the dock's menus, lists of the popup layer (`Owner::Dock`) drawn by the frame's list painter. `dock/pages.rs` holds the pages, a layout each with the shown one's in `Dock`, and the page strip: a window's `dock_page` makes it an application, alone on a page of its own with no panel's bar over it. `dock/edges.rs` holds the windows along the dock's edges (a window's `dock_edge`: an application's bar or footer, outside the panels and on every page) and what floats over the dock: each pane's popups are placed against the whole dock (`Host::popup_area`), drawn by its frame into a batch of their own (`Batches::float`) and joined over the chrome, and over the dock's own menu and tips (`Overlay::hand`, a batch over the bars'), by `Dock::picture`, which keeps what each covers so the hand reaches that pane there. A pane's dialog floats the same way, and the heavy views in it (a spectrogram, a shader `canvas`), which only the pane's pipelines draw, are drawn by the pane into a texture of the card's size (`frame/dialog_layer.rs`) that `Composer` copies over the card, rectangle by rectangle, before the batches drawn over the dialog. `Host::show_menus` (`menubar.rs`) puts the menu of the application on the page shown in the edge bar in place of its own (`MenuShown`), and both fronts call it as they settle the dock. `dock::call` is the wire's door (`/gui_dock`). All of it is shared by both fronts, and so is what they do with it (`host::front::dock`, the `Docked` trait over `Front`): route an event to the chrome or the pane it reaches, tell a pane behind a tab it is not seen, settle the shells after a move and carry out a call. What each front adds is its shell -- a window of the platform or a canvas, how its surface comes up and is drawn -- and how a window moves out of the dock into one of its own and back (`move_window`: its GPU state is built again where it goes, what it carries kept) (`gui/dock.rs`, `web/dock.rs`). |
| `src/card.rs` | **What a window holds on the card, freed when it is dropped** (`OnCard`): over the browser's WebGPU a dropped texture or buffer waits for the page's garbage collector, so what is made again as a window lives is held in one, listed as it drops and freed where no pass is open (`free_dropped`). A new texture or buffer of a window's is held so |
| `src/host/{gui,web}/device.rs` | **The device of a window**: asked for, watched (`Gpu::watch`, the one place wgpu's lost device, its errors and a surface lost for good are heard), and asked for again when the platform takes it back or it has no memory left. Everything of the window is built on the new one from the trees, and what a picture was read from (a file, a buffer, a list) is read again, so nothing open is lost. `host::front::device` holds what both share: whose surface it is (`SurfaceOf`) and when losses close together say that the same again is no help (`Losses`). There the desktop falls back to a software adapter where the machine has one, and otherwise keeps asking, its windows staying open meanwhile (`Darks`); a page says so and asks for no other. Over WebGL the context is the browser's to give back, and the page waits for it (`ContextWatch`) |
| `src/host/clipboard.rs` | The host-wide typed clipboard (`Clip`), kept on the `Host` so every gesture reaches it, and the `SystemClipboard` seam a front attaches: **text crosses, the rest stays** -- a string put on it is written to the platform's clipboard, a paste first takes text another program copied since (read at the paste, never per key), and what only the host reads (samples) stays its own. The primary selection rides the same seam, with the host's own beside it for a front that has none. The native front's implementation is `host/gui/clipboard.rs`; a page attaches none |
| `src/host/{gui,web}/` | The two fronts: native (winit/wgpu, sockets, mmap) and browser (canvas/WebGPU, WebSocket, fetch). Event *sources* and *sinks* only. **Split by the same roles**, so a change lands in the same place on both sides: the app's state and event loop (`mod.rs`/`app.rs`), the per-def surface (`windows.rs`/`canvas.rs`: a window of the platform or a canvas, around the one `WindowRender` and the frame `host::front::window` draws), the platform's part of the one front (`front.rs`: `host::front` reads the host's effects and hands a window's input to the shared gesture machine once, for both), what only the page's input has (`web/input.rs`: a finger, the keys its composition field did not take), the audio-server leg and what comes back over it (`serverleg.rs`), and each front's own entry — the native `run`, the browser's `bridge.rs` + `bulk.rs` (a URL fetch where the desktop maps a file). The native front also runs a host with an **application in its process** (`run_local`): the application is handed a `LocalLink` and is a client of the host as a script is, its packets and the host's replies crossing the process as messages, with no bytes between the two (`ClientId::Local`); the code editor (`crates/clausters-editor`) is one, and its decision is in `docs/decisions.md`, "The editor's application is a client of its host, linked in the host's process". The browser front has several clients as well: the page's own script, and each client the page links to the host from a worker or another module (a session, the editor's application in its page), each **told apart by the number the page gives it** (`ClientId::Web(n)`, fed with `GuiBridge.feedFrom` and drained with `pollFor`), so a reply reaches the client that asked and an event the client whose window it is, as a socket's do natively. **Both keep one surface per `window`-rooted def** — a desktop window, a `<canvas>` in a document — keyed by def id, with a wgpu surface, a size, a pointer, a gesture state and the scope/window/spectrum histories each |
| `src/host/web/`, the instance seam | A page holds **one host by default and more when a caller asks**: `start()` returns one instance, and `WebHosts` multiplexes them behind the single `ApplicationHandler` winit takes, routing user events by `HostId` and window events by whoever holds the `WindowId`. The event loop is all they share — winit allows a page exactly one, and it drives any number of windows — so each instance keeps its own `Host` (and widget-id space), audio-server leg, canvases, buses, taps, tick and fetches, and two clients in one document need no id range partitioned between them. `GuiBridge::close` releases one. The engine side follows the same rule: `server()` is the page's, `engine()` is a separate one |
| `src/host/bundle.rs` | The bundle's two halves, platform-agnostic and natively tested: the browser's boot **replay** (the persisted files as ordered OSC), and the **mount** — allocate what `bundle.json` declares from the host's own id tables (`Host::mount_ids`: the id spaces its voices and its monitor allocate from, and its own widget ids), resolve the template's holes through `clausters_core::formats::bundle`, lay out what to send. `--standalone` mounts through it, so the desktop and the tab resolve one directory identically |
| `src/host/bind.rs` | The destination a widget's value can have instead of the script: the **audio server** (an OSC address plus its fixed prefix — the low-latency path). The wire keyword (`"server"`) is what keeps another destination addable without a new command |
| `src/host/parameters.rs`, `host/concerns/parameters.rs` | The value of every control and who is heard (`clausters_editing::parameter`): a control's own, or one a def **declares** (`params`) and several widgets name. A declared one is a record of its own in the registry, read into every prop that names it before the tree is built (`declare_params`) and joined to its views and readers after (`join_params`); what moves it is told to the rest in one pass (`spread`), which sets props and never another parameter |
| `src/host/popup.rs`, `src/host/menu.rs`, `src/host/menubar.rs`, `src/host/header.rs`, `src/host/strip.rs`, `src/host/chrome.rs` | **What opens over a window, and what a container shows of itself.** `popup.rs` is the popup layer: one stack of lists per window, owned by the host and placed by **one function** -- inside the work area, flipped and held at the edges, scrolled when taller than its place -- that the frame draws with and the gesture machine hit-tests with; so are a tooltip (`place_tip`, over what it is the tip of) and a note an element shows of its own accord (`place_note`), whose hover card's scroll and selection are the host's (`Card`), since the element only says what the card holds. `menu.rs` is the tree of entries a menu prop carries and the pick that writes a check's state back into it; `menubar.rs` the band a window's `menu` is drawn as, taken out of the content area the way the status bar is; `header.rs` the band along a window's top its `header` element draws its strip of tools in, the first band taken off -- in a dock the middle of its panel's bar, which the dock leaves to the pane (`Dock::band`), so a panel has one header. `chrome.rs` is the geometry of a group's title strip (drawn as a panel's bar, by `graphics/bar.rs`, the one drawing of a bar the dock's chrome also calls), a split strip's dividers, a plane's scroll bars and where a dialog begins in the placements -- dialogs are placed last, so "the dialog and what is in it" is a tail of the placement list, and the hit test, the tab ring and the frame read it as one |
| `src/host/actions.rs` | **What an action reads as in a window.** The window's `actions` prop is its owner's readings (`clausters_editing::verbs::ActionState`), kept as sent; this resolves what only the host knows -- the focused element answering its own editing first, the selection the addressed view holds (`Element::holds_selection`, else its axis), a paste read against the clipboard, a dialog up (`Host::dialog`) and which verbs of its table a window offers (`Host::offers`) -- for the one check a key, a tool, a menu entry and `/gui_verb` all pass (`gestures::keys`), the marks a menu list opens with (`gestures::popups`) and a tool's look (`frame::items`) |
| `src/host/status.rs`, `src/host/diag.rs` | **What the host says, and to whom.** `status.rs` is the band along a window's bottom edge, one line of sections placed by one function the frame and the hit test both call (`row`): the owner's (`status_items`, a dot, an icon, a text, a verb), the reader's choice of which show (kept by the host, once for every window), in a dock the footer's speaking for the pane with the keyboard (the front tells the host which panes carve none and whom the footer speaks for, `settle_status`), and between them the hand's own history: every event the host emits (at the one place an event is stamped), every value that leaves by a binding instead, and every `reason` an acknowledgement carries, collapsed by widget-and-verb so a drag is one line rather than four hundred. Nothing of it crosses the wire: the host already knows what it did, so asking a client to send it back would be telling the host something the host said first. `diag.rs` is the other audience — what the host says about its own working — and it is one door because `tracing` was only half of one: the native binary installs a subscriber and a page installs nothing, so a hundred diagnostics printed in a window and none of them in a tab, which is the kind of native/browser difference the crate treats as a defect. `warn!`/`info!` survive a release; `debug!` and `note!` are compiled out of one, arguments included, and `note!` also writes its line onto the window's status bar, where somebody debugging is already looking |
| `crates/clausters-gui-draw/src/paint.rs` | The one drawing primitive: a `Mesh` of flat-colored triangles in physical pixels, uploaded and drawn by a `Painter` (`src/painter.rs`, the GPU half, above the drawing base) in **one** call per batch (the glyphs of a `font-atlas` build ride the same batch as a second vertex list). Beside the clip rectangle it carries an `Ink` — the widget's resolved **opacity** and its **corner radius** — set once per placement by the frame and applied to the whole run of triangles that widget emits, so no draw function grows a parameter and no element learns it is being faded. The fade is per-primitive alpha and the rounding is tessellated into the same mesh: both were chosen because neither splits the batch, which is the crate's whole performance argument. Antialiasing is the other half of that rule and lives one level out — MSAA on the window's pass (`crate::view::Target`, `--msaa`), one attachment per window and nothing per widget |
| `crates/clausters-gui-draw/src/{rect,draw,path}.rs` | The rest of the drawing base: the rectangle every pass places, clips and hits by; the context a draw function takes (the batch and the two role tables, together because the face draws into the batch and the size roles measure the face); and an outline's SVG path, scanned, filled and flattened, which the face's symbols and the score's glyphs both draw |
| `crates/clausters-gui-draw/src/theme.rs` | The color roles: every chrome color as a named function (`accent`, `field`, `selection`, ...) in one `Theme` per host — no paint site names an RGBA literal. Two looks, `Theme::dark` (the default) and `Theme::light`, over neutrals that reach neither black nor white, picked by a table's reserved `look` key; the specification's own token names (`foreground`, `border`, `ring`, ...) are aliases of the roles (`ALIASES`). A window's table is resolved from the layers `src/host/style.rs` keeps: `--theme` and `[gui.theme]` (native), then `/gui_theme` (both), each with its applications' |
| `src/host/layout.rs` | The one placement pass: a tree into rectangles, in **physical** pixels. Each placement keeps the index of its container, so an ancestry is walked back rather than searched for (`interact`'s chain). On a `row`/`col` main axis it resolves explicit size → explicit `weight` → the widget's natural size → a share of the leftover; the cross axis fills. A **container** is elastic there unless it carries `hug`, in which case its natural size is the composition of its children's (`Widget::hug_size`: a row sums along its axis and takes the largest across it, a stack takes the largest of every page) — one bottom-up walk over the same pure functions, not a measurement pass, and the only place a size may read a widget's *content* props. And a wanted size has a **floor** at the other end (`Widget::floor_size`): a strip shorter than what its children asked for takes the deficit back out of the difference, in proportion to what each one offered, so the last child is squeezed rather than placed off the edge. What is given up is the widget's own answer — a labelled control drops its label strip and keeps its body, the same term the drawing stops reserving — and a widget that offers nothing keeps what it asked for, the strip overflowing visibly instead. No measurement, no constraint solver, and one pass: a navigation group's shared gutter is the widest any member asks for, and a value ruler asks for its role's width and never for its labels' — they shrink to fit it (`font::fit_scale`), since a gutter that grew with the digits a zoom wrote moved the picture beside it. It also places the **time containers**: a lane puts each clip at its span on the navigation group's window, a clip gives its bodies its whole rectangle and its own local `[0, dur]` window, and every placement carries the axis it was placed on (`Placed::time`) so the renderer and the hit-test read one resolution of it. It also owns the units seam: the wire's own lengths are **logical** and reach physical pixels through the window's `ui_scale`, except inside a `scroll` workspace, whose content plane is physical (it has a zoom of its own and its pan is written in pointer pixels) |
| `crates/clausters-gui-draw/src/metrics.rs` | The size roles: every chrome size as a named function (`pad`, `gap`, `control_h`, `track_thick`, `ruler_h`, `text_scale`, ...) in one `Metrics` per host — no layout or paint site names a number, the twin of `theme.rs`. It also holds the specification's tokens: the type scale (`type_xs`..`type_lg`, pixels to the em, which `font::em_scale` turns into a scale), the radii, three lifts of elevation whose layers `Metrics::shadow` gives (drawn by `Draw::shadow` as `Mesh::soft_rect`s) and each component's insets and extents. Its defaults are **one compact scale** around a line of control of 18 logical pixels, nearly every length a multiple of 3, so it is whole at the scales a desktop is set to (constant data, never arithmetic on a frame); one `scale` multiplier is the whole density surface. Overlaid from `[gui.metrics]` (native) or `GuiBridge.metrics` (browser). The host's table is **logical**; `Metrics::resolved` turns it into the physical table a window paints with, at that window's `ui_scale`, re-quantized per family — once per scale change, so HiDPI costs nothing per frame. `Host::metrics_for(def_id)` is the door every layout, paint and hit-test site reads; the shell writes the scale through `Host::set_ui_scale` (winit's `scale_factor`, the page's `devicePixelRatio`), because the agnostic core may not ask a platform |
| `src/host/keymap.rs` | The key table: which chord performs which **verb**, one `Keymap` per host beside the theme and the metrics — no element names a key. Defaults overlaid from `[gui.keys]` / `--keys` (native) or `/gui_keys` (both). The host performs the verbs in `Verb` (an element's through `Element::verb`, the window's in the gesture machine) -- the vocabulary the applications share, which their menus and tools name too (`clausters_apps::chrome`); any other bound name is the application's and is reported to the window's owner, or as the pick of the bar entry that names it. A menu shows each entry's chord from it. A binding may belong to a **scope**, a sub-table read first in a window whose `keys` prop names it -- how the score editor's note entry has its own letters -- and Escape is bindable only there. **The table is three layers**: the host's own rows, what applications declare (a window's `verbs`: a scope's verbs, default chords and the words a key sheet shows them with -- the host names no application), and what the user and scripts bound, laid over a declaration whenever it arrives. `sheet` is what F1 shows: the keys in force in a window, in those words |
| `crates/clausters-gui-draw/src/font/` | The embedded bitmap face, drawn as pixel quads into the same mesh as the rest of the chrome — no texture, no second pipeline. A 5-column cell with a **7-row body** (the height a line reserves, `font::height`) plus the rows a diacritic may take above it and a descender below: ink outside the body is *overshoot*, the way a real typeface exceeds its cap height, which is what let both cases and Latin-1 land without moving a rectangle. Latin-1 is **composed, not enumerated** — a base glyph plus a mark placed over its own topmost ink, so a lowercase accent sits inside the body and only a capital's lifts into the ascent. The dependency runs **cell → face**: `metrics::CELL` is declared (12 logical px, fixed by a test), never derived from the glyph box, so a typeface may change without relaying out a window. `font/atlas.rs` is the face a host draws with, behind the `font-atlas` feature (on by default): an outline typeface -- the subset of DejaVu Sans the drawing base carries in `assets/fonts/`, which each shell loads as it starts, or one a command line or a client names -- rasterized on demand into **one coverage texture per window**, sampled by a second pipeline (`paint_text.wgsl`) that exists only in that build. The bitmap face is the floor under it, and is drawn on whole screen pixels whatever size is asked (`font::bitmap_pixel`). It rides the same declaration — a scale rasterizes at the pixel size whose *cap height* is the body box, so a capital is exactly as tall as the bitmap's and no layout follows the typeface — while a **string**'s width is its shaped width, asked for where the string changes and never in a layout pass. **Text is shaped** (`font/shape.rs`): a line is split by the bidirectional algorithm into visual runs, each run by the face that draws each grapheme cluster (the host's, then the faces it falls back to: the embedded DejaVu subset and a Noto Sans Devanagari subset), and each piece shaped with `rustybuzz`; the atlas is keyed by face, glyph id, pixel size (fractional, to a 64th) and the quarter of a pixel the pen stands at -- glyphs are placed to a quarter pixel and rasterized for it, and the text pipeline corrects each coverage for the ink's luminance as a browser's text does (`docs/decisions.md`, "Text is drawn as a browser draws it") -- and the width, the drawing, the ellipsis and the wrap all read the one shaped run, kept per string and size until the text's generation moves. The face itself arrives through the `FontSource` seam and is optional at runtime too: with the feature compiled in and no face loaded, every measurement and every quad is the bitmap's With a face loaded (`font/atlas.rs`), text is textured quads from a coverage **sheet** that starts at 64 rows and doubles as it fills, up to a megabyte, then packs again (a new *epoch*). A glyph's coordinates are texels of the sheet rather than fractions of it, and the shader divides by the texture's own size, so the text a window has already uploaded outlives every growth. A window has **one** copy of the sheet for all its batches (`painter::GlyphSheet`, shared through `Painter::sharing`), as high as the atlas is, and a sync copies the rows written since the last one. |
| `src/host/interact/` | Pointer logic over the typed tree — hit-test, value writes, the edit-back payloads — shared by both fronts. A hit carries the **chain** of containers over the point, each naming the coordinate system it gives its contents (`Coords`: layout for `window`/`panel`/`stack`, a plane for `scroll`, a `TimeAxis` for every timeline view — its body, its navigation window and its vertical axis) and the **gesture table** it declares, so a gesture reads the plane it pans or the axis it locates on instead of laying the window out again to search for it. Split by the **question** each part answers, since that is what a gesture asks one at a time: `coords.rs` (in what system? — the vocabulary and its arithmetic, the one file here that never mentions the `Host`), `hit.rs` (what is under the point? — the layout pass and the per-element hit-tests), `edit.rs` (write it — one door per element) and `read.rs` (what does it hold, and what does it report? — the live values and the edit-back payloads). `mod.rs` re-exports what the fronts use, so a caller never names a child |
| `src/host/gestures/` | The one press → drag → release → wheel state machine **both fronts drive**: it mutates the `Host` through the `interact` doors and returns `GestureEffect`s (emit/redraw/release-pointer) for the front's own sinks, so every editing gesture behaves identically on either platform by construction. A press runs the **containers' plans** over the chain, innermost first (pan / select / locate / hand it to the element, each step free to decline and pass the press outward), so the axis' gestures exist once for the five timeline views instead of once per kind; the element step is where a widget's own behaviour lives. The **marquee** is one of the container's, everywhere: the machine holds the anchor and the frame draws the rectangle, and the only part an element answers is what fell inside it (`Element::select_in`) — a press being a rectangle of no size, which is what makes a click let go on every view by one rule. It was written three times before that (a patcher's boxes, a roll's notes, a lane's clips) and the three disagreed about the modifier, about whether a press clears and about what counted as inside. **The click is the machine's for the same reason**: where a press landed on the time axis is read once, at the press, and a release that never left the hit slop puts the window's one cursor there — whatever took the press, so a clip, a note, a roll's grid, empty lane space and a ruler all locate by one rule and the content never moves the cursor (the steps that answered for the pressed pixel themselves — `locate`, `marker`, `sample`, `draw` — cancel it). While the transport is running that same click re-anchors the sweep, because the drawn cursor and the playing one are one thing. **Two steps, because they are two selections**: `marquee` selects the objects a rectangle covered (a multitrack's clips, a patcher's boxes) and leaves no picture behind it, while `select` sweeps a *time range* — a span the navigation group keeps, drawn as a band, looped by the transport. A multitrack's plain drag is the first; the second is a real and separate selection over the same lanes, asked for by name. Split by **phase**, because that is how a gesture is read and changed — a variant's press, its drag and its release are three arms in three matches: `mod.rs` is the `Drag` enum and the state, `press.rs` (the plans, then the element — where every drag is opened), `drag.rs` (what a held drag moves, what its release delivers, the edge-scroll tick), `wheel.rs` (the phase that opens no drag). Beside them: `effects.rs` (what a gesture delivers — the one bound-vs-event decision), `nav.rs` (what it reads and moves), `keys.rs` (the keyboard half, and the **one key dispatch both fronts call**, `press_key`: the popup layer, Tab to the ring, the focused element's raw key, and only then the key table — the verb it names offered to the focused element, the element under the **cursor** (which is where a view's block operations are addressed), the window's **`main`** element, the window, and last the window's owner; a name the table does not hold is offered as a command of the element's own, `Element::command`. **A tool and a menu entry are the same dispatch with no pointer** (`Gestures::command`): a `button` with a `verb` asks for it in its `Events` (`and_command`), a bar entry holding no state performs its verb, and an element's own context menu (`Element::context_menu`, asked at the point the secondary button landed) performs its entries on that element), `focus.rs` (the ring itself, and the one door that moves the focus), `carry.rs` (**a drag between elements**: an element's drag asks for a carry, `Events::and_carry`, and the machine holds it from there -- the element under the pointer asked whether it takes it, `Element::carry_over`, its proxy drawn on the popup layer, the drop handed to the one that took it, `Element::carry_dropped`, and Escape ending it; over a pane of the dock other than the one holding the press, the front aims it there, `Gestures::aim`), `under.rs` (**what is under the pointer**, found once for the press and for the pointer's shape: the modal layers, the host's bands, the chrome, the tree, then the axis strips, a pane's bodies and whether a trace's samples are drawn), `pointer.rs` (**the pointer's shape**: the press's own question asked with no button down -- what `under.rs` found, the containers' plans and the element under the pointer (`Element::pointer`) -- and held by the press until its release; asked again when the window changes under a pointer standing still (`Front::repoint`: a `/gui_set`, a key, a modifier); the front sets it on its window, natively the platform's cursor and in a page the canvas's CSS `cursor`, both named by one list, `host/pointer.rs` -- the shapes the list has no name for, the roll's eraser and scissors, are the host's icons drawn into pixels on the processor (`outline::icon_pixels`, `Mesh::rasterize`) and set as the platform's picture, made once per size (`Cursors`) -- and in a dock the dock's chrome answers over its own parts and the pane under the pointer everywhere else, `Dock::pointer_shape`; and the tip of the place under the pointer, `Element::tip_at`, before the widget's own) |
| `src/host/elements/signal/` | The **signal element**: one element for every view of a signal — a *layer stack* over a *presentation* (the trace, a magnitude spectrum, the time-frequency texture, the phase of a stereo pair) of a *source* (random-access samples, or a bus read forward-only) with the *capabilities* the view offers over it, plus the table mapping each of the six wire names onto a point of that product. The one leaf that needs a directory rather than a file, and its children are the trait's own questions: what a `/gui_set` means to it (`apply`), what it loads (`bulk`), what it hands its GPU slot (`slot`), what it accumulates between ticks (`live`), the frequency axis it alone measures (`freq`), the band it reserves left of a shared axis (`chrome`), what it is inside a clip (`body`) |
| `src/host/graphics/` | **The drawings**: what a visual thing looks like, and where a click on that drawing lands — pure over a `Draw` (the batch plus the two role tables, `clausters_gui_draw::draw`), unit-tested without a window. What each thing *is* and what a hand does to a list of them is `host/structures/` beside it, and the two meet at the numbers: `pianoroll` maps a pitch to a row and a cursor to a note, `bpf` maps a value to a height, `multitrack` lays the rows of a stack out. The boundary is stated negatively, which is what makes it worth separating: nothing here names the `Host`, the `Element` trait, a props map, OSC or a GPU device, and the dependency runs one way — an element reads its drawing, never the reverse. A parallel tree rather than a file beside each element because the cardinality does not match: a drawing may serve several elements (`controls` draws eight), an element *and* a container's body (`pianoroll` draws the notes of both the `notes` leaf and the multitrack `clip`'s roll body, so the two never disagree), or no element at all (`track` is a container, and its lane is still drawn here) |
| `src/host/document.rs` | What a window's message is as the applications read it: an OSC atom as JSON. |
| `src/host/instance.rs` | **What a host plays through a server**: a score editor's render, on an event lane of a transport of its own (`clausters_editing::notes_playback::NotesPlayback`), and the take monitor's steps (`play.rs`). Each answers **steps** -- messages, and the replies some of them wait for -- and this module is the socket: it pushes them into the crate's `clausters_editing::run::Runner`, sends what it says may go out, each to its server, and hands it every reply `Host::on_server_reply` brings from either front, with the leg it came in on. The ids are the host's spaces (`ids.rs`) |
| `src/host/ids.rs` | **The ids of the widgets the host opens for itself** — a roll over a multitrack's sequence, a mounted bundle — from a table of its own past the window its clients allocate from (`clausters_core::wire::widgetids::HOST_BASE`), and **the node ids, buses, buffers and transports the host allocates** on the server it plays through, by the one client policy (`clausters_core::wire::ids::IdSpaces`): sized by `ServerShape::DEFAULT` until the `/server_query.reply` reshapes it, and sliced by the share a launcher gives (`--id-share`, the page bridge's `id_share`) when a script allocates on the same server. `Host::on_server_reply` is the door both fronts call for every reply: a `/node_end` gives a node id back, the server's shape reshapes the spaces, and the multitrack's waiting step is offered the rest. `Host::on_link_attached` registers for node ends and asks the shape, on every link, whoever launched the server; the monitor's defs go with its first play, sent by its playback |
| `src/host/play.rs` | The **take monitor**, for a window that draws samples with no application behind it: the audio editor's playback (`clausters_editing::audio_playback`), held by the host on a transport of its own, allocated from the host's id spaces when it first plays, so a take pane never moves a multitrack's position. Every take it has played stays made and paused, the one played last is the focus, and the output beside them meters and declicks. The space bar plays from the position cursor to the end of the take or the selection — the transport's end mark, which the engine stops on and locates back from — or, with `L`'s loop on, repeats; a second press stops it back at the position cursor, and placing the cursor while nothing plays cues the transport there, so the play cursor stands on it. A window that says `plays` is its owner's, and the space bar is then the window's `play` verb with the loop beside it. A pass the engine ended is told from a stop this host sent by counting the stops it sent (`play::Follow`) |
| `src/host/voices.rs` | The voices the host plays on an element's behalf: the `/synth_new`/`gate 0` a held key sends. The node id is the host's like any other (`ids.rs`) and comes back on the `/node_end` of the def freeing itself. An element only **declares** a voice (`Element::voice`); allocating, sending, remembering and releasing it is the host's, which is why the OSC is here and not in the keyboard's drawing — a model may not name the wire |
| `src/host/graphics/signal/` | The four pictures the signal element can be, the stack that layers them and the one column source under all of them: `layers.rs` (re-exports `clausters_apps::view::layers`, the shared vocabulary and validator used by the audio application and the host; **the layer stack**: what is drawn on one body, back to front, at what weight and on which vertical — with the axis-claim rule that refuses two layers measuring two quantities on one y), `trace.rs` (**the** renderer of a signal against time — the single min/max-per-column answer and the one drawing pass over it, which the navigable waveform, a clip's inline take, the static plot and a meter's history all reach the screen through, differing only in the three coordinate maps they hand it), `plot.rs` (the framed static view: rulers, lanes, auto-fitted range, what the cursor reads and its mark), `spectrum.rs` (the per-frame magnitude curve with its averaging and peak-hold traces), `phasescope.rs` (the mid/side Lissajous figure and its correlation readout), `waterfall.rs` (the rolling transform of a retained live view), `gain.rs` (what a placement does to the level of the samples it shows -- a box's fades, level and gain curve -- applied by the renderer to the column it read, only what sounds drawn), `sum.rs` (a group's row as the sum of the columns of what reaches it, a nested group's columns kept for the frame and read once, and a sum of many parts kept between frames by level of the pyramid, each chunk checked against a hash of the parts and samples that reach it; a draw reads what is kept or folds a level from the one under it, and owes the rest, which the window sums after the frame while its loop waits, `WindowRender::fill_sums`) |
| `src/host/graphics/{controls,meters,textedit,nodetree,piano,pianoroll,bpf,patch,track}.rs`, `score/` | The rest of the models. `controls` is one drawing for eight elements; `pianoroll` is the note core (the notes, their mapping, drawing, hit-test, editing) **shared** by the `notes` element and the multitrack `clip`'s roll body, so the two never disagree; `bpf` is the same reuse for `curve` and a clip's automation body; `track` draws a container and no element at all |
| `src/host/graphics/selection.rs` | **The sweep**: what a swept selection looks like, wherever a hand draws one. One routine for the five views that let a hand sweep — the lane, the roll, the waveform, the spectrogram, the patcher's canvas — told only what the view's second axis measures (`Vertical`), which is the one question a sweep asks that a view answers differently: a full-height stripe where nothing restricts it, the rectangle the hand cut where something does. The **marquee** — the objects a rectangle covered — is drawn from the machine's own in-flight rectangle (`Grab::Marquee`) through `draw_rect` here, and is gone the moment the hand lets go. The edges follow from the same answer rather than a flag. It exists because the five had written the drawing themselves and had drifted: two arithmetics for the band's edges, a roll that swept a pitch band and drew a full-height stripe, a lane that drew nothing at all |
| `src/host/graphics/shape.rs` | The **round hit shapes** — the disc, the ellipse inscribed in a box, and the squared distance both are tested with (a distance here is compared and never reported, so the square root has no reader). Shared because the round things are spread across the catalog: a knob's dial, a break-point, a notehead, each of which read as its bounding box until this existed |
| `src/{waveform,spectrogram,viewport}.rs` | The heavy views and the navigation window (`View`). Only the spectrogram is a GPU view: its picture is a texture sampled per pixel. `waveform.rs` is the audio data (raw samples + peak pyramid per channel) plus a navigable view's vertical state; its picture is triangles in the window's mesh, like every widget's |
| `src/host/timeline.rs` | The navigation **groups**: the shared window/selection/playhead of linked views and of the multitrack's aligned lanes, as a model that names no widget |
| `src/host/concerns/timeline.rs` | What the host does with the groups when a tree is defined, a prop set, a take written or a window freed — it is also where a lane's span is left **unclamped**: a far edge belongs to data, and a lane holds none |
| `src/host/concerns/` | The root's concerns: the methods of `Host` over each model the layers below hold, one file per model, named after it (the actions' reading, an activity count, a binding, the disk's listings, a file request, a panel's history, the popups, the status line, the navigation groups) |
| `src/host/values.rs` | The plain values a widget's props are read into and the views draw by: a label's alignment, a ruler's unit, side and scale, a control's range, a clip's window onto its contents; and in `values/length.rs` a declared length and a text's size, each a number or a role of the size table |
| `src/host/protocol.rs` | The widget protocol's vocabulary: the `/gui_*` addresses, `ClientId`, a scripted pointer event, the readers of a message's arguments |
| `src/host/seams.rs` | The platform's seams: `Transport`, `DefStore`, `FontSource`, `BusSource` |
| `src/host/fetch.rs`, `src/host/frame/decoded.rs`, `src/host/native/shm.rs` | The data seams: a local resource is read from the disk (native) or from the storage or a URL (browser) and becomes what the element asked for in one place, a server buffer is pulled over the client leg, control buses are read from the shared segment |
| `src/host/native/` | The native I/O shell, one module a browser build leaves out: the client leg, the GuiDef store, the server fronts, the shared segment and the samples behind it, the embedded server, the mapped files, the bulk loader and the typeface file, each behind a seam the host's root names. The page fills the same seams in `src/host/web/` |

**The patcher draws two levels through one widget.** `src/host/graphics/patch.rs` is one
geometry — boxes with inlets on top, outlets on the bottom, a cord per `outlet →
inlet` — that serves both a **level-1** `GraphDef` (whole-node boxes wired by
server buses) and a **level-2** `SynthDef`/`FaustDef` (UGen boxes wired by internal
cords); they differ only in the cord *rate*, so level 2 adds `Rate::Init` (`ir`,
drawn dashed) to `clausters_core::graphs::patch::Rate`. The patch *models* are client-side
Python, matching the "value math in the core, but only what a headless client
shares" rule: `defs/patch.py`'s `GraphPatch` (level 1) compiles through the shared
`clausters_core::graphs::patch` cord→bus pass, while its `DefPatch` (level 2) is a
**read-only decode** of a def's in-memory graph (`from_synthdef` walks the UGen
graph one step deeper than `synthdef_ports`; `from_faustdef` walks the signal
tree) — it has no cord→bus pass, so the core carries nothing for it beyond the
rate. The **positioning lives host-side**: because a def is a DAG (fan-in/out,
shared sub-graphs, several `Out` sinks) rather than a single-root tree,
`host::graphics::patch::solve` is a small **layered (Sugiyama-style)** layout — layer each
box by its longest path down to a sink (so inputs land just above where they are
used, sinks at the bottom), insert a **dummy node** on every rank a long edge
skips (so each edge spans one rank and the wire *bends through the gap* rather
than cutting across the boxes between its rows), **order** each layer by
alternating barycenter sweeps (up and down, so crossings are cut at every level,
not just near the sinks), then **place** on the x axis by iterated barycenter
relaxation separated with an isotonic (pool-adjacent-violators) fit — which
spreads overlapping boxes around their shared centre instead of piling them
against one margin. The scroll workspace sizes its content to the graph's natural
extent but never below the viewport (`host::layout::scroll_content` asks the
element itself, through `Element::content_size` — the deliberate opposite of a
natural size, which may never follow the data), and the layout **centres** the
block in that area — so a
small graph sits centred in the window and a large one fills the content and
pans. Run on every box without an explicit `x`/`y`, so a client ships no
coordinates and the picture reads as signal flow; the panel frame hugs the boxes
and their bent wires. Every cord is drawn at **one width**; the rate is carried
by **colour** — contrasting primaries, audio red, control blue, init yellow (and
dashed) — a fat-vs-thin pair read badly. The white box band is framed by dark
port strips. The decode
still tags each box with a **role** used only for *drawing* (a `const` literal
gets the distinct `value_fill`). `some_def.plot_def()` opens either level in its
own window; the decode is faithful (`DefPatch.to_synthdef` reproduces the spec).

**The score widget draws notation the host cannot read.** `src/host/graphics/score/`
takes a **display list** — a SMuFL glyph-outline table keyed by codepoint plus
placed glyphs, strokes, fills and text in page units, each carrying the MEI
`xml:id` it came from — and tessellates it into the ordinary `Mesh` (outlines
and fills through `lyon`'s fill tessellator, strokes as the painter's own
thick-line quads), so notation costs no new pipeline and stays WebGL2-safe. The
engraving itself is the **client's**, but not any one client's: the whole layer
is shared. `clausters_notation` (a crate of its own, pure Rust, so it compiles to
wasm) holds all of the logic — the SVG→display-list walk, the MEI writer, the
timemap→cursor fold, and the editable `Score`: the order an edit is made in, the
reload that keeps the timemap honest, and the undo stack of MEI snapshots.
`clausters-verovio` is the **binding** under it: `Toolkit` implements the
`Engraver` port over libverovio's C wrapper, and building one (a resource path,
the options JSON) is what its `open` does. The split is drawn there because that
is where the languages actually differ — a page reaches the same engraver
compiled to wasm, whose exports are that same C wrapper, so it implements the
same port and runs the same state machine rather than a second one written in
TypeScript. `clausters-ffi` exposes both over the C ABI and
`clausters-core-web` over wasm, and each client is a thin shell over that
(`clients/python/clausters/notation/` is `ctypes` and
`clients/web/src/notation/` is `cwrap`, each plus the reduction of its own
`Event`/`Timeline` into a voice **and the building of them back out of a
performed note** — the one step that reads client-native types, and the seam a
richer encoding extends). The **score model** sits under the encoder
(`notation::model`, `ops`, `operators`, `edit`), and its two directions are the
same shape in both bindings: the model and an operation both cross as *data*
through one symbol, so a new verb costs no ABI at all, and the parity a binding
table cannot give is given by two catalog calls instead — `sheet_ops` for the
verbs, `interpretation` for the numbers the reading depends on. **The
reader** (`notation::read`) is the way back *in*: a document into the model,
which is what a score opened from typed text needs before any verb can touch it,
and one parser rather than one per format because the engraver normalizes
whatever it loaded to MEI first. **The
interpreter** (`notation::interp`) is the way back out, and it is in the core
for the reason every numeric rule is: what a staccato does to a length is one
implementation or it is two answers. It is the layer's own division — what is
written against what is heard — so a performed note carries both lengths, and
the one thing notation cannot carry, the staff-to-instrument binding, is made
explicitly by the caller at render time rather than inferred from the page. The engraver is built twice from one
pin (`third_party/build-verovio{,-wasm}.sh`, the same importer options), which
is what makes the two drawings comparable rather than merely similar, and
`clients/web/tests/notation-parity.test.ts` compares them. The host never links
verovio, and a second client in another language rebinds the same core rather
than reimplementing a line — the same "no engraving logic duplicated per language" split the value-math
rule makes elsewhere. Two derived structures ride along, both computed where the
knowledge is: the score layer folds the timemap into a **cursor track** (musical
time → page-x and the system's y-span), because only it knows the music; the host
builds the **hit index** (one page-unit box per identified primitive, glyph shapes
measured once per codepoint) when the list is parsed, because only it knows the
geometry. A press picks the smallest
box under it and reports the id, which is how a click on a notehead becomes an
element the driver can resolve in its own score.

**Editing keeps that split intact.** Dragging an element vertically is a pitch
edit, and the host expresses it in **diatonic steps** rather than a position: it
quantizes the gesture with the page's own `step` (page units per step, sent with
the display list because it follows the engraver's unit size), draws the element
displaced, and on release emits `"transpose" <id> <steps>` — a request. The
client applies it (`notation.Score`, a handle on the shared
`clausters_verovio::Score`, which holds the verovio toolkit open),
re-engraves and replaces the drawing with one `/gui_set display_list`; the
widget's chrome and selection survive that, and MEI ids survive the edit, so the
same id keeps naming the same note. The host still reads no notation: it counts
steps of a quantum it was handed. The displacement it drew stands until the new
page arrives — the host cannot re-engrave, so retiring it earlier would show the
old pitch for a frame. Native `DeviceContext`
rendering — feeding the same display list straight from verovio's C++ drawing
backend, skipping SVG — is a proven-viable alternative producer behind that same
seam; see [Decisions](decisions.md).

Four rules hold the design together, and breaking any of them is what a review
looks for:

- **Generic on the wire, typed in the renderer.** A GuiDef is `{id, type, props,
  children}` and nothing more. A new widget is a new `WidgetKind` variant plus a
  handler — the `/gui_*` vocabulary never grows for it, and an unknown type is
  laid out but not painted, so an old host and a new script still interoperate.
- **Never resolve the signal finer than the screen.** Work is bounded by
  `samples_per_px`; the expensive analysis (a peak pyramid, an STFT) is a *cache*
  reached through a local shared resource, never chunked over the wire.
- **Value math belongs to the core, display math to the host.** Anything a
  headless client could also want — envelope shapes, peak pyramids, FFT windows,
  scales, tempo/sample arithmetic, the oscilloscope's trigger alignment, a
  spectrum frame's decibel curve — lives in `clausters-core` and is *shared*;
  only geometry, hit-testing and chrome are gui-side. This is why the `bpf`
  editor and the server's `EnvGen` cannot drift: they evaluate the same function.
  The trigger (`core::oscil`) and the spectrum curve (`core::spectrum`) live
  there for the same reason, though nothing outside the host consumes them
  today: they are functions of a *signal*, and a headless client measuring one
  would want the same numbers.
- **Everything drawn is drawn by the host, and this is where a new figure
  goes.** A client names what to look at — `plot`, `scope`, a
  `waveform`/`scope`/`spectrum` widget in a GuiDef — and the host draws it. So
  a picture's own arithmetic (a row of pixel columns, an oscilloscope's display
  window and trigger alignment, a magnitude-to-decibel curve, the join that
  inks one column out to the next) belongs **in the host, or in the core for
  the host to read** — never in a client, in either language. Two clients that
  each compute a picture are two renderings of one signal that no compiler
  compares, and the difference shows up as a screenshot somebody notices
  months later. This is a rule about *placement*, not about ambition: anyone
  who would rather stroke their own canvas over the data paths is writing
  their own program, which is fine and is not a surface this project provides,
  documents or keeps in step. (Stated as a rule after the web client had grown
  one.)
- **Edit-back is a payload, not an address.** A view that writes data back emits
  `/gui_event <id> <tag> <flat values…>` — `"points"` for a curve, `"clips"` for a
  placement, `"wire"` for a connection. The widget tree stays the source of truth
  on the host side; the script's model remains the source of truth on the other.

### The host's modules and their layers

The host is one crate, so cargo checks nothing between its modules, and measured by reference most of it was one knot. The modules sit in **layers**, and **a module refers only to modules of its own layer or a lower one**. `crates/clausters-checks/tests/host_layers.rs` reads this table and every source file of the crate's library, resolves each path a file spells (`crate::host::paint::Mesh`, `super::font`, a `use super::{...}` group, from inside an inline `mod tests` too) to the module it lands in, and fails on a reference that points up, on a module the table does not name, and on a row that names a module that is gone. The host's own root (`host`, its `mod.rs`: the `Host` and the command loop) is a module of the top layer like any other; what the layers below name of the protocol and of the platform is in `host::protocol` and `host::seams`, which the root re-exports.

| Layer | What it is | Modules |
|---|---|---|
| 0 | the views: what puts pixels down and the axes they share, the GPU pipelines included | `painter`, `card`, `gpu`, `view`, `viewport`, `canvas`, `spectrogram`, `waveform`, `host::ruler`, `host::scroll`, `host::bands`, `host::timeline`, `host::graphics`, `host::structures`, `host::held`, `host::blink`, `host::pointer`, `host::diag`, `host::values` |
| 1 | the tree and the protocol: what a window holds, how it is placed, and what the wire means | `tree`, `host::markers`, `host::changes`, `host::grid`, `host::damage`, `host::trees`, `host::protocol`, `host::seams`, `host::guidef`, `host::widget`, `host::registry`, `host::document`, `host::clipboard`, `host::bind`, `host::ack`, `host::activity`, `host::layout`, `host::keymap`, `host::look`, `host::style`, `host::themes`, `host::type_ahead`, `host::files`, `host::trash`, `host::kept`, `host::workspace`, `host::page_folders`, `host::dates`, `host::live`, `host::world`, `host::fetch`, `host::disk`, `host::bundle`, `host::chrome`, `host::header`, `host::strip`, `host::picture`, `host::png`, `host::guistore`, `host::remember`, `host::holder`, `host::layers`, `host::columns`, `host::menu`, `host::parameters` |
| 2 | the elements: the leaves, the frame that walks them, and the menus, popups and panels they open, and the dock that arranges a window's subtrees or the host's windows | `host::elements`, `host::frame`, `host::menubar`, `host::popup`, `host::recent`, `host::motion`, `host::panel`, `host::status`, `host::actions`, `host::dock` |
| 3 | the fronts: the host's root and the concerns it is split into, the gesture machine that drives it, the one front over the two shells, the shells and what only a running host does | `host`, `host::front`, `host::concerns`, `host::recovery`, `host::define`, `host::set`, `host::answer`, `host::wire`, `host::clocks`, `host::takes`, `host::scripted`, `host::preferences`, `host::ruler_card`, `host::gui`, `host::web`, `host::native`, `host::apps`, `host::audio_app`, `host::audio_editor`, `host::winit_keys`, `host::tests`, `host::monitor_tests`, `host::dialogs`, `host::project`, `host::quit`, `host::file_dialog`, `native`, `demo`, `logging`, `host::ids`, `host::instance`, `host::midi`, `host::midi_ports`, `host::node_trees`, `host::play`, `host::readback`, `host::replies`, `host::voices`, `host::gestures`, `host::interact` |

Under all four is the drawing base, a crate of its own (`clausters-gui-draw`: the rectangle, the color roles, an outline's path, the batch, the face, the size roles and the context a draw function takes), which names nothing of the host, so cargo keeps it there. It was the first layer of this table until its cycles were broken and it could be cut. The test keeps a list of the references that break the rule today, which may only shrink, as the crates' list does: a cycle is taken apart one at a time, by whichever work has the module open, and its entry leaves with it.

### A binding read back, and a node's generic editor

A `/gui_bind` to the server runs one way, and `host::readback` is the other:
for every binding of an open window whose address has a **read form**
(`/node_set` → `/synth_get`, `/node_setText` → `/synth_getText`), the host asks
the server at a fixed period and matches each answer to its widgets by the rule
the binding already is — the answer *is* the binding's message, address and
prefix. Both fronts schedule the asks (the native one on its wake-up deadlines,
the page on an interval) and route the replies through the shared
`Front::on_server_reply`. An answer states the value of each widget bound to it
(`host::parameters`), so it waits under a hand, and one asked before the last
write is passed over (`readback::Questions`). Nothing is pushed: one
question to the server's mirror covers a `/node_set` from any client, a
plugin's own edit and a loaded state alike.

A node's **generic editor** is built on that and on nothing else new in the
host. `clausters_core::graphs::node_editor` turns a def's controls — the record
`/def_query` reports for every family, built on the server by one walk per def
family (`osc::translate::queries`) — into an ordinary GuiDef whose widgets carry
inline `bind`s to `/node_set` and whose value texts are labels bound to
`/node_setText`; both clients call it through the core's JSON door
(`clausters_core_node_editor`, `node_editor` in wasm), open the window, and
answer its search field and page chooser by asking the core again and
redefining the rows. The host draws a slider, a toggle, a choice over numbers
(`values`) and a number; it holds no editor of its own. A plugin's value text
is converted on its control worker (`PluginJob::Text`) and its list labels are
read once, at discovery, into the catalog.

### The widget map

Where each widget of the [catalog](gui-protocol.md#the-widget-catalog) lives —
one row per widget: the module(s) that implement it and what feeds it. What a
widget *does* and its props are the catalog's job; this table is the
development-side index into the module split above. **Adding or moving a widget
updates this table in the same change** (step 8 of the recipe below).

| Widget | Implementation | Fed by |
|---|---|---|
| `window`, `layout` | parse/layout only: `host/widget/`, `host/layout.rs` | the GuiDef |
| `layout` (`flow: "stack"`) | parse/apply in `host/widget/`; `host/layout.rs` places the page its `index` names and skips the rest (they stay in the tree, so their GPU slots and bus watches — both collected from the tree — survive a switch) | the GuiDef and `/gui_set`, or a control **bound** to `index` (`host/bind.rs`) |
| `plane` | `host/layout.rs` (the view transform + the content extents) over the pure navigation math in `host/scroll.rs`; the clip is geometric in the drawing base's `paint` and a pass scissor in `host/frame/mod.rs`; gestures in `host/gestures/` | the GuiDef and `/gui_set`; pan/zoom emits `"view"` |
| `label` | an **element**: `host/elements/label.rs` over the text drawing in `host/graphics/controls.rs` | the GuiDef, `/gui_set` |
| `text` | `host/elements/text.rs` (the field, its caret and its `key`), drawn through `host/graphics/controls.rs`; the caret model in `host/graphics/textedit.rs` | the GuiDef, `/gui_set`, the keyboard |
| `slider`, `knob`, `number` | **elements**: `host/elements/{slider,knob,number}.rs` over the drawing in `host/graphics/controls.rs`; the two drag families they share are `host/elements/control.rs` (absolute for the groove, incremental for the two dials), and the `Range` payload is `host/widget/props.rs` — value, ends, and the `curve` and `step` the travel is read through, which are `clausters_core::math::warp` rather than arithmetic of the host's own | the script; value changes emit `/gui_event` (or a binding forwards) |
| `button`, `toggle` | **elements**: `host/elements/{button,toggle}.rs` over the drawing in `host/graphics/controls.rs`; a button holds its own pressed state, where the frame used to be told it | idem |
| `choice` | an **element**: `host/elements/choice.rs` over the parts and drawing of its six views in `host/graphics/choice.rs` (one function for the parts, read by the drawing and the press); a combo's list is not its own -- it asks for one (`Events::and_popup`) and is told the pick (`Element::picked`) | idem |
| `separator`, `progress` | **elements**: `host/elements/{separator,progress}.rs`; a progress bar asks for the tick only while it has no value | the GuiDef, `/gui_set` |
| `code` | an **element**: `host/elements/code/` (where each line and column is drawn on the monospaced grid, the rows in view, both scrolls, the hand, the keys, the menu, keeping the caret in view) over the model in `host/graphics/code/` (one `String` and the `text` field's caret model, `graphics/textedit.rs`, with a line index, a history of changes rather than copies, the dirty mark and the indentation by a level, and `graphics/code/syntax.rs`, the syntax trees its edits are told to, one for each statement of the top level and each part of a long one, parsed as they come into view, within a time and carried on by the element's tick; where each starts is read from the lines alone by `graphics/code/statements.rs`; and the kinds a highlighting query names over the rows in view, the bracket a tree pairs and whether a place is in a string; the typing of pairs, the line comment, and `graphics/code/find.rs`, a query searched as one expression, the next and the previous match and a replacement; `graphics/code/regions.rs`, the region each evaluating key reads (the line, the cell, the top-level statement, the paragraph) and the caret past it; the element's `bar.rs` is the find and go-to-line bar in its own space, its fields the `text` field's keys and drawing, and `help.rs` the language help the owner answers, shown through the popup layer's element-held list and note (`popup::Own`, `Element::own_popups`, drawn by the frame and pressed through `Gestures::own_press`) and asked on a rest of the pointer (`Element::rest`)); the face is the drawing base's `Family::Mono`, and Tab reaches it because it keeps Tab (`Element::takes_tab`) | the GuiDef, `/gui_set`, the keyboard |
| `docs` | an **element**: `host/elements/docs/` (the strip with back, forward, the start page and the trail, the find bar, the page scrolled under them, links followed, a code block copied through the window's copy, the history, help on a name) over the model in `host/graphics/docs/` (`markdown.rs`, a document read once into blocks with pulldown-cmark; `layout.rs`, the blocks laid out at a width into text pieces and fills with the places a link lands on and a hand presses, code colored by the code model's syntax tree, what it measures kept apart (`Measured`) so another width measures nothing, and a place in the text found again at any width (`Place`); `index.rs`, the search of every section and help's search for a name); the faces are the drawing base's `Family::Prose` and its weights (Inter, loaded the first time they are drawn) and `Family::Mono` | the GuiDef, `/gui_set` |
| `post` | an **element**: `host/elements/post/` (the rows seen, the scroll position as a line and a row of it, the selection, the keys and the menu) over the model in `host/graphics/post.rs` (the lines and their runs of a kind, the lines kept, what a selection copies, where a line wraps); a set of a kind writes into it and is kept in no document (`Element::writes`) | the GuiDef, `/gui_set` |
| `table`, `files` | **elements**: `host/elements/table.rs` (the rows and the hand's state over them, `Rows`, which the chooser is built over) and `host/elements/files.rs`, over the model in `host/graphics/table.rs` (one geometry for the drawing and the press, only the rows on screen laid down); what the chooser is doing (directory, filter, the ticketed ask it waits on, entries or error) is `host::files::Chooser`; a directory is listed by the front through `host/files.rs` -- the disk natively, OPFS in a page (`host/web/files.rs`) -- asked by `Element::wants_listing` and answered by `Element::listed` with the ask's ticket | the GuiDef, `/gui_set`; a listing |
| a menu (`menu` on a `window` or a `button`, `context` on any widget) | not a widget: a prop value, parsed and picked in `host/menu.rs`, opened in the popup layer (`host/popup.rs`); a window's bar is `host/menubar.rs`, taken out of the content area beside the status bar; the gestures that open and walk them are `host/gestures/popups.rs` | the GuiDef, `/gui_set`; a pick is a `"menu"` event |
| a tip (`tip`), the hover, a held press | `host/gestures/hover.rs` (the rest and hold timers, whose clock the fronts hand over in `GestureCtx::now_ms`), drawn by the popup layer | pointer motion |
| a hover card (an element's note the pointer may enter: the code's help on a name) | `host/gestures/card.rs` (it stays while the pointer is on the name or the card, goes a moment after; the wheel, the selecting drag and the copy key over it), placed and drawn by the popup layer | pointer motion, the wheel, a press, a key |
| container chrome (`title`/`collapsed`/`frame`, `split`, `pack`, `bars`, `modal` with `description`/`alert`/`wide`/`popover`) | the geometry in `host/chrome.rs` (one function per part, read by the frame and the gesture machine; a dialog's header is `chrome::Head`), the layout in `host/layout.rs` (a title strip, a folded group, a packed strip, dialogs placed last, over the dock for a docked pane), the card drawn in `host/frame/items.rs` (`draw_card`), where the keyboard goes as a dialog comes and goes in `host/dialogs.rs`, the gestures in `host/gestures/chrome.rs` | the GuiDef, `/gui_set`; `"collapsed"` and `"split"` events, `"view"` from a bar |
| `meter` | an **element**: `host/elements/meter.rs` over the drawing in `host/graphics/meters.rs`; the bus read is the world's, the subscription follows its `Needs` | a bus at `rate` — an audio bus's published block level, or a control bus's value (the shm segment natively, `/bus_stream` snapshots in a page) |
| `signal` (`view: "trace"`, a `bus`) | the **signal element** it configures (`host/elements/signal/`); signal logic (window sizing, trigger) is `clausters-core::oscil`'s; history in `host/live.rs` | `bus` at `rate`: a control bus's rolling history, or an audio bus's recorded samples (shm / `/bus_tapStream.reply`) |
| `signal` (`view: "phase"`) | idem, drawn by `host/graphics/signal/phasescope.rs` (Lissajous geometry, pure) | the histories of the audio bus pair `bus`/`bus + 1`, matched by stream position |
| `signal` (`view: "spectrum"`, a `bus`) | idem; `host/graphics/signal/spectrum.rs` keeps the across-frame smoothing, and the per-frame curve (window, FFT, decibel scaling) is `clausters-core::spectrum`'s. With `navigable` it is the one navigable axis that is **not** the window's time: its x measures frequency, so it is in no group and carries its own normalized window (`EditorProps::x_view`), zoomed and panned in `host/gestures/nav.rs` beside the vertical ones and drawn by remapping the columns and its hertz ruler through it | `channels` adjacent audio buses |
| `nodes` | an **element**: `host/elements/nodes.rs` over the drawing in `host/graphics/nodetree.rs`; the group it declares is what the client leg queries | `/group_queryTree` over the client leg + node notifications, filed in the world |
| `canvas` | an **element**: `host/elements/canvas.rs`, which *claims* the shader slot rather than drawing — the pipeline and the `CanvasView` are `crate::canvas`'s, one per window | `/gui_set` params and/or control buses, resolved from the world each frame |
| `signal` (`view: "trace"`, navigable) | idem; data in `src/waveform.rs` over `src/viewport.rs`, drawn through `graphics/signal/trace.rs`; chrome via `host/frame/` | `cache`/`path` (read or fetched), a server `buffer`, or inline `data`/`blob` — `host/frame/decoded.rs`, `host/fetch.rs` |
| `signal` (`view: "spectrogram"`) | idem, drawn by `src/spectrogram.rs` (the texture renderer) from a transform analyzed by `clausters_core::analysis::stft` — the window, the normalization, the time pyramid and the cache format, shared so that a client writes the cache the host reads (`clausters_core_stft_build`, `stft_cache` in wasm). **A transform is as long as its take and the card holds tiles of it** (`spectrogram::tiles`): 256 columns by a quarter of the bins, each a layer of the view's texture, at the pyramid level that is about a column to the pixel. A pan or a zoom, along either axis, uploads the tiles it uncovers and nothing else, what was looked at last stays until its layer is needed, and a tile that is not there yet is drawn from the finest coarser one that is; a level's column is the mean power of the frames it stands for. **Every pixel shows a magnitude that was measured**: the shader loads texels and interpolates none, so a bin taller than a pixel is a block as tall as its band and a column wider than one a block as wide as its hop, each centred on the windows it was measured from (`tiles::Grid::drawn_origin`), and **a pixel that covers several bins or columns shows the largest of them** (the shader reads the texels under it), so an upper octave of a log axis, a short row or a folded strip shows what is there rather than the two texels nearest its middle. Same navigation | the same sources |
| `signal` (`view: "spectrogram"`, a `bus` + `retention`) | the **waterfall**: the same renderer over a *rolling* transform. `host/live.rs` keeps a sample history per watched **bus** (appended by stream position, so the span is true at any frame rate) and `host/graphics/signal/waterfall.rs` analyzes per **widget**, each whole hop once through the very function the stored path uses (`spectrogram::column_into`) — so a retained waterfall and an offline spectrogram of the same audio are the same picture. The transform itself is an `Stft` in **rolling** form: a fixed-capacity ring the GPU view owns, so a landing column costs one FFT *and one texel write* rather than a re-analysis and a re-upload of the whole span (the ring is one tile the shader reads as two copies side by side, which is what keeps the visible window contiguous however far the write cursor has wrapped) | an audio bus, retained `retention` seconds |
| `pane` | `host/layout.rs`, `host/layers.rs` and the shared frame axis passes; one ruler and one active body | existing signal and curve children, sharing the pane's timeline group |
| `signal` (`navigable: 0`) | idem, drawn by `host/graphics/signal/plot.rs` (pure; the spectral presentation analyses once at mutation points) | inline `data`/`blob` or a mapped `path` |
| `curve` | an **element**: `host/elements/curve.rs` over the model and drawing in `host/graphics/bpf.rs`; the shape math is `clausters-core`'s (what `EnvGen` plays). One element in two placements — standing on its own it draws a framed field over its own domain, with a time strip under it and a value strip left of it when its axis pair asks for them, and it joins the navigation group `link` names like any other view; *declaring* the curve body role it fills a `clip` instead, drawn bare against the container's axis and ruling nothing (`graphics::bpf::Axes` is the one mapping either way). Which of the two it is, is a **field set by the door that built it** (`body`) and never a reading of whether an axis was handed in: a view on a group is given one too, and reading the axis for it drew the view as a body | the script's `points`; edits emit `"points"` from whichever placement drew it |
| `field` (the free-standing ruler, and the overview) | `host/frame/draw.rs` (the strip, drawn by the one ruler of `host/ruler/`: a scale, `ruler::Scale`, drawn on a side, `RulerDir`); group navigation in `host/timeline.rs`. With `axes.y.rules` it is a **value ruler**, `host/elements/value_ruler.rs`: the frame draws the view's own ticks into its rectangle (`layout::value_ruler_of`, read by the drawing and by the hit-test, which answers a press on it as the view's vertical strip). With `axes.x.overviews` it is an **overview**, `host/elements/overview.rs`: the view named draws all it holds into it (`Element::draw_whole`) under the window of `graphics::overview` (`layout::overview_at`, read by both too) | nothing of its own — the time ruler reads its `link` group's window, the value ruler the view it `rules`, the overview the view it `overviews` |
| `multitrack` | `host/elements/multitrack/` (the widget: the props, the stack, the drawing) over the pure model in `host/structures/clips.rs` (`TrackRow`, `Clip`, their wire forms) and `host/graphics/multitrack.rs` (the stack geometry), reusing `host/graphics/track.rs` for a track's header and a clip's box | the GuiDef and `/gui_set`; it holds the multitrack, so its edit-backs are the multitrack and not a gesture |
| `notes` | an **element**: `host/elements/notes.rs` (its selection, its drags, its live-MIDI held keys and step cursor; the marquee is not among them — a press on empty grid declines and the container sweeps, and this answers which notes fell inside and in what band of semitones) over the note core in `host/graphics/pianoroll.rs`, shared with `clip`, and the slurs an owner sends drawn by `host/graphics/slurs.rs`. One element in two placements, like `curve`: standing on its own it draws its keyboard, its strips and the chrome of the axis it was placed on; *declaring* the notes body role it fills a `clip`, bare against the container's axis. It reads that axis — the group's window, selection and playhead — from `Ctx::time`, and **asks** for the two things it cannot do: moving the group's time selection (`Events::and_select`) and sounding nothing (its live notes arrive through `Element::midi`, from a port the native front opens because the element declared `Needs::midi`) | the script's `notes`/`osc`; live MIDI in (native); edits emit `"notes"`/`"osc"` |
| `keys` | an **element**: `host/elements/keys.rs` (its two snapshotted drags and its range) over the pure drawing and layout in `host/graphics/piano.rs`; the host's voices in `host/voices.rs` (the two messages, which are the *host's* and not the keyboard's — an element only declares a voice); `midi_to_hz` is `clausters-core::scale`'s | the pointer; presses emit MIDI-shaped `"note"` events (or a binding forwards them), pan/zoom emits `"range"`, and `voice` mode sends `/synth_new`/`gate 0` per held key over the server leg |
| `score` | `host/elements/score.rs` (the leaf: the passes, the press/drag/release and the press-time origin) over `host/graphics/score/` (page fit, the path tessellation, the hit index, the cursor — pure); the outline fills go through `lyon`. Split by what each part knows, since the element's growth is semantic rather than graphic: `list` decodes the client's page off the wire, `glyphs` turns an outline string into a path, `tess` paints, `cursor` holds the hit and staff indexes and the mappings a gesture measures against | a display list engraved **client-side** (`clausters/notation/`, a shell over `clausters-verovio`/`core` through the C ABI: `engraver`, `mei`, `sheet`; the page is put on screen by `score_view`); the cursor follows `playhead_at` on the engine clock; a click emits `"element"`, a vertical drag `"transpose"` (diatonic steps), and `display_list` replaces the page after the client re-engraves |
| `plane` (with `boxes`) | an **element**: `host/elements/patch.rs` (its two drags — a cord and a box move — plus its answer to what a marquee caught, which is the one part of a sweep an element owns: the gesture itself is the machine's `Drag::Marquee`, claimed here because only the canvas knows where its own paper ends) over `host/graphics/patch.rs` (box/port geometry, the cords, hit-testing and the layered `solve` layout — pure), one implementation for both levels; the rate vocabulary is `clausters_core::graphs::patch`'s | the patch model a client compiled or decoded: a GraphDef's members and cord→bus wiring at level 1, a SynthDef/FaustDef's UGen graph at level 2; drawing a cord emits `"wire"`, dragging a box `"move"` |

### Adding a widget

Take a hypothetical `meterbar`. The steps are always the same.

**First check that it is a widget at all.** A new view *of a signal* is
usually not a widget but a configuration of the signal element — another
presentation, another source, another capability — and lands as a point in
`host/elements/signal/`, with no new file, no new row in the table and no new
element. And if what you are adding wants to place children on an axis of its
own, that is not this recipe either: a **container** is not extensible, because
the layout pass has to know every coordinate system it places into. The steps
below are for a leaf that is genuinely something else.

1. **One file, one trait** — `host/elements/meterbar.rs`: a struct implementing
   `Element` (`host/widget/element.rs`), with its tests beside it. The
   required methods are `set`, which is `/gui_set` and returns whether the
   key was this element's; `draw`; `kept`, what it keeps when its window
   goes; and `clone_box` — and every other capability
   is a method you *may* override, where not overriding it is exactly the same
   as not having the arm — which is why the steps below read as a list of
   choices rather than a list of files.
2. **One row in the table** — `elements::builtin` in `host/elements/mod.rs`,
   mapping the wire `type` name onto the constructor. That table is consulted
   **before** the registry, so a built-in can never be shadowed; a name that
   means two different constructions (`plane`, which is both the scroll
   workspace and the patcher) is resolved by the schema instead and never
   reaches the table.
3. **Its natural size** — `Element::natural` if the widget is *content* that
   knows its own extent, nothing at all if it is a *surface* whose extent is
   the caller's (the default). Derive it from the metrics roles, never from a
   fresh literal — and never from the widget's data, or a `/gui_set` relayouts
   the window. What its content *does* size is the separate `Element::hug`,
   asked only inside a container carrying `hug`, and only over props that
   settle at a mutation point: a caption, an option list — never a value being
   written. **And say what you keep when there is less room than that**:
   `Element::floor` is the smallest size the widget still says what it is at,
   and the difference from the natural size is what a short strip may take
   back. Declaring none means giving none, which is the right answer for a
   widget with no part it can drop; a widget that has one names it there and
   drops it in its drawing at the same threshold, so the reservation and the
   picture agree.
4. **The model, in the other tree** — `host/graphics/meterbar.rs`, pure over a
   `Draw`: the shape, the drawing, and (if it is interactive) the hit-test that
   inverts it. A draw function takes that one context — the batch plus the size
   and color roles (`clausters_gui_draw::draw`) — never the three as separate parameters,
   and never a size or a color of its own. The boundary is stated negatively
   and that is what makes it useful: a model names no `Host`, no `Element`, no
   props map, no OSC and no device, so it unit-tests without a window, and the
   tests go beside it. The two trees stay parallel rather than nested because
   the cardinality does not match — `controls` draws eight elements, `pianoroll`
   draws the `notes` leaf *and* a clip's roll body, and `track` draws a
   container and no element at all.
5. **The frame, only if the view is heavy** — an ordinary element is drawn in
   the frame's one walk and needs nothing here. One that needs a texture or a
   vertex buffer **claims a GPU slot** in its `Needs`, describes it per frame in
   `slot`, is fed through `fill`, and follows the LOD rule above. The slot kinds
   are a closed set belonging to the frame, so an element chooses among them and
   cannot invent one.
6. **Interaction, if any** — `press`/`drag`/`release`/`wheel` on the element
   itself: the **drag's state lives in the element** and the one gesture machine
   keeps only the sequence, which is what makes a gesture behave identically on
   both fronts. What comes back is `Events` — the edit in the *owner's* terms,
   never the screen's — plus the two things an element cannot do for itself: a
   `Voice` (sounding a key needs the host's leg to the audio server) and
   `and_select` (a shared time selection belongs to the navigation group). The
   hit chain and the coordinate arithmetic stay in `host/interact/`, which is
   the **containers'** business. A widget that writes data back does it as a
   flat `/gui_event` payload — never a new OSC address.
7. **The two builders** — a function in
   `clients/python/clausters/gui/guidef.py` returning the node dict, with the
   docstring that *is* the widget's user reference (the API page is generated
   from it), and its counterpart in `clients/web/src/gui/guidef.ts`. A prop that
   reaches one of them and not the other (or not the host) needs a row in the
   prop manifest `docs/gui-props.md` saying why —
   `clients/python/tests/test_gui_props.py` reads all three surfaces and fails
   on a divergence nobody declared.
8. **Tests and an example** — pure tests for the model, the hit-test and the
   edit; what it draws checked by script (the `gui-widgets` skill, "Seeing a
   widget work, by script"); and an example in `clients/python/examples/`
   and its pair in `clients/web/examples/` when the widget is user-facing
   (the `examples` skill).
9. **The maps** — a row in [the widget map](#the-widget-map) above and one in
   the [widget catalog](gui-protocol.md#the-widget-catalog), in the same change.

**The same door, from outside the crate.** The user's side of it, for a program that links the host, is [Writing an element](gui-elements.md). Adding a leaf used to be eight files, one arm per pass, because `WidgetKind` was a closed sum type — which is right for the containers and wrong for a leaf, since a program that merely *links* the crate cannot add a variant at all. It is one object now, and the recipe above is the *whole* recipe for either kind of author: `host/widget/element.rs` declares an object-safe `Element` trait whose methods **are** the passes that used to match (`set` is the apply arm, `natural` the size arm — with `hug` beside it, what it wants when a container is fitted to its content, and `floor` what it keeps when a strip is short — `draw` the frame's flat draw, `value`/`info` the query, `press` the element step of a gesture, `needs` what the tree collectors gather, `tap_frames` how wide a read of the buses it taps has to be). Only **step 2** differs by author: a built-in takes a row in `elements::builtin`, and everyone else registers a constructor in a thread-local registry keyed by the wire type name. A leaf placed on somebody else's axis has a second group of them, each replacing a match the passes used to make on the one leaf that answered: what it draws as a **clip's body** (`draw_body`, or `texture_body` for a picture the frame must route to the GPU pass itself, since a body is keyed by its clip's id), what it reserves left of that axis (`gutter`, and `measured_gutter` for chrome whose width is a property of the data), the drag table it wants when the wire declares none (`gesture_map`), how it stacks the channels the front uploaded (`lanes`) and where a vertical zoom anchors (`centres_y_zoom`) — plus, for the one element that measures its *own* x rather than joining the window's time, its frequency axis (`navigates_freq`, `freq_axis`, `freq_window_of`, `freq_min_span`). And one thing an element can *ask the host for* rather than answer: a **voice** — sounding a held key is a `/synth_new` on the audio server and only the host has a leg to it, so the element names the pitch in what it returns (a `Voice` beside its events) and declares the def in `voice`: what only the front can do, named in what the element returns. What crosses that boundary is deliberately narrow: `draw` is handed a `Ctx` carrying the placement and the `World` (`host/world.rs`) — what the frame reads and no widget owns — and `Needs` is the *whole* declaration the tree collectors read, so adding an element teaches no collector anything. A program registers one with `clausters_gui::register(name, ctor)` and every def naming it — sent over OSC or built in Rust — gets it, as `WidgetKind::Custom`.

**And the built-in leaves prove the trait carries a real view.** The signal element is the last and heaviest of them, and it is what proves the trait carries a real view rather than a control: it draws its four self-contained presentations in `draw`, describes in `slot` the layered picture that reads resources the frame keeps for it (a `SlotFrame::Signal`, whose stack the frame draws: the pyramid its traces are decimated from into the window's mesh, the texture its spectrogram layer is sampled from by the frame's pipeline, and both at once where the stack names both), and answers the axis it was placed on through the doors above. What stays with the frame is what belongs to the **axis** and not to the picture on it — the rulers, the playhead, the selection, the cursor readout — because a lane, a roll and a free-standing ruler draw the same chrome.

**The enum is the containers, and nothing else.** With the last leaf ported, `WidgetKind` holds `Window`, `Panel`, `Stack`, `Scroll`, `Track`, `TimeRuler`, `Clip`, `Custom` and `Unknown` — nine variants, from twenty-five. What the split now says is the boundary itself: a container **arranges and defines a space**, which the layout pass has to know because it places into it; an element **draws in one**, which nothing outside it has to know at all. The patcher is the leaf that proves the drag shape is general rather than control-shaped — a cord that means something only where it is let go, a whole selection moved by a delta, and a marquee that selects nothing but the element's own boxes — and all three are ordinary `press`/`drag`/`release`, holding their state in the element with the machine keeping only the sequence. And the boundary is a **test**, not a convention: one reads the enum out of its own source and pins the nine names, so a variant added fails until its author has read why; the other builds one widget of each container and asserts every one of them answers the neutral value through every door — no element, no `Needs`, no focus, no body role, no overlay, no value, no taps. A convention nobody checks is how the eight passes grew in the first place.

Three properties hold it together, and none of them is a new rule to learn. The registry is consulted **only when no built-in name matched**, so a registration can neither shadow a built-in nor change what a shipped def means. A registry **miss is `Unknown`** — laid out, not painted — which is what an unrecognized type has always been, so an element family compiled out of a slim build degrades exactly the way a host older than the def does. And a **container is not extensible** this way: the coordinate systems stay the enum's.

**An element may fill a container's body.** A `clip` layers its contents — the samples, the events over it, the automation over both — and used to recognize each by matching the leaf's variant, in every pass that layered, routed a `/gui_set`, drew or hit-tested one. A leaf behind the trait has no variant, so it *declares* a **`BodyRole`** instead (`Element::body_role`), shaped exactly like the slot: a closed set belonging to the **container**, which an element chooses among and cannot invent. The container keeps the layering (the role's own order is back to front), the axis and the edit doors, which are a coordinate system's business; the element says only which role it fills, and is then handed that axis through `Ctx::time`/`Input::time` — the same element, mapped through whichever coordinate system it was placed on. A body's **address** is its container's id plus its role, which is the routing a `/gui_set` of a body prop already took: a body carries no id, because the script addresses the clip.

**A query answers what a widget is, not what it was defined as.** Two surfaces
say what a widget holds, and a gesture writes only one of them: the **registry**
keeps the document (what the script sent, kept current by every `/gui_set`),
while the **render tree** keeps the widget as the user has since left it. So
`/gui_query` reads the document and overlays `Widget::info()` — an element's
`Element::info`, a built-in's arm in `host/widget/query.rs`, and, for a `clip`,
its bodies' (a body carries no id, so the routing is the one a `/gui_set` of a
body prop already takes). The rule for what belongs there is what keeps it from
becoming a second source of truth: **only what a gesture can change**, named by
the prop that sets it, and a non-scalar reported as the JSON string its own
`/gui_set` accepts — so what a query gives back is what a set would take.

**An element may read the keyboard.** Focus is the **host's** state — one keyboard, so one focused widget, as `(def, widget)` — and *which* widgets it can point at is the window's, asked rather than remembered: the tab ring is the layout pass' own order over the widgets answering `Element::accepts_focus`, recomputed per step, so nothing has to be kept in step with a freed widget or a redefined tree. A key that is not Tab goes to the focused element's `Element::key`, which returns `Some` to consume it (its events are delivered exactly as a drag's are) and `None` to let it fall through to the front's own shortcuts, which are addressed to what is under the *cursor*. The host draws the ring itself, in the theme's `focus` role, so being focused looks the same everywhere; what being focused means *inside* an element — a field's caret and selection — reaches it as `Ctx::focused`. **Tab past the last stop leaves the tree** (`GestureEffect::FocusOut`): a desktop window has nothing outside to hand the keyboard to, but a canvas in a page does, and a ring that wrapped would make a mounted GuiDef a keyboard trap — so the browser shell blurs its canvas and the document's own tab order carries on.

**A heavy element claims a slot instead of drawing.** An element whose picture needs a resource it cannot hold itself — a texture, a shader, or bulk data the loaders resolve out of band — declares a `SlotKind` in its `Needs`, and the frame maintains that slot keyed by widget id exactly as it does for the built-in heavy views. Two methods work it, on the two rhythms a slot has: `Element::slot` says what it *draws* this frame (produced per repaint out of a borrowed element, with the frame's own reading of the world), and `Element::fill` says what it is *fed* — a peak pyramid, a set of analyses, the columns a rolling transform just produced — taken from the element at the front's tick, and `None` whenever nothing moved, so a still window uploads nothing. Only the element knows when its picture changed and in what shape, which is why the front's upload walk asks every widget the same question; the one thing it cannot know is that the window's device was rebuilt, and that arrives as `Element::slot_dropped`. What a **loader** resolved (a mapped file, a fetch, a server buffer) is a different path: it is routed into the slot by the loader itself, on the declared kind. A slot is where a *picture* goes, though, and not where the samples live — a peak pyramid is both, so the element that named the resource keeps it too, sharing the one `Arc` the slot draws from, and a read of the source (the clipboard's copy) is answered out of the element as every other question about it is. **The set of slot kinds is closed and belongs to the frame**, which owns the device, the pipelines and the one-batch rule: an element chooses among them and cannot invent one, so a `canvas` is an ordinary element whose user WGSL is a *parameter* of the shader slot rather than a pipeline of its own. Widening the set means adding a pipeline to the frame, priced once per window and only in the builds that compiled it in — the same boundary as "a container is not extensible", drawn where the hardware is.

**Building the tree from Rust.** The same program needs a way to *instantiate* what it registered, and the host's only door was `handle_packet` — OSC framing around JSON — so an embedder had to serialize a document against itself and parse it back. `src/tree.rs` builds a node from Rust values and `Host::define(id, root)` takes it, doing everything `/gui_def` does from the point where the JSON has already been parsed. The two entrances meet at `GuiNode`, the generic wire node, so there is one definition path and a tree built in Rust is recorded, rendered, bound and persisted by the same steps as one that arrived as JSON — the derived document is still what persistence and `/gui_query` read. A pair of parity tests holds the two doors to the same result.

The builder **does not mirror the widget catalog**, and that is the decision rather than an omission: a leaf is `node("knob").prop(…)`. Every widget's props are already declared in three surfaces a test holds together (`docs/gui-props.md` against the host, the Python builder and the web builder); a typed Rust twin would be a fourth to keep in step. A registered element has props no catalog in this crate can know, so the open door must exist regardless — and once it does, a typed twin checks spelling, not safety.

## Extending the server: the plugin question

scsynth grew a binary plugin API (`UnitCmd`/interface tables) whose ABI broke with struct or feature changes, and keeping out-of-tree UGens alive became a maintenance tax. Rust removes the temptation: **there is no stable Rust ABI**, so dynamically loaded Rust plugins are off the table in v1, by decision and not omission:

- Extending Clausters = adding code to the crate (the section above). The documented internal surface — `UGen` + `ProcessCtx` + the registry, and `SynthNode` for whole-synth implementations — is the contract, and it can evolve freely because everything compiles together.
- The *runtime*-extensible path for users is deliberately not Rust: send a **Faust def** (`/def_send faust`, JIT-compiled, sandboxed by the same `SynthNode` boundary). Most "I need a custom UGen" cases are a Faust one-liner.
- If dynamic plugins ever become necessary, the lesson from scsynth applies: the boundary must be a **versioned C ABI** (or a wasm interface), checked at load time — the same policy already planned for the shared-memory layout and embed cdylib. Do not expose Rust types across it.

Native **CLAP and VST3 discovery and isolated processing are implemented on Linux**. Both adapters participate in the same engine node tree. Native windows remain planned; delay compensation is shared engine infrastructure. CLAP uses a C ABI; VST3 uses COM-style binary interfaces. Neither exposes Rust types across the boundary. The rationale is in [Third-party plugins run out of process](decisions/plugins.md#third-party-plugins-run-out-of-process).

### VST3 adapter

The helper loads a Linux bundle's native module or a standalone `.vst3` binary,
checks `ModuleEntry`/`ModuleExit` and the factory, then enumerates audio classes.
`IComponent`/`IAudioProcessor` and a combined or separate `IEditController` share
one instance. Main initializes and connects both ends, installs the host
application/component handler, negotiates arrangements and activates buses.
All COM references are released before ModuleExit. `RTLD_NODELETE` keeps code
mapped for outstanding TLS destructors until the helper process exits.

VST3 parameter values are normalized, including queries, state defaults and
bus mappings. The controller's presentation conversion methods are main-thread
only and never used by the audio processor. Parameter flags are translated to
the common vocabulary; normalized stepped parameters retain `1 / stepCount`.
Main reads MIDI controller assignments once before activation. Audio owns
preallocated COM parameter queues and event lists, plus fixed stack arrays of
bus/channel pointers. No controller method, stream or reference release crosses
that seam. Spans supply project samples, continuous samples, playing, tempo and
music position; events are already rebased by the common worker.

The component and controller have separate bounded state streams in one opaque
image. Before capture, main synchronizes the controller to the stopped
processor's parameter shadow. Restore loads the component, then component state
into the controller, then its private state, before activation. Native state
transactions use the existing per-node generation replacement. A restart or
rescan callback asks for a restart (below); it cannot alter an active segment.

The component handler queues at most 64 begin/edit/end events in an `rtrb`
ring to audio; a full ring requests safe failure. Audio sends those events
through the existing sorted result list and updates the same parameter shadow.
Controller messages have at most 64 attributes and 1 MiB of total payload.
Editor discovery supplies `IPlugFrame` without attaching a window; resize
requests return `kNotImplemented` until the native window layer attaches one.

### Native host and versioned segment

`clausters_core::wire::plugin_shm` owns the pointer-free audio layout and its bounded
producer/consumer protocol. `crates/clausters-plugin-host` owns Linux mappings,
process supervision and the common `FormatInstance`/`FormatProcessor` interface;
its CLAP adapter uses `clack-host`, and its VST3 adapter uses `vst3` COM bindings. External libraries are loaded exclusively
inside helpers, including during discovery. This is crash isolation, not a
security sandbox for hostile code.

Each live instance has one helper, one prefaulted shared file (mode `0600`) and
one dedicated inherited Unix socket for administrative requests. Stdout/stderr
cannot carry the control protocol. The main thread loads, activates, handles
callbacks, reads metadata/state and deactivates; a separate persistent audio
thread starts, processes and stops. State operations pause that thread, retain
the deferred-event queue and resume after metadata validation. A restart the
plugin asks for is an event of the audio plane (`EventKind::Restart`), and it
goes on as it was until the control worker, once the node has stopped feeding
it, has it activated again over a **segment of its own**
(`Administration::renew`): the process, the socket and the editor's window are
shared by the instance that goes and the one that comes, and end with the last.
What a hand does in the editor meanwhile waits for the new segment.
The parent kills and reaps a hung helper before unmapping/unlinking its segment;
instance retirement is an administrative operation, never an audio operation.

The control handshake (version `7`) requires an exact match of the audio ABI,
frames, slots, event and span capacities. The independent
`PLUGIN_ABI_VERSION = 5` identifies the segment boundary; it changes neither
the existing embed IPC ABI nor the core C ABI. An attach checks magic, version,
byte length, structure sizes, alignment, configuration and generation before
payload access. The shared header and slots are `repr(C)` and aligned to 64
bytes. Their exact sizes are part of the checked layout. Configuration is
immutable: a replacement requires a new mapping and generation.

| Capacity | Bound |
|---|---|
| Engine job | 64 frames; 128 slots; depth 1–96, default 4, raised to cover one device callback |
| Audio | At most 16 ports and 32 channels per direction; channel-major `f32` |
| Events | 64 input events, 64 output events and 64 deferred events; sorted sample offsets. A parameter burst waits for room (three quarters of a job at most); a release burst is deferred to the next job rather than failing |
| Spans | 8, covering the block exactly; active/playing, position and tempo |
| Metadata/state | 8192 parameters; opaque state at most 1 MiB |
| Control | Length-prefixed JSON, at most 8 MiB per frame |

Only the borrowed `Producer` is suitable for the future engine callback. It
copies the result due for that sequence, discards late `DONE` results and
publishes into a `FREE` slot, with the ownership and release/acquire rules below.
It neither waits nor touches the control socket. Missing output is silence at
its original time, and eight consecutive misses latch failure. Capacity,
processing and protocol failures also latch; accepted jobs are not overwritten.
The helper polls every 50 microseconds and arms the same
`clausters_core::dsp::denormals::flush_to_zero` policy as the server's processing threads. Active spans retain DSP state across slices; frozen spans output zeros
and defer events in order to offset zero of the first resumed span. Overflow
fails explicitly. Input notes, releases, choke, expression, plain parameter
values and three-byte MIDI are adapted to CLAP. Output notes, note-end,
expression, parameter value/modulation/gesture and MIDI share the bounded result
list. Unsupported dialects/events are errors, never silent drops.

Discovery runs on a server worker, with at most four outstanding scans. It
walks at most 32 roots, depth 8, 8192 visited paths and 4096 pending paths;
it skips directory-entry symlinks and inspects at most 128 binaries, each in a
disposable helper. Each binary may expose at most 512 plugin ids. Administrative
requests have a two-second timeout; crashes, incompatible versions and capacity
failures become diagnostics. Catalogue pages hold at most four rows; a plugin whose metadata exceeds capacity contributes its own diagnostic without hiding compatible peers. The scan reads
`<data_dir>/plugins.json` first (`runtime::ScanCache`): a binary whose stamp
(canonical path, modification time, size; a bundle's newest file and total
size) matches its record from the same helper version is reported from there
and not inspected (`runtime::scan_cached`), unless the request asks for a
rescan. The cache learns each binary inspected, forgets the ones no longer on
disk and is atomically rewritten before the scan's completion and
`/server_sync` barrier. The catalogue is capped at 16 MiB. The [wire reference](schemas.md#native-plugin-discovery)
defines fragments and stable identities.

**What a plugin is, as data, lives in the core** (`clausters_core::graphs::plugin_catalog`):
`PluginInfo` and its ports and parameters, the scan row, and `PluginReference`,
which the helper re-exports and the server stores. The rules over them are
written there once: `PluginReference::check` (every audio port routed once
with its channel count), which the server's probe and a client's def both run;
`PluginInfo::control_aliases` (the names a node's controls answer to besides
their native ids), which `PluginDef::control_index` consults; the reading of
CLAP features and VST3 subcategories into a kind, tags and a channel layout;
search; and the default routing (a bus number routes the main port). Python
and TypeScript decode the wire format and reach all of this through three
JSON doors (`plugin_catalog`, `plugin_search`, `plugin_reference`), adding no
discovery logic of their own. A negative port bus is unconnected: the node
stages silence for an input and writes nothing for an output, and the bus
usage it reports for ordering and compensation leaves the port out.

Repository fixtures verify handshake/layout mismatches, compatibility during
scan and load, channel order, split samples, state/main-thread and
process/audio-thread separation, output events, crashes, hangs and cleanup.
The producer is guarded against allocation/freeing, and an x86-64 Linux test
runs it under seccomp allowing only process exit. These checks do not extend the
prototype's measured CPU envelope to arbitrary plugins or the larger payloads.
Engine node integration and RT/NRT render equality remain future acceptance.

### Isolated plugin processing contract

The contract was selected from a local Linux C11 feasibility experiment.
The temporary measurement programs and raw logs are not repository artifacts;
the observed operating envelope is summarized below. The Rust implementation
is `clausters_core::wire::plugin_shm` and `crates/clausters-plugin-host`; its acceptance
checks live beside those crates, with deterministic CLAP fixtures under the
host's `tests/fixtures` directory.

**One completed engine block is one job.** The producer stages all slices in
preallocated local storage before publishing. Each job identifies its generation
and monotonically increasing sequence, with ordered spans (offset, frame count,
active/frozen status, playing status and transport position) and sample-offset
events. In the experiment the three spans are 17 active frames, 22 frozen
frames, then 25 active frames at a new position. Each active span becomes a CLAP
process call in the helper, with rebased event offsets and its transport snapshot;
an inactive span produces zero samples and does not advance plugin DSP.
Device time still advances. This tests transmission, not the future policy for
classifying governed versus live event sources.

**Capacity and ownership are established before processing starts.** The tested
configuration is 64 frames, one mono input/output (the instrument has no input),
32 cache-line-aligned slots, 16 input events per job and 8 spans per job.
There is also a 16-event helper-owned deferred-event buffer for frozen spans.
Slots contain no owned heap allocations. A production segment must negotiate
port/channel counts, event representation and all capacities outside RT and
reject incompatible layouts before activation. Neither multiplying channels nor
raising these capacities inherits the measured copying-cost envelope: remeasure
the negotiated production payload. CLAP cookies/pointers do not cross the
segment; the production wire uses value records converted in the helper.

The slot state machine is `FREE -> READY -> BUSY -> DONE -> FREE`:

| State | Owner and permitted access |
|---|---|
| `FREE` | Only the instance's producer may fill this slot. |
| `READY` | Published immutable input; only the helper may claim it. |
| `BUSY` | Only the helper may read input/write output; the producer cannot reclaim it. |
| `DONE` | Immutable result; only the producer may copy or discard it and publish `FREE`. |

The callback is the sole producer for an instance, even when nodes run on
parallel workers. It owns the sequence counter and staging buffer. The helper
consumes jobs in sequence order; it never skips an input because its output is
late. Producer payload writes precede a release store of `READY`; the helper's
acquire load observes them. Helper output writes precede a release store of
`DONE`; the producer's acquire load observes them. Reclamation publishes `FREE`
with release, acquired before reuse. `BUSY` needs no publication beyond the
atomic state itself. Failure/stop/publication counters use release/acquire.
Integer atomics must be lock-free and aligned on the host architecture; the
Rust target must provide native 32-bit and 64-bit atomics. The callback scans at
most 128 slots per call and never allocates, frees, locks, waits or wakes anyone.

**Output keeps its authored sample index.** With depth `D`, job `k` can be used
only at engine block `k + D`, with matching generation and sequence. The first
`D` blocks are silence. A missing result is silence for that whole scheduled
block and increments the deadline counter; it is not held for later playback.
Completed results that missed their slot in time are reclaimed without being
played. A `READY`/`BUSY` slot is never overwritten, even after a deadline miss.
Reported node latency will be `D * block_frames + intrinsic_plugin_latency`;
the delay fixture declares seven additional samples. Compensation remains
separate engine work.

**Backlog is bounded without losing releases.** After a miss, input samples,
note-offs, automation and transport continue to enter the same ordered queue
while space remains. The helper processes every accepted job, advancing DSP
through its active spans and discarding only the expired audio result.
Events in frozen spans are retained in order, applied at offset zero of the
next active span before that span's events; transport resumes with that span's
snapshot. A deferred-event overflow fails the instance rather than dropping a
release. Accepted note releases must still be consumed after their audio deadline.
The shared-plane tests check that late audio and output events are discarded
while the accepted input release remains in sequence.

Failure is explicit and latched: a non-free slot on submission, an event/span
capacity overflow, deferred-event overflow, CLAP process error, or eight
consecutive missing output blocks puts the instance in a failed/silent state.
The eight-miss watchdog bounds a crash/hang without an RT process-liveness
syscall; its duration is in device blocks, not wall-clock seconds while an
engine is idle. Failed callbacks publish no further jobs and output silence.
The production non-RT monitor must report the failure reason and deadline
counters, including when the engine stops ticking. No automatic reset or queue
flush races a helper that may still be writing.

**Restart is prepared off RT.** Kill/reap an unresponsive helper outside the
callback. Allocate a new segment with a new immutable generation, restore the
last saved state/current writable parameters, clear note ownership and prepare
a fresh helper. Swap the prepared instance only at a block boundary and retire
the old mapping through non-RT reclamation after its producer and helper no
longer access it. The new segment uses a fresh relative sequence with a device
sample origin; old-generation output cannot match it. The fresh generation cannot inherit accepted jobs or held notes from the
retired segment. State restoration and the block-boundary swap are checked by
the server integration tests.

Synchronous/offline driving may wait outside the callback, but uses the same
publication, generation, event order and depth. The deterministic signal tests
compare the resulting delayed samples with independent gain, delay and note
expectations, including split/frozen spans and jumps. Arbitrary third-party
plugins are not asserted deterministic. The Rust host above adds output-event queues and multi-port payloads;
server RT/NRT equality is tested with deterministic fixtures; output event rejection in this fixture host is explicit via CLAP's
`try_push` result, and the fixtures emit no output events.

**Safety is checked separately from timing.** Rust acceptance tests exercise
the actual shared-plane producer with allocation/free guards and, on x86-64
Linux, seccomp allowing only process exit. The syscall audit covers publication,
on-time delivery, deadline misses, late discard and latched failure. Shared-plane
tests check slot ownership and accepted releases without relying on helper
scheduling. The host tests cover split/frozen spans, output events, port order,
thread separation and process failure. These checks establish functional and
callback-safety properties, not performance thresholds for arbitrary plugins.

### Plugin bridge measurements and selected defaults

Measured 2026-10-13 on an Intel Core i7-12700H, Linux
`7.0.0-38-generic`, GCC `15.2.0`, CPU affinity `{0,1,2,3}`, ordinary scheduling,
48 kHz/64 frames. This is a historical feasibility measurement, not a CI
performance gate. The summarized matrix contains 240
runs: two repeats of 750 blocks, both wake designs, five depths, four
instance/worker configurations and three contention levels. Work is 20,000
volatile multiply/add iterations per helper job plus the mono gain fixture.

The following aggregates include all instance/worker configurations and both
repeats. A failed instance stops publishing, so its subsequent silent blocks are
represented by the failure count, not additional deadline misses.

| Added CPU load | Wake design | Depth | Missing output blocks | Failed instances | Controller late blocks |
|---|---|---:|---:|---:|---:|
| None | Poll | 1 | 5 | 0 | 0 |
| None | Notify | 1 | 22 | 0 | 0 |
| None | Poll | 2 | 0 | 0 | 0 |
| None | Notify | 2 | 1 | 0 | 1 |
| One runnable process | Poll | 1 | 6 | 0 | 1 |
| One runnable process | Notify | 1 | 26 | 0 | 1 |
| One runnable process | Poll | 2 | 0 | 0 | 0 |
| One runnable process | Notify | 2 | 1 | 0 | 0 |
| None / one runnable process | Poll | 4 | 0 | 0 | 5 |
| None / one runnable process | Notify | 4 | 0 | 0 | 0 |
| Four runnable processes | Poll | 4 | 9 | 1 | 1223 |
| Four runnable processes | Notify | 4 | 0 | 0 | 3239 |
| Four runnable processes | Poll | 16 | 8 | 1 | 1430 |
| Four runnable processes | Notify | 16 | 20 | 0 | 1875 |

**Select helper polling at 50 us, with a configurable default depth of four
engine blocks.** At the tested rate this adds 256 samples (5.333 ms), before
intrinsic plugin latency. This is an operating choice with margin over the
observed one/two-block misses, not a universal minimum. The depth is selected
off RT before activation; changing it prepares a new bridge rather than moving
in-flight output to a new timeline. The tested configurable range is 1–16.

**The depth also covers one device callback.** The measurement drove one
64-frame block per callback. A device callback of `n` blocks runs them back to
back in microseconds, so a result due inside it can only come from a job
published in an earlier callback: with PipeWire's default 1024- or 2048-frame
quantum and depth four, twelve or more blocks of every callback missed, and
eight in a row latched `Starved` on an idle machine. A live instance therefore
gets `max(depth, ceil(device_frames / 64))`, capped at 96, where
`device_frames` is the longest callback the engine has run (an atomic max in
`Counters`, written by the callback and the embed render). Offline rendering
keeps the reference's depth. A callback that grows after an instance was built
starves it, and `/plugin_restart` sizes the new one for the callback seen.

In the 750-block matrix at depth four, without full CPU saturation, the largest run-level callback p99
was 2.540 us and the largest callback observation was 63.078 us; both include
timing/preemption noise. The maximum observed completed-job latency was
3.278 ms for polling and 3.423 ms for notification. Helper plus notifier CPU,
averaged across the no-load/one-process repeats, was:

| Instances / producer workers | Poll, percent of one CPU | Notify, percent of one CPU |
|---|---:|---:|
| 1 / 1 | 12.51 | 13.83 |
| 4 / 1 | 38.60 | 39.13 |
| 4 / 4 | 37.32 | 35.77 |
| 8 / 4 | 59.35 | 54.65 |

Notification saves some CPU with several helpers, but adds a notifier thread,
a second polling schedule and futex wake/wait coordination; it did not remove
the shallow-depth misses. Polling is the simpler initial reference mechanism
and used less total CPU for a single instance. The alternative remains measured
and reproducible, rather than forbidden or assumed slower everywhere.

The tested bridge envelope is this payload/workload with 1–8 helpers, 1–4
producer workers and no load or one competing runnable process in the same four
CPUs. **This is not a glitch-free device guarantee.** Even the unloaded
controller occasionally started late. Full CPU saturation falls outside that
envelope: scheduler lateness is substantial, misses and latched failure occur,
and increasing depth to 16 did not establish reliability. No callback syscall,
wait or queue overwrite is permitted to rescue that case. Ten-second follow-up
runs at depth four checked the same workload: all six runs (poll and
notify, one/eight instances, without/with one competing process) had zero
bridge misses and failures. One poll run had one late controller block. The
largest callback observations there were 99.004 us for poll and 100.921 us for
notify, again including preemption noise.

The job cadence is one paced 64-frame engine block. An actual device callback
that requests several engine blocks in a burst, a different rate, larger
channel/event payloads, more instances, GUI activity and arbitrary third-party
DSP need their own production measurements before inheriting an operating
envelope. Pre-touch segment/staging/output pages outside RT; arm the production
processing thread's denormal policy before calling plugins. The prototype's
negative saturation results remain evidence of a limit, not a relaxed RT rule.
The burst case turned out to be the default one; the depth that answers it is
above ("The depth also covers one device callback").

With the helper's `rtprio` feature (on in the packaged helper) its processing
thread asks for real-time scheduling, best effort, as the server's callback
does -- but only where `RLIMIT_RTPRIO` is nonzero, so the plugin's own threads
can take it too (see `docs/decisions.md`, "A plugin's processing thread is
real-time only where the plugin's threads can be"). A SIGXCPU from RTKit's
watchdog demotes that thread instead of killing the helper. A helper's stdout and stderr share one pipe the server reads
line by line into its log: the helper's own messages as warnings, what the
plugin prints at `debug` under the `plugin` target (`RUST_LOG=plugin=debug`
or `-vv` shows it). Nothing a plugin prints reaches the console unasked or
mixes with the protocol, which has its own socket.

### Native plugin nodes

`PluginDef` holds an immutable native reference and the probed surface. A
`PluginSynth` retains that def, one helper owner and one private SPSC endpoint.
Freeing/replacing a def leaves live instances intact. The helper, socket and
mapping travel back through the ordinary garbage FIFO before being dropped.
`AudioInstance` privately couples the producer lifetime to the stable mmap;
no producer can escape it, and no administration runs in a callback.

Before each slice, the tree prepares plugin endpoints including paused
subtrees. A preallocated index holds only isolated node slots, so preparation,
publication and releases skip the unused slab and ordinary synths; insert/free
maintain it without allocation. Its capacity is the node slab capacity. Each endpoint receives only the result due for the current device
block, records active/frozen spans, and stages its input during ordinary DSP
traversal. After every worker has joined, the tree publishes one complete job.
More than eight spans or sixteen changed parameters/events in a block latch a
capacity fault; the node emits silence and reports one `/node_fault` through
the existing reply FIFO. Administrative requests share a four-job worker and
participate in `/server_sync`. A restart builds a fresh mapping and helper,
then swaps only a matching instance generation at the block boundary. The
actual old processor supplies its current controls and mappings at that
boundary; old queued audio and notes cannot reach the replacement.

### Persistent instrument events

Native events are validated against the immutable note-port metadata on the
network thread and sent as scalar `Cmd::PluginEvent` values, with the instance
generation and the engine's sample offset. No plugin call enters the callback.
Each instance has a preallocated 256-note ownership table and 64 sustain rows.
Client origins, live MIDI origins and lane origins are disjoint. A lane origin
includes its transport, lane id and data generation; even negative lane ids
retain their full identity. Clearing a lane releases only its origins. Stop,
locate and wrap release lane origins even on ungoverned live nodes, as well as
all notes in a governed subtree. Free ends the helper; restart has no held notes.

MIDI key-only releases resolve on the network side through bounded FIFO note
identities (256 outstanding attacks per instance), preserving repeated keys
and stale releases across a stop. Native note-port IDs resolve to each instance's actual enumeration order; changed
IDs or dialects fail loading rather than reaching a different port.
The internal negative identities are disjoint
from explicit nonnegative client IDs; the audio endpoint assigns positive native
IDs across all origins. A plugin's note-end results retire the corresponding
translated identities through the existing reply FIFO. Node free and restart
retire the old ledger. A full ledger is rejected before submission; a full
input list, note table, sustain table or span list latches a node fault and
silence. Release bursts obey the same capacity contract.

MIDI and lane notes reach a plugin through its event bus (see "Event buses
and the `Voices` node"); `/plugin_event` keeps the native-event door above.
Both MIDI and lane inputs retain the existing shared decoder. Native CLAP
expression preserves decoded precision; MIDI-only ports receive MIDI 1 events
and reject unsupported per-note expression and same-channel/key overlaps.
MPE zone bindings require a native CLAP expression port and instantiate once.
The helper's device clock advances through frozen blocks independently of the
transport, with its first block as origin. Every active/frozen span carries the
nearest bound transport's position, playing flag and BPM; the CLAP adapter
supplies matching seconds and beat positions. A followed group keeps the
transport clock running without becoming a governed, frozen subtree.

### Offline native plugin processing

The offline renderer loads `plugin` references synchronously before scheduling
nodes. Its translator builds an exclusively offline `PluginSynth`; live
translators always build nonblocking endpoints. Both modes stage identical
input ports, events and transport spans and use the same producer, helper and
configured bridge depth. Offline publication waits for the submitted slot to
reach `DONE`, without consuming it early: output is still received at its
normal due block. This keeps bridge and intrinsic latency in the rendered audio.
No layout or helper handshake change is required.

The wait is outside RT and bounded to the helper's two-second processing
timeout per block. A process exit latches a processing fault; a hang latches
starvation. Processing errors and capacity failures use the existing fault
channel. The renderer aborts before handing that block to its sink, reporting
the responsible node and the block's processing time. Helper retirement still
happens outside RT, including when rendering exits on error.

Deterministic fixtures compare live and offline samples exactly at multiple
bridge depths, including parameter changes, multi-port audio, intrinsic delay,
notes and expression within split blocks. Frozen spans, deferred events, tempo
changes and transport jumps are compared through the same slice contract.
Third-party plugins can use entropy, wall time or external resources; neither
this processing mode nor the engine's random seed makes them deterministic.


### Live native plugin state

Each `NodeDef::Plugin` retains an administrative lease for its own generation.
The lease owns a duplicated bounded-timeout control socket; `AudioInstance`
keeps ownership of the helper and segment, so freeing the node makes pending
administration fail safely. Only the plugin worker locks the lease. The RT
endpoint sees an atomic phase: running, suspension requested, quiesced, failed.
After finishing its current staged block, it acknowledges suspension and stops
submissions and output -- for a load, which replaces the generation. A capture
does neither: the helper saves on its main thread while its processing thread
keeps running (both formats define saving as a main-thread call valid during
processing), and the image becomes the node's recovery point by replacing its
private recipe with the same one carrying that state (`PluginDef::with_state`,
no probe).

Three workers, each with a four-job queue and its own submitted/drained
counters, carry the plugin requests: **scan**, **build** (def probe, spare
instance, restart, state load) and **control** (editor, capture). Each
completes in order, so a `/server_sync` records the three submitted counts and
waits until each worker has drained to its own. A spare is the server's own
preparation and counts toward no barrier. The translator keeps one spare
`PluginSynth` per def, with the def it was built for; `make_synth` takes it when
it is that def's and deep enough for the current device callback, otherwise it
builds synchronously, and either way asks for the next. A helper with no job
for 200 ms polls every millisecond instead of every 50 us, so an idle spare
costs little and the first job after it waits at most one slow period, inside
the pipeline's depth. A supplied image builds a private node recipe and a
fresh helper off RT. The administrative handshake
version changes when initial state is added to the load request; the audio
segment and both public C ABIs keep their layouts. Initial state is loaded
before activation, so the adapter builds its processor from refreshed metadata.
Port IDs/order/channel counts and control IDs are validated against the live
surface; changed labels, parameter metadata and intrinsic latency are retained
in the new node recipe. The network mirror updates unmapped parameter values
on load. The loaded def table and on-disk reference are untouched.

The prepared endpoint is queued through `RestartSynth`, with incarnation and
recipe checks guarding against free/reuse. Freed-processor garbage also checks
its incarnation before removing a mirror entry; a stale end event cannot
release or notify the reused node ID. Its replacement hook retains routing
and maps; load retains loaded values for unmapped parameters, while capture and
restart retain actual current controls. The old generation and all its payloads
leave through the existing garbage FIFO. A failed accepted state operation
latches a silent generation and requires explicit restart with the last
successful image. Save replies fragment opaque bytes at 6144-byte boundaries,
including one empty fragment for an empty image, before `/done` and the barrier.

## Server delay compensation

`dsp::compensation` analyzes the flattened command-mirror tree on the producer
thread. It consumes exact audio bus usage, the buses each node replaces
included, and every family's declared `SynthNode::latency()`, computes global
arrival times, and builds private input and writer histories. A bus is as many
**sums** as it is overwritten times (`compensation::sums`), so an insert that
reads a bus and replaces it is a path. A group is admitted when its order is
known to be the signal's (`osc::graph::GroupOrder`): sorted by the server, or
said to be right by the client for its whole subtree. Nested groups share a
domain; other manual groups, sums written after they were read and the sums
they write into are excluded, with what reads those: a node that is out and only
reads a sum leaves its writers in. A dynamic bus can touch any bus and
conservatively excludes the global graph. `/group_dumpGraph` prints the
mirror's plan and exclusion reasons. A node an application says is heard as it
is played (`CmdTranslator::live_node`, `AnalyzedNode::live`) and what carries it
on wait for what is live and for nothing later, up to the first sum that holds
something later.

`Cmd::SetCompensation` carries the fully allocated `Plan`. Immediate producer
batches use `EngineHandle::send_batch` and one ring-buffer publication; timed
bundles carry their plan with their routing changes. A plan is made only when
what it is about moved (`Report::planned`): the nodes it delays, the ones whose
latency it counts on and how late each bus is, and none of them where nothing
is late. `NodeTree` installs it on the sample it lands on. Before DSP, the tree
checks those nodes against its live ones: depth-first order, usage masks,
object identities, routing controls/maps and latency declarations, and that no
late one is missing. The rest of the tree is walked past, so a note beside them
starts and ends with no plan; an event lane's note is taken note of as it is
built (`observe_processors`) and its plan goes out on the next turn, ahead of
it. Async plugin replacement, MIDI/graph builders, frees and offline commands
all rebuild through the same translator. Retired plans leave through
`Garbage::RetiredCompensation`; unchanged specifications swap their histories
into the new plan, and fresh node identities receive fresh histories.

**How late what is heard is** is the latest arrival at the device's outputs
(`Report::late`). The transports read it for their end marks
(`TransportState::heard_to`), `AppEngine::round_trip` adds it to the device's,
so a recording lands where it was heard, and an application's render leaves it
out of its start (`RenderConfig::aligned`). A stopped transport located
elsewhere silences what the delays under its group hold
(`NodeTree::silence_compensation`), and a `Pause` leaves a late node running.

During a synth visit, a stack-local `Buses` view reads delayed private inputs and
captures that synth's output channels. `Out`, Faust and plugin outputs still
add; `ReplaceOut` uses the overwrite door, preserving its mode through the
history. The view shares the original control buses. Each read/write channel
has its own `UnsafeCell`, so a read reference to one channel does not alias a
mutable reference to another. After processing, private writer contributions
are delayed and committed to the shared buses in the original execution order.
The existing stage masks still grant exclusive global bus access; histories
belong to individual node visitors and need no lock or atomic DSP arithmetic.

| Resource | Capacity | Full behavior |
|---|---|---|
| Per-plan sample history | 16,777,216 samples total across input/output channels (64 MiB samples plus 16 MiB overwrite modes) | Exclude and report the entire plan as `delay storage capacity`; do not truncate or allocate in RT |
| Plan retirement | Existing garbage FIFO and holding-list limits | Same non-RT retirement and bounded-overflow policy as synth/bundle garbage |

`crates/clausters-server/tests/compensation.rs` asserts dry/processed impulses, mixed writers,
sidechains, chains, inserts, nested groups, parallel/split execution, overwrite
semantics, latency replacement, history retention and mismatching future plans under
`assert_no_alloc`. A SynthDef convolver supplies the same graph in the live
engine and offline renderer, with identical samples. The runnable example is
`crates/clausters-server/examples/delay_compensation.rs`.


## Native plugin editors and distribution

The helper main loop owns native editor lifetime and pumps X11 events, CLAP
GUI requests, timer-support and POSIX-fd callbacks, and VST3 `IPlugFrame` /
Linux `IRunLoop` handlers. Embedded editors attach to a floating X11 parent;
CLAP's plugin-managed floating mode is a fallback. Parents outlive attachment
and are freed after detach/editor resource release. Audio keeps running on its
own worker; the server callback never enters any GUI operation.

Each callback class admits at most 64 registrations. The main loop snapshots
ready handlers, releases reactor borrows and rechecks registration before
calling them, allowing callbacks to unregister themselves or other handlers.
Missed timer ticks coalesce rather than starving administrative requests.
The loop handles at most 256 parent-window events per turn and polls at 10 ms;
plugins use their own registered fds/timers to dispatch their child events.
Parent geometry is read once per turn. An accepted host resize keeps its
requested size for up to 500 ms while the window manager applies it, so stale
configure events cannot replay an older size into the editor.

The existing four-job plugin worker sends editor requests through a node's
administrative lease. Replies check the incarnation and live mirror entry;
free/reuse cannot acknowledge an editor belonging to the wrong node.
Editor changes travel as bounded parameter/gesture events through the audio
plane. `PluginSynth` updates unmapped controls and buffers feedback without
allocation. CLAP flushes requested edits on the helper audio thread without
advancing DSP; VST3 retains processor parameter changes for the next active
span while reporting controller edits immediately. Frozen nodes therefore
keep their editor and parameter queries responsive. Inline reply messages carry the generation in four exactly
represented 16-bit values; the network thread checks it before updating query
values and sending `/plugin_edit`. A bus map remains authoritative. Reply FIFO
notifications retain their existing best-effort capacity behavior.

Administrative handshake version 5 includes the package version as well as
plane versions and capacities; the public C ABIs and audio segment are unchanged.
The release server archive ships both native adapters and its helper. Linux
Python staging builds both adapters for server/embed and stages the helper in
`_bin`. Embedded lookup uses the loaded library's location, so installed wheels
and relocated prefix installs do not depend on the Python executable's path or
the build machine's source checkout. An explicit override still wins.

The audio application keeps its open files in Rust: the file in focus is the
editor's state, and each other one is parked whole while it waits. The file
an editor was opened over keeps its edits in the context's undo order, which
every window over that take shares; each file it adds walks a `History` of its
own, which the context swaps in while that file is in focus. A window's step
and its menu state name the window's member, so they walk the order of its
file in focus; a step naming no member walks the context's. The clients keep
one handler, bind the file in focus from the application's answer, read and
write files through `SoundFile` and run the server steps it returns. A
switch answers the host with the incoming file's cursor, selection and loop
switch, which also hands it the version the switch moved to. The take's
widgets are named by the file in focus, so a gesture over the previous file
never lands on the next; the window's own widgets (the file list, the meter,
the dialogs) are named by the structure the editor opened over and keep their
ids across switches, and a choice in the list is navigation, never stale. The
file list is an independent host `table` left of the editing view, shown or
hidden by the application's verbs. The Open form is a chooser field of the
shared forms mechanism (`forms::Spec::chooser`): the host's `files` element
with `multiple` and the extensions a `SoundFile` reads, so its Ctrl/Shift
selection is the table's own and a pick opens what is selected. All files of one editor share its
playback and server transport; a switch stops it and locates it to the
incoming file's cursor. An editor may hold no file: opened with `empty`, or
after its last file closes, it keeps no undo order and no sources, its window
draws a label where the take would be, `binding` and `file` answer `empty`,
and every verb that needs a file is refused before it reaches the file state
(`call_json`, the window's verbs, view gestures and operation preparation).
The clients unbind their structure and keep the window.
