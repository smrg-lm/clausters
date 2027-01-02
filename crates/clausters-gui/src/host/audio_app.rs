//! **The audio editor's application, on a thread of its own**: its
//! coordinator, its editing context, its engine and its working folders,
//! spoken to by the host with messages and answering with what the host
//! draws.
//!
//! The window never waits on the application. A file opened, a header read,
//! a history step carried to its end with its renders, a working folder made
//! or swept: each touches the disk, and some take as long as a take is long.
//! On a thread of its own the application may wait on all of them, natively
//! and in a page, where the thread is a worker (`clausters_core::platform::threads`)
//! and the host's main thread cannot wait at all. The host
//! (`super::audio_editor`) keeps the windows, their widget ids and their
//! drawing; what it asks crosses as a [`ToApp`], and what comes back as a
//! [`FromApp`], already carrying what drawing it needs (a window's tree, a
//! widget's props, the actions' readings, and the takes those name, handed
//! over by reference ahead of them), so the host never asks the application
//! anything synchronously.

use std::collections::HashMap;
use std::sync::mpsc::{Receiver, Sender, TryRecvError};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use clausters_app_engine::AppEngine;
use clausters_app_engine::app::{App as Application, Raised, Ran};
use clausters_app_engine::device::EngineConfig;
use clausters_apps::editing::{Editing, MemberId};
use clausters_apps::takes::{Heard, Listen};
use clausters_editing::parameter::{self, Waiting};
use serde_json::{Value, json};

use super::ClientId;

/// How long the application's thread sleeps with nothing asked of it, when
/// a render may land meanwhile; an ask wakes it sooner. Parked rather than
/// waiting on its channel with a timeout, which reads a clock a page's
/// threads do not have.
const IDLE: Duration = Duration::from_millis(5);

/// How long it sleeps at most when nothing under way can land (`App::busy`):
/// only the engine's garbage is taken in meanwhile, and an ask still wakes it.
const REST: Duration = Duration::from_millis(100);

/// **How long the application rests** with nothing asked of it. An engine whose
/// clients are served on this thread (a page's: no ring, so no thread of its
/// own) is turned as often as what they subscribed to needs.
fn rest(app: &Application, served_here: bool) -> Duration {
    if app.busy() {
        return IDLE;
    }
    if !served_here {
        return REST;
    }
    let engine = app.engine().lock().unwrap_or_else(|e| e.into_inner());
    engine.tick().min(REST)
}

/// **What was asked goes on settling a while**: the note a key played goes out
/// of a MIDI port a block after it was asked for, and so does the end of the
/// notes a stop left sounding, with nothing rolling that keeps the thread
/// awake for them.
#[derive(Default)]
struct Settling {
    left: u32,
    each: Duration,
}

impl Settling {
    /// `ask` was handled.
    fn after(&mut self, ask: &ToApp) {
        (self.left, self.each) = match ask {
            // played by a hand: heard as soon as it can be
            ToApp::Midi { .. } => (30, Duration::from_millis(1)),
            _ => (10, IDLE),
        };
    }

    /// How long to rest, where nothing asks for less than `rest`.
    fn rest(&mut self, rest: Duration) -> Duration {
        if self.left == 0 {
            return rest;
        }
        self.left -= 1;
        self.each.min(rest)
    }
}

/// What makes the application's engine, on its thread, with what it is to run
/// with: the machine's output device, or one a caller brings (a test driving it
/// block by block).
pub(super) type MakeEngine =
    Box<dyn FnMut(&EngineConfig) -> Result<Arc<Mutex<AppEngine>>, String> + Send>;

/// **Who waits for an answer**: a client of the host's application door,
/// answered through the host, or a test in the host's own process, answered
/// on its own channel.
///
/// A client's carries whether it **keeps** what the window it opens edits
/// (the `keeps` option of `/gui_app_open`): a handler that takes its
/// structure back when the window goes loses nothing by a close, so the
/// window asks nothing. One that did not say so leaves the window the work's
/// only holder, and it asks. An answer to anything but an open keeps
/// nothing.
pub(super) enum Reply {
    Client(ClientId, i32, bool),
    #[cfg(test)]
    Local(Sender<Result<Value, (String, String)>>),
}

impl std::fmt::Debug for Reply {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Reply::Client(to, seq, keeps) => write!(f, "Client({to}, {seq}, {keeps})"),
            #[cfg(test)]
            Reply::Local(_) => f.write_str("Local"),
        }
    }
}

/// **Which application a window is**.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum AppKind {
    /// The audio editor, over a sound file.
    Audio,
    /// The multitrack editor, over a multitrack's file.
    Multitrack,
    /// **The roll over a box of notes** of multitrack window `parent`: a
    /// notes member over the box's sequence (`source`), in the same context.
    Roll { source: u64, parent: i32 },
    /// The score editor, over a symbolic score: its document and its engraver
    /// are the application's.
    #[cfg(feature = "notation")]
    Score,
    /// **A roll a client opened** over a sequence it handed over, which the
    /// window holds from then on.
    Notes,
}

/// The widget roles a score window is numbered with: the page, the scroll it
/// sits in and the status line.
#[cfg(feature = "notation")]
pub(super) const SCORE_ROLES: &[&str] = &["widget", "scroll", "status"];

/// The size a score window opens at, in logical pixels.
#[cfg(feature = "notation")]
const SCORE_SIZE: (i64, i64) = (960, 640);

/// **Where a score window opens and what it keeps**: its kind, the order it
/// joins (`key`, `place`), its title, and the file it read and where its
/// Save writes.
#[cfg(feature = "notation")]
struct ScoreOpen<'a> {
    kind: AppKind,
    key: String,
    place: clausters_apps::editing::Place,
    title: &'a str,
    document: Option<String>,
    save_to: Option<Option<String>>,
}

/// The size a roll's window opens at, in logical pixels.
const ROLL_SIZE: (i64, i64) = (1000, 520);

/// The widget roles a multitrack window is numbered with: the multitrack,
/// its ruler, its transport row and the form a close asks in.
pub(super) const MULTITRACK_ROLES: &[&str] = &[
    "widget",
    "ruler",
    "row",
    "rewind",
    "play",
    "stop",
    "close_dialog",
    "close_save",
    "close_discard",
    "close_cancel",
];

/// The size a multitrack window opens at, in logical pixels.
const MULTITRACK_SIZE: (i64, i64) = (1080, 560);

/// Contents handed over by a client, or a multitrack a handler opens again
/// over what a window handed back; or a symbolic score, as MEI.
#[derive(Debug)]
pub(super) enum AppData {
    Contents(Value),
    Snapshot(Box<clausters_apps::multitrack::operations::Snapshot>),
    /// A symbolic score: the document handed over, or none for what its
    /// `path` holds or a blank page; the window it is another view beside;
    /// and how the editor opens (`request`: its size, its chrome, the value
    /// in hand, and over a sequence the sequence and how it is read).
    #[cfg(feature = "notation")]
    Score {
        mei: Option<String>,
        over: Option<i32>,
        request: Value,
    },
    /// A sequence of events: handed over (`sequence` in `request`), or that
    /// of the window `over`, which this one is another view beside.
    Notes {
        over: Option<i32>,
        request: Value,
    },
    /// **What a program that is gone left unsaved** ([`super::recovery`]), of
    /// whichever application, with the folder it was left in, which the
    /// window holds for as long as it is open.
    Kept {
        kept: Box<clausters_apps::recovery::Kept>,
        folder: crate::host::workspace::Workspace,
    },
}

/// **A symbolic score read by the engraver this build holds**, or why not.
#[cfg(feature = "score")]
pub(super) fn engraved(data: &str) -> Result<clausters_apps::score::Shared, String> {
    clausters_verovio::open(data, &clausters_verovio::EngraveOptions::default())
        .map(|score| Arc::new(Mutex::new(score)))
        .map_err(|e| format!("the engraver could not read the score: {e}"))
}

/// **A symbolic score read by the page's engraver**: verovio in a worker this
/// thread waits on.
#[cfg(all(target_arch = "wasm32", feature = "notation"))]
fn engraved(data: &str) -> Result<clausters_apps::score::Shared, String> {
    super::web::engraver::open(data).map(|score| Arc::new(Mutex::new(score)))
}

/// A build with no engraver opens no score.
#[cfg(all(
    feature = "notation",
    not(feature = "score"),
    not(target_arch = "wasm32")
))]
fn engraved(_: &str) -> Result<clausters_apps::score::Shared, String> {
    Err("this host was built without an engraver, so it opens no score".into())
}

/// **The outlines of the symbols `codes` names**, asked of the engraver this
/// build holds over a blank page: what a roll draws a page's marks with.
/// Nothing where the build holds no engraver, and a roll then writes them as
/// text.
#[cfg(feature = "notation")]
fn mark_outlines(codes: &[&str]) -> std::collections::BTreeMap<String, String> {
    use clausters_notation::{sheet_to_mei, voice_to_sheet};
    sheet_to_mei(&voice_to_sheet(&[], "4/4", "G2", "C"))
        .map_err(|e| e.to_string())
        .and_then(|mei| engraved(&mei))
        .map(|score| {
            score
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .outlines(codes)
        })
        .unwrap_or_default()
}

/// **What the applications have of the project the host is in.**
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct InProject {
    /// The folders whose defs the engine has, the one written first
    /// ([`AppEngine::keep_defs`]): the project's over the user's.
    pub(super) defs: Vec<std::path::PathBuf>,
    /// The project's folder, where a multitrack with no file yet keeps what
    /// it makes.
    pub(super) root: Option<std::path::PathBuf>,
}

/// What the host asks of the application.
#[derive(Debug)]
pub(super) enum ToApp {
    /// The host is in another project, or in none.
    Project(InProject),
    /// What the reader chose for each application: what the next window
    /// starts as.
    Prefer(Arc<clausters_apps::preferences::Preferences>),
    /// **Boot the engine again with this** ([`Application::reopen`]), or
    /// open the one that could not be: answered with [`FromApp::Booted`].
    Boot(EngineConfig),
    /// **Audio bus `bus` recorded for a window to draw**, or no longer: the
    /// engine's own `/bus_tap`.
    Watch { bus: i32, on: bool },
    /// **The settings window `def_id`'s panel shows become the reader's**
    /// (the `settings_default` verb): answered with [`FromApp::Preferred`].
    Settings { def_id: i32 },
    /// Open an application in window `def_id`: the audio editor over the
    /// file at `path`, the multitrack at `path`, or either
    /// over none.
    Open {
        def_id: i32,
        kind: AppKind,
        key: String,
        title: String,
        path: Option<String>,
        /// The multitrack to open, as the document's JSON, when it has no
        /// file: an untitled multitrack.
        data: Option<AppData>,
        /// Where a multitrack's Save writes, when the host that opened it
        /// said: `Some(None)` writes nowhere.
        save_to: Option<Option<String>>,
        /// Whether the window carries the application's chrome: an audio
        /// editor's and a multitrack's (a score and a roll say it in their
        /// request).
        chrome: bool,
        reply: Option<Reply>,
    },
    /// The window's widget ids, every dialog's included, which its tree is
    /// drawn with: the editor binds the window and opens its file.
    Bind {
        def_id: i32,
        ids: Value,
        widgets: Vec<i32>,
        title: String,
    },
    /// A message of the window's: a gesture's `/gui_event`.
    Event {
        def_id: i32,
        addr: String,
        args: Vec<Value>,
        /// What it is to a queue: a value of a parameter, which a newer one
        /// waiting behind it makes moot, or an act.
        about: Waiting<i32>,
    },
    /// One call through the application door ([`super::GUI_APP_CALL`]).
    Call {
        def_id: i32,
        call: Value,
        reply: Reply,
    },
    /// **A question the host answers once the window's turns before it are
    /// in**: the application has nothing to say to it and sends it back in
    /// its order, after every correction its earlier turns sent, so what the
    /// host then reads of the window is what those turns left (a selection
    /// a verb asked the application for).
    After {
        def_id: i32,
        call: Value,
        to: ClientId,
        seq: i32,
    },
    /// **The roll in window `def_id` is of the box `region`** of its
    /// multitrack, or of the whole sequence with none: where it opens, and
    /// where one already open goes.
    Box { def_id: i32, region: Option<String> },
    /// The window asked to close and goes: what sounded it stops, then it is
    /// forgotten.
    Close { def_id: i32 },
    /// **The person closed the window**, which asked nobody first (Escape,
    /// the close mark): the application is told as its own close tells it,
    /// and says the window went, with what it left.
    Closed { def_id: i32 },
    /// **What the windows would lose is written down** where it moved since,
    /// or, with `on` false, nothing of it is kept any longer
    /// ([`super::recovery`]).
    Keep { on: bool },
    /// The window is gone: its renders are called off and its working
    /// folder removed.
    Forget { def_id: i32 },
    /// **A client is window `def_id`'s holder now**, which held none: the
    /// window it asked to open again, held as one it opened -- asking
    /// nothing before a close where the client keeps its work (`keeps`).
    Adopt { def_id: i32, keeps: bool },
    /// **The client holding window `def_id` lets go of it**: it goes on as
    /// the host's own, asking before a close loses work, and `reply` is
    /// answered what the window would leave if it closed now, which the
    /// client's structure settles from as a close settles it.
    Release { def_id: i32, reply: Reply },
    /// **The applications' windows, listed** (`/gui_app_list`): each entry
    /// of `listed` (`{"window", ...}`, what the host knows of it) answered
    /// with the file its document is in (`path`), which only the
    /// application knows.
    List { listed: Vec<Value>, reply: Reply },
    /// **A quit saves one document**: the one window `window` shows, or its
    /// file `file` where it holds several, through its own Save.
    /// [`FromApp::Saved`] says how it ended.
    Save { window: i32, file: Option<i64> },
    /// **A packet from a client of the engine** tagged `peer`: served by the
    /// engine's server on this thread, which may wait where the host's may
    /// not (a page's main thread), its replies said back as
    /// [`FromApp::EngineReply`].
    Packet { bytes: Vec<u8>, peer: u32 },
    /// **A message of the MIDI input `from`**, which came at the Unix second
    /// `came`: recorded and heard by the windows armed for it.
    Midi {
        from: String,
        bytes: Vec<u8>,
        came: f64,
    },
    /// **A sound file heard on its own**: what a file dialog asks of the file
    /// selected in it, answered with [`FromApp::Heard`].
    Listen(Listen),
    /// **Samples a client decoded**, installed as buffer `index`, answered
    /// with [`FromApp::SamplesLoaded`] under `token`.
    Samples {
        token: u64,
        index: usize,
        channels: usize,
        rate: f64,
        samples: Vec<f32>,
    },
}

/// What the application says back to the host.
pub(super) enum FromApp {
    /// **The documents a quit would lose work in**, said whenever that
    /// changes ([`clausters_apps::quitting`]), so the host knows it at once
    /// when the dock is closed or a page is left.
    Unsaved(Vec<clausters_apps::quitting::Unsaved>),
    /// **Whether a window hears or records the MIDI input**, said whenever
    /// that changes, so the host holds the device open only while one does.
    TakesMidi(bool),
    /// The document a quit was saving ([`ToApp::Save`]) was saved, or was
    /// not: no place given for it, a disk that refused.
    Saved(bool),
    /// A window shows the file at this path, opened or saved there, or wrote
    /// it (an export, a mixdown), once it is written.
    Used(String),
    /// The takes what follows names by number, handed over by reference
    /// (`clausters_apps::audio::shared`, the context's): sent before the answer that names
    /// them, so the host holds each one when it reads its number.
    Lists(Vec<(u64, clausters_document::parts::FileList)>),
    /// The engine is open: what its windows' meters and play cursors read,
    /// and the file of the segment a client reaches it through, when it has
    /// one.
    Engine {
        reading: clausters_app_engine::EngineReading,
        shm: Option<String>,
        engine: Arc<Mutex<AppEngine>>,
    },
    /// The engine could not be opened, and why: every open asked of the
    /// application says so, and so does every client that asks for it.
    NoEngine(String),
    /// **How a boot asked for went** ([`ToApp::Boot`]), after the engine it
    /// left ([`Self::Engine`]): refused, the one that was there is back.
    Booted(Result<(), String>),
    /// **What became of the audio device**: whether there is one, and a
    /// sentence for whoever is at a window.
    Device { open: bool, what: String },
    /// The devices this machine has, by name.
    Devices {
        outputs: Vec<String>,
        inputs: Vec<String>,
    },
    /// A reply of the engine to its client tagged `peer` ([`ToApp::Packet`]).
    EngineReply { peer: u32, bytes: Vec<u8> },
    /// What a file heard on its own came to ([`ToApp::Listen`]).
    Heard(Heard),
    /// Samples a client decoded were installed, or why not
    /// ([`ToApp::Samples`]).
    SamplesLoaded {
        token: u64,
        result: Result<(), String>,
    },
    /// Window `def_id`'s editor opened, and the dialogs whose widget ids it
    /// needs; or why it did not.
    Opened {
        def_id: i32,
        outcome: Result<Vec<String>, String>,
        reply: Option<Reply>,
    },
    /// **Window `def_id` was not opened**: the document it was asked to open
    /// (`path`) is window `window`'s, which is the answer where it is the same
    /// application's. `adopt`
    /// says whether the open asked for the file alone, which the asker may
    /// take that window over for, or brought contents of its own.
    Held {
        def_id: i32,
        window: i32,
        path: String,
        adopt: bool,
        reply: Option<Reply>,
    },
    /// A run of window `def_id`'s editor, as far as it went: the effects
    /// that are the window's, with a `publish` carrying the window's tree and
    /// a `resync` every widget's props; the actions' readings when they
    /// moved; its end; and whether a failure is said in the window.
    Ran {
        def_id: i32,
        effects: Vec<Value>,
        actions: Option<Value>,
        end: Option<Result<Value, Raised>>,
        say: bool,
    },
    /// **A box of notes in multitrack window `parent` asked for its roll**
    /// (`source`, the sequence it reads, and `region`, the box), or its list
    /// of sources did, with no box. The host opens a window for it, or finds
    /// the one open, says which box it is of ([`ToApp::Box`]) and answers
    /// `reply` -- a client's `roll` -- with it.
    Roll {
        parent: i32,
        source: u64,
        region: Option<String>,
        reply: Option<Reply>,
    },
    /// **A file for application `app` to open** (`"audio"`, `"notes"`,
    /// `"score"`), in a window of its own: a source of a multitrack's list
    /// double-clicked, or a file let go over a roll or a score. The window of
    /// that application that holds it already comes forward, and `from`, the
    /// window it was asked in, says why one did not open.
    Open {
        from: i32,
        app: String,
        path: String,
    },
    /// **A roll's conversion made a copy** (`sequence`, written in another
    /// format): the host opens it in a roll of its own, titled `title`, apart
    /// from every other window's order.
    Converted { sequence: Value, title: String },
    /// **Multitrack window `def_id`'s multitrack moved by a hand**, to the
    /// context's `version`: its opener is told ([`super::GUI_APP_CHANGED`]).
    Changed { def_id: i32, version: i64 },
    /// **What a window's settings come to as preferences**, for the host to
    /// keep ([`ToApp::Settings`]).
    Preferred(Value),
    /// **The context moved by an ask no hand made** -- a client's call, a
    /// script's step of the history -- to `version`: the host's windows draw
    /// it from now on, so a gesture made after it names it and is not taken
    /// for one the change overtook.
    Moved { version: i64 },
    /// [`ToApp::After`], back in its order: the host answers it now.
    After {
        def_id: i32,
        call: Value,
        to: ClientId,
        seq: i32,
    },
    /// An answer for a client of the door.
    Reply {
        to: ClientId,
        seq: i32,
        answer: Result<Value, (String, String)>,
    },
}

/// One window, as the application holds it.
struct Window {
    member: MemberId,
    /// Which application it is.
    kind: AppKind,
    /// The structure it opened as, which another view over the same contents
    /// joins.
    key: String,
    /// The file a multitrack's window opens, once it is bound.
    document: Option<String>,
    snapshot: Option<Box<clausters_apps::multitrack::operations::Snapshot>>,
    client_owned: bool,
    /// **Whether the client holding it keeps its work** (`keeps`), so a
    /// close loses nothing and asks nothing: what a window asks by
    /// ([`Window::asks`]).
    keeps: bool,
    /// Where its Save writes, when the host said.
    save_to: Option<Option<String>>,
    /// The ids its tree is drawn with, once the host bound them.
    ids: Option<Value>,
    /// Every widget it numbered, which a history step draws again.
    widgets: Vec<i32>,
    /// The folder its renders are written to, held while it lives and
    /// removed when it goes, however the process ends.
    workspace: crate::host::workspace::Workspace,
    /// The folder what it opened over was left in by a program that is gone,
    /// which holds the renders it reads.
    left_in: Option<crate::host::workspace::Workspace>,
    /// The context's version its unsaved work was last written down at.
    kept_at: Option<i64>,
    /// It has had something to lose since it was last saved.
    risked: bool,
    /// The actions last said, so an unchanged set is not said again.
    actions: Option<Value>,
    /// **The title last set on it or published with its tree**, so an
    /// unchanged one is not set again.
    told_title: Option<(String, String)>,
    /// The files it has shown, each told to the host once ([`FromApp::Used`]).
    used: std::collections::HashSet<String>,
    /// **What its status bar was last told to say** (`status_items`), so
    /// a run that left it as it was sets nothing.
    told_status: Option<Value>,
    /// **What its list of the history was last told to show**, while the
    /// list is shown.
    told_history: Option<Value>,
    /// **Where its history stood** when its last turn ended, which says what
    /// the next one did.
    stood: Option<clausters_apps::history_list::Stands>,
    /// Whether it opened over no file.
    empty: bool,
}

impl Window {
    /// Nothing of it is kept any longer, in its folder nor in the one what it
    /// opened over was left in.
    fn keep_none(&mut self) {
        self.kept_at = None;
        self.workspace.keep_none();
        if let Some(left) = &self.left_in {
            left.keep_none();
        }
    }
}

impl Window {
    /// **Whether the window asks before a close loses its work**: unless the
    /// client holding it keeps that work. Who opened it is not the question:
    /// an application opened from a menu or over a file by a client that
    /// takes nothing back is the work's only holder, as the host's own is.
    fn asks(&self) -> bool {
        !self.keeps
    }
}

/// **The application on its thread**.
struct App {
    app: Application,
    /// The clients of the engine whose replies are said back already
    /// ([`ToApp::Packet`]).
    peers: std::collections::HashSet<u32>,
    editing: Editing,
    windows: HashMap<i32, Window>,
    /// A door's actions waiting on a render, by the token they started with,
    /// and the window each was asked through.
    asked: HashMap<u64, (i32, Reply)>,
    /// **The windows whose file is still opening**, by the token their open
    /// started with, and the openers' answers held until it lands: a script
    /// answered as the window appears acts on the file at once, and an edit
    /// of a file still opening is refused.
    opening: HashMap<i32, (u64, Vec<(ClientId, i32)>)>,
    /// The box each roll not drawn yet is of ([`ToApp::Box`]).
    boxes: HashMap<i32, String>,
    /// What the file a window was opened over holds that its reading left out,
    /// until the window is there to say it.
    unread: HashMap<i32, String>,
    next_token: u64,
    out: Said,
    /// **The document a quit is saving**: its window and which of its files,
    /// and whether its Save was asked yet.
    quit_saves: Option<(i32, Option<i64>, bool)>,
    /// What a quit would lose, as last said ([`FromApp::Unsaved`]).
    unsaved: Vec<clausters_apps::quitting::Unsaved>,
    /// Whether a window takes MIDI, as last said ([`FromApp::TakesMidi`]).
    takes_midi: bool,
    /// **Whether each window's transport rolled** when last looked at, so
    /// its play tool is drawn again when that changes -- a pass that ended
    /// on its own included.
    rolled: HashMap<i32, bool>,
    /// **The folder a client's read of a take is written to** when it names
    /// no path, made at the first: it lasts as long as the host does, and a
    /// sweep takes it after, as it takes a window's.
    reads: Option<crate::host::workspace::Workspace>,
    /// **The working folders of windows that are gone**, each kept while a
    /// take still reads a render of it, pasted there, or the clipboard names
    /// one.
    outlived: Vec<crate::host::workspace::Workspace>,
    /// The folder of the project the host is in ([`InProject::root`]).
    project: Option<std::path::PathBuf>,
    /// **The context's version as its clients last knew it**: told after a
    /// hand moved it, taken as known after a client's call or the host's
    /// own ask moved it, since whoever asked follows what it asked.
    told: i64,
    /// The version whose rolls were last held against their boxes
    /// ([`App::close_left`]).
    boxes_at: i64,
    /// **The members whose hand's run waits on a render**, so its landing
    /// is told as the hand's edit it is.
    handed: std::collections::HashSet<MemberId>,
    /// **A script's word held behind a render** ([`ToApp::After`]): the
    /// member rendering and the word, sent back in its order once the member
    /// renders nothing, so a script's next step finds the work done.
    behind: Vec<Behind>,
}

/// **A script's word held behind a render** ([`App::behind`]).
struct Behind {
    member: MemberId,
    def_id: i32,
    call: Value,
    to: ClientId,
    seq: i32,
}

/// **What wakes the host's loop** when the application has said something:
/// the front's, set on the host ([`Host::set_app_wake`](super::Host::set_app_wake)).
/// A loop that sleeps until its next input would otherwise read an answer
/// only when the pointer happens to move.
pub type Wake = Arc<dyn Fn() + Send + Sync>;

/// **What sends a MIDI message out**: to the port of a name, at a Unix second,
/// the front's ([`Host::set_midi_sender`](super::Host::set_midi_sender)).
/// Called on the application's thread, so a loop busy drawing delays no note.
pub type MidiSender = Arc<dyn Fn(&str, f64, &[u8]) + Send + Sync>;

/// **Where the front's [`Wake`] and [`MidiSender`] are set**, shared with an
/// application made before them: a host opened over a file opens its editor
/// before its front runs, and they reach that editor's thread through here.
#[derive(Clone, Default)]
pub struct FrontSlot {
    wake: Arc<std::sync::OnceLock<Wake>>,
    midi: Arc<std::sync::OnceLock<MidiSender>>,
}

impl FrontSlot {
    /// Sets the wake, once; whether it was not set yet.
    pub(super) fn set_wake(&self, wake: Wake) -> bool {
        self.wake.set(wake).is_ok()
    }

    /// Sets what sends MIDI, once.
    pub(super) fn set_midi(&self, send: MidiSender) {
        let _ = self.midi.set(send);
    }

    /// Wakes the front, once it said how.
    pub(super) fn wake(&self) {
        if let Some(wake) = self.wake.get() {
            wake();
        }
    }
}

/// **Where the application's answers go**: the host's channel, and its loop
/// woken to read them.
#[derive(Clone)]
pub(super) struct Said {
    tx: Sender<FromApp>,
    front: FrontSlot,
}

impl Said {
    pub(super) fn new(tx: Sender<FromApp>, front: FrontSlot) -> Said {
        Said { tx, front }
    }

    /// What `engine`'s MIDI outputs sent, sent on.
    fn midi(&self, engine: &Arc<Mutex<AppEngine>>) {
        if let Some(send) = self.front.midi.get() {
            let sent = engine.lock().unwrap_or_else(|e| e.into_inner()).midi_sent();
            for one in sent {
                send(&one.port, one.at, &one.bytes);
            }
        }
    }

    /// Says which devices the machine has.
    pub(super) fn devices(&self, outputs: Vec<String>, inputs: Vec<String>) {
        self.send(Vec::new(), FromApp::Devices { outputs, inputs });
    }

    /// Says `said`, the lists it names (`lists`, the context's since it was
    /// last asked) going first.
    fn send(&self, lists: Vec<(u64, clausters_document::parts::FileList)>, said: FromApp) {
        if !lists.is_empty() {
            let _ = self.tx.send(FromApp::Lists(lists));
        }
        if self.tx.send(said).is_ok() {
            self.front.wake();
        }
    }
}

/// **Starts the application's thread**: its engine made there, and its
/// answers sent on `out`. Answers the channel it is asked on.
pub(super) fn start(
    make: MakeEngine,
    config: EngineConfig,
    project: InProject,
    out: Said,
) -> std::io::Result<(Sender<ToApp>, clausters_core::platform::threads::Spawned)> {
    let (tx, rx) = std::sync::mpsc::channel();
    let spawned = clausters_core::platform::threads::spawn("audio-editor", move || {
        run(make, config, project, rx, out)
    })?;
    Ok((tx, spawned))
}

/// The file of the segment a client reaches `engine` through, when it has one.
fn engine_segment(engine: &AppEngine) -> Option<String> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        engine
            .segment_path()
            .map(|path| path.to_string_lossy().into_owned())
    }
    #[cfg(target_arch = "wasm32")]
    {
        let _ = engine;
        None
    }
}

fn run(
    mut make: MakeEngine,
    config: EngineConfig,
    mut project: InProject,
    rx: Receiver<ToApp>,
    out: Said,
) {
    let mut chosen = None;
    let mut booted = false;
    let engine = match make(&config) {
        Ok(engine) => engine,
        Err(e) => {
            out.send(Vec::new(), FromApp::NoEngine(e.clone()));
            // every open asked of an editor with no engine says why, until
            // another configuration opens one
            loop {
                let Ok(ask) = rx.recv() else {
                    return;
                };
                match ask {
                    ToApp::Boot(config) => match make(&config) {
                        Ok(engine) => {
                            booted = true;
                            break engine;
                        }
                        Err(why) => out.send(Vec::new(), FromApp::Booted(Err(why))),
                    },
                    ToApp::Project(now) => project = now,
                    ToApp::Prefer(now) => chosen = Some(now),
                    ToApp::Open { def_id, reply, .. } => out.send(
                        Vec::new(),
                        FromApp::Opened {
                            def_id,
                            outcome: Err(format!("the audio editor has no engine: {e}")),
                            reply,
                        },
                    ),
                    // what a file is is read with no engine
                    ToApp::Listen(Listen::About(path)) => {
                        let header = clausters_app_engine::listening::header(&path);
                        out.send(Vec::new(), FromApp::Heard(Heard::About { path, header }));
                    }
                    ToApp::Listen(Listen::Play { .. }) => out.send(
                        Vec::new(),
                        FromApp::Heard(Heard::Stopped(Some(format!("no engine plays it: {e}")))),
                    ),
                    _ => {}
                }
            }
        }
    };
    let (reading, shm) = {
        let mut engine = engine.lock().unwrap_or_else(|e| e.into_inner());
        // before anybody reaches it, so the first to ask finds its defs
        if !project.defs.is_empty() {
            engine.keep_defs(&project.defs);
        }
        (engine.reading(), engine_segment(&engine))
    };
    // **a client of the engine is served while the application rests**: the
    // ring has a thread of its own, which ends with the engine
    #[cfg(not(target_arch = "wasm32"))]
    if shm.is_some()
        && let Err(e) = clausters_app_engine::serve_ring(&engine)
    {
        super::diag::warn!("the engine's ring has no thread, and no client reaches it: {e}");
    }
    let served_here = shm.is_none();
    out.send(
        Vec::new(),
        FromApp::Engine {
            reading,
            shm,
            engine: Arc::clone(&engine),
        },
    );
    if booted {
        out.send(Vec::new(), FromApp::Booted(Ok(())));
    }
    let app = Application::new(engine);
    let mut editing = Editing::new();
    if let Some(chosen) = chosen {
        editing.prefer(chosen);
    }
    app.hold(&mut editing);
    // **a roll's marks are the engraver's symbols**, asked of it only when a
    // roll first shows a page
    #[cfg(feature = "notation")]
    editing.engrave_marks_with(Arc::new(|codes: &[&str]| mark_outlines(codes)));
    // **a score a roll opens is the engraver's reading**, played as the score
    // editor plays it
    #[cfg(feature = "notation")]
    editing.read_scores_with(Arc::new(|text: &str| {
        let score = engraved(text)?;
        let score = score.lock().unwrap_or_else(|e| e.into_inner());
        let sheet = score
            .sheet()
            .ok_or("the score has no model to read a sequence from")?;
        Ok(clausters_apps::notes::file::Reading {
            sequence: clausters_document::events::score::played(sheet)?,
            unread: score.unread().to_vec(),
        })
    }));
    let mut state = App {
        app,
        peers: Default::default(),
        editing,
        windows: HashMap::new(),
        asked: HashMap::new(),
        opening: HashMap::new(),
        boxes: HashMap::new(),
        unread: HashMap::new(),
        next_token: 1,
        out,
        quit_saves: None,
        rolled: HashMap::new(),
        reads: None,
        outlived: Vec::new(),
        project: project.root,
        told: 0,
        boxes_at: 0,
        handed: std::collections::HashSet::new(),
        behind: Vec::new(),
        unsaved: Vec::new(),
        takes_midi: false,
    };
    let mut settling = Settling::default();
    loop {
        let mut asked = false;
        loop {
            let mut waiting = Vec::new();
            let gone = loop {
                match rx.try_recv() {
                    Ok(ask) => waiting.push(ask),
                    Err(TryRecvError::Empty) => break false,
                    Err(TryRecvError::Disconnected) => break true,
                }
            };
            if waiting.is_empty() {
                if gone {
                    return;
                }
                break;
            }
            for ask in moot_dropped(waiting) {
                settling.after(&ask);
                state.handle(ask);
                // before anything else is asked of a roll whose box is gone
                state.close_left();
                // said right behind the turn's answer, so a close that
                // follows an edit finds it
                state.unsaved();
                asked = true;
            }
        }
        state.landed();
        state.close_left();
        if let Some(heard) = state.app.heard() {
            state.out.send(Vec::new(), FromApp::Heard(heard));
        }
        // what is left is said before how a quit's Save ended, which the
        // host reads it at
        state.unsaved();
        state.takes_midi();
        state.save_for_quit();
        state.transports();
        state.out.midi(state.app.engine());
        if !asked {
            let rest = rest(&state.app, served_here);
            std::thread::park_timeout(settling.rest(rest));
        }
    }
}

/// **What is asked, less the values a hand has already moved past**
/// ([`parameter::moot`]): a hand moves a fader as often as the pointer
/// reports, and each step is an edit of the document and of what plays, so an
/// application slower than the pointer fell behind it. The newer value is the
/// one the hand meant, and its answer retires the ones left out with it.
fn moot_dropped(asks: Vec<ToApp>) -> Vec<ToApp> {
    let waiting: Vec<_> = asks
        .iter()
        .map(|ask| match ask {
            ToApp::Event { about, .. } => *about,
            _ => Waiting::Act(None),
        })
        .collect();
    asks.into_iter()
        .zip(parameter::moot(&waiting))
        .filter_map(|(ask, moot)| (!moot).then_some(ask))
        .collect()
}

/// **`props` written on the widget `id` of `tree`**, wherever it stands: whether
/// it is there.
fn fill(tree: &mut Value, id: i32, props: &Value) -> bool {
    if tree["id"] == json!(id) {
        for (name, value) in props.as_object().into_iter().flatten() {
            tree[name] = value.clone();
        }
        return true;
    }
    tree.get_mut("children")
        .and_then(Value::as_array_mut)
        .is_some_and(|children| children.iter_mut().any(|child| fill(child, id, props)))
}

impl App {
    fn member_call(&mut self, member: MemberId, call: Value) -> Value {
        self.app.call(
            &mut self.editing,
            &json!({"verb": "member", "member": member, "call": call}),
        )
    }

    /// **A roll closes with its box**
    /// ([`Editing::left_by_their_boxes`]), looked for once a version.
    fn close_left(&mut self) {
        let version = self.editing.version();
        if version == self.boxes_at {
            return;
        }
        self.boxes_at = version;
        if self.windows.len() < 2 {
            return;
        }
        for member in self.editing.left_by_their_boxes() {
            if let Some(def_id) = self.window_of(member) {
                self.handle_ask(ToApp::Closed { def_id });
                // now and not on the host's word, so nothing on its way to
                // the window is carried out
                self.forget(def_id);
            }
        }
    }

    /// **One ask, and whether what it moved is told**: a hand's gesture
    /// is told to the windows' clients; what a client's call or the host's
    /// own ask moved is known to whoever asked, and to the host's windows,
    /// which never saw it: their next gesture names the version it left,
    /// whatever answer the ask gave or did not give (a script's undo has no
    /// stamp and nothing of its own to correct, so it answers nothing).
    fn handle(&mut self, ask: ToApp) {
        let hand = matches!(ask, ToApp::Event { .. });
        let before = self.editing.version();
        self.handle_ask(ask);
        let version = self.editing.version();
        if hand {
            self.tell();
        } else if version != before {
            self.told = version;
            self.out.send(Vec::new(), FromApp::Moved { version });
        }
    }

    /// **A hand moved the context**: every multitrack window's opener is
    /// told, a roll's edit being its multitrack's sequence, and every window
    /// a client holds, whichever application it is.
    fn tell(&mut self) {
        let version = self.editing.version();
        if version == self.told {
            return;
        }
        self.told = version;
        let told: Vec<i32> = self
            .windows
            .iter()
            .filter(|(_, w)| w.kind == AppKind::Multitrack || w.client_owned)
            .map(|(id, _)| *id)
            .collect();
        for def_id in told {
            self.out
                .send(Vec::new(), FromApp::Changed { def_id, version });
        }
    }

    fn handle_ask(&mut self, ask: ToApp) {
        match ask {
            ToApp::Project(project) => {
                let engine = self.app.engine();
                engine
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .keep_defs(&project.defs);
                self.project = project.root;
            }
            ToApp::Prefer(chosen) => {
                let changed = self.editing.prefer(chosen);
                self.apply_preferences(&changed);
            }
            ToApp::Boot(config) => self.boot(&config),
            ToApp::Watch { bus, on } => {
                let engine = self.app.engine();
                engine.lock().unwrap_or_else(|e| e.into_inner()).serve_own(
                    "/bus_tap",
                    vec![
                        clausters_core::wire::osc::OscType::Int(bus),
                        clausters_core::wire::osc::OscType::Int(on.into()),
                    ],
                );
            }
            ToApp::Midi { from, bytes, came } => {
                let engine = self.app.engine();
                let mut engine = engine.lock().unwrap_or_else(|e| e.into_inner());
                engine.midi_in(&bytes, came, Some(&from));
            }
            ToApp::Settings { def_id } => {
                let settings = self
                    .windows
                    .get(&def_id)
                    .and_then(|w| self.editing.member(w.member))
                    .and_then(clausters_apps::editing::Member::settings);
                if let Some(chosen) = settings {
                    self.out.send(Vec::new(), FromApp::Preferred(chosen));
                }
            }
            ToApp::Listen(ask) => {
                if let Some(heard) = self.app.listen(ask) {
                    self.out.send(Vec::new(), FromApp::Heard(heard));
                }
            }
            ToApp::Packet { bytes, peer } => {
                let engine = Arc::clone(self.app.engine());
                let Ok(mut engine) = engine.lock() else {
                    return;
                };
                // its replies are said back, from the first packet on
                if self.peers.insert(peer) {
                    let out = self.out.clone();
                    engine.set_local_sink(
                        peer,
                        Box::new(move |bytes: &[u8]| {
                            out.send(
                                Vec::new(),
                                FromApp::EngineReply {
                                    peer,
                                    bytes: bytes.to_vec(),
                                },
                            );
                        }),
                    );
                }
                engine.serve_local(&bytes, peer);
            }
            ToApp::Samples {
                token,
                index,
                channels,
                rate,
                samples,
            } => {
                let result = match self.app.engine().lock() {
                    Ok(mut engine) => engine.install_samples(index, channels, rate, samples),
                    Err(_) => Err("the engine's lock is poisoned".into()),
                };
                self.out
                    .send(Vec::new(), FromApp::SamplesLoaded { token, result });
            }
            ToApp::Open {
                def_id,
                kind,
                key,
                title,
                path,
                data,
                save_to,
                chrome,
                reply,
            } => {
                let (path, data, save_to, folder) = self.opening_kept(path, data, save_to);
                // **a document open in a window is not opened twice**: an open
                // of it is that window's, or is refused
                let asked = match (&kind, &data) {
                    (AppKind::Multitrack, Some(AppData::Snapshot(snapshot))) => {
                        snapshot.path.clone().map(|path| (path, false))
                    }
                    (AppKind::Multitrack, None) => path.clone().map(|path| (path, true)),
                    #[cfg(feature = "notation")]
                    (AppKind::Score, Some(AppData::Score { mei, .. })) => {
                        path.clone().map(|path| (path, mei.is_none()))
                    }
                    (AppKind::Notes, _) => path.clone().map(|path| (path, true)),
                    _ => None,
                };
                // **a sound file open in a window is not opened twice**:
                // that window comes forward with the file in focus
                if let (AppKind::Audio, Some(path)) = (&kind, &path)
                    && let Some((member, file)) = self.editing.audio_file_holding(path)
                    && let Some(window) = self.window_of(member)
                {
                    self.focus_file(window, member, file);
                    return self.out.send(
                        Vec::new(),
                        FromApp::Held {
                            def_id,
                            window,
                            path: path.clone(),
                            adopt: true,
                            reply,
                        },
                    );
                }
                if let Some((path, adopt)) = asked
                    && let Some(window) = self.holding(&path)
                {
                    return self.out.send(
                        Vec::new(),
                        FromApp::Held {
                            def_id,
                            window,
                            path,
                            adopt,
                            reply,
                        },
                    );
                }
                let outcome = match kind {
                    AppKind::Audio => {
                        self.open(def_id, &key, &title, path.as_deref(), data, chrome)
                    }
                    AppKind::Multitrack => {
                        self.open_multitrack(def_id, &key, &title, path, data, save_to, chrome)
                    }
                    AppKind::Roll { source, parent } => {
                        self.open_roll(def_id, &title, source, parent)
                    }
                    #[cfg(feature = "notation")]
                    AppKind::Score => self.open_score(def_id, &key, &title, path, data, save_to),
                    AppKind::Notes => self.open_notes(def_id, &key, &title, path, data, save_to),
                };
                if let Some(window) = self.windows.get_mut(&def_id) {
                    window.left_in = folder;
                    window.client_owned = matches!(reply, Some(Reply::Client(..)));
                    window.keeps = matches!(reply, Some(Reply::Client(_, _, true)));
                }
                self.out.send(
                    self.editing.said(),
                    FromApp::Opened {
                        def_id,
                        outcome,
                        reply,
                    },
                );
            }
            ToApp::Bind {
                def_id,
                ids,
                widgets,
                title,
            } => self.bind(def_id, ids, widgets, &title),
            ToApp::Event {
                def_id, addr, args, ..
            } => self.event(def_id, &addr, args),
            ToApp::Call {
                def_id,
                call,
                reply,
            } => self.call(def_id, &call, reply),
            ToApp::After {
                def_id,
                call,
                to,
                seq,
            } if call["opened"].is_i64() && self.opening.contains_key(&def_id) => {
                if let Some((_, held)) = self.opening.get_mut(&def_id) {
                    held.push((to, seq));
                }
            }
            // **a step of a script is answered when what it started has
            // ended**: behind a render of the window's, until it lands
            ToApp::After {
                def_id,
                call,
                to,
                seq,
            } => match self
                .windows
                .get(&def_id)
                .map(|w| w.member)
                .filter(|member| self.app.rendering(*member))
            {
                Some(member) => self.behind.push(Behind {
                    member,
                    def_id,
                    call,
                    to,
                    seq,
                }),
                None => self.after(def_id, call, to, seq),
            },
            ToApp::Save { window, file } => self.quit_saves = Some((window, file, false)),
            ToApp::Box { def_id, region } => {
                let bound = self.windows.get(&def_id).map(|w| w.ids.is_some());
                match (bound, region) {
                    (Some(true), region) => self.show_box(def_id, region),
                    (Some(false), Some(region)) => {
                        self.boxes.insert(def_id, region);
                    }
                    _ => {}
                }
            }
            ToApp::Close { def_id } => {
                if let Some(member) = self.windows.get(&def_id).map(|w| w.member) {
                    let _ = self.app.act(
                        &mut self.editing,
                        member,
                        json!({"verb": "closed"}),
                        0,
                        None,
                    );
                }
                self.forget(def_id);
            }
            ToApp::Closed { def_id } => {
                let Some(member) = self.windows.get(&def_id).map(|w| w.member) else {
                    return;
                };
                let mut ran = self.app.act(
                    &mut self.editing,
                    member,
                    json!({"verb": "closed"}),
                    0,
                    None,
                );
                // **The window is gone whatever the member said**: the host
                // lets it go, and its opener is told, on this effect
                let said = ran
                    .effects
                    .iter()
                    .any(|e| matches!(e["kind"].as_str(), Some("closedWindow" | "closeWindow")));
                if !said {
                    ran.effects.push(json!({"kind": "closedWindow"}));
                }
                self.said(def_id, ran, false);
            }
            ToApp::Forget { def_id } => self.forget(def_id),
            ToApp::Keep { on: true } => self.keep(),
            ToApp::Keep { on: false } => {
                for window in self.windows.values_mut() {
                    window.keep_none();
                }
            }
            ToApp::Adopt { def_id, keeps } => {
                let Some(window) = self.windows.get_mut(&def_id) else {
                    return;
                };
                window.client_owned = true;
                window.keeps = keeps;
                let (member, asks) = (window.member, window.asks());
                self.member_call(member, json!({"verb": "sync", "asks": asks}));
                self.say_actions(def_id);
            }
            ToApp::List { mut listed, reply } => {
                for entry in &mut listed {
                    let member = entry["window"]
                        .as_i64()
                        .and_then(|id| self.windows.get(&(id as i32)))
                        .map(|window| window.member);
                    entry["path"] = json!(member.and_then(|m| self.editing.document_path(m)));
                }
                self.answer(reply, Ok(json!(listed)));
            }
            ToApp::Release { def_id, reply } => {
                let Some(window) = self.windows.get_mut(&def_id) else {
                    return self.answer(
                        reply,
                        Err((
                            "runtime".into(),
                            format!("window {def_id} holds no application"),
                        )),
                    );
                };
                window.client_owned = false;
                window.keeps = false;
                let member = window.member;
                self.member_call(member, json!({"verb": "sync", "asks": true}));
                self.say_actions(def_id);
                // **what a close would leave**, in the shape `/gui_closed`
                // carries it: a multitrack and its file, or a roll's or
                // a page's document
                let mut held = self.editing.read(member);
                if let Some(fields) = held.as_object_mut() {
                    fields.remove("version");
                }
                let left = if held.get("multitrack").is_some() {
                    json!({"left": held["multitrack"], "snapshot": held["snapshot"]})
                } else if held.as_object().is_some_and(|fields| !fields.is_empty()) {
                    json!({"left": held, "snapshot": null})
                } else {
                    json!({"left": null, "snapshot": null})
                };
                self.answer(reply, Ok(left));
            }
        }
    }

    /// **The window that holds the document at `path`**: one open over it,
    /// or one still opening over it, whose document is opened once it is
    /// bound.
    fn holding(&self, path: &str) -> Option<i32> {
        self.windows
            .iter()
            .find(|(_, window)| {
                window
                    .document
                    .as_deref()
                    .is_some_and(|opening| clausters_apps::on_disk::same_file(opening, path))
            })
            .map(|(def_id, _)| *def_id)
            .or_else(|| self.editing.window_holding_file(path))
    }

    /// The window audio member `member` is drawn in.
    fn window_of(&self, member: MemberId) -> Option<i32> {
        self.windows
            .iter()
            .find(|(_, window)| window.member == member)
            .map(|(def_id, _)| *def_id)
    }

    /// **File `file` of audio window `def_id` focused**, as a click on it in
    /// its list focuses it: an open of a file the window holds.
    fn focus_file(&mut self, def_id: i32, member: MemberId, file: i64) {
        let action = json!({"verb": "verb", "window": true,
            "call": {"verb": "focus_file", "file": file}});
        let ran = self.app.act(&mut self.editing, member, action, 0, None);
        self.said(def_id, ran, false);
    }

    /// **The document a quit is saving goes on**, asked after every turn: its
    /// Save asked once nothing of its window is being written, a file of
    /// several brought into view first; then its write waited for, and the
    /// form of one with no file yet, which asks where. Still unsaved after
    /// that, it was not saved.
    fn save_for_quit(&mut self) {
        while let Some((window, file, asked)) = self.quit_saves {
            let unsaved = self
                .editing
                .unsaved_work()
                .iter()
                .any(|u| u.window == window && u.file == file);
            let member = self.windows.get(&window).map(|w| w.member);
            let ended = match member.filter(|_| unsaved) {
                None => Some(true),
                Some(member) if self.app.rendering(member) => return,
                Some(member) if self.editing.save_waits(member) => return,
                Some(member) if !asked => {
                    self.quit_saves = Some((window, file, true));
                    if let Some(file) = file {
                        self.focus_file(window, member, file);
                    }
                    self.window_verb(window, member, "save");
                    None
                }
                Some(member) if self.editing.asking(member) => return,
                Some(_) => Some(false),
            };
            if let Some(saved) = ended {
                self.quit_saves = None;
                self.unsaved();
                self.out.send(self.editing.said(), FromApp::Saved(saved));
            }
        }
    }

    /// **Whether a window takes the MIDI input, said when it changed.**
    fn takes_midi(&mut self) {
        let takes = self.editing.takes_midi();
        if takes != self.takes_midi {
            self.takes_midi = takes;
            self.out.send(Vec::new(), FromApp::TakesMidi(takes));
        }
    }

    /// **What a quit would lose, said when it changed**: asked after every
    /// turn, which is when it can change. Cheap: each document compares
    /// versions.
    fn unsaved(&mut self) {
        let work = self.editing.unsaved_work();
        if work != self.unsaved {
            self.unsaved.clone_from(&work);
            self.keep_no_more();
            self.out.send(self.editing.said(), FromApp::Unsaved(work));
        }
    }

    /// **What each window would lose is written down** in its working folder,
    /// where it moved since it last was.
    fn keep(&mut self) {
        let version = self.editing.version();
        let at_risk: std::collections::HashSet<i32> =
            self.unsaved.iter().map(|u| u.window).collect();
        for (id, window) in &mut self.windows {
            if !at_risk.contains(id) || window.kept_at == Some(version) {
                continue;
            }
            let Some(kept) = self.editing.kept(window.member) else {
                continue;
            };
            let kept = serde_json::to_value(kept).unwrap_or(Value::Null);
            match window.workspace.keep(&super::kept::record("app", kept)) {
                Ok(()) => {
                    window.kept_at = Some(version);
                    // what it opened over is in its own folder's record now,
                    // which names the one it was left in
                    if let Some(left) = &window.left_in {
                        left.keep_none();
                    }
                }
                Err(e) => super::diag::warn!("the unsaved work is not kept: {e}"),
            }
        }
    }

    /// **What is not at risk any longer is not kept**: saved, or undone back
    /// to its file.
    fn keep_no_more(&mut self) {
        let at_risk: std::collections::HashSet<i32> =
            self.unsaved.iter().map(|u| u.window).collect();
        for (id, window) in &mut self.windows {
            if at_risk.contains(id) {
                window.risked = true;
            } else if std::mem::take(&mut window.risked) {
                window.keep_none();
            }
        }
    }

    /// **Window `def_id`'s verb `verb`**, as its menu or its key performs
    /// it: the event the window tells its owner.
    fn window_verb(&mut self, def_id: i32, _member: MemberId, verb: &str) {
        let version = self.editing.version();
        let args = vec![json!(def_id), json!(0), json!(version), json!(verb)];
        self.event(def_id, "/gui_event", args);
    }

    /// **The editor opened**, in its working folder, over `path` or none.
    fn open(
        &mut self,
        def_id: i32,
        key: &str,
        title: &str,
        path: Option<&str>,
        data: Option<AppData>,
        chrome: bool,
    ) -> Result<Vec<String>, String> {
        // On disk under the user's cache, never the temporary directory: a
        // reverse of a day writes tens of gigabytes, and the temporary
        // directory is memory on many machines.
        let workspace = crate::host::workspace::Workspace::create("audio")
            .map_err(|e| format!("the working folder: {e}"))?;
        let mut request = json!({"verb": "openAudio", "key": key,
            "workspace": workspace.path().to_string_lossy(), "title": title,
            "chrome": chrome});
        match path {
            Some(path) => {
                let info = clausters_app_engine::probe_audio(path)?;
                request["path"] = json!(path);
                request["frames"] = json!(info.frames);
                request["channels"] = json!(info.channels);
                request["rate"] = json!(info.sample_rate);
                request["codec"] = json!(info.codec);
                request["sample_format"] = json!(info.sample_format);
                request["tags"] = json!(info.tags);
            }
            None => request["empty"] = json!(true),
        }
        let kept = match data {
            Some(AppData::Contents(files)) => Some(files),
            _ => None,
        };
        let empty = path.is_none() && kept.is_none();
        request["kept"] = json!(kept);
        let opened = self.app.call(&mut self.editing, &request);
        let member = opened["member"]
            .as_u64()
            .and_then(|m| MemberId::try_from(m).ok())
            .ok_or_else(|| opened["error"].as_str().unwrap_or("not opened").to_string())?;
        let dialogs = self.member_call(member, json!({"verb": "dialogs"}))["dialogs"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|n| n.as_str().map(str::to_string))
            .collect();
        self.windows.insert(
            def_id,
            Window {
                member,
                kind: AppKind::Audio,
                key: key.to_string(),
                document: None,
                snapshot: None,
                client_owned: false,
                keeps: false,
                save_to: None,
                ids: None,
                widgets: Vec::new(),
                workspace,
                left_in: None,
                kept_at: None,
                risked: false,
                actions: None,
                told_title: None,
                used: Default::default(),
                told_status: None,
                told_history: None,
                stood: None,
                empty,
            },
        );
        Ok(dialogs)
    }

    /// **What was left unsaved, as its application opens any document**: the
    /// file it still has, its contents, where it saves, and the folder it was
    /// left in, held once its window is open. A file open in a window already
    /// is that window's, and what was left opens with none: its first save
    /// asks where. Anything else goes on as it came.
    #[allow(clippy::type_complexity)] // an open's own fields, handed back
    fn opening_kept(
        &self,
        path: Option<String>,
        data: Option<AppData>,
        save_to: Option<Option<String>>,
    ) -> (
        Option<String>,
        Option<AppData>,
        Option<Option<String>>,
        Option<crate::host::workspace::Workspace>,
    ) {
        use clausters_apps::recovery::App;
        let (kept, folder) = match data {
            Some(AppData::Kept { kept, folder }) => (kept, folder),
            data => return (path, data, save_to, None),
        };
        let file = (kept.standing())
            .filter(|path| self.holding(path).is_none())
            .map(str::to_string);
        let mut request = kept.held;
        request["unsaved"] = json!(true);
        let data = match kept.app {
            App::Audio => {
                let files = request["files"].as_array_mut();
                for one in files.into_iter().flatten() {
                    let target = one["target"].as_str().unwrap_or_default();
                    if self.editing.audio_file_holding(target).is_some() {
                        // no file has this stamp, so the take opens with none
                        one["stamp"] = json!(u64::MAX);
                    }
                }
                Some(AppData::Contents(request["files"].take()))
            }
            App::Multitrack => {
                request["snapshot"]["path"] = json!(file);
                serde_json::from_value(request["snapshot"].take())
                    .ok()
                    .map(|snapshot| AppData::Snapshot(Box::new(snapshot)))
            }
            App::Notes => Some(AppData::Notes {
                over: None,
                request,
            }),
            #[cfg(feature = "notation")]
            App::Score => Some(AppData::Score {
                mei: request["mei"].as_str().map(str::to_string),
                over: None,
                request,
            }),
            #[cfg(not(feature = "notation"))]
            App::Score => None,
        };
        let save_to = match kept.app {
            App::Notes | App::Score => file.map(Some),
            App::Audio | App::Multitrack => None,
        };
        (None, data, save_to, Some(folder))
    }

    /// **The multitrack opened**, in its working folder, over no file
    /// yet: the one at `path` is opened once the window is bound.
    #[allow(clippy::too_many_arguments)] // one opening: what, over what, how
    fn open_multitrack(
        &mut self,
        def_id: i32,
        key: &str,
        title: &str,
        path: Option<String>,
        data: Option<AppData>,
        save_to: Option<Option<String>>,
        chrome: bool,
    ) -> Result<Vec<String>, String> {
        let workspace = crate::host::workspace::Workspace::create("multitrack")
            .map_err(|e| format!("the working folder: {e}"))?;
        let rate = f64::from(
            self.app
                .engine()
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .sample_rate(),
        );
        let (multitrack, snapshot) = match data {
            Some(AppData::Contents(contents)) => (Some(contents), None),
            Some(AppData::Snapshot(snapshot)) => (None, Some(snapshot)),
            #[cfg(feature = "notation")]
            Some(AppData::Score { .. }) => (None, None),
            Some(AppData::Notes { .. } | AppData::Kept { .. }) | None => (None, None),
        };
        let empty = multitrack.is_none();
        let opened = self.app.call(
            &mut self.editing,
            &json!({"verb": "openMultitrack", "key": key,
                "workspace": workspace.path().to_string_lossy(),
                "project": self.project.as_ref().map(|p| p.to_string_lossy()),
                "multitrack": multitrack, "empty": empty,
                "rate": rate, "title": title, "transport": true, "chrome": chrome,
                "w": MULTITRACK_SIZE.0, "h": MULTITRACK_SIZE.1}),
        );
        let member = opened["member"]
            .as_u64()
            .and_then(|m| MemberId::try_from(m).ok())
            .ok_or_else(|| opened["error"].as_str().unwrap_or("not opened").to_string())?;
        self.windows.insert(
            def_id,
            Window {
                member,
                kind: AppKind::Multitrack,
                key: key.to_string(),
                document: path,
                snapshot,
                client_owned: false,
                keeps: false,
                save_to,
                ids: None,
                widgets: Vec::new(),
                workspace,
                left_in: None,
                kept_at: None,
                risked: false,
                actions: None,
                told_title: None,
                used: Default::default(),
                told_status: None,
                told_history: None,
                stood: None,
                empty: false,
            },
        );
        // the Save as form's widgets, numbered with the window's
        let dialogs = self.member_call(member, json!({"verb": "dialogs"}))["dialogs"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|n| n.as_str().map(str::to_string))
            .collect();
        Ok(dialogs)
    }

    /// **The score editor opened**, in its working folder, over the document
    /// a client handed over, the file at `path`, or a blank page: read here,
    /// by the engraver this application holds. Answers the names of the
    /// widgets the window numbers, each under the group it belongs to; a
    /// document that does not read opens nothing.
    #[cfg(feature = "notation")]
    fn open_score(
        &mut self,
        def_id: i32,
        key: &str,
        title: &str,
        path: Option<String>,
        data: Option<AppData>,
        save_to: Option<Option<String>>,
    ) -> Result<Vec<String>, String> {
        use clausters_notation::{sheet_to_mei, voice_to_sheet};
        let (mei, over, mut request) = match data {
            Some(AppData::Score { mei, over, request }) => (mei, over, request),
            _ => (None, None, json!({})),
        };
        // **nothing named is no document**, which is not a new score: the
        // window offers to make or open one
        if mei.is_none() && path.is_none() && over.is_none() && !request["sequence"].is_object() {
            request["empty"] = json!(true);
        }
        let contents = match (mei, &path) {
            (Some(mei), _) => mei,
            (None, Some(path)) => {
                let bytes = clausters_core::platform::files::read(path)
                    .map_err(|e| format!("{path}: {e}"))?;
                String::from_utf8(bytes).map_err(|e| format!("{path}: {e}"))?
            }
            _ => sheet_to_mei(&voice_to_sheet(&[], "4/4", "G2", "C")).map_err(|e| e.to_string())?,
        };
        let score = engraved(&contents)?;
        if let Some(path) = &path {
            let held = score.lock().unwrap_or_else(|e| e.into_inner());
            self.unread.extend(
                clausters_apps::file::unread_said(path, held.unread()).map(|l| (def_id, l)),
            );
        }
        // **a page over a sequence**: the sequence the script handed over, or
        // that of the window it stands beside, whose order it joins
        let sequence = self.sequence_of(&mut request, over)?;
        let (key, place) = self.placed(key, over);
        let opened = ScoreOpen {
            kind: AppKind::Score,
            key,
            place,
            title,
            document: path,
            save_to,
        };
        self.score_window(def_id, opened, score, sequence, request)
    }

    /// **The page over the box of notes `source` of multitrack window
    /// `parent`**: a score member over the very sequence the multitrack's
    /// boxes read, in the same context, so an edit in either is one history,
    /// as a roll over the box is.
    #[cfg(feature = "notation")]
    /// **A score window opened**: the member over `score` -- over `sequence`
    /// when there is one -- where `opened` places it, the window held, and
    /// the tools, dialogs and palettes it numbers, each under its group.
    #[cfg(feature = "notation")]
    fn score_window(
        &mut self,
        def_id: i32,
        opened: ScoreOpen<'_>,
        score: clausters_apps::score::Shared,
        sequence: Option<clausters_apps::notes::Shared>,
        mut request: Value,
    ) -> Result<Vec<String>, String> {
        let workspace = crate::host::workspace::Workspace::create("score")
            .map_err(|e| format!("the working folder: {e}"))?;
        request["title"] = json!(opened.title);
        for (name, size) in [("w", SCORE_SIZE.0), ("h", SCORE_SIZE.1)] {
            if !request[name].is_number() {
                request[name] = json!(size);
            }
        }
        let text = request.to_string();
        let ScoreOpen {
            kind,
            key,
            place,
            document,
            save_to,
            ..
        } = opened;
        let answer = match sequence {
            Some(sequence) => self
                .editing
                .open_score_over_at(place, &key, score, sequence, &text),
            None => self.editing.open_score_at(place, &key, score, &text),
        };
        let answer: Value = serde_json::from_str(&answer).map_err(|e| e.to_string())?;
        let member = answer["member"]
            .as_u64()
            .and_then(|m| MemberId::try_from(m).ok())
            .ok_or_else(|| answer["error"].as_str().unwrap_or("not opened").to_string())?;
        self.windows.insert(
            def_id,
            Window {
                member,
                kind,
                key,
                document,
                snapshot: None,
                client_owned: false,
                keeps: false,
                save_to,
                ids: None,
                widgets: Vec::new(),
                workspace,
                left_in: None,
                kept_at: None,
                risked: false,
                actions: None,
                told_title: None,
                used: Default::default(),
                told_status: None,
                told_history: None,
                stood: None,
                empty: false,
            },
        );
        let mut names = Vec::new();
        for (verb, group) in [
            ("tools", "tool"),
            ("dialogs", "dialog"),
            ("palettes", "palette"),
        ] {
            let listed = self.member_call(member, json!({"verb": verb}));
            names.extend(
                listed[verb]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .map(|name| format!("{group}:{name}")),
            );
        }
        Ok(names)
    }

    /// **The sequence a view opens over**: the one the window `over` shows,
    /// or the one handed over (`sequence`, taken out of `request`); `None`
    /// when neither is said.
    fn sequence_of(
        &self,
        request: &mut Value,
        over: Option<i32>,
    ) -> Result<Option<clausters_apps::notes::Shared>, String> {
        use clausters_apps::editing::Member;
        if let Some(over) = over {
            let member = self
                .windows
                .get(&over)
                .map(|w| w.member)
                .ok_or("the window it opens beside is gone")?;
            return match self.editing.member(member) {
                Some(Member::Notes(editor)) => Ok(Some(editor.sequence().clone())),
                #[cfg(feature = "notation")]
                Some(Member::Score(editor)) if editor.is_over() => Ok(editor.sequence().cloned()),
                _ => Err("the window it opens beside shows no sequence".into()),
            };
        }
        let Some(written) = request
            .as_object_mut()
            .and_then(|map| map.remove("sequence"))
            .filter(|written| !written.is_null())
        else {
            return Ok(None);
        };
        let sequence: clausters_document::EventSequence = serde_json::from_value(written)
            .map_err(|e| format!("not a sequence of events: {e}"))?;
        Ok(Some(Arc::new(Mutex::new(sequence))))
    }

    /// **Where a window goes among the undo orders**: beside the window `over`,
    /// under its key and in its order, or apart under `key`, its edits no step
    /// of any other window's.
    fn placed(&self, key: &str, over: Option<i32>) -> (String, clausters_apps::editing::Place) {
        use clausters_apps::editing::Place;
        match over.and_then(|over| self.windows.get(&over)) {
            Some(window) => (window.key.clone(), Place::Beside(window.member)),
            None => (key.to_string(), Place::Apart),
        }
    }

    /// **A roll a client opened**, in its working folder, over the sequence
    /// it handed over or the one a window of it already shows, whose order
    /// it joins.
    fn open_notes(
        &mut self,
        def_id: i32,
        key: &str,
        title: &str,
        path: Option<String>,
        data: Option<AppData>,
        save_to: Option<Option<String>>,
    ) -> Result<Vec<String>, String> {
        let (over, mut request) = match data {
            Some(AppData::Notes { over, request }) => (over, request),
            _ => (None, json!({})),
        };
        // **a file the host opened the roll over**, read as the roll's own
        // Open reads one
        if let Some(path) = &path {
            let bytes =
                clausters_core::platform::files::read(path).map_err(|e| format!("{path}: {e}"))?;
            let read =
                clausters_apps::notes::file::read(&bytes, self.editing.score_reader().as_ref())
                    .map_err(|e| format!("{path}: {e}"))?;
            self.unread
                .extend(clausters_apps::file::unread_said(path, &read.unread).map(|l| (def_id, l)));
            request["sequence"] = serde_json::to_value(read.sequence).map_err(|e| e.to_string())?;
        }
        let sequence = self
            .sequence_of(&mut request, over)?
            .unwrap_or_else(|| Arc::new(Mutex::new(clausters_apps::notes::blank())));
        let (key, place) = self.placed(key, over);
        let rate = f64::from(
            self.app
                .engine()
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .sample_rate(),
        );
        request["rate"] = json!(rate);
        request["title"] = json!(title);
        for (name, size) in [("w", ROLL_SIZE.0), ("h", ROLL_SIZE.1)] {
            if !request[name].is_number() {
                request[name] = json!(size);
            }
        }
        let opened: Value = serde_json::from_str(&self.editing.open_notes_at(
            place,
            &key,
            sequence,
            &request.to_string(),
        ))
        .map_err(|e| e.to_string())?;
        let member = opened["member"]
            .as_u64()
            .and_then(|m| MemberId::try_from(m).ok())
            .ok_or("the roll did not open")?;
        let workspace = crate::host::workspace::Workspace::create("roll")
            .map_err(|e| format!("the working folder: {e}"))?;
        self.windows.insert(
            def_id,
            Window {
                member,
                kind: AppKind::Notes,
                key,
                document: path,
                snapshot: None,
                client_owned: false,
                keeps: false,
                save_to,
                ids: None,
                widgets: Vec::new(),
                workspace,
                left_in: None,
                kept_at: None,
                risked: false,
                actions: None,
                told_title: None,
                used: Default::default(),
                told_status: None,
                told_history: None,
                stood: None,
                empty: false,
            },
        );
        Ok(self.roll_dialogs(member))
    }

    /// **The roll over the box of notes `source` of multitrack window
    /// `parent`**: a notes member over the very sequence the multitrack's
    /// boxes read, in the same context, so an edit in either is one history.
    fn open_roll(
        &mut self,
        def_id: i32,
        title: &str,
        source: u64,
        parent: i32,
    ) -> Result<Vec<String>, String> {
        use clausters_apps::editing::Member;
        let parent = self
            .windows
            .get(&parent)
            .map(|w| w.member)
            .ok_or("the multitrack's window is gone")?;
        let shared = match self.editing.member(parent) {
            Some(Member::Multitrack(editor)) => editor
                .sequence(clausters_document::SourceId(source))
                .filter(|sequence| {
                    !editor
                        .unread_sequences()
                        .iter()
                        .any(|gone| Arc::ptr_eq(gone, sequence))
                })
                .cloned()
                .ok_or("no box reads the sequence")?,
            _ => return Err("the window is not a multitrack's".into()),
        };
        let rate = f64::from(
            self.app
                .engine()
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .sample_rate(),
        );
        let request = json!({"rate": rate, "title": title, "w": 1000, "h": 520}).to_string();
        let opened: Value = serde_json::from_str(&self.editing.open_notes_in(
            parent,
            &format!("sequence:{source}"),
            shared,
            &request,
        ))
        .unwrap_or_default();
        let member = opened["member"]
            .as_u64()
            .and_then(|m| MemberId::try_from(m).ok())
            .ok_or("the roll did not open")?;
        let workspace = crate::host::workspace::Workspace::create("roll")
            .map_err(|e| format!("the working folder: {e}"))?;
        self.windows.insert(
            def_id,
            Window {
                member,
                kind: AppKind::Roll { source, parent: 0 },
                key: format!("sequence:{source}"),
                document: None,
                snapshot: None,
                client_owned: false,
                keeps: false,
                save_to: None,
                ids: None,
                widgets: Vec::new(),
                workspace,
                left_in: None,
                kept_at: None,
                risked: false,
                actions: None,
                told_title: None,
                used: Default::default(),
                told_status: None,
                told_history: None,
                stood: None,
                empty: false,
            },
        );
        Ok(self.roll_dialogs(member))
    }

    /// **The widgets a roll's window names for the host to number**: its
    /// dialog's, each under the dialog group.
    fn roll_dialogs(&mut self, member: MemberId) -> Vec<String> {
        self.member_call(member, json!({"verb": "dialogs"}))["dialogs"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(|name| format!("dialog:{name}"))
            .collect()
    }

    /// **A multitrack window bound**: the editor told its window, its
    /// transport row and its title, the window drawn, and the multitrack opened
    /// and sounded.
    fn bind_multitrack(
        &mut self,
        def_id: i32,
        member: MemberId,
        ids: &Value,
        document: Option<String>,
        save_to: Option<Option<String>>,
    ) {
        let controls = json!({"row": ids["row"], "rewind": ids["rewind"], "play": ids["play"],
            "stop": ids["stop"]});
        let form = json!({"dialog": ids["close_dialog"], "save": ids["close_save"],
            "discard": ids["close_discard"], "cancel": ids["close_cancel"]});
        // **A window that saves its multitrack asks before a close loses
        // work**: one over a file, or told where it writes. An untitled one
        // goes back to the script that handed it over, which keeps it.
        let asks = self.windows.get(&def_id).is_none_or(Window::asks);
        // **It saves unless it was opened read-only**: an untitled one too,
        // whose first Save asks where in the Save as form
        let saves = !matches!(save_to, Some(None));
        self.member_call(
            member,
            json!({"verb": "sync", "window": def_id, "controls": controls,
                "closeForm": form, "asks": asks, "saves": saves,
                "dialogs": ids["dialogs"]}),
        );
        let mut action = match document {
            Some(path) => json!({"verb": "open", "path": path, "window": true}),
            None => json!({"verb": "open", "window": true}),
        };
        if let Some(snapshot) = self
            .windows
            .get_mut(&def_id)
            .and_then(|window| window.snapshot.take())
        {
            action["snapshot"] = json!(snapshot);
        }
        if let Some(save_to) = save_to {
            action["saveTo"] = json!(save_to);
        }
        let ran = self.open_run(def_id, member, action);
        let mut first = Ran {
            member,
            token: 0,
            effects: vec![json!({"kind": "publish"})],
            end: ran.end.clone(),
        };
        first.effects.extend(ran.effects);
        // **The play cursor is the multitrack's transport's position**: the
        // one the window took as it opened.
        let transport = self.app.query(&mut self.editing, member, "transport")["transport"].clone();
        first
            .effects
            .push(json!({"kind": "transport", "transport": transport}));
        self.said(def_id, first, true);
    }

    /// What the file window `def_id` was opened over holds that its reading
    /// left out, said in the window once.
    fn unread_said(&mut self, def_id: i32) -> Option<Value> {
        let line = self.unread.remove(&def_id)?;
        Some(json!({"kind": "say", "reason": line, "news": true}))
    }

    /// **A window's file opened**, by its own token: when the open waits on
    /// work (its takes read into the engine), the openers' answers wait
    /// with it ([`App::opening`]).
    fn open_run(&mut self, def_id: i32, member: MemberId, action: Value) -> Ran {
        let token = self.next_token;
        self.next_token += 1;
        let ran = self.app.act(&mut self.editing, member, action, token, None);
        if ran.end.is_none() {
            self.opening.insert(def_id, (token, Vec::new()));
        }
        ran
    }

    /// [`ToApp::After`] sent back to the host.
    fn after(&self, def_id: i32, call: Value, to: ClientId, seq: i32) {
        self.out.send(
            self.editing.said(),
            FromApp::After {
                def_id,
                call,
                to,
                seq,
            },
        );
    }

    /// **The words held behind renders that ended**, sent back in their
    /// order; with `gone`, a window's whatever it waits on, since it went.
    fn release_behind(&mut self, gone: Option<i32>) {
        let (ready, held): (Vec<Behind>, Vec<Behind>) = std::mem::take(&mut self.behind)
            .into_iter()
            .partition(|b| gone == Some(b.def_id) || !self.app.rendering(b.member));
        self.behind = held;
        for b in ready {
            self.after(b.def_id, b.call, b.to, b.seq);
        }
    }

    /// The roll in window `def_id` goes to the box `region`.
    fn show_box(&mut self, def_id: i32, region: Option<String>) {
        let Some(member) = self.windows.get(&def_id).map(|w| w.member) else {
            return;
        };
        let action = json!({"verb": "box", "region": region});
        let ran = self.app.act(&mut self.editing, member, action, 0, None);
        self.said(def_id, ran, true);
    }

    /// The openers of window `def_id` answered, its file open or not.
    fn opened(&mut self, def_id: i32) {
        let Some((_, held)) = self.opening.remove(&def_id) else {
            return;
        };
        for (to, seq) in held {
            self.out.send(
                self.editing.said(),
                FromApp::After {
                    def_id,
                    call: json!({ "opened": def_id }),
                    to,
                    seq,
                },
            );
        }
    }

    /// The window's ids bound: the window synced, drawn, and its file opened.
    fn bind(&mut self, def_id: i32, ids: Value, widgets: Vec<i32>, title: &str) {
        let Some((member, empty, kind, document, save_to)) =
            self.windows.get_mut(&def_id).map(|w| {
                w.ids = Some(ids.clone());
                w.widgets = widgets;
                (
                    w.member,
                    w.empty,
                    w.kind,
                    w.document.take(),
                    w.save_to.take(),
                )
            })
        else {
            return;
        };
        match kind {
            AppKind::Multitrack => {
                return self.bind_multitrack(def_id, member, &ids, document, save_to);
            }
            AppKind::Roll { .. } | AppKind::Notes => {
                // **a roll no client holds is its sequence's only holder** --
                // one over a file, or over a conversion's copy -- so it has
                // a file and asks before a close loses work; a box's roll is
                // its multitrack's. Its Save writes where the host said, or
                // to the file it read.
                let asks =
                    kind == AppKind::Notes && self.windows.get(&def_id).is_none_or(Window::asks);
                let file = save_to.unwrap_or(document);
                self.member_call(
                    member,
                    json!({"verb": "sync", "window": def_id, "asks": asks, "path": file,
                        "title": title}),
                );
                // its own transport, taken now: what its play cursor reads
                let ran = self.open_run(def_id, member, json!({"verb": "open"}));
                let mut first = Ran {
                    member,
                    token: 0,
                    effects: vec![json!({"kind": "publish"})],
                    end: ran.end,
                };
                first.effects.extend(ran.effects);
                first.effects.extend(self.unread_said(def_id));
                self.said(def_id, first, true);
                if let Some(region) = self.boxes.remove(&def_id) {
                    self.show_box(def_id, Some(region));
                }
                return;
            }
            #[cfg(feature = "notation")]
            AppKind::Score => {
                let asks = self.windows.get(&def_id).is_none_or(Window::asks);
                // where its Save writes: the host's word when it said, or
                // the file it read
                let file = save_to.unwrap_or(document);
                let sync = json!({"verb": "sync", "window": def_id, "title": title, "path": file,
                    "asks": asks});
                self.member_call(member, sync);
                let ran = self.open_run(def_id, member, json!({"verb": "open"}));
                let mut first = Ran {
                    member,
                    token: 0,
                    effects: vec![json!({"kind": "publish"})],
                    end: ran.end,
                };
                first.effects.extend(ran.effects);
                first.effects.extend(self.unread_said(def_id));
                return self.said(def_id, first, true);
            }
            AppKind::Audio => {}
        }
        // **A window no client holds is the work's only holder**, and asks
        // before unsaved work goes
        let asks = self.windows.get(&def_id).is_none_or(Window::asks);
        self.member_call(
            member,
            json!({"verb": "sync", "window": def_id, "title": title, "asks": asks}),
        );
        self.member_call(member, json!({"verb": "attach_view"}));
        let mut first = Ran {
            member,
            token: 0,
            effects: vec![json!({"kind": "publish"})],
            end: Some(Ok(Value::Null)),
        };
        let ran = self.open_run(
            def_id,
            member,
            json!({"verb": "open", "empty": empty, "window": true}),
        );
        first.effects.extend(ran.effects);
        first.end = ran.end;
        // **The play cursor is the editor's transport's position**: taken as
        // the open starts, which a render of the file's peaks may outlast.
        let transport = self.app.query(&mut self.editing, member, "transport")["transport"].clone();
        first
            .effects
            .push(json!({"kind": "transport", "transport": transport}));
        self.said(def_id, first, true);
    }

    /// A gesture: a paste or a mix takes its clipboard lease first, as a
    /// client's does.
    fn event(&mut self, def_id: i32, addr: &str, args: Vec<Value>) {
        let Some(member) = self.windows.get(&def_id).map(|w| w.member) else {
            return;
        };
        // **a row chosen in the list of the history is the host's already**:
        // the list is told where the walk ended, wherever that is
        let list = self.editing.window_history(member).map(|(list, _)| list);
        if let (Some(list), Some(window)) = (list, self.windows.get_mut(&def_id))
            && args.first() == Some(&json!(list))
        {
            window.told_history = None;
        }
        let (args, lease) = self.editing.exchange_event(args, Default::default());
        let action = json!({"verb": "event", "addr": addr, "window": true, "args": args});
        let ran = self.app.act(&mut self.editing, member, action, 0, lease);
        // a run that waits on a render is the hand's when it lands
        if ran.end.is_none() {
            self.handed.insert(member);
        }
        self.said(def_id, ran, true);
    }

    /// **What the reader chose now, in every window open over its
    /// application** (`changed`, by application and key), through the verbs
    /// and the calls a hand and a client move a window by
    /// ([`clausters_apps::editing::preferences::applied`]): the window
    /// answers each as it answers them, so it is drawn and its menus read as
    /// it now stands.
    fn apply_preferences(
        &mut self,
        changed: &std::collections::BTreeMap<String, serde_json::Map<String, Value>>,
    ) {
        use clausters_apps::preferences::Applied;
        if changed.is_empty() {
            return;
        }
        let mut windows: Vec<(i32, MemberId, AppKind)> = self
            .windows
            .iter()
            .map(|(id, w)| (*id, w.member, w.kind))
            .collect();
        windows.sort_unstable_by_key(|(id, ..)| *id);
        for (def_id, member, kind) in windows {
            let Some(moved) = changed.get(super::audio_editor::app_name(kind)) else {
                continue;
            };
            for applied in clausters_apps::editing::preferences::applied(
                super::audio_editor::app_name(kind),
                moved,
            ) {
                match applied {
                    Applied::Choose(verb) => self.window_verb(def_id, member, &verb),
                    Applied::Turn(verb, on) => {
                        let actions = self.app.call(
                            &mut self.editing,
                            &json!({"verb": "actions", "member": member}),
                        );
                        // a switch the window does not have, or one that
                        // stands as chosen, is left
                        if actions[&verb]["checked"]
                            .as_bool()
                            .is_some_and(|checked| checked != on)
                        {
                            self.window_verb(def_id, member, &verb);
                        }
                    }
                    Applied::Act(mut action) => {
                        action["window"] = json!(true);
                        let ran = self.app.act(&mut self.editing, member, action, 0, None);
                        if ran.end.is_none() {
                            self.handed.insert(member);
                        }
                        self.said(def_id, ran, true);
                    }
                }
            }
        }
    }

    /// **One call of the door**: a member's verb or a query answered at
    /// once, an action carried as far as it goes and answered when it ends.
    fn call(&mut self, def_id: i32, call: &Value, reply: Reply) {
        let Some(member) = self.windows.get(&def_id).map(|w| w.member) else {
            return self.answer(
                reply,
                Err((
                    "runtime".into(),
                    format!("window {def_id} holds no application"),
                )),
            );
        };
        if let Some(request) = call.get("member") {
            let answer = self.member_call(member, request.clone());
            self.say_actions(def_id);
            self.answer(reply, Ok(answer));
        } else if let Some(region) = call.get("roll") {
            // **a box's roll, asked by a client**: the window it is in,
            // opened if none is, answered by the host once it is there
            use clausters_apps::editing::Member;
            let named = match region {
                Value::String(named) => named.clone(),
                other => other.to_string(),
            };
            let source = match self.editing.member(member) {
                Some(Member::Multitrack(editor)) => editor.roll_source(&named),
                _ => None,
            };
            match source {
                Some(source) => self.out.send(
                    self.editing.said(),
                    FromApp::Roll {
                        parent: def_id,
                        source,
                        region: Some(named),
                        reply: Some(reply),
                    },
                ),
                None => self.answer(
                    reply,
                    Err(("value".into(), "the box holds no notes".into())),
                ),
            }
        } else if call.get("read").is_some() {
            // **what the window holds, whole**, in this one turn
            let answer = self.editing.read(member);
            self.answer(reply, Ok(answer));
        } else if let Some(query) = call["query"].as_str() {
            // what the window reads of the editor: its transport, its
            // actions, the history of the file in focus, the context's
            // version
            let answer = match query {
                "version" => json!({"version": self.editing.version()}),
                "actions" => self.app.call(
                    &mut self.editing,
                    &json!({"verb": "actions", "member": member}),
                ),
                "history" => self.app.call(
                    &mut self.editing,
                    &json!({"verb": "state", "member": member}),
                ),
                _ => self.app.query(&mut self.editing, member, query),
            };
            self.answer(reply, Ok(answer));
        } else if let Some(Value::Object(action)) = call.get("do") {
            let mut action = Value::Object(action.clone());
            action["window"] = json!(true);
            // **a read of a take that names no file** is written to the
            // host's folder for reads
            if action["verb"] == "write"
                && action["request"]["path"].as_str().is_none_or(str::is_empty)
            {
                match self.read_path(def_id) {
                    Ok(path) => action["request"]["path"] = json!(path),
                    Err(error) => return self.answer(reply, Err(("runtime".into(), error))),
                }
            }
            let token = self.next_token;
            self.next_token += 1;
            let ran = self.app.act(&mut self.editing, member, action, token, None);
            let answered = match ran.end.as_ref().map(ended) {
                Some(answer) => Some((reply, answer)),
                None => {
                    self.asked.insert(token, (def_id, reply));
                    None
                }
            };
            // **The window is told before the client is answered**: a
            // client acts on the answer at once (a verb after a selection),
            // and the host must already hold what the run left, the actions'
            // readings with it, or it answers the next ask from before.
            self.said(def_id, ran, false);
            if let Some((reply, answer)) = answered {
                self.answer(reply, answer);
            }
        } else {
            self.answer(
                reply,
                Err((
                    "value".into(),
                    "a call is a member's verb, a query or an action".into(),
                )),
            );
        }
    }

    /// **Where a read of window `def_id`'s take is written** when its client
    /// names no file: in the host's folder for reads, named by the window
    /// and the version it reads.
    fn read_path(&mut self, def_id: i32) -> Result<String, String> {
        if self.reads.is_none() {
            let made = crate::host::workspace::Workspace::create("reads")
                .map_err(|e| format!("no folder to write the read in: {e}"))?;
            self.reads = Some(made);
        }
        let folder = self.reads.as_ref().map(|w| w.path().to_path_buf());
        let named = format!("{def_id}-{}.wav", self.editing.version());
        Ok(folder
            .unwrap_or_default()
            .join(named)
            .to_string_lossy()
            .into_owned())
    }

    /// Every run whose render landed carried on, and said.
    fn landed(&mut self) {
        let before = self.editing.version();
        if let Some(ran) = self.app.go_on(&mut self.editing) {
            self.took(before, ran);
            self.engine_moved();
        }
        for (open, what) in self.app.device_said() {
            self.out.send(Vec::new(), FromApp::Device { open, what });
        }
        let landed = self.app.landed(&mut self.editing);
        self.took(before, landed);
    }

    /// **The engine booted again with `config`** and every window's
    /// application back on it, or as it was: the host reads the engine that is
    /// there now, whichever it is.
    fn boot(&mut self, config: &EngineConfig) {
        let before = self.editing.version();
        let (taken, ran) = self.app.reopen(&mut self.editing, config);
        self.took(before, ran);
        self.engine_moved();
        self.out.send(Vec::new(), FromApp::Booted(taken));
    }

    /// The host told of the engine there is now.
    fn engine_moved(&mut self) {
        let engine = Arc::clone(self.app.engine());
        let (reading, shm) = {
            let engine = engine.lock().unwrap_or_else(|e| e.into_inner());
            (engine.reading(), engine_segment(&engine))
        };
        self.out.send(
            Vec::new(),
            FromApp::Engine {
                reading,
                shm,
                engine,
            },
        );
    }

    /// What the members came to on their own since version `before`, said to
    /// the host.
    fn took(&mut self, before: i64, landed: Vec<Ran>) {
        let mut hands = false;
        for ran in landed {
            let Some(def_id) = self
                .windows
                .iter()
                .find(|(_, w)| w.member == ran.member)
                .map(|(id, _)| *id)
            else {
                continue;
            };
            // **A client's action answered as it ends**, to the client
            let asked = match ran.end {
                Some(_) => self.asked.remove(&ran.token).map(|(_, reply)| reply),
                None => None,
            };
            let say = asked.is_none();
            let hand = ran.end.is_some() && self.handed.remove(&ran.member);
            let answered = match (asked, &ran.end) {
                (Some(reply), Some(end)) => Some((reply, ended(end))),
                _ => None,
            };
            let opened = ran.end.is_some()
                && self
                    .opening
                    .get(&def_id)
                    .is_some_and(|(token, _)| *token == ran.token);
            // the window first: a client answered acts on what it drew
            self.said(def_id, ran, say);
            if let Some((reply, answer)) = answered {
                self.answer(reply, answer);
            }
            if opened {
                self.opened(def_id);
            }
            hands |= hand;
        }
        self.release_behind(None);
        // **a hand's edit that rendered is told as it lands**, and so is a
        // recording, which lands after whoever began it was answered; what a
        // client's action or an open moved is its asker's to know
        if self.app.take_recorded() || hands {
            self.tell();
        } else if self.editing.version() != before {
            self.told = self.editing.version();
        }
    }

    /// **A run said to the host**, with the drawing its effects need: a
    /// `publish` carrying the window's tree and a `resync` every widget's
    /// props, and the actions' readings when they moved.
    fn said(&mut self, def_id: i32, ran: Ran, say: bool) {
        let mut effects = Vec::with_capacity(ran.effects.len());
        for mut effect in ran.effects {
            match effect["kind"].as_str().unwrap_or_default() {
                "publish" => effect["def"] = self.window_def(def_id),
                // **the document a client handed over is let go**: it is
                // handed back, and the client goes on holding the window
                // and hearing its changes, but keeps nothing of what it
                // holds now, so the window asks before a close loses it; a
                // document no client held is nobody's to hand back, and the
                // host still hears of it, for the rolls opened from it to go
                "released" => {
                    let Some(window) = self.windows.get_mut(&def_id) else {
                        continue;
                    };
                    // what it let go of is nobody's to bring forward
                    #[cfg(feature = "notation")]
                    if window.kind == AppKind::Score {
                        window.document = None;
                    }
                    // the client still holds the window, and hears it, but
                    // keeps none of what it holds now
                    let handed = window.client_owned;
                    window.keeps = false;
                    effect["handed"] = json!(handed);
                    if handed {
                        let member = window.member;
                        self.member_call(member, json!({"verb": "sync", "asks": true}));
                    }
                }
                "resync" => effect["props"] = self.props(def_id),
                // a box of notes asked for its roll: the host makes its
                // window
                "open" => {
                    if let Some(source) = effect["source"].as_u64() {
                        self.out.send(
                            Vec::new(),
                            FromApp::Roll {
                                parent: def_id,
                                source,
                                region: effect["region"].as_str().map(str::to_string),
                                reply: None,
                            },
                        );
                    }
                    continue;
                }
                // files for an application to open, each in a window of
                // its own
                "open_files" => {
                    let app = effect["app"].as_str().unwrap_or_default().to_string();
                    for path in effect["paths"].as_array().into_iter().flatten() {
                        if let Some(path) = path.as_str() {
                            self.out.send(
                                Vec::new(),
                                FromApp::Open {
                                    from: def_id,
                                    app: app.clone(),
                                    path: path.to_string(),
                                },
                            );
                        }
                    }
                    continue;
                }
                // files a render left on the disk
                "wrote" => {
                    for path in effect["paths"].as_array().into_iter().flatten() {
                        if let Some(path) = path.as_str() {
                            self.out.send(Vec::new(), FromApp::Used(path.to_string()));
                        }
                    }
                    continue;
                }
                // a conversion's copy: the host makes its window
                "converted" => {
                    self.out.send(
                        Vec::new(),
                        FromApp::Converted {
                            sequence: effect["sequence"].take(),
                            title: effect["title"].as_str().unwrap_or("Notes").to_string(),
                        },
                    );
                    continue;
                }
                // a score's render as a MIDI file, with the roll's writer
                #[cfg(feature = "notation")]
                "export" => {
                    let path = effect["path"].as_str().unwrap_or_default().to_string();
                    let clip = effect["format"] == "clip";
                    let written = (self.editing.no_other_holds(&path, None, None))
                        .and_then(|()| {
                            serde_json::from_value(effect["sequence"].take())
                                .map_err(|e| e.to_string())
                        })
                        .map(|sequence| clausters_apps::notes::file::midi_file(&sequence, clip))
                        .and_then(|data| {
                            clausters_core::platform::files::write(&path, data)
                                .map_err(|e| format!("{path}: {e}"))
                        });
                    match written {
                        Ok(()) => {
                            self.out.send(Vec::new(), FromApp::Used(path));
                            continue;
                        }
                        Err(why) => {
                            effect = json!({"kind": "say", "reason": why});
                        }
                    }
                }
                _ => {}
            }
            effects.push(effect);
        }
        effects.extend(self.retitled(def_id));
        if let Some(items) = self.status(def_id) {
            effects.push(json!({"kind": "set", "widget": def_id,
                "props": {"status_items": items}}));
        }
        effects.extend(self.history(def_id));
        if let Some((did, step)) = self.did(def_id) {
            effects.push(json!({"kind": "did", "text": did, "step": step}));
        }
        let actions = self.actions(def_id);
        self.out.send(
            self.editing.said(),
            FromApp::Ran {
                def_id,
                effects,
                actions,
                end: ran.end,
                say,
            },
        );
        // **what one window did moves what the others offer**: two windows
        // over one structure walk one history, so an edit in one is what an
        // undo in the other takes back, and its menu and key must say so
        let others: Vec<i32> = self
            .windows
            .keys()
            .copied()
            .filter(|w| *w != def_id)
            .collect();
        for other in others {
            self.say_actions(other);
        }
    }

    /// The window's tree, drawn with the ids it was numbered with.
    fn window_def(&mut self, def_id: i32) -> Value {
        let Some((member, Some(mut ids))) =
            self.windows.get(&def_id).map(|w| (w.member, w.ids.clone()))
        else {
            return Value::Null;
        };
        ids["verb"] = json!("window");
        let mut tree = self.member_call(member, ids);
        // **the title as the work stands**, its unsaved mark with it: a tree
        // drawn again keeps what the window says of its work
        if let (Some(title), Some(window)) = (
            self.editing.window_title(member),
            self.windows.get_mut(&def_id),
        ) && tree.is_object()
        {
            // and its file's path, what its page's tab says under the hand
            let tip = self.editing.document_path(member).unwrap_or_default();
            tree["title"] = json!(title);
            tree["dock_tip"] = json!(tip);
            window.told_title = Some((title, tip.clone()));
            self.shown_file(def_id, tip);
        }
        // **which document it shows**: another one takes none of the view a
        // hand made of the one before
        if let Some(document) = self.editing.window_document(member)
            && tree.is_object()
        {
            tree["document"] = json!(document);
        }
        // **what its status bar says of what it holds**: the file's rate,
        // depth and format, the multitrack's rate and depth
        if let (Some(items), Some(window)) = (
            self.editing.window_status(member),
            self.windows.get_mut(&def_id),
        ) && tree.is_object()
        {
            tree["status_items"] = items.clone();
            window.told_status = Some(items);
        }
        // **the list of its history**, whose entries the context keeps
        if let Some((list, props)) = self.editing.window_history(member)
            && let Some(window) = self.windows.get_mut(&def_id)
            && fill(&mut tree, list, &props)
        {
            window.told_history = Some(props);
        }
        // where its history stands before the first turn
        let stands = self.editing.stands(member);
        if let Some(window) = self.windows.get_mut(&def_id)
            && window.stood.is_none()
        {
            window.stood = stands;
        }
        // **whether it asks before a close loses its work**, read the one
        // way for every application ([`clausters_apps::closing::window_asks`]):
        // a window drawn without it closed at once, whatever it held
        if let Some(asks) = self.editing.window_asks(member)
            && tree.is_object()
        {
            tree["ask_close"] = json!(asks);
        }
        tree
    }

    /// Every widget's props, as a history step leaves them.
    fn props(&mut self, def_id: i32) -> Value {
        let Some((member, widgets)) = self
            .windows
            .get(&def_id)
            .map(|w| (w.member, w.widgets.clone()))
        else {
            return json!([]);
        };
        // **the panels the window composed beside its views** say nothing to
        // a widget's own `props`: what a script's edit moved in a mixer, an
        // inspector or an effects panel is the editor's resync to say, as it
        // says it after a history step
        let told = self.member_call(member, json!({"verb": "resync"}));
        let mut corrected: std::collections::HashMap<i64, Value> = told["corrections"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|c| Some((c["widget"].as_i64()?, c["props"].clone())))
            .collect();
        let mut props: Vec<Value> = Vec::with_capacity(widgets.len());
        // **what the window itself is told goes first**, as the editor says
        // it: the parameters it declares are what the views after it name
        let window = i64::from(def_id);
        props.extend(corrected.remove(&window).map(|said| json!([window, said])));
        for widget in &widgets {
            let own = self.member_call(member, json!({"verb": "props", "widget": widget}));
            let said = corrected.remove(&i64::from(*widget));
            let empty = own.as_object().is_none_or(serde_json::Map::is_empty);
            match (empty, said) {
                (true, Some(said)) => props.push(json!([widget, said])),
                _ => props.push(json!([widget, own])),
            }
        }
        props.extend(
            corrected
                .into_iter()
                .map(|(widget, said)| json!([widget, said])),
        );
        Value::Array(props)
    }

    /// The window's actions, when they moved since they were last said.
    fn actions(&mut self, def_id: i32) -> Option<Value> {
        let member = self.windows.get(&def_id)?.member;
        let actions = self.app.call(
            &mut self.editing,
            &json!({"verb": "actions", "member": member}),
        );
        let window = self.windows.get_mut(&def_id)?;
        if window.actions.as_ref() == Some(&actions) || !actions.is_object() {
            return None;
        }
        window.actions = Some(actions.clone());
        Some(actions)
    }

    /// **The title window `def_id` shows, and its file's path, when either
    /// moved**: its own, marked while it holds unsaved work
    /// ([`Editing::window_title`]), and the path its page's tab says
    /// ([`Editing::document_path`]); nothing when they read as they were
    /// last set.
    fn title(&mut self, def_id: i32) -> Option<(String, String)> {
        let member = self.windows.get(&def_id)?.member;
        let title = self.editing.window_title(member)?;
        let tip = self.editing.document_path(member).unwrap_or_default();
        let told = (title, tip);
        let window = self.windows.get_mut(&def_id)?;
        if window.told_title.as_ref() == Some(&told) {
            return None;
        }
        window.told_title = Some(told.clone());
        self.shown_file(def_id, told.1.clone());
        Some(told)
    }

    /// The effect that sets window `def_id`'s title and its page's tip, when
    /// they moved.
    fn retitled(&mut self, def_id: i32) -> Option<Value> {
        let (title, tip) = self.title(def_id)?;
        Some(json!({"kind": "set", "widget": def_id,
            "props": {"title": title, "dock_tip": tip}}))
    }

    /// **Window `def_id` shows the file at `path`** (empty for none), opened
    /// or saved there: the first time, the host has it among the files used
    /// recently, whoever opened it and however.
    fn shown_file(&mut self, def_id: i32, path: String) {
        let Some(window) = self.windows.get_mut(&def_id) else {
            return;
        };
        if !path.is_empty() && window.used.insert(path.clone()) {
            self.out.send(Vec::new(), FromApp::Used(path));
        }
    }

    /// **What window `def_id`'s status bar says, when it moved**
    /// ([`Editing::window_status`]): nothing when it reads as it was last
    /// set.
    fn status(&mut self, def_id: i32) -> Option<Value> {
        let member = self.windows.get(&def_id)?.member;
        let items = self.editing.window_status(member)?;
        let window = self.windows.get_mut(&def_id)?;
        if window.told_status.as_ref() == Some(&items) {
            return None;
        }
        window.told_status = Some(items.clone());
        Some(items)
    }

    /// **What the turn of window `def_id` that ends did to its history**, in
    /// the entry's words: what its status bar says where the hand's report
    /// said nothing of it, and the entry an undo or a redo stepped over, which
    /// their line names.
    fn did(&mut self, def_id: i32) -> Option<(String, Option<String>)> {
        let member = self.windows.get(&def_id)?.member;
        let stands = self.editing.stands(member)?;
        let window = self.windows.get_mut(&def_id)?;
        let did =
            (window.stood.as_ref()).and_then(|was| Some((stands.since(was)?, stands.step(was))));
        window.stood = Some(stands);
        did
    }

    /// **What window `def_id`'s list of the history shows, when it moved**
    /// ([`Editing::window_history`]): the effect that sets it, or nothing
    /// when it reads as it was last set or is hidden.
    fn history(&mut self, def_id: i32) -> Option<Value> {
        let member = self.windows.get(&def_id)?.member;
        let shown = self.editing.window_history(member);
        let window = self.windows.get_mut(&def_id)?;
        let Some((list, props)) = shown else {
            window.told_history = None;
            return None;
        };
        if window.told_history.as_ref() == Some(&props) {
            return None;
        }
        window.told_history = Some(props.clone());
        Some(json!({"kind": "set", "widget": list, "props": props}))
    }

    /// **The play tools follow their transports**: a window whose transport
    /// started or stopped rolling since it was last looked at says its
    /// actions again, the play tool's icon with them ([`Editing::rolling`]).
    /// What it reads is the engine's word on each transport, so this costs a
    /// look per window at the loop's pace and nothing else.
    fn transports(&mut self) {
        let windows: Vec<(i32, MemberId)> =
            self.windows.iter().map(|(id, w)| (*id, w.member)).collect();
        self.rolled.retain(|id, _| self.windows.contains_key(id));
        for (def_id, member) in windows {
            let Some(rolling) = self.editing.rolling(member) else {
                continue;
            };
            if self.rolled.insert(def_id, rolling) != Some(rolling) {
                self.say_actions(def_id);
            }
        }
    }

    /// The title, the actions and the list of the history said on their own,
    /// after a call that may have moved them: a box's roll edits its
    /// multitrack, whose title has the mark of unsaved work.
    fn say_actions(&mut self, def_id: i32) {
        let mut effects: Vec<Value> = self.retitled(def_id).into_iter().collect();
        effects.extend(self.history(def_id));
        // a roll keeps to its box, which a turn of the multitrack's may trim
        if let Some(member) = self.windows.get(&def_id).map(|w| w.member) {
            let told = self.editing.follow_box(member);
            if told != clausters_editing::conversation::Answer::Silent {
                effects.push(json!({"kind": "echo", "answer": told}));
            }
        }
        // another window's edit is that window's to say
        self.did(def_id);
        let actions = self.actions(def_id);
        if !effects.is_empty() || actions.is_some() {
            self.out.send(
                self.editing.said(),
                FromApp::Ran {
                    def_id,
                    effects,
                    actions,
                    end: None,
                    say: false,
                },
            );
        }
    }

    fn answer(&self, reply: Reply, answer: Result<Value, (String, String)>) {
        match reply {
            #[cfg(test)]
            Reply::Local(tx) => {
                let _ = tx.send(answer);
            }
            Reply::Client(to, seq, _) => {
                self.out
                    .send(self.editing.said(), FromApp::Reply { to, seq, answer });
            }
        }
    }

    /// The window is the application's no longer: its renders are called
    /// off, what a client still waited on ends with it, and its working
    /// folder goes with it, dropped.
    fn forget(&mut self, def_id: i32) {
        self.boxes.remove(&def_id);
        if let Some(window) = self.windows.remove(&def_id) {
            self.app.forget(&mut self.editing, window.member);
            // **the last view a client opened over a structure**: nothing
            // walks its order again, and it was handed back with the close
            let last = !self.windows.values().any(|w| w.key == window.key);
            let hosted = !matches!(
                window.kind,
                AppKind::Audio | AppKind::Multitrack | AppKind::Roll { .. }
            );
            if last && hosted {
                self.editing.close_order_of(window.member);
            }
            // only this window's: another's goes on waiting for its render
            let gone: Vec<u64> = self
                .asked
                .iter()
                .filter(|(_, (window, _))| *window == def_id)
                .map(|(token, _)| *token)
                .collect();
            let gone: Vec<Reply> = gone
                .into_iter()
                .filter_map(|token| self.asked.remove(&token))
                .map(|(_, reply)| reply)
                .collect();
            for reply in gone {
                self.answer(
                    reply,
                    Err(("runtime".to_string(), "the window closed".to_string())),
                );
            }
            // its close was asked about, or it had nothing to lose
            window.workspace.keep_none();
            self.outlived.push(window.workspace);
            if let Some(left) = window.left_in {
                left.keep_none();
                self.outlived.push(left);
            }
        }
        // its openers answered: what they find is a window that closed
        self.opened(def_id);
        self.release_behind(Some(def_id));
        let editing = &self.editing;
        self.outlived
            .retain(|workspace| editing.reads_under(workspace.path()));
    }
}

/// An action's end as the door answers it.
fn ended(end: &Result<Value, Raised>) -> Result<Value, (String, String)> {
    end.clone()
        .map_err(|raised| (raised.kind.clone(), raised.message.clone()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(widget: i32, seq: i64, value: Value, step: bool) -> ToApp {
        ToApp::Event {
            def_id: 1,
            addr: "/gui_event".into(),
            args: vec![json!(widget), json!(seq), json!(0), value],
            about: if step {
                Waiting::State(widget)
            } else {
                Waiting::Act(Some(widget))
            },
        }
    }

    fn seqs(asks: &[ToApp]) -> Vec<i64> {
        asks.iter()
            .map(|ask| match ask {
                ToApp::Event { args, .. } => args[1].as_i64().unwrap(),
                _ => -1,
            })
            .collect()
    }

    /// **The values a hand moved past are left out**, each control's own,
    /// and every act is kept in its order; a verb of the window's is an act
    /// of all of them, so what it acts on was carried out before it.
    #[test]
    fn a_value_a_newer_one_waits_behind_is_left_out() {
        let asks = vec![
            event(10, 1, json!(0.1), true),
            event(11, 2, json!(0.5), true),
            event(10, 3, json!(0.2), true),
            event(12, 4, json!(1), false),
            event(12, 5, json!(0), false),
            event(10, 6, json!("release"), false),
            event(11, 7, json!(0.6), true),
            event(10, 8, json!(0.3), true),
            ToApp::Event {
                def_id: 1,
                addr: "/gui_event".into(),
                args: vec![json!(1), json!(9), json!(0), json!("undo")],
                about: Waiting::Act(None),
            },
            event(10, 10, json!(0.4), true),
        ];
        assert_eq!(seqs(&moot_dropped(asks)), [3, 4, 5, 6, 7, 8, 9, 10]);
    }
}
