//! **The file dialog**: one element, `file_dialog`, that an application or a
//! client declares and reads one report from, presented by the host.
//!
//! What a caller says is a **request** ([`Request`]): open a file (or
//! several), save one, or choose a folder; the kinds of file it reads or
//! writes; where to start. One that chooses nothing shows the storage to be
//! managed, and only closes. It says only what a system's own dialog can say
//! too, so a request is presented by whatever the host presents it with,
//! behind one seam ([`Presenter`]). The host has one presenter today, the
//! dialog it draws ([`Drawn`]), in a window and in a page alike: a modal of
//! the widgets it already has (the `files` chooser, a field, a choice, the
//! buttons), numbered from its own ids and answered by the host, so the
//! caller hears only `"chosen" <kind> <path>...` or `"cancel"`. A system
//! presenter would be a second implementation of the seam, standing in the
//! tree as nothing and answering the same two reports.
//!
//! The element is opened and closed by its `open` prop. What its widgets
//! say (a file selected, a folder entered, a name typed, a kind chosen, a
//! tool pressed) is the presenter's, and so is what it keeps between two
//! openings: the folder the hand last went into.
//!
//! **Where the hand is stays in sight**: over the chooser the drawn dialog
//! shows the folder as a `path_bar`, a button per folder, with back, forward
//! and up beside it; `Ctrl+L`, its "Type a path" button or a press past the
//! last folder gives the path to a field instead, where Enter goes and
//! Escape gives the buttons back. A save over a file the folder holds asks
//! before it replaces it, and a save opens with the name's stem selected,
//! so what is typed replaces it.
//!
//! **Beside the chooser are the places** ([`places`]): the project the host
//! is in, the root, the user's folder natively, and the folders used recently,
//! the host's list (`host::recent`), which what a dialog chooses adds to. The
//! chooser's columns are the name, the size and the date, and a press on a
//! header orders by one; the hidden files show on asking (its
//! eye, or `Ctrl+H`); a name typed over the list selects the first that
//! starts with it. What the hand chose of these -- the order, the hidden
//! files shown -- is kept from one opening to the next, as the folder is.
//!
//! **What its button acts on is what is seen selected**, as in the platforms'
//! dialogs: where a folder is chosen, the one selected, which its field
//! names, and the one shown only with nothing selected or typed, which the
//! empty field names too; an open goes into a folder selected, and a folder
//! typed where a file is named is gone into as well. **A tool has
//! no such fallback**: a rename is of the entry selected and a delete of the
//! entries selected, or of nothing.
//!
//! **A dialog that opens sound files lets one be heard first** ([`sound`]):
//! a row under the chooser says what the file selected is and plays it.
//!
//! **The storage on its own selects as a file explorer does**: several
//! entries, by Ctrl, Shift and Ctrl+A, which its tools act on together, and
//! a delete of them asked once.

mod hosting;
mod places;
mod sound;
mod storage;

/// What was used recently, which the dialogs list and add to.
pub(crate) use crate::host::recent::Shared as Recent;
pub(crate) use hosting::Presented;

use clausters_apps::takes::{Heard, Listen};
use clausters_core::wire::osc::OscType;
use serde_json::{Map, Value, json};

use crate::host::elements::path_bar::{EDIT, GO};
use crate::host::files::{self, Listing, Order};
use storage::Tool;

/// The element's type.
pub const KIND: &str = "file_dialog";

/// **What a request chooses.**
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// A file to read, or several.
    Open,
    /// The file to write.
    Save,
    /// A folder.
    Folder,
    /// Nothing: the storage shown to be managed, and closed.
    Manage,
}

impl Mode {
    /// Whether it chooses something, so it has a name field and an
    /// accepting button.
    fn chooses(self) -> bool {
        self != Mode::Manage
    }

    /// Whether what it chooses is a file, so it has a file type.
    fn files(self) -> bool {
        matches!(self, Mode::Open | Mode::Save)
    }
}

/// **A kind of file**: what it is called and the extensions its files have,
/// without the dot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Kind {
    pub name: String,
    pub extensions: Vec<String>,
}

/// **What a caller asks for**: the element's props, read.
#[derive(Clone, Debug, PartialEq)]
pub struct Request {
    pub mode: Mode,
    /// The kinds it reads, or the kinds a save writes, the first chosen.
    pub kinds: Vec<Kind>,
    /// Whether every file is offered too: an open's default, and a save's
    /// that writes whatever name it is given (text).
    pub all_files: bool,
    /// Whether an open chooses several files.
    pub multiple: bool,
    /// Where it starts: a folder, or for a save the file it writes.
    pub path: String,
    pub title: String,
    /// What its accepting button says.
    pub accept: String,
}

/// A list prop as its items: the list itself, or the JSON text `/gui_set`
/// carries a list as.
fn list(v: Option<&Value>) -> Vec<Value> {
    match v {
        Some(Value::Array(items)) => items.clone(),
        Some(Value::String(text)) => match serde_json::from_str::<Value>(text) {
            Ok(Value::Array(items)) => items,
            _ => Vec::new(),
        },
        _ => Vec::new(),
    }
}

/// A flag prop, read as every flag on the wire is, and off when unsaid.
fn flag(v: &Value) -> bool {
    clausters_editing::intake::truthy(v).unwrap_or(false)
}

impl Kind {
    /// One `kinds` item: `[name, [extension...]]` or `{"name", "extensions"}`.
    fn read(v: &Value) -> Option<Kind> {
        let (name, extensions) = match v {
            Value::Array(pair) => (pair.first()?, pair.get(1)),
            Value::Object(map) => (map.get("name")?, map.get("extensions")),
            _ => return None,
        };
        Some(Kind {
            name: name.as_str()?.to_string(),
            extensions: list(extensions)
                .iter()
                .filter_map(Value::as_str)
                .map(|e| e.trim_start_matches('.').to_lowercase())
                .collect(),
        })
    }
}

impl Request {
    /// **A request, from the element's props.**
    #[must_use]
    pub fn read(props: &Map<String, Value>) -> Request {
        let text = |key: &str| props.get(key).and_then(Value::as_str).map(str::to_string);
        let mode = match text("mode").as_deref() {
            Some("save") => Mode::Save,
            Some("folder") => Mode::Folder,
            Some("manage") => Mode::Manage,
            _ => Mode::Open,
        };
        let (title, accept) = match mode {
            Mode::Open => ("Open", "Open"),
            Mode::Save => ("Save as", "Save"),
            Mode::Folder => ("Choose a folder", "Choose"),
            Mode::Manage => ("Files", "Close"),
        };
        Request {
            mode,
            kinds: list(props.get("kinds"))
                .iter()
                .filter_map(Kind::read)
                .collect(),
            all_files: props.get("all_files").map_or(mode == Mode::Open, flag),
            multiple: mode == Mode::Open && props.get("multiple").is_some_and(flag),
            path: text("path").unwrap_or_default(),
            title: text("title").unwrap_or_else(|| title.into()),
            accept: text("accept").unwrap_or_else(|| accept.into()),
        }
    }

    /// **The kinds its file-type field offers**, the first chosen when it
    /// opens. A save offers the kinds it writes, every file after them where
    /// it writes any name. An open offers every kind it reads at once first,
    /// where it reads several, then each of them, then every file. A folder
    /// offers none, as the storage on its own does, which lists every file.
    #[must_use]
    pub fn offers(&self) -> Vec<Offer> {
        let one = |k: &Kind| Offer::of(&k.name, k.extensions.clone());
        let kinds: Vec<&Kind> = self
            .kinds
            .iter()
            .filter(|k| !k.extensions.is_empty())
            .collect();
        let mut out = Vec::new();
        match self.mode {
            Mode::Folder | Mode::Manage => return out,
            Mode::Save => out.extend(kinds.iter().copied().map(one)),
            Mode::Open => {
                if kinds.len() > 1 {
                    let every = kinds.iter().flat_map(|k| k.extensions.clone()).collect();
                    out.push(Offer::of("All supported", every));
                }
                out.extend(kinds.iter().copied().map(one));
            }
        }
        if self.all_files || out.is_empty() {
            out.push(Offer::of(ALL_FILES, Vec::new()));
        }
        out
    }
}

/// What every file is called.
pub const ALL_FILES: &str = "All files";

/// **One kind in the file-type field**: its name, its words, and the
/// extensions of the files it lists -- none for every file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Offer {
    pub name: String,
    pub label: String,
    pub extensions: Vec<String>,
}

impl Offer {
    fn of(name: &str, extensions: Vec<String>) -> Offer {
        let globs = if extensions.is_empty() {
            "*.*".to_string()
        } else {
            extensions
                .iter()
                .map(|e| format!("*.{e}"))
                .collect::<Vec<_>>()
                .join(", ")
        };
        Offer {
            name: name.into(),
            label: format!("{name} ({globs})"),
            extensions,
        }
    }

    /// **Whether `path` is a file of this kind**, by its extension in any
    /// case: every file, for the kind that names none.
    #[must_use]
    pub fn holds(&self, path: &str) -> bool {
        self.extensions.is_empty()
            || std::path::Path::new(path)
                .extension()
                .map(|e| e.to_string_lossy().to_lowercase())
                .is_some_and(|e| self.extensions.contains(&e))
    }

    /// **`path` named as a file of this kind**: as it is when it is one,
    /// else with the kind's first extension added.
    #[must_use]
    pub fn named(&self, path: &str) -> String {
        match self.extensions.first() {
            Some(ext) if !self.holds(path) => format!("{path}.{ext}"),
            _ => path.to_string(),
        }
    }
}

/// **What a presenter answers**: props for its own widgets, and the one
/// report the caller hears, if any.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Answer {
    /// Each widget's props to set, in order.
    pub set: Vec<(i32, Vec<(String, Value)>)>,
    /// What the caller hears: `"chosen" <kind> <path>...` or `"cancel"`.
    pub report: Option<Vec<OscType>>,
    /// What is asked of the engine about the sound file selected, in order.
    pub listen: Vec<Listen>,
}

impl Answer {
    fn set(id: i32, props: Value) -> Answer {
        let mut a = Answer::default();
        a.push(id, props);
        a
    }

    fn push(&mut self, id: i32, props: Value) {
        let props = props
            .as_object()
            .into_iter()
            .flatten()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        self.set.push((id, props));
    }
}

/// **How a request is presented**: the seam a system dialog would be a
/// second side of.
pub trait Presenter: std::fmt::Debug {
    /// **What stands in the tree** for the request now: the drawn dialog's
    /// widgets, up or not; nothing, for a dialog the platform draws.
    fn stand_in(&self) -> Value;
    /// The request, defined again: the caller may have changed what it asks.
    fn update(&mut self, request: Request);
    /// **Opened**, as its `open` prop said.
    fn open(&mut self) -> Answer;
    /// **Closed** by its caller, which hears nothing.
    fn close(&mut self) -> Answer;
    /// Whether it is up.
    fn is_up(&self) -> bool;
    /// Whether widget `id` is one of its own.
    fn owns(&self, id: i32) -> bool;
    /// **What one of its widgets said**: its tag (empty for a value), and
    /// what followed.
    fn event(&mut self, id: i32, tag: &str, args: &[OscType]) -> Answer;
    /// **A folder one of its widgets shows was listed**: where it resolved
    /// and what it holds, or why it could not be. Nothing, for a dialog
    /// whose platform lists its own folders.
    fn listed(&mut self, _id: i32, _listing: Result<&Listing, &str>) -> Answer {
        Answer::default()
    }
    /// **What the engine said of the sound file it was asked about**
    /// ([`Answer::listen`]). Nothing, for a dialog that asked nothing.
    fn heard(&mut self, _heard: &Heard) -> Answer {
        Answer::default()
    }
}

/// How many ids a drawn dialog takes from the host's.
pub const IDS: usize = 64;

/// Offsets of the drawn dialog's widgets in its block of ids. The card is
/// the element itself and answers to its id; its slot here is kept unused,
/// and names it in [`Presenter::event`].
const DIALOG: i32 = 0;
const FILES: i32 = 1;
const NAME: i32 = 2;
const TYPE: i32 = 3;
const SAYS: i32 = 4;
const CANCEL: i32 = 5;
const ACCEPT: i32 = 6;
/// One slot per tool the chooser has, by its place in [`Tool::ALL`].
const TOOLS: i32 = 7;
const BACK: i32 = TOOLS + Tool::ALL.len() as i32;
const FORWARD: i32 = BACK + 1;
const UP: i32 = BACK + 2;
/// The path bar, the field the path is typed in instead, and the stack that
/// shows one of the two.
const BAR: i32 = BACK + 3;
const PATH: i32 = BACK + 4;
const PLACE: i32 = BACK + 5;
/// The places beside the chooser, and the switch of the hidden files.
const PLACES: i32 = BACK + 6;
const HIDDEN: i32 = BACK + 7;
/// The chord that shows or hides the hidden files.
const HIDDEN_CHORD: &str = "Ctrl+H";
/// How wide the places are.
const PLACES_W: &str = "sidebar_w";
/// The chord that gives the path to the field, as a double click on the
/// bar does.
const TYPE_PATH_CHORD: &str = "Ctrl+L";
/// The dialog a question is asked in, over this one, and its buttons.
const QUESTION: i32 = BACK + 8;
const YES: i32 = BACK + 9;
const NO: i32 = BACK + 10;
/// The sound file selected: its play button, what it is, and its level.
const SOUND_PLAY: i32 = BACK + 11;
const SOUND_SAYS: i32 = BACK + 12;
const SOUND_LEVEL: i32 = BACK + 13;
/// Where its nodes with no role are numbered from.
const SPARE: i32 = BACK + 14;

/// The least the chooser is drawn, in logical pixels: the dialog is
/// `large`, as large as the window lets it, and the chooser takes what its
/// other parts leave.
const CHOOSER_MIN_H: f64 = 120.0;
/// Between the fields, the dialog's parts, and the footer's buttons.
const FIELD_GAP: &str = "gap_lg";
const BODY_GAP: &str = "gap_xl";
const FOOTER_GAP: &str = "gap_lg";
/// Between the buttons of the row over the chooser.
const NAV_GAP: &str = "gap_xs";

/// The folder a chooser starts in before anything else says where: the one
/// the host resolves `.` to.
const START: &str = ".";

/// The extension a folder chooser filters on, which no file can have: it
/// lists the folders alone.
const FOLDERS_ONLY: &str = "/";

/// **What the root of the storage is called** in the path bar: the disk's
/// is `/`, and a page's is its storage.
fn root_name() -> &'static str {
    if storage::STORAGE_IS_THE_DISK {
        "/"
    } else {
        "Storage"
    }
}

/// **What is asked before work is lost**, in a dialog of its own over the
/// file dialog.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Question {
    /// Whether the save writes over the file at this path.
    Replace(String),
    /// Whether the entries at these paths are deleted, each said to be a
    /// folder or not.
    Delete(Vec<(String, bool)>),
}

impl Question {
    /// Its title, and what would be lost, where.
    fn words(&self) -> (String, String) {
        match self {
            Question::Replace(path) => {
                let (dir, name) = split(path);
                (
                    format!("Replace \"{name}\"?"),
                    format!(
                        "There is a file with that name in {dir}. Saving writes over it, and \
                         what it holds now is lost."
                    ),
                )
            }
            Question::Delete(entries) => clausters_apps::files::delete_question(entries),
        }
    }

    /// What the button that does it says.
    fn label(&self) -> &'static str {
        match self {
            Question::Replace(_) => "Replace",
            Question::Delete(_) => "Delete",
        }
    }
}

/// **The dialog the host draws.**
#[derive(Debug)]
pub struct Drawn {
    /// The element's own id, which the stand-in keeps.
    id: i32,
    /// The first of its widgets' ids.
    base: i32,
    request: Request,
    up: bool,
    /// The folder shown.
    dir: String,
    /// The folders the hand left, the last left last, and those it came
    /// back from.
    back: Vec<String>,
    forward: Vec<String>,
    /// The files of the folder shown, by name, once its listing is in.
    names: Option<Vec<String>>,
    /// The folders it holds, by name, read only while `names` is in.
    folders: Vec<String>,
    /// The files the chooser has selected.
    selected: Vec<String>,
    /// The entry it has selected last, a file or a folder, and `None` with
    /// none: what a rename acts on, which **never falls back to the folder
    /// shown**. Only what a folder's dialog chooses does.
    entry: Option<String>,
    /// Every entry it has selected, the last first: what a delete acts on.
    entries: Vec<String>,
    /// What the name field holds.
    typed: String,
    /// Whether the path is being typed, the field shown for the bar, and
    /// what it holds.
    editing: bool,
    typed_dir: String,
    /// What was asked in a dialog over this one, until it is answered.
    asking: Option<Question>,
    /// A save to a folder not listed yet, decided when its listing is in.
    pending: bool,
    /// Whether it was opened and nothing has been said since: the name's
    /// stem is still the selection it opened with.
    fresh: bool,
    /// The kind chosen, among [`Request::offers`].
    kind: usize,
    /// The line under the files: why something was refused, or nothing.
    says: String,
    /// The folder the hand last went into, kept from one opening to the
    /// next.
    last: Option<String>,
    /// The folders the host's dialogs chose in lately.
    recent: Recent,
    /// What the chooser is ordered by, and whether it shows the hidden
    /// files: the hand's, kept from one opening to the next.
    order: Order,
    show_hidden: bool,
    /// The sound file selected, as it is heard before it is opened.
    sound: sound::Sound,
}

impl Drawn {
    /// The dialog for `request`, element `id`, its widgets numbered from
    /// `base`, offering the folders `recent` holds.
    #[must_use]
    pub fn new(id: i32, base: i32, request: Request, recent: Recent) -> Drawn {
        Drawn {
            id,
            base,
            request,
            up: false,
            dir: START.into(),
            back: Vec::new(),
            forward: Vec::new(),
            names: None,
            folders: Vec::new(),
            selected: Vec::new(),
            entry: None,
            entries: Vec::new(),
            typed: String::new(),
            editing: false,
            typed_dir: String::new(),
            asking: None,
            pending: false,
            fresh: false,
            kind: 0,
            says: String::new(),
            last: None,
            recent: recent.clone(),
            order: Order::default(),
            show_hidden: false,
            sound: sound::Sound::new(recent),
        }
    }

    /// The ids of the row a sound file is heard from.
    fn sound_ids(&self) -> sound::Ids {
        sound::Ids {
            play: self.at(SOUND_PLAY),
            says: self.at(SOUND_SAYS),
            level: self.at(SOUND_LEVEL),
        }
    }

    /// **The file of the selection chosen last**, which the name and the sound
    /// row say; the selection itself is told in the list's order.
    fn chosen_last(&self) -> Option<&String> {
        let last = self.entry.as_ref().filter(|e| self.selected.contains(e));
        last.or(self.selected.last())
    }

    /// **The row follows what is selected**: the file chosen last, where the
    /// dialog has the row and is up.
    fn sound_follows(&mut self, answer: &mut Answer) {
        if self.up && sound::in_dialog(&self.request) {
            let ids = self.sound_ids();
            let selected = self.chosen_last().cloned();
            self.sound.select(selected.as_deref(), ids, answer);
        }
    }

    /// The places as the table lists them, and which is the folder shown.
    fn places(&self) -> Value {
        let places = places::places(&self.recent);
        let rows: Vec<Value> = places.iter().map(|p| json!([p.name])).collect();
        let selected: Vec<usize> = places
            .iter()
            .position(|p| p.path == self.dir)
            .into_iter()
            .collect();
        json!({"rows": rows, "selected": selected})
    }

    /// The switch of the hidden files, as it reads now.
    fn hidden_switch(&self) -> Value {
        let (icon, tip) = if self.show_hidden {
            ("eye", "Hide hidden files")
        } else {
            ("eye-off", "Show hidden files")
        };
        json!({"icon": icon, "tip": tip})
    }

    /// **Shows the hidden files, or leaves them out**: the chooser told,
    /// and the switch says which. A hidden one selected is let go of as it
    /// is left out: nothing unseen is acted on.
    fn toggle_hidden(&mut self) -> Answer {
        self.show_hidden = !self.show_hidden;
        let mut answer = Answer::set(self.at(FILES), json!({"show_hidden": self.show_hidden}));
        if !self.show_hidden {
            self.let_go(|path| !files::hidden(files::name(path)), &mut answer);
        }
        answer.push(self.at(HIDDEN), self.hidden_switch());
        answer
    }

    fn at(&self, offset: i32) -> i32 {
        self.base + offset
    }

    fn tool_id(&self, tool: Tool) -> i32 {
        let i = Tool::ALL.iter().position(|t| *t == tool).unwrap_or(0);
        self.at(TOOLS + i as i32)
    }

    fn offer(&self) -> Offer {
        let offers = self.request.offers();
        offers
            .get(self.kind)
            .or(offers.first())
            .cloned()
            .unwrap_or_else(|| Offer::of(ALL_FILES, Vec::new()))
    }

    /// The extensions the chooser lets through.
    fn filter(&self) -> Vec<String> {
        match self.request.mode {
            Mode::Folder => vec![FOLDERS_ONLY.into()],
            Mode::Manage => Vec::new(),
            Mode::Open | Mode::Save => self.offer().extensions,
        }
    }

    /// `name` from the root when it is a path from there, else in the folder
    /// shown.
    fn resolve(&self, name: &str) -> String {
        if std::path::Path::new(name).has_root() || self.dir.is_empty() || self.dir == START {
            return name.to_string();
        }
        files::join(&self.dir, name)
    }

    /// **The path the name field says**: from the root when it is one, else
    /// in the folder shown; `None` with no name.
    fn typed_path(&self) -> Option<String> {
        let name = self.typed.trim();
        (!name.is_empty()).then(|| self.resolve(name))
    }

    /// **What the name field holds is `name`** now, where the dialog has one:
    /// of a path in the folder shown, the name it has there, which is all the
    /// field has room for and says the same file.
    fn name_is(&mut self, name: String, answer: &mut Answer) {
        let (dir, short) = split(&name);
        let here = !short.is_empty() && dir == self.dir && self.resolve(&short) == name;
        self.typed = if here { short } else { name };
        if self.request.mode.chooses() {
            answer.push(self.at(NAME), json!({"value": self.typed}));
        }
    }

    fn said(&self) -> Value {
        json!({"text": self.says, "shown": !self.says.is_empty()})
    }

    fn say(&mut self, says: &str) -> Answer {
        self.says = says.into();
        Answer::set(self.at(SAYS), self.said())
    }

    /// The stem of the name field's value, as its selection: a save's name,
    /// which what is typed then replaces.
    fn stem(&self) -> Value {
        json!({"select": [0, files::stem_len(&self.typed)]})
    }

    /// **Where it opens**: a save in the folder of the file it writes, that
    /// file's name typed; an open and a folder where the hand last went, else
    /// where the caller said, else in the project, or the folder used last. A
    /// name with no folder is saved by the same rule.
    fn start(&mut self) {
        let given = self.request.path.trim().to_string();
        self.typed.clear();
        let (dir, name) = split(&given);
        match self.request.mode {
            Mode::Save if !given.is_empty() => {
                if !dir.is_empty() {
                    self.dir = dir;
                } else if let Some(last) = self.last.clone().or_else(|| places::start(&self.recent))
                {
                    self.dir = last;
                }
                self.typed = name;
            }
            _ => {
                self.dir = self
                    .last
                    .clone()
                    .or_else(|| (!given.is_empty()).then_some(given))
                    .or_else(|| places::start(&self.recent))
                    .unwrap_or_else(|| START.into());
            }
        }
    }

    /// The name says the file chosen last.
    fn name_chosen(&mut self, answer: &mut Answer) {
        let said = self.typed_path();
        if let Some(last) = self
            .chosen_last()
            .filter(|last| Some(*last) != said.as_ref())
        {
            let name = last.clone();
            self.name_is(name, answer);
        }
    }

    /// Whether the name field holds what the chooser has selected, rather
    /// than a name typed or a save's.
    fn name_is_selected(&self) -> bool {
        let said = self.typed_path();
        self.request.mode != Mode::Save
            && said.is_some_and(|said| {
                self.selected.contains(&said) || self.entry.as_ref() == Some(&said)
            })
    }

    /// **Only what `stays` is still selected**, as the chooser has it, and a
    /// name that was the selection's goes with it: what is not seen selected
    /// is neither chosen nor acted on.
    fn let_go(&mut self, stays: impl Fn(&str) -> bool, answer: &mut Answer) {
        if self.selected.is_empty() && self.entries.is_empty() {
            return;
        }
        let followed = self.name_is_selected();
        self.selected.retain(|path| stays(path));
        self.entries.retain(|path| stays(path));
        self.entry = self.entry.take().filter(|path| stays(path));
        self.usables(answer);
        if followed && !self.name_is_selected() {
            self.name_is(String::new(), answer);
        }
    }

    /// **Where the chooser is, said**: on the bar, and where a folder is
    /// chosen in its field too, quietly, since with nothing selected or typed
    /// the folder shown is the one chosen.
    fn says_where(&self, answer: &mut Answer) {
        answer.push(self.at(BAR), json!({"path": self.dir}));
        if self.request.mode == Mode::Folder {
            answer.push(self.at(NAME), json!({"placeholder": self.dir}));
        }
    }

    /// **The chooser is in folder `to`**, gone there by the hand or asked:
    /// what the last one held is gone, and the bar and the way back say
    /// where it is.
    fn moved(&mut self, to: String, answer: &mut Answer) {
        // let go of in the folder left, whose files the name says
        self.let_go(|_| false, answer);
        self.dir = to.clone();
        if let Ok(mut recent) = self.recent.lock() {
            recent.went(&to);
        }
        self.last = Some(to);
        self.names = None;
        self.says_where(answer);
        answer.push(
            self.at(PLACES),
            json!({"selected": self.places()["selected"]}),
        );
        self.ways(answer);
    }

    /// **The hand goes to folder `to`**: the folder left is the way back, and
    /// the chooser is asked to list `to`.
    fn go(&mut self, to: String, answer: &mut Answer) {
        if to != self.dir {
            self.back.push(self.dir.clone());
            self.forward.clear();
        }
        answer.push(self.at(FILES), json!({"path": to}));
        self.moved(to, answer);
    }

    /// Back, forward and up, enabled where they go somewhere.
    fn ways(&self, answer: &mut Answer) {
        answer.push(self.at(BACK), json!({"enabled": !self.back.is_empty()}));
        answer.push(
            self.at(FORWARD),
            json!({"enabled": !self.forward.is_empty()}),
        );
        answer.push(
            self.at(UP),
            json!({"enabled": files::parent(&self.dir).is_some()}),
        );
    }

    /// **Back or forward**: the folder the hand left, the one it leaves the
    /// way it did not go.
    fn step(&mut self, forward: bool) -> Answer {
        let mut answer = Answer::default();
        let (from, to) = if forward {
            (&mut self.forward, &mut self.back)
        } else {
            (&mut self.back, &mut self.forward)
        };
        let Some(dir) = from.pop() else {
            return answer;
        };
        to.push(self.dir.clone());
        answer.push(self.at(FILES), json!({"path": dir}));
        self.moved(dir, &mut answer);
        answer
    }

    /// **The path given to the field**, or the bar back, the keys going where
    /// they were.
    fn edit(&mut self, on: bool) -> Answer {
        self.editing = on;
        let mut answer = Answer::set(self.at(PLACE), json!({"index": i32::from(on)}));
        if on {
            self.typed_dir = self.dir.clone();
            let end = self.typed_dir.chars().count();
            answer.push(self.at(PATH), json!({"value": self.typed_dir}));
            answer.push(self.at(PATH), json!({"select": [0, end], "focus": 1}));
        } else {
            answer.push(self.at(self.keys()), json!({"focus": 1}));
        }
        answer
    }

    /// Where the keys go in it: a save's name, an open's files.
    fn keys(&self) -> i32 {
        if self.request.mode == Mode::Save {
            NAME
        } else {
            FILES
        }
    }

    /// **`question` asked**, in a dialog over this one: what may lose work is
    /// never asked in a line under the files.
    fn ask(&mut self, question: Question) -> Answer {
        let (title, says) = question.words();
        let mut answer = Answer::set(self.at(YES), json!({"label": question.label()}));
        answer.push(
            self.at(QUESTION),
            json!({"title": title, "description": says, "open": true}),
        );
        self.asking = Some(question);
        answer
    }

    /// **The question answered**: done, or let go of with nothing done, the
    /// keys back where they were.
    fn answered(&mut self, yes: bool) -> Answer {
        let mut answer = Answer::set(self.at(QUESTION), json!({"open": 0}));
        match self.asking.take() {
            Some(Question::Replace(path)) if yes => {
                let chosen = self.chosen(vec![path]);
                answer.set.extend(chosen.set);
                answer.report = chosen.report;
            }
            Some(Question::Delete(entries)) => {
                // the paths asked about, whatever is selected by now
                if yes {
                    let changes: Vec<Value> = entries
                        .iter()
                        .map(|(path, _)| json!({"op": "remove", "path": path}))
                        .collect();
                    answer.push(self.at(FILES), json!({"change": changes}));
                }
                answer.push(self.at(FILES), json!({"focus": 1}));
            }
            Some(Question::Replace(_)) => answer.push(self.at(self.keys()), json!({"focus": 1})),
            None => {}
        }
        answer
    }

    /// **The question's dialog**, held closed until something is asked: what
    /// would be lost, named whole, Cancel with the keys and the act in the
    /// destructive role.
    fn question(&self) -> Value {
        let (title, says) = self
            .asking
            .as_ref()
            .map_or_else(Default::default, Question::words);
        let buttons = json!({"type": "layout", "flow": "row", "hug": true, "pack": true,
        "margin": 0, "gap": FOOTER_GAP, "children": [
            {"type": "separator", "weight": 1, "line": false},
            {"type": "button", "id": self.at(NO), "label": "Cancel", "variant": "outline",
                "default": true},
            {"type": "button", "id": self.at(YES), "variant": "destructive",
                "label": self.asking.as_ref().map_or("", Question::label)},
        ]});
        json!({"type": "layout", "id": self.at(QUESTION), "modal": true, "alert": true,
            "hug": true, "open": self.asking.is_some(), "title": title, "description": says,
            "flow": "col", "children": [buttons]})
    }

    /// **Accepted**: the paths chosen, or why there are none.
    fn accept(&mut self) -> Answer {
        if self.editing {
            return self.go_typed();
        }
        let paths = match self.request.mode {
            Mode::Open => match self.typed_path() {
                Some(typed) if !self.selected.contains(&typed) => return self.reach(typed),
                _ => self.selected.clone(),
            },
            Mode::Save => match self.typed_path() {
                Some(typed) => return self.reach(typed),
                None => Vec::new(),
            },
            // the folder selected is in the field, which says what is chosen
            Mode::Folder => vec![self.typed_path().unwrap_or_else(|| self.dir.clone())],
            Mode::Manage => return self.cancel(),
        };
        // a folder selected where files are chosen is gone into
        if self.request.mode == Mode::Open
            && paths.is_empty()
            && let Some(folder) = self.entry.clone()
        {
            let mut answer = Answer::default();
            self.go(folder, &mut answer);
            answer.push(self.at(FILES), json!({"focus": 1}));
            return answer;
        }
        if paths.is_empty() {
            return self.say(match self.request.mode {
                Mode::Save => "Type a file's name first.",
                _ => "Select a file first.",
            });
        }
        self.chosen(paths)
    }

    /// **The folder typed in the path field, gone to**, and the bar back.
    fn go_typed(&mut self) -> Answer {
        let to = self.typed_dir.trim().to_string();
        let mut answer = self.edit(false);
        if !to.is_empty() {
            let to = self.resolve(&to);
            self.go(to, &mut answer);
        }
        answer
    }

    /// **The path typed, `typed`, where a file is opened or saved**, decided
    /// by what its folder holds ([`decide`](Self::decide)). A folder other
    /// than the one shown is gone to first, the name kept, and the path
    /// decided once it is listed. One that names no entry (it ends in a
    /// separator, or in `..`) is a folder, and gone into.
    fn reach(&mut self, typed: String) -> Answer {
        let mut answer = Answer::default();
        let entry = std::path::Path::new(&typed).file_name().is_some();
        if !entry || typed.ends_with(['/', '\\']) {
            self.go_into(typed, &mut answer);
            return answer;
        }
        let path = self.wanted(typed);
        let (dir, name) = split(&path);
        if !dir.is_empty() && dir != self.dir {
            self.go(dir, &mut answer);
            self.name_is(name, &mut answer);
            self.pending = true;
            return answer;
        }
        if self.names.is_none() {
            self.pending = true;
            return answer;
        }
        self.decide(path)
    }

    /// **The file `typed` names**: as it is, or with the extension of the
    /// kind a save writes. A name of another of the kinds it writes is that
    /// kind's.
    fn wanted(&self, typed: String) -> String {
        match self.request.mode {
            Mode::Save if self.kind_named(&typed).is_some() => typed,
            Mode::Save => self.offer().named(&typed),
            _ => typed,
        }
    }

    /// The kind `name` is of by its extension, among the ones offered that
    /// name any.
    fn kind_named(&self, name: &str) -> Option<usize> {
        (self.request.offers().iter())
            .position(|offer| !offer.extensions.is_empty() && offer.holds(name))
    }

    /// **Folder `to`, typed as a file's name, gone into**, as one selected in
    /// the list is: the name is spent and the list has the keys.
    fn go_into(&mut self, to: String, answer: &mut Answer) {
        self.go(to, answer);
        self.name_is(String::new(), answer);
        answer.push(self.at(FILES), json!({"focus": 1}));
    }

    /// **`path` in the folder shown, once it is listed**: a folder there is
    /// gone into; a save to a file it holds is asked about, in a dialog over
    /// this one; anything else is what was chosen.
    fn decide(&mut self, path: String) -> Answer {
        let (_, name) = split(&path);
        if self.folders.contains(&name) {
            let mut answer = Answer::default();
            self.go_into(path, &mut answer);
            return answer;
        }
        let held = self.names.as_ref().is_some_and(|n| n.contains(&name));
        if held && self.request.mode == Mode::Save {
            return self.ask(Question::Replace(path));
        }
        self.chosen(vec![path])
    }

    /// **Chosen**: the dialog goes, the folder chosen in is used, and the
    /// caller hears the kind and the paths.
    fn chosen(&mut self, paths: Vec<String>) -> Answer {
        let kind = match self.request.mode {
            Mode::Open | Mode::Save => self.offer().name,
            Mode::Folder | Mode::Manage => String::new(),
        };
        // what is chosen is used: the folder, or each file, the first last
        // so that it heads the list; of a save its folder, since the file is
        // whoever writes it's to note, once it is written
        if let Ok(mut recent) = self.recent.lock() {
            let folder = self.request.mode == Mode::Folder;
            for path in paths.iter().rev() {
                match self.request.mode {
                    Mode::Save => recent.used(&split(path).0, true),
                    _ => recent.used(path, folder),
                }
            }
        }
        let mut answer = self.close();
        answer.report = Some(
            [OscType::String("chosen".into()), OscType::String(kind)]
                .into_iter()
                .chain(paths.into_iter().map(OscType::String))
                .collect(),
        );
        answer
    }

    /// **The entries at `paths` are asked about before they are deleted**,
    /// all of them at once, whichever way the delete was asked for: the
    /// tool, the chooser's menu or the window's key. A path that is no file
    /// selected is a folder's.
    fn ask_delete(&mut self, paths: Vec<String>) -> Answer {
        if paths.is_empty() {
            return Answer::default();
        }
        let entries = paths
            .into_iter()
            .map(|path| {
                let folder = !self.selected.contains(&path);
                (path, folder)
            })
            .collect();
        self.ask(Question::Delete(entries))
    }

    /// **A tool pressed**: the chooser is asked for it, the keys going to the
    /// name it has typed there; a delete is asked about first, and is of the
    /// entries selected or of nothing.
    fn tool(&mut self, tool: Tool) -> Answer {
        let mut answer = self.say("");
        if tool == Tool::Delete {
            answer.set.extend(self.ask_delete(self.entries.clone()).set);
            return answer;
        }
        answer.push(self.at(FILES), json!({"tool": tool.name()}));
        if tool.names() {
            answer.push(self.at(FILES), json!({"focus": 1}));
        }
        answer
    }

    /// Whether `tool` has what it acts on: a rename one entry, and the
    /// others on an entry at least one.
    fn usable(&self, tool: Tool) -> bool {
        match tool {
            Tool::Paste => false,
            Tool::Rename => self.entries.len() == 1,
            tool if tool.on_entry() => !self.entries.is_empty(),
            _ => true,
        }
    }

    /// **Whether the chooser selects several entries**: where an open
    /// chooses several files, and where the storage is managed, as a file
    /// explorer is.
    fn multiple(&self) -> bool {
        self.request.multiple || self.request.mode == Mode::Manage
    }

    /// The tools that act on what is selected, enabled where something is.
    fn usables(&self, answer: &mut Answer) {
        for tool in storage::enabled(self.request.mode) {
            answer.push(self.tool_id(tool), json!({"enabled": self.usable(tool)}));
        }
    }

    /// **The row over the chooser**: back, forward, up, where the folder is
    /// (its bar, or the field its path is typed in), and the storage's tools
    /// as icons, each named by its tip.
    fn nav(&self) -> Value {
        let icon = |id: i32, icon: &str, tip: &str, enabled: bool| {
            json!({"id": id, "type": "button", "icon": icon, "tip": tip,
                "variant": "ghost", "size": "sm", "enabled": enabled})
        };
        let mut field = json!({"type": "text", "id": self.at(PATH), "value": self.typed_dir});
        if self.editing && self.fresh {
            field["select"] = json!([0, self.typed_dir.chars().count()]);
        }
        let mut children = vec![
            icon(self.at(BACK), "arrow-left", "Back", !self.back.is_empty()),
            icon(
                self.at(FORWARD),
                "arrow-right",
                "Forward",
                !self.forward.is_empty(),
            ),
            icon(
                self.at(UP),
                "chevron-up",
                "Up",
                files::parent(&self.dir).is_some(),
            ),
            json!({"type": "layout", "id": self.at(PLACE), "flow": "stack", "weight": 1,
                "margin": 0, "index": i32::from(self.editing), "children": [
                {"type": "path_bar", "id": self.at(BAR), "path": self.dir, "root": root_name(),
                    "chord": TYPE_PATH_CHORD},
                field,
            ]}),
        ];
        let mut hidden = icon(self.at(HIDDEN), "", "", true);
        if let (Some(node), Value::Object(switch)) = (hidden.as_object_mut(), self.hidden_switch())
        {
            node.extend(switch);
            node.insert("chord".into(), json!(HIDDEN_CHORD));
        }
        children.push(hidden);
        children.extend(storage::enabled(self.request.mode).map(|tool| {
            icon(
                self.tool_id(tool),
                tool.icon(),
                tool.label(),
                self.usable(tool),
            )
        }));
        json!({"type": "layout", "flow": "row", "pack": 1, "hug": 1, "margin": 0,
            "gap": NAV_GAP, "children": children})
    }

    /// **The fields under the chooser**, each caption beside its field.
    fn fields(&self) -> Value {
        let files = self.request.mode.files();
        let mut name = json!({"type": "text", "id": self.at(NAME), "value": self.typed,
            "label": if files { "Name" } else { "Folder" }, "label_w": "caption_w"});
        if self.request.mode == Mode::Folder {
            name["placeholder"] = json!(self.dir);
        }
        if self.up && self.fresh && self.request.mode == Mode::Save {
            name["select"] = self.stem()["select"].clone();
        }
        let mut fields = vec![name];
        if files {
            let labels: Vec<String> = self.request.offers().into_iter().map(|o| o.label).collect();
            fields.push(
                json!({"type": "choice", "id": self.at(TYPE), "options": labels,
                "index": self.kind, "label": "File type", "label_w": "caption_w"}),
            );
        }
        json!({"type": "layout", "flow": "col", "hug": 1, "margin": 0, "gap": FIELD_GAP,
            "children": fields})
    }

    /// **The dialog's widgets**, as it stands now.
    fn dialog(&self) -> Value {
        let chooses = self.request.mode.chooses();
        let files = json!({"type": "files", "id": self.at(FILES), "path": self.dir,
            "filter": self.filter(), "multiple": self.multiple(), "weight": 1,
            "parent": false, "min_h": CHOOSER_MIN_H, "sort": self.order.to_value(),
            "show_hidden": self.show_hidden,
            "tools": storage::enabled(self.request.mode).map(Tool::name).collect::<Vec<_>>()});
        let mut places = json!({"type": "table", "id": self.at(PLACES), "w": PLACES_W,
            "columns": ["places"]});
        if let (Some(node), Value::Object(listed)) = (places.as_object_mut(), self.places()) {
            node.extend(listed);
        }
        let body = json!({"type": "layout", "flow": "row", "weight": 1, "margin": 0,
            "gap": FIELD_GAP, "children": [places, files]});
        let mut rows = vec![self.nav(), body];
        if sound::in_dialog(&self.request) {
            rows.push(self.sound.row(self.sound_ids(), FIELD_GAP));
        }
        if chooses {
            rows.push(self.fields());
        }
        rows.push(
            json!({"type": "label", "id": self.at(SAYS), "text": self.says,
            "wrap": 1, "dot": "destructive", "shown": !self.says.is_empty()}),
        );
        // with nothing to choose, the one button closes it
        let mut buttons = vec![json!({"type": "separator", "weight": 1, "line": false})];
        if chooses {
            buttons.push(
                json!({"type": "button", "id": self.at(CANCEL), "label": "Cancel",
                "variant": "outline"}),
            );
        }
        buttons.push(
            json!({"type": "button", "id": self.at(ACCEPT), "label": self.request.accept,
            "default": true, "variant": if chooses { "default" } else { "outline" }}),
        );
        let footer = json!({"type": "layout", "flow": "row", "hug": true, "pack": true,
            "margin": 0, "gap": FOOTER_GAP, "children": buttons});
        json!({"type": "layout", "id": self.id, "modal": true, "large": true,
        "open": self.up,
        "title": self.request.title, "flow": "col", "children": [
            {"type": "layout", "flow": "col", "weight": 1, "margin": 0, "gap": BODY_GAP,
                "children": rows},
            footer,
            self.question(),
        ]})
    }
}

/// `path` as its folder and its name; a path with no folder is all name.
fn split(path: &str) -> (String, String) {
    let p = std::path::Path::new(path);
    let name = p
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let dir = p
        .parent()
        .map(|d| d.to_string_lossy().into_owned())
        .unwrap_or_default();
    (dir, name)
}

/// Numbers every node of `tree` that has no id, from `next`.
fn number(tree: &mut Value, next: &mut i32) {
    if let Some(node) = tree.as_object_mut() {
        if !node.contains_key("id") {
            node.insert("id".into(), json!(*next));
            *next += 1;
        }
        if let Some(Value::Array(children)) = node.get_mut("children") {
            for child in children {
                number(child, next);
            }
        }
    }
}

/// The number an event's first argument or its tag carries: a choice's
/// index.
fn index_of(tag: &str, args: &[OscType]) -> Option<usize> {
    let n = match args.first() {
        Some(OscType::Int(v)) => f64::from(*v),
        Some(OscType::Long(v)) => *v as f64,
        Some(OscType::Float(v)) => f64::from(*v),
        Some(OscType::Double(v)) => *v,
        _ => tag.parse().ok()?,
    };
    (n >= 0.0).then(|| n.round() as usize)
}

/// The paths an event carries after its tag.
fn paths(args: &[OscType]) -> Vec<String> {
    args.iter()
        .filter_map(|a| match a {
            OscType::String(s) => Some(s.clone()),
            _ => None,
        })
        .collect()
}

impl Presenter for Drawn {
    fn stand_in(&self) -> Value {
        // the card, the element's own id, up while it is open
        let mut dialog = self.dialog();
        let mut next = self.at(SPARE);
        number(&mut dialog, &mut next);
        debug_assert!(
            next <= self.at(IDS as i32),
            "a drawn dialog outgrew its ids"
        );
        dialog
    }

    fn update(&mut self, request: Request) {
        if request != self.request {
            self.request = request;
            self.kind = self.kind.min(self.request.offers().len().saturating_sub(1));
        }
    }

    fn open(&mut self) -> Answer {
        self.up = true;
        self.fresh = true;
        self.start();
        self.selected.clear();
        self.entry = None;
        self.entries.clear();
        self.names = None;
        self.back.clear();
        self.forward.clear();
        self.editing = false;
        self.pending = false;
        self.kind = 0;
        self.says.clear();
        let labels: Vec<String> = self.request.offers().into_iter().map(|o| o.label).collect();
        let mut answer = Answer::default();
        answer.push(self.at(SAYS), self.said());
        // the keys go where the hand starts: a save's name, its stem
        // selected, and an open's files
        let name = std::mem::take(&mut self.typed);
        self.name_is(name, &mut answer);
        if self.request.mode == Mode::Save {
            // after the value, which it is a selection of
            answer.push(self.at(NAME), self.stem());
        }
        if self.request.mode.files() {
            answer.push(self.at(TYPE), json!({"options": labels, "index": 0}));
        }
        answer.push(
            self.at(FILES),
            json!({"path": self.dir, "filter": self.filter()}),
        );
        answer.push(self.at(PLACES), self.places());
        answer.push(self.at(PLACE), json!({"index": 0}));
        self.says_where(&mut answer);
        self.ways(&mut answer);
        self.usables(&mut answer);
        answer.push(self.id, json!({"title": self.request.title}));
        answer.push(self.at(ACCEPT), json!({"label": self.request.accept}));
        if sound::in_dialog(&self.request) {
            self.sound.open(self.sound_ids(), &mut answer);
        }
        answer.push(self.id, json!({"open": 1}));
        answer.push(self.at(self.keys()), json!({"focus": 1}));
        answer
    }

    fn close(&mut self) -> Answer {
        self.up = false;
        self.selected.clear();
        self.editing = false;
        self.pending = false;
        let mut answer = Answer::default();
        let row = sound::in_dialog(&self.request).then(|| self.sound_ids());
        self.sound.close(row, &mut answer);
        if self.asking.take().is_some() {
            answer.push(self.at(QUESTION), json!({"open": 0}));
        }
        answer.push(self.id, json!({"open": 0}));
        answer
    }

    fn is_up(&self) -> bool {
        self.up
    }

    fn owns(&self, id: i32) -> bool {
        id == self.id || (self.base..self.base + IDS as i32).contains(&id)
    }

    fn event(&mut self, id: i32, tag: &str, args: &[OscType]) -> Answer {
        let mut answer = self.said_by(id, tag, args);
        self.sound_follows(&mut answer);
        answer
    }

    /// **The chooser's folder listed**, and what is selected let go of where
    /// it is there no more.
    fn listed(&mut self, id: i32, listing: Result<&Listing, &str>) -> Answer {
        let mut answer = self.listed_in(id, listing);
        self.sound_follows(&mut answer);
        answer
    }

    fn heard(&mut self, heard: &Heard) -> Answer {
        let mut answer = Answer::default();
        if self.up {
            let ids = self.sound_ids();
            if let Some(why) = self.sound.heard(heard, ids, &mut answer) {
                answer.set.extend(self.say(&why).set);
            }
        }
        answer
    }
}

impl Drawn {
    /// What one of its widgets said, carried out.
    fn said_by(&mut self, id: i32, tag: &str, args: &[OscType]) -> Answer {
        if !self.up {
            return Answer::default();
        }
        self.fresh = false;
        let at = if id == self.id {
            DIALOG
        } else {
            id - self.base
        };
        match at {
            QUESTION if tag == "cancel" => self.answered(false),
            NO if tag == "click" => self.answered(false),
            YES if tag == "click" => self.answered(true),
            // Escape while the path is typed gives the bar back
            DIALOG if tag == "cancel" && self.editing => self.edit(false),
            DIALOG if tag == "cancel" => self.cancel(),
            CANCEL if tag == "click" => self.cancel(),
            ACCEPT if tag == "click" => self.accept(),
            BACK if tag == "click" => self.step(false),
            FORWARD if tag == "click" => self.step(true),
            UP if tag == "click" => {
                let mut answer = Answer::default();
                if let Some(up) = files::parent(&self.dir) {
                    self.go(up, &mut answer);
                }
                answer
            }
            BAR => match (tag, paths(args).into_iter().next()) {
                (GO, Some(to)) => {
                    let mut answer = Answer::default();
                    self.go(to, &mut answer);
                    answer
                }
                (EDIT, _) => self.edit(true),
                _ => Answer::default(),
            },
            PLACES if tag == "select" => {
                let mut answer = Answer::default();
                let place = index_of("", args)
                    .and_then(|i| places::places(&self.recent).into_iter().nth(i));
                if let Some(place) = place {
                    self.go(place.path, &mut answer);
                }
                answer
            }
            HIDDEN if tag == "click" => self.toggle_hidden(),
            SOUND_PLAY if tag == "click" => {
                let mut answer = self.say("");
                self.sound.press(self.sound_ids(), &mut answer);
                answer
            }
            SOUND_LEVEL => {
                let mut answer = Answer::default();
                self.sound.turn(args, &mut answer);
                answer
            }
            PATH if args.is_empty() && tag != "focus" => {
                self.typed_dir = tag.to_string();
                Answer::default()
            }
            FILES => match tag {
                "select" => {
                    self.selected = paths(args);
                    let mut answer = Answer::default();
                    // the name follows a file selected by its value, and one
                    // renamed here
                    self.name_chosen(&mut answer);
                    self.usables(&mut answer);
                    answer
                }
                "entry" => {
                    let followed = self.name_is_selected();
                    self.entries = paths(args).into_iter().filter(|p| !p.is_empty()).collect();
                    self.entry = self.entries.first().cloned();
                    let mut answer = Answer::default();
                    self.usables(&mut answer);
                    // the name follows a folder selected where one is chosen,
                    // and goes with a selection that went
                    match (self.request.mode, self.entry.clone()) {
                        (Mode::Folder, Some(folder)) => self.name_is(folder, &mut answer),
                        (_, Some(last)) if self.selected.contains(&last) => {
                            self.name_chosen(&mut answer);
                        }
                        _ if followed && !self.name_is_selected() => {
                            self.name_is(String::new(), &mut answer);
                        }
                        _ => {}
                    }
                    answer
                }
                "delete" => self.ask_delete(paths(args)),
                "unrefused" => self.say(""),
                "refused" => {
                    let why = paths(args).into_iter().nth(1).unwrap_or_default();
                    self.say(&why)
                }
                "pick" => {
                    let picked = paths(args);
                    match self.request.mode {
                        Mode::Save => {
                            if let Some(first) = picked.first() {
                                self.typed = first.clone();
                            }
                            self.accept()
                        }
                        Mode::Open => {
                            self.selected = picked;
                            self.typed.clear();
                            self.accept()
                        }
                        Mode::Folder | Mode::Manage => Answer::default(),
                    }
                }
                "path" => {
                    let Some(dir) = paths(args).into_iter().next() else {
                        return Answer::default();
                    };
                    // the hand went there in the chooser: the way back is
                    // where it was
                    if dir != self.dir {
                        self.back.push(self.dir.clone());
                        self.forward.clear();
                    }
                    // what was chosen in a folder left behind goes with it; a
                    // save's name is the file it writes
                    let mut answer = Answer::default();
                    self.moved(dir, &mut answer);
                    answer
                }
                "sort" => {
                    let column = index_of("", args).unwrap_or(0);
                    let way = paths(args).into_iter().next().unwrap_or_default();
                    if let Some(order) = Order::read(&json!([column, way])) {
                        self.order = order;
                    }
                    Answer::default()
                }
                "changed" => {
                    let why = paths(args).into_iter().next().unwrap_or_default();
                    self.say(&why)
                }
                // its value: the last file selected, one of those its
                // selection said, or the one there is
                path if args.is_empty() && !path.is_empty() => {
                    if !self.selected.iter().any(|p| p == path) {
                        self.selected = vec![path.to_string()];
                    }
                    let mut answer = Answer::default();
                    self.name_is(path.to_string(), &mut answer);
                    answer
                }
                _ => Answer::default(),
            },
            NAME if args.is_empty() && tag != "focus" => {
                self.typed = tag.to_string();
                Answer::default()
            }
            TYPE if tag != "focus" => {
                let Some(i) = index_of(tag, args).filter(|i| *i < self.request.offers().len())
                else {
                    return Answer::default();
                };
                self.kind = i;
                // the chooser shows other files, and nothing selected
                let mut answer = Answer::set(self.at(FILES), json!({"filter": self.filter()}));
                // the file a save names is of the kind it writes
                let other = self.kind_named(&self.typed).is_some_and(|k| k != i);
                if let Some(extension) = self.offer().extensions.first()
                    && other
                    && self.request.mode == Mode::Save
                {
                    let typed = std::path::Path::new(&self.typed).with_extension(extension);
                    self.typed = typed.to_string_lossy().into_owned();
                    answer.push(self.at(NAME), json!({"value": self.typed}));
                }
                self.let_go(|_| false, &mut answer);
                answer
            }
            offset
                if (TOOLS..TOOLS + Tool::ALL.len() as i32).contains(&offset) && tag == "click" =>
            {
                self.tool(Tool::ALL[(offset - TOOLS) as usize])
            }
            _ => Answer::default(),
        }
    }

    /// **The chooser's folder listed**: where it resolved is the folder
    /// shown, its files are what a save asks about replacing, and a path
    /// typed that waited for them is decided.
    fn listed_in(&mut self, id: i32, listing: Result<&Listing, &str>) -> Answer {
        if id != self.at(FILES) || !self.up {
            return Answer::default();
        }
        let mut answer = Answer::default();
        match listing {
            Ok(listing) => {
                if listing.path != self.dir {
                    // as it resolved: the same folder, so no way back to it
                    self.dir = listing.path.clone();
                    self.last = Some(self.dir.clone());
                    self.says_where(&mut answer);
                    self.ways(&mut answer);
                }
                // what is selected and is there no more is not acted on
                let there = |path: &str| {
                    let entries = listing.entries.iter();
                    entries
                        .map(|e| files::join(&listing.path, &e.name))
                        .any(|e| e == path)
                };
                self.let_go(there, &mut answer);
                let held = |dir: bool| {
                    let entries = listing.entries.iter().filter(|e| e.dir == dir);
                    entries.map(|e| e.name.clone()).collect::<Vec<_>>()
                };
                self.names = Some(held(false));
                self.folders = held(true);
                if std::mem::take(&mut self.pending)
                    && let Some(typed) = self.typed_path()
                {
                    // decided here, in the folder listed, whatever path it
                    // resolved to
                    let decided = self.decide(self.wanted(typed));
                    answer.set.extend(decided.set);
                    answer.report = decided.report;
                }
            }
            Err(why) => {
                self.names = None;
                self.let_go(|_| false, &mut answer);
                if std::mem::take(&mut self.pending) {
                    let said = self.say(why);
                    answer.set.extend(said.set);
                }
            }
        }
        answer
    }

    fn cancel(&mut self) -> Answer {
        let mut answer = self.close();
        answer.report = Some(vec![OscType::String("cancel".into())]);
        answer
    }
}

#[cfg(test)]
mod tests;
