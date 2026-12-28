//! Native plugin discovery and administration, always outside the
//! network/audio threads.
//!
//! Three workers, so that no kind of request waits behind another: **scan**
//! (a discovery can take minutes), **build** (probing a def, preparing a
//! node's spare instance, restarting a node, loading a state -- each starts a
//! helper and loads a plugin, which can take seconds) and **control** (the
//! editor and a state capture, which a running helper answers at once).
use super::super::*;

#[cfg(all(
    any(feature = "plugin-clap", feature = "plugin-vst3"),
    target_os = "linux"
))]
mod workers {
    use super::*;

    /// Most jobs a worker holds, accepted or finished and not yet drained;
    /// its result channel has the same capacity, so a result never waits.
    const QUEUE: usize = 4;

    pub(in crate::osc::server) struct ScanRequest {
        pub dirs: Vec<std::path::PathBuf>,
        pub cache: Option<std::path::PathBuf>,
        /// Inspect every binary, cached or not.
        pub rescan: bool,
        pub client: ClientId,
    }
    pub(in crate::osc::server) struct ScanReply {
        pub client: ClientId,
        pub result: Result<Vec<clausters_plugin_host::format::ScanEntry>, String>,
    }
    /// What a `/synth_getText` or a `/node_setText` asks a plugin.
    pub(in crate::osc::server) enum TextRequest {
        /// Each control's value in the plugin's words: the control as it was
        /// asked for, its parameter's native id (`None` for a port, which is
        /// a bus number) and its value.
        Read(Vec<(OscType, Option<u32>, f64)>),
        /// The value the plugin reads in `text`, for one parameter.
        Write {
            control: OscType,
            native: u32,
            text: String,
        },
    }
    /// What the plugin answered.
    pub(in crate::osc::server) enum TextAnswer {
        /// `(control, text)` per control read.
        Read(Vec<(OscType, String)>),
        /// The value the text was read as.
        Write { control: OscType, value: f64 },
    }
    pub(in crate::osc::server) enum PluginJob {
        /// A plugin's words for its values, read or written.
        Text {
            id: i32,
            instance: u64,
            admin: Arc<crate::plugin::PluginAdmin>,
            request: TextRequest,
            client: ClientId,
        },
        Scan(ScanRequest),
        Editor {
            id: i32,
            instance: u64,
            admin: Arc<crate::plugin::PluginAdmin>,
            command: clausters_plugin_host::format::EditorCommand,
            address: &'static str,
            client: ClientId,
        },
        Save {
            id: i32,
            instance: u64,
            def: Arc<crate::plugin::PluginDef>,
            admin: Arc<crate::plugin::PluginAdmin>,
            client: ClientId,
        },
        Def {
            name: String,
            reference: crate::plugin::PluginReference,
            sample_rate: f32,
            client: ClientId,
            ticket: u64,
        },
        Load {
            id: i32,
            instance: u64,
            def: Arc<crate::plugin::PluginDef>,
            admin: Arc<crate::plugin::PluginAdmin>,
            bytes: Vec<u8>,
            sample_rate: f32,
            device_frames: u32,
            client: ClientId,
        },
        Restart {
            id: i32,
            instance: u64,
            def: Arc<crate::plugin::PluginDef>,
            sample_rate: f32,
            device_frames: u32,
            client: ClientId,
        },
        /// The restart a plugin asked for, in the process it runs in.
        Renew {
            id: i32,
            def: Arc<crate::plugin::PluginDef>,
            admin: Arc<crate::plugin::PluginAdmin>,
            sample_rate: f32,
            device_frames: u32,
        },
        Spare {
            name: String,
            def: Arc<crate::plugin::PluginDef>,
            sample_rate: f32,
            device_frames: u32,
        },
    }
    impl PluginJob {
        /// What a client asked for, which a `/server_sync` waits for; the rest
        /// is the server's own.
        fn counted(&self) -> bool {
            !matches!(self, Self::Spare { .. } | Self::Renew { .. })
        }
    }
    pub(in crate::osc::server) struct PreparedState {
        pub def: Arc<crate::plugin::PluginDef>,
        pub synth: Box<crate::plugin::PluginSynth>,
    }
    pub(in crate::osc::server) enum PluginResult {
        Text {
            id: i32,
            instance: u64,
            /// Whether it was a read, so its asker's slot is freed whatever
            /// came of it.
            reading: bool,
            result: Result<TextAnswer, String>,
            client: ClientId,
        },
        Scan(ScanReply),
        Editor {
            id: i32,
            instance: u64,
            result: Result<clausters_plugin_host::format::EditorState, String>,
            address: &'static str,
            client: ClientId,
        },
        Save {
            id: i32,
            instance: u64,
            def: Arc<crate::plugin::PluginDef>,
            result: Result<Vec<u8>, String>,
            client: ClientId,
        },
        Def {
            name: String,
            result: Result<Box<crate::plugin::PluginDef>, String>,
            client: ClientId,
            ticket: u64,
        },
        Load {
            id: i32,
            instance: u64,
            prior: Arc<crate::plugin::PluginDef>,
            admin: Arc<crate::plugin::PluginAdmin>,
            result: Result<PreparedState, String>,
            client: ClientId,
        },
        Restart {
            id: i32,
            instance: u64,
            def: Arc<crate::plugin::PluginDef>,
            result: Result<Box<crate::plugin::PluginSynth>, String>,
            client: ClientId,
        },
        Renew {
            id: i32,
            def: Arc<crate::plugin::PluginDef>,
            admin: Arc<crate::plugin::PluginAdmin>,
            /// `None` when something else was replacing the instance.
            result: Result<Option<Box<crate::plugin::PluginSynth>>, String>,
        },
        Spare {
            name: String,
            def: Arc<crate::plugin::PluginDef>,
            /// The rate it was made for.
            sample_rate: f32,
            result: Result<Box<crate::plugin::PluginSynth>, String>,
        },
    }
    impl PluginResult {
        /// As its job ([`PluginJob::counted`]).
        fn counted(&self) -> bool {
            !matches!(self, Self::Spare { .. } | Self::Renew { .. })
        }
    }

    fn run(job: PluginJob, stop: &std::sync::atomic::AtomicBool) -> PluginResult {
        match job {
            PluginJob::Scan(job) => {
                let result = (|| {
                    let helper = clausters_plugin_host::runtime::helper_path()?;
                    let mut cache = job
                        .cache
                        .as_deref()
                        .map(clausters_plugin_host::runtime::ScanCache::read);
                    let outcome = clausters_plugin_host::runtime::scan_cached(
                        &helper,
                        &job.dirs,
                        clausters_plugin_host::runtime::SCAN_TIMEOUT,
                        stop,
                        cache.as_mut(),
                        job.rescan,
                    )?;
                    if let (Some(dir), Some(cache)) = (&job.cache, &cache) {
                        cache.write(dir)?;
                    }
                    Ok(outcome.entries)
                })();
                PluginResult::Scan(ScanReply {
                    client: job.client,
                    result,
                })
            }
            PluginJob::Text {
                id,
                instance,
                admin,
                request,
                client,
            } => PluginResult::Text {
                id,
                instance,
                reading: matches!(request, TextRequest::Read(_)),
                result: match request {
                    TextRequest::Read(controls) => controls
                        .into_iter()
                        .map(|(control, native, value)| {
                            let text = match native {
                                Some(native) => admin.value_text(native, value, None)?.1,
                                None => {
                                    clausters_core::graphs::node_editor::format_value(value, "")
                                }
                            };
                            Ok((control, text))
                        })
                        .collect::<Result<_, String>>()
                        .map(TextAnswer::Read),
                    TextRequest::Write {
                        control,
                        native,
                        text,
                    } => admin
                        .value_text(native, 0.0, Some(text))
                        .map(|(value, _)| TextAnswer::Write { control, value }),
                },
                client,
            },
            PluginJob::Editor {
                id,
                instance,
                admin,
                command,
                address,
                client,
            } => PluginResult::Editor {
                id,
                instance,
                result: admin.editor(command),
                address,
                client,
            },
            PluginJob::Save {
                id,
                instance,
                def,
                admin,
                client,
            } => PluginResult::Save {
                id,
                instance,
                def,
                result: admin.save(),
                client,
            },
            PluginJob::Def {
                name,
                reference,
                sample_rate,
                client,
                ticket,
            } => PluginResult::Def {
                name,
                result: crate::plugin::PluginDef::probe(reference, sample_rate).map(Box::new),
                client,
                ticket,
            },
            PluginJob::Load {
                id,
                instance,
                def,
                admin,
                bytes,
                sample_rate,
                device_frames,
                client,
            } => {
                let result = (|| {
                    admin.wait_boundary()?;
                    let mut reference = def.reference.clone();
                    reference.state = bytes;
                    let refreshed = crate::plugin::PluginDef::probe_state(reference, sample_rate)?;
                    if refreshed.names != def.names {
                        return Err("plugin state changed its control identities".into());
                    }
                    let refreshed = Arc::new(refreshed);
                    let mut synth = crate::plugin::PluginSynth::new(
                        Arc::clone(&refreshed),
                        sample_rate,
                        device_frames,
                    )?;
                    synth.loaded_state();
                    Ok(PreparedState {
                        def: refreshed,
                        synth: Box::new(synth),
                    })
                })();
                PluginResult::Load {
                    id,
                    instance,
                    prior: def,
                    admin,
                    result,
                    client,
                }
            }
            PluginJob::Restart {
                id,
                instance,
                def,
                sample_rate,
                device_frames,
                client,
            } => PluginResult::Restart {
                id,
                instance,
                result: crate::plugin::PluginSynth::new(
                    Arc::clone(&def),
                    sample_rate,
                    device_frames,
                )
                .map(Box::new),
                def,
                client,
            },
            PluginJob::Renew {
                id,
                def,
                admin,
                sample_rate,
                device_frames,
            } => PluginResult::Renew {
                id,
                result: crate::plugin::PluginSynth::renewed(
                    Arc::clone(&def),
                    &admin,
                    sample_rate,
                    def.live_depth(device_frames),
                    false,
                )
                .map(|synth| synth.map(Box::new)),
                def,
                admin,
            },
            PluginJob::Spare {
                name,
                def,
                sample_rate,
                device_frames,
            } => PluginResult::Spare {
                name,
                result: crate::plugin::PluginSynth::new(
                    Arc::clone(&def),
                    sample_rate,
                    device_frames,
                )
                .map(Box::new),
                def,
                sample_rate,
            },
        }
    }

    /// One worker thread with its bounded queue. `submitted`/`drained` count
    /// the jobs a `/server_sync` waits for; each worker completes in order,
    /// so per-worker counts are a sufficient barrier.
    pub(in crate::osc::server) struct PluginWorker {
        sender: std::sync::mpsc::SyncSender<PluginJob>,
        receiver: std::sync::mpsc::Receiver<PluginResult>,
        cancelled: Arc<std::sync::atomic::AtomicBool>,
        thread: Option<std::thread::JoinHandle<()>>,
        in_flight: usize,
        pub submitted: u64,
        pub drained: u64,
    }
    impl PluginWorker {
        fn spawn(name: &str, waker: Option<crate::osc::wake::Waker>) -> Self {
            let (sender, incoming) = std::sync::mpsc::sync_channel::<PluginJob>(QUEUE);
            let (outgoing, receiver) = std::sync::mpsc::sync_channel(QUEUE);
            let cancelled = Arc::new(std::sync::atomic::AtomicBool::new(false));
            let stop = Arc::clone(&cancelled);
            // No audio callback submits a job or owns this worker or channel.
            let thread = std::thread::Builder::new()
                .name(format!("plugin-{name}"))
                .spawn(move || {
                    while !stop.load(Ordering::Acquire) {
                        let job = match incoming.recv_timeout(Duration::from_millis(50)) {
                            Ok(job) => job,
                            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
                            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
                        };
                        if outgoing.try_send(run(job, &stop)).is_err() {
                            break;
                        }
                        if let Some(waker) = &waker {
                            waker.wake();
                        }
                    }
                })
                .expect("spawn plugin worker");
            Self {
                sender,
                receiver,
                cancelled,
                thread: Some(thread),
                in_flight: 0,
                submitted: 0,
                drained: 0,
            }
        }
        /// Queue a job, or refuse it while the worker holds `QUEUE` of them.
        pub fn submit(&mut self, job: PluginJob) -> Result<(), &'static str> {
            if self.in_flight >= QUEUE {
                return Err("plugin worker queue full");
            }
            let counted = job.counted();
            self.sender
                .try_send(job)
                .map_err(|_| "plugin worker unavailable")?;
            self.in_flight += 1;
            if counted {
                self.submitted += 1;
            }
            Ok(())
        }
        pub fn try_recv(&mut self) -> Option<PluginResult> {
            let result = self.receiver.try_recv().ok()?;
            self.in_flight -= 1;
            if result.counted() {
                self.drained += 1;
            }
            Some(result)
        }
    }
    impl Drop for PluginWorker {
        fn drop(&mut self) {
            self.cancelled.store(true, Ordering::Release);
            if let Some(thread) = self.thread.take() {
                let _ = thread.join();
            }
        }
    }

    pub(in crate::osc::server) struct PluginWorkers {
        pub scan: PluginWorker,
        pub build: PluginWorker,
        pub control: PluginWorker,
    }
    impl PluginWorkers {
        pub fn spawn(waker: Option<crate::osc::wake::Waker>) -> Self {
            Self {
                scan: PluginWorker::spawn("scan", waker.clone()),
                build: PluginWorker::spawn("build", waker.clone()),
                control: PluginWorker::spawn("control", waker),
            }
        }
        pub fn all(&mut self) -> [&mut PluginWorker; 3] {
            [&mut self.scan, &mut self.build, &mut self.control]
        }
    }
}
#[cfg(all(
    any(feature = "plugin-clap", feature = "plugin-vst3"),
    target_os = "linux"
))]
pub(in crate::osc::server) use workers::PluginWorkers;
#[cfg(all(
    any(feature = "plugin-clap", feature = "plugin-vst3"),
    target_os = "linux"
))]
use workers::{PluginJob, PluginResult, PreparedState, ScanRequest, TextAnswer, TextRequest};

impl OscServer {
    /// What a `/server_sync` issued now waits for, per plugin worker.
    pub(in crate::osc::server) fn plugin_targets(&self) -> [u64; 3] {
        #[cfg(all(
            any(feature = "plugin-clap", feature = "plugin-vst3"),
            target_os = "linux"
        ))]
        {
            let w = &self.plugin_workers;
            [w.scan.submitted, w.build.submitted, w.control.submitted]
        }
        #[cfg(not(all(
            any(feature = "plugin-clap", feature = "plugin-vst3"),
            target_os = "linux"
        )))]
        {
            [0; 3]
        }
    }
    /// Whether every plugin job a sync waits for has finished.
    pub(in crate::osc::server) fn plugin_reached(&self, targets: &[u64; 3]) -> bool {
        #[cfg(all(
            any(feature = "plugin-clap", feature = "plugin-vst3"),
            target_os = "linux"
        ))]
        {
            let w = &self.plugin_workers;
            w.scan.drained >= targets[0]
                && w.build.drained >= targets[1]
                && w.control.drained >= targets[2]
        }
        #[cfg(not(all(
            any(feature = "plugin-clap", feature = "plugin-vst3"),
            target_os = "linux"
        )))]
        {
            let _ = targets;
            true
        }
    }
    pub(in crate::osc::server) fn handle_plugin_scan(
        &mut self,
        args: Args,
        from: ClientId,
    ) -> Answer {
        let mut dirs = Vec::new();
        let mut rescan = false;
        for (i, argument) in args.rest().iter().enumerate() {
            if let (0, OscType::Int(flag)) = (i, argument) {
                rescan = *flag != 0;
                continue;
            }
            let OscType::String(path) = argument else {
                return Err("plugin scan directories must be strings".into());
            };
            dirs.push(std::path::PathBuf::from(path));
        }
        if dirs.len() > 32 {
            return Err("plugin scan directory capacity exceeded".into());
        }
        #[cfg(all(
            any(feature = "plugin-clap", feature = "plugin-vst3"),
            target_os = "linux"
        ))]
        {
            if dirs.is_empty() {
                dirs = clausters_plugin_host::runtime::default_dirs();
            }
            // what the machine's plugins are is the user's and no project's
            let cache = self
                .store
                .as_ref()
                .and_then(|s| s.folders().last().cloned());
            self.plugin_workers
                .scan
                .submit(PluginJob::Scan(ScanRequest {
                    dirs,
                    cache,
                    rescan,
                    client: from,
                }))?;
            Ok(())
        }
        #[cfg(target_arch = "wasm32")]
        {
            let _ = (from, rescan);
            Err("native plugins unavailable in the in-page engine".into())
        }
        #[cfg(all(
            not(target_arch = "wasm32"),
            not(all(
                any(feature = "plugin-clap", feature = "plugin-vst3"),
                target_os = "linux"
            ))
        ))]
        {
            let _ = (from, rescan);
            Err("server built without native plugin support".into())
        }
    }
    pub(in crate::osc::server) fn handle_def_send_plugin(
        &mut self,
        args: &[OscType],
        from: ClientId,
    ) -> Answer {
        #[cfg(all(
            any(feature = "plugin-clap", feature = "plugin-vst3"),
            target_os = "linux"
        ))]
        {
            let Some(OscType::String(name)) = args.first() else {
                return Err("expected plugin name and reference JSON".into());
            };
            let reference = serde_json::from_slice(crate::osc::args::json_payload(&args[1..])?)
                .map_err(|e| format!("invalid plugin reference: {e}"))?;
            let ticket = self.plugin_tickets + 1;
            self.plugin_workers.build.submit(PluginJob::Def {
                name: name.clone(),
                reference,
                sample_rate: self.handle.sample_rate,
                client: from,
                ticket,
            })?;
            self.plugin_tickets = ticket;
            self.claim_def_name(name, DefKind::Plugin);
            self.plugin_claims.insert(name.clone(), ticket);
            Ok(())
        }
        #[cfg(not(all(
            any(feature = "plugin-clap", feature = "plugin-vst3"),
            target_os = "linux"
        )))]
        {
            let _ = (args, from);
            Err("server built without native plugin support".into())
        }
    }
    /// **Reads a plugin node's controls as its text**, on the control
    /// worker; `false` when node `id` is not a plugin. A read for the same
    /// node and asker already on its way answers for this one too: the asker
    /// polls, so a second is redundant, and the worker's queue is short.
    #[cfg(all(
        any(feature = "plugin-clap", feature = "plugin-vst3"),
        target_os = "linux"
    ))]
    pub(in crate::osc::server) fn plugin_text_read(
        &mut self,
        id: i32,
        asked: &[(OscType, u32, f64)],
        client: ClientId,
    ) -> Result<bool, String> {
        let Some(crate::osc::translate::NodeDef::Plugin(def, _, admin)) =
            self.translator.node_defs.get(&id)
        else {
            return Ok(false);
        };
        if !self.text_reads.insert((client, id)) {
            return Ok(true);
        }
        let controls = asked
            .iter()
            .map(|(control, index, value)| {
                let native = def.info.parameters.get(*index as usize).map(|p| p.id);
                (control.clone(), native, *value)
            })
            .collect();
        let job = PluginJob::Text {
            id,
            instance: admin.instance(),
            admin: Arc::clone(admin),
            request: TextRequest::Read(controls),
            client,
        };
        if let Err(e) = self.plugin_workers.control.submit(job) {
            self.text_reads.remove(&(client, id));
            return Err(e.into());
        }
        Ok(true)
    }

    /// **Sets a plugin parameter from its text**, read by the plugin on the
    /// control worker; `false` when node `id` is not a plugin or the control
    /// is a port, whose text is a bus number like any other.
    #[cfg(all(
        any(feature = "plugin-clap", feature = "plugin-vst3"),
        target_os = "linux"
    ))]
    pub(in crate::osc::server) fn plugin_text_write(
        &mut self,
        id: i32,
        control: &OscType,
        index: u32,
        text: &str,
        client: ClientId,
    ) -> Result<bool, String> {
        let Some(crate::osc::translate::NodeDef::Plugin(def, _, admin)) =
            self.translator.node_defs.get(&id)
        else {
            return Ok(false);
        };
        let Some(p) = def.info.parameters.get(index as usize) else {
            return Ok(false);
        };
        self.plugin_workers.control.submit(PluginJob::Text {
            id,
            instance: admin.instance(),
            admin: Arc::clone(admin),
            request: TextRequest::Write {
                control: control.clone(),
                native: p.id,
                text: text.to_owned(),
            },
            client,
        })?;
        Ok(true)
    }

    pub(in crate::osc::server) fn handle_plugin_editor(
        &mut self,
        mut args: Args,
        from: ClientId,
        address: &'static str,
    ) -> Answer {
        let id = args.int()?;
        let size = if address == "/plugin_resizeEditor" {
            let width = args.int()?;
            let height = args.int()?;
            if !(1..=16384).contains(&width) || !(1..=16384).contains(&height) {
                return Err("invalid plugin editor size".into());
            }
            Some((width as u32, height as u32))
        } else {
            None
        };
        if !args.is_empty() {
            return Err("unexpected plugin editor arguments".into());
        }
        #[cfg(all(
            any(feature = "plugin-clap", feature = "plugin-vst3"),
            target_os = "linux"
        ))]
        {
            use clausters_plugin_host::format::EditorCommand;
            if self.translator.mirror.get(id).is_none() {
                return Err("not a plugin node".into());
            }
            let Some(crate::osc::translate::NodeDef::Plugin(def, _, admin)) =
                self.translator.node_defs.get(&id)
            else {
                return Err("not a plugin node".into());
            };
            if !def.info.editor {
                return Err("plugin has no native editor".into());
            }
            if admin.pending() {
                return Err("plugin state operation already pending".into());
            }
            let command = match address {
                "/plugin_openEditor" => EditorCommand::Open,
                "/plugin_closeEditor" => EditorCommand::Close,
                "/plugin_resizeEditor" => {
                    let (width, height) = size.unwrap();
                    EditorCommand::Resize { width, height }
                }
                _ => EditorCommand::Query,
            };
            let job = PluginJob::Editor {
                id,
                instance: admin.instance(),
                admin: Arc::clone(admin),
                command,
                address,
                client: from,
            };
            self.plugin_workers.control.submit(job)?;
            Ok(())
        }
        #[cfg(not(all(
            any(feature = "plugin-clap", feature = "plugin-vst3"),
            target_os = "linux"
        )))]
        {
            let _ = (id, size, from);
            Err("server built without native plugin support".into())
        }
    }
    pub(in crate::osc::server) fn handle_plugin_restart(
        &mut self,
        mut args: Args,
        from: ClientId,
    ) -> Answer {
        let id = args.int()?;
        if !args.is_empty() {
            return Err("expected one plugin node id".into());
        }
        #[cfg(all(
            any(feature = "plugin-clap", feature = "plugin-vst3"),
            target_os = "linux"
        ))]
        {
            let Some(crate::osc::translate::NodeDef::Plugin(def, _, admin)) =
                self.translator.node_defs.get(&id)
            else {
                return Err("not a plugin node".into());
            };
            if admin.pending() {
                return Err("plugin state operation already pending".into());
            }
            let job = PluginJob::Restart {
                id,
                instance: admin.instance(),
                def: Arc::clone(def),
                sample_rate: self.handle.sample_rate,
                device_frames: self.translator.device_frames(),
                client: from,
            };
            self.plugin_workers.build.submit(job)?;
            Ok(())
        }
        #[cfg(not(all(
            any(feature = "plugin-clap", feature = "plugin-vst3"),
            target_os = "linux"
        )))]
        {
            let _ = (id, from);
            Err("server built without native plugin support".into())
        }
    }
    pub(in crate::osc::server) fn handle_plugin_state(
        &mut self,
        mut args: Args,
        from: ClientId,
        loading: bool,
    ) -> Answer {
        let id = args.int()?;
        let bytes = if loading {
            let Some(OscType::Blob(bytes)) = args.rest().first() else {
                return Err("expected plugin state blob".into());
            };
            if bytes.len() > 1024 * 1024 {
                return Err("plugin state capacity exceeded".into());
            }
            if args.rest().len() != 1 {
                return Err("expected one plugin state blob".into());
            }
            Some(bytes.clone())
        } else {
            if !args.is_empty() {
                return Err("expected one plugin node id".into());
            }
            None
        };
        #[cfg(all(
            any(feature = "plugin-clap", feature = "plugin-vst3"),
            target_os = "linux"
        ))]
        {
            let Some(crate::osc::translate::NodeDef::Plugin(def, _, admin)) =
                self.translator.node_defs.get(&id)
            else {
                return Err("not a plugin node".into());
            };
            if !def.info.state {
                return Err("plugin has no state extension".into());
            }
            let (def, admin) = (Arc::clone(def), Arc::clone(admin));
            let instance = admin.instance();
            let Some(bytes) = bytes else {
                // A capture keeps the node playing: the control worker asks
                // the running helper, and nothing is swapped.
                if admin.pending() {
                    return Err("plugin state operation already pending".into());
                }
                self.plugin_workers.control.submit(PluginJob::Save {
                    id,
                    instance,
                    def,
                    admin,
                    client: from,
                })?;
                return Ok(());
            };
            // One being restarted because it asked stops on its own, and what
            // is loaded takes the place of either.
            if !admin.renewing() {
                admin.reserve()?;
            }
            let job = PluginJob::Load {
                id,
                instance,
                def,
                admin: Arc::clone(&admin),
                bytes,
                sample_rate: self.handle.sample_rate,
                device_frames: self.translator.device_frames(),
                client: from,
            };
            if let Err(error) = self.plugin_workers.build.submit(job) {
                admin.abort();
                return Err(error.into());
            }
            self.translator.loading.insert(id, Default::default());
            Ok(())
        }
        #[cfg(not(all(
            any(feature = "plugin-clap", feature = "plugin-vst3"),
            target_os = "linux"
        )))]
        {
            let _ = (id, from, bytes);
            Err("server built without native plugin support".into())
        }
    }
    /// **Plugin node `id` asked to be restarted**: the control worker restarts
    /// it in its own process, and [`Self::collect_plugin_results`] moves the
    /// node to it, with the latencies counted again. It goes on as it was until
    /// then.
    #[cfg(all(
        any(feature = "plugin-clap", feature = "plugin-vst3"),
        target_os = "linux"
    ))]
    pub(in crate::osc::server) fn renew_plugin(&mut self, id: i32) {
        let Some(crate::osc::translate::NodeDef::Plugin(def, _, admin)) =
            self.translator.node_defs.get(&id)
        else {
            return;
        };
        let refused = if admin.renews() {
            let job = PluginJob::Renew {
                id,
                def: Arc::clone(def),
                admin: Arc::clone(admin),
                sample_rate: self.handle.sample_rate,
                device_frames: self.translator.device_frames(),
            };
            self.plugin_workers.control.submit(job).err()
        } else {
            Some("it asks at every start, with the same latency")
        };
        if let Some(why) = refused {
            tracing::warn!(
                target: crate::logging::OSC_TARGET,
                "plugin node {id} is not restarted as it asked: {why}"
            );
        }
    }
    /// Whether node `id` is still played by the plugin process a job was
    /// submitted for.
    #[cfg(all(
        any(feature = "plugin-clap", feature = "plugin-vst3"),
        target_os = "linux"
    ))]
    fn plugin_current(
        &self,
        id: i32,
        instance: u64,
        def: Option<&Arc<crate::plugin::PluginDef>>,
    ) -> bool {
        matches!(
            self.translator.node_defs.get(&id),
            Some(crate::osc::translate::NodeDef::Plugin(current, _, admin))
                if admin.instance() == instance && def.is_none_or(|def| Arc::ptr_eq(current, def))
        )
    }
    /// Swap a prepared instance into node `id` at a block boundary.
    #[cfg(all(
        any(feature = "plugin-clap", feature = "plugin-vst3"),
        target_os = "linux"
    ))]
    fn install_plugin_generation(
        &mut self,
        id: i32,
        def: Arc<crate::plugin::PluginDef>,
        synth: Box<crate::plugin::PluginSynth>,
    ) -> Result<(), &'static str> {
        let (cmd, moved) = self.translator.move_plugin(id, synth)?;
        self.send_all([cmd]).map_err(|_| "command FIFO full")?;
        self.translator.plugin_moved(moved, def);
        Ok(())
    }
    /// Ask the build worker for a spare of every def a `/synth_new` drew
    /// from (and of `also`), and release the spares of defs that are gone.
    #[cfg(all(
        any(feature = "plugin-clap", feature = "plugin-vst3"),
        target_os = "linux"
    ))]
    fn refill_plugin_spares(&mut self, also: Option<String>) {
        drop(self.translator.stale_spares());
        for name in self
            .translator
            .take_spare_requests()
            .into_iter()
            .chain(also)
        {
            if self.translator.has_spare(&name) || self.plugin_spares_building.contains(&name) {
                continue;
            }
            let Some(def) = self.translator.plugin_defs.get(&name) else {
                continue;
            };
            let job = PluginJob::Spare {
                name: name.clone(),
                def: Arc::clone(def),
                sample_rate: self.handle.sample_rate,
                device_frames: self.translator.device_frames(),
            };
            // A full queue skips the spare: the next /synth_new builds its
            // instance itself and asks again.
            if self.plugin_workers.build.submit(job).is_ok() {
                self.plugin_spares_building.insert(name);
            }
        }
    }
    #[cfg(all(
        any(feature = "plugin-clap", feature = "plugin-vst3"),
        target_os = "linux"
    ))]
    pub(in crate::osc::server) fn collect_plugin_results(&mut self) {
        let mut results = Vec::new();
        for worker in self.plugin_workers.all() {
            while let Some(result) = worker.try_recv() {
                results.push(result);
            }
        }
        let mut installed = None;
        for result in results {
            match result {
                PluginResult::Text {
                    id,
                    instance,
                    reading,
                    result,
                    client,
                } => {
                    if reading {
                        self.text_reads.remove(&(client, id));
                    }
                    // A node freed or replaced meanwhile is not answered for.
                    if !self.plugin_current(id, instance, None) {
                        continue;
                    }
                    match result {
                        Ok(TextAnswer::Read(texts)) => {
                            let mut args = vec![OscType::Int(id)];
                            for (control, text) in texts {
                                args.push(control);
                                args.push(OscType::String(text));
                            }
                            self.reply(client, "/node_setText", args);
                        }
                        Ok(TextAnswer::Write { control, value }) => {
                            let msg = OscMessage {
                                addr: "/node_set".into(),
                                args: vec![OscType::Int(id), control, OscType::Float(value as f32)],
                            };
                            if let Err(e) = self.handle_via_translate("/node_set", &msg, client) {
                                self.fail(client, "/node_setText", e);
                            }
                        }
                        Err(e) => {
                            let command = if reading {
                                "/synth_getText"
                            } else {
                                "/node_setText"
                            };
                            self.fail(client, command, e);
                        }
                    }
                }
                PluginResult::Editor {
                    id,
                    instance,
                    result,
                    address,
                    client,
                } => {
                    if self.translator.mirror.get(id).is_none()
                        || !self.plugin_current(id, instance, None)
                    {
                        self.fail(client, address, "plugin node no longer exists");
                        continue;
                    }
                    match result {
                        Ok(state) => self.done_with(
                            client,
                            address,
                            vec![
                                OscType::Int(id),
                                OscType::String(
                                    serde_json::to_string(&state).expect("editor state JSON"),
                                ),
                            ],
                        ),
                        Err(error) => self.fail(client, address, error),
                    }
                }
                PluginResult::Save {
                    id,
                    instance,
                    def,
                    result,
                    client,
                } => {
                    const COMMAND: &str = "/plugin_saveState";
                    let bytes = match result {
                        Ok(bytes) if self.plugin_current(id, instance, Some(&def)) => bytes,
                        Ok(_) => {
                            self.fail(client, COMMAND, "plugin node no longer exists");
                            continue;
                        }
                        Err(error) => {
                            self.fail(client, COMMAND, error);
                            continue;
                        }
                    };
                    // The image is the node's recovery point: a restart
                    // restores it. The recipe on disk does not change.
                    if let Some(crate::osc::translate::NodeDef::Plugin(current, ..)) =
                        self.translator.node_defs.get_mut(&id)
                    {
                        *current = Arc::new(current.with_state(bytes.clone()));
                    }
                    let chunks = bytes.len().div_ceil(6144).max(1);
                    for chunk in 0..chunks {
                        let start = chunk * 6144;
                        self.reply(
                            client,
                            "/plugin_saveState.reply",
                            vec![
                                OscType::Int(id),
                                OscType::Int(chunk as i32),
                                OscType::Int(chunks as i32),
                                OscType::Blob(bytes[start..bytes.len().min(start + 6144)].to_vec()),
                            ],
                        );
                    }
                    self.done_with(client, COMMAND, vec![OscType::Int(id)]);
                }
                PluginResult::Scan(result) => match result.result {
                    Err(error) => self.fail(result.client, "/plugin_scan", error),
                    Ok(entries) => {
                        let count = entries.len() as i32;
                        self.reply(
                            result.client,
                            "/plugin_scan.reply",
                            vec![
                                OscType::Int(-1),
                                OscType::Int(count),
                                OscType::Int(0),
                                OscType::Int(0),
                                OscType::Blob(Vec::new()),
                            ],
                        );
                        for (index, entry) in entries.into_iter().enumerate() {
                            let bytes =
                                serde_json::to_vec(&entry).expect("validated plugin metadata JSON");
                            let chunks = bytes.len().div_ceil(6144);
                            for (chunk, bytes) in bytes.chunks(6144).enumerate() {
                                self.reply(
                                    result.client,
                                    "/plugin_scan.reply",
                                    vec![
                                        OscType::Int(index as i32),
                                        OscType::Int(count),
                                        OscType::Int(chunk as i32),
                                        OscType::Int(chunks as i32),
                                        OscType::Blob(bytes.to_vec()),
                                    ],
                                );
                            }
                        }
                        self.done(result.client, "/plugin_scan");
                    }
                },
                PluginResult::Def {
                    name,
                    result,
                    client,
                    ticket,
                } => {
                    if self.plugin_claims.get(&name) != Some(&ticket) {
                        self.fail(client, "/def_send", "plugin def request superseded");
                        continue;
                    }
                    match result {
                        Ok(def) => {
                            if let Some(store) = &self.store
                                && !defstore::is_ephemeral(&name)
                                && let Err(error) = store.save_plugindef(
                                    &name,
                                    &serde_json::to_vec(&def.reference)
                                        .expect("plugin reference JSON"),
                                    Some(
                                        &serde_json::to_vec(&def.surface())
                                            .expect("plugin surface JSON"),
                                    ),
                                )
                            {
                                self.fail(client, "/def_send", error.to_string());
                                continue;
                            }
                            self.translator
                                .plugin_defs
                                .insert(name.clone(), Arc::from(def));
                            self.done_with(
                                client,
                                "/def_send",
                                vec![
                                    OscType::String("plugin".into()),
                                    OscType::String(name.clone()),
                                ],
                            );
                            // A def just sent is about to be played: start its
                            // first instance now rather than on /synth_new.
                            installed = Some(name);
                        }
                        Err(error) => self.fail(client, "/def_send", error),
                    }
                }
                PluginResult::Load {
                    id,
                    instance,
                    prior,
                    admin,
                    result,
                    client,
                } => {
                    const COMMAND: &str = "/plugin_loadState";
                    let set = self.translator.loading.remove(&id).unwrap_or_default();
                    let result = result.and_then(|value| {
                        if self.plugin_current(id, instance, Some(&prior)) {
                            Ok(value)
                        } else {
                            Err("plugin node no longer exists".into())
                        }
                    });
                    match result {
                        Ok(PreparedState { def, synth }) => {
                            let values: Vec<f32> = def
                                .defaults
                                .iter()
                                .take(def.info.parameters.len())
                                .copied()
                                .collect();
                            if let Err(error) = self.install_plugin_generation(id, def, synth) {
                                admin.abort();
                                self.fail(client, COMMAND, error);
                                continue;
                            }
                            // A load takes the loaded parameter values, except
                            // where a control is mapped or was set after the
                            // load was asked for: that one came later.
                            let parameters = values.len() as u32;
                            let later = (set.iter())
                                .filter(|(index, _)| **index < parameters)
                                .map(|(&index, &value)| Cmd::SetControl { id, index, value });
                            if self.send_all(later).is_err() {
                                self.fail(client, COMMAND, "command FIFO full");
                                continue;
                            }
                            for (index, value) in values.into_iter().enumerate() {
                                if set.contains_key(&(index as u32)) {
                                    continue;
                                }
                                let mapped = matches!(self.translator.mirror.get(id).map(|node| &node.body), Some(crate::osc::graph::MirrorBody::Synth { maps, .. }) if maps.iter().any(|(control, ..)| *control == index as u32));
                                if !mapped {
                                    self.translator.mirror.set_control(id, index as u32, value);
                                }
                            }
                            self.done_with(client, COMMAND, vec![OscType::Int(id)]);
                        }
                        Err(error) => {
                            admin.abort();
                            self.fail(client, COMMAND, error);
                        }
                    }
                }
                PluginResult::Restart {
                    id,
                    instance,
                    def,
                    result,
                    client,
                } => {
                    const COMMAND: &str = "/plugin_restart";
                    if !self.plugin_current(id, instance, Some(&def)) {
                        self.fail(client, COMMAND, "plugin node no longer exists");
                        continue;
                    }
                    match result.and_then(|synth| {
                        self.install_plugin_generation(id, def, synth)
                            .map_err(String::from)
                    }) {
                        Ok(()) => self.done_with(client, COMMAND, vec![OscType::Int(id)]),
                        Err(error) => self.fail(client, COMMAND, error),
                    }
                }
                PluginResult::Renew {
                    id,
                    def,
                    admin,
                    result,
                } => {
                    if !self.plugin_current(id, admin.instance(), None) {
                        continue;
                    }
                    let moved = match result {
                        Ok(None) => continue,
                        Ok(Some(synth)) => {
                            // The image a save left meanwhile is the def's.
                            let def = match self.translator.node_defs.get(&id) {
                                Some(crate::osc::translate::NodeDef::Plugin(now, ..)) => {
                                    Arc::clone(now)
                                }
                                _ => def,
                            };
                            self.install_plugin_generation(id, def, synth)
                                .map_err(String::from)
                        }
                        Err(error) => Err(error),
                    };
                    if let Err(error) = moved {
                        // The node says it as the fault it is.
                        admin.abort();
                        tracing::warn!(
                            target: crate::logging::OSC_TARGET,
                            "plugin node {id} could not be restarted as it asked: {error}"
                        );
                    }
                }
                PluginResult::Spare {
                    name,
                    def,
                    sample_rate,
                    result,
                } => {
                    self.plugin_spares_building.remove(&name);
                    match result {
                        // made for the engine before this one
                        Ok(_) if sample_rate != self.handle.sample_rate => {}
                        Ok(synth) => drop(self.translator.offer_spare(name, def, synth)),
                        Err(error) => tracing::warn!(
                            target: crate::logging::OSC_TARGET,
                            "plugin def {name}: spare instance failed: {error}"
                        ),
                    }
                }
            }
        }
        self.refill_plugin_spares(installed);
        self.resolve_syncs();
    }
}
