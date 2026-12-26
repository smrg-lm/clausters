//! **The project the editor is in** (`clausters_core::formats::project`): the
//! folder opened, its tree in a panel of the dock, and the session run in it.
//!
//! The host is in one project at a time and its applications are in it, so
//! the editor asks the host to go there (`/gui_project`), which asks first
//! about work the applications would lose, and follows where it went: the
//! platform runs the session in that folder from its next start, and the panel
//! shows it. **Its files go with the project**, as a code editor's do: the
//! ones open, the one on screen and the arrangement are kept as the project
//! left was left (its entry, or the settings outside a project) before the
//! host is asked, which asks about the unsaved ones with what its
//! applications hold; gone there, they are closed and the entry of the
//! project gone to is opened.
//!
//! The panel is the host's `files` element as a tree, so listing the folder,
//! opening one in place and its tools are the host's: a new file or folder in
//! the one selected, a rename, a cut, a copy and a paste, an entry dragged
//! into a folder, and a delete, which the editor asks about first and the
//! host carries out as a move to the desktop's trash. What the editor decides
//! is what a file opens in ([`clausters_apps::kinds::opens`]), a file made
//! from the panel included.

use clausters_apps::files::{Tool, delete_question, moved};
use clausters_apps::kinds::{self, Opens};
use clausters_core::platform::files::STORAGE_IS_THE_DISK;

use super::*;

/// The panel, and the tree in it.
pub(super) const PROJECT_WIN: i32 = IDS + 80;
const TREE: i32 = IDS + 81;
/// The panel's tools, one id each.
const TREE_TOOLS: i32 = IDS + 82;
/// The question over a folder that is no project yet, its buttons, and where
/// its nodes with no role are numbered from.
pub(super) const MAKE_DIALOG: i32 = IDS + 90;
const MAKE: i32 = IDS + 91;
const MAKE_CANCEL: i32 = IDS + 92;
const MAKE_SPARE: i32 = IDS + 93;
/// The question before an entry of the tree is deleted, numbered the same.
pub(super) const DELETE_DIALOG: i32 = IDS + 240;
const DELETE: i32 = IDS + 241;
const DELETE_CANCEL: i32 = IDS + 242;
const DELETE_SPARE: i32 = IDS + 243;

/// **The `seq` of a change of project**, and of the list of the applications'
/// windows asked before a file is opened in one.
pub(super) const TURNED: i32 = 2;
pub(super) const PICKED: i32 = 3;
/// The `seq` of the list of the multitracks open, which the tree's *Import
/// into* names, and of the multitrack opened to import a file into.
pub(super) const LISTED: i32 = 4;
pub(super) const OPENED_TO_IMPORT: i32 = 5;
/// The project's entry of the editor, read ([`App::kept_read`]).
pub(super) const KEPT: i32 = 6;
/// The project's entry of the editor, written.
pub(super) const KEPT_WRITTEN: i32 = 7;

/// The panel's share of the dock's width.
const SHARE: f64 = 0.18;

/// The verbs its tools perform, after the tool's name.
const TOOL_VERB: &str = "project:";

/// The actions its tree offers on a file, beside opening it.
const IN_THE_ROLL: &str = "notes";
const AS_TEXT: &str = "text";
/// *Import into*'s actions: one multitrack, by its window after this, or a
/// new one.
const IMPORT_INTO: &str = "import:";
const INTO_NEW: &str = "import:new";

/// The tools the tree enables: every one but the copies to and from the
/// disk, which are a page's, whose storage is not the disk.
fn tools() -> impl Iterator<Item = Tool> {
    Tool::ALL.into_iter().filter(|t| {
        !STORAGE_IS_THE_DISK || !matches!(t, Tool::Upload | Tool::UploadFolder | Tool::Download)
    })
}

/// The tools the panel shows as buttons over the tree: the clipboard's are
/// in its menu and under their keys.
fn buttons() -> impl Iterator<Item = Tool> {
    tools().filter(|t| !matches!(t, Tool::Cut | Tool::Copy | Tool::Paste))
}

impl App {
    /// **The editor is in the project at `root`** from its start, or in none.
    #[must_use]
    pub fn in_project(mut self, root: Option<PathBuf>) -> Self {
        self.project = root;
        self
    }

    /// **The same, beside a host that is already running**, which is asked to
    /// go there: a page's, whose storage is read after the host is up.
    pub fn go_in(&mut self, root: PathBuf) {
        self.platform.run_in(Some(&root));
        self.ask_turn(Some(&root));
        self.project = Some(root);
    }

    /// Whether the panel is in the dock.
    pub(super) fn project_panel(&self) -> bool {
        self.project.is_some() && self.project_shown
    }

    /// The entries of File.
    pub(super) fn project_words(&self) -> Vec<Value> {
        use clausters_apps::chrome::word;
        use clausters_editing::verbs::EDITOR;
        let mut close = word(EDITOR, "close_project");
        close["enabled"] = json!(self.project.is_some());
        vec![
            word(EDITOR, "open_project"),
            // the projects the host has been in, which it lists
            json!({
                "label": "Open recent project",
                "verb": OPEN_RECENT_PROJECT,
                "recent": "projects",
            }),
            word(EDITOR, "new_project"),
            close,
        ]
    }

    /// **A project of Open Recent Project**: the host goes to it, asking
    /// first as Open Project does.
    pub(super) fn open_recent_project(&mut self, folder: &Path) {
        self.turn_to(Some(folder));
    }

    /// **A verb of the project's**; `false` for one that is not.
    pub(super) fn project_verb(&mut self, verb: &str) -> bool {
        match verb {
            "open_project" => self.choose_project(false),
            "new_project" => self.choose_project(true),
            "close_project" => self.turn_to(None),
            "show_project" => self.toggle_project_panel(),
            _ => match verb.strip_prefix(TOOL_VERB) {
                Some(tool) if tool == Tool::Delete.name() => {
                    self.ask_to_delete(self.tree_entries.clone());
                }
                Some(tool) => self.link.set(TREE, &[("tool", json!(tool))]),
                None => return false,
            },
        }
        true
    }

    // -- which project

    fn choose_project(&mut self, make: bool) {
        self.ask_path(Purpose::Project { make }, None);
    }

    /// **The folder looked at**, or why it could not be: a project is gone
    /// into, and one that is none is asked about.
    pub(super) fn on_project(&mut self, folder: &Path, found: Result<bool, String>) {
        match found {
            Ok(true) => self.turn_to(Some(folder)),
            Ok(false) => self.ask_to_make(folder),
            Err(why) => self.post("info", &format!("{why}\n")),
        }
    }

    /// **A folder that is no project yet is asked about once**: made one, or
    /// left alone. Nothing but its marker is written in it.
    fn ask_to_make(&mut self, folder: &Path) {
        if self.dialog_up() {
            return;
        }
        let says = format!(
            "{} is not a project yet. Making it one writes the file {} in it; nothing else in it changes.",
            folder.display(),
            clausters_core::formats::project::FILE,
        );
        let dialog = json!({
            "id": MAKE_DIALOG, "type": "layout", "modal": 1, "wide": 1, "hug": 1,
            "title": "Make the folder a project?", "flow": "col",
            "children": [
                {"type": "label", "text": says, "wrap": 1, "muted": 1},
                footer_of(&[
                    json!({"id": MAKE_CANCEL, "type": "button", "label": "Cancel",
                        "variant": "outline"}),
                    json!({"id": MAKE, "type": "button", "label": "Make project", "default": 1,
                        "variant": "default"}),
                ]),
            ]
        });
        self.making = Some(folder.to_path_buf());
        self.show_dialog(dialog, MAKE_SPARE);
    }

    /// **The entries of the tree at `paths` are asked about before they
    /// are deleted**, all of them at once, whichever way that was asked for:
    /// the ones selected, and never the project's folder. One that is no
    /// file selected is a folder.
    fn ask_to_delete(&mut self, paths: Vec<String>) {
        if self.dialog_up() || paths.is_empty() {
            return;
        }
        let entries: Vec<(&String, bool)> = paths
            .iter()
            .map(|path| (path, !self.tree_files.contains(path)))
            .collect();
        let (title, says) = delete_question(&entries);
        let dialog = json!({
            "id": DELETE_DIALOG, "type": "layout", "modal": 1, "alert": 1, "hug": 1,
            "title": title, "description": says, "flow": "col",
            "children": [footer_of(&[
                json!({"id": DELETE_CANCEL, "type": "button", "label": "Cancel", "default": 1,
                    "variant": "outline"}),
                json!({"id": DELETE, "type": "button", "label": "Delete",
                    "variant": "destructive"}),
            ])]
        });
        self.deleting = Some(paths);
        self.show_dialog(dialog, DELETE_SPARE);
    }

    /// **The editor goes to the project at `folder`**, or to none: what it
    /// is left as where it is now is kept first, its arrangement read from
    /// the dock ([`DockFor::Leave`]), and then the host is asked.
    fn turn_to(&mut self, folder: Option<&Path>) {
        if self.project.as_deref() == folder {
            return self.ask_turn(folder);
        }
        self.dock(
            json!({"verb": "layout"}),
            DockFor::Leave(folder.map(Path::to_path_buf)),
        );
    }

    /// **What the editor is left as is kept** where it is now, the
    /// arrangement from the dock's `state` where it answered, and the host
    /// asked to go to `folder`.
    pub(super) fn leave_for(&mut self, folder: Option<&Path>, state: Option<&Value>) {
        if let Some(state) = state {
            self.keep_arrangement(state);
        }
        self.remember_files();
        self.ask_turn(folder);
    }

    /// **The host is asked to go to the project at `folder`**, or to none: it
    /// asks first about what its applications and the editor's files would
    /// lose, and answers where it is ([`TURNED`]).
    fn ask_turn(&mut self, folder: Option<&Path>) {
        let folder = folder.map_or(String::new(), |f| f.to_string_lossy().into_owned());
        self.link.send(
            "/gui_project",
            vec![OscType::Int(TURNED), OscType::String(folder)],
        );
    }

    /// **Where the host is**: gone to another project, the session starts
    /// again in it and the panel shows it; where it stayed, nothing changes.
    pub(super) fn turned(&mut self, reply: &Value) {
        if let Some(why) = reply["error"]["message"].as_str() {
            return self.post("info", &format!("{why}\n"));
        }
        let root = reply["ok"]["root"].as_str().map(PathBuf::from);
        if reply.get("ok").is_none() || root == self.project {
            return;
        }
        // **the files go with the project left**, kept in its entry before
        // the host was asked, and asked about with its applications' work:
        // closed now as they are, what is open until the entry of the one
        // gone to is read being no project's
        self.named = Some(Vec::new());
        let files: Vec<i32> = self.files.iter().map(|f| f.win).collect();
        for win in files {
            self.close_now(win);
        }
        if self.project_panel() {
            self.link.free(PROJECT_WIN);
        }
        self.project = root;
        // a path let go over a file's text is written from the project now
        let base = json!(self.base());
        for file in &self.files {
            self.link.set(file.win + CODE, &[("base", base.clone())]);
        }
        (self.tree_files, self.tree_entries) = (Vec::new(), Vec::new());
        self.platform.run_in(self.project.as_deref());
        self.keep_project();
        if self.project.is_some() {
            self.project_shown = true;
            self.open_project_panel();
            self.place_project();
        }
        self.menus();
        self.restart();
        self.again = true;
        self.read_entry(Vec::new());
    }

    /// The project the next run opens again.
    pub(super) fn keep_project(&mut self) {
        let root = self.project.as_ref();
        self.settings.project = root.map(|r| r.to_string_lossy().into_owned());
        self.settings.save();
    }

    // -- the panel

    pub(super) fn open_project_panel(&mut self) {
        let Some(root) = &self.project else {
            return;
        };
        let mut tree = self.window(PROJECT_WIN, &file_name(root));
        tree["dock_tip"] = json!(root.to_string_lossy());
        tree["main"] = json!(TREE);
        let buttons: Vec<Value> = (TREE_TOOLS..)
            .zip(buttons())
            .map(|(id, tool)| {
                json!({"id": id, "type": "button", "icon": tool.icon(), "flat": 1,
                    "w": TOOL, "h": TOOL, "tip": tool.label(),
                    "verb": format!("{TOOL_VERB}{}", tool.name())})
            })
            .collect();
        tree["children"] = json!([{
            "type": "layout", "flow": "col", "margin": 0, "gap": 0, "children": [
                {"type": "layout", "flow": "row", "pack": 1, "hug": 1, "margin": "pad", "gap": 0,
                    "children": buttons},
                {"id": TREE, "type": "files", "path": root.to_string_lossy(), "tree": 1,
                    "multiple": 1, "weight": 1, "tools": tools().map(Tool::name).collect::<Vec<_>>(),
                    "actions": self.tree_actions()},
            ]
        }]);
        number(&mut tree, PROJECT_SPARE);
        self.link.def(PROJECT_WIN, &tree);
        self.list_multitracks();
    }

    /// **What the tree's menu offers on a file**, beside opening it: a score
    /// in the roll, a score or JSON as text, and a sound or MIDI file
    /// imported into a multitrack open, named by its document, or a new one.
    fn tree_actions(&self) -> Value {
        use clausters_apps::forms::extensions;
        let scores = extensions(kinds::SCORES);
        let texts = [scores.clone(), vec!["json".to_string()]].concat();
        let into: Vec<Value> = self
            .multitracks
            .iter()
            .map(
                |(window, title)| json!({"label": title, "name": format!("{IMPORT_INTO}{window}")}),
            )
            .chain([json!({"label": "New Multitrack", "name": INTO_NEW})])
            .collect();
        json!([
            {"label": "Open in the Roll", "name": IN_THE_ROLL, "filter": scores},
            {"label": "Open as Text", "name": AS_TEXT, "filter": texts},
            {"label": "Import into", "filter": extensions(&kinds::imported()), "menu": into},
        ])
    }

    /// **The multitracks open, asked again** for *Import into*: when the
    /// panel opens and whenever the window in front changes, which is when
    /// one opens, closes or is left after a rename.
    pub(super) fn list_multitracks(&self) {
        if self.project_panel() {
            self.link.send("/gui_app_list", vec![OscType::Int(LISTED)]);
        }
    }

    /// The applications' windows, listed: *Import into* names the
    /// multitracks among them, and changes when they did.
    pub(super) fn multitracks_listed(&mut self, listed: &Value) {
        let multitracks: Vec<(i64, String)> = listed["ok"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|w| w["app"] == "multitrack")
            .filter_map(|w| {
                let title = w["title"].as_str().unwrap_or("Multitrack").to_string();
                w["window"].as_i64().map(|window| (window, title))
            })
            .collect();
        if multitracks != self.multitracks {
            self.multitracks = multitracks;
            if self.project_panel() {
                self.link.set(TREE, &[("actions", self.tree_actions())]);
            }
        }
    }

    /// **A sound or MIDI file imported into multitrack `window`**, by the
    /// import's verb, at its mark: a MIDI file as MIDI, any other as sound.
    fn import_into(&self, window: i64, path: &str) {
        let kind = if kinds::is_of(path, &[kinds::SMF]) {
            "midi"
        } else {
            "audio"
        };
        let call = json!({"do": {"verb": "import", "kind": kind, "paths": [path]}});
        self.link.send(
            "/gui_app_call",
            vec![
                OscType::Int(0),
                OscType::Int(window as i32),
                OscType::String(call.to_string()),
            ],
        );
    }

    /// The multitrack opened for *Import into*'s *New Multitrack*: the file
    /// waiting for it is imported into it.
    pub(super) fn opened_to_import(&mut self, reply: &Value) {
        let path = self.importing.take();
        if let Some(message) = reply["error"]["message"].as_str() {
            return self.post("info", &format!("{message}\n"));
        }
        if let (Some(window), Some(path)) = (reply["ok"]["window"].as_i64(), path) {
            self.import_into(window, &path);
        }
        self.list_multitracks();
    }

    /// The panel along the dock's left, once it is in it ([`DockFor::Project`]).
    pub(super) fn place_project(&mut self) {
        self.dock(json!({"verb": "layout"}), DockFor::Project);
    }

    /// **The panel put where the dock's answer has it nowhere of its own**:
    /// the arrangement as it is, with the panel beside it.
    pub(super) fn arrange_project(&mut self, state: &Value, groups: &[Vec<i32>]) {
        if !self.project_panel() {
            return;
        }
        if !groups.iter().flatten().any(|id| *id == PROJECT_WIN) {
            return self.platform.later(30, Msg::PlaceProject);
        }
        let Some(page) = post_page(state) else {
            return;
        };
        if let Some(layout) = dock_layout::beside(&page["layout"], PROJECT_WIN, SHARE) {
            self.link
                .dock(&json!({"verb": "restore", "layout": layout}));
        }
    }

    fn toggle_project_panel(&mut self) {
        if self.project.is_none() {
            return;
        }
        self.project_shown = !self.project_shown;
        if self.project_shown {
            self.open_project_panel();
            self.place_project();
        } else {
            self.link.free(PROJECT_WIN);
        }
        self.menus();
    }

    /// **What the folder holds may have changed**: the tree lists it again.
    pub(super) fn relist(&self) {
        if self.project_panel() {
            self.link.set(TREE, &[("refresh", json!(1))]);
        }
    }

    // -- what its widgets say

    /// Whether `id` is of the project's panel or its question.
    pub(super) fn is_projects(id: i32) -> bool {
        (TREE..=MAKE_CANCEL).contains(&id) || (DELETE_DIALOG..=DELETE_CANCEL).contains(&id)
    }

    pub(super) fn on_project_event(&mut self, id: i32, tag: &str, args: &[OscType]) {
        match (id, tag) {
            (TREE, "pick") => self.pick(&wire::text(args, 0)),
            (TREE, "action") => {
                let (action, path) = (wire::text(args, 0), wire::text(args, 1));
                match action.as_str() {
                    AS_TEXT => {
                        self.open_path(Path::new(&path), Read::Open);
                    }
                    INTO_NEW => {
                        self.importing = Some(path);
                        self.link.send(
                            "/gui_app_open",
                            vec![
                                OscType::Int(OPENED_TO_IMPORT),
                                OscType::String("multitrack".into()),
                                OscType::String(json!({"title": "Multitrack"}).to_string()),
                            ],
                        );
                    }
                    into if into.starts_with(IMPORT_INTO) => {
                        if let Ok(window) = into[IMPORT_INTO.len()..].parse() {
                            self.import_into(window, &path);
                        }
                    }
                    app => self.show_in(app, &path),
                }
            }
            (TREE, "select") => self.tree_files = wire::texts(args),
            (TREE, "entry") => {
                self.tree_entries = wire::texts(args)
                    .into_iter()
                    .filter(|p| !p.is_empty())
                    .collect();
            }
            (TREE, "delete") => self.ask_to_delete(wire::texts(args)),
            (TREE, "made") => self.pick(&wire::text(args, 0)),
            (TREE, "renamed") => self.renamed(&wire::text(args, 0), &wire::text(args, 1)),
            (TREE, "changed") => {
                let why = wire::text(args, 0);
                if !why.is_empty() {
                    self.post("info", &format!("{why}\n"));
                }
            }
            (MAKE, "click") => {
                let folder = self.making.take();
                self.close_dialog();
                if let Some(folder) = folder {
                    self.platform.find_project(folder, true);
                }
            }
            (DELETE, "click") => {
                let paths = self.deleting.take();
                self.close_dialog();
                if let Some(paths) = paths {
                    let changes: Vec<Value> = paths
                        .iter()
                        .map(|path| json!({"op": "remove", "path": path}))
                        .collect();
                    self.link.set(TREE, &[("change", json!(changes))]);
                }
            }
            (MAKE_CANCEL | DELETE_CANCEL, "click") | (MAKE_DIALOG | DELETE_DIALOG, "cancel") => {
                self.close_dialog();
            }
            _ => {}
        }
    }

    /// **A file picked in the tree opens in what edits it.**
    fn pick(&mut self, path: &str) {
        match kinds::opens(path) {
            Opens::App(app) => self.show_in(&app, path),
            Opens::Text => {
                self.open_path(Path::new(path), Read::Open);
            }
        }
    }

    /// **The file at `path` in application `app`**: the window it is open in
    /// is shown, and else one is opened ([`Self::picked`]).
    pub(super) fn show_in(&mut self, app: &str, path: &str) {
        self.picking = Some((app.to_string(), path.to_string()));
        self.link.send("/gui_app_list", vec![OscType::Int(PICKED)]);
    }

    /// The applications' windows, listed for the file picked.
    pub(super) fn picked(&mut self, listed: &Value) {
        let Some((app, path)) = self.picking.take() else {
            return;
        };
        self.used(Path::new(&path));
        let windows = listed["ok"].as_array().into_iter().flatten();
        let open = windows
            .filter(|w| w["app"] == app && w["path"] == path)
            .find_map(|w| w["window"].as_i64());
        match open {
            Some(window) => self.dock(json!({"verb": "select", "pane": window}), DockFor::Look),
            None => self.open_app(
                &app,
                &json!({"path": path, "title": file_name(Path::new(&path))}),
            ),
        }
    }

    /// **A file renamed, or a folder**: the tabs over it are the file's it is
    /// now.
    fn renamed(&mut self, from: &str, to: &str) {
        for file in &mut self.files {
            let path = file.path.as_ref().map(|p| p.to_string_lossy().into_owned());
            if let Some(path) = path.and_then(|p| moved(&p, from, to)) {
                file.name = file_name(Path::new(&path));
                file.path = Some(PathBuf::from(path));
                self.link.set(file.win, &file.tab());
            }
        }
        self.remember_files();
    }
}
