//! **What the editor asks of the program it runs in**: the session, the
//! files, the dialogs, the desktop's look, the documentation, the fonts and
//! the environments -- everything the application (`app`) does not decide
//! itself. The desktop's program answers with a process, the disk and the
//! portal (`native`); a page answers with a worker, its own storage and the
//! browser (`page`). The application is the same in both.
//!
//! Every answer that takes time arrives later as a [`Msg`], on the
//! application's turn, whichever platform gave it; one that does not is a
//! return value.

use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::Value;

use crate::app::Msg;

/// **The language the session runs**, and how the editor names it.
pub struct Language {
    /// What the footer and the messages call it.
    pub name: &'static str,
    /// The code element's `language`.
    pub code: &'static str,
    /// A new file's extension, without the dot.
    pub extension: &'static str,
    /// **The kinds of file its sources are**, as the file dialogs offer
    /// them: the first the one a save writes, and every file last -- a
    /// source is text, and the editor writes any name it is given.
    pub types: &'static [clausters_apps::forms::FileType],
    /// What the session is when no environment is chosen.
    pub system: &'static str,
    /// **What the names the session starts with are called**, in the notice
    /// that an evaluation hid some of them (a built-in, a global of the
    /// platform) by binding them to something else.
    pub own_names: &'static str,
}

/// The desktop's session: a Python process.
pub const PYTHON: Language = Language {
    name: "Python",
    code: "python",
    extension: "py",
    types: &[
        clausters_apps::forms::FileType::new("Python", &["py", "pyw"]),
        clausters_apps::forms::ALL_FILES,
    ],
    system: "System Python",
    own_names: "Python's built-ins",
};

/// A page's session: JavaScript in a worker.
pub const JAVASCRIPT: Language = Language {
    name: "JavaScript",
    code: "javascript",
    extension: "mjs",
    types: &[
        clausters_apps::forms::FileType::new("JavaScript", &["mjs", "js"]),
        clausters_apps::forms::ALL_FILES,
    ],
    system: "The page's worker",
    own_names: "the platform's globals",
};

/// **What a platform has beside what every one has**: what the menus and
/// the preferences offer only where it exists.
#[derive(Clone, Copy, Debug)]
pub struct Offers {
    /// Virtual environments to create, choose and delete.
    pub envs: bool,
    /// A documentation folder of the user's to choose.
    pub docs_folder: bool,
    /// The system's monospaced families, for the code's font.
    pub fonts: bool,
    /// A quit of the program's own (a page's tab is closed by the browser).
    pub quit: bool,
}

/// What a file dialog was opened for, handed back with what was chosen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Purpose {
    /// A file to open in a tab.
    Open,
    /// Where to save the tab of window `win`.
    SaveAs { win: i32 },
    /// The documentation folder.
    DocsFolder,
    /// A project's folder: one there is, or with `make` one to be it.
    Project { make: bool },
}

/// One environment, as the environments' dialog lists it.
#[derive(Clone, Debug, Serialize)]
pub struct EnvInfo {
    pub name: String,
    pub version: String,
    pub active: bool,
    /// The `pip install` arguments it was created with (empty if nothing
    /// was installed).
    pub source: String,
}

/// The face the host carries for code, which needs no file.
pub const BUNDLED: &str = "JetBrains Mono";

/// One monospaced family: its regular weight's file and its bold's.
#[derive(Clone, Debug)]
pub struct MonoFamily {
    pub name: String,
    pub regular: PathBuf,
    pub bold: Option<PathBuf>,
}

/// A file read for a tab: why it was read, handed back with what was read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Read {
    /// Opened by a hand: it goes first among the files used recently.
    Open,
    /// Opened again at start, as the last run left it.
    Reopen,
    /// Read again before the save of the window `win` writes over it, to
    /// know whether another program changed it.
    Check(i32),
    /// Read again as the editor came back, to know whether another program
    /// changed it.
    Look,
    /// Read again into window `win`, as the hand answered Read again of a
    /// file another program changed.
    Again(i32),
    /// **Let go over the tabs of the panel showing window `of`**: opened in a
    /// tab there, before the tab at `at` (at the end with none).
    Drop { of: i32, at: Option<usize> },
}

/// **The editor's platform.** See the module.
pub trait Platform {
    /// The language the session runs.
    fn language(&self) -> &'static Language;
    /// What this platform has that not every one does.
    fn offers(&self) -> Offers;

    // -- the session: its messages arrive as `Msg::Py`, its start and its
    // end as `Msg::PyStart` and `Msg::PyExit`

    /// Starts the session if it is not running.
    fn start_session(&self) -> Result<(), String>;
    /// One request to run (`eval`), the session started first if it is not
    /// running.
    fn send(&self, request: &Value) -> Result<(), String>;
    /// One question about code (`complete`, `signatures`, `inspect`,
    /// `help`), answered as a session's message with the request's id.
    fn ask(&self, request: &Value) -> Result<(), String>;
    /// **Whether a question about code is answered with no session
    /// running**: a page's are answered by a worker of their own, a
    /// desktop's by the session's process.
    fn answers_without_session(&self) -> bool {
        false
    }
    /// Asks the running code to stop.
    fn interrupt(&self) -> Result<(), String>;
    /// Ends the session and starts another.
    fn restart(&self) -> Result<(), String>;
    /// Ends the session.
    fn stop(&self);

    // -- files

    /// Reads the file at `path` for a tab: `Msg::Read`.
    fn read(&self, path: PathBuf, why: Read);
    /// Writes `text` to the file at `path`, the save of the code `code`:
    /// `Msg::Written`.
    fn write(&self, path: PathBuf, text: String, code: i32);
    /// Whether there is anything at `path` now.
    fn exists(&self, path: &Path) -> bool;
    /// Whether `path` is a folder now.
    fn is_dir(&self, path: &Path) -> bool;
    /// A path made absolute against where the program runs.
    fn absolute(&self, path: &Path) -> PathBuf {
        path.to_path_buf()
    }
    /// The user's folder, where a new file is saved first, empty where
    /// there is none.
    fn home(&self) -> PathBuf;

    // -- the startup code

    /// **The user's startup code**, a file of their own the session runs as
    /// it starts (`startup.py` in the editor's configuration folder, or
    /// `startup.mjs` in the page's storage).
    fn startup_file(&self) -> PathBuf;
    /// **The startup code to run**: the user's file, or the editor's own
    /// where they have none: `Msg::Startup`.
    fn read_startup(&self);
    /// **The user's startup file made**, where there is none yet: from
    /// `text`, or the editor's own with none: `Msg::StartupMade`.
    fn make_startup(&self, text: Option<String>);

    // -- the project

    /// Whether `folder` is a project, made one first with `make`:
    /// `Msg::Project`.
    fn find_project(&self, folder: PathBuf, make: bool);
    /// **The session runs in the project at `root`** from its next start: its
    /// folder is the working directory, modules are imported from it, and what
    /// the session launches is in it. With none it runs where the program
    /// does.
    fn run_in(&self, root: Option<&Path>);

    // -- the look and the documentation

    /// Follows the desktop's light or dark preference: what it is now and
    /// every change, as `Msg::SystemDark`.
    fn follow_color_scheme(&self);
    /// Reads every book and every document: `Msg::Docs`.
    fn read_docs(&self);
    /// Finds the system's monospaced families: `Msg::Fonts`.
    fn find_fonts(&self);
    /// The bytes of a face's file, empty when it cannot be read.
    fn font(&self, path: &Path) -> Vec<u8>;
    /// Opens a web address where the platform opens one.
    fn open_url(&self, url: &str);
    /// `msg` on the application's turn after `ms` milliseconds.
    fn later(&self, ms: u32, msg: Msg);

    // -- the environments, where it [`Offers::envs`]

    /// The interpreter used when no environment is chosen.
    fn default_interpreter(&self) -> String {
        String::new()
    }
    /// The environments, in their folder's order.
    fn envs(&self) -> Vec<EnvInfo> {
        Vec::new()
    }
    /// The session uses environment `name`, or the system's with `None`.
    fn use_env(&self, _name: Option<String>) -> Result<(), String> {
        Err(NO_ENVS.into())
    }
    /// Installs the environment's source in it again: `Msg::EnvsDone`.
    fn install_in_env(&self, _name: String) -> Result<(), String> {
        Err(NO_ENVS.into())
    }
    /// Deletes the environment, its folder to the desktop's trash.
    fn delete_env(&self, _name: String) -> Result<(), String> {
        Err(NO_ENVS.into())
    }
    /// Creates the environment and installs `source` in it: `Msg::EnvsDone`.
    fn create_env(&self, _name: String, _source: String) -> Result<(), String> {
        Err(NO_ENVS.into())
    }
}

const NO_ENVS: &str = "This editor keeps no environments.";
