//! **The audio editor this host owns**: the applications crate's audio
//! editor opened here, over a file, on an engine of its own, and every
//! gesture on its window answered by it.
//!
//! The application is one program (`crates/clausters-apps/PLAN.md`, "The
//! second turn"): the editor's coordinator, the take it reads and the engine
//! it plays on are in this process, on a thread of their own
//! (`super::audio_app`), so the window never waits on a disk or a render.
//! What is this module's is the window: the widget ids it is drawn with,
//! what a run left for it (props set, the window drawn again, an answer, the
//! clipboard, its progress), applied on the host's tick, and the meters and
//! the play cursor, which read the engine the application holds rather than
//! a server's segment.

use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};

use clausters_app_engine::AppEngine;
use clausters_app_engine::device::EngineConfig;
use clausters_editing::conversation::Answer;
use clausters_editing::parameter::Waiting;
use serde_json::{Value, json};

use super::audio_app::{
    AppKind, FromApp, FrontSlot, InProject, MakeEngine, Reply, Said, ToApp, Wake,
};
use super::*;

/// The role an audio editor's widgets play, in the names the host's own
/// widget ids are asked for by.
const AUDIO: &str = "audio";

/// The widgets of an audio editor's window, by the role the editor's
/// `window` verb names them with.
const ROLES: &[&str] = &[
    "widget",
    "meter",
    "pane",
    "envelope",
    "lane",
    "ruler",
    "valueRuler",
    "laneRuler",
    "filesWidget",
];

/// **The audio editor's application in this host**, as the host holds it:
/// the line to its thread, and its windows.
pub(crate) struct AudioHost {
    /// What makes the engine, until the thread starts and takes it.
    make: Option<MakeEngine>,
    /// What the applications have of the project the host is in
    /// ([`Self::set_project`]).
    project: InProject,
    /// What the reader chose for each ([`Self::prefer`]).
    preferences: Arc<clausters_apps::preferences::Preferences>,
    /// The threads the engine computes on, where the command line said
    /// ([`super::Host::engine_workers`]): over the preference.
    workers: Option<usize>,
    /// **What the engine runs with**, or was last opened with.
    config: EngineConfig,
    /// What it is being booted with, until it says how that went.
    booting: Option<EngineConfig>,
    /// What the host asks of the application, once its thread runs.
    to_app: Option<Sender<ToApp>>,
    /// What the application says back, read on the host's tick.
    from_app: Receiver<FromApp>,
    /// Its other end, for the thread.
    out: Said,
    thread: Option<clausters_core::platform::threads::Spawned>,
    /// Whether a window of its takes the MIDI input ([`FromApp::TakesMidi`]).
    takes_midi: bool,
    windows: HashMap<i32, AudioWindow>,
    /// Whether its engine has no device to play on ([`FromApp::Device`]).
    silent: bool,
    /// What the windows' meters and play cursors read: the engine's own,
    /// once it is open.
    source: Option<Arc<dyn BusSource>>,
    next_structure: i64,
    /// **What a client is told of the engine** ([`super::GUI_ENGINE`]): the
    /// segment it reaches the engine through once it is open, or why it
    /// could not be opened; and the clients waiting for it meanwhile.
    pub(super) door: EngineDoor,
    /// **The engine itself**, once its thread opened it: what the host's own
    /// link to it sends through ([`super::ServerLink::Engine`]).
    pub(super) engine: Option<Arc<Mutex<AppEngine>>>,
    /// What the engine publishes, once it is open: its sample clock, read
    /// with no lock ([`Host::engine_clock`]).
    engine_reading: Option<clausters_app_engine::EngineReading>,
    /// **When each client on UDP stops holding its windows** unless it
    /// renews ([`super::GUI_APP_RENEW`]): a client there says nothing when
    /// it goes, so its hold is for a time ([`LEASE`]), kept for the clients
    /// that hold a window ([`Host::lapse_holds`]).
    leases: HashMap<ClientId, web_time::Instant>,
}

/// **How long a client on UDP holds its applications' windows after it last
/// renewed**: three of its renewals, so a lost datagram or two lets go of
/// nothing.
pub const LEASE: web_time::Duration = web_time::Duration::from_secs(30);

/// **What the applications' engine said to a client in the host's program**
/// ([`Host::engine_send`], [`Host::engine_samples`]), kept until the program
/// takes it ([`Host::take_engine_said`]): a page's clients of the engine, which
/// reach it through the application's thread because the page's own may not
/// wait.
#[derive(Debug, Clone, PartialEq)]
pub enum EngineSaid {
    /// A reply to the client tagged `peer`.
    Reply { peer: u32, bytes: Vec<u8> },
    /// The samples under `token` were installed, or why not.
    Samples {
        token: u64,
        result: Result<(), String>,
    },
}

/// The tag the host's status bars are the applications' engine's client by
/// ([`Host::ask_applications_engine`]): the one under the application's own,
/// far from those a program counts its clients up from.
const BARS_TAG: u32 = clausters_app_engine::OWN_TAG - 1;

/// What a client asking for the applications' engine is answered
/// ([`super::GUI_ENGINE`]).
#[derive(Debug, Default)]
pub(super) struct EngineDoor {
    /// The engine is open, and this is the file of its segment (`None`: it
    /// has none, as a page's has not).
    pub(super) open: Option<Option<String>>,
    /// The engine could not be opened.
    pub(super) failed: Option<String>,
    /// The clients that asked before either was known, with their `seq`.
    pub(super) waiting: Vec<(ClientId, i32)>,
}

impl std::fmt::Debug for AudioHost {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AudioHost")
            .field("windows", &self.windows.len())
            .finish_non_exhaustive()
    }
}

impl Drop for AudioHost {
    fn drop(&mut self) {
        // the thread ends as its line does, and natively it is waited for,
        // so the working folders it holds are gone when the host is
        self.to_app = None;
        if let Some(thread) = self.thread.take() {
            thread.unpark();
            thread.join();
        }
    }
}

/// One audio editor's window, as the host holds it.
#[derive(Debug)]
struct AudioWindow {
    /// Which application it is.
    kind: AppKind,
    /// The structure its own widget ids are named under.
    structure: i64,
    title: String,
    /// The widgets that draw the take, which a band and the loop switch are
    /// set on, once the window is bound.
    takes: Vec<i32>,
    /// **The widget that keeps what the hand holds**, a multitrack's own
    /// once it is bound: its boxes held are the window's, never the
    /// application's, so a client's `selected` and `select` are answered
    /// here ([`Host::multitrack_marks`]).
    marks: Option<i32>,
    /// The client that opened it through the door, told when it goes.
    opener: Option<ClientId>,
    /// The window a file it opens was let go over, which says why it did not
    /// open.
    asked_in: Option<i32>,
    /// **What its application left it as**, when it closed: the
    /// multitrack's, told the opener with the close.
    last: Option<Value>,
    /// **It let go of the document its opener handed it**
    /// ([`GUI_APP_RELEASED`]): the opener still holds the window and hears
    /// it close, but is handed nothing with the close.
    released: bool,
    /// It opens over what a program that is gone left unsaved, which it says.
    left: bool,
}

/// **What an engine publishes, as the bus source a window reads**: the
/// control buses its meters read, the audio buses its spectra do and the
/// transport positions its play cursors are drawn from.
struct EngineSource(clausters_app_engine::EngineReading);

impl BusSource for EngineSource {
    fn control(&self, index: usize) -> f32 {
        self.0.control(index)
    }

    fn read_bus(&self, bus: i32, out: &mut [f32]) -> bool {
        self.read_bus_at(bus, out).is_some()
    }

    fn read_bus_at(&self, bus: i32, out: &mut [f32]) -> Option<u64> {
        self.0.audio(usize::try_from(bus).ok()?, out)
    }

    fn window_limit(&self) -> usize {
        self.0.audio_window()
    }

    fn level(&self, bus: i32) -> f32 {
        usize::try_from(bus).map_or(0.0, |bus| self.0.level(bus))
    }

    fn sample_rate(&self) -> f64 {
        f64::from(self.0.sample_rate())
    }

    fn sample_clock(&self) -> f64 {
        self.0.current_samples() as f64
    }

    fn mark(&self) -> f64 {
        self.sample_clock()
    }

    fn passed(&self, mark: f64) -> bool {
        seams::block_passed(self.sample_clock(), mark)
    }

    fn transport_position(&self, transport: usize) -> f64 {
        self.0.transport_position(transport) as f64
    }

    fn transport_reading(
        &self,
        transport: usize,
    ) -> Option<clausters_core::timing::transport_pass::TransportReading> {
        self.0.transport_reading(transport)
    }
}

impl AudioHost {
    /// **Application window `window`**, or why there is none.
    fn app_window(&mut self, window: i32) -> Result<&mut AudioWindow, String> {
        self.windows
            .get_mut(&window)
            .ok_or_else(|| format!("window {window} holds no application"))
    }

    /// **Client `from` holds window `window` from then on**, told its
    /// changes and its close, asking before a close loses work unless it
    /// `keeps` it; where no client holds it, or `from` does already.
    fn hold(&mut self, window: i32, from: ClientId, keeps: bool) -> Result<(), String> {
        let held = self.app_window(window)?;
        if held.opener == Some(from) {
            return Ok(());
        }
        if held_by_a_client(held.opener) {
            return Err(format!("window {window} is held by another client"));
        }
        held.opener = Some(from);
        held.released = false;
        held.last = None;
        let _ = self.ask(ToApp::Adopt {
            def_id: window,
            keeps,
        });
        Ok(())
    }

    /// Whether it holds a window open.
    pub(crate) fn has_windows(&self) -> bool {
        !self.windows.is_empty()
    }

    /// The application, its engine made by `make` when its first window
    /// opens.
    fn new(make: MakeEngine, front: FrontSlot) -> AudioHost {
        let (out, from_app) = channel();
        let out = Said::new(out, front);
        AudioHost {
            make: Some(make),
            project: InProject::default(),
            preferences: Default::default(),
            workers: None,
            config: EngineConfig::default(),
            booting: None,
            to_app: None,
            from_app,
            out,
            thread: None,
            takes_midi: false,
            silent: false,
            windows: HashMap::new(),
            source: None,
            next_structure: 0,
            door: EngineDoor::default(),
            engine: None,
            engine_reading: None,
            leases: HashMap::new(),
        }
    }

    /// **The applications are in `project`** from now on, or from when they
    /// start.
    pub(super) fn set_project(&mut self, project: InProject) {
        if self.project == project {
            return;
        }
        self.project = project.clone();
        if self.to_app.is_some() {
            let _ = self.ask(ToApp::Project(project));
        }
    }

    /// **What the reader chose**, from now on or from when the applications
    /// start: what the next window opened starts as.
    pub(super) fn prefer(&mut self, chosen: Arc<clausters_apps::preferences::Preferences>) {
        self.preferences = chosen.clone();
        if self.to_app.is_some() {
            let _ = self.ask(ToApp::Prefer(chosen));
        }
    }

    /// What `chosen` has the engine run with.
    fn wanted(&self, chosen: &clausters_apps::preferences::Preferences) -> EngineConfig {
        let config = EngineConfig::of(chosen);
        EngineConfig {
            workers: self.workers.or(config.workers),
            ..config
        }
    }

    /// **Boots the engine again as `chosen` says** ([`FromApp::Booted`] tells
    /// how it went), or `false` where it runs so already, or is not open yet.
    /// One that could not be opened is tried again whatever is chosen.
    pub(super) fn boot(
        &mut self,
        chosen: &clausters_apps::preferences::Preferences,
    ) -> Result<bool, String> {
        let config = self.wanted(chosen);
        // the sizes chosen are those of an engine that is not open yet
        let config = match self.door.failed {
            None => config.sized_as(&self.config),
            Some(_) => config,
        };
        if self.to_app.is_none() || (config == self.config && self.door.failed.is_none()) {
            return Ok(false);
        }
        self.ask(ToApp::Boot(config.clone()))?;
        self.booting = Some(config);
        Ok(true)
    }

    /// **Looks for the devices this machine has**, on a thread of its own:
    /// [`FromApp::Devices`] says them.
    pub(super) fn find_devices(&self) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let out = self.out.clone();
            let found = clausters_core::platform::threads::spawn("audio-devices", move || {
                let (outputs, inputs) = clausters_app_engine::device::found();
                out.devices(outputs, inputs);
            });
            if let Err(e) = found {
                diag::warn!("the audio devices are not listed: {e}");
            }
        }
        #[cfg(target_arch = "wasm32")]
        super::web::apps_engine::find_devices(self.out.clone());
    }

    /// **Starts the application's thread**, which opens the engine, if it
    /// has not started: what a host does as it starts, so a client finds the
    /// engine open, and what a client's ask for the engine does in a host
    /// that waits for one.
    pub(super) fn start(&mut self) -> Result<(), String> {
        if self.to_app.is_none() {
            let make = self.make.take().ok_or("the audio editor's thread ended")?;
            self.config = self.wanted(&self.preferences);
            let config = self.config.clone();
            let (tx, thread) =
                super::audio_app::start(make, config, self.project.clone(), self.out.clone())
                    .map_err(|e| format!("no thread for the audio editor: {e}"))?;
            let _ = tx.send(ToApp::Prefer(self.preferences.clone()));
            self.to_app = Some(tx);
            self.thread = Some(thread);
        }
        Ok(())
    }

    /// **Asks the application**, its thread started on the first ask.
    pub(super) fn ask(&mut self, ask: ToApp) -> Result<(), String> {
        self.start()?;
        self.to_app
            .as_ref()
            .and_then(|tx| tx.send(ask).ok())
            .ok_or_else(|| "the audio editor's thread ended".to_string())?;
        // the thread sleeps between asks: this one wakes it
        if let Some(thread) = &self.thread {
            thread.unpark();
        }
        Ok(())
    }
}

/// **The answer about the engine**, once it is known: the segment a client
/// reaches it through and the share of its ids a client allocates from, or
/// why there is none to reach.
fn engine_answer(door: &EngineDoor) -> Option<Result<Value, (String, String)>> {
    if let Some(why) = &door.failed {
        return Some(Err((
            "command".into(),
            format!("the engine is not open: {why}"),
        )));
    }
    match door.open.as_ref()? {
        Some(shm) => {
            let share = clausters_app_engine::CLIENT_SHARE;
            Some(Ok(json!({"shm": shm, "share": [share.index, share.of]})))
        }
        None => Some(Err((
            "command".into(),
            "the engine has no segment a client reaches it through".into(),
        ))),
    }
}

/// **Where the applications' engine is served**: a segment file named for
/// this process, on the RAM-backed `/dev/shm` where there is one and in the
/// system's temporary directory otherwise, as a launched server's is. `None`
/// where shared memory does not apply.
#[cfg(not(target_arch = "wasm32"))]
pub fn engine_segment_path() -> Option<std::path::PathBuf> {
    if cfg!(windows) {
        return None;
    }
    let shm = std::path::Path::new("/dev/shm");
    let base = if shm.is_dir() {
        shm.to_path_buf()
    } else {
        std::env::temp_dir()
    };
    Some(base.join(format!("clausters_gui_{}", std::process::id())))
}

impl Host {
    /// **Opens the applications' engine now**, served at its segment, so a
    /// client finds it ([`super::GUI_ENGINE`]): what a host started on a
    /// display does as it starts. A headless host opens it at the first
    /// thing that asks for it instead, an application or a client.
    pub fn boot_engine(&mut self) {
        if let Err(e) = self.audio_host().start() {
            diag::warn!("the applications' engine was not opened: {e}");
        }
    }

    /// **The host's own link to the applications' engine**, as a client of
    /// it ([`super::ServerLink::Engine`]): its replies handed to `sink`, and
    /// the file of the engine's segment, which the host maps for its buses.
    /// Refused while the engine is not open.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn engine_link(
        &mut self,
        sink: Option<clausters_app_engine::LocalSink>,
    ) -> Result<(super::ServerLink, Option<String>), String> {
        let audio = self.audio.as_ref().ok_or("the engine is not open")?;
        let engine = audio.engine.clone().ok_or("the engine is not open")?;
        let shm = audio.door.open.clone().flatten();
        if let Some(sink) = sink
            && let Ok(mut held) = engine.lock()
        {
            held.set_local_sink(super::ENGINE_TAG, sink);
        }
        Ok((super::ServerLink::Engine(super::EngineLink { engine }), shm))
    }

    /// **Hands a packet of a client of the applications' engine to it**, the
    /// client tagged `peer` in the host's program: served on the
    /// application's thread (which opens the engine first if it has not),
    /// its replies kept for [`Self::take_engine_said`].
    pub fn engine_send(&mut self, bytes: Vec<u8>, peer: u32) -> Result<(), String> {
        self.audio_host()
            .ask(super::audio_app::ToApp::Packet { bytes, peer })
    }

    /// **Asks the applications' engine how it is**, for the status bars that
    /// speak of it ([`super::status`]).
    pub(super) fn ask_applications_engine(&mut self) {
        let ask = OscPacket::Message(super::status::server_status_ask());
        if let Some(audio) = self.audio.as_mut()
            && let Ok(bytes) = clausters_core::wire::osc::encode(&ask)
        {
            let _ = audio.ask(ToApp::Packet {
                bytes,
                peer: BARS_TAG,
            });
        }
    }

    /// **The applications' engine answered the bars** (`bytes`, its reply to
    /// [`Self::ask_applications_engine`]): the ones that speak of it are
    /// drawn again where that moved.
    fn bars_heard(&mut self, bytes: &[u8]) {
        let Ok(OscPacket::Message(said)) = clausters_core::wire::osc::decode_packet(bytes) else {
            return;
        };
        if said.addr != "/server_status.reply" {
            return;
        }
        let moved = self.heard_server(super::status::Player::Applications, &said.args);
        (self.pending_effects).extend(moved.into_iter().map(|(def_id, whole)| {
            if whole {
                HostEffect::Redraw(def_id)
            } else {
                HostEffect::RedrawLive(def_id)
            }
        }));
    }

    /// **Hands samples a client decoded to the applications' engine**, to be
    /// installed as buffer `index` (interleaved, `channels` wide, at
    /// `rate`), answered under `token` through [`Self::take_engine_said`].
    pub fn engine_samples(
        &mut self,
        token: u64,
        index: usize,
        channels: usize,
        rate: f64,
        samples: Vec<f32>,
    ) -> Result<(), String> {
        self.audio_host().ask(super::audio_app::ToApp::Samples {
            token,
            index,
            channels,
            rate,
            samples,
        })
    }

    /// **What the applications' engine said to the host's program's
    /// clients** since it last asked ([`EngineSaid`]).
    pub fn take_engine_said(&mut self) -> Vec<EngineSaid> {
        std::mem::take(&mut self.engine_said)
    }

    /// **The applications' engine's sample clock**, once it is open: what a
    /// client in the host's program reads its clock from.
    pub fn engine_clock(&self) -> Option<u64> {
        let audio = self.audio.as_ref()?;
        audio
            .engine_reading
            .as_ref()
            .map(clausters_app_engine::EngineReading::current_samples)
    }

    /// **Answers every client waiting for the engine**, now that it is open
    /// or could not be.
    fn answer_engine_waiting(&mut self) {
        let Some(audio) = self.audio.as_mut() else {
            return;
        };
        let answer = engine_answer(&audio.door);
        let Some(answer) = answer else {
            return;
        };
        for (to, seq) in std::mem::take(&mut audio.door.waiting) {
            let msg = super::apps::app_reply(seq, answer.clone());
            self.pending_effects.push(HostEffect::Send { to, msg });
        }
    }

    /// `/gui_engine <seq>` ([`super::GUI_ENGINE`]): the applications'
    /// engine, as a client reaches it -- opened first in a host that waits
    /// for one.
    pub(super) fn on_engine(
        &mut self,
        args: &[OscType],
        from: ClientId,
        effects: &mut Vec<HostEffect>,
    ) {
        let Some(seq) = super::protocol::int_arg(args, 0) else {
            return diag::warn!("{from}: {} needs a seq", super::GUI_ENGINE);
        };
        let audio = self.audio_host();
        if let Some(answer) = engine_answer(&audio.door) {
            return effects.push(HostEffect::Reply(super::apps::app_reply(seq, answer)));
        }
        audio.door.waiting.push((from, seq));
        if let Err(e) = audio.start() {
            audio.door.failed = Some(e);
            self.answer_engine_waiting();
        }
    }

    /// **Whether an application of this host's hears or records the MIDI
    /// input**, whose messages the front hands over while one does.
    #[must_use]
    pub fn applications_take_midi(&self) -> bool {
        self.audio.as_ref().is_some_and(|audio| audio.takes_midi)
    }

    /// **A message of the MIDI input, handed to the applications** where one
    /// takes them: `bytes` as they came in at `from`, at the Unix second
    /// `came`.
    pub fn midi_to_applications(&mut self, from: &str, bytes: &[u8], came: f64) {
        if self.applications_take_midi() {
            let bytes = bytes.to_vec();
            // a thread that ended says so wherever its windows are asked
            let from = from.to_string();
            let _ = self.audio_host().ask(ToApp::Midi { from, bytes, came });
        }
    }

    /// **What wakes this host's loop when an application it holds has said
    /// something, or a device has**: for a thread of the front's to call.
    pub fn app_waker(&self) -> impl Fn() + Send + Sync + 'static {
        let slot = self.app_front.clone();
        move || slot.wake()
    }

    /// **What wakes this host's loop when an application it holds has said
    /// something**: the front's, set before the first application opens.
    pub fn set_app_wake(&mut self, wake: Wake) {
        // set once, and seen by an application opened before it; what that one
        // said to nobody is read on a turn as soon as there is one
        if self.app_front.set_wake(wake) && self.audio.is_some() {
            self.app_front.wake();
        }
    }

    /// **What sends an application's MIDI out**: the front's, which holds the
    /// ports. Set once.
    pub fn set_midi_sender(&mut self, send: super::audio_app::MidiSender) {
        self.app_front.set_midi(send);
    }

    /// **Holds `engine` as the audio editor's**, for a caller that brings its
    /// own (a test driving it block by block); [`Host::open_audio`] opens one
    /// on the machine's output otherwise.
    pub fn hold_audio_engine(&mut self, engine: Arc<Mutex<AppEngine>>) {
        let make = Box::new(move |_: &EngineConfig| Ok(Arc::clone(&engine)));
        let mut audio = AudioHost::new(make, self.app_front.clone());
        audio.set_project(self.in_project());
        audio.preferences = self.preferences.chosen();
        self.audio = Some(audio);
    }

    /// The audio editor's application, made on the first open: its engine
    /// on the machine's output, or in a page on the page's.
    pub(super) fn audio_host(&mut self) -> &mut AudioHost {
        let front = self.app_front.clone();
        let project = self.in_project();
        let preferences = self.preferences.chosen();
        let workers = self.engine_workers;
        self.audio.get_or_insert_with(|| {
            let mut audio = AudioHost::new(
                Box::new(move |config: &EngineConfig| {
                    #[cfg(not(target_arch = "wasm32"))]
                    let engine = AppEngine::open_at(engine_segment_path().as_deref(), config);
                    #[cfg(target_arch = "wasm32")]
                    let engine = super::web::apps_engine::open(config);
                    engine.map(|engine| Arc::new(Mutex::new(engine)))
                }),
                front,
            );
            audio.set_project(project);
            audio.preferences = preferences;
            audio.workers = workers;
            audio
        })
    }

    /// **Opens the audio editor** in a window of its own, over the sound file
    /// at `path` or over none, and answers the window's id. The engine is
    /// opened on the machine's output the first time, unless one is held.
    /// The window is drawn once the application has opened the file, on a
    /// later tick; a file it cannot open is said then.
    pub fn open_audio(&mut self, path: Option<&str>, title: &str) -> Result<i32, String> {
        self.open_audio_for(path, title, None)
    }

    /// [`Host::open_audio`] answered to `reply` once it opened, or failed: a
    /// client of the door is answered with the window, and told
    /// [`GUI_CLOSED`] when it goes.
    pub(super) fn open_audio_for(
        &mut self,
        path: Option<&str>,
        title: &str,
        reply: Option<Reply>,
    ) -> Result<i32, String> {
        self.open_app_for(AppKind::Audio, path, title, reply)
    }

    /// **Opens the multitrack editor** in a window of its own, over the
    /// multitrack at `path` or over none, and answers the
    /// window's id: its multitrack is opened, its takes' peaks read or
    /// measured, and its tracks sounded on the application's engine.
    pub fn open_multitrack(&mut self, path: Option<&str>, title: &str) -> Result<i32, String> {
        self.open_app_for(AppKind::Multitrack, path, title, None)
    }

    /// [`Host::open_multitrack`] as a host started over one opens it
    /// (`--multitrack [file]`, `--save-to`): the one at `path` saves to
    /// `save_to` and nowhere without one, since overwriting the file it
    /// opened is a decision; a window opened over none saves its first
    /// multitrack to `save_to`, or asks where.
    pub fn open_multitrack_saving_to(
        &mut self,
        path: Option<&str>,
        save_to: Option<&str>,
        title: &str,
    ) -> Result<i32, String> {
        let save_to = match (path, save_to) {
            (_, Some(to)) => Some(Some(to.to_string())),
            (Some(_), None) => Some(None),
            (None, None) => None,
        };
        self.open_app_saving(AppKind::Multitrack, path, None, title, None, save_to)
    }

    /// **The score editor opened for a client or by this host**, in a window
    /// of its own, over the file at `path`, the MEI `mei`, or a blank page.
    #[cfg(feature = "notation")]
    pub(super) fn open_app_score_for(
        &mut self,
        path: Option<&str>,
        mei: Option<String>,
        over: Option<i32>,
        request: Value,
        title: &str,
        reply: Option<Reply>,
    ) -> Result<i32, String> {
        self.open_app_saving(
            AppKind::Score,
            path,
            Some(super::audio_app::AppData::Score { mei, over, request }),
            title,
            reply,
            None,
        )
    }

    /// **The score editor over the file at `path`, for this host alone**: what
    /// `--score` opens. Its Save writes to `save_to`, and asks where without it.
    #[cfg(feature = "notation")]
    pub fn open_score_saving_to(
        &mut self,
        path: Option<&str>,
        save_to: Option<&str>,
        title: &str,
    ) -> Result<i32, String> {
        self.open_app_saving(
            AppKind::Score,
            path,
            Some(super::audio_app::AppData::Score {
                mei: None,
                over: None,
                request: json!({}),
            }),
            title,
            None,
            Some(save_to.map(str::to_string)),
        )
    }

    /// **A roll opened over a sequence**: the one the file at `path` holds,
    /// the one handed over in `request` or the one window `over` shows,
    /// answered to `reply` once it opened.
    pub(super) fn open_app_notes_for(
        &mut self,
        path: Option<&str>,
        over: Option<i32>,
        request: Value,
        title: &str,
        reply: Option<Reply>,
    ) -> Result<i32, String> {
        self.open_app_saving(
            AppKind::Notes,
            path,
            Some(super::audio_app::AppData::Notes { over, request }),
            title,
            reply,
            None,
        )
    }

    /// **The roll over the file at `path`, for this host alone**: what
    /// `--roll` opens. A MIDI file and a sequence's own are read as the
    /// sequence they hold, and a
    /// score (MEI, MusicXML, ABC -- what the engraver reads) as the sequence
    /// it plays as, as the roll's own File > Open reads one
    /// (`clausters_apps::notes::file::read`); with no file the roll opens
    /// over an empty MIDI 1.0 sequence, as every roll opened over nothing does. Its Save writes to `save_to`, and
    /// asks where without it, so the file opened is not written over unasked.
    pub fn open_roll_file(
        &mut self,
        path: Option<&str>,
        save_to: Option<&str>,
        title: &str,
    ) -> Result<i32, String> {
        self.open_app_saving(
            AppKind::Notes,
            path,
            Some(super::audio_app::AppData::Notes {
                over: None,
                request: json!({}),
            }),
            title,
            None,
            Some(save_to.map(str::to_string)),
        )
    }

    /// An application of `kind` opened in a window of its own, answered to
    /// `reply` once it opened, or failed.
    pub(super) fn open_app_for(
        &mut self,
        kind: AppKind,
        path: Option<&str>,
        title: &str,
        reply: Option<Reply>,
    ) -> Result<i32, String> {
        self.open_app_saving(kind, path, None, title, reply, None)
    }

    /// **The multitrack opened over `multitrack`**, the document's JSON, as
    /// an untitled multitrack: no file behind it, its first save naming one.
    #[cfg(test)]
    pub(super) fn open_multitrack_over(
        &mut self,
        multitrack: Value,
        title: &str,
        reply: Option<Reply>,
    ) -> Result<i32, String> {
        self.open_app_saving(
            AppKind::Multitrack,
            None,
            Some(super::audio_app::AppData::Contents(multitrack)),
            title,
            reply,
            None,
        )
    }

    fn open_app_saving(
        &mut self,
        kind: AppKind,
        path: Option<&str>,
        data: Option<super::audio_app::AppData>,
        title: &str,
        reply: Option<Reply>,
        save_to: Option<Option<String>>,
    ) -> Result<i32, String> {
        self.open_app_dressed(kind, path, data, title, reply, save_to, true)
    }

    /// [`Host::open_app_saving`], with the application's chrome or with
    /// none (`chrome`): with none the window is its view alone, a panel
    /// among others in a dock rather than a page of its own. A score and a
    /// roll say it in their request instead.
    #[allow(clippy::too_many_arguments)] // one opening: what, over what, how
    pub(super) fn open_app_dressed(
        &mut self,
        kind: AppKind,
        path: Option<&str>,
        data: Option<super::audio_app::AppData>,
        title: &str,
        reply: Option<Reply>,
        save_to: Option<Option<String>>,
        chrome: bool,
    ) -> Result<i32, String> {
        // as another program may have left them since
        self.read_preferences();
        let structure = {
            let audio = self.audio_host();
            audio.next_structure += 1;
            audio.next_structure
        };
        let def_id = self
            .own_widget(structure, AUDIO, "window")
            .ok_or("out of widget ids for the audio editor")?;
        let opener = match &reply {
            Some(Reply::Client(to, ..)) => Some(*to),
            _ => None,
        };
        let audio = self.audio_host();
        audio.windows.insert(
            def_id,
            AudioWindow {
                kind,
                structure,
                title: title.to_string(),
                takes: Vec::new(),
                marks: None,
                opener,
                asked_in: None,
                last: None,
                released: false,
                left: false,
            },
        );
        let asked = audio.ask(ToApp::Open {
            save_to,
            chrome,
            def_id,
            kind,
            key: format!("audio:{structure}"),
            title: title.to_string(),
            path: path.map(str::to_string),
            data,
            reply,
        });
        if let Err(e) = asked {
            audio.windows.remove(&def_id);
            return Err(e);
        }
        Ok(def_id)
    }

    /// **The roll over box of notes `source` of multitrack window
    /// `parent`**, in a window of its own that goes when the multitrack's
    /// does; one already open goes to the box `region`. A client that asked for it
    /// (`reply`) is answered with the window, as an opener is, and hears it
    /// close when nobody else opened it.
    fn open_roll_of(
        &mut self,
        parent: i32,
        source: u64,
        region: Option<String>,
        reply: Option<Reply>,
    ) {
        let (kind, title) = (AppKind::Roll { source, parent }, format!("notes {source}"));
        let owned = self.owns_audio(parent);
        let open = self.audio.as_mut().and_then(|audio| {
            audio
                .windows
                .iter_mut()
                .find(|(_, w)| w.kind == kind)
                .map(|(id, w)| (*id, w))
        });
        let answered = match open {
            Some((def_id, window)) => {
                if let Some(Reply::Client(to, ..)) = &reply {
                    window.opener.get_or_insert(*to);
                }
                Ok(json!({ "window": def_id }))
            }
            None if !owned => Err((
                "runtime".to_string(),
                "the multitrack's window is gone".to_string(),
            )),
            None => {
                return match self.open_app_for(kind, None, &title, reply) {
                    Ok(def_id) => {
                        self.depend(def_id, parent);
                        self.box_shown(def_id, region);
                    }
                    Err(why) => diag::warn!("roll: {why}"),
                };
            }
        };
        if let Some(window) = answered.as_ref().ok().and_then(|a| a["window"].as_i64()) {
            self.box_shown(window as i32, region);
        }
        match reply {
            Some(Reply::Client(to, seq, _)) => {
                let msg = super::apps::app_reply(seq, answered);
                self.pending_effects.push(HostEffect::Send { to, msg });
            }
            #[cfg(test)]
            Some(Reply::Local(tx)) => {
                let _ = tx.send(answered);
            }
            None => {}
        }
    }

    /// The roll in window `def_id` is of the box `region`.
    fn box_shown(&mut self, def_id: i32, region: Option<String>) {
        if let Some(audio) = self.audio.as_mut() {
            let _ = audio.ask(ToApp::Box { def_id, region });
        }
    }

    /// **The id of the widget window `def_id` numbers `role`**, for a test
    /// outside this module that drives one of an application's widgets.
    #[cfg(all(test, feature = "score"))]
    pub(crate) fn app_widget(&self, def_id: i32, role: &str) -> Option<i32> {
        let structure = self.audio.as_ref()?.windows.get(&def_id)?.structure;
        self.own_widget_id(structure, AUDIO, role)
    }

    /// **Asks window `def_id`'s editor `call`** from this process, answered
    /// on the channel this returns: a member's verb, a query or an action, as
    /// the door's [`GUI_APP_CALL`] takes them.
    #[cfg(test)]
    pub(crate) fn ask_audio(
        &mut self,
        def_id: i32,
        call: Value,
    ) -> Receiver<Result<Value, (String, String)>> {
        let (tx, rx) = channel();
        let _ = self.audio_host().ask(ToApp::Call {
            def_id,
            call,
            reply: Reply::Local(tx),
        });
        rx
    }

    /// **Whether this host owns an audio editor's window**, open or still
    /// opening: a host started over one (`--audio`) is that application, and
    /// closing its last window ends it. A page is never started over one.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn owns_an_application(&self) -> bool {
        self.audio
            .as_ref()
            .is_some_and(|audio| !audio.windows.is_empty())
    }

    /// **The person closed window `def_id`**, which asked its owner nothing
    /// first (no `ask_close`: a window whose work a client keeps, or one
    /// with no form to ask in):
    /// when an application holds it, the application is told, lets it go,
    /// and its opener hears what it left. A front calls this for every
    /// window it closes on the person's word.
    pub fn closed_by_user(&mut self, def_id: i32) {
        if self.owns_audio(def_id) {
            let _ = self.audio_host().ask(ToApp::Closed { def_id });
        }
    }

    /// **Opens application `app` over the file at `path`**, named by the
    /// file, as the host's own: what a file handed to an application and a
    /// project's window opened again both do.
    pub(super) fn open_app_at(&mut self, app: &str, path: &str) -> Result<i32, String> {
        let name = path.rsplit(['/', '\\']).next().unwrap_or(path).to_string();
        match app {
            "audio" => self.open_audio(Some(path), &name),
            "multitrack" => self.open_multitrack(Some(path), &name),
            "notes" => self.open_app_notes_for(Some(path), None, json!({}), &name, None),
            #[cfg(feature = "notation")]
            "score" => self.open_app_score_for(Some(path), None, None, json!({}), &name, None),
            _ => Err(format!("this host opens no {app} window")),
        }
    }

    /// **What a program that is gone left unsaved, opened again** in a window
    /// of its application's ([`super::recovery`]), from the folder it was
    /// left in.
    pub(super) fn open_kept(
        &mut self,
        kept: Value,
        folder: super::workspace::Workspace,
    ) -> Result<i32, String> {
        use clausters_apps::recovery::{App, Kept};
        let kept: Kept = serde_json::from_value(kept).map_err(|e| e.to_string())?;
        let kind = match kept.app {
            App::Audio => AppKind::Audio,
            App::Multitrack => AppKind::Multitrack,
            App::Notes => AppKind::Notes,
            #[cfg(feature = "notation")]
            App::Score => AppKind::Score,
            #[cfg(not(feature = "notation"))]
            App::Score => return Err("this host opens no score".into()),
        };
        let title = kept.title.clone();
        let kept = Box::new(kept);
        let data = super::audio_app::AppData::Kept { kept, folder };
        let window = self.open_app_saving(kind, None, Some(data), &title, None, None)?;
        self.app_window_mut(window, |held| held.left = true);
        Ok(window)
    }

    /// Application window `window` changed by `with`, where there is one.
    fn app_window_mut(&mut self, window: i32, with: impl FnOnce(&mut AudioWindow)) {
        if let Some(held) = (self.audio.as_mut()).and_then(|a| a.windows.get_mut(&window)) {
            with(held);
        }
    }

    /// **The applications write down what they would lose**, or keep nothing
    /// of it any longer.
    pub(super) fn apps_keep(&mut self, on: bool) {
        if let Some(audio) = self.audio.as_mut().filter(|a| a.to_app.is_some()) {
            let _ = audio.ask(ToApp::Keep { on });
        }
    }

    /// **The windows over a project's files**, in the order they opened: an
    /// application's, but not a roll over a multitrack's box, which its
    /// multitrack opens.
    pub(super) fn project_windows(&self) -> Vec<i32> {
        let mut windows: Vec<i32> = self
            .audio
            .iter()
            .flat_map(|audio| audio.windows.iter())
            .filter(|(_, window)| !matches!(window.kind, AppKind::Roll { .. }))
            .map(|(id, _)| *id)
            .collect();
        windows.sort_unstable();
        windows
    }

    /// Which application window `def_id` is, by its name.
    pub(super) fn app_of(&self, def_id: i32) -> Option<&'static str> {
        let window = self.audio.as_ref()?.windows.get(&def_id)?;
        Some(app_name(window.kind))
    }

    /// **What became of the audio device, in every window the applications
    /// hold**: news where another plays, and a refusal where there is none.
    fn device_said(&mut self, open: bool, what: &str) {
        if let Some(audio) = self.audio.as_mut() {
            audio.silent = !open;
        }
        let mut fx = Vec::new();
        for window in self.audio_windows() {
            let line = match open {
                true => status::Line::of_owner(what),
                false => status::Line::of_reason(None, what),
            };
            self.say_late(window, line, &mut fx);
        }
        self.pending_effects.extend(fx);
    }

    /// The machine was found to have `outputs`: an engine left with no device
    /// is opened again on what there is.
    fn silent_no_more(&mut self, outputs: &[String]) {
        if let Some(audio) = self.audio.as_mut()
            && (audio.silent || audio.door.failed.is_some())
            && audio.booting.is_none()
            && !outputs.is_empty()
            && audio.ask(ToApp::Boot(audio.config.clone())).is_ok()
        {
            audio.booting = Some(audio.config.clone());
        }
    }

    /// The windows the applications hold, in the order they opened.
    pub(super) fn audio_windows(&self) -> Vec<i32> {
        let mut windows: Vec<i32> = self
            .audio
            .iter()
            .flat_map(|audio| audio.windows.keys().copied())
            .collect();
        windows.sort_unstable();
        windows
    }

    /// Whether window `def_id` is an audio editor this host owns.
    pub(crate) fn owns_audio(&self, def_id: i32) -> bool {
        self.audio
            .as_ref()
            .is_some_and(|audio| audio.windows.contains_key(&def_id))
    }

    /// **A gesture on an audio editor's window**, handed to its application.
    pub(super) fn answer_audio(&mut self, def_id: i32, message: &OscMessage) -> bool {
        // what a later value of the same parameter makes moot in the queue
        let about = match message.args.get(1) {
            Some(OscType::Int(seq)) => self.outbox.borrow().about(*seq),
            _ => Waiting::Act(None),
        };
        let args: Vec<Value> = message.args.iter().map(document::atom).collect();
        let addr = message.addr.clone();
        self.audio_host()
            .ask(ToApp::Event {
                def_id,
                addr,
                args,
                about,
            })
            .is_ok()
    }

    /// **One call of a client to window `def_id`'s editor**
    /// ([`GUI_APP_CALL`]), answered when the application has done it.
    pub(super) fn call_app_audio(
        &mut self,
        seq: i32,
        def_id: i32,
        call: &Value,
        from: ClientId,
        effects: &mut Vec<HostEffect>,
    ) {
        // **What the hand holds is read after the turns before it**: a verb
        // the application answers with a selection (a roll's selection by
        // pitch) corrects it from the application's thread, so the question
        // goes round that thread and is answered when it is back.
        if call["query"] == "selected" && self.multitrack_marks_held(def_id) {
            let step = super::scripted::Step::Ask {
                call: call.clone(),
                from,
                seq,
            };
            return self.script(def_id, step, effects);
        }
        if let Some(answer) = self.multitrack_marks(def_id, call, effects) {
            return effects.push(HostEffect::Reply(super::apps::app_reply(seq, Ok(answer))));
        }
        let asked = self.audio_host().ask(ToApp::Call {
            def_id,
            call: call.clone(),
            reply: Reply::Client(from, seq, false),
        });
        if let Err(e) = asked {
            effects.push(HostEffect::Reply(super::apps::app_reply(
                seq,
                Err(("runtime".into(), e)),
            )));
        }
    }

    /// **The audio editor's turn on this host's tick**: everything its
    /// application said since the last one, carried out.
    pub fn tick_audio(&mut self) {
        let Some(audio) = self.audio.as_mut() else {
            return;
        };
        let said: Vec<FromApp> = audio.from_app.try_iter().collect();
        let moved = said.iter().any(|one| {
            matches!(
                one,
                FromApp::Ran { .. }
                    | FromApp::Moved { .. }
                    | FromApp::Changed { .. }
                    | FromApp::Unsaved(_)
            )
        });
        for one in said {
            match one {
                FromApp::Lists(lists) => super::disk::receive(lists),
                FromApp::Unsaved(work) => {
                    let work = work
                        .into_iter()
                        .map(|doc| super::quit::Unsaved {
                            holder: super::quit::Holder::Application,
                            window: Some(doc.window),
                            file: doc.file,
                            title: doc.title,
                        })
                        .collect();
                    let mut fx = Vec::new();
                    self.unsaved_said(work, &mut fx);
                    self.pending_effects.extend(fx);
                }
                FromApp::TakesMidi(takes) => {
                    if let Some(audio) = self.audio.as_mut() {
                        audio.takes_midi = takes;
                    }
                }
                FromApp::Saved(saved) => {
                    let mut fx = Vec::new();
                    self.application_saved(saved, &mut fx);
                    self.pending_effects.extend(fx);
                }
                FromApp::Engine {
                    reading,
                    shm,
                    engine,
                } => {
                    if let Some(audio) = self.audio.as_mut() {
                        audio.engine_reading = Some(reading.clone());
                        let source: Arc<dyn BusSource> = Arc::new(EngineSource(reading));
                        // the windows open read the engine booted again
                        for own in self.window_sources.values_mut() {
                            *own = Arc::clone(&source);
                        }
                        audio.source = Some(source);
                        audio.door.open = Some(shm);
                        audio.door.failed = None;
                        audio.engine = Some(engine);
                    }
                    self.answer_engine_waiting();
                }
                FromApp::Booted(taken) => {
                    if let Some(audio) = self.audio.as_mut()
                        && let Some(config) = audio.booting.take()
                        && taken.is_ok()
                    {
                        audio.config = config;
                    }
                    self.booted(taken);
                }
                FromApp::Device { open, what } => self.device_said(open, &what),
                FromApp::Devices { outputs, inputs } => {
                    self.devices_found(&outputs, &inputs);
                    self.silent_no_more(&outputs);
                }
                FromApp::EngineReply {
                    peer: BARS_TAG,
                    bytes,
                } => self.bars_heard(&bytes),
                FromApp::EngineReply { peer, bytes } => {
                    self.engine_said.push(EngineSaid::Reply { peer, bytes });
                }
                FromApp::Heard(heard) => self.file_dialog_heard(&heard),
                FromApp::SamplesLoaded { token, result } => {
                    self.engine_said.push(EngineSaid::Samples { token, result });
                }
                FromApp::NoEngine(why) => {
                    if let Some(audio) = self.audio.as_mut() {
                        audio.door.failed = Some(why);
                    }
                    self.answer_engine_waiting();
                }
                FromApp::Opened {
                    def_id,
                    outcome,
                    reply,
                } => self.opened_audio(def_id, outcome, reply),
                FromApp::Ran {
                    def_id,
                    effects,
                    actions,
                    end,
                    say,
                } => {
                    if !self.owns_audio(def_id) {
                        continue;
                    }
                    // **What failed is said in the window**, a render's above
                    // all, which ends where nobody is looking at a log
                    if say && let Some(Err(raised)) = &end {
                        diag::warn!("audio: {}", raised.message);
                        let line = status::Line::of_reason(None, &raised.message);
                        let mut drawn = Vec::new();
                        self.say_late(def_id, line, &mut drawn);
                        self.pending_effects.extend(drawn);
                    }
                    self.perform_audio(def_id, effects, actions);
                }
                FromApp::After {
                    def_id,
                    call,
                    to,
                    seq,
                } => {
                    // a step of a script, performed and taken in
                    if call["settled"] == true {
                        self.script_answered(def_id);
                        continue;
                    }
                    if call["opened"].is_i64() {
                        let msg = super::apps::app_reply(seq, Ok(json!({ "window": def_id })));
                        self.pending_effects.push(HostEffect::Send { to, msg });
                        continue;
                    }
                    if let Some(id) = call["info"].as_i64() {
                        let msg = self.info_of(id as i32, to);
                        self.pending_effects.push(HostEffect::Send { to, msg });
                        self.script_answered(def_id);
                        continue;
                    }
                    let mut fx = Vec::new();
                    let answer = self
                        .multitrack_marks(def_id, &call, &mut fx)
                        .ok_or_else(|| {
                            (
                                "runtime".to_string(),
                                format!("window {def_id} holds nothing to mark"),
                            )
                        });
                    self.pending_effects.extend(fx);
                    let msg = super::apps::app_reply(seq, answer);
                    self.pending_effects.push(HostEffect::Send { to, msg });
                    self.script_answered(def_id);
                }
                FromApp::Reply { to, seq, answer } => {
                    let msg = super::apps::app_reply(seq, answer);
                    self.pending_effects.push(HostEffect::Send { to, msg });
                }
                FromApp::Held {
                    def_id,
                    window,
                    path,
                    adopt,
                    reply,
                } => self.held_audio(def_id, window, &path, adopt, reply),
                FromApp::Roll {
                    parent,
                    source,
                    region,
                    reply,
                } => self.open_roll_of(parent, source, region, reply),
                FromApp::Converted { sequence, title } => {
                    // in no file, and nobody else holds it
                    let request = json!({ "sequence": sequence, "unsaved": true });
                    if let Err(why) = self.open_app_notes_for(None, None, request, &title, None) {
                        diag::warn!("the conversion's roll did not open: {why}");
                    }
                }
                FromApp::Changed { def_id, version } => self.changed_audio(def_id, version),
                FromApp::Preferred(chosen) => {
                    if let Err(e) = self.set_preferences(&chosen) {
                        diag::warn!("preferences: {e}");
                    }
                }
                FromApp::Moved { version } => {
                    self.outbox.borrow_mut().moved(ack::Owner::Apps, version)
                }
                FromApp::Used(path) => self.used(&path, false),
                FromApp::Open { from, app, path } => match self.open_app_at(&app, &path) {
                    Ok(window) => {
                        let audio = self.audio.as_mut();
                        if let Some(window) = audio.and_then(|a| a.windows.get_mut(&window)) {
                            window.asked_in = Some(from);
                        }
                    }
                    Err(why) => self.did_not_open(Some(from), &why),
                },
            }
        }
        if moved && self.apps_would_lose() {
            self.keep_soon();
        }
    }

    /// **A document nobody waits on did not open**, for `why`: said in the
    /// window it was asked in, and logged where there is none.
    fn did_not_open(&mut self, asked_in: Option<i32>, why: &str) {
        match asked_in {
            Some(window) => {
                let mut effects = Vec::new();
                self.say_late(window, status::Line::of_reason(None, why), &mut effects);
                self.pending_effects.extend(effects);
            }
            None => diag::warn!("audio: {why}"),
        }
    }

    /// **Window `def_id`'s editor opened**, or did not: its widgets
    /// numbered and handed over, its meters and its play cursor set to read
    /// the engine, and whoever opened it answered.
    fn opened_audio(
        &mut self,
        def_id: i32,
        outcome: Result<Vec<String>, String>,
        reply: Option<Reply>,
    ) {
        // whoever opened it, answered once the window is there (below)
        let opener = match &reply {
            Some(Reply::Client(to, seq, _)) => Some((*to, *seq)),
            _ => None,
        };
        let asked_in = (self.audio.as_ref())
            .and_then(|audio| audio.windows.get(&def_id))
            .and_then(|window| window.asked_in);
        let answer = |host: &mut Host, answer: Result<Value, (String, String)>| match reply {
            Some(Reply::Client(to, seq, _)) => {
                let msg = super::apps::app_reply(seq, answer);
                host.pending_effects.push(HostEffect::Send { to, msg });
            }
            #[cfg(test)]
            Some(Reply::Local(tx)) => {
                let _ = tx.send(answer);
            }
            None => {
                if let Err((_, why)) = answer {
                    host.did_not_open(asked_in, &why);
                }
            }
        };
        let dialogs = match outcome {
            Ok(opened) => opened,
            Err(why) => {
                if let Some(audio) = self.audio.as_mut() {
                    audio.windows.remove(&def_id);
                }
                return answer(self, Err(("value".into(), why)));
            }
        };
        let Some((structure, title, kind)) = self
            .audio
            .as_ref()
            .and_then(|a| a.windows.get(&def_id))
            .map(|w| (w.structure, w.title.clone(), w.kind))
        else {
            return;
        };
        let mut ids = serde_json::Map::new();
        let mut widgets = Vec::new();
        let roles = match kind {
            AppKind::Audio => ROLES,
            AppKind::Multitrack => super::audio_app::MULTITRACK_ROLES,
            AppKind::Roll { .. } | AppKind::Notes => &["widget"],
            #[cfg(feature = "notation")]
            AppKind::Score => super::audio_app::SCORE_ROLES,
        };
        for role in roles.iter().map(|r| (*r).to_string()) {
            let Some(id) = self.own_widget(structure, AUDIO, &role) else {
                return answer(self, Err(("runtime".into(), "out of widget ids".into())));
            };
            ids.insert(role, json!(id));
            widgets.push(id);
        }
        // the widgets the application named: a dialog's, or -- where it says
        // which, as a score does -- a tool's or a palette entry's
        let (mut dialog_ids, mut tool_ids, mut palette_ids) = (
            serde_json::Map::new(),
            serde_json::Map::new(),
            serde_json::Map::new(),
        );
        for name in dialogs {
            let (group, plain) = match name.split_once(':') {
                Some((group @ ("tool" | "palette" | "dialog"), plain))
                    if !matches!(kind, AppKind::Multitrack | AppKind::Audio) =>
                {
                    (group, plain.to_string())
                }
                _ => ("dialog", name),
            };
            let Some(id) = self.own_widget(structure, AUDIO, &format!("{group}:{plain}")) else {
                return answer(self, Err(("runtime".into(), "out of widget ids".into())));
            };
            match group {
                "tool" => tool_ids.insert(plain, json!(id)),
                "palette" => palette_ids.insert(plain, json!(id)),
                _ => dialog_ids.insert(plain, json!(id)),
            };
            widgets.push(id);
        }
        ids.insert("dialogs".into(), Value::Object(dialog_ids));
        ids.insert("tools".into(), Value::Object(tool_ids));
        ids.insert("palettes".into(), Value::Object(palette_ids));
        let takes = match kind {
            AppKind::Audio => vec![
                ids["widget"].as_i64().unwrap_or(0) as i32,
                ids["lane"].as_i64().unwrap_or(0) as i32,
            ],
            _ => Vec::new(),
        };
        let Some(audio) = self.audio.as_mut() else {
            return;
        };
        if let Some(window) = audio.windows.get_mut(&def_id) {
            window.takes = takes;
            window.marks = matches!(
                kind,
                AppKind::Multitrack | AppKind::Notes | AppKind::Roll { .. }
            )
            .then(|| ids["widget"].as_i64().map(|id| id as i32))
            .flatten();
        }
        let source = audio.source.clone();
        let _ = audio.ask(ToApp::Bind {
            def_id,
            ids: Value::Object(ids),
            widgets,
            title,
        });
        if let Some(source) = source {
            self.window_sources.insert(def_id, source);
            self.sync_subscriptions();
        }
        diag::info!("audio: opened window {def_id}");
        let mut left = false;
        self.app_window_mut(def_id, |held| left = held.left);
        if left {
            let says = "Opened again with the changes the last run did not save";
            let mut drawn = Vec::new();
            self.say_late(
                def_id,
                status::Line::of_note("open", says.into()),
                &mut drawn,
            );
            self.pending_effects.extend(drawn);
        }
        // **the opener is answered once the window is there and its file
        // open**: the application publishes it in answer to the binding, so
        // the answer goes round its thread behind that, where it waits for
        // the open's work, and a script's next step finds the window and
        // acts on the file
        if let Some((to, seq)) = opener
            && let Some(audio) = self.audio.as_mut()
            && audio
                .ask(ToApp::After {
                    def_id,
                    call: json!({ "opened": def_id }),
                    to,
                    seq,
                })
                .is_ok()
        {
            return;
        }
        answer(self, Ok(json!({"window": def_id})));
    }

    /// The widget of an application's window its position cursor is drawn on:
    /// what it shows its document in.
    fn draws_cursor(&self, def_id: i32) -> Option<i32> {
        let structure = self.audio.as_ref()?.windows.get(&def_id)?.structure;
        self.own_widget_id(structure, AUDIO, "widget")
    }

    /// **What a run left the window**, carried out on it.
    fn perform_audio(&mut self, def_id: i32, effects: Vec<Value>, actions: Option<Value>) {
        // what the run sent the engine is taken at its next block
        self.settle_window(def_id);
        let mut fx = Vec::new();
        for effect in effects {
            match effect["kind"].as_str().unwrap_or_default() {
                "echo" => {
                    if let Ok(answer) = serde_json::from_value::<Answer>(effect["answer"].clone()) {
                        self.tell(answer);
                    }
                }
                "set" => {
                    if let (Some(widget), Value::Object(props)) =
                        (effect["widget"].as_i64(), effect["props"].clone())
                    {
                        self.set_props(widget as i32, props.into_iter().collect(), &mut fx);
                    }
                }
                "publish" => self.publish_audio(def_id, effect["def"].clone()),
                // **the play cursor is the editor's transport's position**
                "transport" => {
                    if let Some(transport) = effect["transport"].as_u64() {
                        let clock = world::HeadClock::Transport(transport as usize);
                        self.set_head_clock_of(def_id, clock);
                    }
                }
                // **the position cursor, put by the owner**: a script's
                // locate, a page's way to its start. It is the window's own
                // mark on a time axis, and the front brings it into view
                "placed" => {
                    if let (Some(at), Some(id)) = (effect["at"].as_f64(), self.draws_cursor(def_id))
                    {
                        let rate = self.timeline_key(id).and_then(|k| self.timelines().rate(k));
                        if let Some(rate) = rate {
                            let units = json!((at * rate).round());
                            self.set_props(id, vec![("cursor".into(), units)], &mut fx);
                        }
                        fx.push(HostEffect::ShowPlaced {
                            window: def_id,
                            id,
                            secs: at,
                        });
                    }
                }
                "looping" => {
                    if let Some(widget) = self.audio_takes(def_id).first() {
                        let on = i32::from(effect["on"] == true);
                        self.set_props(*widget, vec![("looping".into(), json!(on))], &mut fx);
                    }
                }
                // every widget drawn again from the editor, after a history
                // step
                "resync" => {
                    for pair in effect["props"].as_array().into_iter().flatten() {
                        if let (Some(widget), Value::Object(props)) = (pair[0].as_i64(), &pair[1])
                            && !props.is_empty()
                        {
                            let props = props.clone().into_iter().collect();
                            self.set_props(widget as i32, props, &mut fx);
                        }
                    }
                }
                "say" => {
                    let why = effect["reason"].as_str().unwrap_or_default();
                    // news, which refuses nothing, is no refusal
                    let line = match effect["news"].as_bool() {
                        Some(true) => status::Line::of_owner(why),
                        _ => status::Line::of_reason(None, why),
                    };
                    self.say_late(def_id, line, &mut fx);
                }
                "did" => {
                    let what = effect["text"].as_str().unwrap_or_default();
                    self.say_did(def_id, what, effect["step"].as_str(), &mut fx);
                }
                "clipboard" => {
                    let doc = effect["document"].as_str().unwrap_or_default();
                    match serde_json::from_str(doc) {
                        Ok(clip) => self.clipboard.put(clip, Vec::new()),
                        Err(e) => diag::warn!("audio: the clipboard did not read: {e}"),
                    }
                }
                "progress" => {
                    let props = match effect["done"].as_u64() {
                        Some(done) => {
                            let total = effect["total"].as_u64().unwrap_or(0).max(1);
                            // the operation the render is for, in its verb's words
                            let label = effect["label"].as_str().unwrap_or_default();
                            vec![
                                (
                                    "progress".to_string(),
                                    json!((done as f64 / total as f64).min(1.0)),
                                ),
                                ("progress_label".to_string(), json!(label)),
                            ]
                        }
                        None => {
                            self.status_settled(def_id, &mut fx);
                            vec![("progress".to_string(), json!(-1))]
                        }
                    };
                    self.set_props(def_id, props, &mut fx);
                }
                // the multitrack the window was opened over is let go: its
                // opener is handed it and is done with the window
                // and a roll of the multitrack let go goes with it: what it
                // draws is no longer the window's
                "released" => {
                    for roll in self.take_dependents(def_id) {
                        self.close_audio(roll);
                    }
                    if effect["handed"] == true {
                        self.released_audio(def_id, &effect["snapshot"]);
                    }
                }
                "closeWindow" => {
                    self.keep_last(def_id, &effect);
                    self.close_audio(def_id);
                    self.pending_effects.extend(fx);
                    return;
                }
                "closedWindow" => {
                    self.keep_last(def_id, &effect);
                    // the window is gone from the screen: its def goes too
                    self.free_own_window(def_id);
                    self.forget_audio(def_id);
                    if let Some(audio) = self.audio.as_mut() {
                        let _ = audio.ask(ToApp::Forget { def_id });
                    }
                }
                // what a client kept of the file in focus, the cursor and the
                // layers is the editor's own here
                _ => {}
            }
        }
        if let Some(actions) = actions
            && self.owns_audio(def_id)
        {
            self.set_props(def_id, vec![("actions".into(), actions)], &mut fx);
        }
        self.pending_effects.extend(fx);
    }

    /// **Whether a script's step on `window` waits its turn**: on a window an
    /// application holds ([`super::scripted`]).
    pub(super) fn scripts(&self, window: i32) -> bool {
        self.owns_audio(window)
    }

    /// **A step of a script on window `window`**, which an application
    /// holds: queued behind the window's others and released when the
    /// application has answered the one before ([`super::scripted`]).
    pub(super) fn script(
        &mut self,
        window: i32,
        step: super::scripted::Step,
        effects: &mut Vec<HostEffect>,
    ) {
        self.scripted.push(window, step);
        self.release_script(window, effects);
    }

    /// The next step of `window`'s script, released if none is out.
    fn release_script(&mut self, window: i32, effects: &mut Vec<HostEffect>) {
        use super::scripted::Step;
        while let Some(step) = self.scripted.next(window) {
            match step {
                // the front performs it, and says so (`performed`)
                Step::Effect(effect) => return effects.push(effect),
                Step::Query { id, from } => {
                    if self.after_query(window, id, from) {
                        return;
                    }
                    effects.push(HostEffect::Reply(self.info_of(id, from)));
                }
                Step::Set { args, from } => self.set_now(&args, from, effects),
                Step::Ask { call, from, seq } => {
                    let asked = self.audio_host().ask(ToApp::After {
                        def_id: window,
                        call,
                        to: from,
                        seq,
                    });
                    if asked.is_ok() {
                        return;
                    }
                    effects.push(HostEffect::Reply(super::apps::app_reply(
                        seq,
                        Err(("runtime".into(), "the application is gone".into())),
                    )));
                }
            }
            self.scripted.done(window);
        }
    }

    /// **The step of `window`'s script that was out was carried out**: what it
    /// asked of the application is on its way there, and the host
    /// asks to hear back behind it; the next step waits for that word.
    pub(super) fn step_performed(&mut self, window: i32) {
        if !self.scripted.busy(window) {
            // a client's window: a verb is done once the host performed it
            return self.verb_answered(window);
        }
        let asked = self.audio_host().ask(ToApp::After {
            def_id: window,
            call: json!({ "settled": true }),
            to: ClientId::Web(0),
            seq: 0,
        });
        if asked.is_err() {
            self.script_answered(window);
        }
    }

    /// The step out on `window` is answered: the next is released.
    fn script_answered(&mut self, window: i32) {
        self.verb_answered(window);
        self.scripted.done(window);
        let mut fx = Vec::new();
        self.release_script(window, &mut fx);
        self.pending_effects.extend(fx);
    }

    /// **The answer to `/gui_query <id>` given once the application has taken
    /// in every turn before it** (`ToApp::After`); whether it was asked, so a
    /// host whose application is gone answers at once.
    pub(super) fn after_query(&mut self, def_id: i32, id: i32, from: ClientId) -> bool {
        self.audio_host()
            .ask(ToApp::After {
                def_id,
                call: json!({ "info": id }),
                to: from,
                seq: 0,
            })
            .is_ok()
    }

    /// Whether window `def_id` holds marks [`multitrack_marks`](Self::multitrack_marks) reads.
    fn multitrack_marks_held(&self, def_id: i32) -> bool {
        self.audio
            .as_ref()
            .and_then(|audio| audio.windows.get(&def_id))
            .is_some_and(|window| window.marks.is_some())
    }

    /// **What the hand holds in multitrack window `def_id`**, for a client:
    /// the query `selected` answers the boxes held, by their regions' ids,
    /// in the order they are drawn; the action `select` holds the boxes of
    /// `regions` in place of what was held, `[]` holding none. The window
    /// keeps them, as a click or a marquee leaves them, and they enter no
    /// history. `None` for any other call, or another window.
    pub(super) fn multitrack_marks(
        &mut self,
        def_id: i32,
        call: &Value,
        effects: &mut Vec<HostEffect>,
    ) -> Option<Value> {
        let window = self.audio.as_ref()?.windows.get(&def_id)?;
        let widget = window.marks?;
        // a box's roll marks what a roll marks
        let roll = matches!(window.kind, AppKind::Notes | AppKind::Roll { .. });
        if call["query"] == "selected" {
            let held: Vec<Value> = self
                .live_props(widget)
                .get("selected")
                .and_then(Value::as_str)
                .and_then(|names| serde_json::from_str::<Vec<Value>>(names).ok())
                .unwrap_or_default()
                .into_iter()
                .map(|name| match name.as_str().map(str::parse::<u64>) {
                    Some(Ok(id)) => json!(id),
                    _ => name,
                })
                .collect();
            return Some(json!({ "selected": held }));
        }
        if call["do"]["verb"] == "select" {
            let names: Vec<String> = call["do"]["regions"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|region| match region {
                    Value::String(name) => name.clone(),
                    other => other.to_string(),
                })
                .collect();
            // a roll marks its notes by their ids, as numbers
            let held = if roll {
                Value::from(call["do"]["regions"].to_string())
            } else {
                Value::from(json!(names).to_string())
            };
            self.set_props(widget, vec![("selected".into(), held)], effects);
            // **the owner hears what a client marked**, as it hears what a
            // hand marked, so a panel that follows the selection follows it:
            // a roll's notes by their ids, a multitrack's boxes by their names
            let mut args = vec![OscType::String("marked".into())];
            if roll {
                args.extend(
                    call["do"]["regions"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(Value::as_f64)
                        .map(OscType::Double),
                );
            } else {
                args.extend(names.iter().cloned().map(OscType::String));
            }
            let seq = self.stamp_report(def_id, widget);
            let message = self.event_message(widget, seq, args);
            self.answer_audio(def_id, &message);
            effects.push(HostEffect::Redraw(def_id));
            return Some(Value::Null);
        }
        None
    }

    /// The widgets of window `def_id` that draw its take.
    fn audio_takes(&self, def_id: i32) -> Vec<i32> {
        self.audio
            .as_ref()
            .and_then(|audio| audio.windows.get(&def_id))
            .map(|w| w.takes.clone())
            .unwrap_or_default()
    }

    /// **The window drawn again**, from the tree its application drew with
    /// the ids it was numbered with.
    fn publish_audio(&mut self, def_id: i32, mut def: Value) {
        let Some(structure) = self
            .audio
            .as_ref()
            .and_then(|a| a.windows.get(&def_id))
            .map(|w| w.structure)
        else {
            return;
        };
        if !def.is_object() {
            return;
        }
        def["id"] = json!(def_id);
        self.number_own(&mut def, structure, AUDIO);
        let mut effects = Vec::new();
        self.define_own(def_id, &def, &mut effects);
        self.pending_effects.extend(effects);
    }

    /// **Closes the audio editor's window `def_id`**, as its editor asked once
    /// nothing was left to lose: the window freed here, and what sounded it
    /// freed, its renders called off and its working folder removed by its
    /// application.
    pub(super) fn close_audio(&mut self, def_id: i32) {
        self.free_own_window(def_id);
        self.forget_audio(def_id);
        if let Some(audio) = self.audio.as_mut() {
            let _ = audio.ask(ToApp::Close { def_id });
        }
    }

    /// What a closing effect says the window's structure is now, kept for
    /// the close's message.
    fn keep_last(&mut self, def_id: i32, effect: &Value) {
        if let Some(window) = self
            .audio
            .as_mut()
            .and_then(|audio| audio.windows.get_mut(&def_id))
            && !window.released
        {
            if effect["left"].is_object() {
                window.last = Some(json!({"multitrack": effect["left"], "snapshot": null}));
            } else if effect["multitrack"].is_object() || effect["snapshot"].is_object() {
                window.last =
                    Some(json!({"multitrack":effect["multitrack"],"snapshot":effect["snapshot"]}));
            }
        }
    }

    /// **Window `def_id` let go of the document it was opened over**:
    /// whoever opened it is handed what the window left it as
    /// ([`GUI_APP_RELEASED`]) and goes on holding the window, whose close
    /// hands it nothing more.
    fn released_audio(&mut self, def_id: i32, snapshot: &Value) {
        let Some(window) = self
            .audio
            .as_mut()
            .and_then(|audio| audio.windows.get_mut(&def_id))
        else {
            return;
        };
        window.last = None;
        window.released = true;
        let Some(to) = window.opener else {
            return;
        };
        self.pending_effects.push(HostEffect::Send {
            to,
            msg: OscMessage {
                addr: GUI_APP_RELEASED.into(),
                args: vec![OscType::Int(def_id), OscType::String(snapshot.to_string())],
            },
        });
    }

    /// **The applications' windows this host holds**, in the order they
    /// were opened: each one's id, its application, its title as the window
    /// says it, and whether a client holds it.
    /// **`/gui_app_list`, answered to `from` as `seq`**: what the host
    /// knows of each window ([`app_windows`](Self::app_windows)), with the
    /// file each one's document is in, which the application adds. `Err`
    /// holds the list to answer at once, where no application can be asked.
    pub(super) fn list_app_windows(&mut self, seq: i32, from: ClientId) -> Result<(), Vec<Value>> {
        let listed = self.app_windows();
        if listed.is_empty() {
            return Err(listed);
        }
        let reply = Reply::Client(from, seq, false);
        match self.audio.as_mut() {
            Some(audio) => audio
                .ask(ToApp::List {
                    listed: listed.clone(),
                    reply,
                })
                .map_err(|_| listed),
            None => Err(listed),
        }
    }

    pub(super) fn app_windows(&self) -> Vec<Value> {
        let Some(audio) = self.audio.as_ref() else {
            return Vec::new();
        };
        let mut listed: Vec<(i32, Value)> = audio
            .windows
            .iter()
            .map(|(id, window)| {
                let title = self
                    .registry
                    .get(*id)
                    .and_then(|el| el.props.get("title"))
                    .and_then(Value::as_str)
                    .unwrap_or(&window.title)
                    .to_string();
                let listed = json!({"window": id, "app": app_name(window.kind),
                    "title": title, "held": held_by_a_client(window.opener)});
                (*id, listed)
            })
            .collect();
        listed.sort_by_key(|(id, _)| *id);
        listed.into_iter().map(|(_, listed)| listed).collect()
    }

    /// **Application window `window`, taken by client `from`** ([`GUI_APP_OPEN`]'s
    /// `{"window": id}`): held by it from then on, told its changes and its
    /// close, where no client holds it; asking before a close loses work
    /// unless `from` says it `keeps` the work. Refused for a window that is
    /// no `app` application's, or that another client holds.
    pub(super) fn take_app_window(
        &mut self,
        window: i32,
        app: &str,
        keeps: bool,
        from: ClientId,
    ) -> Result<(), String> {
        let audio = self
            .audio
            .as_mut()
            .ok_or_else(|| format!("window {window} holds no application"))?;
        let kind = app_name(audio.app_window(window)?.kind);
        if kind != app {
            return Err(format!(
                "window {window} is the {kind} application, not {app:?}"
            ));
        }
        audio.hold(window, from, keeps)
    }

    /// **Application window `window`, let go of by client `from`**
    /// ([`GUI_APP_RELEASE`]): no client holds it from then on, and its
    /// application answers `seq` with what the window would leave. Refused
    /// for a window that is no application's, or that another client holds;
    /// the program the host runs in lets go of any.
    pub(super) fn release_app_window(
        &mut self,
        seq: i32,
        window: i32,
        from: ClientId,
    ) -> Result<(), String> {
        let audio = self
            .audio
            .as_mut()
            .ok_or_else(|| format!("window {window} holds no application"))?;
        let held = audio.app_window(window)?;
        if held.opener != Some(from) && from != ClientId::Local && held_by_a_client(held.opener) {
            return Err(format!("window {window} is held by another client"));
        }
        held.opener = None;
        held.released = false;
        held.last = None;
        let _ = audio.ask(ToApp::Release {
            def_id: window,
            reply: Reply::Client(from, seq, false),
        });
        Ok(())
    }

    /// **Client `from` went** -- its TCP or WebSocket connection closed:
    /// every application window it held is let go of, as its
    /// `/gui_app_release` of each would let it go, and goes on as the
    /// host's own until a client takes it. A client on UDP says nothing
    /// when it goes: its handle lets go of them as it stops, and they are
    /// let go of when it stops renewing ([`lapse_holds`](Self::lapse_holds)).
    pub fn client_left(&mut self, from: ClientId) {
        let held: Vec<i32> = self
            .audio
            .as_ref()
            .map(|audio| {
                audio
                    .windows
                    .iter()
                    .filter(|(_, window)| window.opener == Some(from))
                    .map(|(id, _)| *id)
                    .collect()
            })
            .unwrap_or_default();
        for window in held {
            if let Err(why) = self.release_app_window(0, window, from) {
                diag::warn!("{from} went: window {window}: {why}");
            }
        }
    }

    /// **Client `from` renews its hold** ([`super::GUI_APP_RENEW`]): the
    /// windows it holds are its own for another [`LEASE`] from `now`. Only
    /// a client on UDP holds for a time; a connection's close says when
    /// any other goes.
    pub(super) fn renew_holds(&mut self, from: ClientId, now: web_time::Instant) {
        if let (ClientId::Udp(_), Some(audio)) = (from, self.audio.as_mut()) {
            audio.leases.insert(from, now + LEASE);
        }
    }

    /// **The holds of the clients on UDP that stopped renewing, let go
    /// of**, as [`client_left`](Self::client_left) lets go of a connection's,
    /// by `now`; and when the next one lapses, which the front wakes for. A
    /// hold starts its time the first time it is seen here, and a client
    /// that holds nothing keeps no time. A front calls this on every turn
    /// of its loop.
    pub fn lapse_holds(&mut self, now: web_time::Instant) -> Option<web_time::Instant> {
        let audio = self.audio.as_mut()?;
        let holders: std::collections::HashSet<ClientId> = audio
            .windows
            .values()
            .filter_map(|window| window.opener)
            .filter(|opener| matches!(opener, ClientId::Udp(_)))
            .collect();
        audio.leases.retain(|client, _| holders.contains(client));
        for client in &holders {
            audio.leases.entry(*client).or_insert(now + LEASE);
        }
        let lapsed: Vec<ClientId> = audio
            .leases
            .iter()
            .filter(|(_, until)| **until <= now)
            .map(|(client, _)| *client)
            .collect();
        for client in lapsed {
            diag::warn!("{client} stopped renewing: its windows are let go of");
            self.client_left(client);
            if let Some(audio) = self.audio.as_mut() {
                audio.leases.remove(&client);
            }
        }
        self.audio
            .as_ref()
            .and_then(|audio| audio.leases.values().min().copied())
    }

    /// **Window `def_id` was not opened, since window `window` holds the
    /// document it asked for** (`path`). A window of the same application is
    /// the answer, and comes forward: a client that asked for the file alone
    /// takes it over when no client holds it. Anything else is refused, with
    /// where the document is open, and no window comes forward.
    fn held_audio(
        &mut self,
        def_id: i32,
        window: i32,
        path: &str,
        adopt: bool,
        reply: Option<Reply>,
    ) {
        let Some(audio) = self.audio.as_mut() else {
            return;
        };
        let gone = audio.windows.remove(&def_id);
        let asked = gone.as_ref().map(|w| app_name(w.kind));
        let holds = audio.windows.get(&window).map(|w| app_name(w.kind));
        let same = asked == holds;
        let why = match holds {
            Some(holds) if !same => clausters_apps::on_disk::open_elsewhere(path, holds),
            _ => format!("{path} is open in window {window}"),
        };
        let refused = ("value".to_string(), why.clone());
        let front = match reply {
            Some(Reply::Client(to, seq, keeps)) => {
                let answer = if adopt && same {
                    audio
                        .hold(window, to, keeps)
                        .map(|()| json!({"window": window}))
                        .map_err(|_| refused)
                } else {
                    Err(refused)
                };
                let opened = answer.is_ok();
                let msg = super::apps::app_reply(seq, answer);
                self.pending_effects.push(HostEffect::Send { to, msg });
                opened
            }
            #[cfg(test)]
            Some(Reply::Local(tx)) => {
                let _ = tx.send(Err(refused));
                false
            }
            None => {
                if !same {
                    self.did_not_open(gone.and_then(|w| w.asked_in), &why);
                }
                same
            }
        };
        if front {
            self.pending_effects.push(HostEffect::Raise(window));
        }
    }

    /// **What window `def_id` holds moved by a hand**: whoever opened it is
    /// told ([`GUI_APP_CHANGED`]).
    fn changed_audio(&mut self, def_id: i32, version: i64) {
        let Some(to) = self
            .audio
            .as_ref()
            .and_then(|audio| audio.windows.get(&def_id))
            .and_then(|w| w.opener)
        else {
            return;
        };
        self.pending_effects.push(HostEffect::Send {
            to,
            msg: OscMessage {
                addr: GUI_APP_CHANGED.into(),
                args: vec![OscType::Int(def_id), OscType::Long(version)],
            },
        });
    }

    /// **The window is this host's no longer, and whoever opened it is
    /// told**: `/gui_closed`, with what its application left it as when it
    /// said (the multitrack's, as the document's JSON).
    fn forget_audio(&mut self, def_id: i32) {
        self.window_sources.remove(&def_id);
        // a verb that closed its window is done
        self.verb_answered(def_id);
        self.scripted.forget(def_id);
        let Some(window) = self
            .audio
            .as_mut()
            .and_then(|audio| audio.windows.remove(&def_id))
        else {
            return;
        };
        // its widgets' names are of a structure no window takes again
        self.widget_ids.forget_structure(window.structure);
        // **a window closed in the project is not open over it any more**;
        // one closed as the host leaves it is what the entry already says
        if !self.leaving.remove(&def_id) {
            self.keep_project_windows();
        }
        if let Some(to) = window.opener {
            let mut args = vec![OscType::Int(def_id)];
            if let Some(last) = window.last.filter(|_| !window.released) {
                args.push(OscType::String(last["multitrack"].to_string()));
                if last["snapshot"].is_object() {
                    args.push(OscType::String(last["snapshot"].to_string()));
                }
            }
            self.pending_effects.push(HostEffect::Send {
                to,
                msg: OscMessage {
                    addr: GUI_CLOSED.into(),
                    args,
                },
            });
        }
    }
}

#[cfg(test)]
mod tests;

/// **The name a client opens application `kind` by** ([`GUI_APP_OPEN`]):
/// a roll, a multitrack's box's or a client's, is the notes application.
pub(super) fn app_name(kind: AppKind) -> &'static str {
    match kind {
        AppKind::Audio => "audio",
        AppKind::Multitrack => "multitrack",
        AppKind::Roll { .. } | AppKind::Notes => "notes",
        #[cfg(feature = "notation")]
        AppKind::Score => "score",
    }
}

/// **Whether a client holds a window whose opener is `opener`**: the
/// program the host runs in (the code editor's own menu) opens a window as
/// the host's own, which any client takes.
fn held_by_a_client(opener: Option<ClientId>) -> bool {
    opener.is_some_and(|opener| opener != ClientId::Local)
}
