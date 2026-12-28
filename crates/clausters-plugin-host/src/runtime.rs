//! Linux helper supervision, isolated discovery and administrative instance control.
//!
//! These operations are non-RT. An instance's borrowed producer alone is RT-safe;
//! its owning instance must be retired and dropped outside the audio callback.

use crate::format::*;
use crate::mapping::Mapping;
use crate::protocol::{self, Handshake, Request, Response};
use clausters_core::wire::plugin_shm::{Config, Failure, Producer};
#[cfg(any(feature = "clap", feature = "vst3"))]
use clausters_core::wire::plugin_shm::{Event, EventKind, EventList, FRAMES, Job, SPAN_CLEARS};
use std::collections::HashSet;
use std::io::ErrorKind;
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak, mpsc};
use std::time::Duration;

/// A scan/load/admin request may take this long before its helper is killed.
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(2);
/// Loading or restoring a plugin may take this long: an instrument reading its
/// samples or wavetables takes seconds, which an administrative request does not.
pub const LOAD_TIMEOUT: Duration = Duration::from_secs(30);
/// How long discovery waits for a binary's answer, which loads it: a large one
/// read from a cold disk on a busy machine takes seconds.
pub const SCAN_TIMEOUT: Duration = Duration::from_secs(10);
/// What is said of a helper that is alive and does not answer.
const NO_ANSWER: &str = "plugin helper timeout/protocol error";
/// A processing thread with no job for this long polls at `IDLE_POLL`.
#[cfg(any(feature = "clap", feature = "vst3"))]
const IDLE_AFTER: Duration = Duration::from_millis(200);
#[cfg(any(feature = "clap", feature = "vst3"))]
const IDLE_POLL: Duration = Duration::from_millis(1);
/// How long what a hand does in the plugin's editor is held back after a
/// restart is asked for, so it reaches the instance that comes and is not left
/// in the segment that goes.
#[cfg(any(feature = "clap", feature = "vst3"))]
const HELD_FOR_RESTART: Duration = Duration::from_millis(500);
/// Most candidate binaries inspected in one scan.
pub const MAX_CANDIDATES: usize = 128;

/// Find the matching executable, allowing an explicit development override.
pub fn helper_path() -> Result<PathBuf, String> {
    if let Some(path) = std::env::var_os("CLAUSTERS_PLUGIN_HOST") {
        return Ok(path.into());
    }
    let executable = std::env::current_exe().map_err(|e| e.to_string())?;
    let adjacent = executable
        .parent()
        .ok_or("executable has no directory")?
        .join("clausters-plugin-host");
    if adjacent.is_file() {
        return Ok(adjacent);
    }
    // An embedded server runs inside another executable. Resolve beside the
    // loaded library, including the Python wheel's _libs/ and _bin/ pair.
    // SAFETY: dladdr inspects this live function address and returns borrowed paths.
    unsafe {
        let mut info: libc::Dl_info = std::mem::zeroed();
        if libc::dladdr(helper_path as *const () as *const libc::c_void, &mut info) != 0
            && !info.dli_fname.is_null()
        {
            let library = PathBuf::from(
                std::ffi::CStr::from_ptr(info.dli_fname)
                    .to_string_lossy()
                    .into_owned(),
            );
            if let Some(directory) = library.parent() {
                for candidate in [
                    directory.join("clausters-plugin-host"),
                    directory.join("../_bin/clausters-plugin-host"),
                    directory.join("../bin/clausters-plugin-host"),
                ] {
                    if candidate.is_file() {
                        return Ok(candidate);
                    }
                }
            }
        }
    }
    // A development build may run from anywhere in its own workspace; a
    // release build never reaches for a path baked in at compile time.
    #[cfg(debug_assertions)]
    {
        let workspace =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/debug/clausters-plugin-host");
        if workspace.is_file() {
            return Ok(workspace);
        }
    }
    Err("plugin helper not found; set CLAUSTERS_PLUGIN_HOST".into())
}
struct Helper {
    child: Child,
    socket: UnixStream,
    timeout: Duration,
}
impl Helper {
    fn spawn(executable: &Path, timeout: Duration) -> Result<Self, String> {
        let (parent, child_socket) = UnixStream::pair().map_err(|e| e.to_string())?;
        parent
            .set_read_timeout(Some(timeout))
            .map_err(|e| e.to_string())?;
        parent
            .set_write_timeout(Some(timeout))
            .map_err(|e| e.to_string())?;
        let fd = child_socket.as_raw_fd();
        let mut command = Command::new(executable);
        command
            .arg("--control-fd")
            .arg(fd.to_string())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        // SAFETY: pre_exec only calls async-signal-safe fcntl/dup2 and does not
        // allocate. All other inherited descriptors keep CLOEXEC. The protocol
        // has its own socket, so the helper's stdout joins its stderr pipe and
        // what a plugin prints is logged rather than lost or mixed into the
        // server's own output.
        unsafe {
            command.pre_exec(move || {
                if libc::fcntl(fd, libc::F_SETFD, 0) == -1 || libc::dup2(2, 1) == -1 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
        let mut child = command.spawn().map_err(|e| format!("plugin helper: {e}"))?;
        drop(child_socket);
        if let Some(output) = child.stderr.take() {
            log_output(child.id(), output);
        }
        let mut helper = Self {
            child,
            socket: parent,
            timeout,
        };
        let handshake: Handshake = helper
            .read()
            .map_err(|e| format!("incompatible plugin helper handshake: {e}"))?;
        if handshake != Handshake::current() {
            return Err("incompatible plugin helper handshake".into());
        }
        Ok(helper)
    }
    fn read<T: serde::de::DeserializeOwned>(&mut self) -> Result<T, String> {
        protocol::receive(&mut self.socket).map_err(|error| {
            if self.closed() || self.child.try_wait().ok().flatten().is_some() {
                format!("plugin helper crashed/exited: {error}")
            } else {
                format!("{NO_ANSWER}: {error}")
            }
        })
    }
    /// Whether it closed its end, which it does by ending alone: known before
    /// the system has the process to wait for.
    fn closed(&mut self) -> bool {
        use std::io::Read;
        self.socket.set_nonblocking(true).is_ok() && matches!(self.socket.read(&mut [0]), Ok(0))
    }
    fn request(&mut self, request: Request) -> Result<Response, String> {
        self.request_within(request, self.timeout)
    }
    /// A request that may take longer than administration: loading a plugin.
    fn request_within(&mut self, request: Request, timeout: Duration) -> Result<Response, String> {
        self.socket
            .set_read_timeout(Some(timeout))
            .map_err(|e| e.to_string())?;
        protocol::send(&mut self.socket, &request)?;
        let result = self.read()?;
        if let Response::Error(error) = result {
            return Err(error);
        }
        Ok(result)
    }
}
impl Drop for Helper {
    fn drop(&mut self) {
        // Never join a hung plugin. kill/wait and descriptor cleanup are non-RT.
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Log what a helper prints, line by line, until it exits. Its own messages
/// (prefixed `clausters-plugin-host:` or `plugin helper:`) are warnings; what
/// the plugin prints is a third party's console chatter, logged at `debug`
/// so it is there when asked for and quiet otherwise.
fn log_output(pid: u32, output: std::process::ChildStderr) {
    let _ = std::thread::Builder::new()
        .name("plugin-output".into())
        .spawn(move || {
            use std::io::BufRead;
            for line in std::io::BufReader::new(output).lines() {
                let Ok(line) = line else { break };
                if line.starts_with("clausters-plugin-host:") || line.starts_with("plugin helper:")
                {
                    tracing::warn!(target: "plugin", "helper {pid}: {line}");
                } else {
                    tracing::debug!(target: "plugin", "helper {pid}: {line}");
                }
            }
        });
}

/// Probe one stable identity without enumerating unrelated plugins in its binary.
pub fn probe(
    executable: &Path,
    path: &Path,
    id: &str,
    timeout: Duration,
) -> Result<PluginInfo, String> {
    let path = path.canonicalize().map_err(|e| e.to_string())?;
    let mut helper = Helper::spawn(executable, timeout)?;
    let Response::Metadata(info) = helper.request_within(
        Request::Probe {
            path: path.to_string_lossy().into_owned(),
            id: id.into(),
        },
        LOAD_TIMEOUT.max(timeout),
    )?
    else {
        return Err("invalid plugin probe response".into());
    };
    info.validate()?;
    if info.id != id || info.path != path.to_string_lossy() {
        return Err("plugin probe identity mismatch".into());
    }
    Ok(*info)
}

/// The process of a loaded instance, which every segment it is activated over
/// shares: it ends with the last of them.
struct Process(Mutex<Helper>);
impl Process {
    fn with<T>(&self, f: impl FnOnce(&mut Helper) -> Result<T, String>) -> Result<T, String> {
        let mut helper = self.0.lock().map_err(|_| "plugin helper poisoned")?;
        f(&mut helper)
    }
}
impl Drop for Process {
    fn drop(&mut self) {
        let Ok(helper) = self.0.get_mut() else {
            return;
        };
        let _ = helper
            .socket
            .set_read_timeout(Some(Duration::from_millis(300)));
        let _ = protocol::send(&mut helper.socket, &Request::Shutdown);
        let _: Result<Response, _> = helper.read();
        // The helper itself is killed and reaped as it drops, even when the
        // plugin never returns.
    }
}

/// Parent-side per-instance owner. Retire/drop it only off the audio thread.
pub struct Instance {
    // Dropped before the mapping: the process is gone by the time it is unmapped.
    helper: Arc<Process>,
    mapping: Mapping,
    metadata: PluginInfo,
    producer_claimed: bool,
}
impl Instance {
    /// Load and activate a single identity with exactly these negotiated capacities.
    pub fn load(
        executable: &Path,
        path: &Path,
        id: &str,
        config: Config,
        timeout: Duration,
    ) -> Result<Self, String> {
        Self::load_with_state(executable, path, id, config, timeout, None)
    }
    /// Load initial state before activation so ports, parameters and latency
    /// are negotiated from the restored instance, not stale processor metadata.
    pub fn load_with_state(
        executable: &Path,
        path: &Path,
        id: &str,
        config: Config,
        timeout: Duration,
        state: Option<&[u8]>,
    ) -> Result<Self, String> {
        if state.is_some_and(|bytes| bytes.len() > MAX_STATE_BYTES) {
            return Err("plugin state capacity exceeded".into());
        }
        let mapping = Mapping::create(config)?;
        let mut helper = Helper::spawn(executable, timeout)?;
        let path = path.canonicalize().map_err(|e| e.to_string())?;
        let response = helper.request_within(
            Request::Load {
                path: path.to_string_lossy().into_owned(),
                id: id.into(),
                segment: mapping.path().to_string_lossy().into_owned(),
                generation: config.generation,
                state: state.map(<[u8]>::to_vec),
            },
            LOAD_TIMEOUT.max(timeout),
        )?;
        let Response::Metadata(metadata) = response else {
            return Err("invalid plugin load response".into());
        };
        metadata.validate()?;
        if metadata.id != id
            || metadata.path != path.to_string_lossy()
            || !crate::format::fits(&metadata, config)
            || !mapping.view()?.ready()
            || mapping.view()?.failure() != 0
        {
            return Err("plugin load identity/capacity mismatch".into());
        }
        Ok(Self {
            helper: Arc::new(Process(Mutex::new(helper))),
            mapping,
            metadata: *metadata,
            producer_claimed: false,
        })
    }
    /// Lease administrative control before transferring the audio endpoint.
    /// The caller must quiesce its producer before using this socket.
    pub fn administration(&self) -> Result<Administration, String> {
        self.helper.with(|helper| {
            let socket = helper.socket.try_clone().map_err(|e| e.to_string())?;
            socket
                .set_read_timeout(Some(helper.timeout))
                .map_err(|e| e.to_string())?;
            socket
                .set_write_timeout(Some(helper.timeout))
                .map_err(|e| e.to_string())?;
            Ok(Administration {
                socket,
                timeout: helper.timeout,
                helper: Arc::downgrade(&self.helper),
            })
        })
    }
    /// Lease the sole producer once; no allocation/unmapping on producer drop.
    pub fn producer(&mut self) -> Result<Producer<'_>, String> {
        if self.producer_claimed {
            return Err("plugin producer already leased".into());
        }
        self.producer_claimed = true;
        Ok(self.mapping.view()?.producer())
    }
    /// Validated metadata including declared intrinsic latency.
    pub fn metadata(&self) -> &PluginInfo {
        &self.metadata
    }
    /// Identity of this mapping incarnation.
    pub fn generation(&self) -> u64 {
        self.mapping
            .view()
            .map_or(0, |view| view.config().generation)
    }
    /// Helper process identity, for supervision and diagnostics.
    pub fn pid(&self) -> u32 {
        self.helper.0.lock().map_or(0, |helper| helper.child.id())
    }
    /// Segment path, for administrative diagnostics only.
    pub fn segment_path(&self) -> &Path {
        self.mapping.path()
    }
    /// Save opaque state off RT, coordinating a pause of the helper audio thread.
    pub fn save_state(&mut self) -> Result<Vec<u8>, String> {
        match self.helper.with(|h| h.request(Request::SaveState))? {
            Response::State(bytes) => Ok(bytes),
            _ => Err("invalid plugin state response".into()),
        }
    }
    /// Restore opaque state off RT and revalidate refreshed metadata.
    pub fn load_state(&mut self, bytes: &[u8]) -> Result<(), String> {
        if bytes.len() > MAX_STATE_BYTES {
            return Err("plugin state capacity exceeded".into());
        }
        self.helper
            .with(|h| h.request(Request::LoadState(bytes.to_vec())))?;
        self.refresh()
    }
    /// Operate a native editor on the helper main thread.
    pub fn editor(&mut self, command: EditorCommand) -> Result<EditorState, String> {
        match self.helper.with(|h| h.request(Request::Editor(command)))? {
            Response::Editor(state) => Ok(state),
            _ => Err("invalid plugin editor response".into()),
        }
    }
    /// Query a parameter using its stable native identity and plain units.
    pub fn parameter(&mut self, id: u32) -> Result<f64, String> {
        match self.helper.with(|h| h.request(Request::Parameter(id)))? {
            Response::Parameter(value) if value.is_finite() => Ok(value),
            _ => Err("invalid plugin parameter response".into()),
        }
    }
    /// Convert parameter text off the audio plane, without stopping processing.
    pub fn value_text(
        &mut self,
        id: u32,
        value: f64,
        text: Option<String>,
    ) -> Result<(f64, String), String> {
        match self
            .helper
            .with(|h| h.request(Request::ValueText { id, value, text }))?
        {
            Response::ValueText(value, text) if value.is_finite() => Ok((value, text)),
            _ => Err("invalid plugin parameter text response".into()),
        }
    }
    /// Revalidate native ports/parameters/latency; a changed layout fails this segment.
    pub fn refresh(&mut self) -> Result<(), String> {
        let Response::Metadata(info) = self.helper.with(|h| h.request(Request::Metadata))? else {
            return Err("invalid plugin metadata response".into());
        };
        info.validate()?;
        if !crate::format::fits(&info, self.mapping.view()?.config())
            || info.id != self.metadata.id
            || info.path != self.metadata.path
        {
            self.mapping.view()?.fail(Failure::Protocol);
            return Err("plugin metadata changed its negotiated ports/identity".into());
        }
        self.metadata = *info;
        Ok(())
    }
}
impl Drop for Instance {
    fn drop(&mut self) {
        if let Ok(view) = self.mapping.view() {
            view.stop();
        }
    }
}

/// Non-RT administrative lease. The audio owner keeps the helper alive;
/// freeing it makes an outstanding operation fail on the bounded socket.
pub struct Administration {
    socket: UnixStream,
    timeout: Duration,
    /// Held weakly: a lease keeps no process alive.
    helper: Weak<Process>,
}
impl Administration {
    /// **The same plugin activated again over a segment of its own**, as it
    /// asks for when its latency changes: its process, its state and its
    /// editor's window stay, and what it was sounding is over. The caller must
    /// have quiesced the producer of the segment it leaves, which is stopped.
    pub fn renew(&mut self, config: Config) -> Result<Instance, String> {
        let helper = self.helper.upgrade().ok_or("plugin instance is gone")?;
        let mapping = Mapping::create(config)?;
        // As long as a load: a plugin may read its samples as it activates.
        self.socket
            .set_read_timeout(Some(LOAD_TIMEOUT.max(self.timeout)))
            .map_err(|e| e.to_string())?;
        protocol::send(
            &mut self.socket,
            &Request::Renew {
                segment: mapping.path().to_string_lossy().into_owned(),
                generation: config.generation,
            },
        )?;
        let response = protocol::receive(&mut self.socket);
        let _ = self.socket.set_read_timeout(Some(self.timeout));
        let metadata = match response? {
            Response::Metadata(metadata) => *metadata,
            Response::Error(error) => return Err(error),
            _ => return Err("invalid plugin restart response".into()),
        };
        metadata.validate()?;
        if !crate::format::fits(&metadata, config)
            || !mapping.view()?.ready()
            || mapping.view()?.failure() != 0
        {
            return Err("plugin restart changed its negotiated ports".into());
        }
        Ok(Instance {
            helper,
            mapping,
            metadata,
            producer_claimed: false,
        })
    }
    /// Convert values on the helper main thread while processing continues.
    pub fn value_text(
        &mut self,
        id: u32,
        value: f64,
        text: Option<String>,
    ) -> Result<(f64, String), String> {
        protocol::send(&mut self.socket, &Request::ValueText { id, value, text })?;
        match protocol::receive(&mut self.socket)? {
            Response::ValueText(value, text) if value.is_finite() => Ok((value, text)),
            Response::Error(error) => Err(error),
            _ => Err("invalid plugin parameter text response".into()),
        }
    }
    /// Operate the native editor on main while the audio worker keeps processing.
    pub fn editor(&mut self, command: EditorCommand) -> Result<EditorState, String> {
        protocol::send(&mut self.socket, &Request::Editor(command))?;
        match protocol::receive(&mut self.socket)? {
            Response::Editor(state) => Ok(state),
            Response::Error(error) => Err(error),
            _ => Err("invalid plugin editor response".into()),
        }
    }
    /// Capture a quiesced instance, on the helper's main thread.
    pub fn save_state(&mut self) -> Result<Vec<u8>, String> {
        protocol::send(&mut self.socket, &Request::SaveState)?;
        match protocol::receive(&mut self.socket)? {
            Response::State(bytes) if bytes.len() <= MAX_STATE_BYTES => Ok(bytes),
            Response::Error(error) => Err(error),
            _ => Err("invalid plugin state response".into()),
        }
    }
}

/// Owning audio endpoint. All construction and dropping must be non-RT.
/// The producer has no destructor; its mapping is retained by the private owner.
pub struct AudioInstance {
    producer: Producer<'static>,
    _owner: Instance,
}
impl AudioInstance {
    /// Transfer the sole producer together with the mapping and helper owner.
    pub fn new(mut owner: Instance) -> Result<Self, String> {
        // SAFETY: mmap has a stable address independent of its owner's moves.
        // No producer escapes this struct and it is dropped before the owner.
        let producer =
            unsafe { std::mem::transmute::<Producer<'_>, Producer<'static>>(owner.producer()?) };
        Ok(Self {
            producer,
            _owner: owner,
        })
    }
    /// Exclusive RT endpoint, valid while this owner is alive.
    pub fn receive(
        &mut self,
        output: &mut [f32],
        events: &mut clausters_core::wire::plugin_shm::EventList,
    ) -> bool {
        self.producer.receive(output, events)
    }
    /// Publish one complete staged block without allocating.
    pub fn publish(&mut self, job: &clausters_core::wire::plugin_shm::Job, input: &[f32]) {
        self.producer.publish(job, input);
    }
    /// Publish and wait for completion outside RT, retaining the normal due time.
    /// A hang or process exit latches failure instead of leaving a silent render.
    pub fn publish_offline(&mut self, job: &clausters_core::wire::plugin_shm::Job, input: &[f32]) {
        self.producer.publish(job, input);
        let start = std::time::Instant::now();
        while self.failure() == 0 && !self.producer.last_completed() {
            let alive = self
                ._owner
                .helper
                .with(|helper| Ok(matches!(helper.child.try_wait(), Ok(None))));
            if alive != Ok(true) {
                self.fail(Failure::Process);
            } else if start.elapsed() >= DEFAULT_TIMEOUT {
                self.fail(Failure::Starved);
            } else {
                std::thread::sleep(Duration::from_micros(50));
            }
        }
    }
    /// What this mapping was made for: its rate, its channels, its depth.
    pub fn config(&self) -> Config {
        self.producer.view().config()
    }
    /// Pipeline delay of this mapping, in engine blocks.
    pub fn depth(&self) -> u32 {
        self.config().depth
    }
    /// Identity of this mapping incarnation.
    pub fn generation(&self) -> u64 {
        self.producer.view().config().generation
    }
    /// Latched audio-plane failure.
    pub fn failure(&self) -> u32 {
        self.producer.view().failure()
    }
    /// Stop submissions on a capacity or protocol failure.
    pub fn fail(&self, failure: Failure) {
        self.producer.view().fail(failure);
    }
    /// Administrative metadata, immutable during processing.
    pub fn metadata(&self) -> &PluginInfo {
        self._owner.metadata()
    }
}

/// Native format default search roots. Absent default directories are simply empty.
pub fn default_dirs() -> Vec<PathBuf> {
    let mut dirs: Vec<_> = std::env::var_os("CLAP_PATH")
        .map(|p| std::env::split_paths(&p).collect())
        .unwrap_or_default();
    if let Some(home) = std::env::var_os("HOME") {
        dirs.push(PathBuf::from(home).join(".clap"));
    }
    dirs.extend([
        PathBuf::from("/usr/lib/clap"),
        PathBuf::from("/usr/local/lib/clap"),
    ]);
    dirs.extend(
        std::env::var_os("VST3_PATH")
            .map(|p| std::env::split_paths(&p).collect::<Vec<_>>())
            .unwrap_or_default(),
    );
    if let Some(home) = std::env::var_os("HOME") {
        dirs.push(PathBuf::from(home).join(".vst3"));
    }
    dirs.extend([
        PathBuf::from("/usr/lib/vst3"),
        PathBuf::from("/usr/local/lib/vst3"),
    ]);
    dirs.into_iter().filter(|p| p.exists()).collect()
}
/// Scan candidates without loading any plugin in this process. Each binary gets
/// a disposable helper, bounded timeout and crash/protocol diagnostics.
pub fn scan(
    executable: &Path,
    dirs: &[PathBuf],
    timeout: Duration,
) -> Result<Vec<ScanEntry>, String> {
    scan_cancellable(
        executable,
        dirs,
        timeout,
        &std::sync::atomic::AtomicBool::new(false),
    )
}
/// Same discovery operation, stopped between candidates when its owner closes.
pub fn scan_cancellable(
    executable: &Path,
    dirs: &[PathBuf],
    timeout: Duration,
    cancelled: &std::sync::atomic::AtomicBool,
) -> Result<Vec<ScanEntry>, String> {
    scan_cached(executable, dirs, timeout, cancelled, None, false).map(|o| o.entries)
}
/// What one scan did: the rows it reports, and how many binaries it inspected
/// in a helper and how many it took from the cache unchanged.
#[derive(Debug)]
pub struct ScanOutcome {
    pub entries: Vec<ScanEntry>,
    pub inspected: usize,
    pub reused: usize,
}
/// **Discovery over a cache**: a binary whose canonical path, modification
/// time and size match its cached record -- written by this same helper
/// version -- is not inspected again, and its cached rows (diagnostics
/// included) are reported; `rescan` inspects every binary. The cache learns
/// every binary inspected and forgets those no longer on disk. **One that did
/// not answer in time is not learned**: that says how busy the machine was and
/// nothing of the binary, so the next scan asks it again.
pub fn scan_cached(
    executable: &Path,
    dirs: &[PathBuf],
    timeout: Duration,
    cancelled: &std::sync::atomic::AtomicBool,
    mut cache: Option<&mut ScanCache>,
    rescan: bool,
) -> Result<ScanOutcome, String> {
    let mut inspected = 0;
    let mut reused = 0;
    if dirs.len() > 32 {
        return Err("plugin scan directory capacity exceeded".into());
    }
    let mut result = Vec::new();
    let mut candidates = Vec::new();
    let mut seen = HashSet::new();
    let mut pending: Vec<_> = dirs.iter().cloned().map(|p| (p, 0usize)).collect();
    while let Some((path, depth)) = pending.pop() {
        if cancelled.load(Ordering::Acquire) {
            return Err("plugin scan cancelled".into());
        }
        let canonical = match path.canonicalize() {
            Ok(p) => p,
            Err(e) => {
                result.push(ScanEntry::Error {
                    path: path.to_string_lossy().into_owned(),
                    error: e.to_string(),
                });
                continue;
            }
        };
        if !seen.insert(canonical.clone()) {
            continue;
        }
        if canonical
            .extension()
            .is_some_and(|e| e == "vst3" || e == "clap")
        {
            if candidates.len() == MAX_CANDIDATES {
                return Err("plugin scan candidate capacity exceeded".into());
            }
            candidates.push(canonical);
        } else if canonical.is_dir() {
            if depth >= 8 {
                result.push(ScanEntry::Error {
                    path: canonical.to_string_lossy().into_owned(),
                    error: "plugin scan directory depth exceeded".into(),
                });
                continue;
            }
            match std::fs::read_dir(&canonical) {
                Ok(entries) => {
                    for entry in entries {
                        match entry {
                            Ok(e) => match e.file_type() {
                                Ok(kind) if !kind.is_symlink() => {
                                    pending.push((e.path(), depth + 1))
                                }
                                Ok(_) => {}
                                Err(error) => result.push(ScanEntry::Error {
                                    path: e.path().to_string_lossy().into_owned(),
                                    error: error.to_string(),
                                }),
                            },
                            Err(e) => result.push(ScanEntry::Error {
                                path: canonical.to_string_lossy().into_owned(),
                                error: e.to_string(),
                            }),
                        }
                        if pending.len() > 4096 {
                            return Err("plugin scan traversal capacity exceeded".into());
                        }
                    }
                }
                Err(e) => result.push(ScanEntry::Error {
                    path: canonical.to_string_lossy().into_owned(),
                    error: e.to_string(),
                }),
            }
        }
        if seen.len() > 8192 || result.len() > MAX_CANDIDATES {
            return Err("plugin scan traversal capacity exceeded".into());
        }
    }
    candidates.sort();
    for path in candidates {
        if cancelled.load(Ordering::Acquire) {
            return Err("plugin scan cancelled".into());
        }
        let key = path.to_string_lossy().into_owned();
        let stamp = stamp(&path);
        if !rescan
            && let (Some(cache), Some(stamp)) = (cache.as_deref(), stamp)
            && let Some(cached) = cache.binaries.get(&key)
            && (cached.modified, cached.size) == stamp
        {
            result.extend(cached.entries.iter().cloned());
            reused += 1;
            continue;
        }
        inspected += 1;
        let outcome: Result<Vec<ScanEntry>, String> = (|| {
            let mut child = Helper::spawn(executable, timeout)?;
            let mut plugins = Vec::new();
            loop {
                if cancelled.load(Ordering::Acquire) {
                    return Err("plugin scan cancelled".into());
                }
                let Response::Scan(page) = child.request(Request::Scan {
                    path: path.to_string_lossy().into_owned(),
                    offset: plugins.len(),
                })?
                else {
                    return Err("invalid plugin scan response".into());
                };
                let count = page.len();
                if count > 4 || plugins.len() + count > MAX_PLUGINS {
                    return Err("plugin binary catalogue capacity exceeded".into());
                }
                plugins.extend(page);
                if count < 4 {
                    break;
                }
            }
            let mut ids = HashSet::new();
            for row in &plugins {
                match row {
                    ScanEntry::Plugin { plugin: p } => {
                        p.validate()?;
                        if p.path != path.to_string_lossy() || !ids.insert(p.id.clone()) {
                            return Err("invalid plugin scan identity".into());
                        }
                    }
                    ScanEntry::Error {
                        path: candidate, ..
                    } if *candidate == path.to_string_lossy() => {}
                    _ => return Err("invalid plugin scan diagnostic".into()),
                }
            }
            Ok(plugins)
        })();
        let answered = !matches!(&outcome, Err(error) if error.contains(NO_ANSWER));
        let rows = match outcome {
            Ok(plugins) => plugins,
            Err(error) => vec![ScanEntry::Error {
                path: key.clone(),
                error,
            }],
        };
        if !answered && let Some(cache) = cache.as_deref_mut() {
            cache.binaries.remove(&key);
        } else if let (Some(cache), Some((modified, size))) = (cache.as_deref_mut(), stamp) {
            cache.binaries.insert(
                key.clone(),
                CachedBinary {
                    path: key,
                    modified,
                    size,
                    entries: rows.clone(),
                },
            );
        }
        result.extend(rows);
        if serde_json::to_vec(&result)
            .map_err(|e| e.to_string())?
            .len()
            > 16 * 1024 * 1024
        {
            return Err("plugin scan catalogue capacity exceeded".into());
        }
    }
    if serde_json::to_vec(&result)
        .map_err(|e| e.to_string())?
        .len()
        > 16 * 1024 * 1024
    {
        return Err("plugin scan catalogue capacity exceeded".into());
    }
    if let Some(cache) = cache {
        cache.binaries.retain(|path, _| Path::new(path).exists());
    }
    Ok(ScanOutcome {
        entries: result,
        inspected,
        reused,
    })
}
/// A binary's modification time (nanoseconds) and size; a bundle directory's
/// newest file and total size, bounded. `None` when it cannot be read, which
/// inspects it.
fn stamp(path: &Path) -> Option<(u64, u64)> {
    let nanos = |m: &std::fs::Metadata| {
        m.modified()
            .ok()?
            .duration_since(std::time::UNIX_EPOCH)
            .ok()
            .map(|d| d.as_nanos() as u64)
    };
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_dir() {
        return Some((nanos(&meta)?, meta.len()));
    }
    let (mut newest, mut size, mut seen) = (nanos(&meta)?, 0u64, 0usize);
    let mut pending = vec![(path.to_path_buf(), 0usize)];
    while let Some((dir, depth)) = pending.pop() {
        for entry in std::fs::read_dir(&dir).ok()?.flatten() {
            seen += 1;
            if seen > 4096 {
                return None;
            }
            let meta = entry.metadata().ok()?;
            newest = newest.max(nanos(&meta)?);
            if meta.is_dir() {
                if depth < 8 {
                    pending.push((entry.path(), depth + 1));
                }
            } else {
                size += meta.len();
            }
        }
    }
    Some((newest, size))
}
/// The cache's format; a file of another version is read as empty.
const CACHE_VERSION: u32 = 3;
/// One binary as it was last inspected.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct CachedBinary {
    pub path: String,
    pub modified: u64,
    pub size: u64,
    pub entries: Vec<ScanEntry>,
}
/// **What discovery knows from before**, per canonical binary path: its
/// stamp and the rows it reported. Kept in `<data_dir>/plugins.json`.
#[derive(Debug, Default)]
pub struct ScanCache {
    pub binaries: std::collections::HashMap<String, CachedBinary>,
}
impl ScanCache {
    /// The cache in `data_dir`; missing, unreadable, of another format or
    /// written by another helper version, an empty one (every binary is then
    /// inspected, and the file rewritten).
    pub fn read(data_dir: &Path) -> Self {
        let read = || -> Option<Self> {
            let json: serde_json::Value =
                serde_json::from_slice(&std::fs::read(data_dir.join("plugins.json")).ok()?).ok()?;
            if json["version"] != CACHE_VERSION || json["helper"] != env!("CARGO_PKG_VERSION") {
                return None;
            }
            let binaries: Vec<CachedBinary> =
                serde_json::from_value(json["binaries"].clone()).ok()?;
            Some(Self {
                binaries: binaries.into_iter().map(|b| (b.path.clone(), b)).collect(),
            })
        };
        read().unwrap_or_default()
    }
    /// Atomically write the cache into `data_dir`.
    pub fn write(&self, data_dir: &Path) -> Result<(), String> {
        let mut binaries: Vec<&CachedBinary> = self.binaries.values().collect();
        binaries.sort_by(|a, b| a.path.cmp(&b.path));
        let json = serde_json::json!({
            "version": CACHE_VERSION,
            "helper": env!("CARGO_PKG_VERSION"),
            "binaries": binaries,
        });
        let text = serde_json::to_vec_pretty(&json).map_err(|e| e.to_string())?;
        clausters_core::platform::records::atomic_write(&data_dir.join("plugins.json"), &text)
            .map_err(|e| e.to_string())
    }
}

enum AudioControl {
    Pause,
    Resume,
    Stop,
}
struct Worker {
    /// The plugin asked for a restart, not yet told to whoever plays it.
    restart: Arc<AtomicBool>,
    controls: mpsc::SyncSender<AudioControl>,
    ack: mpsc::Receiver<Result<(), String>>,
    finished: mpsc::Receiver<Box<dyn std::any::Any + Send>>,
    thread: Option<std::thread::JoinHandle<()>>,
}
impl Worker {
    fn control(&self, command: AudioControl) -> Result<(), String> {
        self.controls
            .try_send(command)
            .map_err(|_| "plugin audio control capacity/disconnect")?;
        self.ack
            .recv_timeout(Duration::from_millis(500))
            .map_err(|_| "plugin audio thread timeout")?
    }
    fn stop(&mut self) -> Result<Box<dyn std::any::Any + Send>, String> {
        let _ = self.controls.try_send(AudioControl::Stop);
        let processor = self
            .finished
            .recv_timeout(Duration::from_millis(500))
            .map_err(|_| "plugin audio thread timeout")?;
        if let Some(thread) = self.thread.take() {
            thread.join().map_err(|_| "plugin audio thread panicked")?;
        }
        Ok(processor)
    }
}
/// Whether a thread the plugin starts may take real-time scheduling itself:
/// a nonzero `RLIMIT_RTPRIO`. Without it, RTKit can promote the helper's
/// processing thread and nothing else, and a plugin whose processing waits
/// on worker threads of its own then has a real-time thread spinning on
/// threads it starves -- until RTKit's watchdog demotes it, after a gap. So
/// the processing thread is promoted only where the plugin's threads can be
/// too, which is how an audio system configured for real-time work runs.
#[cfg(all(feature = "rtprio", any(feature = "clap", feature = "vst3")))]
fn plugin_threads_may_be_realtime() -> bool {
    let mut limit = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    // SAFETY: getrlimit writes one rlimit for this process.
    unsafe { libc::getrlimit(libc::RLIMIT_RTPRIO, &mut limit) == 0 && limit.rlim_cur > 0 }
}
/// How many times a plugin is activated anew before it is taken as it is.
#[cfg(any(feature = "clap", feature = "vst3"))]
const SETTLES: usize = 4;

/// **`instance` activated with what it asks of its host already done**: some
/// plugins know their latency only once they have processed, and ask to be
/// restarted for it. Each is run over a block of silence and, while it asks,
/// deactivated and activated again, so the restart comes before a node plays
/// it and not in the middle of the sound. It starts from silence either way.
#[cfg(any(feature = "clap", feature = "vst3"))]
fn settled(
    instance: &mut dyn FormatInstance,
    config: Config,
) -> Result<Box<dyn FormatProcessor>, String> {
    for _ in 0..SETTLES {
        let processor = instance.activate(config)?;
        let ran = std::thread::Builder::new()
            .name("plugin-audio".into())
            .spawn(move || tried(processor, config))
            .map_err(|e| e.to_string())?;
        let stopped = ran.join().map_err(|_| "plugin audio thread panicked")?;
        instance.main_callback();
        let again = instance.restart_requested();
        instance.deactivate(stopped)?;
        if !again {
            break;
        }
    }
    instance.activate(config)
}

/// `processor` run over one block of silence and stopped, on the thread that
/// is its audio one for that long. What fails here fails again, and is told,
/// where a node plays it.
#[cfg(any(feature = "clap", feature = "vst3"))]
fn tried(mut processor: Box<dyn FormatProcessor>, config: Config) -> Box<dyn std::any::Any + Send> {
    clausters_core::dsp::denormals::flush_to_zero();
    if processor.start().is_ok() {
        let _ = processor.process(
            Job::full(0).spans[0],
            0,
            &vec![0.0; config.inputs as usize * FRAMES],
            &mut vec![0.0; config.outputs as usize * FRAMES],
            &EventList::default(),
            &mut EventList::default(),
        );
        // the time it is given starts over, which only a reset makes legal
        processor.reset();
    }
    processor.stop()
}

#[cfg(any(feature = "clap", feature = "vst3"))]
fn audio_worker(
    mapping: Arc<Mapping>,
    mut processor: Box<dyn FormatProcessor>,
) -> Result<Worker, String> {
    let (tx, rx) = mpsc::sync_channel(4);
    let (ack_tx, ack) = mpsc::sync_channel(1);
    let (finish_tx, finished) = mpsc::sync_channel(1);
    let restart = Arc::new(AtomicBool::new(false));
    let asked = Arc::clone(&restart);
    let thread = std::thread::Builder::new()
        .name("plugin-audio".into())
        .spawn(move || {
            clausters_core::dsp::denormals::flush_to_zero();
            let Ok(view) = mapping.view() else {
                return;
            };
            let c = view.config();
            // Best effort: a refused promotion leaves the thread as it was.
            #[cfg(feature = "rtprio")]
            let _realtime = plugin_threads_may_be_realtime()
                .then(|| {
                    audio_thread_priority::promote_current_thread_to_real_time(
                        FRAMES as u32,
                        c.sample_rate as u32,
                    )
                    .ok()
                })
                .flatten();
            let mut consumer = view.consumer();
            let mut pending = EventList::default();
            let start = processor.start();
            if start.is_ok() {
                consumer.view().set_ready();
            } else {
                consumer.view().fail(Failure::Process);
            }
            let _ = ack_tx.send(start);
            let mut paused = false;
            let mut pause_requested = false;
            let mut told: Option<std::time::Instant> = None;
            // Poll fast while jobs flow; an instance nobody has published to
            // for a while (a spare waiting for its node) polls slowly. The
            // first job after that waits at most one slow period, well inside
            // the pipeline's depth.
            let mut last_job = std::time::Instant::now();
            loop {
                if consumer.view().stopping() || consumer.view().failure() != 0 {
                    break;
                }
                match rx.try_recv() {
                    Ok(AudioControl::Pause) => {
                        pause_requested = true;
                    }
                    Ok(AudioControl::Resume) => {
                        let result = processor.start();
                        paused = result.is_err();
                        let _ = ack_tx.send(result);
                    }
                    Ok(AudioControl::Stop) | Err(mpsc::TryRecvError::Disconnected) => break,
                    Err(mpsc::TryRecvError::Empty) => {}
                }
                if paused {
                    std::thread::sleep(Duration::from_micros(50));
                    continue;
                }
                if let Some(mut slot) = consumer.next_job() {
                    last_job = std::time::Instant::now();
                    let job = *slot.job();
                    let (input, output) = slot.audio();
                    output.fill(0.0);
                    let mut result = EventList::default();
                    if asked.swap(false, Ordering::AcqRel) {
                        // The first of an empty list, which it always fits.
                        result.push(Event {
                            kind: EventKind::Restart as u32,
                            note_id: -1,
                            port: -1,
                            channel: -1,
                            key: -1,
                            ..Event::default()
                        });
                        told = Some(std::time::Instant::now());
                    }
                    let mut failed = None;
                    if told.is_none_or(|at| at.elapsed() > HELD_FOR_RESTART) {
                        failed = processor
                            .editor_events(&mut result)
                            .err()
                            .map(|_| Failure::Process);
                    }
                    for span in job.spans.iter().take(job.span_count as usize).copied() {
                        if span.active & SPAN_CLEARS != 0 {
                            processor.reset();
                        }
                        let mut events = EventList::default();
                        if span.runs() {
                            events = pending;
                            pending.count = 0;
                            for e in events.values.iter_mut().take(events.count as usize) {
                                e.offset = 0;
                            }
                        }
                        let mut frozen = EventList::default();
                        for mut e in job
                            .events
                            .values
                            .iter()
                            .take(job.events.count as usize)
                            .copied()
                        {
                            if e.offset >= span.offset && e.offset < span.offset + span.frames {
                                e.offset -= span.offset;
                                // Frozen spans preserve ordering across blocks even when their
                                // local offsets restart. They are rebased to zero at resume.
                                // A parameter is set at once, frozen or not.
                                let destination = if span.runs() {
                                    &mut events
                                } else if e.kind == EventKind::Parameter as u32 {
                                    &mut frozen
                                } else {
                                    &mut pending
                                };
                                if !span.runs() {
                                    e.offset = 0;
                                }
                                if !destination.push(e) {
                                    failed = Some(Failure::Capacity);
                                    break;
                                }
                            }
                        }
                        if failed.is_some() {
                            break;
                        }
                        let took = if span.runs() {
                            processor.process(
                                span,
                                c.sample_origin + job.sequence * FRAMES as u64 + span.offset as u64,
                                input,
                                output,
                                &events,
                                &mut result,
                            )
                        } else {
                            processor.set_frozen(span, &frozen, &mut result)
                        };
                        if took.is_err() {
                            failed = Some(Failure::Process);
                            break;
                        }
                    }
                    if let Some(reason) = failed {
                        slot.fail(reason);
                    } else {
                        slot.finish(result);
                    }
                } else {
                    if pause_requested {
                        processor.pause();
                        paused = true;
                        pause_requested = false;
                        let _ = ack_tx.send(Ok(()));
                    }
                    std::thread::sleep(if last_job.elapsed() < IDLE_AFTER {
                        Duration::from_micros(50)
                    } else {
                        IDLE_POLL
                    });
                }
            }
            let _ = finish_tx.send(processor.stop());
        })
        .map_err(|e| e.to_string())?;
    let worker = Worker {
        restart,
        controls: tx,
        ack,
        finished,
        thread: Some(thread),
    };
    worker
        .ack
        .recv_timeout(DEFAULT_TIMEOUT)
        .map_err(|_| "plugin audio startup timeout")??;
    Ok(worker)
}
struct Loaded {
    instance: Box<dyn FormatInstance>,
    mapping: Arc<Mapping>,
    worker: Worker,
}
impl Loaded {
    fn metadata(&mut self) -> Result<PluginInfo, String> {
        let info = self.instance.metadata()?;
        if !crate::format::fits(&info, self.mapping.view()?.config()) {
            self.mapping.view()?.fail(Failure::Protocol);
            return Err("plugin ports changed".into());
        }
        Ok(info)
    }
    /// The instance stopped and activated again over `mapping`, on which its
    /// worker plays from here on.
    #[cfg(any(feature = "clap", feature = "vst3"))]
    fn renew(&mut self, mapping: Arc<Mapping>) -> Result<PluginInfo, String> {
        let config = mapping.view()?.config();
        // The pause takes what was published first: an edit in it was told.
        self.worker.control(AudioControl::Pause)?;
        let stopped = self.worker.stop()?;
        self.instance.deactivate(stopped)?;
        let processor = settled(&mut *self.instance, config)?;
        self.worker = audio_worker(Arc::clone(&mapping), processor)?;
        self.mapping = mapping;
        let info = self.metadata()?;
        // Answered by the metadata just read, as when it was loaded.
        let _ = self.instance.restart_requested();
        Ok(info)
    }
    /// Saving is a main-thread call both formats allow while the processor
    /// runs, so the audio thread keeps processing. Loading pauses it: a
    /// load may reconfigure the processor.
    fn state(&mut self, bytes: Option<Vec<u8>>) -> Result<Response, String> {
        let Some(bytes) = bytes else {
            return self.instance.save_state().map(Response::State);
        };
        self.worker.control(AudioControl::Pause)?;
        let result = self.instance.load_state(&bytes).map(|_| Response::Ok);
        let metadata = self.metadata();
        let resume = self.worker.control(AudioControl::Resume);
        metadata?;
        resume?;
        result
    }
}
impl Drop for Loaded {
    fn drop(&mut self) {
        if let Ok(view) = self.mapping.view() {
            view.stop();
        }
        if let Ok(processor) = self.worker.stop() {
            let _ = self.instance.deactivate(processor);
        }
        // On hang, main returns/exits the helper and the parent reaps it. No
        // mapping is freed while its detached audio thread still holds its Arc.
    }
}

/// Run the helper's main-thread administrative loop on a single owned descriptor.
///
/// # Safety
/// `fd` is a unique open Unix socket handed to this process by its parent;
/// ownership is transferred here and must not be reused by the caller.
pub unsafe fn helper_main(fd: i32) -> Result<(), String> {
    // SAFETY: caller transfers unique ownership of this inherited socket.
    let mut socket = unsafe { UnixStream::from_raw_fd(fd) };
    protocol::send(&mut socket, &Handshake::current())?;
    let mut loaded: Option<Loaded> = None;
    loop {
        if let Some(plugin) = &mut loaded {
            plugin.instance.main_callback();
            if plugin.instance.restart_requested() {
                // It goes on as it is: whoever plays it says when.
                plugin.worker.restart.store(true, Ordering::Release);
            }
        }
        // poll only on the helper main thread; framed reads have a bounded
        // timeout so malformed/partial frames never desynchronize a retry.
        let mut poll = libc::pollfd {
            fd: socket.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        // SAFETY: valid pollfd array for one owned socket.
        let count = unsafe { libc::poll(&mut poll, 1, 10) };
        if count < 0 {
            if std::io::Error::last_os_error().kind() == ErrorKind::Interrupted {
                continue;
            }
            return Err("plugin administrative poll failed".into());
        }
        if count == 0 {
            continue;
        }
        // The parent closing its end is the normal end of a helper whose
        // owner was dropped without a shutdown request, not an error.
        let mut byte = 0u8;
        // SAFETY: a one-byte non-consuming read into a live stack byte.
        let peeked = unsafe {
            libc::recv(
                socket.as_raw_fd(),
                (&mut byte as *mut u8).cast(),
                1,
                libc::MSG_PEEK | libc::MSG_DONTWAIT,
            )
        };
        if peeked == 0 {
            return Ok(());
        }
        socket
            .set_read_timeout(Some(DEFAULT_TIMEOUT))
            .map_err(|e| e.to_string())?;
        let request: Request = protocol::receive(&mut socket)?;
        if matches!(request, Request::Shutdown) {
            drop(loaded);
            protocol::send(&mut socket, &Response::Ok)?;
            return Ok(());
        }
        let response = handle(request, &mut loaded).unwrap_or_else(Response::Error);
        protocol::send(&mut socket, &response)?;
    }
}
fn handle(request: Request, loaded: &mut Option<Loaded>) -> Result<Response, String> {
    match request {
        Request::Editor(command) => Ok(Response::Editor(
            loaded
                .as_mut()
                .ok_or("plugin not loaded")?
                .instance
                .editor(command)?,
        )),
        Request::Probe { path, id } => Ok(Response::Metadata(Box::new(
            load_format(Path::new(&path), &id)?.metadata()?,
        ))),
        Request::Scan { path, offset } => {
            if loaded.is_some() {
                return Err("scan helper already owns an instance".into());
            }
            Ok(Response::Scan(scan_format(Path::new(&path), offset)?))
        }
        Request::Load {
            path,
            id,
            segment,
            generation,
            state,
        } => {
            if loaded.is_some() {
                return Err("plugin helper already owns an instance".into());
            }
            #[cfg(any(feature = "clap", feature = "vst3"))]
            {
                let mapping = Arc::new(Mapping::open(Path::new(&segment), generation)?);
                let config = mapping.view()?.config();
                let mut instance = load_format(Path::new(&path), &id)?;
                if let Some(bytes) = state {
                    if bytes.len() > MAX_STATE_BYTES {
                        return Err("plugin state capacity exceeded".into());
                    }
                    instance.load_state(&bytes)?;
                    let _ = instance.restart_requested();
                }
                let processor = settled(&mut *instance, config)?;
                let worker = audio_worker(Arc::clone(&mapping), processor)?;
                let mut plugin = Loaded {
                    instance,
                    mapping,
                    worker,
                };
                let metadata = plugin.metadata()?;
                // A restart a plugin asked for while it was being loaded and
                // activated is answered by the metadata just read.
                let _ = plugin.instance.restart_requested();
                *loaded = Some(plugin);
                Ok(Response::Metadata(Box::new(metadata)))
            }
            #[cfg(not(any(feature = "clap", feature = "vst3")))]
            {
                let _ = (path, id, segment, generation, state);
                Err("plugin helper built without adapters".into())
            }
        }
        Request::Renew {
            segment,
            generation,
        } => {
            let plugin = loaded.as_mut().ok_or("no loaded plugin")?;
            #[cfg(any(feature = "clap", feature = "vst3"))]
            {
                let mapping = Arc::new(Mapping::open(Path::new(&segment), generation)?);
                Ok(Response::Metadata(Box::new(plugin.renew(mapping)?)))
            }
            #[cfg(not(any(feature = "clap", feature = "vst3")))]
            {
                let _ = (plugin, segment, generation);
                Err("plugin helper built without adapters".into())
            }
        }
        Request::Metadata => Ok(Response::Metadata(Box::new(
            loaded.as_mut().ok_or("no loaded plugin")?.metadata()?,
        ))),
        Request::SaveState => loaded.as_mut().ok_or("no loaded plugin")?.state(None),
        Request::LoadState(bytes) => loaded
            .as_mut()
            .ok_or("no loaded plugin")?
            .state(Some(bytes)),
        Request::ValueText { id, value, text } => {
            let instance = &mut loaded.as_mut().ok_or("no loaded plugin")?.instance;
            let value = if let Some(text) = text {
                instance.text_value(id, &text)?
            } else {
                value
            };
            Ok(Response::ValueText(value, instance.value_text(id, value)?))
        }
        Request::Parameter(id) => Ok(Response::Parameter(
            loaded
                .as_mut()
                .ok_or("no loaded plugin")?
                .instance
                .parameter(id)?,
        )),
        Request::Shutdown => Ok(Response::Ok),
    }
}

fn load_format(path: &Path, id: &str) -> Result<Box<dyn FormatInstance>, String> {
    match path.extension().and_then(|e| e.to_str()) {
        #[cfg(feature = "clap")]
        Some("clap") => crate::clap::load(path, id),
        #[cfg(feature = "vst3")]
        Some("vst3") => crate::vst3::load(path, id),
        _ => {
            let _ = id;
            Err("plugin format unavailable in helper".into())
        }
    }
}
fn scan_format(path: &Path, offset: usize) -> Result<Vec<ScanEntry>, String> {
    match path.extension().and_then(|e| e.to_str()) {
        #[cfg(feature = "clap")]
        Some("clap") => crate::clap::scan(path, offset),
        #[cfg(feature = "vst3")]
        Some("vst3") => crate::vst3::scan(path, offset),
        _ => {
            let _ = offset;
            Err("plugin format unavailable in helper".into())
        }
    }
}
