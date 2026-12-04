//! Bringing the server up, running it, and the housekeeping the loop does
//! between packets.
//!
//! [`OscServer::run`] is the network thread: it drains every carrier, pumps the
//! subscriptions, collects what the async pipelines finished, and drops the
//! garbage the audio thread handed back. [`OscServer::step`] is the same turn
//! for a host that drives the engine itself (headless/wasm), where there is no
//! blocking recv to wait on.

use super::*;

/// The def's name as the store spells it: the file stem, which is what
/// `DefStore` writes a def under.
fn def_name(path: &std::path::Path) -> std::borrow::Cow<'_, str> {
    path.file_stem()
        .map(|s| s.to_string_lossy())
        .unwrap_or_else(|| path.to_string_lossy())
}

impl OscServer {
    pub fn bind(
        addr: impl ToSocketAddrs,
        info: ServerInfo,
        handle: EngineHandle,
    ) -> io::Result<Self> {
        let socket = UdpSocket::bind(addr)?;
        // Periodic wakeups so garbage gets collected even without traffic.
        socket.set_read_timeout(Some(GC_INTERVAL))?;
        // The async workers end that wait the moment a result lands, so the
        // interval above is housekeeping and not the latency of a reply.
        let waker = crate::osc::wake::Waker::to(loopback(socket.local_addr()?)).ok();
        // The async threads account their work in the same table the engine
        // does, which is what makes `/server_load` one reading of the server
        // rather than one of the audio thread (`server::meters`).
        let nrt = NrtRunner::spawn(waker.clone(), Arc::clone(handle.meters()));
        let clock = TimeSource::Wall {
            epoch: Instant::now(),
        };
        let mut server = Self::build(info, handle, nrt, clock, waker);
        server.socket = Some(socket);
        server.budget = ServeBudget::UNLIMITED;
        Ok(server)
    }

    /// A server with **no socket front** -- the pulled mode. Commands and
    /// replies travel only through the ring attached with
    /// [`Self::attach_ipc`], and the host drives the loop by calling
    /// [`Self::step`] before each block instead of [`Self::run`]. This is the
    /// shape behind the wasm/AudioWorklet build and the native pulled-callback
    /// embedding (`ClaustersHeadless`).
    ///
    /// Differences from [`Self::bind`], all consequences of having no thread
    /// of its own: NRT jobs run **inline** on the driving thread (same order,
    /// same results), and streams/timetags take their time from the **engine
    /// sample clock** rather than the wall clock (`TimeSource::Sample`) --
    /// `unix_epoch` (Unix seconds at sample 0) anchors that axis so a
    /// wall-clocked client's bundle timetags still land correctly; pass the
    /// current time for live use, or any fixed origin for deterministic runs.
    pub fn headless(info: ServerInfo, handle: EngineHandle, unix_epoch: f64) -> Self {
        Self::build(
            info,
            handle,
            NrtRunner::inline(),
            TimeSource::Sample { unix_epoch },
            None,
        )
    }

    /// **A server an application holds in its process**: the application's
    /// engine served as any server's is, so a client reaching it over a
    /// segment ([`Self::attach_ipc`]) and the application's own built
    /// commands share one translator, one mirror of the node tree, one set
    /// of lanes and transports, and one collection of what the engine hands
    /// back. No socket: whoever holds it drives the loop with
    /// [`Self::step`]. Its NRT jobs run on a thread of their own natively, so
    /// a long read never holds the application, and inline in a page; its
    /// time is the engine's sample clock, `unix_epoch` (Unix seconds at
    /// sample 0) anchoring a wall-clocked client's timetags.
    ///
    /// The application builds its commands with [`Self::translator_mut`],
    /// sends them through [`Self::handle_mut`], tells the server what they
    /// moved of a transport ([`Self::observe_sent`]), and takes what the
    /// engine handed back for it ([`Self::take_handed`]).
    pub fn embedded(info: ServerInfo, handle: EngineHandle, unix_epoch: f64) -> Self {
        #[cfg(not(target_arch = "wasm32"))]
        let nrt = NrtRunner::spawn(None, Arc::clone(handle.meters()));
        #[cfg(target_arch = "wasm32")]
        let nrt = NrtRunner::inline();
        let mut server = Self::build(info, handle, nrt, TimeSource::Sample { unix_epoch }, None);
        server.handed = Some(Vec::new());
        server
    }

    /// What [`Self::bind`] and [`Self::headless`] share: everything but the
    /// socket, the NRT runner, the clock and the budget. `waker` is what the
    /// async workers wake the loop with; a headless server has no loop to
    /// wake.
    fn build(
        info: ServerInfo,
        handle: EngineHandle,
        nrt: NrtRunner,
        clock: TimeSource,
        #[cfg_attr(
            not(any(
                feature = "faust",
                all(
                    any(feature = "plugin-clap", feature = "plugin-vst3"),
                    target_os = "linux"
                )
            )),
            allow(unused_variables)
        )]
        waker: Option<crate::osc::wake::Waker>,
    ) -> Self {
        let meters = Arc::clone(handle.meters());
        let mut translator = CmdTranslator::with_limits(
            handle.sample_rate,
            handle.audio_buses,
            handle.control_buses().len(),
            handle.limits,
        );
        // The disk threads of the synths it builds are this server's workers,
        // and its synths draw from the engine's generators.
        translator.set_meters(Arc::clone(&meters));
        translator.set_generators(Arc::clone(handle.generators()));
        #[cfg(all(
            any(feature = "plugin-clap", feature = "plugin-vst3"),
            target_os = "linux"
        ))]
        {
            translator.device = Some(handle.shared_counters());
        }
        let transports = vec![Transport::default(); handle.limits.transports];
        #[cfg(all(
            any(feature = "plugin-clap", feature = "plugin-vst3"),
            target_os = "linux"
        ))]
        let plugin_workers = commands::plugin::PluginWorkers::spawn({
            #[cfg(feature = "faust")]
            {
                waker.clone()
            }
            #[cfg(not(feature = "faust"))]
            {
                waker
            }
        });
        Self {
            socket: None,
            info,
            handle,
            translator,
            nrt,
            budget: ServeBudget::default(),
            clients: Vec::new(),
            profile: profile::NetProfile::default(),
            next_notify_id: 1,
            streams: Vec::new(),
            tap_streams: Vec::new(),
            buffer_streams: Vec::new(),
            tap_rings: Vec::new(),
            tap_refs: Vec::new(),
            tap_buf: Vec::new(),
            clock,
            ipc: None,
            handed: None,
            ring_packets: 0,
            local_sinks: Vec::new(),
            segment: None,
            shm_path: None,
            owns_samples: false,
            shared_buffers: Vec::new(),
            tcp: None,
            #[cfg(not(target_arch = "wasm32"))]
            ws: None,
            #[cfg(feature = "midi")]
            midi: None,
            store: None,
            prune_dead_defs: false,
            recv_buf: vec![0; RECV_BUF_SIZE],
            #[cfg(feature = "faust")]
            faust_compiler: CompilerThread::spawn(waker, meters),
            #[cfg(all(
                any(feature = "plugin-clap", feature = "plugin-vst3"),
                target_os = "linux"
            ))]
            plugin_workers,
            #[cfg(all(
                any(feature = "plugin-clap", feature = "plugin-vst3"),
                target_os = "linux"
            ))]
            plugin_claims: std::collections::HashMap::new(),
            #[cfg(all(
                any(feature = "plugin-clap", feature = "plugin-vst3"),
                target_os = "linux"
            ))]
            text_reads: std::collections::HashSet::new(),
            #[cfg(all(
                any(feature = "plugin-clap", feature = "plugin-vst3"),
                target_os = "linux"
            ))]
            plugin_tickets: 0,
            #[cfg(all(
                any(feature = "plugin-clap", feature = "plugin-vst3"),
                target_os = "linux"
            ))]
            plugin_spares_building: std::collections::HashSet::new(),
            nrt_submitted: 0,
            nrt_replacing: Default::default(),
            nrt_drained: 0,
            faust_submitted: 0,
            faust_drained: 0,
            pending_syncs: Vec::new(),
            transports,
            lanes: Default::default(),
            post_errors: true,
            max_frame: crate::osc::DEFAULT_MAX_FRAME,
            max_stream_buses: crate::osc::DEFAULT_MAX_STREAM_BUSES,
            max_clients: crate::osc::DEFAULT_MAX_CLIENTS,
            client_slots: None,
        }
    }

    /// Drops a persisted def that will not load instead of warning about it
    /// (`--prune-defs`). Set it **before** [`Self::attach_store`], which is
    /// where the reload happens.
    pub fn prune_dead_defs(&mut self, on: bool) {
        self.prune_dead_defs = on;
    }

    /// Enables on-disk persistence and reloads whatever defs the store
    /// already holds. SynthDefs are recompiled inline (cheap); Faust defs are
    /// queued on the compiler thread, restoring from the bitcode cache when
    /// possible, so the socket starts serving immediately and the library
    /// loads incrementally.
    pub fn attach_store(&mut self, store: DefStore) {
        let mut dead: Vec<std::path::PathBuf> = Vec::new();
        #[cfg(feature = "synth")]
        for (path, spec) in store.load_synthdef_specs() {
            if let Err(e) = self.translator.d_recv(&[OscType::Blob(spec)]) {
                warn!(
                    "persisted SynthDef '{}' failed to load: {e}",
                    def_name(&path)
                );
                dead.push(path);
            }
        }
        // Same courtesy as the Faust case below: a build without the `synth`
        // family cannot reload persisted SynthDefs, so say it once.
        #[cfg(not(feature = "synth"))]
        if !store.load_synthdef_specs().is_empty() {
            warn!(
                "persisted SynthDefs found but this build lacks the `synth` feature; skipping them"
            );
        }
        #[cfg(all(feature = "faust", not(target_arch = "wasm32")))]
        for (dir, record) in crate::faust::cache::read_records(store.load_faustdef_records()) {
            let request = CompileRequest {
                name: record.name.clone(),
                payload: record.to_payload(),
                client: None,
                cache: Some(Box::new(CacheJob {
                    // its own folder, where its bitcode is: one this store
                    // only reads too, since what is written there is a cache
                    dir,
                    restore: Some(record),
                    by_content: false,
                })),
            };
            if self.faust_compiler.submit(request).is_err() {
                warn!("compiler thread down: cannot reload persisted Faust defs");
                break;
            }
            self.faust_submitted += 1;
        }
        // Without the `faust` feature there is no compiler to reload them, so a
        // bundle's Faust defs are silently inert -- warn so a standalone built
        // without `faust` does not look like it "lost" instruments.
        #[cfg(not(feature = "faust"))]
        if !store.load_faustdef_records().is_empty() {
            warn!(
                "persisted Faust defs found but this build lacks the `faust` feature; skipping them"
            );
        }
        #[cfg(all(
            any(feature = "plugin-clap", feature = "plugin-vst3"),
            target_os = "linux"
        ))]
        for (path, bytes) in store.load_plugindef_records() {
            let loaded = serde_json::from_slice::<crate::plugin::PluginRecord>(&bytes)
                .map_err(|e| e.to_string())
                .and_then(|record| match record.surface {
                    // The probe ran when the def was sent; a node's first
                    // instance checks the binary still matches it.
                    Some(surface) => crate::plugin::PluginDef::restore(record.reference, surface)
                        .map(|def| (record.name, def)),
                    // A record from before surfaces were kept is probed once
                    // and rewritten with the surface it reports.
                    None => {
                        let def = crate::plugin::PluginDef::probe(
                            record.reference,
                            self.handle.sample_rate,
                        )?;
                        let rewritten = serde_json::to_vec(&def.reference)
                            .and_then(|reference| {
                                Ok((reference, serde_json::to_vec(&def.surface())?))
                            })
                            .map_err(std::io::Error::from)
                            .and_then(|(reference, surface)| {
                                // only where this store writes: the record
                                // of a folder under it is left as it is
                                if !store.writes(&path) {
                                    return Ok(());
                                }
                                store.save_plugindef(&record.name, &reference, Some(&surface))
                            });
                        if let Err(error) = rewritten {
                            warn!(
                                "persisted plugin def '{}' not rewritten with its surface: {error}",
                                path.display()
                            );
                        }
                        Ok((record.name, def))
                    }
                });
            match loaded {
                Ok((name, def)) => {
                    self.translator.plugin_defs.insert(name, Arc::new(def));
                }
                Err(error) => {
                    warn!(
                        "persisted plugin def '{}' unavailable: {error}; retained unless --prune-defs is requested",
                        path.display()
                    );
                    if self.prune_dead_defs {
                        dead.push(path);
                    }
                }
            }
        }
        // GraphDefs load after the synth/faust defs (their members may
        // reference those names); validation is structural, so any still-
        // missing member only fails later at /graph_new.
        for (path, spec) in store.load_graphdef_specs() {
            if let Err(e) = self.translator.d_graph(&[OscType::Blob(spec)]) {
                warn!(
                    "persisted GraphDef '{}' failed to load: {e}",
                    def_name(&path)
                );
                dead.push(path);
            }
        }
        self.retire_dead_defs(&dead, &store);
        // Boot order: defs -> graphdefs -> bindings -> boot preset, so a
        // binding's instrument and a boot graph's name already resolve.
        for pb in store.load_bindings() {
            let channel = pb.channel;
            let mut cmds = Vec::new();
            match self.translator.restore_binding(pb, &mut cmds) {
                Ok(()) => self.ship_boot_cmds(cmds),
                Err(e) => warn!("persisted MIDI binding (channel {channel}) failed: {e}"),
            }
        }
        for boot in store.load_boot() {
            let mut args = vec![
                OscType::String(boot.graph.clone()),
                OscType::Int(-1),
                OscType::Int(0),
                OscType::Int(0),
            ];
            for (port, value) in boot.ports {
                args.push(OscType::String(port));
                args.push(OscType::Float(value));
            }
            let msg = OscMessage {
                addr: "/graph_new".into(),
                args,
            };
            let mut cmds = Vec::new();
            match self.translator.translate(&msg, &mut cmds) {
                Ok(()) => self.ship_boot_cmds(cmds),
                Err(e) => warn!("boot graph '{}' failed: {e}", boot.graph),
            }
        }
        self.store = Some(store);
    }

    /// What a reload does with the defs that did not load: name them, or --
    /// under `--prune-defs` -- drop them.
    ///
    /// Failing to load is **not** by itself a reason to delete: a def whose
    /// family this build lacks fails too, and a `--no-default-features` boot
    /// would eat the library. So the default is to say which def and where the
    /// library is, once, with the one command that clears it -- the warnings
    /// were repeating every boot forever with no way to tell what they were
    /// about (a `PlayBuf` that grew from four inputs to seven left seven of
    /// them on the author's machine).
    ///
    /// A server in a project drops the project's alone: the user's under it are
    /// what every other program of theirs uses, and they are named.
    fn retire_dead_defs(&self, dead: &[std::path::PathBuf], store: &DefStore) {
        for folder in store.folders() {
            let count = dead
                .iter()
                .filter(|path| store.holding(path) == Some(folder))
                .count();
            let pruned = self.prune_dead_defs && store.writes(folder);
            if count > 0 && !pruned {
                warn!(
                    "{count} persisted def(s) did not load, and will warn again at every boot; \
                     they are in {} -- drop them with `clausters --prune-defs`{}",
                    folder.join("defs").display(),
                    if store.writes(folder) {
                        ""
                    } else {
                        " --no-project"
                    }
                );
            }
        }
        if !self.prune_dead_defs {
            return;
        }
        for path in dead.iter().filter(|path| store.writes(path)) {
            match std::fs::remove_file(path) {
                Ok(()) => warn!("pruned the persisted def '{}'", def_name(path)),
                Err(e) => warn!("cannot prune {}: {e}", path.display()),
            }
        }
    }

    /// Ships commands produced during the boot reload (binding restore / boot
    /// preset) to the engine. A full FIFO at boot is logged, not fatal.
    fn ship_boot_cmds(&mut self, cmds: Vec<Cmd>) {
        if let Err(e) = self.send_all(cmds) {
            warn!("{e} during boot reload");
        }
    }

    /// Blocks serving requests until a `/server_quit` arrives. Requires the UDP
    /// front ([`Self::bind`]); a headless server is driven by [`Self::step`].
    pub fn run(&mut self) -> io::Result<()> {
        self.udp()?;
        loop {
            // `Role::Net` is the serving turn and never the wait for the next
            // packet, so the bracket closes before the blocking recv and
            // reopens on whatever it returns (`server::meters`).
            let busy = crate::server::meters::stamp();
            if let Flow::Quit = self.drain_ring() {
                return Ok(());
            }
            if let Flow::Quit = self.drain_tcp() {
                return Ok(());
            }
            if let Flow::Quit = self.drain_ws() {
                return Ok(());
            }
            self.drain_midi();
            self.prune_disconnected();
            self.pump_subscriptions();
            self.meter_net(busy);
            let socket = self.socket.as_ref().expect("run() checked the socket");
            let (len, from) = match socket.recv_from(&mut self.recv_buf) {
                Ok(ok) => ok,
                Err(e)
                    if matches!(
                        e.kind(),
                        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                    ) =>
                {
                    let busy = crate::server::meters::stamp();
                    self.collect_async();
                    self.meter_net(busy);
                    continue;
                }
                // A previous send to a now-closed client port can surface as
                // ECONNREFUSED on the next recv (Linux); not fatal.
                Err(e) if e.kind() == io::ErrorKind::ConnectionRefused => continue,
                // A signal delivered to this thread interrupts the recv with
                // EINTR (SA_RESTART does not restart a recv under a socket
                // timeout); a signal is not an error, keep serving.
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(e),
            };
            let busy = crate::server::meters::stamp();
            if len == 0 {
                // A zero-length datagram is a wake: a reader queued a TCP frame
                // or a disconnect, or a worker thread finished a job
                // (`crate::osc::wake`). Collect before looping back, since a
                // finished result is reported from here and nowhere else.
                self.collect_async();
                self.meter_net(busy);
                continue;
            }
            // The single decode entry point for every transport (`crate::osc`).
            let packet = match crate::osc::decode_packet(&self.recv_buf[..len]) {
                Ok(packet) => packet,
                Err(e) => {
                    warn!("malformed OSC packet from {from}: {e}");
                    self.meter_net(busy);
                    continue;
                }
            };
            let flow = self.handle_packet(packet, ClientId::Udp(from));
            self.collect_async();
            self.meter_net(busy);
            if let Flow::Quit = flow {
                return Ok(());
            }
        }
    }

    /// One pulled iteration of the serving loop: drain the ring, run queued
    /// buffer jobs, send due stream snapshots, collect garbage and async
    /// results. The headless counterpart of one [`Self::run`] turn -- call it
    /// before each `process_block` (or at any convenient cadence). Returns
    /// `true` once a `/server_quit` has arrived.
    ///
    /// **A turn drains what fits, not everything.** The ceiling is
    /// [`ServeBudget`] ([`Self::set_budget`]), because this turn is spent on
    /// the thread that owes the next block of audio: what does not fit stays
    /// queued -- in the ring, or in the runner -- and is taken on the following
    /// turns, in arrival order. Nothing is dropped and no reply is lost; a
    /// burst becomes latency instead of a missed deadline.
    pub fn step(&mut self) -> bool {
        let busy = crate::server::meters::stamp();
        if let Flow::Quit = self.drain_ring_limited(self.budget.ring_packets) {
            self.meter_net(busy);
            return true;
        }
        // Between arriving and being done: a `/buffer_*` command was queued by
        // the drain above and runs here, at most `nrt_jobs` of them, so a burst
        // becomes several turns instead of one long one. In thread mode this is
        // a no-op -- the thread is the pump.
        self.nrt.pump(self.budget.nrt_jobs);
        self.pump_subscriptions();
        self.collect_async();
        self.meter_net(busy);
        false
    }

    /// Serves every subscription that is due -- the three streams. One turn of [`Self::run`] and of
    /// [`Self::step`] both end their serving with it.
    fn pump_subscriptions(&mut self) {
        use crate::server::meters::Phase;
        self.metered(Phase::Lanes, Self::feed_lanes);
        self.metered(Phase::Streams, Self::pump_streams);
        self.metered(Phase::TapStreams, Self::pump_tap_streams);
        self.metered(Phase::BufferStreams, Self::pump_buffer_streams);
    }

    /// Runs one part of the serving turn, accounted to its phase.
    fn metered(&mut self, phase: crate::server::meters::Phase, part: impl FnOnce(&mut Self)) {
        let busy = crate::server::meters::stamp();
        part(self);
        self.handle.meters().add_phase(phase, busy.elapsed_nanos());
    }

    /// Closes a `Role::Net` bracket. A turn is metered in pieces because the
    /// blocking recv sits in the middle of one and waiting is not work.
    fn meter_net(&self, busy: crate::server::meters::Stamp) {
        self.handle
            .meters()
            .add(crate::server::meters::Role::Net, 0, busy.elapsed_nanos());
    }

    /// Sets what one [`step`](Self::step) may do. Defaults to
    /// [`ServeBudget::default`] on the headless server and to
    /// [`ServeBudget::UNLIMITED`] on the bound one, where a turn is not
    /// borrowed from the audio callback.
    pub fn set_budget(&mut self, budget: ServeBudget) {
        self.budget = budget;
    }

    /// Hands the jobs the host does better over to it -- reading a soundfile,
    /// where the filesystem is the host's and not ours. Off by default: a
    /// server that does not call this runs every job itself, as before.
    pub fn delegate_jobs(&mut self) {
        self.nrt = NrtRunner::delegating();
    }

    /// The next job for the host, if one is waiting. See
    /// [`NrtRunner::take_delegated`].
    pub fn take_delegated(&mut self) -> Option<crate::server::nrt::DelegatedJob> {
        self.nrt.take_delegated()
    }

    /// One run of the outstanding write's payload. See
    /// [`NrtRunner::delegated_write_chunk`].
    pub fn write_chunk(&self, at: usize, frames: usize) -> Vec<f32> {
        self.nrt.delegated_write_chunk(at, frames)
    }

    /// Answers a delegated job. See [`NrtRunner::finish_delegated`].
    pub fn finish_delegated(&mut self, ticket: u64, outcome: Result<(), String>) {
        self.nrt.finish_delegated(ticket, outcome);
    }

    /// The Faust compilations waiting for the host, if this build's compiler is
    /// the page's queue rather than a thread. See `faust::compiler_web`.
    #[cfg(all(feature = "faust", target_arch = "wasm32"))]
    pub fn take_faust_jobs(&mut self) -> Vec<crate::faust::compiler::CompileJob> {
        self.faust_compiler.take_jobs()
    }

    /// Answers one of them: the linked def, or the compiler's own error text
    /// for the `/fail` reply. See `faust::compiler_web`.
    #[cfg(all(feature = "faust", target_arch = "wasm32"))]
    pub fn finish_faust(
        &mut self,
        ticket: u64,
        outcome: Result<crate::faust::synth::FaustDef, String>,
    ) {
        self.faust_compiler.finish(ticket, outcome);
    }

    /// Work this server has accepted and not yet done: ring packets are not
    /// counted (they sit in the ring, which knows its own depth), buffer jobs
    /// are, and so are Faust compilations the page's host still owes. Non-zero
    /// means a following turn has something to do.
    pub fn backlog(&self) -> usize {
        // The page's Faust compiler is a queue this server owns; a native one
        // is a thread that answers on its own and is nobody's backlog.
        #[cfg(all(feature = "faust", target_arch = "wasm32"))]
        let waiting = self.faust_compiler.backlog();
        #[cfg(not(all(feature = "faust", target_arch = "wasm32")))]
        let waiting = 0;
        self.nrt.pending() + waiting
    }

    /// One housekeeping pass: the garbage the audio thread handed back, and
    /// whatever the async workers finished. Every path out of the recv runs
    /// it -- a packet, an idle tick, and a wake datagram alike -- so a result is
    /// reported as soon as the loop learns of it.
    pub(in crate::osc::server) fn collect_async(&mut self) {
        self.metered(
            crate::server::meters::Phase::Collect,
            Self::collect_finished,
        );
    }

    fn collect_finished(&mut self) {
        self.collect_garbage();
        self.collect_nrt_results();
        #[cfg(feature = "faust")]
        self.collect_faust_results();
        #[cfg(all(
            any(feature = "plugin-clap", feature = "plugin-vst3"),
            target_os = "linux"
        ))]
        self.collect_plugin_results();
    }

    /// Drops what the audio thread discarded, keeps the def mirror in sync
    /// and forwards node lifecycle events to `/server_notify` clients.
    pub(in crate::osc::server) fn collect_garbage(&mut self) {
        self.collect_freed();
        self.free_emptied_slots();
        let mut cmds = Vec::new();
        self.translator.prepare_compensation(&mut cmds, 0);
        if !cmds.is_empty() && self.handle.send_batch(cmds).is_err() {
            self.translator.invalidate_compensation();
            warn!("command FIFO full while publishing compensation");
        }
    }

    /// Frees each graph voice whose members all ended on their own
    /// ([`CmdTranslator::take_emptied_slots`]).
    fn free_emptied_slots(&mut self) {
        for slot in self.translator.take_emptied_slots() {
            // A member marked `ends` may have freed it already.
            if self.translator.mirror.get(slot).is_none() {
                continue;
            }
            let mut cmds = Vec::new();
            let free = OscMessage {
                addr: "/node_free".into(),
                args: vec![OscType::Int(slot)],
            };
            match self.translator.translate(&free, &mut cmds) {
                Ok(()) => {
                    if let Err(why) = self.send_all(cmds) {
                        warn!("the emptied slot {slot} was not freed: {why}");
                    }
                }
                Err(why) => warn!("the emptied slot {slot} was not freed: {why}"),
            }
        }
    }

    /// The audio thread's garbage, and the node events beside it.
    fn collect_freed(&mut self) {
        while let Some(g) = self.handle.pop_garbage() {
            match g {
                Garbage::RetiredCompensation(_) => {}
                Garbage::FreedSynth { id, synth, cost } => {
                    let def = self.translator.mirror.synth_info(id).map(|(def, _)| def);
                    let def = def
                        .map(Box::from)
                        .or_else(|| self.translator.mirror.take_synth_epitaph(id));
                    self.profile.retire(def, cost);
                    self.translator.forget_freed_synth(id, synth.incarnation());
                }
                Garbage::FreedGroup { id, .. } => {
                    // A governed group that has been freed cannot govern
                    // anything: unbind rather than leave the transport pointing
                    // at a node that no longer exists.
                    if let Some(k) = self.transports.iter().position(|t| t.group == Some(id)) {
                        self.transports[k].group = None;
                        self.handle
                            .send(Cmd::TransportGroup {
                                transport: k,
                                id: -1,
                            })
                            .ok();
                        self.broadcast_transport(k);
                    }
                    if let Some(k) = self.transports.iter().position(|t| t.follow == Some(id)) {
                        self.transports[k].follow = None;
                        self.handle
                            .send(Cmd::TransportFollow {
                                transport: k,
                                id: -1,
                            })
                            .ok();
                        self.broadcast_transport(k);
                    }
                }
                Garbage::FreedBuffer(_) | Garbage::RetiredSynth(_) => {}
                Garbage::TransportEnded { transport } => {
                    self.on_transport_ended(transport);
                    self.hand(Handed::Ended(transport));
                }
                // A cue is an application engine's, never sent over the wire.
                Garbage::TransportCued { transport, .. } => self.hand(Handed::Cued(transport)),
                Garbage::SpentBundle(cmds) => {
                    // The executed shell of a timed bundle (empty), or one a
                    // `/sched_clear` dropped with its commands still in it:
                    // the nodes those would have made never existed.
                    self.forget_unrun(&cmds);
                }
                Garbage::RejectedBundle(cmds) => {
                    warn!("engine rejected a timed bundle (schedule queue full)");
                    self.forget_unrun(&cmds);
                }
                // a lane the server does not hold is the application's
                Garbage::EventLaneSpent {
                    tag, start, fired, ..
                } if self.handed.is_some() && !self.lanes.has(tag.lane) => {
                    self.hand(Handed::LaneSpent { tag, start, fired });
                }
                Garbage::EventLaneSpent {
                    tag, start, fired, ..
                } => self.lane_spent(tag, &start, fired),
                Garbage::RejectedSynth { id, why, .. } | Garbage::RejectedGroup { id, why, .. } => {
                    // Don't touch the mirror: on a duplicate-ID rejection the
                    // original node is still alive under this ID. The rejected
                    // id never became a node -- return it to its registry, and
                    // tell the `/server_notify` clients (the rejection is async, so
                    // there is no requester to reply to): a client registry
                    // reconciles its in-flight id off this `/fail`, since no
                    // `/node_end` will ever come for it.
                    //
                    // The `/fail` goes out either way, because a client's
                    // in-flight id has to come back whichever way the node
                    // died. What the reason changes is the **log**: a target
                    // freed inside the emission headroom is a re-cued pass, not
                    // a fault, and it used to warn on every press of stop.
                    self.translator.release_node_id(id);
                    report_rejected(id, why, "engine");
                    let args = vec![
                        OscType::String("/synth_new".into()),
                        OscType::String(format!("engine rejected node {id}: {}", why.as_str())),
                        OscType::Int(id),
                    ];
                    self.notify("/fail", args);
                }
            }
        }
        while let Some(ev) = self.handle.pop_event() {
            // A replaced/free generation can report its death after this ID
            // already names another node. Never release or notify the new ID.
            if ev.kind == NodeEventKind::End
                && !ev.is_group
                && self.translator.mirror.get(ev.id).is_some()
            {
                continue;
            }
            let addr = match ev.kind {
                NodeEventKind::Go => "/node_start",
                NodeEventKind::End => "/node_end",
            };
            // A death returns the id to whichever server-owned range it came
            // from (auto, MIDI); client-range ids recycle client-side off the
            // same `/node_end` broadcast below.
            if ev.kind == NodeEventKind::End {
                self.translator.release_node_id(ev.id);
                // A voice whose graph exists for it takes the graph along.
                if let Some(group) = self.translator.member_ended(ev.id) {
                    let mut cmds = Vec::new();
                    let free = OscMessage {
                        addr: "/node_free".into(),
                        args: vec![OscType::Int(group)],
                    };
                    match self.translator.translate(&free, &mut cmds) {
                        Ok(()) => {
                            if let Err(why) = self.send_all(cmds) {
                                warn!("the graph of ended node {} was not freed: {why}", ev.id);
                            }
                        }
                        Err(why) => warn!("the graph of ended node {} was not freed: {why}", ev.id),
                    }
                }
            }
            // id, parent, previous, next, isGroup, name. We don't track
            // sibling IDs on this side, so previous/next are -1. The name is
            // the group's `/group_name` (empty for a synth or an unnamed
            // group): a client watching the tree learns *which* channel came
            // up or went away without a follow-up query -- and for a death
            // there is no query left to make, which is why the mirror keeps
            // the label one beat longer than the entry.
            let name = match (ev.is_group, ev.kind) {
                (false, _) => String::new(),
                (true, NodeEventKind::Go) => self.translator.group_name(ev.id).to_string(),
                (true, NodeEventKind::End) => self.translator.take_group_epitaph(ev.id),
            };
            let args = vec![
                OscType::Int(ev.id),
                OscType::Int(ev.parent_id),
                OscType::Int(-1),
                OscType::Int(-1),
                OscType::Int(ev.is_group as i32),
                OscType::String(name),
            ];
            self.notify(addr, args);
        }
        // Side-effect replies: `SendTrig`/`SendReply` reply to `/server_notify`
        // clients; `Poll` posts to the server console and, when its trigid is
        // set, also sends `/node_trigger`.
        while let Some(msg) = self.handle.pop_reply() {
            match msg.kind {
                ReplyKind::PluginControl => {
                    #[cfg(all(
                        any(feature = "plugin-clap", feature = "plugin-vst3"),
                        target_os = "linux"
                    ))]
                    {
                        let values = msg.values();
                        if values.len() != 6 {
                            continue;
                        }
                        let generation = values[2..]
                            .iter()
                            .enumerate()
                            .fold(0u64, |n, (i, part)| n | (*part as u64) << (16 * i));
                        let Some(crate::osc::translate::NodeDef::Plugin(def, current, _)) =
                            self.translator.node_defs.get(&msg.node_id)
                        else {
                            continue;
                        };
                        if *current != generation
                            || self.translator.mirror.get(msg.node_id).is_none()
                        {
                            continue;
                        }
                        let native = msg.id as u32;
                        let Some(index) = def.info.parameters.iter().position(|p| p.id == native)
                        else {
                            continue;
                        };
                        let kind = values[1] as u32;
                        let mapped = matches!(self.translator.mirror.get(msg.node_id).map(|node| &node.body), Some(crate::osc::graph::MirrorBody::Synth { maps, .. }) if maps.iter().any(|(control, ..)| *control == index as u32));
                        if kind == 4 && !mapped {
                            self.translator.mirror.set_control(
                                msg.node_id,
                                index as u32,
                                values[0],
                            );
                        }
                        let action = match kind {
                            4 => "parameter",
                            8 => "modulation",
                            9 => "begin",
                            10 => "end",
                            _ => continue,
                        };
                        self.notify(
                            "/plugin_edit",
                            vec![
                                OscType::Int(msg.node_id),
                                OscType::Int(native as i32),
                                OscType::String(action.into()),
                                OscType::Float(values[0]),
                            ],
                        );
                    }
                }
                ReplyKind::PluginNoteEnd => {
                    #[cfg(all(
                        any(feature = "plugin-clap", feature = "plugin-vst3"),
                        target_os = "linux"
                    ))]
                    self.translator.retire_plugin_note(msg.node_id, msg.id);
                }
                ReplyKind::Trig => {
                    let value = msg.values().first().copied().unwrap_or(0.0);
                    self.notify_trigger(msg.node_id, msg.id, value);
                }
                ReplyKind::Reply => {
                    // Custom address `cmdName nodeID replyID value...`.
                    let mut args = vec![OscType::Int(msg.node_id), OscType::Int(msg.id)];
                    args.extend(msg.values().iter().map(|v| OscType::Float(*v)));
                    let addr = msg.name().to_string();
                    self.notify(&addr, args);
                }
                ReplyKind::BadValue => {
                    #[cfg(feature = "synth")]
                    warn!(target: crate::logging::OSC_TARGET, "{}", crate::dsp::bad_value_line(&msg));
                }
                ReplyKind::Poll => {
                    info!(target: crate::logging::OSC_TARGET, "{}", crate::dsp::poll_line(&msg));
                    if msg.id >= 0 {
                        let value = msg.values().first().copied().unwrap_or(0.0);
                        self.notify_trigger(msg.node_id, msg.id, value);
                    }
                }
                ReplyKind::Fault => {
                    // Logged here, and told to the clients: the UGen is
                    // playing silence because of something a client set up,
                    // and the server's console is not where that client looks.
                    let sentence = crate::dsp::describe_fault(&msg);
                    warn!(
                        target: crate::logging::OSC_TARGET,
                        "node {}: {sentence}",
                        msg.node_id
                    );
                    self.notify(
                        "/node_fault",
                        vec![
                            OscType::Int(msg.node_id),
                            OscType::String(msg.name().to_string()),
                            OscType::Int(msg.id),
                            OscType::String(sentence),
                        ],
                    );
                }
            }
        }
    }

    /// Sends `/node_trigger nodeID triggerID value` to every `/server_notify` client (the shape
    /// `SendTrig` and a `Poll` with a trigid produce).
    fn notify_trigger(&self, node_id: i32, trig_id: i32, value: f32) {
        let args = vec![
            OscType::Int(node_id),
            OscType::Int(trig_id),
            OscType::Float(value),
        ];
        self.notify("/node_trigger", args);
    }

    /// Retunes the socket read timeout -- the run loop's idle tick -- to the
    /// fastest subscribed stream period, so streams keep their cadence without
    /// traffic. The 2 ms IPC poll (`attach_ipc`) is faster than any allowed
    /// period and wins unconditionally; without streams the tick falls back to
    /// the GC interval.
    pub(in crate::osc::server) fn retune_timeout(&self) {
        if self.ipc.is_some() {
            return;
        }
        // A `/server_notify` client is a subscriber too, and the thing it
        // subscribed to is filled by the audio thread -- which cannot wake this
        // loop. So it shortens the tick exactly as a stream does; see
        // `NOTIFY_INTERVAL`.
        let notify = (!self.clients.is_empty()).then_some(NOTIFY_INTERVAL);
        // A lane is fed from this loop, so while one exists the loop turns at
        // the same cadence (`lanes::LOOKAHEAD_SECS` is well above it).
        let lanes = (!self.lanes.is_empty()).then_some(NOTIFY_INTERVAL);
        let timeout = self
            .streams
            .iter()
            .map(|s| s.pace.period)
            .chain(self.tap_streams.iter().map(|s| s.pace.period))
            .chain(self.buffer_streams.iter().map(|s| s.pace.period))
            .chain(notify)
            .chain(lanes)
            .min()
            .map_or(GC_INTERVAL, |p| p.min(GC_INTERVAL));
        let Some(socket) = &self.socket else {
            // Headless: the host's own step cadence is the tick.
            return;
        };
        if let Err(e) = socket.set_read_timeout(Some(timeout)) {
            warn!("failed to retune the socket timeout: {e}");
        }
    }

    /// Forgets per-client state (bus streams, `/server_notify` registrations) for
    /// TCP/WS connections that closed since the last pass. UDP and ring
    /// clients have no disconnect signal; their state goes on explicit
    /// cancel/`/server_notify 0` or `/server_quit`, as in scsynth.
    fn prune_disconnected(&mut self) {
        let mut gone: Vec<ClientId> = Vec::new();
        if let Some(hub) = &mut self.tcp {
            gone.extend(hub.take_disconnects().into_iter().map(ClientId::Tcp));
        }
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(hub) = &mut self.ws {
            gone.extend(hub.take_disconnects().into_iter().map(ClientId::Ws));
        }
        if gone.is_empty() {
            return;
        }
        self.streams.retain(|s| !gone.contains(&s.client));
        self.drop_tap_streams(|s| gone.contains(&s.client));
        self.buffer_streams.retain(|s| !gone.contains(&s.client));
        self.clients.retain(|(c, _)| !gone.contains(c));
        self.unwatch_profile(|c| gone.contains(c));
        self.retune_timeout();
    }
}
