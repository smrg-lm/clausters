//! **The editor's application**: its files, its session, its panels, its
//! menus and its dialogs, as a client of the host it links.
//!
//! Everything it shows is a window of the host's dock: one per open file (a
//! `code` element, with a dialog of its own for the questions asked about
//! it), the post window, the documentation, the preferences and the
//! environments. It says what to show the way a script does and reads back
//! what the hand did (`wire`), so the host draws and edits and this only
//! decides: what a verb does, what the session is asked, what is saved.

mod project;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::Receiver;

use clausters_core::wire::osc::OscType;
use serde_json::{Value, json};

use clausters_apps::preferences::{Row, Said as Asked, Section, Shown};
use clausters_apps::{closing, dock_layout};

use crate::config;
use crate::docs::Book;
use crate::filedialog::{self, Form};
use crate::platform::{self, Language, MonoFamily, Offers, Platform, Purpose, Read};
use crate::preferences;
use crate::settings::{Settings, ThemePref, WORKSPACE_KEY, Workspace};
use crate::wire::{self, Link, Said};
use clausters_apps::forms::{PATH, buttons, caption, field, footer_of, help, number};
use clausters_editing::verbs::OPEN_RECENT_PROJECT;

/// What reaches the application's thread.
pub enum Msg {
    /// What the host said.
    Host(Said),
    /// One message of the session's driver.
    Py(Value),
    /// The session's process started.
    PyStart {
        generation: u64,
        env: Option<String>,
    },
    /// The session's process ended.
    PyExit { generation: u64, code: Option<i32> },
    /// An environment operation ended.
    EnvsDone(Result<(), String>),
    /// The documentation, read.
    Docs(Result<Docs, String>),
    /// Time to ask the dock again whether every pane has arrived.
    Arrange,
    /// What the files would lose is handed to the host to keep
    /// ([`App::keep`]).
    Keep,
    /// The system's monospaced families, found.
    Fonts(Vec<MonoFamily>),
    /// A file read for a tab, or why it could not be.
    Read {
        path: PathBuf,
        why: Read,
        text: Result<String, String>,
    },
    /// **A folder looked at**: whether it is a project, or why it cannot be
    /// said or could not be made one.
    Project {
        folder: PathBuf,
        found: Result<bool, String>,
    },
    /// Time to ask the dock again whether the project's panel has arrived.
    PlaceProject,
    /// The save of the code `code` written to `path`, or why it was not.
    Written {
        path: PathBuf,
        code: i32,
        done: Result<(), String>,
    },
    /// The startup code to run, or why it could not be read.
    Startup(Result<String, String>),
    /// The user's startup file made, or why it could not be.
    StartupMade(Result<(), String>),
}

/// Every book and every document.
/// Every book, every document, and the folder each book's documents were
/// read from, by the prefix their paths start with (where a picture a page
/// names is read from).
pub type Docs = (
    Vec<Book>,
    BTreeMap<String, String>,
    BTreeMap<String, String>,
);

/// **The name of the editor's page in the dock**, the code editor's short
/// name beside the applications' (`Roll`, `Score`, `Audio`, `Tracks`): the
/// editor names the page its panes are on, which the host opens under a
/// name of its own for every dock.
const PAGE: &str = "Code";

/// **The language a file in no language of the session is given**: plain
/// text, which the code element colours and indents as nothing.
const PLAIN: &str = "plain";

// -- the fixed windows, and the ids of what is inside them

/// **Where the editor's ids start**: past the window a client allocates its
/// widgets from (1000 and a million after it) and the ids below 1000 a
/// script picks by hand, since the session's windows open on this host too.
const IDS: i32 = 1 << 24;

/// **The `seq` the editor lists the applications' windows under**, when a
/// session ended: its other asks of the application door answer under `0`.
const ORPHANS: i32 = 1;

const POST_WIN: i32 = IDS + 1;
const POST: i32 = IDS + 2;
const DOCS_WIN: i32 = IDS + 3;
const DOCS: i32 = IDS + 4;
/// The application's bar, along the dock's top: the menu and the tools.
const BAR_WIN: i32 = IDS + 5;
/// The bar's height.
const BAR_H: &str = "bar_h";
/// The side of one of the bar's tools.
const TOOL: &str = "button_sm_h";
/// The application's footer, along the dock's bottom: the dock's status
/// bar, which says the session's state.
const FOOT_WIN: i32 = IDS + 11;

/// The line between the bar's menu titles and its tools.
const BAR_LINE: i32 = IDS + 18;
/// The room that pushes the applications' buttons to the bar's end.
const BAR_SPACE: i32 = IDS + 13;
/// **The applications the bar opens**, one button each at its end, each a
/// new page holding a new, empty one: the button's id, the application's
/// name as the host opens it (`/gui_app_open`), its icon and its tip.
const APPS: [(i32, &str, &str, &str); 4] = [
    (IDS + 14, "multitrack", "layers", "New multitrack"),
    (IDS + 15, "score", "music", "New score"),
    (IDS + 16, "notes", "keyboard-music", "New notes"),
    (IDS + 17, "audio", "audio-waveform", "New audio"),
];
/// The preferences' dialog, and where its widgets are numbered from.
const PREFS_DIALOG: i32 = IDS + 100;

/// The environments' dialog.
const ENVS_DIALOG: i32 = IDS + 40;
const ENVS_LIST: i32 = IDS + 42;
const ENVS_SOURCE: i32 = IDS + 71;
const ENVS_NAME: i32 = IDS + 72;
const ENVS_CREATE: i32 = IDS + 73;
const ENVS_STATUS: i32 = IDS + 74;
const ENVS_CLOSE: i32 = IDS + 75;
/// The question before an environment is deleted, over the dialog.
const ENVS_ASK: i32 = IDS + 76;
const ENVS_DELETE: i32 = IDS + 77;
const ENVS_KEEP: i32 = IDS + 78;
/// The rows of the list, redefined whole: ten ids a row from here.
const ENVS_ROWS: i32 = IDS + 300;
/// Where the nodes of the two dialogs with no role of their own are
/// numbered from.
/// What the startup code's evaluation names as its file, which the page's
/// session tells its code intelligence by.
const STARTUP_FILE: &str = "<startup code>";
/// The nodes with no role of the project's panel.
const PROJECT_SPARE: i32 = IDS + 200;
const ENVS_SPARE: i32 = IDS + 150;

/// **The pane where the tabs are while none is open**, and where its nodes
/// are numbered from: it keeps their place in the dock until a file takes
/// it.
const EMPTY_WIN: i32 = IDS + 260;
const EMPTY_SPARE: i32 = IDS + 261;

/// A file window's ids, from its base: the window, its column, the code,
/// the stack its dialog is a page of, the empty page, the dialog, its text,
/// its row of buttons and the two buttons.
const FILE_BASE: i32 = IDS + 1000;
const FILE_STRIDE: i32 = 16;
/// Where a file window's nodes with no role of their own are numbered from.
const FILE_SPARE: i32 = 10;
const CODE: i32 = 2;

/// **The close form of the file window at `win`**, the one every
/// application asks in (`clausters_apps::closing`).
fn form(win: i32) -> closing::Ids {
    closing::Ids {
        dialog: win + 5,
        save: win + 6,
        discard: win + 7,
        cancel: win + 8,
    }
}

/// How long after a change the files' unsaved text is kept, in milliseconds.
const KEEP_AFTER_MS: u32 = 5000;

/// One open file: a window of the dock holding a `code` element.
struct File {
    win: i32,
    path: Option<PathBuf>,
    name: String,
    dirty: bool,
    /// Its lines end in `\r\n` on disk: the code element holds `\n` alone,
    /// and a save puts back what the file had.
    crlf: bool,
    /// **The file's text as the window last read or wrote it**, `None` for
    /// one that was not there: a save over a file that is no longer this
    /// asks first (`clausters_apps::on_disk`).
    disk: Option<String>,
    /// What the editor last found there when it came back, `Some(None)` for
    /// a file gone: each change is said once.
    seen: Option<Option<String>>,
    /// **The number a file never saved is run under**, `0` for any other:
    /// its tab says `untitled` whatever it is, but the session keeps each
    /// file's code by the name it ran under, and a traceback names it, so
    /// two of them must not share one ([`Self::run_as`]).
    serial: u32,
    /// **Its unsaved text as the host keeps it** ([`App::keep`]), `None` with
    /// nothing of it kept.
    kept: Option<String>,
}

/// Whether every line of `text` ends in `\r\n`.
fn is_crlf(text: &str) -> bool {
    let lines = text.matches('\n').count();
    lines > 0 && text.matches("\r\n").count() == lines
}

impl File {
    /// The name the session runs this file's code under: its path, or for a
    /// file never saved its name and its number in brackets.
    fn run_as(&self) -> String {
        match &self.path {
            Some(p) => p.to_string_lossy().into_owned(),
            None if self.serial > 0 => format!("<{} {}>", self.name, self.serial),
            None => format!("<{}>", self.name),
        }
    }

    fn code(&self) -> i32 {
        self.win + CODE
    }
    /// **Whether it is in the session's language**: a file named as that
    /// language's sources are, or one not saved yet, which a save names
    /// so. Any other is plain text, which the session is asked nothing
    /// about.
    fn in_language(&self, lang: &Language) -> bool {
        let Some(path) = &self.path else {
            return true;
        };
        let extension = path
            .extension()
            .map(|e| e.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        lang.types
            .first()
            .is_some_and(|kind| kind.extensions.contains(&extension.as_str()))
    }
    /// The language its code element is given: the session's, or plain
    /// text ([`Self::in_language`]).
    fn language(&self, lang: &Language) -> &'static str {
        if self.in_language(lang) {
            lang.code
        } else {
            PLAIN
        }
    }
    /// What its tab says of it: its name, its changes not kept (a dot on
    /// the tab) and its path (the tab's tip).
    fn tab(&self) -> [(&'static str, Value); 3] {
        [
            ("title", json!(self.name)),
            ("modified", json!(i32::from(self.dirty))),
            (
                "dock_tip",
                json!(
                    self.path
                        .as_ref()
                        .map_or(String::new(), |p| p.to_string_lossy().into_owned())
                ),
            ),
        ]
    }
}

/// What a question asked in a file window's dialog will do if it is
/// answered yes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ask {
    CloseTab(i32),
    Quit,
    /// The save of the window, over a file another program changed.
    Over(i32),
    /// Which to keep of the window's file, which another program changed
    /// while the window had unsaved changes to it.
    Changed(i32),
    /// Whether the files gone from the disk ([`App::gone`]) are saved again,
    /// asked in the window of the first.
    Gone(i32),
}

/// A question the session was asked, by its request id.
enum Query {
    Complete(i32),
    Signatures(i32),
    Inspect(i32),
    /// Help on a name: inspected first, then pydoc's text.
    HelpInspect {
        text: String,
    },
    HelpText {
        info: Value,
    },
}

/// What a dock call was for.
enum DockFor {
    /// The first arrangement, once every pane is there.
    Arrange,
    /// Split the editor or put it back together.
    Split,
    /// Move the tab on screen to the other editor.
    MoveTab,
    /// The window's size, before the editor ends.
    Quit,
    /// The arrangement, kept as the project left was left before the host
    /// is asked to go to this one, or to none.
    Leave(Option<PathBuf>),
    /// Put the project's panel beside what there is.
    Project,
    /// Nothing but the state.
    Look,
    /// The session's windows freed: it ended, and nothing answers for them.
    Orphans,
}

/// The session's state, as the post window's title says it.
#[derive(Default)]
struct Py {
    alive: bool,
    version: String,
    env: Option<String>,
    generation: u64,
    busy: HashSet<u64>,
}

pub struct App {
    link: Link,
    platform: Box<dyn Platform>,
    /// The session's language, as the platform runs it.
    lang: &'static Language,
    /// What the platform has beside what every one has.
    offers: Offers,
    settings: Settings,
    files: Vec<File>,
    /// The window of the file the menus and the keys act on: the one whose
    /// code had the keyboard last.
    active: Option<i32>,
    /// Whether the pane that holds the tabs' place is up: every tab closed.
    empty: bool,
    /// The numbers handed to new files so far ([`File::serial`]).
    untitled: u32,
    next_base: i32,
    py: Py,
    next_request: u64,
    queries: HashMap<u64, Query>,
    /// Text read back for a save, by the code element asked.
    saving: HashMap<i32, PathBuf>,
    /// The code elements whose text is read back to be kept, and whether a
    /// turn that reads them is coming.
    keeping: HashSet<i32>,
    keep_comes: bool,
    /// The text a save is writing, by its code element: what the file holds
    /// once it is written.
    writing: HashMap<i32, String>,
    /// The question up in a file window's close form.
    asking: Option<(i32, Ask)>,
    /// The windows of the files gone from the disk that [`Ask::Gone`] is about.
    gone: Vec<i32>,
    /// What a file's save goes on to once it is written.
    after_save: HashMap<i32, Ask>,
    docs: Option<Docs>,
    docs_shown: bool,
    /// **Whether the bar shows the editor's own menu**: on an
    /// application's page it shows that application's, and the session's
    /// tools, which are entries of the editor's menu, go with it.
    bar_own: bool,
    /// **The applications the bar's buttons opened**: the editor's, not
    /// the session's, so a restart leaves them open.
    apps: Vec<i32>,
    /// **The windows a session that ended left**, until the host says which
    /// of them are applications' ([`ORPHANS`]).
    orphans: Vec<i32>,
    dock_calls: HashMap<i32, DockFor>,
    /// **Whether the host's applications hold work a quit would lose**, as
    /// the host last said it.
    host_unsaved: bool,
    /// **The files a quit would lose work in, as the host was told**: the
    /// editor's own share of the one question the host asks.
    declared: Vec<(i32, String)>,
    /// The preferences' window, while it is up.
    prefs: Option<Shown>,
    envs_open: bool,
    /// The folder the question about making it a project is up over.
    making: Option<PathBuf>,
    /// What the project's tree has selected: its files, and every entry,
    /// the last selected first; and the entries the question before a
    /// delete is up over.
    tree_files: Vec<String>,
    tree_entries: Vec<String>,
    deleting: Option<Vec<String>>,
    /// The environment the question before a delete names.
    env_deleting: Option<String>,
    /// The project the editor is in, as its host is.
    project: Option<PathBuf>,
    /// Whether its panel is open, where there is a project to show.
    project_shown: bool,
    /// The application and the file to show in it, until the host says
    /// whether a window has it.
    picking: Option<(String, String)>,
    /// **The multitracks open**, by window and document name, as the host
    /// last listed them: what the tree's *Import into* names.
    multitracks: Vec<(i64, String)>,
    /// The file *New Multitrack* imports, until the multitrack is open.
    importing: Option<String>,
    /// The fields' values as last typed.
    fields: HashMap<i32, String>,
    /// A help asked before the documentation was read.
    help_waiting: Option<Value>,
    quitting: bool,
    /// **The evaluations waiting for the startup code**, held from when the
    /// session is asked to start (or is ready) until its startup code is
    /// sent, so that it runs first; `None` once it is.
    held: Option<Vec<Value>>,
    /// The user's startup file is being made, to be opened in a tab.
    editing_startup: bool,
    /// Whether the files are in more than one group, as the dock last said.
    split: bool,
    /// The system's monospaced families, once found.
    fonts: Vec<MonoFamily>,
    /// **The files the start opens, still being read**: once the last is
    /// in, the start goes on ([`Self::started`]). `None` once it has.
    opening: Option<usize>,
    /// **What the editor is left as now** -- its files, the one on screen,
    /// its dock -- kept in the project's entry, or in the settings outside a
    /// project ([`Workspace`]).
    workspace: Workspace,
    /// The files the command line named, opened once the project's entry
    /// is read ([`App::start`]), and none while the entry of a project gone
    /// to is read: what is open meanwhile is no project's.
    named: Option<Vec<PathBuf>>,
    /// **Whether the entry read opens its files again**: at the start as the
    /// preference says, and always in a project gone to while the editor
    /// runs.
    again: bool,
    /// Whether a file the start asked for opened.
    opened: bool,
    /// What the file dialog up was opened for.
    file_dialog: Option<Purpose>,
    /// **Its Open and Save as**, every application's forms
    /// ([`clausters_apps::forms`]).
    dialogs: clausters_apps::forms::Dialogs<Form>,
}

impl App {
    pub fn new(link: Link, platform: Box<dyn Platform>, settings: Settings) -> Self {
        Self {
            link,
            lang: platform.language(),
            offers: platform.offers(),
            platform,
            settings,
            files: Vec::new(),
            active: None,
            empty: false,
            untitled: 0,
            next_base: FILE_BASE,
            py: Py::default(),
            next_request: 1,
            queries: HashMap::new(),
            saving: HashMap::new(),
            keeping: HashSet::new(),
            keep_comes: false,
            writing: HashMap::new(),
            asking: None,
            gone: Vec::new(),
            after_save: HashMap::new(),
            docs: None,
            docs_shown: true,
            bar_own: true,
            apps: Vec::new(),
            orphans: Vec::new(),
            dock_calls: HashMap::new(),
            host_unsaved: false,
            declared: Vec::new(),
            prefs: None,
            envs_open: false,
            making: None,
            tree_files: Vec::new(),
            tree_entries: Vec::new(),
            deleting: None,
            env_deleting: None,
            project: None,
            project_shown: true,
            picking: None,
            multitracks: Vec::new(),
            importing: None,
            fields: HashMap::new(),
            help_waiting: None,
            quitting: false,
            held: None,
            editing_startup: false,
            split: false,
            fonts: Vec::new(),
            opening: None,
            workspace: Workspace::default(),
            named: None,
            again: false,
            opened: false,
            file_dialog: None,
            dialogs: filedialog::dialogs(),
        }
    }

    /// **The application's turn**: what is open at start, then every
    /// message as it comes, until the editor ends. `asked` is a folder to open
    /// that may be no project yet.
    pub fn run(mut self, rx: Receiver<Msg>, files: Vec<PathBuf>, asked: Option<PathBuf>) {
        self.start(files);
        if let Some(folder) = asked {
            self.platform.find_project(folder, false);
        }
        while let Ok(msg) = rx.recv() {
            self.on(msg);
        }
    }

    /// **Whether a quit would lose work**: a file with changes that are
    /// not saved, or a document of the host's applications.
    pub fn unsaved(&self) -> bool {
        self.host_unsaved || self.files.iter().any(|f| f.dirty)
    }

    /// **The editor starts**: its panels, its look, and the files of the
    /// last run and then the ones `cli` names, read before the start goes
    /// on (`started`).
    pub fn start(&mut self, cli: Vec<PathBuf>) {
        // **the editor is the application that quits**, on every platform:
        // the host asks the one question over its files and the host's
        // applications, and the end is the editor's
        self.link.dock(&json!({"verb": "own_quit"}));
        if self.offers.fonts {
            self.platform.find_fonts();
        }
        self.platform.read_docs();
        self.open_bar();
        self.migrate_recent();
        self.migrate_theme();
        self.migrate_startup();
        self.open_footer();
        self.open_post();
        self.open_docs();
        self.open_project_panel();
        self.keep_project();
        self.again = self.settings.reopen_files;
        self.read_entry(cli);
    }

    /// **What the editor was left as where it is now**: the project's entry,
    /// which the host answers, or the settings' outside a project; then its
    /// files and `cli`'s are opened ([`Self::reopen`]).
    pub(super) fn read_entry(&mut self, cli: Vec<PathBuf>) {
        if self.project.is_some() {
            self.named = Some(cli);
            self.link.send(
                "/gui_keep",
                vec![
                    OscType::Int(project::KEPT),
                    OscType::String(WORKSPACE_KEY.into()),
                ],
            );
            return;
        }
        self.named = None;
        self.workspace = self.settings.workspace.clone();
        self.reopen(cli);
    }

    /// **The project's entry is read**: what the last run left of the editor
    /// over the project, none where it left nothing yet.
    pub(super) fn kept_read(&mut self, reply: &Value) {
        let Some(cli) = self.named.take() else {
            return;
        };
        let entry = reply["ok"]["entry"].clone();
        self.workspace = serde_json::from_value(entry).unwrap_or_default();
        self.reopen(cli);
    }

    /// **The files of the last run, then the ones `cli` names**, the last of
    /// them on screen, read before the start goes on (`started`).
    fn reopen(&mut self, cli: Vec<PathBuf>) {
        let mut reading = 0;
        if self.again {
            for path in self.workspace.open_files.clone() {
                reading += usize::from(self.open_path(Path::new(&path), Read::Reopen));
            }
        }
        for path in cli {
            if self.platform.exists(&path) {
                reading += usize::from(self.open_path(&path, Read::Open));
            } else {
                self.open_missing(&path);
                self.opened = true;
            }
        }
        self.opening = Some(reading);
        if reading == 0 {
            self.started();
        }
    }

    /// **The start, once its files are read**: an empty tab if none opened,
    /// the one the last run left on screen shown, the panels arranged and
    /// the session started.
    fn started(&mut self) {
        self.opening = None;
        if !self.opened && self.files.is_empty() {
            self.new_file();
        }
        if let Some(active) = self.workspace.active_file.clone()
            && self.again
            && let Some(win) = self.file_at(Path::new(&active)).map(|f| f.win)
        {
            self.show_file(win);
        }
        self.dock(json!({"verb": "layout"}), DockFor::Arrange);
        if let Err(e) = self.platform.start_session() {
            self.post("err", &format!("{e}\n"));
        }
    }

    /// **One message, on the application's turn**: what the host said, the
    /// session, or a platform's answer.
    pub fn on(&mut self, msg: Msg) {
        match msg {
            Msg::Host(said) => self.on_host(said),
            Msg::Py(m) => self.on_py(m),
            Msg::PyStart { generation, env } => {
                self.py.generation = generation;
                self.py.env = env;
                // a new process runs nothing yet; what is held is still to run
                let held: HashSet<u64> = self.held_ids().collect();
                self.py.busy.retain(|id| held.contains(id));
                self.platform.read_docs();
                self.say_session();
            }
            Msg::PyExit { generation, code } => {
                if generation != self.py.generation {
                    return;
                }
                self.py.alive = false;
                self.py.busy.clear();
                let code = code.map_or_else(|| "?".to_string(), |c| c.to_string());
                let says = format!("{} session ended (code {code})\n", self.lang.name);
                self.post("info", &says);
                let dropped = self.held.take().map_or(0, |held| held.len());
                if dropped > 0 {
                    let says =
                        format!("{dropped} evaluation(s) waiting for the session were not run.\n");
                    self.post("info", &says);
                }
                self.say_session();
                self.free_session_windows();
            }
            Msg::EnvsDone(result) => {
                let status = match result {
                    Ok(()) => String::new(),
                    Err(e) => {
                        self.post("info", &format!("{e}\n"));
                        e
                    }
                };
                self.envs_refresh(&status);
            }
            Msg::Docs(Ok(docs)) => {
                self.docs = Some(docs);
                self.feed_docs();
                if let Some(help) = self.help_waiting.take() {
                    self.show_help(help);
                }
            }
            Msg::Docs(Err(e)) => self.post("info", &format!("{e}\n")),
            Msg::Keep => self.keep(),
            Msg::Arrange => self.dock(json!({"verb": "layout"}), DockFor::Arrange),
            Msg::Fonts(fonts) => {
                self.fonts = fonts;
                if self.settings.font.is_some() {
                    self.apply_font();
                }
                self.menus();
            }
            Msg::Read { path, why, text } => self.on_read(path, why, text),
            Msg::Project { folder, found } => self.on_project(&folder, found),
            Msg::PlaceProject => self.place_project(),
            Msg::Written { path, code, done } => self.on_written(path, code, done),
            Msg::Startup(code) => self.on_startup(code),
            Msg::StartupMade(made) => self.on_startup_made(made),
        }
    }

    // -- what the host said

    fn on_host(&mut self, said: Said) {
        match said {
            Said::Event { id, tag, args } => self.on_event(id, &tag, &args),
            Said::Closed(id) => self.on_closed(id),
            Said::Dock { seq, reply } => self.on_dock(seq, &reply),
            Said::DockQuit(asked) => match asked["do"].as_str() {
                Some("save") => {
                    let win = asked["window"].as_i64().and_then(|w| i32::try_from(w).ok());
                    self.save_for_quit(win.unwrap_or_default());
                }
                Some("quit") => self.quit_saved(),
                _ => {}
            },
            Said::DockUnsaved(said) => {
                self.host_unsaved = said["unsaved"].as_array().is_some_and(|l| !l.is_empty());
                // one that has nothing to lose any more was saved
                self.relist();
            }
            // an application the bar could not open says why
            Said::App {
                seq: ORPHANS,
                reply,
            } => self.settle_orphans(&reply),
            Said::App {
                seq: project::TURNED,
                reply,
            } => self.turned(&reply),
            Said::App {
                seq: project::PICKED,
                reply,
            } => self.picked(&reply),
            Said::App {
                seq: project::LISTED,
                reply,
            } => self.multitracks_listed(&reply),
            Said::App {
                seq: project::OPENED_TO_IMPORT,
                reply,
            } => self.opened_to_import(&reply),
            Said::App {
                seq: project::KEPT,
                reply,
            } => self.kept_read(&reply),
            Said::App { reply, .. } => {
                if let Some(message) = reply["error"]["message"].as_str() {
                    self.post("info", &format!("{message}\n"));
                }
                if let Some(window) = reply["ok"]["window"].as_i64() {
                    self.apps.extend(i32::try_from(window).ok());
                }
            }
            Said::DockLeft(said) => self.left(&said["kept"]),
            Said::Info { id, props } => self.on_info(id, &props),
            Said::Other => {}
        }
    }

    fn on_event(&mut self, id: i32, tag: &str, args: &[OscType]) {
        // a window's own: a close, a menu pick, a verb no element took
        if self.is_window(id) {
            return match tag {
                "close" => self.close_pane(id),
                "menu_from" if id == BAR_WIN => {
                    // another window in front: the multitracks may have changed
                    self.list_multitracks();
                    self.bar_shows(wire::int(args, 0));
                }
                // a file of Open Recent, which the host lists and names
                "menu" if wire::text(args, 0) == clausters_apps::chrome::OPEN_RECENT => {
                    self.open_path(Path::new(&wire::text(args, 1)), Read::Open);
                }
                // a project of Open Recent Project, which the host lists
                "menu" if wire::text(args, 0) == OPEN_RECENT_PROJECT => {
                    self.open_recent_project(Path::new(&wire::text(args, 1)));
                }
                "menu" => self.verb(id, &wire::text(args, 0), args.get(1).is_some_and(on)),
                "save" => self.save(self.file_win(id), false),
                "dropped" => self.dropped(id, args),
                clausters_apps::on_disk::BACK => {
                    if args.first().is_some_and(on) {
                        self.look_back();
                    }
                }
                verb if !verb.is_empty() => self.verb(id, verb, true),
                _ => {}
            };
        }
        if self.on_preference(id, tag, args) {
            return;
        }
        match id {
            POST | DOCS => match tag {
                "link" => self.platform.open_url(&wire::text(args, 0)),
                // the post window's own tool, kept between runs
                "autoscroll" => {
                    self.settings.autoscroll = args.first().is_some_and(on);
                    self.settings.save();
                }
                _ => {}
            },
            // the close button, Escape and the scrim ask a dialog to go
            ENVS_DIALOG if tag == "cancel" => self.close_dialog(),
            ENVS_SOURCE | ENVS_NAME => {
                if let Some(text) = wire::typed(tag, args) {
                    self.fields.insert(id, text);
                }
            }
            ENVS_CREATE if tag == "click" => self.envs_create(),
            id if Self::is_projects(id) => self.on_project_event(id, tag, args),
            id if filedialog::owns(id) => self.on_file_dialog(id, tag, args),
            ENVS_CLOSE if tag == "click" => self.close_dialog(),
            ENVS_DELETE if tag == "click" => self.envs_delete(true),
            ENVS_KEEP if tag == "click" => self.envs_delete(false),
            ENVS_ASK if tag == "cancel" => self.envs_delete(false),
            id if (ENVS_ROWS..ENVS_ROWS + 500).contains(&id) && tag == "click" => self.envs_row(id),
            id if id >= FILE_BASE => self.on_file_event(id, tag, args),
            _ => {}
        }
    }

    /// An event from inside a file window: its code, or its dialog.
    fn on_file_event(&mut self, id: i32, tag: &str, args: &[OscType]) {
        let win = id - (id - FILE_BASE) % FILE_STRIDE;
        if !self.files.iter().any(|f| f.win == win) {
            return;
        }
        let in_language = self
            .files
            .iter()
            .any(|f| f.win == win && f.in_language(self.lang));
        match (id - win, tag) {
            (CODE, "focus") if args.first().is_some_and(on) => self.active = Some(win),
            // plain text is not run, and the session is asked nothing of it
            (CODE, "evaluate") if !in_language => {
                let name = self
                    .files
                    .iter()
                    .find(|f| f.win == win)
                    .map(|f| f.name.clone());
                let says = format!(
                    "{} is not a {} file: nothing was run\n",
                    name.unwrap_or_default(),
                    self.lang.name
                );
                self.post("info", &says);
            }
            (CODE, "complete" | "signatures" | "inspect" | "help") if !in_language => {}
            (CODE, "dirty") => {
                let dirty = args.first().is_some_and(on);
                if let Some(f) = self.files.iter_mut().find(|f| f.win == win) {
                    f.dirty = dirty;
                    self.link.set(win, &f.tab());
                }
                if dirty {
                    self.keep_soon();
                }
                self.declare();
            }
            (CODE, "evaluate") => {
                let code = wire::text(args, 0);
                let line = wire::int(args, 1);
                self.evaluate(win, &code, line);
            }
            (CODE, "interrupt") => self.interrupt(),
            (CODE, "restart") => self.restart(),
            (CODE, "complete") => {
                let request = self.at(win, args);
                self.query("complete", request, Query::Complete(id));
            }
            (CODE, "signatures") => {
                let request = self.at(win, args);
                self.query("signatures", request, Query::Signatures(id));
            }
            (CODE, "inspect") => {
                let request = self.at(win, args);
                self.query("inspect", request, Query::Inspect(id));
            }
            (CODE, "help") => {
                let text = wire::text(args, 0);
                let request = self.at(win, &args[1.min(args.len())..]);
                self.query("inspect", request, Query::HelpInspect { text });
            }
            _ => {
                if let Some(choice) = form(win).read(i64::from(id), tag) {
                    self.answer(win, choice);
                }
            }
        }
    }

    fn on_closed(&mut self, id: i32) {
        self.apps.retain(|&a| a != id);
        match id {
            // the post window is freed by nobody but the quit: gone, it is the
            // dock's window closed over what was asked, and the editor ends
            POST_WIN => return self.quit_now(),
            // the bar and the footer go with the dock's window, as the post
            // window does
            BAR_WIN | FOOT_WIN => return,
            DOCS_WIN => {
                self.docs_shown = false;
                self.home_panels();
            }
            project::PROJECT_WIN => self.project_shown = false,
            _ => return self.forget_file(id),
        }
        self.remember_files();
        self.menus();
    }

    /// **The file of window `win` is gone**: freed here or closed by the
    /// host. A free is answered by no `/gui_closed`, so whoever frees a
    /// file's window forgets it here too.
    fn forget_file(&mut self, win: i32) {
        if let Some(i) = self.files.iter().position(|f| f.win == win) {
            self.files.remove(i);
            if self.active == Some(win) {
                self.active = self.files.last().map(|f| f.win);
            }
        }
        self.remember_files();
        self.declare();
        self.menus();
    }

    /// **A pane's own close**: its tab's close mark or its panel's. The
    /// dock's window is not closed this way: its close is the quit the host
    /// asks for ([`Said::DockQuit`]).
    fn close_pane(&mut self, win: i32) {
        tracing::debug!("close asked of window {win}");
        match win {
            // the post window stays: it is where the session speaks; the
            // bar is the application's, and goes only with it
            BAR_WIN | FOOT_WIN | POST_WIN | EMPTY_WIN => {}
            // freed here, the panel is gone: F1 and the menu open it again
            DOCS_WIN => {
                self.link.free(win);
                self.docs_shown = false;
                self.home_panels();
                self.menus();
            }
            project::PROJECT_WIN => {
                self.project_verb("show_project");
            }
            win => self.close_tab(Some(win)),
        }
    }

    fn on_dock(&mut self, seq: i32, reply: &Value) {
        let Some(purpose) = self.dock_calls.remove(&seq) else {
            return;
        };
        let Some(state) = reply.get("ok") else {
            match purpose {
                // a dock that answered nothing does not keep the editor open
                DockFor::Quit => self.quit_now(),
                // nor in the project it was leaving
                DockFor::Leave(to) => self.leave_for(to.as_deref(), None),
                _ => {}
            }
            return;
        };
        if let (Some(size), Some(scale)) = (state.get("size"), state.get("scale")) {
            let scale = scale.as_f64().unwrap_or(1.0).max(0.1);
            let w = size[0].as_f64().unwrap_or(0.0) / scale;
            let h = size[1].as_f64().unwrap_or(0.0) / scale;
            if w >= 1.0 && h >= 1.0 {
                self.settings.window = Some((w.round() as u32, h.round() as u32));
            }
        }
        if let Some([x, y]) = state.get("position").and_then(|p| {
            let p = p.as_array()?;
            Some([p.first()?.as_i64()?, p.get(1)?.as_i64()?])
        }) && let (Ok(x), Ok(y)) = (i32::try_from(x), i32::try_from(y))
        {
            self.settings.position = Some((x, y));
        }
        let groups = groups(state);
        let split = self.editor_groups(&groups).len() > 1;
        if split != self.split {
            self.split = split;
            self.menus();
        }
        match purpose {
            DockFor::Arrange => {
                if let Some(call) = page_rename(state) {
                    self.link.dock(&call);
                }
                self.arrange(&groups)
            }
            DockFor::Split => self.split_or_join(&groups),
            DockFor::MoveTab => self.move_tab(&groups),
            DockFor::Project => self.arrange_project(state, &groups),
            DockFor::Quit => {
                self.keep_arrangement(state);
                self.quit_now()
            }
            DockFor::Leave(to) => self.leave_for(to.as_deref(), Some(state)),
            DockFor::Look => {}
            DockFor::Orphans => {
                // every window not the editor's own is the session's, on
                // whichever page, but what the bar's buttons opened; which
                // of them are applications' the host says
                let ids = state["members"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_i64)
                    .chain(
                        state["out"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .filter_map(Value::as_i64),
                    );
                self.orphans = ids
                    .filter_map(|id| i32::try_from(id).ok())
                    .filter(|id| *id < IDS && !self.apps.contains(id))
                    .collect();
                self.link.send("/gui_app_list", vec![OscType::Int(ORPHANS)]);
            }
        }
    }

    /// The text of a code element read back: what a save writes.
    fn on_info(&mut self, id: i32, props: &[(String, OscType)]) {
        // the answers come in the order they were asked, and a text is never
        // asked to be kept after it was asked to be saved
        if self.keeping.remove(&id) {
            let text = props.iter().find(|(k, _)| k == "text");
            if let Some((_, OscType::String(text))) = text
                && let Some(file) = self.files.iter_mut().find(|f| f.code() == id && f.dirty)
            {
                file.kept = Some(text.clone());
            }
            if self.keeping.is_empty() {
                self.hand_kept();
            }
            return;
        }
        // an answer with no text in it is not an empty text: nothing is
        // written over a file on the strength of it
        let Some(text) = props
            .iter()
            .find(|(k, _)| k == "text")
            .map(|(_, v)| wire::text(std::slice::from_ref(v), 0))
        else {
            if let Some(path) = self.saving.remove(&id) {
                self.on_written(path, id, Err("its text could not be read".into()));
            }
            return;
        };
        let Some(path) = self.saving.remove(&id) else {
            return;
        };
        let crlf = self.files.iter().any(|f| f.code() == id && f.crlf);
        let text = if crlf {
            text.replace('\n', "\r\n")
        } else {
            text
        };
        self.writing.insert(id, text.clone());
        self.platform.write(path, text, id);
    }

    /// **A save written**, or why not: the tab names its file and shows no
    /// changes, and whatever waited for the save goes on.
    fn on_written(&mut self, path: PathBuf, id: i32, done: Result<(), String>) {
        let win = id - CODE;
        let wrote = self.writing.remove(&id);
        match done {
            Ok(()) => {
                self.link.set(id, &[("saved", json!(1))]);
                if let Some(f) = self.files.iter_mut().find(|f| f.win == win) {
                    let was = f.language(self.lang);
                    f.name = file_name(&path);
                    f.path = Some(path.clone());
                    f.dirty = false;
                    f.disk = wrote;
                    f.seen = None;
                    self.link.set(win, &f.tab());
                    // a Save As to another kind of file is in its language
                    let now = f.language(self.lang);
                    if now != was {
                        self.link.set(id, &[("language", json!(now))]);
                    }
                }
                self.used(&path);
                self.relist();
                self.remember_files();
                self.declare();
                self.menus();
                self.saved(win);
            }
            Err(e) => {
                if self.after_save.remove(&win) == Some(Ask::Quit) {
                    self.quit_file(false);
                }
                self.post("info", &format!("Could not save {}: {e}\n", path.display()));
            }
        }
    }

    // -- the verbs: a menu's pick, a key's, a tool's

    /// **Performs `verb`**, asked from window `from`; `state` is a switch's
    /// new state.
    fn verb(&mut self, from: i32, verb: &str, state: bool) {
        let file = self.file_win(from);
        if self.project_verb(verb) {
            return;
        }
        match verb {
            "new_file" => self.new_file(),
            "open_file" => self.choose(Purpose::Open, file),
            "save" => self.save(file, false),
            "save_as" => self.save(file, true),
            "close_tab" => self.close_tab(file),
            "quit" => self.quit(),
            "preferences" => self.open_prefs(),
            "evaluate_line" | "evaluate_block" | "find" | "find_next" | "go_to_line"
            | "toggle_comment" | "undo" | "redo" | "cut" | "copy" | "paste" | "select_all" => {
                // asked from a panel that is not the code's: the code's
                if let Some(win) = file.filter(|&w| w != from) {
                    self.link.verb(win, verb);
                }
            }
            "eval_paragraph" => {
                self.settings.eval_paragraph = state;
                self.settings.save();
                self.set_codes("paragraph", &json!(state));
                self.menus();
            }
            "interrupt" => self.interrupt(),
            _ if verb.starts_with("app:") => {
                self.open_app(verb.trim_start_matches("app:"), &json!({}));
            }
            "restart" => self.restart(),
            "edit_startup" => self.edit_startup(),
            "environments" => self.open_envs(),
            "clear_post" => self.link.set(POST, &[("clear", json!(1))]),
            "show_docs" => {
                if self.docs_shown {
                    self.link.free(DOCS_WIN);
                    self.docs_shown = false;
                    self.home_panels();
                } else {
                    self.open_docs();
                    self.place_docs();
                }
                self.menus();
            }
            "split_editor" => self.dock(json!({"verb": "layout"}), DockFor::Split),
            "move_tab" => self.dock(json!({"verb": "layout"}), DockFor::MoveTab),
            font if font.starts_with("font:") => {
                let name = &font["font:".len()..];
                self.settings.font = (name != platform::BUNDLED).then(|| name.to_string());
                self.settings.save();
                self.apply_font();
                self.menus();
            }
            "zoom_in" => self.zoom(Some(1.0)),
            "zoom_out" => self.zoom(Some(-1.0)),
            "zoom_reset" => self.zoom(None),
            "docs" => {
                self.show_docs();
                self.link.set(DOCS, &[("open", json!(""))]);
            }
            "search_docs" => {
                self.show_docs();
                self.link.verb(DOCS_WIN, "search");
            }
            "docs_folder" => self.choose_docs_folder(),
            _ => {}
        }
    }

    // -- files

    /// A tab with nothing in it, named `untitled` however many there are:
    /// the tab tells it apart. Its number is what its code runs under.
    fn new_file(&mut self) {
        self.untitled += 1;
        self.open_window(None, "untitled".to_string(), String::new());
        if let Some(file) = self.files.last_mut() {
            file.serial = self.untitled;
        }
    }

    /// Opens `path` in a tab, or shows the tab that has it: `true` when it
    /// is read for one, which opens once it is in ([`Self::on_read`]).
    fn open_path(&mut self, path: &Path, why: Read) -> bool {
        let path = self.platform.absolute(path);
        if let Some(win) = self.file_at(&path).map(|f| f.win) {
            self.show_file(win);
            self.opened = true;
            return false;
        }
        self.platform.read(path, why);
        true
    }

    /// **The recent files the editor kept itself**, before the list was the
    /// host's: handed to the host, the oldest first, and dropped from the
    /// preferences, once.
    fn migrate_recent(&mut self) {
        if self.settings.recent.is_empty() {
            return;
        }
        for path in std::mem::take(&mut self.settings.recent).iter().rev() {
            self.used(Path::new(path));
        }
        self.settings.save();
    }

    /// **`path` used**: first among the files used recently, the host's
    /// list, which its Open Recent and its file dialogs read.
    fn used(&self, path: &Path) {
        self.link
            .set(BAR_WIN, &[("used", json!(path.to_string_lossy()))]);
    }

    /// **A file read for a tab**: it opens, taking the place of an empty
    /// one, and one opened by a hand is used.
    fn on_read(&mut self, path: PathBuf, why: Read, text: Result<String, String>) {
        match why {
            Read::Check(win) => return self.checked(win, &path, text.ok()),
            Read::Look => return self.looked(&path, text.ok()),
            Read::Again(win) => {
                if let Ok(text) = text {
                    self.read_again(win, &path, text);
                }
                return;
            }
            _ => {}
        }
        match text {
            // a tab opened for it meanwhile is the one it has
            Ok(_) if self.file_at(&path).is_some() => self.opened = true,
            Ok(text) => {
                let blank = self.blank_tab();
                let at = match why {
                    Read::Drop { of, at } => Some((of, at)),
                    _ => None,
                };
                self.open_window_at(Some(path.clone()), file_name(&path), text, at);
                if let Some(win) = blank {
                    self.link.free(win);
                    self.forget_file(win);
                }
                if why != Read::Reopen {
                    self.used(&path);
                }
                self.opened = true;
            }
            Err(e) => {
                let shown = path.to_string_lossy().into_owned();
                self.post("info", &format!("Could not read {shown}: {e}\n"));
            }
        }
        if let Some(left) = self.opening {
            self.opening = Some(left.saturating_sub(1));
            if left <= 1 {
                self.started();
            }
        }
    }

    /// A tab for a file that does not exist yet: empty, and made where it
    /// says when it is saved.
    fn open_missing(&mut self, path: &Path) {
        let blank = self.blank_tab();
        self.open_window(Some(path.to_path_buf()), file_name(path), String::new());
        if let Some(file) = self.files.last_mut() {
            file.disk = None;
        }
        if let Some(win) = blank {
            self.link.free(win);
            self.forget_file(win);
        }
    }

    /// An untitled tab nothing was typed into, which the next file takes
    /// the place of.
    fn blank_tab(&self) -> Option<i32> {
        (self.files.len() == 1)
            .then(|| &self.files[0])
            .filter(|f| f.path.is_none() && !f.dirty)
            .map(|f| f.win)
    }

    fn open_window(&mut self, path: Option<PathBuf>, name: String, text: String) {
        self.open_window_at(path, name, text, None);
    }

    /// [`Self::open_window`], among the tabs of the panel showing window
    /// `of` and before the tab at `at` when it says where: a file let go
    /// over them.
    fn open_window_at(
        &mut self,
        path: Option<PathBuf>,
        name: String,
        text: String,
        at: Option<(i32, Option<usize>)>,
    ) {
        let win = self.take_base();
        let file = File {
            win,
            disk: path.is_some().then(|| text.clone()),
            seen: None,
            path,
            name,
            dirty: false,
            crlf: is_crlf(&text),
            serial: 0,
            kept: None,
        };
        let tree = self.file_tree(&file, &text);
        self.link.def(win, &tree);
        // a tab of the editor on screen, where there is one, and else where
        // the last one was closed
        let of = self
            .active
            .filter(|a| self.files.iter().any(|f| f.win == *a))
            .or(self.empty.then_some(EMPTY_WIN));
        match at {
            Some((of, Some(at))) => self.dock(
                json!({"verb": "join", "pane": win, "of": of, "at": at}),
                DockFor::Look,
            ),
            Some((of, None)) => self.dock(
                json!({"verb": "join", "pane": win, "of": of}),
                DockFor::Look,
            ),
            None => {
                if let Some(of) = of {
                    self.dock(
                        json!({"verb": "join", "pane": win, "of": of}),
                        DockFor::Look,
                    );
                }
            }
        }
        if std::mem::take(&mut self.empty) {
            self.link.free(EMPTY_WIN);
        }
        self.files.push(file);
        self.active = Some(win);
        self.link.set(win + CODE, &[("focus", json!(1))]);
        self.remember_files();
    }

    fn take_base(&mut self) -> i32 {
        let used: HashSet<i32> = self.files.iter().map(|f| f.win).collect();
        let mut base = self.next_base;
        while used.contains(&base) {
            base += FILE_STRIDE;
        }
        self.next_base = base + FILE_STRIDE;
        base
    }

    fn file_tree(&self, file: &File, text: &str) -> Value {
        let win = file.win;
        let mut tree = self.window(win, &file.name);
        // a file is a document: its panel shows it as its tab, even alone,
        // with its changes not kept and its path
        tree["dock_tab"] = json!(1);
        for (key, value) in file.tab() {
            tree[key] = value;
        }
        tree["main"] = json!(win + CODE);
        // a file no application opens, let go over its tabs, opens beside it
        tree["takes"] = clausters_apps::kinds::takes_but_applications();
        tree["children"] = json!([{
            "id": win + 1, "type": "layout", "flow": "col", "margin": 0, "gap": 0,
            "children": [
                {
                    "id": win + CODE, "type": "code", "text": text,
                    "base": self.base(),
                    "language": file.language(self.lang),
                    "weight": 1,
                    "indent": self.settings.indent_prop(),
                    "paragraph": self.settings.eval_paragraph,
                    "text_size": self.settings.text_size(),
                },
                closing::held(&form(win), ""),
            ]
        }]);
        number(&mut tree, win + FILE_SPARE);
        tree
    }

    /// A window of the editor's: its title, its keys and, on the
    /// application's bar, the menu -- the application's, over every panel.
    fn window(&self, id: i32, title: &str) -> Value {
        let mut window = json!({
            "id": id,
            "type": "window",
            "title": title,
            "ask_close": 1,
            // told when it comes back, to look at the files on disk
            "activation": 1,
            "status": 0,
            "keys": [clausters_editing::verbs::EDITOR_SCOPE],
            "verbs": clausters_editing::verbs::declaration(&[(
                clausters_editing::verbs::EDITOR_SCOPE,
                clausters_editing::verbs::EDITOR,
            )]),
            "margin": 0,
        });
        if id == BAR_WIN {
            window["menu"] = self.menu();
        }
        window
    }

    /// **The folder a dropped path is written from** in a file's text: the
    /// project's, where the editor is in one (`""`, every path whole, where
    /// it is in none).
    fn base(&self) -> String {
        self.project
            .as_ref()
            .map_or_else(String::new, |root| root.to_string_lossy().into_owned())
    }

    /// **Files let go over window `win`**, a file's or the empty pane:
    /// over its tabs (`place` `{"tab": i}`) each opens in a tab there, at the
    /// gap; anywhere else, as a hand opens one.
    fn dropped(&mut self, win: i32, args: &[OscType]) {
        if wire::text(args, 0) != "files" {
            return;
        }
        let items: Value = serde_json::from_str(&wire::text(args, 1)).unwrap_or_default();
        let place: Value = serde_json::from_str(&wire::text(args, 2)).unwrap_or_default();
        let tab = place["tab"].as_u64().map(|t| t as usize);
        let paths = items
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str);
        for (i, path) in paths.enumerate() {
            let why = match tab {
                Some(tab) => Read::Drop {
                    of: win,
                    at: Some(tab + i),
                },
                None => Read::Open,
            };
            self.open_path(Path::new(path), why);
        }
    }

    fn file_at(&self, path: &Path) -> Option<&File> {
        self.files.iter().find(|f| f.path.as_deref() == Some(path))
    }

    /// The file a verb asked from `win` acts on: its own, or the active one.
    fn file_win(&self, win: i32) -> Option<i32> {
        if self.files.iter().any(|f| f.win == win) {
            return Some(win);
        }
        self.active
            .filter(|a| self.files.iter().any(|f| f.win == *a))
            .or_else(|| self.files.last().map(|f| f.win))
    }

    fn show_file(&mut self, win: i32) {
        self.dock(json!({"verb": "select", "pane": win}), DockFor::Look);
        self.active = Some(win);
        self.link.set(win + CODE, &[("focus", json!(1))]);
    }

    /// Saves the file of window `win`, asking where for a new one or with
    /// `as_new`.
    fn save(&mut self, win: Option<i32>, as_new: bool) {
        let Some(file) = win.and_then(|w| self.files.iter().find(|f| f.win == w)) else {
            return;
        };
        match (&file.path, as_new) {
            // read again first: another program may have changed it
            (Some(path), false) => self.platform.read(path.clone(), Read::Check(file.win)),
            (path, _) => {
                let name = format!("{}.{}", file.name.replace(' ', "_"), self.lang.extension);
                let start = path.clone().unwrap_or_else(|| {
                    let project = self.project.clone();
                    project.unwrap_or_else(|| self.platform.home()).join(name)
                });
                let purpose = Purpose::SaveAs { win: file.win };
                self.ask_path(purpose, Some(start));
            }
        }
    }

    /// **The file of window `win` as it is now on disk** (`now`), read for
    /// its save: written over when it is as the window last had it, and
    /// asked about when another program changed it.
    fn checked(&mut self, win: i32, path: &Path, now: Option<String>) {
        let Some(file) = self.files.iter().find(|f| f.win == win) else {
            return;
        };
        if file.path.as_deref() != Some(path) {
            return;
        }
        // a file gone, or one that cannot be read as text, holds nothing a
        // save over it loses that the window could have had
        if now.is_none() || now == file.disk {
            return self.write_now(win);
        }
        let says = clausters_apps::on_disk::changed(&path.to_string_lossy());
        self.ask(win, Ask::Over(win), &closing::OVER, &says);
    }

    /// **The save of window `win` written** where its file is: its text read
    /// back from the code element, then written.
    fn write_now(&mut self, win: i32) {
        let Some(file) = self.files.iter().find(|f| f.win == win) else {
            return;
        };
        let Some(path) = file.path.clone() else {
            return;
        };
        self.saving.insert(file.code(), path);
        self.link.query(file.code());
    }

    /// **The editor came back**: each file it holds is read again, to say
    /// which another program changed ([`Self::looked`]).
    fn look_back(&self) {
        for file in &self.files {
            if let Some(path) = &file.path {
                self.platform.read(path.clone(), Read::Look);
            }
        }
    }

    /// **The file at `path` as it is now** (`now`, `None` for gone), when
    /// another program changed it since the editor read it -- each change
    /// once -- by the applications' rule ([`clausters_apps::on_disk::back`]):
    /// read again into a tab with no changes, as a step its undo takes back;
    /// asked about in one with changes; said on the post window when gone.
    fn looked(&mut self, path: &Path, now: Option<String>) {
        use clausters_apps::on_disk::{self, Found};
        let Some(file) = self
            .files
            .iter_mut()
            .find(|f| f.path.as_deref() == Some(path))
        else {
            return;
        };
        if file.seen.as_ref() == Some(&now) || (file.seen.is_none() && now == file.disk) {
            return;
        }
        file.seen = Some(now.clone());
        let found = match &now {
            _ if now == file.disk => return,
            None => Found::Gone,
            Some(_) => Found::Changed,
        };
        let (win, dirty) = (file.win, file.dirty);
        let at = path.to_string_lossy().into_owned();
        // the files are looked at one by one, and the ones gone are asked
        // about together
        let gathers = found == Found::Gone && matches!(self.asking, Some((_, Ask::Gone(_))));
        let asks = self.asking.is_none() || gathers;
        let back = on_disk::back(vec![(at, found)], asks, |_| dirty);
        if let (Some(text), false) = (now, back.again.is_empty()) {
            self.read_again(win, path, text);
        }
        match &back.ask {
            Some(asked @ on_disk::Asked::Changed(_)) => {
                self.ask(win, Ask::Changed(win), &on_disk::CHANGED, &asked.says());
            }
            Some(on_disk::Asked::Gone(_)) => {
                if !gathers {
                    self.gone.clear();
                }
                self.gone.push(win);
                let paths: Vec<String> = (self.gone.iter())
                    .filter_map(|win| self.files.iter().find(|f| f.win == *win)?.path.as_ref())
                    .map(|path| path.to_string_lossy().into_owned())
                    .collect();
                let first = self.gone[0];
                let says = on_disk::Asked::Gone(paths).says();
                self.ask(first, Ask::Gone(first), &on_disk::GONE_FILES, &says);
            }
            None => {}
        }
        if let Some(said) = back.said {
            self.post("info", &format!("{said}\n"));
        }
    }

    /// **The file at `path` read again into window `win`**, as `text`: one
    /// step of the code's history, which an undo takes back to the window's
    /// own, and the text saved as it is now.
    fn read_again(&mut self, win: i32, path: &Path, text: String) {
        let Some(file) = self
            .files
            .iter_mut()
            .find(|f| f.win == win && f.path.as_deref() == Some(path))
        else {
            return;
        };
        file.crlf = is_crlf(&text);
        file.dirty = false;
        file.seen = None;
        self.link
            .set(file.code(), &[("read_again", json!(text.as_str()))]);
        file.disk = Some(text);
        self.link.set(win, &file.tab());
        self.declare();
    }

    fn choose(&mut self, purpose: Purpose, win: Option<i32>) {
        // with no file of its own, the host's dialog starts where the hand
        // last chose
        let start = win
            .and_then(|w| self.files.iter().find(|f| f.win == w))
            .and_then(|f| f.path.clone());
        self.ask_path(purpose, start);
    }

    /// **A path asked for `purpose`**, in the host's file dialog over the
    /// platform's storage: every application's, the same natively and in a
    /// page. A save starts at the file it writes; an open and a folder in
    /// the folder of `start`, unless the hand has been somewhere since.
    fn ask_path(&mut self, purpose: Purpose, start: Option<PathBuf>) {
        // the documentation's folder is chosen over the preferences, which
        // say it
        let over_prefs = self.prefs.is_some() && purpose == Purpose::DocsFolder;
        if self.dialog_up() && !over_prefs {
            return;
        }
        let text = |p: &Path| p.to_string_lossy().into_owned();
        let types = self.lang.types;
        let (form, at) = match purpose {
            Purpose::SaveAs { .. } => (Form::SaveAs(types), start.as_deref().map(text)),
            Purpose::Open => {
                let dir = match start.as_deref() {
                    Some(f) if f.extension().is_some() => f.parent().map(text),
                    other => other.map(text),
                };
                (Form::Open(types), dir)
            }
            Purpose::DocsFolder => (Form::Folder, start.as_deref().map(text)),
            Purpose::Project { make } => (Form::Project { make }, None),
        };
        let values = at
            .filter(|p| !p.is_empty())
            .map(|p| (PATH.to_string(), p))
            .into_iter()
            .collect();
        self.file_dialog = Some(purpose);
        let shown = self.dialogs.open(form, values);
        self.correct(shown);
    }

    /// The dialogs' widgets corrected with what the forms answered.
    fn correct(&self, list: Vec<(i32, Value)>) {
        for (id, props) in list {
            let props: Vec<(&str, Value)> = props
                .as_object()
                .into_iter()
                .flatten()
                .map(|(k, v)| (k.as_str(), v.clone()))
                .collect();
            self.link.set(id, &props);
        }
    }

    /// **What the host's file dialog said**: the path chosen, or a cancel.
    fn on_file_dialog(&mut self, id: i32, tag: &str, args: &[OscType]) {
        use clausters_apps::forms::Said;
        let (Some(purpose), Some(name)) = (
            self.file_dialog.clone(),
            self.dialogs.name(i64::from(id)).map(str::to_string),
        ) else {
            return;
        };
        let (tag, values) = filedialog::report(tag, args);
        let Some(said) = self.dialogs.read(&name, &tag, &values) else {
            return;
        };
        let path = match said {
            Said::Accept => self.dialogs.up().and_then(|open| open.path()),
            Said::Cancel | Said::Apart => None,
            Said::Field(..) => return,
        };
        self.file_dialog = None;
        let hidden = self.dialogs.hide();
        self.correct(hidden);
        self.menus();
        self.chosen(purpose, path.map(PathBuf::from));
    }

    fn chosen(&mut self, purpose: Purpose, path: Option<PathBuf>) {
        let Some(path) = path else {
            // a place not given calls the quit waiting for it off
            if let Purpose::SaveAs { win } = purpose
                && self.after_save.remove(&win) == Some(Ask::Quit)
            {
                self.quit_file(false);
            }
            return;
        };
        match purpose {
            Purpose::Open => {
                self.open_path(&path, Read::Open);
            }
            // two tabs over one file would each save over the other
            Purpose::SaveAs { win } if self.file_at(&path).is_some_and(|f| f.win != win) => {
                let why = "it is open in another tab".to_string();
                self.on_written(path, win + CODE, Err(why));
            }
            Purpose::SaveAs { win } => {
                self.saving.insert(win + CODE, path);
                self.link.query(win + CODE);
            }
            Purpose::DocsFolder => self.set_docs_dir(Some(path.to_string_lossy().into_owned())),
            Purpose::Project { make } => self.platform.find_project(path, make),
        }
    }

    /// Closes a tab, asking first when it holds changes; the last one leaves
    /// a pane in its place ([`Self::hold_place`]).
    fn close_tab(&mut self, win: Option<i32>) {
        let Some(file) = win.and_then(|w| self.files.iter().find(|f| f.win == w)) else {
            return;
        };
        if file.dirty {
            let (win, name) = (file.win, file.name.clone());
            let says = format!("\"{name}\" has changes that are not saved.");
            return self.ask(win, Ask::CloseTab(win), &closing::UNSAVED, &says);
        }
        self.close_now(file.win);
    }

    fn close_now(&mut self, win: i32) {
        if self.files.len() == 1 && self.files[0].win == win {
            self.hold_place(win);
        }
        self.link.free(win);
        self.forget_file(win);
    }

    /// **The last tab closed leaves its place held**: a pane with no file,
    /// among its tabs before it goes, so the next file opens where the tabs
    /// were and not where the dock puts a pane it was not told of.
    fn hold_place(&mut self, win: i32) {
        let mut tree = self.window(EMPTY_WIN, "No file open");
        tree["dock_tab"] = json!(1);
        tree["closable"] = json!(0);
        // a file no application opens, let go over it, opens in its place
        tree["takes"] = clausters_apps::kinds::takes_but_applications();
        let line = |text: &str| json!({"type": "label", "text": text, "muted": 1, "wrap": 1, "align": "center"});
        tree["children"] = json!([{
            "type": "layout", "flow": "col", "weight": 1, "margin": "dialog_margin", "gap": "gap_lg", "children": [
                {"type": "separator", "weight": 1, "line": 0},
                line("No file is open."),
                line("File > New (Ctrl+N) or File > Open (Ctrl+O), or a file of the project."),
                {"type": "separator", "weight": 1, "line": 0},
            ]
        }]);
        number(&mut tree, EMPTY_SPARE);
        self.link.def(EMPTY_WIN, &tree);
        self.link
            .dock(&json!({"verb": "join", "pane": EMPTY_WIN, "of": win}));
        self.empty = true;
    }

    // -- questions, in a file window's close form

    /// The close form up in window `win`, asking `question` and saying
    /// `says` of what is at stake: the form defined again, open.
    fn ask(&mut self, win: i32, what: Ask, question: &closing::Question, says: &str) {
        self.asking = Some((win, what));
        self.show_file(win);
        let ids = form(win);
        let mut dialog = closing::asking(Some(ids.dialog), question, says, json!({}), |n| {
            ids.button(n)
        });
        dialog["open"] = json!(1);
        number(&mut dialog, win + FILE_SPARE);
        self.link.def(ids.dialog, &dialog);
    }

    fn answer(&mut self, win: i32, choice: closing::Choice) {
        self.link.set(form(win).dialog, &[("open", json!(0))]);
        let Some((asked_in, what)) = self.asking.take() else {
            return;
        };
        if asked_in != win {
            return;
        }
        match (what, choice) {
            // a save not made calls off what waited for it
            (Ask::Over(win), closing::Choice::Cancel) => {
                if self.after_save.remove(&win) == Some(Ask::Quit) {
                    self.quit_file(false);
                }
            }
            (_, closing::Choice::Cancel) => {}
            (Ask::Over(win), closing::Choice::Save) => self.write_now(win),
            // another name, which keeps both files
            (Ask::Over(win), closing::Choice::Discard) => self.save(Some(win), true),
            (Ask::CloseTab(win), closing::Choice::Discard) => self.close_now(win),
            // the file as another program left it, read again over the work
            (Ask::Changed(win), closing::Choice::Save) => {
                if let Some(path) = self
                    .files
                    .iter()
                    .find(|f| f.win == win)
                    .and_then(|f| f.path.clone())
                {
                    self.platform.read(path, Read::Again(win));
                }
            }
            // the files gone, written again where they were
            (Ask::Gone(_), closing::Choice::Save) => {
                for win in std::mem::take(&mut self.gone) {
                    self.write_now(win);
                }
            }
            (Ask::Gone(_), closing::Choice::Discard) => {}
            // the work under another name, which keeps both files
            (Ask::Changed(win), closing::Choice::Discard) => self.save(Some(win), true),
            (Ask::CloseTab(win), closing::Choice::Save) => {
                self.after_save.insert(win, Ask::CloseTab(win));
                self.save(Some(win), false);
            }
            // the quit is asked by the host, never in a file's window
            (Ask::Quit, _) => {}
        }
    }

    /// A file was written: what its save was waiting to do.
    fn saved(&mut self, win: i32) {
        match self.after_save.remove(&win) {
            Some(Ask::CloseTab(win)) => self.close_now(win),
            Some(Ask::Quit) => self.quit_file(true),
            Some(Ask::Over(_) | Ask::Changed(_) | Ask::Gone(_)) | None => {}
        }
    }

    // -- quitting

    /// **Quit, from the menu or a key**: the dock's close, which the host
    /// asks about once over the editor's files and its applications'
    /// documents, as the window's own close does.
    fn quit(&mut self) {
        tracing::debug!("quit asked");
        self.link.dock(&json!({"verb": "close"}));
    }

    /// **The host was told what the editor's files would lose**, when that
    /// changed: the files with changes that are not saved, each by the pane
    /// that shows it and its name.
    fn declare(&mut self) {
        // what is saved, or closed without it, is not kept
        let mut let_go = false;
        for file in self.files.iter_mut().filter(|f| !f.dirty) {
            let_go |= file.kept.take().is_some();
        }
        let gone = (self.declared.iter()).any(|(win, _)| self.files.iter().all(|f| f.win != *win));
        if let_go || gone {
            self.hand_kept();
        }
        let unsaved: Vec<(i32, String)> = self
            .files
            .iter()
            .filter(|f| f.dirty)
            .map(|f| (f.win, f.name.clone()))
            .collect();
        if unsaved != self.declared {
            let listed: Vec<Value> = unsaved
                .iter()
                .map(|(win, name)| json!({"window": win, "title": name}))
                .collect();
            self.link
                .dock(&json!({"verb": "own_unsaved", "unsaved": listed}));
            self.declared = unsaved;
        }
    }

    /// **What a file would lose is kept a while after it changed**, once for
    /// every change until then.
    fn keep_soon(&mut self) {
        if !std::mem::replace(&mut self.keep_comes, true) {
            self.platform.later(KEEP_AFTER_MS, Msg::Keep);
        }
    }

    /// **The text of every file with changes is read, to be kept by the host**
    /// against an end nobody asked for. Each code element is told its text is
    /// kept, so it says so when it changes again, and nothing is read until it
    /// does.
    fn keep(&mut self) {
        self.keep_comes = false;
        for file in self.files.iter().filter(|f| f.dirty) {
            let id = file.code();
            if self.saving.contains_key(&id) {
                // its save is on the way, and says whether it was
                self.keep_comes = true;
            } else if self.keeping.insert(id) {
                self.link.set(id, &[("kept", json!(1))]);
                self.link.query(id);
            }
        }
        if self.keep_comes {
            self.platform.later(KEEP_AFTER_MS, Msg::Keep);
        }
    }

    /// The host is handed every file's text that it keeps, in place of the
    /// ones before; nothing when none is.
    fn hand_kept(&mut self) {
        let kept: Vec<Value> = self
            .files
            .iter()
            .filter_map(|f| {
                Some(json!({
                    "path": f.path,
                    "name": f.name,
                    "text": f.kept.as_ref()?,
                    "disk": f.disk,
                    "crlf": f.crlf,
                }))
            })
            .collect();
        let kept = if kept.is_empty() {
            Value::Null
        } else {
            json!(kept)
        };
        self.link.dock(&json!({"verb": "own_kept", "kept": kept}));
    }

    /// **What the editor kept in a run that ended without its end, open
    /// again**: each file in its tab with the changes it had, not saved. A tab
    /// open over the same file takes them as a step its undo takes back; one
    /// whose file another program changed since asks before it is written
    /// over, as any does.
    fn left(&mut self, kept: &Value) {
        let mut names = Vec::new();
        for one in kept
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_array)
            .flatten()
        {
            let Some(text) = one["text"].as_str() else {
                continue;
            };
            let path = one["path"].as_str().map(PathBuf::from);
            let name = one["name"].as_str().unwrap_or("untitled").to_string();
            let open = path.as_deref().and_then(|p| self.file_at(p)).map(|f| f.win);
            let win = match open {
                Some(win) => {
                    self.link.set(win + CODE, &[("read_again", json!(text))]);
                    win
                }
                None => {
                    let blank = self.blank_tab();
                    self.open_window(path, name.clone(), text.to_string());
                    if let Some(win) = blank {
                        self.link.free(win);
                        self.forget_file(win);
                    }
                    self.files.last().map_or(0, |f| f.win)
                }
            };
            self.link
                .set(win + CODE, &[("saved", json!(0)), ("kept", json!(1))]);
            if let Some(file) = self.files.iter_mut().find(|f| f.win == win) {
                file.disk = one["disk"].as_str().map(str::to_string);
                file.crlf = one["crlf"] == true;
                file.dirty = true;
                file.kept = Some(text.to_string());
                self.link.set(win, &file.tab());
            }
            names.push(name);
        }
        if names.is_empty() {
            return;
        }
        self.opened = true;
        self.hand_kept();
        self.declare();
        self.menus();
        let says = format!(
            "Opened again with the changes the last run did not save: {}\n",
            names.join(", ")
        );
        self.post("info", &says);
    }

    /// **The file a quit saves now**: shown as it is written, one with no
    /// place asked where, and the host told once it was, or was not.
    fn save_for_quit(&mut self, win: i32) {
        // a dialog of the editor's that is up would be over the one that
        // asks where, and what it was asked for is the quit's now
        if self.prefs.is_some()
            || self.envs_open
            || self.making.is_some()
            || self.deleting.is_some()
        {
            self.close_dialog();
        }
        if let Some(up) = self.file_dialog.take() {
            let hidden = self.dialogs.hide();
            self.correct(hidden);
            if let Purpose::SaveAs { win } = up {
                self.after_save.remove(&win);
            }
        }
        self.after_save.retain(|_, a| *a != Ask::Quit);
        if !self.files.iter().any(|f| f.win == win && f.dirty) {
            self.quit_file(true);
            return;
        }
        self.show_file(win);
        self.after_save.insert(win, Ask::Quit);
        self.save(Some(win), false);
    }

    /// The host is told whether the file the quit was saving was: one that
    /// was not calls the quit off, and stays in view.
    fn quit_file(&mut self, saved: bool) {
        self.link.dock(&json!({"verb": "saved", "saved": saved}));
    }

    /// Quits once the window's size and place are read, to open at them
    /// next time.
    fn quit_saved(&mut self) {
        if self.quitting {
            return;
        }
        self.quitting = true;
        self.remember_files();
        self.dock(json!({"verb": "layout"}), DockFor::Quit);
        // a dock that does not answer does not keep the editor open
        let silence = Msg::Host(Said::Dock {
            seq: i32::MAX,
            reply: Value::Null,
        });
        self.platform.later(500, silence);
        self.dock_calls.insert(i32::MAX, DockFor::Quit);
    }

    /// **The arrangement kept by role**: the page the post window is on, as
    /// the dock answered it, every pane named by its role
    /// ([`role_of`](Self::role_of)) and the ones with none left out.
    fn keep_arrangement(&mut self, state: &Value) {
        let Some(layout) = post_page(state).map(|p| &p["layout"]) else {
            return;
        };
        self.workspace.layout = dock_layout::rename(layout, &|id| {
            let win = i32::try_from(id.as_i64()?).ok()?;
            self.role_of(win).map(Value::from)
        });
        self.keep_workspace();
    }

    /// **The editor ends**: what it remembers is written, the session is
    /// stopped and the host's loop is asked to end, which ends the program on
    /// the thread that holds the windows. Ending it from this thread instead
    /// left a desktop's process alive after its window had gone.
    fn quit_now(&mut self) {
        tracing::debug!("quitting");
        self.settings.save();
        self.platform.stop();
        self.link.quit();
    }

    fn remember_files(&mut self) {
        // **not before the last run's are read**: what is open then is not
        // what the editor is left as
        if self.named.is_some() {
            return;
        }
        self.workspace.open_files = self
            .files
            .iter()
            .filter_map(|f| f.path.as_ref().map(|p| p.to_string_lossy().into_owned()))
            .collect();
        self.workspace.active_file = self
            .active
            .and_then(|a| self.files.iter().find(|f| f.win == a))
            .and_then(|f| f.path.as_ref())
            .map(|p| p.to_string_lossy().into_owned());
        self.keep_workspace();
    }

    /// **What the editor is left as, kept where it belongs**: the project's
    /// entry, which the host keeps among the user's data, or the settings
    /// outside a project.
    pub(super) fn keep_workspace(&mut self) {
        if self.project.is_some() {
            let entry = serde_json::to_value(&self.workspace).unwrap_or(Value::Null);
            self.link.send(
                "/gui_keep",
                vec![
                    OscType::Int(project::KEPT_WRITTEN),
                    OscType::String(WORKSPACE_KEY.into()),
                    OscType::String(entry.to_string()),
                ],
            );
        } else {
            self.settings.workspace = self.workspace.clone();
        }
        self.settings.save();
    }

    // -- the dock

    fn dock(&mut self, call: Value, purpose: DockFor) {
        let seq = self.link.dock(&call);
        self.dock_calls.insert(seq, purpose);
    }

    /// **The first arrangement**: the editor
    /// on the left, the documentation over the post window on the right.
    /// Asked again until every pane has arrived in the dock.
    fn arrange(&mut self, groups: &[Vec<i32>]) {
        let present: HashSet<i32> = groups.iter().flatten().copied().collect();
        let mut wanted = vec![POST_WIN];
        if self.docs_shown {
            wanted.push(DOCS_WIN);
        }
        if self.project_panel() {
            wanted.push(project::PROJECT_WIN);
        }
        wanted.extend(self.files.iter().map(|f| f.win));
        if !wanted.iter().all(|w| present.contains(w)) {
            self.platform.later(30, Msg::Arrange);
            return;
        }
        let Some(first) = self.files.first().map(|f| f.win) else {
            return;
        };
        self.home_panels();
        if self.restore_arrangement() {
            let kept = self.workspace.layout.as_ref().map(dock_layout::panes);
            if !kept.is_some_and(|panes| panes.contains(&json!("project"))) {
                self.place_project();
            }
            if let Some(win) = self.active {
                self.show_file(win);
            }
            return;
        }
        for f in self.files.iter().skip(1) {
            let call = json!({"verb": "join", "pane": f.win, "of": first});
            self.link.dock(&call);
        }
        if self.docs_shown {
            self.link
                .dock(&json!({"verb": "split", "pane": DOCS_WIN, "side": "right", "of": first}));
            self.link.dock(
                &json!({"verb": "split", "pane": POST_WIN, "side": "bottom", "of": DOCS_WIN}),
            );
        } else {
            self.link
                .dock(&json!({"verb": "split", "pane": POST_WIN, "side": "right", "of": first}));
        }
        self.place_project();
        if let Some(win) = self.active {
            self.show_file(win);
        }
    }

    /// **The arrangement of the last run, put back**: what was kept by role
    /// ([`Workspace::layout`]) in this run's ids, and a file it does not name
    /// joined to the group of the first file it does. `false`, and nothing
    /// done, when nothing was kept or what was kept misses a pane this run
    /// shows (the post window, the documentation, every file), which the
    /// first arrangement then places.
    fn restore_arrangement(&mut self) -> bool {
        let Some(saved) = self.workspace.layout.clone() else {
            return false;
        };
        let Some(layout) = dock_layout::rename(&saved, &|role| {
            self.pane_of(role.as_str()?).map(Value::from)
        }) else {
            return false;
        };
        let named: Vec<i32> = dock_layout::panes(&layout)
            .iter()
            .filter_map(|v| v.as_i64().and_then(|v| i32::try_from(v).ok()))
            .collect();
        let Some(&of) = named
            .iter()
            .find(|w| self.files.iter().any(|f| f.win == **w))
        else {
            return false;
        };
        if !named.contains(&POST_WIN) || (self.docs_shown && !named.contains(&DOCS_WIN)) {
            return false;
        }
        self.link
            .dock(&json!({"verb": "restore", "layout": layout}));
        for f in self.files.iter().filter(|f| !named.contains(&f.win)) {
            self.link
                .dock(&json!({"verb": "join", "pane": f.win, "of": of}));
        }
        true
    }

    /// The role pane `win` is kept by: the post window, the documentation, a
    /// file by its path; none for an untitled file or a window not the
    /// editor's.
    fn role_of(&self, win: i32) -> Option<String> {
        match win {
            POST_WIN => Some("post".into()),
            DOCS_WIN => Some("docs".into()),
            project::PROJECT_WIN => Some("project".into()),
            _ => self
                .files
                .iter()
                .find(|f| f.win == win)
                .and_then(|f| f.path.as_ref())
                .map(|p| format!("file:{}", p.to_string_lossy())),
        }
    }

    /// The pane of this run that `role` names, if it is open.
    fn pane_of(&self, role: &str) -> Option<i32> {
        match role {
            "post" => Some(POST_WIN),
            "docs" => self.docs_shown.then_some(DOCS_WIN),
            "project" => self.project_panel().then_some(project::PROJECT_WIN),
            _ => {
                let path = Path::new(role.strip_prefix("file:")?);
                self.file_at(path).map(|f| f.win)
            }
        }
    }

    /// Split: the tab on screen goes to a group of its own on the right; with
    /// the files in two groups, they go back into one.
    fn split_or_join(&mut self, groups: &[Vec<i32>]) {
        let editors = self.editor_groups(groups);
        if editors.len() > 1 {
            let first = editors[0][0];
            for g in &editors[1..] {
                for &win in g {
                    self.link
                        .dock(&json!({"verb": "join", "pane": win, "of": first}));
                }
            }
        } else if let Some(win) = self.file_win(0) {
            let others: Vec<i32> = editors
                .first()
                .map(|g| g.iter().copied().filter(|&w| w != win).collect())
                .unwrap_or_default();
            if let Some(&of) = others.first() {
                self.link
                    .dock(&json!({"verb": "split", "pane": win, "side": "right", "of": of}));
            } else {
                // one file: the new one goes beside it
                self.new_file();
                if let Some(new) = self.active {
                    self.link
                        .dock(&json!({"verb": "split", "pane": new, "side": "right", "of": win}));
                }
            }
        }
        self.dock(json!({"verb": "layout"}), DockFor::Look);
        self.menus();
    }

    fn move_tab(&mut self, groups: &[Vec<i32>]) {
        let editors = self.editor_groups(groups);
        let Some(win) = self.file_win(0) else {
            return;
        };
        if let Some(other) = editors.iter().find(|g| !g.contains(&win)) {
            self.link
                .dock(&json!({"verb": "join", "pane": win, "of": other[0]}));
            self.show_file(win);
        }
    }

    /// The groups of the dock that hold files, each its files.
    fn editor_groups(&self, groups: &[Vec<i32>]) -> Vec<Vec<i32>> {
        groups
            .iter()
            .map(|g| {
                g.iter()
                    .copied()
                    .filter(|w| self.files.iter().any(|f| f.win == *w))
                    .collect::<Vec<i32>>()
            })
            .filter(|g| !g.is_empty())
            .collect()
    }

    fn is_window(&self, id: i32) -> bool {
        matches!(
            id,
            BAR_WIN | FOOT_WIN | POST_WIN | DOCS_WIN | EMPTY_WIN | project::PROJECT_WIN
        ) || self.files.iter().any(|f| f.win == id)
    }

    // -- the application's bar, the post window and the documentation

    /// **The application's bar**: a window along the dock's top, across it,
    /// holding the menu and the tools -- the application's, never a
    /// panel's. A tool performs the verb its menu entry does, and its tip
    /// says the key. At its end, one button per application opens a new
    /// one on a page of its own; the bar's tree stays whichever menu it
    /// shows, so they are there on every page.
    fn open_bar(&mut self) {
        let mut tree = self.window(BAR_WIN, "Editor");
        tree["dock_edge"] = json!("top");
        tree["h"] = json!(BAR_H);
        // a tool: a ghost button of 32 with its icon
        let tool = |id: i32, icon: &str, verb: &str, tip: &str| {
            json!({"id": id, "type": "button", "icon": icon, "flat": 1, "w": TOOL, "h": TOOL,
                "verb": verb, "tip": tip})
        };
        // the session's tools, shown beside the editor's menu alone
        let session = |id: i32, icon: &str, verb: &str, tip: &str| {
            let mut t = tool(id, icon, verb, tip);
            t["shown"] = json!(self.bar_own);
            t
        };
        tree["children"] = json!([{
            "id": BAR_WIN + 1, "type": "layout", "flow": "row", "pack": 1,
            "margin": "pad", "gap": 0, "children": [
                // the line between the menu's titles and the tools
                {"id": BAR_LINE, "type": "separator", "shown": self.bar_own},
                session(BAR_WIN + 2, "play", "evaluate_line", "Evaluate line or selection"),
                session(BAR_WIN + 3, "list-video", "evaluate_block", "Evaluate block"),
                session(BAR_WIN + 4, "square", "interrupt", "Interrupt"),
                session(BAR_WIN + 5, "rotate-ccw", "restart", "Restart the session"),
                // the applications, at the bar's end
                {"id": BAR_SPACE, "type": "layout", "weight": 1, "margin": 0},
                tool(APPS[0].0, APPS[0].2, &format!("app:{}", APPS[0].1), APPS[0].3),
                tool(APPS[1].0, APPS[1].2, &format!("app:{}", APPS[1].1), APPS[1].3),
                tool(APPS[2].0, APPS[2].2, &format!("app:{}", APPS[2].1), APPS[2].3),
                tool(APPS[3].0, APPS[3].2, &format!("app:{}", APPS[3].1), APPS[3].3),
                // the application's dialogs, closed: each is defined again
                // as it opens, over the dock
                {"id": PREFS_DIALOG, "type": "layout", "modal": 1, "open": 0},
                {"id": ENVS_DIALOG, "type": "layout", "modal": 1, "open": 0},
                {"id": project::MAKE_DIALOG, "type": "layout", "modal": 1, "open": 0},
                {"id": project::DELETE_DIALOG, "type": "layout", "modal": 1, "open": 0},
            ],
        }]);
        // the file dialogs, the host's, in the bar from the start: an open
        // is a set of one, and each keeps where the hand last went
        if let (Some(held), Some(children)) = (
            self.dialogs.dialogs(&filedialog::forms(self.lang.types)),
            tree["children"][0]["children"].as_array_mut(),
        ) {
            children.extend(held);
        }
        self.link.def(BAR_WIN, &tree);
    }

    /// **The bar shows the menu of window `from`**: its own, or an
    /// application's on the page shown. The session's tools are entries of
    /// the editor's menu, so they are shown beside it alone, and their line
    /// with them; the buttons that open an application stay on every page.
    fn bar_shows(&mut self, from: i64) {
        let own = from == i64::from(BAR_WIN);
        if own == self.bar_own {
            return;
        }
        self.bar_own = own;
        for id in [BAR_LINE, BAR_WIN + 2, BAR_WIN + 3, BAR_WIN + 4, BAR_WIN + 5] {
            self.link.set(id, &[("shown", json!(own))]);
        }
    }

    /// **The look the editor kept before the host kept it**, handed to the
    /// host once as the reader's choice, and never kept here again
    /// (`crate::host::look`): the settings are written at once without it,
    /// so a later run does not hand an old choice over a newer one.
    fn migrate_theme(&mut self) {
        let Some(pref) = self.settings.theme.take() else {
            return;
        };
        let verb = match pref {
            ThemePref::Light => "theme_light",
            ThemePref::Dark => "theme_dark",
            ThemePref::System => "theme_system",
        };
        self.link.verb(BAR_WIN, verb);
        self.settings.save();
    }

    /// **The application's footer**: a window along the dock's bottom,
    /// across it, holding nothing but its status bar -- the dock's, which
    /// says what the pane with the keyboard says and, at its left end, the
    /// session's state ([`App::say_session`]).
    fn open_footer(&mut self) {
        let mut tree = self.window(FOOT_WIN, "Status");
        tree["dock_edge"] = json!("bottom");
        tree["status"] = json!(1);
        tree["status_items"] = Self::session_section(self.lang.name, "destructive");
        self.link.def(FOOT_WIN, &tree);
    }

    /// **The session's section of the footer's bar**: a dot in its state's
    /// color and what it says.
    fn session_section(line: &str, dot: &str) -> Value {
        json!([
            // the look, from every page: the host's switch, at the far left
            {"key": "look", "icon": "sun-moon", "verb": "theme_toggle",
                "tip": "Light or dark", "side": "left"},
            {"key": "session", "text": line, "dot": dot, "side": "left",
                "tip": "Session"},
        ])
    }

    fn open_post(&mut self) {
        let mut tree = self.window(POST_WIN, "Post window");
        // its tools (clear, autoscroll) are its panel's header, and nothing
        // could open it again once closed
        tree["header"] = json!(POST);
        tree["closable"] = json!(0);
        // nor taken out of the dock: a window of its own could be closed,
        // and no menu brings the post window back
        tree["dock_stay"] = json!(1);
        tree["children"] = json!([{
            "id": POST, "type": "post", "autoscroll": self.settings.autoscroll,
            "tools": 1, "text_size": self.settings.text_size(),
        }]);
        self.link.def(POST_WIN, &tree);
    }

    fn post(&self, kind: &str, text: &str) {
        self.link.set(POST, &[(kind, json!(text))]);
    }

    fn open_docs(&mut self) {
        let mut tree = self.window(DOCS_WIN, "Documentation");
        // its way back, where the page is and find are its panel's header
        tree["header"] = json!(DOCS);
        // its view takes the window's verbs (search, from the menu) and its
        // keys, before anything in it was pressed
        tree["main"] = json!(DOCS);
        let mut docs = json!({
            "id": DOCS, "type": "docs", "text_size": self.settings.text_size(),
        });
        // the header's folder button, where a folder can be chosen
        if self.offers.docs_folder {
            docs["folder"] = json!("docs_folder");
        }
        tree["children"] = json!([docs]);
        self.link.def(DOCS_WIN, &tree);
        self.docs_shown = true;
        self.feed_docs();
    }

    /// The documentation beside the editor, as the first arrangement puts it.
    fn place_docs(&mut self) {
        if let Some(of) = self.file_win(0) {
            self.link
                .dock(&json!({"verb": "split", "pane": DOCS_WIN, "side": "right", "of": of}));
        }
        self.home_panels();
    }

    /// **A panel the session opens is a tab over the documentation** -- a
    /// plot, a curve's editor, any window a script shows -- rather than a
    /// column of its own, and over the post window while the documentation
    /// is closed: said to the dock whenever the documentation comes or goes.
    fn home_panels(&self) {
        let of = if self.docs_shown { DOCS_WIN } else { POST_WIN };
        self.link.dock(&json!({"verb": "panel_home", "of": of}));
    }

    fn show_docs(&mut self) {
        if !self.docs_shown {
            self.open_docs();
            self.place_docs();
            self.menus();
        }
        self.dock(json!({"verb": "select", "pane": DOCS_WIN}), DockFor::Look);
        // and the keyboard on it, so what it was opened for is typed there
        self.link.set(DOCS, &[("focus", json!(1))]);
    }

    fn feed_docs(&self) {
        let Some((books, documents, roots)) = &self.docs else {
            return;
        };
        if !self.docs_shown {
            return;
        }
        // what a document no longer has is taken away
        let documents: serde_json::Map<String, Value> = documents
            .iter()
            .map(|(k, v)| (k.clone(), Value::from(v.as_str())))
            .collect();
        self.link.set(
            DOCS,
            &[
                ("books", serde_json::to_value(books).unwrap_or(Value::Null)),
                ("documents", Value::Object(documents)),
                ("roots", json!(roots)),
            ],
        );
    }

    /// Help on a name in the documentation: the panel is shown, at the
    /// name's entry, or at pydoc's text for it.
    fn show_help(&mut self, help: Value) {
        if self.docs.is_none() {
            self.help_waiting = Some(help);
            return;
        }
        self.show_docs();
        self.link.set(DOCS, &[("help", help)]);
    }

    fn choose_docs_folder(&mut self) {
        if !self.offers.docs_folder {
            return;
        }
        let start = config::get().docs_dir.map(PathBuf::from);
        self.ask_path(Purpose::DocsFolder, start);
    }

    fn set_docs_dir(&mut self, dir: Option<String>) {
        if let Some(d) = &dir
            && !self.platform.is_dir(Path::new(d))
        {
            return self.post("info", &format!("Not a folder: {d}\n"));
        }
        match config::update(|c| c.docs_dir = dir) {
            Ok(_) => {
                self.platform.read_docs();
                self.show_preferences();
            }
            Err(e) => self.post("info", &format!("{e}\n")),
        }
    }

    // -- the session

    fn on_py(&mut self, m: Value) {
        let kind = m.get("type").and_then(Value::as_str).unwrap_or("");
        let text = m.get("text").and_then(Value::as_str).unwrap_or("");
        let id = m.get("id").and_then(Value::as_u64);
        match kind {
            "ready" => {
                self.py.alive = true;
                self.py.version = text.split(' ').next().unwrap_or("").to_string();
                let says = format!("{} {} ready\n", self.lang.name, self.py.version);
                self.post("info", &says);
                self.say_session();
                // what is asked from now on waits for the startup code
                self.held.get_or_insert_with(Vec::new);
                self.platform.read_startup();
            }
            "done" => {
                if let Some(id) = id {
                    self.py.busy.remove(&id);
                }
                self.say_session();
                // what ran may have written in the project
                self.relist();
            }
            "out" | "err" | "result" | "info" => self.post(kind, text),
            "sys" => self.post("out", text),
            "shadowed" => {
                let names: Vec<&str> = m["data"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .collect();
                if !names.is_empty() {
                    let says = format!("Shadowed {}: {}\n", self.lang.own_names, names.join(", "));
                    self.post("info", &says);
                }
            }
            "help" | "inspect" | "signatures" | "complete" => {
                if let Some(query) = id.and_then(|id| self.queries.remove(&id)) {
                    self.answered(query, &m);
                }
            }
            _ => {}
        }
    }

    fn answered(&mut self, query: Query, m: &Value) {
        let data = m.get("data").cloned().unwrap_or(Value::Null);
        match query {
            Query::Complete(code) => {
                let list = if data.is_array() { data } else { json!([]) };
                self.link.set(code, &[("completions", list)]);
            }
            Query::Signatures(code) => {
                let first = data.get(0).cloned().unwrap_or(Value::Null);
                self.link.set(code, &[("signature", first)]);
            }
            Query::Inspect(code) => self.link.set(code, &[("inspected", data)]),
            Query::HelpInspect { text } => {
                let expr = data
                    .get("fullname")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .unwrap_or(&text)
                    .to_string();
                let info = if data.is_object() {
                    data
                } else {
                    json!({"name": text})
                };
                self.query("help", json!({"expr": expr}), Query::HelpText { info });
            }
            Query::HelpText { info } => {
                let text = m.get("text").and_then(Value::as_str).unwrap_or("");
                let name = info.get("name").cloned().unwrap_or(Value::Null);
                let help = json!({
                    "name": name,
                    "qualname": info.get("qualname").cloned().unwrap_or_else(|| name.clone()),
                    "fullname": info.get("fullname").cloned().unwrap_or_else(|| name.clone()),
                    "text": text,
                    "source": "Python",
                });
                self.show_help(help);
            }
        }
    }

    /// A question to the session; one asked while it is not running has no
    /// answer, and the element is told so at once -- unless the platform
    /// answers questions apart from the session.
    fn query(&mut self, op: &str, mut request: Value, query: Query) {
        if !self.py.alive && !self.platform.answers_without_session() {
            let empty = json!({"type": op, "data": null, "text": ""});
            return self.answered(query, &empty);
        }
        let id = self.next_request;
        self.next_request += 1;
        request["id"] = json!(id);
        request["op"] = json!(op);
        self.queries.insert(id, query);
        if let Err(e) = self.platform.ask(&request) {
            self.queries.remove(&id);
            self.post("err", &format!("{e}\n"));
        }
    }

    /// A position in the code of window `win`, as the driver reads one:
    /// the text, a line counted from one and a column from zero, and the
    /// file it is in.
    fn at(&self, win: i32, args: &[OscType]) -> Value {
        let file = self
            .files
            .iter()
            .find(|f| f.win == win)
            .and_then(|f| f.path.as_ref())
            .map(|p| p.to_string_lossy().into_owned());
        json!({
            "source": wire::text(args, 0),
            "line": wire::int(args, 1),
            "column": wire::int(args, 2),
            "file": file,
        })
    }

    fn evaluate(&mut self, win: i32, code: &str, line: i64) {
        let file = self
            .files
            .iter()
            .find(|f| f.win == win)
            .map(File::run_as)
            .unwrap_or_default();
        self.eval(code, &file, line);
    }

    /// **One evaluation**: sent, or held until the session has run its
    /// startup code -- started first if it is not running -- so that the
    /// startup code runs before it, on every platform.
    fn eval(&mut self, code: &str, file: &str, line: i64) {
        let id = self.next_request;
        self.next_request += 1;
        self.py.busy.insert(id);
        self.say_session();
        let request = json!({"id": id, "op": "eval", "code": code, "file": file, "line": line});
        if !self.py.alive {
            if let Err(e) = self.platform.start_session() {
                self.py.busy.remove(&id);
                self.post("err", &format!("{e}\n"));
                self.say_session();
                return;
            }
            self.held.get_or_insert_with(Vec::new).push(request);
        } else if let Some(held) = self.held.as_mut() {
            held.push(request);
        } else {
            self.send_eval(&request);
        }
    }

    fn send_eval(&mut self, request: &Value) {
        if let Err(e) = self.platform.send(request) {
            if let Some(id) = request["id"].as_u64() {
                self.py.busy.remove(&id);
            }
            self.post("err", &format!("{e}\n"));
            self.say_session();
        }
    }

    /// The ids of the evaluations held for the startup code.
    fn held_ids(&self) -> impl Iterator<Item = u64> + '_ {
        self.held.iter().flatten().filter_map(|r| r["id"].as_u64())
    }

    /// **The startup code read**, for the session that is ready: it runs,
    /// shown in the post window, and then what waited for it. One read for
    /// a session that ended meanwhile waits for the next to be ready.
    fn on_startup(&mut self, code: Result<String, String>) {
        if !self.py.alive {
            return;
        }
        let Some(held) = self.held.take() else {
            return;
        };
        match code {
            Ok(code) if !code.trim().is_empty() => {
                self.post("info", &format!("Startup code ({}):\n", self.lang.name));
                self.post("out", &format!("{}\n", code.trim_end()));
                let id = self.next_request;
                self.next_request += 1;
                self.py.busy.insert(id);
                self.say_session();
                let request =
                    json!({"id": id, "op": "eval", "code": code, "file": STARTUP_FILE, "line": 1});
                self.send_eval(&request);
            }
            Ok(_) => {}
            Err(e) => self.post("err", &format!("The startup code could not be read: {e}\n")),
        }
        for request in held {
            self.send_eval(&request);
        }
    }

    /// **The user's startup code, in a tab**: their file, made from the
    /// editor's own first if they have none.
    fn edit_startup(&mut self) {
        self.editing_startup = true;
        self.platform.make_startup(None);
    }

    fn on_startup_made(&mut self, made: Result<(), String>) {
        let open = std::mem::take(&mut self.editing_startup);
        match made {
            Ok(()) if open => {
                let file = self.platform.startup_file();
                self.open_path(&file, Read::Open);
            }
            Ok(()) => {}
            Err(e) => self.post("err", &format!("The startup file could not be made: {e}\n")),
        }
    }

    /// **The startup code the configuration kept**, before it was a file of
    /// the user's: written to that file, unless there is one, and dropped
    /// from the configuration, once.
    fn migrate_startup(&mut self) {
        let Some(code) = config::get().startup_code else {
            return;
        };
        if let Err(e) = config::update(|c| c.startup_code = None) {
            self.post("info", &format!("{e}\n"));
        }
        if !code.trim().is_empty() {
            self.platform.make_startup(Some(code));
        }
    }

    /// **An application of `kind`**, over what `options` say or empty, which
    /// the host opens on a page of its own (`/gui_app_open`): the host's to
    /// hold, the editor's session none of its business.
    fn open_app(&mut self, kind: &str, options: &Value) {
        self.link.send(
            "/gui_app_open",
            vec![
                OscType::Int(0),
                OscType::String(kind.into()),
                OscType::String(options.to_string()),
            ],
        );
    }

    fn interrupt(&mut self) {
        if let Err(e) = self.platform.interrupt() {
            self.post("info", &format!("{e}\n"));
        }
    }

    /// **What a session that ended left, settled once the host listed its
    /// applications' windows**: an application's window is let go of, and
    /// goes on as the host's own with its work, which a session takes again
    /// by its id; every other window of the session's is freed. A window
    /// the bar opened that a session took is let go of too. With no list,
    /// every window the session left is freed.
    fn settle_orphans(&mut self, listed: &Value) {
        let orphans = std::mem::take(&mut self.orphans);
        let (released, freed) = left_behind(&orphans, &self.apps, listed);
        for id in released {
            self.release(id);
        }
        for id in freed {
            self.link.free(id);
        }
    }

    /// `/gui_app_release`: window `id` is the host's own from now on.
    fn release(&self, id: i32) {
        self.link
            .send("/gui_app_release", vec![OscType::Int(0), OscType::Int(id)]);
    }

    /// **The session's windows go with it**, but an application's: they
    /// opened in the editor's dock, and a session that ended or restarts
    /// answers for none of them; an application's window goes on with its
    /// work ([`App::settle_orphans`]).
    fn free_session_windows(&mut self) {
        self.dock(json!({"verb": "layout"}), DockFor::Orphans);
    }

    fn restart(&mut self) {
        self.post(
            "info",
            &format!("Restarting the {} session...\n", self.lang.name),
        );
        self.py.alive = false;
        self.free_session_windows();
        if let Err(e) = self.platform.restart() {
            self.post("err", &format!("{e}\n"));
        }
    }

    /// **The session's state, in the footer**: its dot (stopped, running,
    /// ready) and `<language> <version> | <environment> | <state>`, the
    /// environment where the platform keeps them.
    fn say_session(&self) {
        let state = if !self.py.alive {
            "stopped".to_string()
        } else if self.py.busy.is_empty() {
            "ready".to_string()
        } else {
            format!("running ({})", self.py.busy.len())
        };
        let env = match &self.py.env {
            Some(name) => format!(" | environment \"{name}\""),
            None if self.offers.envs => " | system".into(),
            None => String::new(),
        };
        let dot = if !self.py.alive {
            "destructive"
        } else if self.py.busy.is_empty() {
            "success"
        } else {
            "warning"
        };
        let python = if self.py.version.is_empty() {
            self.lang.name.to_string()
        } else {
            format!("{} {}", self.lang.name, self.py.version)
        };
        let line = format!("{python}{env} | {state}");
        self.link.set(
            FOOT_WIN,
            &[("status_items", Self::session_section(&line, dot))],
        );
    }

    /// **Code drawn in the chosen family**: its two weights handed to the
    /// host, or the host's own face again for the bundled one -- and for a
    /// family no longer installed, which is how the current editor falls
    /// back too.
    fn apply_font(&self) {
        let family = self
            .settings
            .font
            .as_ref()
            .and_then(|name| self.fonts.iter().find(|f| &f.name == name));
        let read = |path: Option<&PathBuf>| path.map(|p| self.platform.font(p)).unwrap_or_default();
        let regular = read(family.map(|f| &f.regular));
        // a family with no bold draws its bold as its regular, not as the
        // host's own
        let bold = match family.and_then(|f| f.bold.as_ref()) {
            Some(path) => read(Some(path)),
            None => regular.clone(),
        };
        for (bytes, weight) in [(regular, "mono"), (bold, "mono_bold")] {
            self.link.send(
                "/gui_font",
                vec![OscType::Blob(bytes), OscType::String(weight.into())],
            );
        }
    }

    fn zoom(&mut self, delta: Option<f32>) {
        self.settings.zoom(delta);
        self.settings.save();
        let size = json!(self.settings.text_size());
        self.set_codes("text_size", &size);
        self.link.set(POST, &[("text_size", size.clone())]);
        self.link.set(DOCS, &[("text_size", size)]);
    }

    fn set_codes(&self, key: &str, value: &Value) {
        for f in &self.files {
            self.link.set(f.code(), &[(key, value.clone())]);
        }
    }

    // -- the menus

    /// **The menu every window of the editor carries**, as its state reads
    /// now.
    fn menu(&self) -> Value {
        let split = self.editor_split();
        let file = self.file_menu();
        let mut menu = json!([
            file,
            {"label": "Edit", "menu": [
                {"label": "Undo", "verb": "undo"},
                {"label": "Redo", "verb": "redo"},
                "-",
                {"label": "Cut", "verb": "cut"},
                {"label": "Copy", "verb": "copy"},
                {"label": "Paste", "verb": "paste"},
                {"label": "Select All", "verb": "select_all"},
                "-",
                {"label": "Find and Replace", "verb": "find"},
                {"label": "Find Next", "verb": "find_next"},
                {"label": "Go to Line", "verb": "go_to_line"},
                {"label": "Toggle Comment", "verb": "toggle_comment"},
            ]},
            {"label": "Session", "menu": [
                {"label": "Evaluate Line or Selection", "verb": "evaluate_line"},
                {"label": "Evaluate Block", "verb": "evaluate_block"},
                {"label": "Evaluate Contiguous Lines as a Block", "verb": "eval_paragraph",
                    "checked": self.settings.eval_paragraph},
                "-",
                {"label": "Interrupt", "verb": "interrupt"},
                {"label": "Restart Session", "verb": "restart"},
                {"label": "Edit Startup Code", "verb": "edit_startup"},
                {"label": "Python Environments...", "verb": "environments"},
                "-",
                {"label": "Clear Post Window", "verb": "clear_post"},
            ]},
            {"label": "View", "menu": [
                {"label": "Project", "verb": "show_project", "checked": self.project_panel(),
                    "enabled": self.project.is_some()},
                {"label": "Documentation", "verb": "show_docs", "checked": self.docs_shown},
                {"label": "Split Editor", "verb": "split_editor", "checked": split},
                {"label": "Move Tab to Other Editor", "verb": "move_tab", "enabled": split},
                {"label": "Font", "menu": self.font_menu()},
                "-",
                {"label": "Increase Size", "verb": "zoom_in"},
                {"label": "Decrease Size", "verb": "zoom_out"},
                {"label": "Default Size", "verb": "zoom_reset"},
                // the look, at the end of every application's View menu
                "-",
                clausters_apps::chrome::theme_menu(),
            ]},
            {"label": "Help", "menu": [
                {"label": "Documentation", "verb": "docs"},
                {"label": "Search Documentation", "verb": "search_docs"},
                {"label": "Documentation Folder...", "verb": "docs_folder"},
                "-",
                {"label": "Keyboard Shortcuts", "verb": "keys"},
            ]},
        ]);
        // what the platform does not have is not offered
        let mut hidden = Vec::new();
        if !self.offers.quit {
            hidden.push("quit");
        }
        if !self.offers.envs {
            hidden.push("environments");
        }
        if !self.offers.docs_folder {
            hidden.push("docs_folder");
        }
        if !self.offers.fonts {
            hidden.push("Font");
        }
        hide(&mut menu, &hidden);
        menu
    }

    /// **File**: every application's ([`clausters_apps::chrome::file_menu`]),
    /// its file a tab's, with the files of its language used recently, which
    /// the host lists, the projects after the files' opening and before the
    /// saving, and the preferences, and the program's quit where the window
    /// has none.
    fn file_menu(&self) -> Value {
        use clausters_apps::chrome::{File, file_menu, word};
        use clausters_editing::verbs::{EDITOR, titled};
        titled(file_menu(&File {
            files: true,
            saves: true,
            recent: Some(self.platform.language().types),
            close_file: "close_tab",
            opens: vec![self.project_words()],
            last: vec![word(EDITOR, "quit")],
            ..File::new(EDITOR)
        }))
    }

    /// View > Font: the bundled face, then the system's monospaced
    /// families, the one in use checked.
    fn font_menu(&self) -> Value {
        let chosen = self.settings.font.as_deref().unwrap_or(platform::BUNDLED);
        let entry = |name: &str, label: String| {
            json!({"label": label, "verb": format!("font:{name}"), "group": "font",
                "checked": name == chosen})
        };
        let mut entries = vec![entry(
            platform::BUNDLED,
            format!("{} (bundled)", platform::BUNDLED),
        )];
        if !self.fonts.is_empty() {
            entries.push(json!("-"));
        }
        entries.extend(self.fonts.iter().map(|f| entry(&f.name, f.name.clone())));
        Value::Array(entries)
    }

    /// Whether the files are in more than one group, as last seen.
    fn editor_split(&self) -> bool {
        self.split
    }

    /// The application's menu, as the state now reads.
    fn menus(&self) {
        self.link.set(BAR_WIN, &[("menu", self.menu())]);
    }

    // -- the application's dialogs: the preferences and the environments

    /// **A dialog of the application's goes up**, over the whole dock: the
    /// bar holds it, so it is the application's rather than a panel's. One
    /// at a time, as a dialog takes everything behind it.
    fn show_dialog(&mut self, mut dialog: Value, spare: i32) {
        number(&mut dialog, spare);
        dialog["open"] = json!(1);
        if let Some(id) = dialog["id"].as_i64().and_then(|id| i32::try_from(id).ok()) {
            self.link.def(id, &dialog);
        }
        self.menus();
    }

    /// Whether a dialog is up, which takes everything behind it.
    fn dialog_up(&self) -> bool {
        self.prefs.is_some()
            || self.envs_open
            || self.making.is_some()
            || self.deleting.is_some()
            || self.file_dialog.is_some()
    }

    /// The dialog of the application's that is up goes.
    fn close_dialog(&mut self) {
        self.prefs = None;
        self.envs_open = false;
        self.making = None;
        self.deleting = None;
        self.env_deleting = None;
        for id in [
            PREFS_DIALOG,
            ENVS_DIALOG,
            project::MAKE_DIALOG,
            project::DELETE_DIALOG,
        ] {
            self.link.set(id, &[("open", json!(0))]);
        }
        self.menus();
    }

    /// What preference `row` is now.
    fn preference(&self, row: &Row) -> Value {
        let startup = self.platform.startup_file();
        let startup = startup.to_string_lossy();
        preferences::value(&row.key, &self.settings, &config::get(), &startup)
    }

    /// **The preferences' window**, every application's, over the editor's
    /// sections.
    fn open_prefs(&mut self) {
        if self.dialog_up() {
            return;
        }
        let sections = preferences::sections(self.offers.docs_folder);
        let shown = Shown::new(&sections, PREFS_DIALOG, None, &|_, row| {
            self.preference(row)
        });
        let dialog = shown.dialog();
        let spare = PREFS_DIALOG + i32::try_from(shown.widgets().count()).unwrap_or(0);
        self.prefs = Some(shown);
        self.show_dialog(dialog, spare);
    }

    /// **A report of the preferences' window**, carried out: `true` when it
    /// was one.
    fn on_preference(&mut self, id: i32, tag: &str, args: &[OscType]) -> bool {
        let values: Vec<Value> = args.iter().map(wire::json).collect();
        let Some(change) = self
            .prefs
            .as_mut()
            .and_then(|shown| shown.event(id, tag, &values))
        else {
            return false;
        };
        for (widget, props) in &change.set {
            self.link.set_all(*widget, props);
        }
        match change.said {
            Some(Asked::Chosen { key, value }) => self.prefer(&key, &value),
            Some(Asked::Restored(keys)) => {
                let sections = preferences::sections(self.offers.docs_folder);
                for row in sections.iter().flat_map(Section::rows) {
                    if keys.contains(&row.key) {
                        self.prefer(&row.key, &row.factory);
                    }
                }
                self.show_preferences();
            }
            Some(Asked::Pressed { name, .. }) => match name.as_str() {
                preferences::CHOOSE => self.choose_docs_folder(),
                preferences::BUNDLED => self.set_docs_dir(None),
                _ => {
                    self.close_dialog();
                    self.edit_startup();
                }
            },
            Some(Asked::Closed) => self.close_dialog(),
            None => {}
        }
        true
    }

    /// Preference `key` is `value` from now on.
    fn prefer(&mut self, key: &str, value: &Value) {
        match key {
            preferences::REOPEN => self.settings.reopen_files = value == &json!(true),
            preferences::INDENT => {
                self.settings.indent = value.as_str().unwrap_or("4").into();
                let indent = self.settings.indent_prop();
                self.set_codes("indent", &indent);
            }
            _ => return,
        }
        self.settings.save();
    }

    /// The preferences' window, where it is up, shows what they are now.
    fn show_preferences(&mut self) {
        let Some(mut shown) = self.prefs.take() else {
            return;
        };
        for (widget, props) in shown.refresh(&|_, row| self.preference(row)) {
            self.link.set_all(widget, &props);
        }
        self.prefs = Some(shown);
    }

    fn open_envs(&mut self) {
        if self.dialog_up() {
            return;
        }
        let dialog = json!({
            "id": ENVS_DIALOG, "type": "layout", "modal": 1, "wide": 1, "hug": 1,
            "title": "Python Environments",
            "description": "They are kept in the editor's data folder. The session uses the marked environment, also after reopening the editor.",
            "flow": "col",
            "children": [
                field(&[caption("Environments"), self.envs_list()]),
                {"type": "layout", "flow": "col", "hug": 1, "margin": "gap_xl", "gap": "gap_xl", "frame": 1,
                    "children": [
                    json!({"type": "label", "text": "New environment", "variant": "caption"}),
                    field(&[
                        caption("1. Install source"),
                        json!({"id": ENVS_SOURCE, "type": "text",
                            "value": self.fields.get(&ENVS_SOURCE).cloned().unwrap_or_default()}),
                        help("What pip installs in it: a package name, a path or a URL, with any pip options."),
                    ]),
                    field(&[
                        caption("2. Environment name"),
                        buttons(&[
                            json!({"id": ENVS_NAME, "type": "text", "weight": 1,
                                "value": self.fields.get(&ENVS_NAME).cloned().unwrap_or_default()}),
                            json!({"id": ENVS_CREATE, "type": "button", "label": "Create",
                                "variant": "default"}),
                        ]),
                        help("A short name: letters, digits, \".\", \"_\" or \"-\"."),
                    ]),
                ]},
                // **nothing to say is no row**: shown once it says something
                {"id": ENVS_STATUS, "type": "label", "text": "", "wrap": 1, "muted": 1,
                    "shown": 0},
                footer_of(&[json!({"id": ENVS_CLOSE, "type": "button", "label": "Close", "default": 1,
                    "variant": "outline"})]),
                {"id": ENVS_ASK, "type": "layout", "modal": 1, "alert": 1, "hug": 1, "open": 0,
                    "flow": "col", "children": [footer_of(&[
                        json!({"id": ENVS_KEEP, "type": "button", "label": "Cancel", "default": 1,
                            "variant": "outline"}),
                        json!({"id": ENVS_DELETE, "type": "button", "label": "Delete",
                            "variant": "destructive"}),
                    ])]},
            ]
        });
        self.envs_open = true;
        self.show_dialog(dialog, ENVS_SPARE);
    }

    /// The list of environments, a row each, the system's Python first.
    fn envs_list(&self) -> Value {
        let envs = self.platform.envs();
        let system_active = !envs.iter().any(|e| e.active);
        // **a row is two lines**, as the reference's: the name in the medium
        // weight with its Python beside it, quiet, and under them where it
        // was installed from, in the code face
        let row =
            |i: i32, name: String, version: String, source: String, active: bool, tools: bool| {
                let base = ENVS_ROWS + i * 10;
                let mut head = vec![json!({"id": base + 6, "type": "label", "text": name,
                "variant": "caption"})];
                if !version.is_empty() {
                    head.push(json!({"id": base + 7, "type": "label", "text": version,
                    "muted": 1}));
                }
                let text = json!({"id": base + 1, "type": "layout", "flow": "col", "weight": 1,
                "margin": 0, "gap": "gap_xs", "hug": 1, "children": [
                    {"type": "layout", "flow": "row", "pack": 1, "margin": 0, "gap": "gap_lg",
                        "hug": 1, "children": head},
                    {"id": base + 8, "type": "label", "text": source, "variant": "code"},
                ]});
                let mut children = vec![text];
                if active {
                    children.push(
                    json!({"id": base + 2, "type": "label", "text": "in use", "variant": "badge"}),
                );
                } else {
                    children.push(json!({"id": base + 3, "type": "button", "label": "Use",
                    "variant": "ghost", "size": "sm"}));
                }
                if tools {
                    children.push(
                        json!({"id": base + 4, "type": "button", "icon": "refresh-cw",
                    "variant": "ghost", "size": "sm", "tip": "Reinstall from its install source"}),
                    );
                    children.push(json!({"id": base + 5, "type": "button", "icon": "trash",
                    "variant": "ghost", "size": "sm", "tip": "Delete the environment"}));
                }
                json!({"id": base, "type": "layout", "flow": "row", "pack": 1, "gap": "gap_lg",
                "children": children})
            };
        let mut rows = vec![row(
            0,
            self.lang.system.into(),
            String::new(),
            self.platform.default_interpreter(),
            system_active,
            false,
        )];
        for (i, e) in envs.iter().enumerate() {
            let version = if e.version.is_empty() {
                String::new()
            } else {
                format!("Python {}", e.version)
            };
            let source = if e.source.is_empty() {
                "only jedi, for the completions".to_string()
            } else {
                e.source.clone()
            };
            rows.push(row(
                i as i32 + 1,
                e.name.clone(),
                version,
                source,
                e.active,
                true,
            ));
        }
        // a divided list in a frame, as the reference's
        json!({"id": ENVS_LIST, "type": "layout", "flow": "col", "frame": 1, "divide": 1,
            "margin": 0, "hug": 1, "children": rows})
    }

    fn envs_refresh(&mut self, status: &str) {
        if !self.envs_open {
            return;
        }
        self.link.def(ENVS_LIST, &self.envs_list());
        self.envs_say(status);
    }

    /// What the environments' dialog says it is doing.
    fn envs_say(&self, text: &str) {
        self.link.set(
            ENVS_STATUS,
            &[("text", json!(text)), ("shown", json!(!text.is_empty()))],
        );
    }

    fn envs_row(&mut self, id: i32) {
        let i = (id - ENVS_ROWS) / 10;
        let what = (id - ENVS_ROWS) % 10;
        let name = if i == 0 {
            None
        } else {
            self.platform
                .envs()
                .get(i as usize - 1)
                .map(|e| e.name.clone())
        };
        let result = match (what, name) {
            (3, name) => self.platform.use_env(name),
            (4, Some(name)) => {
                self.envs_say(&format!(
                    "Updating \"{name}\"... (progress in the post window)"
                ));
                let started = self.platform.install_in_env(name);
                return self.report_envs(started);
            }
            (5, Some(name)) => return self.envs_ask(name),
            _ => return,
        };
        let status = result.err().unwrap_or_default();
        self.envs_refresh(&status);
    }

    /// **Environment `name` is asked about before it is deleted**, with what
    /// was installed in it.
    fn envs_ask(&mut self, name: String) {
        let props = [
            (
                "title",
                json!(format!("Delete the environment \"{name}\"?")),
            ),
            (
                "description",
                json!(format!(
                    "Its folder has every package installed in it. {}",
                    clausters_apps::files::deleted_where(false)
                )),
            ),
            ("open", json!(1)),
        ];
        self.link.set(ENVS_ASK, &props);
        self.env_deleting = Some(name);
    }

    /// **The question answered**: the environment it named is deleted, or
    /// nothing is.
    fn envs_delete(&mut self, yes: bool) {
        self.link.set(ENVS_ASK, &[("open", json!(0))]);
        if let Some(name) = self.env_deleting.take().filter(|_| yes) {
            let status = self.platform.delete_env(name).err().unwrap_or_default();
            self.envs_refresh(&status);
        }
    }

    fn envs_create(&mut self) {
        let name = self.fields.get(&ENVS_NAME).cloned().unwrap_or_default();
        let name = name.trim().to_string();
        let source = self.fields.get(&ENVS_SOURCE).cloned().unwrap_or_default();
        if name.is_empty() {
            return self.envs_say("Name the environment first.");
        }
        self.envs_say(&format!(
            "Creating \"{name}\"... (progress in the post window)"
        ));
        let result = self.platform.create_env(name, source);
        self.report_envs(result);
    }

    fn report_envs(&mut self, started: Result<(), String>) {
        if let Err(e) = started {
            self.envs_say(&e);
        }
    }
}

/// **Takes out of a menu the entries named in `hidden`**, by their verb or,
/// for a submenu, its label, and the separators that are left with nothing
/// to separate.
fn hide(menu: &mut Value, hidden: &[&str]) {
    let Some(items) = menu.as_array_mut() else {
        return;
    };
    items.retain(|item| {
        let named = |key: &str| item[key].as_str().is_some_and(|v| hidden.contains(&v));
        !named("verb") && !(item.get("menu").is_some() && named("label"))
    });
    for item in items.iter_mut() {
        if let Some(sub) = item.get_mut("menu") {
            hide(sub, hidden);
        }
    }
    let line = |item: &Value| item.as_str() == Some("-");
    let mut tidy: Vec<Value> = Vec::new();
    for item in items.drain(..) {
        if line(&item) && tidy.last().is_none_or(line) {
            continue;
        }
        tidy.push(item);
    }
    if tidy.last().is_some_and(line) {
        tidy.pop();
    }
    *items = tidy;
}

/// Whether an event's argument is on.
fn on(v: &OscType) -> bool {
    match v {
        OscType::Int(i) => *i != 0,
        OscType::Long(i) => *i != 0,
        OscType::Float(f) => *f != 0.0,
        OscType::Double(f) => *f != 0.0,
        OscType::Bool(b) => *b,
        _ => false,
    }
}

/// **The call that names the editor's page [`PAGE`]**, from a dock's
/// state: the page the post window is on, renamed when it is named
/// otherwise; none once it is, or while the post window is on no page.
fn page_rename(state: &Value) -> Option<Value> {
    let name = post_page(state)?["name"].as_str()?;
    (name != PAGE).then(|| json!({"verb": "page_rename", "name": name, "to": PAGE}))
}

/// The page of a dock's state the post window is on, as the dock answered
/// it (its `name` and its `layout`).
fn post_page(state: &Value) -> Option<&Value> {
    state["pages"].as_array()?.iter().find(|p| {
        dock_layout::panes(&p["layout"])
            .iter()
            .any(|id| id.as_i64() == Some(i64::from(POST_WIN)))
    })
}

/// The groups of a dock's state, each its panes in tab order.
fn groups(state: &Value) -> Vec<Vec<i32>> {
    state
        .get("bars")
        .and_then(Value::as_array)
        .map(|bars| {
            bars.iter()
                .map(|b| {
                    b.get("panes")
                        .and_then(Value::as_array)
                        .map(|p| {
                            p.iter()
                                .filter_map(|v| v.as_i64())
                                .map(|v| v as i32)
                                .collect()
                        })
                        .unwrap_or_default()
                })
                .collect()
        })
        .unwrap_or_default()
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.to_string_lossy().into_owned())
}

/// **What a session that ended left, as the host listed its applications'
/// windows** (`listed`, a `/gui_app_list` answer): the windows to let go of
/// -- each of the session's `orphans` that is an application's, and each
/// of the bar's `apps` a client holds -- and the windows to free, the rest
/// of the orphans. With no list, every orphan is freed.
fn left_behind(orphans: &[i32], apps: &[i32], listed: &Value) -> (Vec<i32>, Vec<i32>) {
    let windows: Vec<(i32, bool)> = listed["ok"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|w| {
            Some((
                i32::try_from(w["window"].as_i64()?).ok()?,
                w["held"] == true,
            ))
        })
        .collect();
    let (mut released, freed): (Vec<i32>, Vec<i32>) = orphans
        .iter()
        .partition(|id| windows.iter().any(|(w, _)| w == *id));
    released.extend(
        windows
            .iter()
            .filter(|(w, held)| *held && apps.contains(w))
            .map(|(w, _)| *w),
    );
    (released, freed)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// **The preferences' window fits the block of ids it is numbered in**,
    /// under the next of the editor's own, whatever the platform offers.
    #[test]
    fn the_preferences_fit_their_ids() {
        for docs_folder in [false, true] {
            let sections = crate::preferences::sections(docs_folder);
            let count = i32::try_from(Shown::ids(&sections)).unwrap();
            assert!(PREFS_DIALOG + count <= ENVS_SPARE, "{count} ids");
        }
    }

    /// **The editor's page is named Code**: the page the post window is on
    /// is renamed while it has another name, and left alone once it has.
    #[test]
    fn the_post_window_s_page_is_named_code() {
        let state = |name: &str| {
            json!({"pages": [
                {"name": "Tracks", "layout": {"tabs": [7], "active": 7}},
                {"name": name, "layout": {"tabs": [POST_WIN], "active": POST_WIN}},
            ]})
        };
        assert_eq!(
            page_rename(&state("Main")),
            Some(json!({"verb": "page_rename", "name": "Main", "to": "Code"}))
        );
        assert_eq!(page_rename(&state("Code")), None);
        assert_eq!(page_rename(&json!({"pages": []})), None);
    }

    /// The groups of a dock's state are read from its bars, in tab order.
    #[test]
    fn the_groups_are_its_bars() {
        let state = json!({"bars": [{"panes": [1000, 1016]}, {"panes": [3]}]});
        assert_eq!(groups(&state), vec![vec![1000, 1016], vec![3]]);
        assert!(groups(&json!({})).is_empty());
    }

    /// A hidden entry goes with the separator it leaves alone.
    #[test]
    fn a_hidden_entry_takes_its_line() {
        let mut menu = json!([{"label": "File", "menu": [
            {"label": "New", "verb": "new_file"},
            "-",
            {"label": "Quit", "verb": "quit"},
        ]}, {"label": "View", "menu": [{"label": "Font", "menu": []}]}]);
        hide(&mut menu, &["quit", "Font"]);
        assert_eq!(
            menu[0]["menu"],
            json!([{"label": "New", "verb": "new_file"}])
        );
        assert_eq!(menu[1]["menu"], json!([]));
    }

    /// **A session that ended lets go of its applications' windows and frees
    /// the rest**, and of a window the bar opened that it took.
    #[test]
    fn a_session_s_applications_are_let_go_of_and_the_rest_freed() {
        let listed = json!({"ok": [
            {"window": 5, "app": "score", "title": "a", "held": true},
            {"window": 9, "app": "audio", "title": "b", "held": true},
            {"window": 11, "app": "audio", "title": "c", "held": false},
        ]});
        let (released, freed) = left_behind(&[5, 7], &[9, 11], &listed);
        assert_eq!(released, vec![5, 9]);
        assert_eq!(freed, vec![7]);
        let (released, freed) = left_behind(&[5, 7], &[], &json!({"error": {}}));
        assert!(released.is_empty());
        assert_eq!(freed, vec![5, 7], "with no list every window goes");
    }

    /// A platform with one thing to say: what it was asked to write.
    /// The paths written or deleted, the texts written, and the requests
    /// sent to the session.
    #[derive(Default)]
    struct Disk(
        std::rc::Rc<std::cell::RefCell<Vec<PathBuf>>>,
        std::rc::Rc<std::cell::RefCell<Vec<String>>>,
        std::rc::Rc<std::cell::RefCell<Vec<Value>>>,
    );

    impl Platform for Disk {
        fn language(&self) -> &'static platform::Language {
            &platform::PYTHON
        }
        fn offers(&self) -> Offers {
            Offers {
                envs: false,
                docs_folder: false,
                fonts: false,
                quit: true,
            }
        }
        fn start_session(&self) -> Result<(), String> {
            Ok(())
        }
        fn send(&self, request: &Value) -> Result<(), String> {
            self.2.borrow_mut().push(request.clone());
            Ok(())
        }
        fn ask(&self, _: &Value) -> Result<(), String> {
            Ok(())
        }
        fn interrupt(&self) -> Result<(), String> {
            Ok(())
        }
        fn restart(&self) -> Result<(), String> {
            Ok(())
        }
        fn stop(&self) {}
        fn startup_file(&self) -> PathBuf {
            PathBuf::from("/config/startup.py")
        }
        fn read_startup(&self) {}
        fn make_startup(&self, _: Option<String>) {}
        fn find_project(&self, _: PathBuf, _: bool) {}
        fn delete_env(&self, name: String) -> Result<(), String> {
            self.0.borrow_mut().push(PathBuf::from(name));
            Ok(())
        }
        fn run_in(&self, _: Option<&Path>) {}
        fn read(&self, _: PathBuf, _: Read) {}
        fn write(&self, path: PathBuf, text: String, _: i32) {
            self.0.borrow_mut().push(path);
            self.1.borrow_mut().push(text);
        }
        fn exists(&self, _: &Path) -> bool {
            false
        }
        fn is_dir(&self, _: &Path) -> bool {
            false
        }
        fn home(&self) -> PathBuf {
            PathBuf::from("/home")
        }
        fn read_docs(&self) {}
        fn find_fonts(&self) {}
        fn font(&self, _: &Path) -> Vec<u8> {
            Vec::new()
        }
        fn open_url(&self, _: &str) {}
        fn later(&self, _: u32, _: Msg) {}
    }

    /// **The startup code runs first**: what is evaluated before the
    /// session is ready, or once it is but before its startup code was
    /// read, waits for it; then the startup code goes, and what waited
    /// after it in order. A session that ends drops what still waited.
    #[test]
    fn the_startup_code_runs_before_what_waited() {
        let link = Link::new(Box::new(|_| true), Box::new(|| {}));
        let disk = Disk::default();
        let sent = disk.2.clone();
        let mut app = App::new(link, Box::new(disk), Settings::default());
        let codes = || -> Vec<String> {
            sent.borrow()
                .iter()
                .map(|r| r["code"].as_str().unwrap_or_default().to_string())
                .collect()
        };
        app.eval("a", "<a>", 1);
        app.on_py(json!({"type": "ready", "text": "3.12.0 (main)"}));
        app.eval("b", "<b>", 1);
        assert!(codes().is_empty(), "nothing goes before the startup code");
        app.on(Msg::Startup(Ok("s".into())));
        assert_eq!(codes(), ["s", "a", "b"]);
        assert_eq!(sent.borrow()[0]["file"], STARTUP_FILE);
        app.eval("c", "<c>", 1);
        assert_eq!(codes(), ["s", "a", "b", "c"], "after it, at once");
        // a second session: ended before its startup code was read
        app.on(Msg::PyExit {
            generation: 0,
            code: Some(0),
        });
        app.eval("d", "<d>", 1);
        app.on(Msg::PyExit {
            generation: 0,
            code: Some(1),
        });
        app.on(Msg::Startup(Ok("s".into())));
        assert_eq!(
            codes(),
            ["s", "a", "b", "c"],
            "d is dropped with its session"
        );
        // an empty startup code lets what waited go
        app.eval("e", "<e>", 1);
        app.on_py(json!({"type": "ready", "text": "3.12.0 (main)"}));
        app.on(Msg::Startup(Ok(String::new())));
        assert_eq!(codes(), ["s", "a", "b", "c", "e"]);
    }

    /// **A name the session's evaluation shadowed is a notice**, in the words of
    /// the session's language, and an empty list says nothing.
    #[test]
    fn the_names_an_evaluation_shadowed_are_a_notice() {
        use std::cell::RefCell;
        use std::rc::Rc;
        let notices = Rc::new(RefCell::new(Vec::<String>::new()));
        let heard = notices.clone();
        let link = Link::new(
            Box::new(move |msg| {
                if let ("/gui_set", Some(OscType::String(key)), Some(OscType::String(value))) =
                    (msg.addr.as_str(), msg.args.get(1), msg.args.get(2))
                    && key == "info"
                {
                    heard.borrow_mut().push(value.clone());
                }
                true
            }),
            Box::new(|| {}),
        );
        let mut app = App::new(link, Box::new(Disk::default()), Settings::default());
        app.on_py(json!({"type": "shadowed", "id": 1, "data": ["sum", "min"]}));
        app.on_py(json!({"type": "shadowed", "id": 2, "data": []}));
        let shadows = |n: &String| n.starts_with("Shadowed");
        let said: Vec<String> = notices
            .borrow()
            .iter()
            .filter(|n| shadows(n))
            .cloned()
            .collect();
        let own = app.lang.own_names;
        assert_eq!(said, [format!("Shadowed {own}: sum, min\n")]);
    }

    /// **What the files would lose is handed to the host to keep**: read back
    /// after a change, once until it changes again, and nothing of a file once
    /// it is saved; and what a run that ended without its end kept opens again
    /// as it was, not saved.
    #[test]
    fn unsaved_files_are_kept_and_opened_again() {
        use std::cell::RefCell;
        use std::rc::Rc;
        let sent = Rc::new(RefCell::new(
            Vec::<clausters_core::wire::osc::OscMessage>::new(),
        ));
        let heard = sent.clone();
        let app = || {
            let heard = heard.clone();
            let link = Link::new(
                Box::new(move |msg| {
                    heard.borrow_mut().push(msg);
                    true
                }),
                Box::new(|| {}),
            );
            App::new(link, Box::new(Disk::default()), Settings::default())
        };
        let kept = || -> Vec<Value> {
            (sent.borrow_mut().drain(..))
                .filter(|m| m.addr == "/gui_dock")
                .filter_map(|m| match &m.args[1] {
                    OscType::String(call) => serde_json::from_str::<Value>(call).ok(),
                    _ => None,
                })
                .filter(|call| call["verb"] == "own_kept")
                .map(|call| call["kept"].clone())
                .collect()
        };
        let mut one = app();
        let path = PathBuf::from("/a.py");
        one.open_window(Some(path), "a.py".into(), "x = 1\r\n".into());
        let (win, code) = (one.files[0].win, one.files[0].code());
        one.on_event(code, "dirty", &[OscType::Int(1)]);
        assert!(one.keep_comes);
        one.on(Msg::Keep);
        let asked = sent
            .borrow()
            .iter()
            .filter(|m| m.addr == "/gui_query")
            .count();
        assert_eq!(asked, 1);
        let text = ("text".to_string(), OscType::String("x = 2\n".into()));
        one.on_info(code, &[text]);
        let file = json!({"path": "/a.py", "name": "a.py", "text": "x = 2\n",
            "disk": "x = 1\r\n", "crlf": true});
        let handed = kept();
        assert_eq!(handed, [json!([file])]);
        assert!(!one.keep_comes, "nothing is read at rest");
        // opened again
        let mut two = app();
        two.left(&json!([handed[0]]));
        assert_eq!(kept(), handed, "and its own to keep from then on");
        let file = &two.files[0];
        assert!(file.dirty && file.crlf && file.disk.as_deref() == Some("x = 1\r\n"));
        // saved, it is let go of
        one.on_written(PathBuf::from("/a.py"), code, Ok(()));
        assert_eq!(kept(), [Value::Null]);
        assert!(!one.files.iter().any(|f| f.win == win && f.dirty));
    }

    /// **A quit saves the file it names**: shown as it is written, one with
    /// no place asked where, and the host told once it was written, or was
    /// not, with it in view.
    #[test]
    fn a_quit_shows_the_file_it_saves() {
        use std::cell::RefCell;
        use std::rc::Rc;
        let sent = Rc::new(RefCell::new(Vec::<Value>::new()));
        let wrote = Rc::new(RefCell::new(Vec::new()));
        let texts = Rc::new(RefCell::new(Vec::new()));
        let heard = sent.clone();
        let link = Link::new(
            Box::new(move |msg| {
                if msg.addr == "/gui_dock"
                    && let Some(OscType::String(call)) = msg.args.get(1)
                {
                    heard
                        .borrow_mut()
                        .push(serde_json::from_str(call).expect("a call"));
                }
                true
            }),
            Box::new(|| {}),
        );
        let mut app = App::new(
            link,
            Box::new(Disk(wrote.clone(), texts.clone(), Default::default())),
            Settings::default(),
        );
        let wins = [
            FILE_BASE,
            FILE_BASE + FILE_SPARE,
            FILE_BASE + 2 * FILE_SPARE,
        ];
        for (n, win) in wins.into_iter().enumerate() {
            app.files.push(File {
                win,
                path: (n != 2).then(|| PathBuf::from(format!("/{n}.py"))),
                name: format!("{n}"),
                dirty: n != 0,
                crlf: n == 1,
                disk: (n != 2).then(|| "as read".to_string()),
                seen: None,
                serial: 0,
                kept: None,
            });
        }
        app.active = Some(wins[0]);
        // what the dock was told since: the panes shown, and the answer
        let told = || {
            let calls: Vec<Value> = sent.borrow_mut().drain(..).collect();
            let shown: Vec<i64> = calls
                .iter()
                .filter(|c| c["verb"] == "select")
                .filter_map(|c| c["pane"].as_i64())
                .collect();
            let saved = calls
                .iter()
                .find(|c| c["verb"] == "saved")
                .and_then(|c| c["saved"].as_bool());
            (shown, saved)
        };
        let text = [("text".to_string(), OscType::String("x\ny".into()))];
        app.save_for_quit(wins[0]);
        assert_eq!(told(), (vec![], Some(true)), "nothing to save");
        app.save_for_quit(wins[1]);
        assert_eq!(told(), (vec![i64::from(wins[1])], None));
        // read again first, and as the window read it
        let unchanged = || Ok("as read".to_string());
        app.on_read("/1.py".into(), Read::Check(wins[1]), unchanged());
        app.on_info(wins[1] + CODE, &text);
        assert_eq!(*wrote.borrow(), [PathBuf::from("/1.py")]);
        assert_eq!(*texts.borrow(), ["x\r\ny"], "its lines end as they did");
        app.on_written("/1.py".into(), wins[1] + CODE, Ok(()));
        assert_eq!(told(), (vec![], Some(true)), "and no other");
        // the last has no place yet: asked over it, and not given
        app.save_for_quit(wins[2]);
        assert_eq!(told(), (vec![i64::from(wins[2])], None));
        assert_eq!(app.file_dialog, Some(Purpose::SaveAs { win: wins[2] }));
        app.file_dialog = None;
        app.chosen(Purpose::SaveAs { win: wins[2] }, None);
        assert_eq!(told(), (vec![], Some(false)));
        assert_eq!(app.active, Some(wins[2]), "it stays in view");
        // a file another tab has is not saved over, nor is one on the
        // strength of an answer with no text in it
        app.save_for_quit(wins[2]);
        app.file_dialog = None;
        app.chosen(Purpose::SaveAs { win: wins[2] }, Some("/1.py".into()));
        app.on_info(wins[2] + CODE, &text);
        assert_eq!(told(), (vec![i64::from(wins[2])], Some(false)));
        app.save(Some(wins[1]), false);
        app.on_read("/1.py".into(), Read::Check(wins[1]), Ok("x\r\ny".into()));
        app.on_info(wins[1] + CODE, &[]);
        app.on_info(wins[1] + CODE, &text);
        assert_eq!(wrote.borrow().len(), 1);
        // again, and given
        app.save_for_quit(wins[2]);
        app.file_dialog = None;
        app.chosen(Purpose::SaveAs { win: wins[2] }, Some("/2.py".into()));
        app.on_info(wins[2] + CODE, &text);
        app.on_written("/2.py".into(), wins[2] + CODE, Ok(()));
        assert_eq!(told(), (vec![i64::from(wins[2])], Some(true)));
        assert!(!app.unsaved());
    }

    /// **A save over a file another program changed asks first**: Cancel
    /// calls off the quit that waited for it, Save as asks for another name,
    /// and Save over it writes. A file as the editor wrote it asks nothing,
    /// and one that came back changed is said once.
    #[test]
    fn a_save_over_a_file_another_program_changed_asks_first() {
        let link = Link::new(Box::new(|_| true), Box::new(|| {}));
        let wrote = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let disk = Disk(wrote.clone(), Default::default(), Default::default());
        let mut app = App::new(link, Box::new(disk), Settings::default());
        let win = FILE_BASE;
        app.files.push(File {
            win,
            path: Some("/a.py".into()),
            name: "a.py".into(),
            dirty: true,
            crlf: false,
            disk: Some("as read".into()),
            seen: None,
            serial: 0,
            kept: None,
        });
        let text = [("text".to_string(), OscType::String("mine".into()))];
        let theirs = || Ok("theirs".to_string());
        app.save_for_quit(win);
        app.on_read("/a.py".into(), Read::Check(win), theirs());
        assert_eq!(app.asking, Some((win, Ask::Over(win))));
        app.answer(win, closing::Choice::Cancel);
        assert!(app.after_save.is_empty(), "the quit is called off");
        assert!(wrote.borrow().is_empty());
        // another name
        app.save(Some(win), false);
        app.on_read("/a.py".into(), Read::Check(win), theirs());
        app.answer(win, closing::Choice::Discard);
        assert_eq!(app.file_dialog, Some(Purpose::SaveAs { win }));
        app.file_dialog = None;
        // over it all the same
        app.save(Some(win), false);
        app.on_read("/a.py".into(), Read::Check(win), theirs());
        app.answer(win, closing::Choice::Save);
        app.on_info(win + CODE, &text);
        assert_eq!(*wrote.borrow(), [PathBuf::from("/a.py")]);
        app.on_written("/a.py".into(), win + CODE, Ok(()));
        // what it wrote is what the next save finds: it asks nothing
        app.save(Some(win), false);
        app.on_read("/a.py".into(), Read::Check(win), Ok("mine".into()));
        assert_eq!(app.asking, None);
        assert_eq!(app.saving.len(), 1, "written");
        // came back: a change is read again into a tab with no changes, and
        // asked about in one with changes; a file gone is said once
        app.on_written("/a.py".into(), win + CODE, Ok(()));
        app.files[0].dirty = false;
        let said = |app: &App| app.files[0].seen.clone();
        app.on_read("/a.py".into(), Read::Look, Ok("mine".into()));
        assert_eq!(said(&app), None, "unchanged");
        app.on_read("/a.py".into(), Read::Look, theirs());
        assert_eq!(app.files[0].disk.as_deref(), Some("theirs"), "read again");
        assert_eq!(app.asking, None);
        app.files[0].dirty = true;
        let again = || Ok("theirs, again".to_string());
        app.on_read("/a.py".into(), Read::Look, again());
        assert_eq!(app.asking, Some((win, Ask::Changed(win))));
        assert_eq!(
            app.files[0].disk.as_deref(),
            Some("theirs"),
            "not read over"
        );
        app.answer(win, closing::Choice::Save);
        app.on_read("/a.py".into(), Read::Again(win), again());
        assert_eq!(app.files[0].disk.as_deref(), Some("theirs, again"));
        assert!(!app.files[0].dirty);
        app.on_read("/a.py".into(), Read::Look, Err("gone".into()));
        assert_eq!(said(&app), Some(None));
        // gone, and another with it: one question over both, whose Save
        // writes them again
        assert_eq!(app.asking, Some((win, Ask::Gone(win))));
        app.open_window(Some("/b.py".into()), "b.py".into(), "b".into());
        app.on_read("/b.py".into(), Read::Look, Err("gone".into()));
        assert_eq!(app.asking, Some((win, Ask::Gone(win))));
        assert_eq!(app.gone.len(), 2);
        app.saving.clear();
        app.answer(win, closing::Choice::Save);
        assert_eq!(app.saving.len(), 2);
        assert!(app.gone.is_empty() && app.asking.is_none());
    }

    /// **A file in no language of the session is plain text**: its code
    /// element is given no language, nothing of it is run, and a Save As to
    /// another kind of file changes its language.
    /// **File opens before it saves**: the files' opening, then the
    /// projects' with the ones the host was in listed, then the saving.
    #[test]
    fn the_file_menu_opens_projects_before_it_saves() {
        let link = Link::new(Box::new(|_| true), Box::new(|| {}));
        let app = App::new(link, Box::new(Disk::default()), Settings::default());
        let menu = app.file_menu();
        let verbs: Vec<&str> = menu["menu"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|e| e["verb"].as_str())
            .collect();
        let at = |verb: &str| verbs.iter().position(|v| *v == verb).unwrap();
        assert!(at("open_file") < at("open_project"));
        assert!(at("open_project") < at(OPEN_RECENT_PROJECT));
        assert!(at("close_project") < at("save"), "{verbs:?}");
        let recent = menu["menu"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["verb"] == OPEN_RECENT_PROJECT)
            .unwrap();
        assert_eq!(recent["recent"], "projects", "{recent}");
    }

    #[test]
    fn a_file_in_no_language_of_the_session_is_plain_text() {
        let sent = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let into = sent.clone();
        let link = Link::new(
            Box::new(move |m: clausters_core::wire::osc::OscMessage| {
                into.borrow_mut().push(m);
                true
            }),
            Box::new(|| {}),
        );
        let mut app = App::new(link, Box::new(Disk::default()), Settings::default());
        let file = |win, path: Option<&str>| File {
            win,
            path: path.map(PathBuf::from),
            name: "f".into(),
            dirty: false,
            crlf: false,
            disk: None,
            seen: None,
            serial: 0,
            kept: None,
        };
        let language = |app: &App, f: &File| {
            app.file_tree(f, "")["children"][0]["children"][0]["language"].clone()
        };
        assert_eq!(
            language(&app, &file(FILE_BASE, Some("/a.py"))),
            json!("python")
        );
        assert_eq!(
            language(&app, &file(FILE_BASE, Some("/A.PYW"))),
            json!("python")
        );
        assert_eq!(language(&app, &file(FILE_BASE, None)), json!("python"));
        assert_eq!(
            language(&app, &file(FILE_BASE, Some("/notes.md"))),
            json!(PLAIN)
        );
        assert_eq!(
            language(&app, &file(FILE_BASE, Some("/Makefile"))),
            json!(PLAIN)
        );
        // nothing of plain text is run, and the post window says so
        let win = FILE_BASE;
        app.files.push(file(win, Some("/notes.md")));
        let asked = app.next_request;
        let ran = [OscType::String("print(1)".into()), OscType::Int(1)];
        app.on_file_event(win + CODE, "evaluate", &ran);
        app.on_file_event(win + CODE, "complete", &ran);
        assert_eq!(app.next_request, asked, "the session was asked nothing");
        // saved as Python, it is in the session's language
        sent.borrow_mut().clear();
        app.on_written("/notes.py".into(), win + CODE, Ok(()));
        let told = |m: &clausters_core::wire::osc::OscMessage, value: &str| {
            m.args
                .iter()
                .any(|a| a == &OscType::String("language".into()))
                && m.args.iter().any(|a| a == &OscType::String(value.into()))
        };
        assert!(sent.borrow().iter().any(|m| told(m, "python")));
        app.on_file_event(win + CODE, "evaluate", &ran);
        assert_eq!(app.next_request, asked + 1, "now it runs");
    }

    /// **The tree's delete asks first**, by its tool and by its menu alike:
    /// of the entry selected, of nothing with none, and only Delete asks for
    /// the change.
    #[test]
    fn the_tree_s_delete_asks_first_and_is_of_the_entry_selected() {
        use std::cell::RefCell;
        use std::rc::Rc;
        let changes = Rc::new(RefCell::new(Vec::<String>::new()));
        let heard = changes.clone();
        let link = Link::new(
            Box::new(move |msg| {
                if let ("/gui_set", Some(OscType::String(key)), Some(OscType::String(value))) =
                    (msg.addr.as_str(), msg.args.get(1), msg.args.get(2))
                    && matches!(key.as_str(), "change" | "tool")
                {
                    heard.borrow_mut().push(value.clone());
                }
                true
            }),
            Box::new(|| {}),
        );
        let mut app = App::new(link, Box::new(Disk::default()), Settings::default());
        let (tree, delete, cancel) = (IDS + 81, IDS + 241, IDS + 242);
        let s = |text: &str| OscType::String(text.into());
        app.project_verb("project:delete");
        assert!(app.deleting.is_none(), "nothing is selected");
        app.on_event(tree, "select", &[]);
        app.on_event(tree, "entry", &[s("/piece/parts")]);
        app.project_verb("project:delete");
        assert_eq!(app.deleting, Some(vec!["/piece/parts".to_string()]));
        app.on_event(cancel, "click", &[]);
        assert!(!app.dialog_up() && changes.borrow().is_empty());
        app.on_event(tree, "delete", &[s("/piece/parts")]);
        assert!(app.dialog_up() && changes.borrow().is_empty());
        app.on_event(delete, "click", &[]);
        let asked: Value = serde_json::from_str(&changes.borrow()[0]).unwrap();
        assert_eq!(asked, json!([{"op": "remove", "path": "/piece/parts"}]));
        app.on_event(tree, "entry", &[s("")]);
        app.project_verb("project:delete");
        assert!(app.deleting.is_none() && changes.borrow().len() == 1);
        // several selected are asked about once, the file named as one
        app.on_event(tree, "select", &[s("/piece/a.py")]);
        app.on_event(tree, "entry", &[s("/piece/a.py"), s("/piece/parts")]);
        app.project_verb("project:delete");
        assert!(app.dialog_up());
        app.on_event(delete, "click", &[]);
        let asked: Value = serde_json::from_str(&changes.borrow()[1]).unwrap();
        assert_eq!(
            asked,
            json!([
                {"op": "remove", "path": "/piece/a.py"},
                {"op": "remove", "path": "/piece/parts"},
            ])
        );
    }

    /// **Every tab can be closed**: the last one goes too, and a pane
    /// holds its place in the dock, which the next file takes.
    #[test]
    fn the_last_tab_closes_and_the_next_file_takes_its_place() {
        use std::cell::RefCell;
        use std::rc::Rc;
        let sent = Rc::new(RefCell::new(Vec::<String>::new()));
        let heard = sent.clone();
        let link = Link::new(
            Box::new(move |msg| {
                let arg = |i: usize| match msg.args.get(i) {
                    Some(OscType::Int(n)) => n.to_string(),
                    Some(OscType::String(s)) => s.clone(),
                    _ => String::new(),
                };
                let said = match msg.addr.as_str() {
                    "/gui_def" | "/gui_free" => format!("{} {}", msg.addr, arg(0)),
                    "/gui_dock" => format!("/gui_dock {}", arg(1)),
                    _ => return true,
                };
                heard.borrow_mut().push(said);
                true
            }),
            Box::new(|| {}),
        );
        let mut app = App::new(link, Box::new(Disk::default()), Settings::default());
        app.new_file();
        let first = app.files[0].win;
        sent.borrow_mut().clear();
        app.close_tab(Some(first));
        assert!(app.files.is_empty() && app.active.is_none());
        let join = |pane: i32, of: i32| {
            format!(
                "/gui_dock {}",
                json!({"verb": "join", "pane": pane, "of": of})
            )
        };
        assert_eq!(
            *sent.borrow(),
            [
                format!("/gui_def {EMPTY_WIN}"),
                join(EMPTY_WIN, first),
                format!("/gui_free {first}"),
            ]
        );
        sent.borrow_mut().clear();
        app.new_file();
        let next = app.files[0].win;
        let said = sent.borrow();
        let at = |line: &str| said.iter().position(|l| l == line);
        let (joined, freed) = (
            at(&join(next, EMPTY_WIN)).expect("joined where the tabs were"),
            at(&format!("/gui_free {EMPTY_WIN}")).expect("the place given up"),
        );
        assert!(joined < freed);
        assert!(!app.empty);
    }

    /// Every message the editor sends, as `addr arg arg...`.
    fn heard() -> (Link, std::rc::Rc<std::cell::RefCell<Vec<String>>>) {
        let sent = std::rc::Rc::new(std::cell::RefCell::new(Vec::<String>::new()));
        let heard = sent.clone();
        let link = Link::new(
            Box::new(move |msg| {
                let args: Vec<String> = msg
                    .args
                    .iter()
                    .map(|a| match a {
                        OscType::Int(n) => n.to_string(),
                        OscType::String(s) => s.clone(),
                        other => format!("{other:?}"),
                    })
                    .collect();
                heard
                    .borrow_mut()
                    .push(format!("{} {}", msg.addr, args.join(" ")));
                true
            }),
            Box::new(|| {}),
        );
        (link, sent)
    }

    /// **In a project the editor is found as the project left it**: what it
    /// reopens is the project's entry, which the host answers, never the
    /// settings' of no project; and what it is left as is written there.
    #[test]
    fn a_project_keeps_what_the_editor_was_left_as() {
        let (link, sent) = heard();
        let settings = Settings {
            reopen_files: true,
            workspace: Workspace {
                open_files: vec!["/elsewhere.py".into()],
                ..Workspace::default()
            },
            ..Settings::default()
        };
        let mut app = App::new(link, Box::new(Disk::default()), settings);
        app.project = Some(PathBuf::from("/piece"));
        app.start(Vec::new());
        let asked = format!("/gui_keep {} {WORKSPACE_KEY}", project::KEPT);
        assert!(sent.borrow().contains(&asked), "{:?}", sent.borrow());
        assert_eq!(app.opening, None, "nothing read before the entry is");
        sent.borrow_mut().clear();
        let entry = json!({"open_files": ["/piece/a.py"], "active_file": "/piece/a.py"});
        app.on(Msg::Host(Said::App {
            seq: project::KEPT,
            reply: json!({"ok": {"entry": entry}}),
        }));
        assert_eq!(app.workspace.open_files, vec!["/piece/a.py".to_string()]);
        assert_eq!(app.opening, Some(1), "the project's file is read");
        // what it is left as goes to the project, and the settings keep theirs
        app.remember_files();
        let written = format!("/gui_keep {} {WORKSPACE_KEY} ", project::KEPT_WRITTEN);
        assert!(
            sent.borrow().iter().any(|l| l.starts_with(&written)),
            "{:?}",
            sent.borrow()
        );
        assert_eq!(
            app.settings.workspace.open_files,
            vec!["/elsewhere.py".to_string()]
        );
    }

    /// **The files go with the project**: going to another, what the editor
    /// is left as is kept in the project left before the host is asked, and
    /// once it went there the files close and the entry of the one gone to
    /// is read and opened, whatever the preference for the start says.
    #[test]
    fn another_project_closes_the_files_and_opens_its_own() {
        let (link, sent) = heard();
        let mut app = App::new(link, Box::new(Disk::default()), Settings::default());
        app.project = Some(PathBuf::from("/piece"));
        app.new_file();
        assert_eq!(app.files.len(), 1);
        sent.borrow_mut().clear();
        app.open_recent_project(Path::new("/other"));
        assert!(
            !sent.borrow().iter().any(|l| l.starts_with("/gui_project")),
            "the arrangement is read first: {:?}",
            sent.borrow()
        );
        let seq = *app.dock_calls.keys().next().expect("the dock asked");
        app.on(Msg::Host(Said::Dock {
            seq,
            reply: json!({"ok": {"layout": {"tabs": [], "active": null}}}),
        }));
        let said = sent.borrow().clone();
        let at = |prefix: &str| said.iter().position(|l| l.starts_with(prefix));
        let kept = at(&format!(
            "/gui_keep {} {WORKSPACE_KEY} ",
            project::KEPT_WRITTEN
        ))
        .expect("kept in the project left");
        let asked = at(&format!("/gui_project {} /other", project::TURNED)).expect("asked");
        assert!(kept < asked, "{said:?}");
        assert_eq!(app.files.len(), 1, "nothing closes before the host went");

        sent.borrow_mut().clear();
        app.on(Msg::Host(Said::App {
            seq: project::TURNED,
            reply: json!({"ok": {"root": "/other"}}),
        }));
        assert!(app.files.is_empty(), "the files of the project left close");
        assert_eq!(app.project.as_deref(), Some(Path::new("/other")));
        let read = format!("/gui_keep {} {WORKSPACE_KEY}", project::KEPT);
        assert!(sent.borrow().contains(&read), "{:?}", sent.borrow());
        assert!(
            !sent
                .borrow()
                .iter()
                .any(|l| l.starts_with(&format!("/gui_keep {} ", project::KEPT_WRITTEN))),
            "the closing is kept nowhere: {:?}",
            sent.borrow()
        );
        let entry = json!({"open_files": ["/other/b.py"], "active_file": "/other/b.py"});
        app.on(Msg::Host(Said::App {
            seq: project::KEPT,
            reply: json!({"ok": {"entry": entry}}),
        }));
        assert_eq!(app.opening, Some(1), "the project's file is read");
    }

    /// **A file let go over the tabs opens in a tab at the gap**, and the
    /// file's text writes a path dropped on it from the project's folder.
    /// **A new file's tab says `untitled`, however many there are**, and
    /// each runs its code under a name of its own: the session keeps a
    /// file's lines by that name and a traceback reads them back, so two
    /// tabs sharing one would show each other's lines.
    #[test]
    fn new_files_are_untitled_and_run_apart() {
        let (link, _) = heard();
        let mut app = App::new(link, Box::new(Disk::default()), Settings::default());
        app.new_file();
        app.new_file();
        let names: Vec<&str> = app.files.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names, ["untitled", "untitled"]);
        let runs: Vec<String> = app.files.iter().map(File::run_as).collect();
        assert_eq!(runs, ["<untitled 1>", "<untitled 2>"]);
    }

    #[test]
    fn a_file_dropped_over_the_tabs_opens_at_the_gap() {
        let (link, sent) = heard();
        let mut app = App::new(link, Box::new(Disk::default()), Settings::default());
        app.project = Some(PathBuf::from("/piece"));
        app.new_file();
        app.new_file();
        let first = app.files[0].win;
        let said = sent.borrow().join("\n");
        assert!(said.contains(r#""base":"/piece""#), "{said}");
        assert!(said.contains(r#""takes":{"except":["#), "{said}");
        sent.borrow_mut().clear();
        let s = |text: &str| OscType::String(text.into());
        let items = json!(["/piece/a.txt"]).to_string();
        app.on_event(
            first,
            "dropped",
            &[s("files"), s(&items), s(r#"{"tab":1}"#)],
        );
        app.on_read(
            PathBuf::from("/piece/a.txt"),
            Read::Drop {
                of: first,
                at: Some(1),
            },
            Ok("text".into()),
        );
        let join = json!({"verb": "join", "pane": app.files[2].win, "of": first, "at": 1});
        assert!(
            sent.borrow().iter().any(|l| l.ends_with(&join.to_string())),
            "{:?}",
            sent.borrow()
        );
    }

    /// **The tree's *Import into* names the multitracks open** as the host
    /// lists them, and imports into the one chosen, or into a new one.
    #[test]
    fn the_tree_imports_into_a_multitrack_named_or_a_new_one() {
        let (link, sent) = heard();
        let mut app = App::new(link, Box::new(Disk::default()), Settings::default());
        app.project = Some(PathBuf::from("/piece"));
        app.open_project_panel();
        assert!(
            sent.borrow()
                .iter()
                .any(|l| l == &format!("/gui_app_list {}", project::LISTED))
        );
        sent.borrow_mut().clear();
        app.on_host(Said::App {
            seq: project::LISTED,
            reply: json!({"ok": [
                {"window": 7, "app": "multitrack", "title": "Song", "path": null},
                {"window": 8, "app": "audio", "title": "kick.wav", "path": "/piece/kick.wav"},
            ]}),
        });
        let set = sent.borrow().join("\n");
        assert!(set.contains(r#""label":"Import into""#), "{set}");
        assert!(
            set.contains(r#"{"label":"Song","name":"import:7"}"#),
            "{set}"
        );
        assert!(!set.contains("import:8"), "only multitracks: {set}");
        sent.borrow_mut().clear();
        let s = |text: &str| OscType::String(text.into());
        let tree = IDS + 81;
        app.on_event(tree, "action", &[s("import:7"), s("/piece/kick.wav")]);
        app.on_event(tree, "action", &[s("import:7"), s("/piece/song.mid")]);
        app.on_event(tree, "action", &[s("import:new"), s("/piece/pad.wav")]);
        app.on_host(Said::App {
            seq: project::OPENED_TO_IMPORT,
            reply: json!({"ok": {"window": 9}}),
        });
        let said = sent.borrow();
        let call = |window: i32, kind: &str, path: &str| {
            let call = json!({"do": {"verb": "import", "kind": kind, "paths": [path]}});
            format!("/gui_app_call 0 {window} {call}")
        };
        assert!(
            said.contains(&call(7, "audio", "/piece/kick.wav")),
            "{said:?}"
        );
        assert!(
            said.contains(&call(7, "midi", "/piece/song.mid")),
            "{said:?}"
        );
        assert!(
            said.iter().any(|l| l.starts_with(&format!(
                "/gui_app_open {} multitrack",
                project::OPENED_TO_IMPORT
            ))),
            "{said:?}"
        );
        assert!(
            said.contains(&call(9, "audio", "/piece/pad.wav")),
            "{said:?}"
        );
    }

    /// **An environment is deleted once its question is answered**, the one
    /// it names and no other.
    #[test]
    fn an_environment_is_asked_about_before_it_is_deleted() {
        let link = Link::new(Box::new(|_| true), Box::new(|| {}));
        let gone = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let mut app = App::new(
            link,
            Box::new(Disk(gone.clone(), Default::default(), Default::default())),
            Settings::default(),
        );
        app.envs_ask("work".into());
        for (id, tag) in [(ENVS_KEEP, "click"), (ENVS_ASK, "cancel")] {
            app.envs_ask("work".into());
            app.on_event(id, tag, &[]);
            app.on_event(ENVS_DELETE, "click", &[]);
        }
        assert!(gone.borrow().is_empty());
        app.envs_ask("work".into());
        app.on_event(ENVS_DELETE, "click", &[]);
        assert_eq!(*gone.borrow(), [PathBuf::from("work")]);
    }

    /// A file window's close form stays inside the ids the window owns.
    #[test]
    fn a_file_form_is_inside_its_window() {
        let ids = form(FILE_BASE);
        for id in [ids.dialog, ids.save, ids.discard, ids.cancel] {
            assert!((FILE_BASE + 3..FILE_BASE + FILE_SPARE).contains(&id));
        }
    }
}
