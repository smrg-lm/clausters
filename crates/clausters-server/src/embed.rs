//! the embed C ABI (feature `embed`) -- Clausters as a library.
//!
//! The cdylib (`libclausters.so` / `.dylib` / `.dll`) is the **canonical
//! language-agnostic surface**: thin bindings in any language sit on top of
//! it (Python via stdlib `ctypes` in `clients/python/clausters.py`,
//! JavaScript via Node/Deno FFI later). The boundary follows the project
//! rule: only **basic structures** cross it -- flat `f32` arrays as
//! pointer + length, integers, NUL-terminated error strings. Never a
//! library type: a numpy array can *view* the returned pointer without
//! copying, but that is the client's choice, not a dependency.
//!
//! Two entry points:
//!
//! - [`clausters_render`]: the synchronous "scientific" call -- render a
//!   binary score offline and get the interleaved samples back. No audio
//!   device, no threads, no asynchrony; blocks the *caller* only.
//! - `clausters_open`/`clausters_send`/`clausters_poll`: a full live
//!   server in-process. Commands are ordinary OSC packets delivered by
//!   function call through the same heap-backed ring the `--shm` transport
//!   uses (`server::ipc`); replies are polled. The data plane is direct:
//!   `clausters_clock` and `clausters_ctl_set`/`clausters_ctl_get`
//!   touch the segment atomics with no command round trip at all.
//!
//! Versioning: check [`clausters_abi_version`] before anything else; the
//! constant moves in lockstep with the segment layout version (the scsynth
//! plugin-ABI lesson: every binary boundary is versioned and checked).

#![cfg(feature = "embed")]

use std::sync::Arc;
use std::sync::atomic::Ordering;
#[cfg(feature = "realtime")]
use std::thread::JoinHandle;

use crate::server::ipc::{ABI_VERSION, IpcPeer, Role, Segment};
use crate::server::render::{OscScore, RenderConfig, render_to_vec};

/// The C ABI version (== the IPC segment layout version).
#[unsafe(no_mangle)]
pub extern "C" fn clausters_abi_version() -> u32 {
    ABI_VERSION
}

/// Writes `msg` into (`buf`, `cap`) as a NUL-terminated C string.
fn write_error(msg: &str, buf: *mut u8, cap: usize) {
    if buf.is_null() || cap == 0 {
        return;
    }
    let bytes = msg.as_bytes();
    let n = bytes.len().min(cap - 1);
    // SAFETY: caller-provided buffer of at least `cap` bytes.
    unsafe {
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), buf, n);
        *buf.add(n) = 0;
    }
}

/// Renders a binary score (the `--nrt` format: length-prefixed OSC packets,
/// timetags in seconds from the start) synchronously.
///
/// `seed` starts the render's stochastic UGens: pass **NULL for a fresh take**
/// (the default -- a random process is unpredictable first), or a pointer to
/// the seed of a take you want repeated. Either way the seed actually used
/// comes back in `out_seed`, which is what makes the take repeatable at all.
/// See [`crate::server::render::RenderConfig::seed`].
///
/// On success returns a malloc'd interleaved `f32` buffer and writes the
/// frame count to `out_frames` (total samples = frames * channels), the
/// number of score events executed to `out_events` and the render's seed to
/// `out_seed`; free the buffer with [`clausters_free_samples`]. On failure
/// returns NULL and writes a human-readable message into (`err`, `err_cap`).
///
/// What the render logged -- a node the engine rejected, a `Poll`'s line --
/// is read afterwards with [`clausters_render_log`]: this process has no
/// logger of its own to print it.
///
/// # Safety
/// `score`/`score_len` must describe a readable byte range; `seed` must be
/// NULL or point to a readable `u64`; `out_frames`, `out_events` and
/// `out_seed` must be writable; `err` either NULL or writable for `err_cap`
/// bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn clausters_render(
    score: *const u8,
    score_len: usize,
    sample_rate: f64,
    channels: u32,
    workers: u32,
    seed: *const u64,
    out_frames: *mut u64,
    out_events: *mut u64,
    out_seed: *mut u64,
    err: *mut u8,
    err_cap: usize,
) -> *mut f32 {
    let bytes = if score.is_null() {
        &[][..]
    } else {
        // SAFETY: caller contract.
        unsafe { std::slice::from_raw_parts(score, score_len) }
    };
    // SAFETY: caller contract -- NULL means "draw one".
    let seed = if seed.is_null() {
        None
    } else {
        Some(unsafe { *seed })
    };
    let result = OscScore::from_bytes(bytes).and_then(|score| {
        let cfg = RenderConfig {
            sample_rate,
            channels: channels as usize,
            workers: workers as usize,
            seed,
            // The embed ABI has no capacity arguments, so an embedded render
            // takes the defaults. Raising them would mean widening the C ABI,
            // which moves ABI_VERSION -- deferred until something needs it.
            ..RenderConfig::default()
        };
        render_to_vec(&score, &cfg)
    });
    LAST_RENDER_LOG.with(|log| {
        *log.borrow_mut() = match &result {
            Ok((_, stats)) => crate::server::render_log::encode(&stats.log),
            Err(_) => String::new(),
        }
    });
    match result {
        Ok((samples, stats)) => {
            // SAFETY: caller contract.
            unsafe {
                *out_frames = stats.frames;
                *out_events = stats.events as u64;
                *out_seed = stats.seed;
            }
            let mut samples = samples.into_boxed_slice();
            let ptr = samples.as_mut_ptr();
            std::mem::forget(samples);
            ptr
        }
        Err(e) => {
            write_error(&e, err, err_cap);
            std::ptr::null_mut()
        }
    }
}

thread_local! {
    /// What the last [`clausters_render`] on this thread logged, encoded.
    static LAST_RENDER_LOG: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
}

/// What the last [`clausters_render`] on the calling thread logged at `info`
/// and above: UTF-8 text, one line per entry, `LEVEL<TAB>message` with the
/// level one of `ERROR`, `WARN`, `INFO` (empty after a failed render, whose
/// error says what went wrong). Copies up to `cap` bytes into `buf` (no
/// terminator) and returns the **full** length, so a call with `cap` 0 sizes
/// the buffer for the next.
///
/// A separate call rather than more out pointers on `clausters_render`, so
/// the render's own signature -- and every caller of it -- stays as it was.
///
/// # Safety
/// `buf` must be NULL or writable for `cap` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn clausters_render_log(buf: *mut u8, cap: usize) -> usize {
    LAST_RENDER_LOG.with(|log| {
        let log = log.borrow();
        let n = log.len().min(cap);
        if !buf.is_null() && n > 0 {
            // SAFETY: caller contract.
            unsafe { std::ptr::copy_nonoverlapping(log.as_ptr(), buf, n) };
        }
        log.len()
    })
}

/// Frees a buffer returned by [`clausters_render`]. `samples` is
/// frames * channels (the full length, not per channel).
///
/// # Safety
/// Must be called exactly once with the pointer and total sample count of
/// one successful `clausters_render`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn clausters_free_samples(ptr: *mut f32, samples: u64) {
    if !ptr.is_null() {
        // SAFETY: reconstructs the Box from clausters_render.
        drop(unsafe { Box::from_raw(std::ptr::slice_from_raw_parts_mut(ptr, samples as usize)) });
    }
}

/// An in-process server in **pulled mode**: engine + serving logic with
/// **no device, no sockets and no threads** -- the host owns the audio thread
/// and calls [`ClaustersHeadless::process_block`] itself, callback-style.
/// This is the native face of the browser build (the AudioWorklet calls
/// exactly this from its render quantum) and a supported embed mode in its
/// own right: a plugin or another host that already has an audio callback
/// embeds the whole server this way.
///
/// The wiring is the embed model minus cpal and minus the socket loop:
/// commands are complete OSC packets pushed into the in-memory ring
/// ([`ClaustersHeadless::send`]), replies are pulled from the reply ring
/// ([`ClaustersHeadless::poll_into`]), and each `process_block` first runs
/// one serving turn (`OscServer::step`: drain the ring, pump `/bus_stream`/
/// `/bus_tapStream`, collect async results) -- so everything the socket server
/// does, paced by the host's own callback. NRT jobs run inline on the
/// calling thread, and stream periods/timetags follow the **engine sample
/// clock** (deterministic under offline drive; see `OscServer::headless`).
///
/// Not RT-strict: the serving turn allocates (translate, NRT) on the calling
/// thread, the accepted relaxation of this mode -- a host that needs the
/// native no-alloc audio callback uses `Clausters` (its own threads) or
/// the full server instead.
pub struct ClaustersHeadless {
    engine: crate::server::engine::Engine,
    server: crate::osc::server::OscServer,
    peer: IpcPeer,
    segment: Arc<Segment>,
    channels: usize,
    quit: bool,
    /// Staged loads in flight: `(ticket, buffer index, destination)`. A staged
    /// buffer is not the buffer until it is ended, so nothing here is reachable
    /// from the engine.
    staged: Vec<(u64, usize, Arc<crate::dsp::buffer::Buffer>)>,
    next_load: u64,
}

impl ClaustersHeadless {
    /// Builds the pulled server: `sample_rate`/`channels` are the host
    /// callback's format; `unix_epoch` (Unix seconds at sample 0) anchors
    /// the sample axis for wall-clocked clients' timetags -- pass the current
    /// time for live use, any fixed value for deterministic runs.
    pub fn new(sample_rate: f64, channels: usize, unix_epoch: f64) -> Result<Self, String> {
        use crate::osc::server::{OscServer, ServerInfo};

        let segment = Segment::in_memory();
        let (mut engine, handle) = crate::server::engine::engine_pair_full(
            sample_rate as f32,
            channels,
            0, // workers: sequential, bit-identical -- the only wasm mode
            Some(Arc::clone(&segment)),
            crate::server::engine::DEFAULT_AUDIO_BUSES,
            crate::server::engine::DEFAULT_CONTROL_BUSES,
            crate::dsp::Limits::default(),
        );
        // the host's callback is a deadline
        engine.set_dispatch(crate::server::workers::Dispatch::Deadline);
        let info = ServerInfo {
            nominal_sample_rate: sample_rate,
            actual_sample_rate: sample_rate,
        };
        let mut server = OscServer::headless(info, handle, unix_epoch);
        server
            .attach_ipc(IpcPeer::new(Arc::clone(&segment), Role::Server))
            .map_err(|e| e.to_string())?;
        Ok(Self {
            engine,
            server,
            peer: IpcPeer::new(Arc::clone(&segment), Role::Client),
            segment,
            channels,
            quit: false,
            staged: Vec::new(),
            next_load: 0,
        })
    }

    /// **Keeps defs in `folders`**, the first one written and the rest read
    /// under it ([`DefStore::over`](crate::server::defstore::DefStore::over)), as
    /// the server's program does: the defs, the MIDI bindings and the boot
    /// preset they hold are loaded now, and what a client sends is written.
    /// Called before it serves.
    pub fn keep_defs(&mut self, folders: &[std::path::PathBuf]) -> Result<(), String> {
        let store = crate::server::defstore::DefStore::over(folders).map_err(|e| e.to_string())?;
        self.server.attach_store(store);
        Ok(())
    }

    /// Sets the ceiling on the bus indices one `/bus_stream` subscription may
    /// list, the pulled server's half of the native `--max-stream-buses`
    /// (default [`crate::osc::DEFAULT_MAX_STREAM_BUSES`]).
    ///
    /// It is a setter rather than a constructor argument because this engine
    /// boots from an audio callback's format and nothing else: an embedder
    /// that wants another ceiling -- a page whose document holds hundreds of
    /// live canvases -- says so before it starts serving. What a client then
    /// gets is this clamped by the ring it reads over, which is the number
    /// `/server_query.reply` hands it.
    pub fn set_max_stream_buses(&mut self, n: usize) {
        self.server.set_max_stream_buses(n);
    }

    /// Keeps the Unix axis wall-clocked timetags land on with the host's wall
    /// clock across a gap in the audio (`OscServer::follow_wall`); answers
    /// whether it moved. A host that can stop and restart its audio calls it
    /// with its wall clock beside every block.
    pub fn follow_wall(&mut self, unix_now: f64) -> bool {
        self.server.follow_wall(unix_now)
    }

    /// Unix seconds at sample 0, as the last [`Self::follow_wall`] placed them.
    pub fn unix_epoch(&self) -> f64 {
        self.server.unix_epoch().unwrap_or_default()
    }

    /// Delivers one complete OSC packet (message or bundle) through the
    /// command ring; it takes effect on the next [`Self::process_block`].
    /// Returns `false` when the ring is momentarily full (backpressure).
    ///
    /// Sends as [`ipc::DEFAULT_PEER`](crate::server::ipc::DEFAULT_PEER) -- the
    /// single client a segment used to have. An embedder carrying **several**
    /// independent clients (a page whose script and GUI host share one engine)
    /// gives each its own tag with [`Self::send_as`], which is what keeps their
    /// subscriptions and their replies apart.
    pub fn send(&self, packet: &[u8]) -> bool {
        self.send_as(crate::server::ipc::DEFAULT_PEER, packet)
    }

    /// [`Self::send`], authored by `peer`. The tag is the embedder's to assign:
    /// there is no handshake on the ring and none is needed -- the server only
    /// has to tell its clients apart, not name them.
    pub fn send_as(&self, peer: u32, packet: &[u8]) -> bool {
        self.peer.push(peer, packet)
    }

    /// Pops one pending reply into `buf`, returning its length, or `None`
    /// when none is pending. A reply larger than `buf` is dropped (use
    /// 64 KiB).
    pub fn poll_into(&self, buf: &mut [u8]) -> Option<usize> {
        self.poll_from(buf).map(|(_, len)| len)
    }

    /// [`Self::poll_into`], also reporting **who the reply is for**: the peer
    /// tag of the client that asked. An embedder with one client can ignore
    /// it; one with several routes on it, which is the whole point of the tag.
    /// A notification that reaches several clients arrives as several replies,
    /// one per tag, so the router never has to fan anything out itself.
    pub fn poll_from(&self, buf: &mut [u8]) -> Option<(u32, usize)> {
        self.peer.try_pop(buf)
    }

    /// Renders into `out` (interleaved, length a multiple of
    /// `BLOCK_SIZE * channels`): a serving turn (`OscServer::step`) before
    /// **each** engine block, so stream pacing and async results keep their
    /// per-block cadence however large the pulled buffer is. The host's
    /// audio callback calls this once per buffer.
    pub fn process_block(&mut self, out: &mut [f32]) -> Result<(), String> {
        let block = crate::server::engine::BLOCK_SIZE * self.channels;
        if block == 0 || !out.len().is_multiple_of(block) {
            return Err(format!(
                "output length {} is not a multiple of BLOCK_SIZE * channels ({block})",
                out.len()
            ));
        }
        self.engine
            .note_device_callback(out.len() / self.channels.max(1));
        for chunk in out.chunks_exact_mut(block) {
            if self.server.step() {
                self.quit = true;
            }
            self.engine.process_block(chunk);
        }
        self.engine.end_device_callback();
        Ok(())
    }

    /// Sets what one serving turn may do -- one turn runs before each engine
    /// block, on this same thread, so its ceiling is the audio callback's.
    /// See [`ServeBudget`](crate::osc::server::ServeBudget); the default is
    /// [`ServeBudget::default`](crate::osc::server::ServeBudget::default).
    pub fn set_budget(&mut self, budget: crate::osc::server::ServeBudget) {
        self.server.set_budget(budget);
    }

    /// Work accepted and not yet done (queued buffer jobs). Non-zero after a
    /// block means the budget bound and the next turns will catch up; it is
    /// what a host watches to know a burst is still landing.
    pub fn backlog(&self) -> usize {
        self.server.backlog()
    }

    /// Hands the jobs the host does better over to it -- today that is reading
    /// a soundfile, whose filesystem belongs to the host: a page reaches its
    /// own storage through APIs the engine has none of.
    ///
    /// Off by default. Once on, [`take_delegated`](Self::take_delegated)
    /// yields the work and [`finish_delegated`](Self::finish_delegated) closes
    /// it; a delegated job **blocks the buffer queue behind it**, which is what
    /// keeps `/buffer_*` completing in submission order the way the native NRT
    /// thread does.
    pub fn delegate_jobs(&mut self) {
        self.server.delegate_jobs();
    }

    /// The next job waiting for the host, if any.
    pub fn take_delegated(&mut self) -> Option<crate::server::nrt::DelegatedJob> {
        self.server.take_delegated()
    }

    /// One run of the outstanding write's samples, interleaved (empty past the
    /// end of its span): how a `/buffer_write`'s payload leaves without a
    /// megabyte-sized copy on the thread that owes the next block.
    pub fn write_chunk(&self, at: usize, frames: usize) -> Vec<f32> {
        self.server.write_chunk(at, frames)
    }

    /// Answers a delegated job: `Ok(())` once the host has installed the result
    /// (through a staged load, so the samples never pass through the queue),
    /// `Err` with the host's own message. Emits the command's `/done` or
    /// `/fail` and unblocks the queue.
    pub fn finish_delegated(&mut self, ticket: u64, outcome: Result<(), String>) {
        self.server.finish_delegated(ticket, outcome);
    }

    /// The Faust compilations waiting for the host. In a page the compiler is
    /// not a thread but a queue the host drains: it compiles with
    /// `libfaust-wasm` in its Worker, instantiates the emitted module against
    /// this engine's own memory and table, and answers with
    /// [`finish_faust_linked`](Self::finish_faust_linked) or
    /// [`finish_faust_error`](Self::finish_faust_error). Until it does,
    /// `/def_send faust` is simply still in flight, which is the shape that
    /// command has always had.
    #[cfg(all(feature = "faust", target_arch = "wasm32"))]
    pub fn take_faust_jobs(&mut self) -> Vec<crate::faust::compiler::CompileJob> {
        self.server.take_faust_jobs()
    }

    /// Answers one compilation with the module the host linked: the table
    /// slots its `compute` and `init` exports were appended at, and the
    /// compiler's own JSON verbatim (the struct size, the I/O arity and the UI
    /// tree). Emits the command's `/done`.
    ///
    /// # Safety
    /// The described module must have been instantiated against **this**
    /// engine's `WebAssembly.Memory` and `__indirect_function_table`, with its
    /// data section stripped
    /// ([`crate::faust::wasm_module::strip_data_section`]). See
    /// [`crate::faust::synth::FaustDef::link`].
    #[cfg(all(feature = "faust", target_arch = "wasm32"))]
    pub unsafe fn finish_faust_linked(&mut self, ticket: u64, compute: u32, init: u32, json: &str) {
        let outcome = unsafe { crate::faust::compiler::link(compute, init, json) };
        self.server.finish_faust(ticket, outcome);
    }

    /// Answers one compilation with the compiler's own error text, which
    /// reaches the client verbatim in `/fail`.
    #[cfg(all(feature = "faust", target_arch = "wasm32"))]
    pub fn finish_faust_error(&mut self, ticket: u64, error: String) {
        self.server.finish_faust(ticket, Err(error));
    }

    /// Whether a `/server_quit` has arrived. The pulled server has no loop to end,
    /// so quitting is the host's decision: it reads this and stops calling
    /// [`Self::process_block`] (dropping the value releases everything).
    pub fn quit_requested(&self) -> bool {
        self.quit
    }

    /// The engine's sample counter (block-accurate).
    pub fn clock(&self) -> u64 {
        self.segment.clock().load(Ordering::Acquire)
    }

    /// Writes a control bus directly in the data plane (no command round
    /// trip), exactly like the C ABI's `clausters_ctl_set`.
    pub fn ctl_set(&self, index: usize, value: f32) {
        self.segment.control_buses().set(index, value);
    }

    /// Reads a control bus from the data plane.
    pub fn ctl_get(&self, index: usize) -> f32 {
        self.segment.control_buses().get(index)
    }

    /// Installs host-provided samples as buffer `index` (interleaved,
    /// `data.len() = frames * channels`): the browser's `/buffer_allocRead`
    /// replacement -- the page fetches and decodes (Web Audio's
    /// `decodeAudioData`), then hands the engine the samples. Runs on the
    /// calling thread through the same install path as the async `/buffer_*`
    /// commands, so `/buffer_query` and the def machinery see it identically.
    pub fn buffer_load(
        &mut self,
        index: usize,
        channels: usize,
        sample_rate: f64,
        data: &[f32],
    ) -> Result<(), String> {
        if channels == 0 || !data.len().is_multiple_of(channels) {
            return Err(format!(
                "data length {} is not a multiple of {channels} channels",
                data.len()
            ));
        }
        let frames = data.len() / channels;
        let buffer = Arc::new(crate::dsp::buffer::Buffer::new(
            data.to_vec(),
            channels,
            frames,
            sample_rate,
        ));
        self.server.install_buffer(index, buffer)
    }

    /// Begins a **staged** load: allocates the destination and returns a
    /// ticket, without copying any samples.
    ///
    /// [`buffer_load`](Self::buffer_load) copies everything in one call, which
    /// is right for a short take and wrong for a long one: on the thread that
    /// owes the next block, a five-minute stereo take measures at some 14x the
    /// browser's render quantum (`examples/measure_turn.rs`). A count-based
    /// serving budget cannot divide it, because it is one call -- so the load
    /// is divided instead, and the host paces it: `begin`, then
    /// [`buffer_load_chunk`](Self::buffer_load_chunk) as often as it likes,
    /// then [`buffer_load_end`](Self::buffer_load_end).
    ///
    /// **Nothing is visible until `end`.** The buffer under `index` is
    /// untouched while the staged one fills, so the engine never reads a half
    /// written take -- the same "a job replaces the buffer wholesale" rule the
    /// async `/buffer_*` path follows. Dropping the ticket without ending it
    /// simply discards the work.
    pub fn buffer_load_begin(
        &mut self,
        index: usize,
        channels: usize,
        sample_rate: f64,
        frames: usize,
    ) -> Result<u64, String> {
        if channels == 0 {
            return Err("a staged load needs at least one channel".into());
        }
        let buffer = crate::dsp::buffer::Buffer::zeroed(frames, channels, sample_rate);
        self.next_load += 1;
        let ticket = self.next_load;
        self.staged.push((ticket, index, Arc::new(buffer)));
        Ok(ticket)
    }

    /// Copies one run of interleaved samples into a staged load at flat sample
    /// offset `at`. Costs exactly what it copies, which is the point: the host
    /// chooses the run and therefore the deadline it fits in
    /// ([`ServeBudget::install_frames`](crate::osc::server::ServeBudget) is the
    /// number to size it from).
    pub fn buffer_load_chunk(
        &mut self,
        ticket: u64,
        at: usize,
        data: &[f32],
    ) -> Result<(), String> {
        let Some((_, _, buffer)) = self.staged.iter().find(|(t, _, _)| *t == ticket) else {
            return Err(format!("no staged load {ticket}"));
        };
        if at + data.len() > buffer.len() {
            return Err(format!(
                "chunk at {at} of {} samples runs past the staged buffer's {}",
                data.len(),
                buffer.len()
            ));
        }
        for (i, value) in data.iter().enumerate() {
            buffer.set_at(at + i, *value);
        }
        Ok(())
    }

    /// Installs a staged load and makes it the buffer. One pointer swap: the
    /// samples were already written by the chunks.
    pub fn buffer_load_end(&mut self, ticket: u64) -> Result<(), String> {
        let Some(pos) = self.staged.iter().position(|(t, _, _)| *t == ticket) else {
            return Err(format!("no staged load {ticket}"));
        };
        let (_, index, buffer) = self.staged.remove(pos);
        buffer.raise_frontier(buffer.frames());
        self.server.install_buffer(index, buffer)
    }

    /// Discards a staged load without installing it.
    pub fn buffer_load_cancel(&mut self, ticket: u64) {
        self.staged.retain(|(t, _, _)| *t != ticket);
    }
}

/// An in-process **on-demand session**: engine, network loop and buffers,
/// with **no audio device** -- the mode an editor works in.
///
/// `Clausters` below is the other door and the difference is the whole point:
/// that one is a full real-time server, holding the machine's input and
/// output. (Named rather than linked: it is behind the `realtime` feature, and
/// a link would resolve only in the builds that compile it in.) This one holds nothing but computation. It runs operations on
/// demand ([`crate::server::nrtsession`]), and -- given a `shm` path --
/// **owns the buffers**: every buffer it installs
/// lives in a region beside the segment, where a peer draws it, a peer edits
/// it, and a separate RT server plays it.
///
/// That separation is what a host needs to be an application rather than a
/// window on a server: the editor and its buffers outlive the process that
/// happens to be making sound, and killing the player takes no take with it.
///
/// It is driven exactly like `Clausters` -- [`send`](Self::send) an OSC packet,
/// [`poll_into`](Self::poll_into) a reply -- so a caller swaps one for the
/// other without learning a second protocol. The session runs on its own
/// thread, serving the ring and performing what arrives; dropping this stops
/// it.
pub struct ClaustersSession {
    peer: IpcPeer,
    segment: Arc<Segment>,
    shm: Option<std::path::PathBuf>,
    stop: Arc<std::sync::atomic::AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl ClaustersSession {
    /// Opens a session against `cfg`. With `cfg.shm` set, the segment is a
    /// file and this session is the **owner** of everything in it; without
    /// one it is an ordinary in-process session nobody else can see.
    pub fn open(cfg: &crate::server::nrtsession::SessionConfig) -> Result<Self, String> {
        let mut session = crate::server::nrtsession::NrtSession::open(cfg)?;
        let segment = Arc::clone(session.segment());
        let peer = IpcPeer::new(Arc::clone(&segment), Role::Client);
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let flag = Arc::clone(&stop);
        let thread = std::thread::Builder::new()
            .name("clausters-session".into())
            .spawn(move || {
                // One turn per pass, then a short sleep when nothing came:
                // this mode has no clock, so there is nothing to pace against
                // and nothing to be late for -- only work to pick up.
                while !flag.load(Ordering::Relaxed) {
                    if session.settle() {
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(2));
                }
            })
            .map_err(|e| format!("cannot start the session thread: {e}"))?;
        Ok(Self {
            peer,
            segment,
            shm: cfg.shm.clone(),
            stop,
            thread: Some(thread),
        })
    }

    /// Delivers one complete OSC packet; `false` means the ring was full.
    pub fn send(&self, packet: &[u8]) -> bool {
        self.peer.push(crate::server::ipc::DEFAULT_PEER, packet)
    }

    /// Pops one pending reply into `buf`, returning its length.
    pub fn poll_into(&self, buf: &mut [u8]) -> Option<usize> {
        self.peer.try_pop(buf).map(|(_, len)| len)
    }

    /// The segment this session publishes into -- the buffers' directory,
    /// the control buses, and the clocks somebody *else* writes.
    pub fn segment(&self) -> &Arc<Segment> {
        &self.segment
    }

    /// Where the segment is, when it is a file: what a player is pointed at
    /// (`clausters --shm <path>`) and what a peer maps buffers by.
    pub fn shm_path(&self) -> Option<&std::path::Path> {
        self.shm.as_deref()
    }
}

impl Drop for ClaustersSession {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// An in-process live server: audio device + engine + network loop, with
/// the host as the single ring client.
///
/// This is also the **direct Rust API** behind the C ABI: a Rust embedder
/// (the GUI host's standalone mode, for one) constructs it with
/// [`Clausters::open`] and drives it with [`Clausters::send`]/
/// [`Clausters::poll_into`], dropping it to shut the server down -- the same
/// in-process server the `clausters_open`/`_send`/`_poll`/`_close` C exports
/// wrap thinly for non-Rust callers.
#[cfg(feature = "realtime")]
pub struct Clausters {
    peer: IpcPeer,
    /// The cpal stream lives here; dropping it stops audio.
    _backend: crate::server::backend::AudioBackend,
    server: Option<JoinHandle<std::io::Result<()>>>,
    segment: Arc<Segment>,
}

#[cfg(feature = "realtime")]
impl Clausters {
    /// Opens the default audio device and starts a full server in-process
    /// (`workers` engine helper threads; 0 picks a sensible default). The
    /// returned handle owns the audio stream and the network thread; dropping
    /// it shuts the server down. No def store is attached -- use
    /// [`Clausters::open_with_data`] to also load persisted defs.
    pub fn open(workers: usize) -> Result<Clausters, String> {
        Clausters::open_with_data(workers, &[])
    }

    /// Like [`Clausters::open`] but also attaches the on-disk def store over
    /// `folders`, the first one written (`DefStore::over`), loading whatever it
    /// holds before the server starts serving: persisted SynthDefs, Faust defs (with the `faust` feature), GraphDefs,
    /// MIDI bindings and the `boot.json` preset -- the same startup the
    /// standalone server binary performs. This is how the GUI's standalone mode
    /// brings a whole bundle up from a data directory. None keeps the server
    /// empty. A store that cannot be opened is logged and skipped, not fatal.
    pub fn open_with_data(
        workers: usize,
        folders: &[std::path::PathBuf],
    ) -> Result<Clausters, String> {
        use crate::osc::server::{OscServer, ServerInfo};

        let segment = Segment::in_memory();
        // The audio callback runs under RTKit's RLIMIT_RTTIME watchdog here
        // too; arm the SIGXCPU guard unless the host process already decided
        // what that signal does.
        #[cfg(feature = "rtprio")]
        crate::server::rt::adopt_sigxcpu_guard();
        // Embedded hosts follow the device's default rate (None); they can
        // resample on their side if they need a specific rate. Default bus
        // counts (the in-memory segment is sized to match).
        let (backend, handle) = crate::server::backend::start(
            workers,
            Some(Arc::clone(&segment)),
            None,
            crate::server::engine::DEFAULT_AUDIO_BUSES,
            crate::server::engine::DEFAULT_CONTROL_BUSES,
            crate::dsp::Limits::default(),
            None,
            0,
            // An embedded server takes the machine's default devices under
            // whatever name the audio graph gives it: naming ports is a
            // deployment choice, and this one is inside somebody else's
            // process.
            &crate::server::backend::Devices::default(),
        )
        .map_err(|e| e.to_string())?;
        let info = ServerInfo {
            nominal_sample_rate: backend.sample_rate as f64,
            actual_sample_rate: backend.sample_rate as f64,
        };
        // The socket is an ephemeral localhost port: unused by the embed
        // client (commands go through the ring), it just drives the loop's
        // tick -- and doubles as an escape hatch for debugging.
        let mut server =
            OscServer::bind(("127.0.0.1", 0), info, handle).map_err(|e| e.to_string())?;
        server
            .attach_ipc(IpcPeer::new(Arc::clone(&segment), Role::Server))
            .map_err(|e| e.to_string())?;
        if let Some(dir) = folders.first() {
            match crate::server::defstore::DefStore::over(folders) {
                Ok(store) => {
                    server.attach_store(store);
                    tracing::info!("embed: loaded persisted defs from {}", dir.display());
                }
                Err(e) => tracing::warn!(
                    "embed: def store at {} unavailable, starting empty: {e}",
                    dir.display()
                ),
            }
        }
        let thread = std::thread::Builder::new()
            .name("clausters-embed-server".into())
            .spawn(move || server.run())
            .expect("failed to spawn the embedded server thread");
        Ok(Clausters {
            peer: IpcPeer::new(Arc::clone(&segment), Role::Client),
            _backend: backend,
            server: Some(thread),
            segment,
        })
    }

    /// The IPC segment this server publishes into -- the same data plane a
    /// `--shm` server writes to a file, here in memory.
    ///
    /// An in-process host reads the clocks, the control buses, the per-bus
    /// levels and the audio taps straight out of it, exactly as an
    /// out-of-process peer reads the mapped file, instead of asking for them
    /// over the ring. Handing out the `Arc` rather than a pointer is what keeps
    /// the memory alive for as long as a reader holds it.
    pub fn segment(&self) -> &Arc<Segment> {
        &self.segment
    }

    /// Delivers one complete OSC packet (message or bundle) through the command
    /// ring. Returns `false` when the ring is momentarily full (backpressure).
    ///
    /// Sends as [`ipc::DEFAULT_PEER`](crate::server::ipc::DEFAULT_PEER); see
    /// `LiveEngine::send_as` for why an embedder would want another tag (that
    /// type is behind the `embed` feature, so it is named rather than linked).
    pub fn send(&self, packet: &[u8]) -> bool {
        self.send_as(crate::server::ipc::DEFAULT_PEER, packet)
    }

    /// [`Self::send`], authored by `peer`.
    pub fn send_as(&self, peer: u32, packet: &[u8]) -> bool {
        self.peer.push(peer, packet)
    }

    /// Pops one pending reply into `buf`, returning its length, or `None` when
    /// none is pending. A reply larger than `buf` is dropped (use 64 KiB).
    pub fn poll_into(&self, buf: &mut [u8]) -> Option<usize> {
        self.poll_from(buf).map(|(_, len)| len)
    }

    /// [`Self::poll_into`], also reporting who the reply is for (see
    /// `LiveEngine::poll_from`, behind the `embed` feature).
    pub fn poll_from(&self, buf: &mut [u8]) -> Option<(u32, usize)> {
        self.peer.try_pop(buf)
    }
}

#[cfg(feature = "realtime")]
impl Drop for Clausters {
    fn drop(&mut self) {
        // Sends `/server_quit` through the ring and joins the network thread (the cpal
        // stream stops when `_backend` drops after this). Same shutdown the C
        // ABI's `clausters_close` used to do inline.
        let quit = rosc::encoder::encode(&rosc::OscPacket::Message(rosc::OscMessage {
            addr: "/server_quit".into(),
            args: vec![],
        }))
        .expect("static /server_quit message encodes");
        let _ = self.peer.push(crate::server::ipc::DEFAULT_PEER, &quit);
        if let Some(thread) = self.server.take() {
            let _ = thread.join();
        }
    }
}

/// Opens the default audio device and starts a full server in-process.
/// Returns NULL on failure (the error goes to `err`). Close with
/// [`clausters_close`]. Thin C wrapper over [`Clausters::open`].
///
/// # Safety
/// `err` either NULL or writable for `err_cap` bytes.
#[cfg(feature = "realtime")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn clausters_open(
    workers: u32,
    err: *mut u8,
    err_cap: usize,
) -> *mut Clausters {
    match Clausters::open(workers as usize) {
        Ok(c) => Box::into_raw(Box::new(c)),
        Err(e) => {
            write_error(&e, err, err_cap);
            std::ptr::null_mut()
        }
    }
}

/// Delivers one complete OSC packet (message or bundle). Returns 0 on
/// success, -1 when the command ring is full (backpressure: retry).
///
/// # Safety
/// `handle` from [`clausters_open`]; `packet`/`len` a readable byte range.
#[cfg(feature = "realtime")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn clausters_send(
    handle: *mut Clausters,
    packet: *const u8,
    len: usize,
) -> i32 {
    let Some(h) = (unsafe { handle.as_ref() }) else {
        return -1;
    };
    let bytes = unsafe { std::slice::from_raw_parts(packet, len) };
    if h.send(bytes) { 0 } else { -1 }
}

/// Pops one pending reply into (`buf`, `cap`). Returns the packet length,
/// 0 when none is pending, or -1 on error. Replies bigger than `cap` are
/// dropped (use 64 KiB to be safe).
///
/// # Safety
/// `handle` from [`clausters_open`]; `buf` writable for `cap` bytes.
#[cfg(feature = "realtime")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn clausters_poll(handle: *mut Clausters, buf: *mut u8, cap: usize) -> i64 {
    let Some(h) = (unsafe { handle.as_ref() }) else {
        return -1;
    };
    let slice = unsafe { std::slice::from_raw_parts_mut(buf, cap) };
    match h.poll_into(slice) {
        Some(len) => len as i64,
        None => 0,
    }
}

/// The engine's sample counter (block-accurate, written by the audio
/// thread) -- the sample clock with zero transport jitter.
///
/// # Safety
/// `handle` from [`clausters_open`].
#[cfg(feature = "realtime")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn clausters_clock(handle: *mut Clausters) -> u64 {
    match unsafe { handle.as_ref() } {
        Some(h) => h.segment.clock().load(Ordering::Acquire),
        None => 0,
    }
}

/// The device sample rate.
///
/// # Safety
/// `handle` from [`clausters_open`].
#[cfg(feature = "realtime")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn clausters_sample_rate(handle: *mut Clausters) -> f64 {
    match unsafe { handle.as_ref() } {
        Some(h) => h.segment.sample_rate(),
        None => 0.0,
    }
}

/// Writes a control bus directly in the data plane: the engine's `InCtl`
/// reads this very atomic on the next block -- no command, no round trip.
///
/// # Safety
/// `handle` from [`clausters_open`].
#[cfg(feature = "realtime")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn clausters_ctl_set(handle: *mut Clausters, index: u32, value: f32) {
    if let Some(h) = unsafe { handle.as_ref() } {
        h.segment.control_buses().set(index as usize, value);
    }
}

/// Reads a control bus from the data plane.
///
/// # Safety
/// `handle` from [`clausters_open`].
#[cfg(feature = "realtime")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn clausters_ctl_get(handle: *mut Clausters, index: u32) -> f32 {
    match unsafe { handle.as_ref() } {
        Some(h) => h.segment.control_buses().get(index as usize),
        None => 0.0,
    }
}

/// Shuts the embedded server down (sends `/server_quit` through the ring, joins
/// the network thread, stops the audio stream) and frees the handle. The
/// shutdown is [`Clausters`]'s `Drop`; this just reclaims the box.
///
/// # Safety
/// `handle` from [`clausters_open`], used at most once.
#[cfg(feature = "realtime")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn clausters_close(handle: *mut Clausters) {
    if handle.is_null() {
        return;
    }
    // SAFETY: ownership returns from clausters_open's Box::into_raw; dropping
    // the box runs `Clausters::drop` (the /server_quit + join).
    drop(unsafe { Box::from_raw(handle) });
}

/// Reads an audio file's **header** -- its shape, without decoding a sample --
/// through the decoder [`clausters_read_soundfile`] uses, so the two never
/// disagree about a file.
///
/// Writes the frame count, channel count and sample rate into the three out
/// pointers, the container's short name (`wav`, `flac`, ...) into (`codec`,
/// `codec_cap`) and the sample format the file stores (`int8`, `int16`,
/// `int24`, `int32`, `float`, `double`, or another integer width a lossless
/// format has; empty for a lossy format) into (`sample_format`, `format_cap`), both
/// NUL-terminated. Returns 0, or -1 with a message in (`err`, `err_cap`).
///
/// # Safety
/// `path` must be a NUL-terminated UTF-8 string; the three out pointers must
/// be writable; each text buffer either NULL or writable for its capacity.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)] // a C signature: one out pointer per field
pub unsafe extern "C" fn clausters_soundfile_info(
    path: *const std::ffi::c_char,
    out_frames: *mut u64,
    out_channels: *mut u32,
    out_sample_rate: *mut f64,
    codec: *mut u8,
    codec_cap: usize,
    sample_format: *mut u8,
    format_cap: usize,
    err: *mut u8,
    err_cap: usize,
) -> i32 {
    let result = (|| {
        if path.is_null() {
            return Err("null path".to_string());
        }
        // SAFETY: caller contract.
        let p = unsafe { std::ffi::CStr::from_ptr(path) }
            .to_str()
            .map_err(|e| format!("path is not UTF-8: {e}"))?;
        crate::server::nrt::probe_audio(p)
    })();
    match result {
        Ok(info) => {
            // SAFETY: caller contract.
            unsafe {
                *out_frames = info.frames;
                *out_channels = info.channels as u32;
                *out_sample_rate = info.sample_rate;
            }
            write_error(&info.codec, codec, codec_cap);
            write_error(
                info.sample_format.as_deref().unwrap_or(""),
                sample_format,
                format_cap,
            );
            0
        }
        Err(e) => {
            write_error(&e, err, err_cap);
            -1
        }
    }
}

/// Writes `samples` interleaved `f32` samples of `channels` channels at
/// `sample_rate` to a WAV file at `path`, with the header and the encoder a
/// page writes its files with. `sample_format` is a name of the writing family
/// (`dsp::pcm::Encoding::named`). Returns 0, or -1
/// with a message in (`err`, `err_cap`).
///
/// # Safety
/// `path` and `sample_format` must be NUL-terminated UTF-8 strings; `data`
/// readable for `samples` floats (or NULL when `samples` is 0); `err` either
/// NULL or writable for `err_cap` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn clausters_write_soundfile(
    path: *const std::ffi::c_char,
    data: *const f32,
    samples: u64,
    channels: u32,
    sample_rate: f64,
    sample_format: *const std::ffi::c_char,
    err: *mut u8,
    err_cap: usize,
) -> i32 {
    let result = (|| {
        if path.is_null() || sample_format.is_null() {
            return Err("null path or sample format".to_string());
        }
        // SAFETY: caller contract.
        let p = unsafe { std::ffi::CStr::from_ptr(path) }
            .to_str()
            .map_err(|e| format!("path is not UTF-8: {e}"))?;
        // SAFETY: caller contract.
        let format = unsafe { std::ffi::CStr::from_ptr(sample_format) }
            .to_str()
            .map_err(|e| format!("sample format is not UTF-8: {e}"))?;
        let values = if samples == 0 || data.is_null() {
            Vec::new()
        } else {
            // SAFETY: caller contract: `data` holds `samples` floats.
            unsafe { std::slice::from_raw_parts(data, samples as usize) }.to_vec()
        };
        crate::server::nrt::write_audio(p, values, channels as usize, sample_rate, format)
    })();
    match result {
        Ok(()) => 0,
        Err(e) => {
            write_error(&e, err, err_cap);
            -1
        }
    }
}

/// Reads an audio file into a malloc'd **interleaved** `f32` buffer -- the
/// same decoder `/buffer_allocRead` uses, so a client never needs one of its own.
/// A WAV, an RF64 or a W64 is read by `dsp::pcm`; FLAC, OGG/Vorbis, MP3,
/// MP4/AAC, ALAC, AIFF and the rest decode through symphonia. Integer files are scaled to `[-1, 1]`: whatever the
/// file holds, what comes back is `f32`.
///
/// Reads `num_frames` frames from `file_start` (`num_frames <= 0` means "to
/// the end"). Writes the frame count, channel count and the file's own sample
/// rate -- the decoder never resamples -- into the three out pointers. On
/// failure returns NULL and writes a message into (`err`, `err_cap`).
///
/// Free the result with [`clausters_free_samples`], passing
/// `frames * channels`.
///
/// # Safety
/// `path` must be a NUL-terminated UTF-8 string; the three out pointers must
/// be writable; `err` either NULL or writable for `err_cap` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn clausters_read_soundfile(
    path: *const std::ffi::c_char,
    file_start: u64,
    num_frames: i64,
    out_frames: *mut u64,
    out_channels: *mut u32,
    out_sample_rate: *mut f64,
    err: *mut u8,
    err_cap: usize,
) -> *mut f32 {
    let result = (|| {
        if path.is_null() {
            return Err("null path".to_string());
        }
        // SAFETY: caller contract.
        let p = unsafe { std::ffi::CStr::from_ptr(path) }
            .to_str()
            .map_err(|e| format!("path is not UTF-8: {e}"))?;
        crate::server::nrt::read_audio(p, file_start as usize, num_frames)
    })();
    match result {
        Ok(buffer) => {
            // SAFETY: caller contract.
            unsafe {
                *out_frames = buffer.frames() as u64;
                *out_channels = buffer.channels() as u32;
                *out_sample_rate = buffer.sample_rate();
            }
            let mut samples = buffer.to_vec().into_boxed_slice();
            let ptr = samples.as_mut_ptr();
            std::mem::forget(samples);
            ptr
        }
        Err(e) => {
            write_error(&e, err, err_cap);
            std::ptr::null_mut()
        }
    }
}
