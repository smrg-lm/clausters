//! `files` -- a directory's entries, to choose a file from.
//!
//! The chooser is drawn by the host, the same in a window and in a page: its
//! rows are a directory listed by the front -- the disk natively, the page's
//! own storage in a tab ([`crate::host::files`]) -- so neither client lists
//! anything. It is the [`Rows`] of a `table` over that listing: a `..` row when
//! there is a directory above (unless its `parent` prop is false, for an
//! owner that goes up by a control of its own), the directories, then the
//! files that pass the `filter`.
//!
//! What the chooser is doing -- the directory, the ask it waits on, an error
//! -- is a [`Chooser`]; this element is that state drawn as rows, with the
//! table's selection, focus and scrolling.
//!
//! What it reports: its **value** is the path of the file selected, so a
//! `text` field bound to it follows the selection, and `"select" <path>...`
//! names every file selected, which reaches the owner whether or not the
//! value is bound, with `"entry" <path>...`, the entry selected last, a file
//! or a directory (empty for none), and after it the others selected; a
//! double click or Enter on a file reports
//! `"pick" <path>`, and on a directory it goes into it, reported as
//! `"path" <directory>`. Those two are what the hand did, so they reach the
//! script whether or not the value is bound elsewhere.
//!
//! Its columns are the name, the size and the date each entry was last
//! changed, in local time ([`crate::host::dates`]). A press on a header
//! orders the entries by that column, the other way on the one it is
//! ordered by, directories first whatever the order, and reports
//! `"sort" <column> <"up"|"down">`; its `sort` prop gives the order, as a
//! `table`'s does. The hidden entries (a name starting with a dot) are left
//! out unless its `show_hidden` prop is on, and a name typed over the rows
//! selects the first that starts with it.
//!
//! **With its `multiple` prop on, it selects as a file explorer does**:
//! Ctrl (Command on a Mac) adds or takes away an entry, Shift selects a
//! range, from a press or the arrows, the window's `select_all` verb
//! (Ctrl+A) selects every entry, and a press on an entry of a selection of
//! several keeps it until the release, so a drag carries them all, and a
//! press on no entry starts a marquee (the host's, [`Element::select_in`])
//! that selects the entries it crosses, Ctrl adding them to what is
//! selected. Its tools act on every entry selected, but a rename, which is
//! of one. Without it a press on no entry lets the selection go.
//!
//! **With its `tree` prop on, its folders open in place**: the one it is on is
//! the root, a folder is opened and closed by its mark, a double click or the
//! arrows, as any tree's branch, and the names are its one column. It never
//! goes into a folder, so it reports no `"path"`, and a new folder is made in
//! the one selected, or beside the file selected. Its `refresh` prop lists
//! again what it shows, keeping what is open and selected, and a tree does it
//! as its window comes to the front ([`Element::relist`]).
//!
//! **What else is done to a file is its owner's** (its `actions` prop, a
//! [`FileAction`]): offered with the tools in the menu the secondary button
//! opens over an entry, and reported as `"action" <name> <path>`.
//!
//! **It changes the storage it lists.** What a hand can do from it is its
//! `tools` ([`Tool`]: a new file or folder, a cut, a copy and a paste, a
//! rename, a delete, the copies of a page), and it does the ones its owner
//! enabled, none by default; the owner asks for one by its `tool` prop, F2
//! renames, and the window's cut, copy, paste and delete verbs (their keys,
//! the Edit menu) are its tools while it holds the focus. They act on what is
//! selected and shown, so an owner names no path: a rename is typed over the
//! entry where it is listed, and a new file or folder in a row of its own
//! ([`naming`]), Enter giving the name and Escape giving it up. A cut or a
//! copy holds the entries selected and a paste puts them in the folder
//! selected, moved or copied; **where the hand may cut it can also drag
//! entries, files or folders, onto a folder** (or onto the rows of none, the
//! folder shown) to move them there. Nothing is written over: a move to a
//! name taken is refused, a copy beside its original is given a name of its
//! own, and a folder never goes into itself. **A delete is never done from
//! here**: asked for, it is reported (`"delete" <path>...`, every entry
//! selected), and its owner asks the reader once and then for the changes.
//! An owner that has the paths asks for the changes itself (its `change`
//! prop, a [`Change`] or a list of them, carried out one after the other).
//! Either way the front carries them out, the chooser reports `"changed"
//! <why>` (empty when it went well) and lists its directory again, the
//! entries made, moved or renamed selected and
//! the folder it went into open; a file made is reported `"made" <path>`,
//! for its owner to open. In a page it also says, under its rows, how much of
//! the storage is used of what the browser gives the page.

mod naming;

use crate::host::pointer::Pointer;
use crate::host::scroll::{self, Notch};
use serde_json::{Map, Value};

use clausters_core::wire::osc::OscType;
use clausters_editing::verbs::{ActionState, ActionTarget, Verb as ActionVerb};

use crate::host::dates;
use crate::host::files::{
    self, Ask, Change, ChangeAsk, Chooser, DirEntry, Listing, Order, Shown, Tool, Usage, filter_of,
};
use crate::host::graphics::table::{Column, Row};
use crate::host::menu::Entry;
use crate::host::widget::element::{
    Carry, Claim, Ctx, Element, Events, FILES, HitArea, Input, Key, KeyInput, PointTip, Proxy,
    Swept, Verb, refusal,
};
use crate::host::widget::in_place::InPlaceField;
use crate::host::widget::size::Natural;
use clausters_gui_draw::draw::Draw;
use clausters_gui_draw::metrics::Metrics;
use clausters_gui_draw::rect::Rect;

use super::table::{Hit, Rows};
use naming::Naming;

/// The room around a sized column's text, in logical pixels: the pad on
/// either side of a cell and the hairline between columns.
const CELL_PAD: f32 = 16.0;

/// **The entries cut or copied**, until they are pasted.
#[derive(Debug, Clone)]
struct Held {
    items: Vec<Item>,
    /// Moved by the paste, and not copied.
    cut: bool,
}

/// **An entry pressed**, which a drag past the slop carries
/// ([`Carry`]) with the rest of the selection it is in: what it is, its
/// row, where the press landed, and whether the press left a selection of
/// several as it was, to be let go of at the release where nothing was
/// dragged ([`Rows::press_keeps`]).
#[derive(Debug, Clone)]
struct Pressed {
    item: Item,
    row: usize,
    from: (f64, f64),
    waits: bool,
}

/// **One entry of the list**, as the hand picked it.
#[derive(Debug, Clone)]
struct Item {
    name: String,
    /// The folder it is in.
    folder: String,
    dir: bool,
}

impl Item {
    fn path(&self) -> String {
        files::join(&self.folder, &self.name)
    }
}

impl From<Shown<'_>> for Item {
    fn from(shown: Shown) -> Item {
        Item {
            name: shown.entry.name.clone(),
            folder: shown.folder.to_string(),
            dir: shown.entry.dir,
        }
    }
}

/// **Something its owner does to a file of its kinds**: what the menu calls
/// it, the name it is reported by, and the extensions it is for (none, every
/// file).
#[derive(Debug, Clone, PartialEq)]
struct FileAction {
    label: String,
    /// What a pick reports; `None` for a submenu, whose entries do.
    name: Option<String>,
    filter: Vec<String>,
    /// **A submenu's entries**, each an action of its own on the same file
    /// (its own `filter` unread): what an owner lists that changes while
    /// the chooser is shown, as the documents a file can be imported into.
    menu: Vec<FileAction>,
}

impl FileAction {
    /// Its entry in the menu: a command reported as `"action" <name>`, or
    /// a submenu of them; `None` for a submenu with nothing in it.
    fn entry(&self) -> Option<Entry> {
        match &self.name {
            Some(name) => Some(Entry::action(&self.label, &format!("{ACTION}{name}"))),
            None => {
                let entries: Vec<Entry> = self.menu.iter().filter_map(Self::entry).collect();
                (!entries.is_empty()).then(|| Entry::opens(&self.label, entries))
            }
        }
    }
}

/// What an action's entry is called in the menu, before its name.
const ACTION: &str = "action:";

/// A file chooser: what it is doing ([`Chooser`]) and the rows it is drawn as.
#[derive(Debug, Clone)]
pub struct Files {
    chooser: Chooser,
    /// The `parent` prop: whether a `..` row leads up where there is a
    /// directory above.
    parent: bool,
    /// Whether the rows start with `..`.
    up: bool,
    rows: Rows,
    /// The `tools` prop: what a hand may do to the storage from it.
    tools: Vec<Tool>,
    /// The name being typed in the list, if one is.
    naming: Option<Naming>,
    /// What to select once what it shows is listed again after a change, by
    /// path.
    reselect: Vec<String>,
    /// **What the changes asked together made**, by path, and whether each
    /// is a file: all of it is selected once they are done, as a paste of
    /// several entries leaves them.
    made: Vec<(String, bool)>,
    /// The `actions` prop.
    actions: Vec<FileAction>,
    /// What a paste puts in a folder.
    held: Option<Held>,
    /// The entry the hand is dragging.
    /// An entry pressed, until a drag carries it or the button comes up.
    pressed: Option<Pressed>,
    /// **The folder a carry over the list would go into**, marked on its
    /// row until the carry leaves.
    drop_at: Option<String>,
    /// **What a marquee over the rows adds to**, while one runs: what Ctrl
    /// kept selected as it started, nothing without it.
    swept: Option<Vec<usize>>,
    /// Whether a marquee changed the selection since it was last told
    /// ([`Element::take_marks`]).
    marks: bool,
}

pub(super) fn build(
    props: &Map<String, Value>,
    _blobs: &[Vec<u8>],
) -> Result<Box<dyn Element>, String> {
    Ok(Box::new(from_props(props)))
}

fn from_props(props: &Map<String, Value>) -> Files {
    let mut rows = Rows::from_props(props);
    rows.columns = vec![
        Column {
            title: "name".into(),
            w: None,
        },
        // As wide as the widest size it writes, at the text size it is drawn
        // at -- a fixed number cut "70.2 kB" short at the default size.
        Column {
            title: "size".into(),
            w: Some(
                clausters_gui_draw::font::width("000.0 kB", rows.text_size.declared()) + CELL_PAD,
            ),
        },
        // and the widest date
        Column {
            title: "modified".into(),
            w: Some(
                dates::WIDEST
                    .iter()
                    .map(|d| clausters_gui_draw::font::width(d, rows.text_size.declared()))
                    .fold(0.0, f32::max)
                    + CELL_PAD,
            ),
        },
    ];
    let mut files = Files {
        chooser: Chooser::new(
            props.get("path").and_then(Value::as_str).unwrap_or("."),
            filter_of(props.get("filter")),
        ),
        parent: props
            .get("parent")
            .and_then(crate::host::widget::parse::truthy)
            .unwrap_or(true),
        up: false,
        rows,
        tools: props.get("tools").map(tools_of).unwrap_or_default(),
        naming: None,
        reselect: Vec::new(),
        made: Vec::new(),
        actions: props.get("actions").map(actions_of).unwrap_or_default(),
        held: None,
        pressed: None,
        drop_at: None,
        swept: None,
        marks: false,
    };
    if props
        .get("tree")
        .and_then(crate::host::widget::parse::truthy)
        .unwrap_or(false)
    {
        files.chooser.set_tree(true);
        files.rows.columns = vec![Column::default()];
    }
    if let Some(on) = props
        .get("show_hidden")
        .and_then(crate::host::widget::parse::truthy)
    {
        files.chooser.set_show_hidden(on);
    }
    files.order(props.get("sort").and_then(Order::read).unwrap_or_default());
    files.refill();
    files
}

/// **The tools a `tools` prop names**, read as a `filter` is.
fn tools_of(v: &Value) -> Vec<Tool> {
    filter_of(Some(v))
        .iter()
        .filter_map(|name| {
            let tool = Tool::read(name);
            if tool.is_none() {
                crate::host::diag::warn!("files: {name:?} is no tool");
            }
            tool
        })
        .collect()
}

/// **The actions an `actions` prop names**: a list of `{"label", "name",
/// "filter"}`, or its JSON.
fn actions_of(v: &Value) -> Vec<FileAction> {
    match v {
        Value::Array(list) => list
            .iter()
            .filter_map(|a| {
                let text = |key: &str| a.get(key).and_then(Value::as_str).map(str::to_string);
                let menu = a.get("menu").map(actions_of).unwrap_or_default();
                let name = text("name");
                (name.is_some() || a.get("menu").is_some()).then_some(())?;
                Some(FileAction {
                    label: text("label")?,
                    name,
                    filter: filter_of(a.get("filter")),
                    menu,
                })
            })
            .collect(),
        Value::String(json) => serde_json::from_str(json)
            .ok()
            .filter(Value::is_array)
            .map(|v| actions_of(&v))
            .unwrap_or_default(),
        _ => Vec::new(),
    }
}

/// **What a page's storage holds**, as the line under the rows says it.
fn usage_text(usage: Usage) -> String {
    format!(
        "{} used of {}",
        size_text(usage.used),
        size_text(usage.quota)
    )
}

/// A size as a reader reads one.
fn size_text(bytes: u64) -> String {
    match bytes {
        b if b >= 1 << 30 => format!("{:.1} GB", b as f64 / (1u64 << 30) as f64),
        b if b >= 1 << 20 => format!("{:.1} MB", b as f64 / (1u64 << 20) as f64),
        b if b >= 1 << 10 => format!("{:.1} kB", b as f64 / (1u64 << 10) as f64),
        b => format!("{b} B"),
    }
}

impl Files {
    /// The height of the line that says the storage's use, under the rows,
    /// where the storage says it: none on the disk.
    fn usage_height(&self, rect_h: f32, scale: f32, m: &Metrics) -> f32 {
        let size = self.rows.text_size.at(m, scale);
        if self.chooser.usage().is_none() {
            return 0.0;
        }
        let line = clausters_gui_draw::font::height(size) + 2.0 * m.pad;
        if rect_h > 3.0 * line { line } else { 0.0 }
    }

    /// The rect the rows are drawn in: the placement, less the usage line.
    fn rows_rect(&self, rect: Rect, scale: f32, m: &Metrics) -> Rect {
        let foot = self.usage_height(rect.h, scale, m);
        Rect::new(rect.x, rect.y, rect.w, (rect.h - foot).max(0.0))
    }

    /// `input` with its rect the rows'.
    fn placed<'a>(&self, input: &Input<'a>) -> Input<'a> {
        Input {
            rect: self.rows_rect(input.rect, input.scale, input.metrics),
            ..*input
        }
    }

    /// **Orders the entries by `order`**, its column's header marked.
    fn order(&mut self, order: Order) {
        self.chooser.set_order(order);
        self.rows.sort = Some((order.column(), order.up));
    }

    /// Rebuilds the rows from what the chooser shows; nothing stays selected.
    fn refill(&mut self) {
        let tree = self.chooser.is_tree();
        self.up = self.parent && !tree && self.chooser.up().is_some();
        let now = dates::now();
        let date = |e: &DirEntry| {
            e.modified
                .map(|t| dates::text(t, now, dates::local_offset))
                .unwrap_or_default()
        };
        let mut rows = Vec::new();
        if self.up {
            rows.push(Row {
                cells: vec!["..".into(), String::new(), String::new()],
                ..Row::default()
            });
        }
        // a name being typed is the field's to draw, over a cell with none
        let renamed = self.naming.as_ref().and_then(|n| n.entry.as_ref());
        let shown = self.chooser.shown();
        rows.extend(shown.iter().map(|shown| {
            let e = shown.entry;
            let named = renamed.is_some_and(|r| r.name == e.name && r.folder == shown.folder);
            let name = match (named, e.dir && !tree) {
                (true, _) => String::new(),
                (_, true) => format!("{}/", e.name),
                _ => e.name.clone(),
            };
            let size = if e.dir {
                String::new()
            } else {
                size_text(e.size)
            };
            Row {
                cells: if tree {
                    vec![name]
                } else {
                    vec![name, size, date(e)]
                },
                depth: shown.depth,
                open: shown.open,
                ..Row::default()
            }
        }));
        if let Some(i) = self.made_row() {
            let above = i.checked_sub(1).and_then(|above| rows.get(above));
            let depth = above.map_or(0, |r| r.depth + u32::from(r.open == Some(true)));
            rows.insert(
                i,
                Row {
                    cells: vec![String::new(); if tree { 1 } else { 3 }],
                    depth: if tree { depth } else { 0 },
                    ..Row::default()
                },
            );
        }
        self.rows.replace_rows(rows);
        self.rows.selected.clear();
    }

    /// **The row a new folder's name is typed in**, the first of the folder
    /// it is made in; `None` while none is being made.
    fn made_row(&self) -> Option<usize> {
        let naming = self.naming.as_ref().filter(|n| n.entry.is_none())?;
        let first = usize::from(self.up);
        if naming.folder == self.chooser.path() {
            return Some(first);
        }
        let of = |s: &Shown| s.path() == naming.folder;
        Some(first + self.chooser.shown().iter().position(of)? + 1)
    }

    /// The row of the `k`-th entry shown: after the way up, and the one a new
    /// folder's name is typed in where that is above it.
    fn row_of(&self, k: usize) -> usize {
        let i = usize::from(self.up) + k;
        i + usize::from(self.made_row().is_some_and(|made| made <= i))
    }

    /// The entry row `i` stands for, or `None` for a row of none: the `..`
    /// one, and the one a new folder's name is typed in.
    fn entry(&self, i: usize) -> Option<Item> {
        let made = self.made_row();
        if made == Some(i) {
            return None;
        }
        let below = usize::from(made.is_some_and(|made| made < i));
        let k = i.checked_sub(usize::from(self.up) + below)?;
        self.chooser.shown().get(k).map(|shown| Item::from(*shown))
    }

    /// The path of the file selected, if a file is.
    fn selected_file(&self) -> Option<String> {
        let i = *self.rows.selected.last()?;
        self.entry(i).filter(|e| !e.dir).map(|e| e.path())
    }

    fn selected_files(&self) -> Vec<OscType> {
        self.rows
            .selected
            .iter()
            .filter_map(|&i| self.entry(i))
            .filter(|e| !e.dir)
            .map(|e| OscType::String(e.path()))
            .collect()
    }

    /// **`change` made, and the rows refilled with the entries selected
    /// kept**: what a new order or the hidden entries shown or left out
    /// moves, the hand's selection staying on the same files.
    fn keeping(&mut self, change: impl FnOnce(&mut Self)) {
        let kept = self.selected_paths();
        change(self);
        self.refill();
        self.select_paths(&kept);
    }

    /// The entries selected, by path.
    fn selected_paths(&self) -> Vec<String> {
        self.rows
            .selected
            .iter()
            .filter_map(|&i| self.entry(i))
            .map(|e| e.path())
            .collect()
    }

    /// The entries selected, in the order they are listed.
    fn selected_items(&self) -> Vec<Item> {
        self.rows
            .selected
            .iter()
            .filter_map(|&i| self.entry(i))
            .collect()
    }

    /// **`changes` asked for**, one after the other, what a change asked
    /// before them replaced: the one door every change of the chooser goes
    /// through, so what they make is selected together.
    fn ask(&mut self, changes: Vec<Change>) {
        self.made.clear();
        self.chooser.ask_changes(changes);
    }

    /// **Every entry selected**, where several can be: the `select_all`
    /// verb. The way up and a row a name is typed in are no entries.
    fn select_all(&mut self) -> Events {
        let before = self.rows.selected.clone();
        self.rows.selected = (0..self.rows.len())
            .filter(|&i| self.entry(i).is_some())
            .collect();
        if self.rows.selected == before {
            Events::none()
        } else {
            self.selection()
        }
    }

    /// Selects the entries at `paths`, where they are shown.
    fn select_paths(&mut self, paths: &[String]) {
        if paths.is_empty() {
            return self.rows.selected.clear();
        }
        let shown = self.chooser.shown();
        let at: Vec<usize> = shown
            .iter()
            .enumerate()
            .filter(|(_, e)| paths.contains(&e.path()))
            .map(|(k, _)| self.row_of(k))
            .collect();
        self.rows.selected = at;
    }

    /// The path of the entry selected last, a file or a directory.
    fn selected_entry(&self) -> Option<String> {
        Some(self.entry(*self.rows.selected.last()?)?.path())
    }

    /// **The folder something is made in**: the one shown, and in a tree the
    /// one selected, or the one the file selected is in.
    fn folder_at(&self) -> String {
        let selected = self.rows.selected.last().and_then(|&i| self.entry(i));
        match selected.filter(|_| self.chooser.is_tree()) {
            Some(e) if e.dir => e.path(),
            Some(e) => e.folder,
            None => self.chooser.path().to_string(),
        }
    }

    /// **Folder `path` of the tree opened or closed**, what is selected kept
    /// where it is still shown.
    fn set_open(&mut self, path: &str, open: bool) -> Events {
        let before = self.selected_paths();
        self.keeping(|f| f.chooser.set_open(path, open));
        if self.selected_paths() == before {
            Events::none()
        } else {
            self.selection()
        }
    }

    /// **`tool` used on what is selected and shown.** Answers whether it was:
    /// not one its owner left out, nor one with nothing to act on, nor a
    /// delete, which is its owner's to ask about and to ask for
    /// ([`Self::deleting`]).
    fn use_tool(&mut self, tool: Tool) -> bool {
        if !self.tools.contains(&tool) {
            return false;
        }
        if tool.names() {
            return self.start_naming(tool);
        }
        let changes = match tool {
            Tool::Upload => vec![Change::Upload(self.folder_at())],
            Tool::UploadFolder => vec![Change::UploadFolder(self.folder_at())],
            Tool::Download => self
                .selected_items()
                .iter()
                .map(|item| Change::Download(item.path()))
                .collect(),
            Tool::Cut | Tool::Copy => {
                let items = self.selected_items();
                if items.is_empty() {
                    return false;
                }
                self.held = Some(Held {
                    items,
                    cut: tool == Tool::Cut,
                });
                return true;
            }
            Tool::Paste => self.pasting(),
            Tool::Delete | Tool::NewFile | Tool::NewFolder | Tool::Rename => Vec::new(),
        };
        if changes.is_empty() {
            return false;
        }
        self.ask(changes);
        true
    }

    /// **What a paste asks for**, into the folder something is made in: what
    /// was cut moved there, once (it is no longer held), and what was copied
    /// copied there, each under a name no entry of it has. What was cut and
    /// is pasted where it is asks for nothing.
    fn pasting(&mut self) -> Vec<Change> {
        let Some(held) = self.held.clone() else {
            return Vec::new();
        };
        let folder = self.folder_at();
        if held.cut {
            self.held = None;
            return held
                .items
                .iter()
                .filter(|item| item.folder != folder)
                .map(|item| Change::Rename(item.path(), files::join(&folder, &item.name)))
                .collect();
        }
        let paths: Vec<String> = held.items.iter().map(Item::path).collect();
        self.copies_into(&paths, &folder)
    }

    /// **The folder the entries at `paths`, of the folder the list shows,
    /// would go into with the pointer at `at`**: the folder under it, the one
    /// the file under it is in, or the one shown below the rows; `None` where
    /// they cannot go -- where they all are already, into one of them, or
    /// over no row of an entry.
    fn drop_into(&self, paths: &[String], at: (f64, f64), input: &Input) -> Option<String> {
        let folder = self.folder_under(at, input)?;
        let into_one = paths.iter().any(|path| files::within(&folder, path));
        let moves = paths
            .iter()
            .any(|path| files::parent(path).unwrap_or_default() != folder);
        (moves && !into_one).then_some(folder)
    }

    /// **The folder under the pointer at `at`**: the folder's row, the one
    /// the file under it is in, or the folder shown below the last row.
    /// `None` over a column's header and off the list.
    fn folder_under(&self, at: (f64, f64), input: &Input) -> Option<String> {
        match self.rows.hit(at, input) {
            Some(Hit::Row(i) | Hit::Disclosure(i) | Hit::Check(i)) => {
                let e = self.entry(i)?;
                Some(if e.dir { e.path() } else { e.folder })
            }
            Some(Hit::Header(_)) => None,
            None if input.rect.contains(at.0, at.1) => Some(self.chooser.path().to_string()),
            None => None,
        }
    }

    /// **What files from outside the folder shown are copied as**, into
    /// `folder`: each under its own name where no entry has it, and else
    /// beside it as a paste names a copy, never two the same.
    fn copies_into(&self, paths: &[String], folder: &str) -> Vec<Change> {
        let mut given: Vec<String> = Vec::new();
        paths
            .iter()
            .map(|path| {
                let name = files::copy_name(files::name(path), |name| {
                    self.chooser.refuses(folder, name).is_some() || given.iter().any(|g| g == name)
                });
                given.push(name.clone());
                Change::Copy(path.clone(), files::join(folder, &name))
            })
            .collect()
    }

    /// **The delete of the entries selected, asked of its owner**:
    /// `"delete" <path>...`. `None` where its owner left the tool out, and
    /// with nothing selected: the folder shown is never what is deleted.
    fn deleting(&self) -> Option<Events> {
        if !self.tools.contains(&Tool::Delete) {
            return None;
        }
        let paths = self.selected_items();
        if paths.is_empty() {
            return None;
        }
        let asked = std::iter::once("delete".to_string())
            .chain(paths.iter().map(Item::path))
            .map(OscType::String)
            .collect();
        Some(Events::none().and_interface(asked))
    }

    /// **A name to be typed in the list**: over the entry selected last, or
    /// in a row of its own for a new folder. One being typed for the same
    /// goes on.
    fn start_naming(&mut self, tool: Tool) -> bool {
        if self.naming.as_ref().is_some_and(|n| n.tool() == tool) {
            return true;
        }
        let size = self.rows.text_size;
        let naming = if tool == Tool::Rename {
            // a rename is of one entry: several are renamed by no tool here
            let Some(entry) = self.lone_entry() else {
                return false;
            };
            Naming::rename(entry, size)
        } else {
            let folder = self.folder_at();
            self.set_open(&folder, true);
            if tool == Tool::NewFile {
                Naming::file(folder, size)
            } else {
                let taken = |name: &str| self.chooser.refuses(&folder, name).is_some();
                Naming::folder(folder.clone(), taken, size)
            }
        };
        self.keeping(|f| f.naming = Some(naming));
        if let Some(i) = self.naming_row() {
            self.rows.reveal(i);
        }
        true
    }

    /// The entry selected when it is the only one.
    fn lone_entry(&self) -> Option<Item> {
        match self.selected_items().as_slice() {
            [one] => Some(one.clone()),
            _ => None,
        }
    }

    /// The row the name is typed in, where the list shows it.
    fn naming_row(&self) -> Option<usize> {
        match &self.naming.as_ref()?.entry {
            None => self.made_row(),
            Some(named) => self
                .chooser
                .shown()
                .iter()
                .position(|s| s.entry.name == named.name && s.folder == named.folder)
                .map(|k| self.row_of(k)),
        }
    }

    /// **Where the name is typed**, in the rows' `rect`, and the list that
    /// cuts it: over the row's name, the text where the name was drawn.
    fn naming_rect(&self, rect: Rect, scale: f32, m: &Metrics) -> Option<(Rect, Rect)> {
        let (cell, list) = self.rows.cell(self.naming_row()?, 0, rect, scale, m)?;
        let x = cell.x + (m.pad - m.field_x).max(0.0);
        Some((
            Rect::new(x, cell.y, (cell.x + cell.w - x).max(0.0), cell.h),
            list,
        ))
    }

    /// The name given up, and the list as it was.
    fn stop_naming(&mut self) {
        self.keeping(|f| f.naming = None);
    }

    /// **The name given**: the change it is for is asked, unless the entry
    /// has it already. One that cannot be given is refused, with its reason
    /// and the field kept to be typed in again; `leaving`, the hand went
    /// elsewhere, so nothing typed changes nothing and a refused name is
    /// given up.
    fn finish_naming(&mut self, leaving: bool) -> Events {
        let Some(naming) = self.naming.as_mut() else {
            return Events::none();
        };
        if naming.same() || (leaving && naming.untouched()) {
            return self.give_up();
        }
        if let Some(why) = self.chooser.refuses(&naming.folder, naming.typed()) {
            naming.field.set_invalid(true);
            let refused = refusal(naming.tool().name(), &why);
            if leaving {
                self.stop_naming();
            }
            return Events::none().and_interface(refused);
        }
        let change = naming.change();
        self.ask(vec![change]);
        self.stop_naming();
        Events::none()
    }

    /// The name given up: a refusal said of it is taken back.
    fn give_up(&mut self) -> Events {
        let events = self.unrefused();
        self.stop_naming();
        events
    }

    /// The refusal of the name typed, taken back: `"unrefused" <tool>`.
    fn unrefused(&mut self) -> Events {
        let Some(n) = self.naming.as_mut() else {
            return Events::none();
        };
        if !n.field.set_invalid(false) {
            return Events::none();
        }
        Events::none().and_interface(vec![
            OscType::String("unrefused".into()),
            OscType::String(n.tool().name().into()),
        ])
    }

    /// **A press on column `column`'s header**: the entries ordered by it,
    /// and the order reported for an owner that keeps it.
    fn sort_by(&mut self, column: usize) -> Events {
        let Some(order) = self.chooser.order().pressed(column) else {
            return Events::none();
        };
        self.keeping(|f| f.order(order));
        Events::none().and_interface(vec![
            OscType::String("sort".into()),
            OscType::Int(order.column() as i32),
            OscType::String(if order.up { "up" } else { "down" }.into()),
        ])
    }

    /// Goes into directory `to`, which is asked for and reported.
    fn go(&mut self, to: String) -> Events {
        self.chooser.go(to.clone());
        self.naming = None;
        self.reselect.clear();
        self.refill();
        Events::none().and_interface(vec![OscType::String("path".into()), OscType::String(to)])
    }

    /// Acts on row `i`: into a directory, up, or the pick of a file.
    fn open(&mut self, i: usize) -> Events {
        match self.entry(i) {
            None if self.up && i == 0 => match self.chooser.up() {
                Some(up) => self.go(up),
                None => Events::none(),
            },
            Some(e) if e.dir && self.chooser.is_tree() => {
                let open = self.rows.is_open(i);
                self.set_open(&e.path(), !open)
            }
            Some(e) if e.dir => self.go(e.path()),
            Some(e) => {
                let path = e.path();
                let picked = if self.rows.multiple {
                    self.selected_files()
                } else {
                    vec![OscType::String(path.clone())]
                };
                Events::value(OscType::String(path)).and_interface(
                    std::iter::once(OscType::String("pick".into()))
                        .chain(picked)
                        .collect(),
                )
            }
            None => Events::none(),
        }
    }

    /// What a selection change reports: the selected file's path as the value,
    /// and every file selected as `"select" path...` -- also choosing one,
    /// since a value bound to a field goes to the field and not to the
    /// owner, which still has to know what is selected (a dialog's rename
    /// and download act on it).
    fn selection(&self) -> Events {
        let events = match self.selected_file().map(OscType::String) {
            Some(value) => Events::value(value),
            None => Events::none(),
        };
        events
            .and_interface(
                std::iter::once(OscType::String("select".into()))
                    .chain(self.selected_files())
                    .collect(),
            )
            .and_interface(self.entries())
    }

    /// **The `"entry"` report**: the entry selected last (empty for none),
    /// then the others selected, in the order they are listed.
    fn entries(&self) -> Vec<OscType> {
        let last = self.selected_entry().unwrap_or_default();
        let others = self
            .selected_items()
            .into_iter()
            .map(|item| item.path())
            .filter(|path| *path != last);
        std::iter::once("entry".to_string())
            .chain(std::iter::once(last.clone()))
            .chain(others)
            .map(OscType::String)
            .collect()
    }
}

impl Files {
    /// **Where the entry dragged would go**, marked: the folder's row, or the
    /// whole list for the folder shown.
    fn draw_drop(&self, d: &mut Draw, rect: Rect, ctx: &Ctx) {
        let Some(into) = self.drop_at.as_ref() else {
            return;
        };
        let (mesh, m, theme) = d.parts();
        let shown = self.chooser.shown();
        let row = shown
            .iter()
            .position(|s| s.entry.dir && s.path() == *into)
            .map(|k| self.row_of(k))
            .and_then(|i| self.rows.cell(i, 0, rect, ctx.scale, m));
        let (at, list) = match row {
            Some((cell, list)) => (Rect::new(list.x, cell.y, list.w, cell.h), list),
            None => (rect, rect),
        };
        let outer = mesh.clip();
        mesh.set_clip(Some(outer.map_or(list, |c| c.intersect(list))));
        crate::host::graphics::controls::drop_place(mesh, at, ctx.scale, theme);
        mesh.set_clip(outer);
    }

    /// **A window verb, as the chooser's tool**: the cut, copy, paste and
    /// delete of what it holds the focus over. `None` for another verb, and
    /// for a tool its owner left out.
    fn tool_of(verb: &str) -> Option<Tool> {
        match verb {
            "cut" => Some(Tool::Cut),
            "copy" => Some(Tool::Copy),
            "paste" => Some(Tool::Paste),
            "delete" => Some(Tool::Delete),
            _ => None,
        }
    }

    /// Why `tool` has nothing to act on now, or `None` when it has.
    fn idle(&self, tool: Tool) -> Option<&'static str> {
        if tool == Tool::Paste {
            self.held.is_none().then_some("nothing is cut or copied")
        } else if tool.on_entry() && self.selected_entry().is_none() {
            Some("nothing is selected")
        } else if tool == Tool::Rename && self.lone_entry().is_none() {
            Some("several entries are selected")
        } else {
            None
        }
    }
}

impl Element for Files {
    fn kept(&self) -> &'static [&'static str] {
        &["sort", "show_hidden"]
    }

    fn set(&mut self, key: &str, v: &Value) -> bool {
        match key {
            "path" => match v.as_str() {
                Some(p) => {
                    self.go(p.to_string());
                    true
                }
                None => false,
            },
            "filter" => {
                self.chooser.set_filter(filter_of(Some(v)));
                self.refill();
                true
            }
            "change" => match Change::read_all(v) {
                Ok(changes) => {
                    self.ask(changes);
                    true
                }
                Err(why) => {
                    crate::host::diag::warn!("files: {why}");
                    false
                }
            },
            "refresh" => {
                self.chooser.refresh();
                true
            }
            "actions" => {
                self.actions = actions_of(v);
                true
            }
            "tools" => {
                self.tools = tools_of(v);
                true
            }
            "tool" => v
                .as_str()
                .and_then(Tool::read)
                .is_some_and(|tool| self.use_tool(tool)),
            "sort" => match Order::read(v) {
                Some(order) => {
                    self.keeping(|f| f.order(order));
                    true
                }
                None => false,
            },
            "show_hidden" => match crate::host::widget::parse::truthy(v) {
                Some(on) => {
                    self.keeping(|f| f.chooser.set_show_hidden(on));
                    true
                }
                None => false,
            },
            "parent" => match crate::host::widget::parse::truthy(v) {
                Some(on) => {
                    self.parent = on;
                    self.refill();
                    true
                }
                None => false,
            },
            "text_size" | "multiple" => self.rows.set(key, v),
            _ => false,
        }
    }

    /// A change asked for is carried out once and kept nowhere, and so are a
    /// tool and a refresh: a window built again from what it was set to must not do it
    /// again.
    fn writes(&self, key: &str) -> bool {
        matches!(key, "change" | "tool" | "refresh")
    }

    fn tip_at(&self, at: (f64, f64), input: &Input) -> Option<PointTip> {
        self.rows.tip(at, &self.placed(input))
    }

    fn draw(&self, d: &mut Draw, ctx: &Ctx) {
        let rect = self.rows_rect(ctx.rect, ctx.scale, ctx.metrics);
        self.rows.draw(
            d,
            &Ctx { rect, ..*ctx },
            self.chooser.placeholder(),
            None,
            None,
        );
        self.draw_drop(d, rect, ctx);
        if let (Some(naming), Some((at, list))) =
            (&self.naming, self.naming_rect(rect, ctx.scale, ctx.metrics))
        {
            naming.field.draw(d, at, Some(list), ctx.scale);
        }
        if let (Some(usage), true) = (self.chooser.usage(), rect.h < ctx.rect.h) {
            let size = self.rows.text_size.at(ctx.metrics, ctx.scale);
            let (mesh, m, theme) = d.parts();
            clausters_gui_draw::font::text_ellipsis_in(
                mesh,
                clausters_gui_draw::font::Family::Ui,
                &usage_text(usage),
                ctx.rect.x + m.pad,
                rect.y + rect.h + m.pad,
                (ctx.rect.w - 2.0 * m.pad).max(0.0),
                size,
                theme.text_dim,
            );
        }
    }

    fn natural(&self, _m: &Metrics, _scale: f32) -> Natural {
        (None, None)
    }

    fn value(&self) -> Option<OscType> {
        self.selected_file().map(OscType::String)
    }

    fn info(&self) -> Vec<(String, Value)> {
        let mut out = vec![
            ("path".into(), Value::from(self.chooser.path())),
            ("sort".into(), self.chooser.order().to_value()),
            (
                "show_hidden".into(),
                Value::from(self.chooser.shows_hidden()),
            ),
        ];
        if let Some(file) = self.selected_file() {
            out.push(("selected".into(), Value::from(file)));
        }
        if self.chooser.is_tree() {
            let open: Vec<&str> = self.chooser.opened().collect();
            out.push(("open".into(), Value::from(open)));
        }
        if let Some(usage) = self.chooser.usage() {
            out.push(("used".into(), Value::from(usage.used)));
            out.push(("quota".into(), Value::from(usage.quota)));
        }
        out
    }

    fn lit_part(&self, at: (f64, f64), input: &Input) -> Option<usize> {
        self.rows.lit(at, &self.placed(input))
    }

    fn hit_area(&self, input: &Input) -> HitArea {
        self.rows.hit_area(&self.placed(input))
    }

    fn bars(&self, input: &Input) -> Vec<crate::host::graphics::controls::ScrollBar> {
        self.rows.bars(input)
    }

    /// The arrow: a press picks a row, or sorts by a column.
    fn pointer(&self, _at: (f64, f64), _input: &Input) -> Option<Pointer> {
        Some(Pointer::Default)
    }

    fn press(&mut self, at: (f64, f64), input: &Input) -> Claim {
        let input = &self.placed(input);
        self.swept = None;
        if self.rows.press_bar(at, input) {
            return Claim::take();
        }
        match self.rows.hit(at, input) {
            Some(Hit::Row(i)) => {
                // a press on an entry of a selection of several keeps it
                // until the release, for a drag to carry them all
                let waits = self.rows.press_keeps(i, input.mods, input.clicks);
                self.pressed = self
                    .entry(i)
                    .filter(|_| input.clicks == 1)
                    .map(|item| Pressed {
                        item,
                        row: i,
                        from: at,
                        waits,
                    });
                if waits {
                    return Claim::take();
                }
                let changed = self.rows.click(i, input.mods, input.clicks);
                if changed.activate.is_some() {
                    self.pressed = None;
                    return Claim::events(self.open(i));
                }
                Claim::events(if changed.selection {
                    self.selection()
                } else {
                    Events::none()
                })
            }
            Some(Hit::Header(c)) => Claim::events(self.sort_by(c)),
            Some(Hit::Disclosure(i) | Hit::Check(i)) => Claim::events(self.open(i)),
            // **a press on no entry starts a marquee** where several are
            // selected, Ctrl adding to what is selected, and else lets the
            // selection go, as in a file explorer
            None if input.rect.contains(at.0, at.1) => {
                let kept = match self.rows.multiple && input.mods.ctrl {
                    true => self.rows.selected.clone(),
                    false => Vec::new(),
                };
                let events = if kept == self.rows.selected {
                    Events::none()
                } else {
                    self.rows.selected = kept.clone();
                    self.selection()
                };
                if !self.rows.multiple {
                    return Claim::events(events);
                }
                self.swept = Some(kept);
                Claim::events(events).marquee()
            }
            None => Claim::take(),
        }
    }

    /// **The entries a marquee over the rows crosses**, with what Ctrl kept
    /// as it started; nothing outside a marquee the chooser started.
    fn select_in(&mut self, from: (f64, f64), to: (f64, f64), input: &Input) -> Swept {
        let Some(mut selected) = self.swept.clone() else {
            return Swept::default();
        };
        let input = &self.placed(input);
        for i in self.rows.rows_in(from, to, input) {
            if self.entry(i).is_some() && !selected.contains(&i) {
                selected.push(i);
            }
        }
        selected.sort_unstable();
        let changed = selected != self.rows.selected;
        if changed {
            self.rows.selected = selected;
            self.marks = true;
        }
        Swept {
            changed,
            band: None,
        }
    }

    /// **What a marquee selected, told** as a press tells it, once it
    /// changed.
    fn take_marks(&mut self) -> Vec<Vec<OscType>> {
        if !std::mem::take(&mut self.marks) {
            return Vec::new();
        }
        self.selection().take_interface()
    }

    fn drag(&mut self, at: (f64, f64), input: &Input) -> Events {
        let input = &self.placed(input);
        // **an entry pressed and dragged is carried**, once the hand has
        // left the slop: the machine holds it from there
        if let Some(pressed) = self.pressed.take() {
            if !Carry::past_slop(pressed.from, at, input.scale) {
                self.pressed = Some(pressed);
                return Events::none();
            }
            // the selection the entry is in, else the entry alone
            let items = if self.rows.selected.contains(&pressed.row) {
                self.selected_items()
            } else {
                vec![pressed.item]
            };
            let Some(first) = items.first() else {
                return Events::none();
            };
            let proxy = Proxy {
                icon: Some(if first.dir { "folder" } else { "file-text" }.into()),
                label: first.name.clone(),
                count: items.len(),
            };
            let paths: Vec<String> = items.iter().map(Item::path).collect();
            return Events::none().and_carry(Carry::new(FILES, serde_json::json!(paths), proxy));
        }
        self.rows.drag_bar(at, input);
        Events::none()
    }

    fn release(&mut self, _at: (f64, f64), _inside: bool, input: &Input) -> Events {
        self.rows.release_bar();
        // a press that kept a selection of several, let go where nothing
        // was dragged, selects its entry alone, as a click does
        match self.pressed.take() {
            Some(Pressed {
                row, waits: true, ..
            }) => {
                let changed = self.rows.click(row, input.mods, 1);
                if changed.selection {
                    self.selection()
                } else {
                    Events::none()
                }
            }
            _ => Events::none(),
        }
    }

    /// **Files and folders of what the list shows**, carried over a folder
    /// they can go into ([`Self::drop_into`]), where the owner left the cut
    /// in; and **files from outside the folder shown**, as many as are
    /// carried, over the folder they would be copied into, where the owner
    /// left the paste in.
    fn carry_over(&mut self, carry: &Carry, at: (f64, f64), input: &Input) -> bool {
        let input = &self.placed(input);
        let paths = carry.strings();
        let root = self.chooser.path();
        let into = if carry.kind != FILES || paths.is_empty() {
            None
        } else if paths.iter().all(|p| files::within(p, root)) {
            self.tools
                .contains(&Tool::Cut)
                .then(|| self.drop_into(&paths, at, input))
                .flatten()
        } else if paths.iter().all(|p| !files::within(p, root)) {
            self.tools
                .contains(&Tool::Paste)
                .then(|| self.folder_under(at, input))
                .flatten()
        } else {
            None
        };
        let taken = into.is_some();
        self.drop_at = into;
        taken
    }

    fn carry_gone(&mut self) {
        self.drop_at = None;
    }

    /// **What is let go over a folder is moved there**, asked as the list's
    /// other moves are, and **what came from outside is copied there**,
    /// beside what is there and never over it.
    fn carry_dropped(&mut self, carry: &Carry, _at: (f64, f64), _input: &Input) -> Events {
        let Some(into) = self.drop_at.take() else {
            return Events::none();
        };
        let paths = carry.strings();
        let changes = if paths.iter().all(|p| files::within(p, self.chooser.path())) {
            // what is in the folder it goes into already stays
            paths
                .iter()
                .filter(|path| files::parent(path).unwrap_or_default() != into)
                .map(|path| Change::Rename(path.clone(), files::join(&into, files::name(path))))
                .collect()
        } else {
            self.copies_into(&paths, &into)
        };
        self.ask(changes);
        Events::none()
    }

    fn accepts_focus(&self) -> bool {
        true
    }

    /// The name typed in the list ([`naming`]).
    fn in_place(&self) -> Option<&dyn InPlaceField> {
        self.naming.as_ref().map(|n| &n.field as &dyn InPlaceField)
    }

    fn in_place_mut(&mut self) -> Option<&mut dyn InPlaceField> {
        self.naming
            .as_mut()
            .map(|n| &mut n.field as &mut dyn InPlaceField)
    }

    /// The change the name is for asked, or refused where it is typed;
    /// `leaving`, nothing typed changes nothing and a refusal gives it up.
    fn in_place_given(&mut self, leaving: bool) -> Events {
        self.finish_naming(leaving)
    }

    fn in_place_left(&mut self) -> Events {
        self.give_up()
    }

    /// Typing again takes a refusal back.
    fn in_place_edited(&mut self) -> Events {
        self.unrefused()
    }

    fn action_state(
        &self,
        verb: &ActionVerb,
        target: ActionTarget,
        _clipboard: &crate::host::clipboard::Clip,
    ) -> Option<ActionState> {
        if verb.name == "select_all" && self.rows.multiple {
            return Some(ActionState::new(verb, target));
        }
        let tool = Self::tool_of(verb.name).filter(|t| self.tools.contains(t))?;
        let mut state = ActionState::new(verb, target);
        if let Some(why) = self.idle(tool) {
            state.refuse(why);
        }
        Some(state)
    }

    /// **The window's cut, copy, paste and delete are its tools** while it
    /// holds the focus.
    fn verb(&mut self, verb: Verb, _input: &mut KeyInput) -> Option<Events> {
        if matches!(verb, Verb::SelectAll) && self.rows.multiple {
            return Some(self.select_all());
        }
        let tool = Self::tool_of(verb.name()).filter(|t| self.tools.contains(t))?;
        if let Some(why) = self.idle(tool) {
            return Some(Events::refused(verb.name(), why));
        }
        if tool == Tool::Delete {
            return self.deleting();
        }
        self.use_tool(tool);
        Some(Events::none())
    }

    /// A pick of its menu ([`Element::context_menu`]).
    fn command(&mut self, name: &str, _input: &mut KeyInput) -> Option<Events> {
        if let Some(action) = name.strip_prefix(ACTION) {
            let file = self.selected_file()?;
            return Some(
                Events::none().and_interface(
                    ["action", action, &file]
                        .map(|s| OscType::String(s.into()))
                        .into(),
                ),
            );
        }
        match Tool::read(name)? {
            Tool::Delete => self.deleting(),
            tool => self.use_tool(tool).then(Events::none),
        }
    }

    fn key(&mut self, key: &Key, input: &mut KeyInput) -> Option<Events> {
        if *key == Key::F(2) && self.use_tool(Tool::Rename) {
            return Some(Events::none());
        }
        let changed = self.rows.key(key, input.mods, input.now_ms)?;
        if let Some((i, open)) = changed.open {
            let path = self.entry(i)?.path();
            return Some(self.set_open(&path, open));
        }
        if let Some(i) = changed.activate {
            return Some(self.open(i));
        }
        Some(if changed.selection {
            self.selection()
        } else {
            Events::none()
        })
    }

    fn wheel(&mut self, _at: (f64, f64), delta: (f64, f64), input: &Input) -> Option<Events> {
        let input = &self.placed(input);
        if !self.rows.scrolls(input) {
            return None;
        }
        // Ctrl and the wheel is the window's text size, never a scroll.
        let Notch::Down(steps) = scroll::notch(delta, input.mods.ctrl, input.mods.shift, false)
        else {
            return None;
        };
        self.rows.wheel(steps, input);
        Some(Events::none())
    }

    fn wants_listing(&mut self) -> Option<Ask> {
        self.chooser.ask()
    }

    fn listed(&mut self, ticket: u64, listing: Result<Listing, String>) -> bool {
        let kept = self.selected_paths();
        let taken = self.chooser.listed(ticket, listing);
        if taken {
            // an entry being renamed that is gone takes its field with it, and
            // so does a folder something was being made in
            if self.naming.is_some() && self.naming_row().is_none() {
                self.naming = None;
            }
            self.refill();
            if self.reselect.is_empty() {
                self.select_paths(&kept);
            } else {
                // what a change made is shown once its folder is listed
                let made = self.reselect.clone();
                self.select_paths(&made);
                if let Some(&i) = self.rows.selected.last() {
                    self.rows.reveal(i);
                }
                if self.chooser.settled() {
                    self.reselect.clear();
                }
            }
        }
        taken
    }

    /// A tree stays on screen while the storage changes; a list is asked for
    /// as it is gone into, and one nobody sees is not read again.
    fn relist(&mut self) {
        if self.chooser.is_tree() {
            self.chooser.refresh();
        }
    }

    /// **What is done to what is under the pointer**, and nothing else
    /// (`docs/app-behavior.md`, "A context menu is its item's"): over an
    /// entry, which it selects and says so, its owner's actions on a file
    /// of their kinds and the tools that act on an entry; over no entry,
    /// the tools that act on the folder shown (a new file or folder, an
    /// upload, a paste). A list with none of them has no menu.
    fn context_menu(&mut self, at: (f64, f64), input: &Input) -> Option<(Vec<Entry>, Events)> {
        let input = &self.placed(input);
        if self.naming.is_some() || (self.actions.is_empty() && self.tools.is_empty()) {
            return None;
        }
        let before = self.rows.selected.clone();
        match self.rows.hit(at, input) {
            Some(Hit::Row(i) | Hit::Disclosure(i) | Hit::Check(i)) => {
                if !self.rows.selected.contains(&i) {
                    self.rows.selected = vec![i];
                }
            }
            // over no entry: what is made is made in the folder shown
            _ => self.rows.selected.clear(),
        }
        let file = self.selected_file();
        let mut menu: Vec<Entry> = self
            .actions
            .iter()
            .filter(|a| {
                file.as_deref()
                    .is_some_and(|f| files::of_kinds(f, &a.filter))
            })
            .filter_map(FileAction::entry)
            .collect();
        if !menu.is_empty() && self.tools.iter().any(|t| t.on_entry()) {
            menu.push(Entry::separator());
        }
        let on_entry = !self.rows.selected.is_empty();
        let tools: Vec<_> = self
            .tools
            .iter()
            .copied()
            .filter(|tool| tool.on_entry() == on_entry)
            .collect();
        menu.extend(tools.into_iter().map(|tool| {
            let entry = Entry::action(tool.label(), tool.name());
            if self.idle(tool).is_none() {
                entry
            } else {
                entry.disabled()
            }
        }));
        let events = if self.rows.selected == before {
            Events::none()
        } else {
            self.selection()
        };
        Some((menu, events))
    }

    fn wants_change(&mut self) -> Option<ChangeAsk> {
        self.chooser.take_change()
    }

    /// **Once a folder is made it is selected, and an entry renamed stays
    /// so**, as the listing after it shows, and so is everything the
    /// changes asked with it made; a delete leaves nothing selected.
    fn changed(&mut self, ask: &ChangeAsk, done: Result<(), &str>) -> Option<Vec<Vec<OscType>>> {
        let relists = ask.change.relists();
        let kept = self.selected_paths();
        let renamed_file = match &ask.change {
            Change::Rename(from, _) => self
                .chooser
                .shown()
                .into_iter()
                .find(|shown| shown.path() == *from)
                .map(|shown| !shown.entry.dir),
            _ => None,
        };
        if !self.chooser.changed(ask.ticket, relists) {
            return None;
        }
        if relists {
            self.reselect = kept;
        }
        if let (Change::Rename(from, to), Ok(())) = (&ask.change, done) {
            self.chooser.renamed(from, to);
        }
        let copied_file = match &ask.change {
            Change::Copy(from, _) => self
                .held
                .iter()
                .flat_map(|h| &h.items)
                .find(|item| item.path() == *from)
                .map(|item| !item.dir),
            _ => None,
        };
        let made = match (&ask.change, done) {
            (Change::MakeFolder(path), Ok(())) => Some((path.as_str(), false)),
            (Change::MakeFile(path), Ok(())) => Some((path.as_str(), true)),
            (Change::Rename(_, to), Ok(())) => Some((to.as_str(), renamed_file.unwrap_or(false))),
            (Change::Copy(_, to), Ok(())) => Some((to.as_str(), copied_file.unwrap_or(false))),
            (Change::Remove(_), Ok(())) => None,
            _ => return Some(Vec::new()),
        };
        if let Some((path, file)) = made {
            // what went into a folder of the tree is shown there
            if let Some(folder) = files::parent(path) {
                self.chooser.set_open(&folder, true);
            }
            self.made.push((path.to_string(), file));
        }
        // a delete selects nothing, and leaves what was made before it
        self.reselect = match self.made.is_empty() {
            true => vec![String::new()],
            false => self.made.iter().map(|(path, _)| path.clone()).collect(),
        };
        let said = |tag: &str| vec![OscType::String(tag.into())];
        let mut select = said("select");
        select.extend(
            self.made
                .iter()
                .filter(|(_, file)| *file)
                .map(|(path, _)| OscType::String(path.clone())),
        );
        // the last made first, as a selection's last is
        let mut entry = said("entry");
        entry.extend(
            self.made
                .iter()
                .rev()
                .map(|(path, _)| OscType::String(path.clone())),
        );
        if self.made.is_empty() {
            entry.push(OscType::String(String::new()));
        }
        let mut reports = vec![select, entry];
        // whoever holds the file by its path hears the one it has now
        if let (Change::Rename(from, to), Ok(())) = (&ask.change, done) {
            let paths = [from, to].map(|p| OscType::String(p.clone()));
            reports.push(said("renamed").into_iter().chain(paths).collect());
        }
        if let (Change::MakeFile(path), Ok(())) = (&ask.change, done) {
            reports.push(vec![
                OscType::String("made".into()),
                OscType::String(path.clone()),
            ]);
        }
        Some(reports)
    }

    fn clone_box(&self) -> Box<dyn Element> {
        Box::new(self.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::widget::element::Mods;
    use crate::host::widget::element::Take;
    use clausters_gui_draw::rect::Rect;

    fn input(m: &Metrics) -> Input<'_> {
        Input {
            metrics: m,
            indent: 0.0,
            rect: Rect::new(0.0, 0.0, 300.0, 300.0),
            scale: 1.0,
            mods: Mods::default(),
            viewport: (400.0, 400.0),
            clicks: 1,
            time: None,
            header: None,
        }
    }

    fn chooser(json: &str) -> Files {
        let props: Map<String, Value> = serde_json::from_str(json).unwrap();
        assert!(build(&props, &[]).is_ok());
        from_props(&props)
    }

    fn listing() -> Listing {
        Listing::ordered(
            "/takes".into(),
            vec![
                DirEntry {
                    name: "old".into(),
                    dir: true,
                    size: 0,
                    modified: None,
                },
                DirEntry {
                    name: "kick.wav".into(),
                    dir: false,
                    size: 2048,
                    modified: None,
                },
                DirEntry {
                    name: "notes.txt".into(),
                    dir: false,
                    size: 10,
                    modified: None,
                },
            ],
        )
    }

    fn on_row(f: &Files, m: &Metrics, k: usize) -> (f64, f64) {
        let g = f.rows.geometry(input(m).rect, 1.0, m);
        let r = g.row(k, 0.0);
        ((r.x + r.w * 0.5) as f64, (r.y + r.h * 0.5) as f64)
    }

    /// A folder of `/work` as the storage has it, its entries by name, a
    /// folder's with a slash.
    fn folder(path: &str, names: &[&str]) -> Listing {
        let entry = |name: &&str| DirEntry {
            name: name.trim_end_matches('/').into(),
            dir: name.ends_with('/'),
            size: 0,
            modified: None,
        };
        Listing::ordered(path.into(), names.iter().map(entry).collect())
    }

    /// Answers every ask with what `storage` has at its path.
    fn serve(f: &mut Files, storage: &[(&str, &[&str])]) {
        while let Some(ask) = f.wants_listing() {
            let names = storage.iter().find(|(path, _)| *path == ask.path);
            let listing = names.map(|(path, names)| folder(path, names));
            assert!(f.listed(ask.ticket, listing.ok_or("gone".into())));
        }
    }

    /// The rows as a reader sees them: a name under its depth.
    fn tree(f: &Files) -> Vec<String> {
        let row = |r: &Row| format!("{}{}", "  ".repeat(r.depth as usize), r.cells[0]);
        f.rows.rows().iter().map(row).collect()
    }

    const WORK: &[(&str, &[&str])] = &[
        ("/work", &["audio/", "synths/", "main.py"]),
        ("/work/audio", &["take.wav"]),
        ("/work/synths", &["pads/", "bass.py"]),
        ("/work/synths/pads", &["warm.py"]),
    ];

    /// **In a tree the folders open in place**: by their mark, a double click
    /// and the arrows, each listed as it opens, and no way up.
    #[test]
    fn a_tree_opens_its_folders_in_place() {
        let m = Metrics::default();
        let mut f = chooser(r#"{"path":"/work","tree":true}"#);
        serve(&mut f, WORK);
        assert_eq!(tree(&f), ["audio", "synths", "main.py"]);
        // a double click opens, and goes nowhere
        let twice = Input {
            clicks: 2,
            ..input(&m)
        };
        f.press(on_row(&f, &m, 1), &twice);
        serve(&mut f, WORK);
        assert_eq!(
            tree(&f),
            ["audio", "synths", "  pads", "  bass.py", "main.py"]
        );
        assert_eq!(f.chooser.path(), "/work");
        assert_eq!(f.selected_entry().as_deref(), Some("/work/synths"));
        // its mark opens the one in it
        let g = f.rows.geometry(input(&m).rect, 1.0, &m);
        let mark = g.disclosure(g.row(2, 0.0), 1, f.rows.text_size.declared(), &m);
        let at = |r: Rect| (f64::from(r.x + r.w * 0.5), f64::from(r.y + r.h * 0.5));
        f.press(at(mark), &input(&m));
        serve(&mut f, WORK);
        assert_eq!(tree(&f)[3], "    warm.py");
        let open = f.info().into_iter().find(|(k, _)| k == "open").unwrap().1;
        assert_eq!(
            open,
            serde_json::json!(["/work/synths", "/work/synths/pads"])
        );
        // and the arrows close it again, what is in it forgotten
        key_in(&mut f, &Key::Left);
        assert_eq!(tree(&f), ["audio", "synths", "main.py"]);
    }

    /// **A tree listed again keeps what is open and selected**, and lets go
    /// of a folder that is gone.
    #[test]
    fn a_tree_listed_again_keeps_what_is_open_and_selected() {
        let mut f = chooser(r#"{"path":"/work","tree":true}"#);
        serve(&mut f, WORK);
        f.set_open("/work/audio", true);
        f.set_open("/work/synths", true);
        serve(&mut f, WORK);
        f.select_paths(&["/work/synths/bass.py".into()]);
        assert!(f.set("refresh", &Value::from(1)));
        assert_eq!(tree(&f).len(), 6, "nothing goes while it is listed");
        serve(
            &mut f,
            &[
                ("/work", &["new.py", "synths/"]),
                ("/work/synths", &["bass.py", "lead.py"]),
            ],
        );
        assert_eq!(tree(&f), ["synths", "  bass.py", "  lead.py", "new.py"]);
        assert_eq!(f.selected_file().as_deref(), Some("/work/synths/bass.py"));
        assert_eq!(f.chooser.opened().collect::<Vec<_>>(), ["/work/synths"]);
    }

    /// **A folder is made in the one selected**, its name typed in its first
    /// row, and a folder renamed stays open.
    #[test]
    fn a_tree_makes_a_folder_in_the_one_selected() {
        let mut f = chooser(r#"{"path":"/work","tree":true,"tools":["new_folder","rename"]}"#);
        serve(&mut f, WORK);
        f.select_paths(&["/work/synths".into()]);
        assert!(f.use_tool(Tool::NewFolder));
        serve(&mut f, WORK);
        assert_eq!(
            tree(&f),
            ["audio", "synths", "  ", "  pads", "  bass.py", "main.py"]
        );
        assert_eq!(f.selected_entry().as_deref(), Some("/work/synths"));
        assert_eq!(
            f.entry(3).map(|e| e.path()),
            Some("/work/synths/pads".into())
        );
        f.finish_naming(false);
        let ask = f.wants_change().expect("asked");
        assert_eq!(
            ask.change,
            Change::MakeFolder("/work/synths/New folder".into())
        );
        f.changed(&ask, Ok(()));
        serve(
            &mut f,
            &[
                ("/work", &["synths/"]),
                ("/work/synths", &["New folder/", "bass.py"]),
            ],
        );
        assert_eq!(
            f.selected_entry().as_deref(),
            Some("/work/synths/New folder")
        );
        // the one it is in, renamed
        let ask = ChangeAsk {
            ticket: 0,
            change: Change::Rename("/work/synths".into(), "/work/voices".into()),
        };
        f.chooser.ask_change(ask.change);
        let ask = f.wants_change().unwrap();
        let said = f.changed(&ask, Ok(())).unwrap();
        let text = |s: &str| OscType::String(s.into());
        assert!(said.contains(&vec![
            text("renamed"),
            text("/work/synths"),
            text("/work/voices")
        ]));
        serve(
            &mut f,
            &[("/work", &["voices/"]), ("/work/voices", &["bass.py"])],
        );
        assert_eq!(tree(&f), ["voices", "  bass.py"]);
    }

    /// **The secondary button selects the entry under it and offers what is
    /// done to it**: its owner's actions on the files of their kinds, and the
    /// tools that act on an entry; over no entry, the folder's tools.
    #[test]
    fn the_menu_over_an_entry_is_of_that_entry() {
        let m = Metrics::default();
        let mut f = chooser(
            r#"{"path":"/work","tree":true,"tools":["new_folder","rename"],
                "actions":[{"label":"Hear","name":"hear","filter":["wav"]}]}"#,
        );
        serve(&mut f, WORK);
        f.set_open("/work/audio", true);
        serve(&mut f, WORK);
        let verbs = |f: &mut Files, at: (f64, f64)| -> Vec<String> {
            let (menu, _) = f.context_menu(at, &input(&m)).expect("a menu");
            menu.iter().filter_map(|e| e.verb.clone()).collect()
        };
        let take = on_row(&f, &m, 1);
        assert_eq!(verbs(&mut f, take), ["action:hear", "rename"]);
        assert_eq!(f.selected_file().as_deref(), Some("/work/audio/take.wav"));
        let mut clipboard = crate::host::clipboard::Clip::default();
        let mut keys = KeyInput {
            mods: Mods::default(),
            clipboard: &mut clipboard,
            cursor: None,
            range: None,
            now_ms: 0.0,
        };
        let picked = f.command("action:hear", &mut keys).unwrap();
        let said = ["action", "hear", "/work/audio/take.wav"].map(|s| OscType::String(s.into()));
        assert_eq!(picked, Events::none().and_interface(said.into()));
        let folder = on_row(&f, &m, 0);
        assert_eq!(verbs(&mut f, folder), ["rename"]);
        // over no entry, what is done to the folder shown, and nothing else
        let below = (20.0, 290.0);
        assert_eq!(verbs(&mut f, below), ["new_folder"]);
    }

    /// **An action may be a submenu of actions**, each reported as an
    /// action is on the file the menu was opened over; one with nothing in
    /// it is left out.
    #[test]
    fn an_action_opens_a_submenu_of_actions() {
        let m = Metrics::default();
        let mut f = chooser(
            r#"{"path":"/work","tree":true,
                "actions":[{"label":"Import into","filter":["wav"],"menu":[
                    {"label":"song","name":"import:7"},
                    {"label":"New Multitrack","name":"import:new"}]},
                  {"label":"Nowhere","filter":["wav"],"menu":[]}]}"#,
        );
        serve(&mut f, WORK);
        f.set_open("/work/audio", true);
        serve(&mut f, WORK);
        let (menu, _) = f
            .context_menu(on_row(&f, &m, 1), &input(&m))
            .expect("a menu");
        assert_eq!(menu.len(), 1, "the empty submenu is left out");
        assert_eq!(menu[0].label, "Import into");
        let inside: Vec<_> = menu[0]
            .submenu()
            .expect("a submenu")
            .iter()
            .filter_map(|e| e.verb.clone())
            .collect();
        assert_eq!(inside, ["action:import:7", "action:import:new"]);
    }

    /// Answers the chooser's ask with `listing`, as a front does.
    fn answer(f: &mut Files, listing: Result<Listing, String>) -> bool {
        let ask = f.wants_listing().expect("an ask");
        f.listed(ask.ticket, listing)
    }

    #[test]
    fn it_asks_once_and_shows_what_the_listing_resolved() {
        let mut f = chooser(r#"{"path":"takes","filter":["wav"]}"#);
        let ask = f.wants_listing().expect("asked");
        assert_eq!(ask.path, "takes");
        assert_eq!(f.wants_listing(), None, "asked once");
        assert!(
            !f.listed(ask.ticket + 1, Ok(listing())),
            "an answer to another ask"
        );
        assert!(f.listed(ask.ticket, Ok(listing())));
        assert_eq!(f.chooser.path(), "/takes");
        let names: Vec<&str> = f.rows.rows().iter().map(|r| r.cells[0].as_str()).collect();
        assert_eq!(
            names,
            vec!["..", "old/", "kick.wav"],
            "filtered, with the way up"
        );
        assert_eq!(f.rows.rows()[2].cells[1], "2.0 kB");
    }

    /// **With `parent` off there is no `..` row**, for an owner that goes
    /// up by a control of its own; a double click on the first row opens
    /// the first entry.
    #[test]
    fn parent_off_leaves_the_way_up_out() {
        let mut f = chooser(r#"{"path":"takes","filter":["wav"],"parent":false}"#);
        let ask = f.wants_listing().expect("asked");
        assert!(f.listed(ask.ticket, Ok(listing())));
        let names: Vec<&str> = f.rows.rows().iter().map(|r| r.cells[0].as_str()).collect();
        assert_eq!(names, vec!["old/", "kick.wav"]);
        assert_eq!(f.entry(0).map(|e| e.name), Some("old".to_string()));
        assert!(f.set("parent", &Value::from(true)));
        assert_eq!(f.rows.rows()[0].cells[0], "..");
    }

    /// **A folder longer than the chooser says so**: a scroll bar down its
    /// edge, which a press on the track moves to and a drag of the thumb
    /// moves with; one that fits has none.
    #[test]
    fn a_long_folder_has_a_scroll_bar_the_hand_drags() {
        let m = Metrics::default();
        let mut f = chooser(r#"{"path":"takes"}"#);
        answer(&mut f, Ok(listing()));
        assert_eq!(f.rows.scrolled(&input(&m)).1, None, "three rows fit");
        let many = (0..60)
            .map(|i| DirEntry {
                name: format!("take{i:02}.wav"),
                dir: false,
                size: 10,
                modified: None,
            })
            .collect();
        let mut f = chooser(r#"{"path":"takes"}"#);
        answer(&mut f, Ok(Listing::ordered("/takes".into(), many)));
        let (scroll, bar) = f.rows.scrolled(&input(&m));
        let (track, thumb) = bar.expect("a bar");
        assert_eq!(scroll, 0.0);
        assert!(thumb.h < track.h && thumb.y == track.y);
        // a press low on the track brings the thumb there and holds it
        let x = f64::from(track.x + track.w * 0.5);
        let low = f64::from(track.y + track.h - 2.0);
        assert!(matches!(f.press((x, low), &input(&m)), Claim::Take(_)));
        let (pressed, _) = f.rows.scrolled(&input(&m));
        assert!(pressed > 0.0, "the list moved down");
        assert_eq!(f.value(), None, "a press on the bar selects nothing");
        // a drag up takes the list back to the top
        f.drag((x, f64::from(track.y) - 400.0), &input(&m));
        assert_eq!(f.rows.scrolled(&input(&m)).0, 0.0);
        f.release((x, 0.0), true, &input(&m));
        f.drag((x, low), &input(&m));
        assert_eq!(
            f.rows.scrolled(&input(&m)).0,
            0.0,
            "let go, it holds no thumb"
        );
    }

    #[test]
    fn a_click_selects_a_file_as_the_value_and_a_double_click_picks_it() {
        let m = Metrics::default();
        let mut f = chooser(r#"{"path":"takes"}"#);
        answer(&mut f, Ok(listing()));
        let e = f.press(on_row(&f, &m, 2), &input(&m));
        let kick = OscType::String("/takes/kick.wav".into());
        // the value, and what is selected for an owner whose value is bound
        assert_eq!(
            e,
            Claim::events(
                Events::value(kick.clone())
                    .and_interface(vec![OscType::String("select".into()), kick.clone()])
                    .and_interface(vec![OscType::String("entry".into()), kick.clone()])
            )
        );
        assert_eq!(f.value(), Some(kick));
        let double = Input {
            clicks: 2,
            ..input(&m)
        };
        let Claim::Take(mut take) = f.press(on_row(&f, &m, 2), &double) else {
            panic!("taken");
        };
        assert_eq!(
            take.events.take_interface(),
            vec![vec![
                OscType::String("pick".into()),
                OscType::String("/takes/kick.wav".into())
            ]]
        );
    }

    #[test]
    fn a_double_click_on_a_directory_goes_into_it_and_up_goes_back() {
        let m = Metrics::default();
        let double = Input {
            clicks: 2,
            ..input(&m)
        };
        let mut f = chooser(r#"{"path":"takes"}"#);
        answer(&mut f, Ok(listing()));
        let Claim::Take(mut take) = f.press(on_row(&f, &m, 1), &double) else {
            panic!("taken");
        };
        assert_eq!(
            take.events.take_interface()[0][1],
            OscType::String("/takes/old".into())
        );
        let ask = f.wants_listing().expect("the directory gone into");
        assert_eq!(ask.path, "/takes/old");
        f.listed(
            ask.ticket,
            Ok(Listing::ordered("/takes/old".into(), Vec::new())),
        );
        f.press(on_row(&f, &m, 0), &double);
        assert_eq!(f.wants_listing().map(|a| a.path).as_deref(), Some("/takes"));
    }

    /// **Navigation while loading**: the way up is there before the listing
    /// is, and the listing of the directory left behind, coming back after,
    /// neither replaces the rows nor selects anything.
    #[test]
    fn climbing_while_a_directory_is_listed_leaves_its_answer_stale() {
        let m = Metrics::default();
        let double = Input {
            clicks: 2,
            ..input(&m)
        };
        let mut f = chooser(r#"{"path":"/takes/old"}"#);
        let slow = f.wants_listing().unwrap();
        assert_eq!(
            f.rows.rows()[0].cells[0],
            "..",
            "the way up, before the listing"
        );
        f.press(on_row(&f, &m, 0), &double);
        let up = f.wants_listing().unwrap();
        assert_eq!(up.path, "/takes");
        assert!(!f.listed(slow.ticket, Ok(listing())), "stale");
        assert_eq!(f.chooser.path(), "/takes");
        assert_eq!(f.rows.rows().len(), 1, "only the way up while it waits");
        assert!(f.listed(up.ticket, Ok(listing())));
        assert_eq!(f.rows.rows().len(), 4);
    }

    /// **A chooser opened again**: its `path` set again reads the directory
    /// afresh, with nothing selected, and an answer to the ask before it is
    /// stale.
    #[test]
    fn setting_the_path_again_reads_it_afresh_with_nothing_selected() {
        let m = Metrics::default();
        let mut f = chooser(r#"{"path":"takes"}"#);
        answer(&mut f, Ok(listing()));
        f.press(on_row(&f, &m, 2), &input(&m));
        assert!(f.value().is_some());
        let before = f.wants_listing();
        assert_eq!(before, None, "nothing asked while nothing moved");
        assert!(f.set("path", &Value::from("/takes")));
        assert_eq!(f.value(), None, "the selection went with the listing");
        let fresh = f.wants_listing().expect("asked afresh");
        assert!(f.listed(fresh.ticket, Ok(listing())));
        assert_eq!(f.value(), None);
    }

    /// **A filter set over the wire is the list it carries**: `/gui_set`
    /// rides a list as its JSON, and taking that text for one extension
    /// let no file through.
    #[test]
    fn a_filter_carried_as_json_is_its_list() {
        let mut f = chooser(r#"{"path":"takes"}"#);
        assert!(f.set("filter", &Value::from(r#"["wav","flac"]"#)));
        assert_eq!(
            filter_of(Some(&Value::from(r#"["wav","flac"]"#))),
            ["wav", "flac"]
        );
        assert_eq!(filter_of(Some(&Value::from("wav"))), ["wav"]);
        assert!(answer(&mut f, Ok(listing())));
        assert!(
            f.chooser.shown().iter().any(|e| !e.entry.dir),
            "a file passes"
        );
    }

    #[test]
    fn a_directory_that_cannot_be_read_says_why() {
        let mut f = chooser(r#"{"path":"/nowhere"}"#);
        assert!(answer(&mut f, Err("/nowhere: not found".into())));
        assert_eq!(f.chooser.placeholder(), Some("/nowhere: not found"));
        assert_eq!(f.rows.rows()[0].cells[0], "..", "the way up is still there");
    }

    /// **A press on a header orders the entries by its column**, the
    /// other way on a second press, the selection kept on its file and the
    /// order reported; a `sort` set gives the order too.
    #[test]
    fn a_header_press_orders_the_entries_and_reports_the_order() {
        let m = Metrics::default();
        let mut f = chooser(r#"{"path":"takes","parent":false}"#);
        answer(&mut f, Ok(listing()));
        let names = |f: &Files| -> Vec<String> {
            f.rows.rows().iter().map(|r| r.cells[0].clone()).collect()
        };
        assert_eq!(names(&f), ["old/", "kick.wav", "notes.txt"]);
        assert_eq!(f.rows.sort, Some((0, true)), "the name's header marked");
        f.rows.click(2, Mods::default(), 1);
        let g = f.rows.geometry(input(&m).rect, 1.0, &m);
        let (x, w) = g.columns[1];
        let at = (
            f64::from(x + w * 0.5),
            f64::from(g.header.y + g.header.h * 0.5),
        );
        let Claim::Take(mut take) = f.press(at, &input(&m)) else {
            panic!("taken");
        };
        assert_eq!(
            take.events.take_interface(),
            vec![vec![
                OscType::String("sort".into()),
                OscType::Int(1),
                OscType::String("down".into())
            ]]
        );
        assert_eq!(
            names(&f),
            ["old/", "kick.wav", "notes.txt"],
            "the largest first"
        );
        assert_eq!(
            f.value(),
            Some(OscType::String("/takes/notes.txt".into())),
            "kept"
        );
        f.press(at, &input(&m));
        assert_eq!(names(&f), ["old/", "notes.txt", "kick.wav"]);
        assert_eq!(f.value(), Some(OscType::String("/takes/notes.txt".into())));
        assert!(f.set("sort", &Value::from(r#"[0,"down"]"#)));
        assert_eq!(names(&f), ["old/", "notes.txt", "kick.wav"]);
        assert_eq!(f.rows.sort, Some((0, false)));
    }

    /// **The hidden entries are shown on asking**, and a date is written
    /// for every entry the storage dated.
    #[test]
    fn hidden_entries_show_on_asking_and_each_entry_has_its_date() {
        let mut f = chooser(r#"{"path":"takes","parent":false}"#);
        let mut l = listing();
        l.entries.push(DirEntry {
            name: ".hum.wav".into(),
            dir: false,
            size: 1,
            modified: Some(crate::host::dates::now() - 60),
        });
        answer(&mut f, Ok(Listing::ordered(l.path, l.entries)));
        assert_eq!(f.rows.rows().len(), 3, "left out");
        assert!(f.set("show_hidden", &Value::from(true)));
        let hum = &f.rows.rows()[1];
        assert_eq!(hum.cells[0], ".hum.wav");
        assert_eq!(
            hum.cells[2].len(),
            5,
            "today, as a time: {:?}",
            hum.cells[2]
        );
        assert_eq!(f.rows.rows()[2].cells[2], "", "an entry with no date");
        let shown = chooser(r#"{"path":"takes","show_hidden":true}"#);
        assert!(shown.chooser.shows_hidden());
    }

    /// **A name typed over the chooser selects the entry it starts**, and
    /// reports it as a click does.
    #[test]
    fn a_name_typed_selects_the_entry_it_starts() {
        let mut f = chooser(r#"{"path":"takes","parent":false}"#);
        answer(&mut f, Ok(listing()));
        let mut clipboard = crate::host::clipboard::Clip::default();
        let mut keys = KeyInput {
            mods: Mods::default(),
            clipboard: &mut clipboard,
            cursor: None,
            range: None,
            now_ms: 0.0,
        };
        let e = f.key(&Key::Char('n'), &mut keys).expect("answered");
        let notes = OscType::String("/takes/notes.txt".into());
        assert_eq!(
            e,
            Events::value(notes.clone())
                .and_interface(vec![OscType::String("select".into()), notes.clone()])
                .and_interface(vec![OscType::String("entry".into()), notes])
        );
    }

    #[test]
    fn the_size_column_holds_the_widest_size_it_writes() {
        let f = chooser(r#"{"path":"takes"}"#);
        let w = f.rows.columns[1].w.unwrap();
        assert!(
            w > clausters_gui_draw::font::width(&size_text(999 << 10), f.rows.text_size.declared())
        );
    }

    #[test]
    fn multiple_selection_reports_all_paths_and_excludes_directories() {
        let mut f = chooser(r#"{"path":"takes","multiple":true}"#);
        answer(&mut f, Ok(listing()));
        f.rows.click(1, Mods::default(), 1);
        f.rows.click(
            2,
            Mods {
                ctrl: true,
                ..Mods::default()
            },
            1,
        );
        f.rows.click(
            3,
            Mods {
                ctrl: true,
                ..Mods::default()
            },
            1,
        );
        let last = || Events::value(OscType::String("/takes/notes.txt".into()));
        assert_eq!(
            f.selection(),
            last()
                .and_interface(vec![
                    OscType::String("select".into()),
                    OscType::String("/takes/kick.wav".into()),
                    OscType::String("/takes/notes.txt".into())
                ])
                .and_interface(vec![
                    OscType::String("entry".into()),
                    OscType::String("/takes/notes.txt".into()),
                    OscType::String("/takes/old".into()),
                    OscType::String("/takes/kick.wav".into())
                ]),
            "the value is the last file, so a bound field follows it, and the \
             entries are every one selected, the last first"
        );
        assert_eq!(
            f.open(3),
            last().and_interface(vec![
                OscType::String("pick".into()),
                OscType::String("/takes/kick.wav".into()),
                OscType::String("/takes/notes.txt".into())
            ])
        );
    }

    /// A chooser over the listing that selects several, its tools `tools`,
    /// with `old`, `kick.wav` and `notes.txt` selected.
    fn several(tools: &str) -> Files {
        let mut f = chooser(&format!(
            r#"{{"path":"/takes","multiple":true,"tools":{tools}}}"#
        ));
        answer(&mut f, Ok(listing()));
        let ctrl = Mods {
            ctrl: true,
            ..Mods::default()
        };
        f.rows.click(1, Mods::default(), 1);
        f.rows.click(2, ctrl, 1);
        f.rows.click(3, ctrl, 1);
        f
    }

    /// What a press claimed reports.
    fn claimed(claim: Claim) -> Events {
        match claim {
            Claim::Take(take) => take.events,
            Claim::Decline => Events::none(),
        }
    }

    /// Every change asked, each answered as done.
    fn all_asked(f: &mut Files) -> Vec<Change> {
        let mut changes = Vec::new();
        while let Some(ask) = f.wants_change() {
            f.changed(&ask, Ok(()));
            changes.push(ask.change);
        }
        changes
    }

    /// **The tools act on every entry selected**, as a file explorer's do:
    /// a delete asked of the owner names them all, a download hands each
    /// over, a copy pasted copies each beside itself. A rename is of one.
    #[test]
    fn a_selection_of_several_is_acted_on_together() {
        let mut f = several(r#"["cut","copy","paste","delete","download","rename"]"#);
        let mut clipboard = crate::host::clipboard::Clip::default();
        let mut keys = KeyInput {
            mods: Mods::default(),
            clipboard: &mut clipboard,
            cursor: None,
            range: None,
            now_ms: 0.0,
        };
        assert_eq!(
            said(f.command("delete", &mut keys)),
            ["delete /takes/old /takes/kick.wav /takes/notes.txt"]
        );
        assert!(f.set("tool", &Value::from("download")));
        assert_eq!(
            all_asked(&mut f),
            ["/takes/old", "/takes/kick.wav", "/takes/notes.txt"]
                .map(|p| Change::Download(p.into()))
        );
        assert!(!f.set("tool", &Value::from("rename")), "a rename is of one");
        assert!(f.naming.is_none());
        assert_eq!(f.idle(Tool::Rename), Some("several entries are selected"));
        // copied and pasted where they are, each beside itself, and all
        // three selected once made
        f.set("tool", &Value::from("copy"));
        f.set("tool", &Value::from("paste"));
        let made = all_asked(&mut f);
        assert_eq!(
            made,
            [
                Change::Copy("/takes/old".into(), "/takes/old copy".into()),
                Change::Copy("/takes/kick.wav".into(), "/takes/kick copy.wav".into()),
                Change::Copy("/takes/notes.txt".into(), "/takes/notes copy.txt".into()),
            ]
        );
        assert_eq!(
            f.reselect,
            [
                "/takes/old copy",
                "/takes/kick copy.wav",
                "/takes/notes copy.txt"
            ]
        );
        // a delete of them selects nothing once it is done
        f.set(
            "change",
            &serde_json::json!([
                {"op": "remove", "path": "/takes/old copy"},
                {"op": "remove", "path": "/takes/kick copy.wav"},
            ]),
        );
        assert_eq!(all_asked(&mut f).len(), 2);
        assert_eq!(f.reselect, [String::new()]);
        // cut into a folder: what is in it already stays
        let mut f = several(r#"["cut","paste"]"#);
        f.set("tool", &Value::from("cut"));
        f.rows.click(1, Mods::default(), 1);
        f.chooser.set_tree(true);
        f.refill();
        f.rows.selected = vec![0];
        f.set("tool", &Value::from("paste"));
        assert_eq!(
            all_asked(&mut f),
            [
                Change::Rename("/takes/old".into(), "/takes/old/old".into()),
                Change::Rename("/takes/kick.wav".into(), "/takes/old/kick.wav".into()),
                Change::Rename("/takes/notes.txt".into(), "/takes/old/notes.txt".into()),
            ],
            "the folder into itself is refused where it is carried out"
        );
    }

    /// **Ctrl+A selects every entry**, and never the way up; **a press on
    /// no entry lets the selection go**, with several or not.
    #[test]
    fn every_entry_is_selected_and_a_press_on_none_lets_go() {
        let m = Metrics::default();
        let mut f = chooser(r#"{"path":"/takes","multiple":true}"#);
        answer(&mut f, Ok(listing()));
        assert!(verb_in(&mut f, Verb::SelectAll).is_some());
        assert_eq!(f.rows.selected, [1, 2, 3]);
        let gone = claimed(f.press((20.0, 290.0), &input(&m)));
        assert!(f.rows.selected.is_empty());
        assert!(said(Some(gone)).contains(&"entry ".to_string()));
        // one at a time, Ctrl+A is the window's
        let mut one = chooser(r#"{"path":"/takes"}"#);
        answer(&mut one, Ok(listing()));
        assert!(verb_in(&mut one, Verb::SelectAll).is_none());
        select(&mut one, 2);
        one.press((20.0, 290.0), &input(&m));
        assert!(one.rows.selected.is_empty());
    }

    /// **A press on no entry sweeps a marquee** where several are
    /// selected: the entries it crosses are selected, told once it changed,
    /// and with Ctrl added to what was.
    #[test]
    fn a_marquee_selects_the_entries_it_crosses() {
        let m = Metrics::default();
        let mut f = chooser(r#"{"path":"/takes","multiple":true}"#);
        answer(&mut f, Ok(listing()));
        let empty = (20.0, 290.0);
        let started = f.press(empty, &input(&m));
        assert!(matches!(started, Claim::Take(Take { marquee: true, .. })));
        let (kick, notes) = (on_row(&f, &m, 2), on_row(&f, &m, 3));
        assert!(f.select_in(empty, notes, &input(&m)).changed);
        assert_eq!(f.rows.selected, [3]);
        assert!(f.select_in(empty, kick, &input(&m)).changed);
        assert_eq!(f.rows.selected, [2, 3], "the way up is never caught");
        assert!(f.take_marks().contains(&vec![
            OscType::String("entry".into()),
            OscType::String("/takes/notes.txt".into()),
            OscType::String("/takes/kick.wav".into()),
        ]));
        assert!(f.take_marks().is_empty(), "told once");
        // Ctrl keeps what was selected
        f.rows.selected = vec![1];
        let ctrl = Input {
            mods: Mods {
                ctrl: true,
                ..Mods::default()
            },
            ..input(&m)
        };
        f.press(empty, &ctrl);
        f.select_in(empty, notes, &ctrl);
        assert_eq!(f.rows.selected, [1, 3]);
        // one at a time, a press there only lets go
        let mut one = chooser(r#"{"path":"/takes"}"#);
        answer(&mut one, Ok(listing()));
        let pressed = one.press(empty, &input(&m));
        assert!(matches!(pressed, Claim::Take(Take { marquee: false, .. })));
        assert!(!one.select_in(empty, notes, &input(&m)).changed);
    }

    /// **A press on an entry of a selection of several keeps it**, so a
    /// drag carries them all, counted beside the first's name; let go where
    /// it was, it selects that entry alone.
    #[test]
    fn a_drag_from_a_selection_carries_it_whole() {
        let m = Metrics::default();
        let mut f = several(r#"["cut"]"#);
        let at = on_row(&f, &m, 2);
        let mut pressed = claimed(f.press(at, &input(&m)));
        assert!(pressed.take_interface().is_empty());
        assert_eq!(f.rows.selected, [1, 2, 3], "kept for a drag");
        let carry = f
            .drag((at.0, at.1 + 40.0), &input(&m))
            .take_carry()
            .expect("carried");
        assert_eq!(
            carry.strings(),
            ["/takes/old", "/takes/kick.wav", "/takes/notes.txt"]
        );
        assert_eq!(carry.proxy.count, 3);
        f.release(at, false, &input(&m));
        assert_eq!(f.rows.selected, [1, 2, 3], "a drag keeps them");
        // onto the folder among them: it would go into itself
        let folder = on_row(&f, &m, 1);
        assert!(!f.carry_over(&carry, folder, &input(&m)));
        // a press let go where it was is a click
        f.press(at, &input(&m));
        let let_go = f.release(at, true, &input(&m));
        assert_eq!(f.rows.selected, [2]);
        assert!(said(Some(let_go)).contains(&"entry /takes/kick.wav".to_string()));
    }

    // ---- a name typed in the list ----

    /// A chooser over the listing, its tools `tools`.
    fn with_tools(tools: &str) -> Files {
        let mut f = chooser(&format!(r#"{{"path":"/takes","tools":{tools}}}"#));
        answer(&mut f, Ok(listing()));
        f
    }

    fn key_in(f: &mut Files, key: &Key) -> Option<Events> {
        let mut clipboard = crate::host::clipboard::Clip::default();
        let mut input = KeyInput {
            mods: Mods::default(),
            clipboard: &mut clipboard,
            cursor: None,
            range: None,
            now_ms: 0.0,
        };
        super::super::in_place::key(f, key, &mut input)
    }

    fn type_in(f: &mut Files, text: &str) {
        for c in text.chars() {
            assert!(key_in(f, &Key::Char(c)).is_some());
        }
    }

    fn select(f: &mut Files, row: usize) {
        let m = Metrics::default();
        f.press(on_row(f, &m, row), &input(&m));
    }

    fn names(f: &Files) -> Vec<String> {
        f.rows.rows().iter().map(|r| r.cells[0].clone()).collect()
    }

    /// What was reported of the hand, one line each.
    fn said(events: Option<Events>) -> Vec<String> {
        events
            .expect("consumed")
            .take_interface()
            .iter()
            .map(|args| {
                args.iter()
                    .map(|a| match a {
                        OscType::String(s) => s.clone(),
                        other => format!("{other:?}"),
                    })
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .collect()
    }

    /// The change asked for, if one was.
    fn asked(f: &mut Files) -> Option<Change> {
        f.wants_change().map(|a| a.change)
    }

    /// **A chooser does the tools its owner enabled**, and none by default.
    #[test]
    fn a_tool_is_the_owner_s_to_enable() {
        let mut f = with_tools("[]");
        select(&mut f, 2);
        for tool in Tool::ALL {
            assert!(!f.set("tool", &Value::from(tool.name())));
        }
        key_in(&mut f, &Key::F(2));
        assert!(f.naming.is_none() && asked(&mut f).is_none());
        // given later, as a set carries a list
        assert!(f.set("tools", &Value::from(r#"["delete","download"]"#)));
        assert!(f.set("tool", &Value::from("download")));
        assert_eq!(
            asked(&mut f),
            Some(Change::Download("/takes/kick.wav".into()))
        );
        select(&mut f, 1);
        assert!(f.set("tool", &Value::from("download")), "a folder, whole");
        assert_eq!(asked(&mut f), Some(Change::Download("/takes/old".into())));
        select(&mut f, 0);
        assert!(
            !f.set("tool", &Value::from("download")),
            "the way up is no entry"
        );
    }

    /// **A delete is asked of the owner and never done**, whichever way it is
    /// asked for: of the entry selected, and with none selected of nothing,
    /// which leaves the folder shown alone.
    #[test]
    fn a_delete_is_asked_of_the_owner_and_never_done() {
        let m = Metrics::default();
        let mut f = with_tools(r#"["new_folder","delete"]"#);
        let mut clipboard = crate::host::clipboard::Clip::default();
        let mut keys = KeyInput {
            mods: Mods::default(),
            clipboard: &mut clipboard,
            cursor: None,
            range: None,
            now_ms: 0.0,
        };
        assert_eq!(f.command("delete", &mut keys), None, "nothing is selected");
        select(&mut f, 0);
        assert_eq!(f.command("delete", &mut keys), None, "nor is the way up");
        for (row, path) in [(2, "/takes/kick.wav"), (1, "/takes/old")] {
            // the menu selects what it is over, and says so
            let at = on_row(&f, &m, row);
            let (_, mut selected) = f.context_menu(at, &input(&m)).expect("a menu");
            assert!(
                selected
                    .take_interface()
                    .contains(&["entry", path].map(|s| OscType::String(s.into())).into())
            );
            let asked_of = said(f.command("delete", &mut keys));
            assert_eq!(asked_of, [format!("delete {path}")]);
            assert!(!f.set("tool", &Value::from("delete")));
            assert_eq!(asked(&mut f), None, "nothing is removed");
        }
        // over no entry the selection goes, and that is said too
        let (_, mut none) = f.context_menu((20.0, 290.0), &input(&m)).expect("a menu");
        assert!(
            none.take_interface()
                .contains(&["entry", ""].map(|s| OscType::String(s.into())).into())
        );
        assert_eq!(f.command("delete", &mut keys), None);
    }

    /// **A rename is typed over the entry**: F2, the stem selected so the
    /// extension stays, Enter; and the entry is selected under its new name.
    #[test]
    fn a_rename_is_typed_over_the_entry_selected() {
        let mut f = with_tools(r#"["rename"]"#);
        key_in(&mut f, &Key::F(2));
        assert!(f.naming.is_none(), "nothing is selected");
        select(&mut f, 2);
        assert!(key_in(&mut f, &Key::F(2)).is_some());
        assert!(f.in_place().is_some(), "a name is open");
        assert_eq!(
            super::super::in_place::selected(&f).as_deref(),
            Some("kick")
        );
        assert_eq!(names(&f)[2], "", "the field draws the name");
        type_in(&mut f, "snare");
        assert_eq!(key_in(&mut f, &Key::Enter), Some(Events::none()));
        assert!(f.in_place().is_none());
        let ask = f.wants_change().expect("asked");
        assert_eq!(
            ask.change,
            Change::Rename("/takes/kick.wav".into(), "/takes/snare.wav".into())
        );
        let moved = f.changed(&ask, Ok(())).expect("taken");
        assert_eq!(moved[0][1], OscType::String("/takes/snare.wav".into()));
        assert_eq!(moved[1][1], OscType::String("/takes/snare.wav".into()));
        let mut after = listing();
        after.entries[1].name = "snare.wav".into();
        answer(&mut f, Ok(after));
        assert_eq!(f.selected_file().as_deref(), Some("/takes/snare.wav"));
        // a folder's whole name is selected
        select(&mut f, 1);
        key_in(&mut f, &Key::F(2));
        assert_eq!(super::super::in_place::selected(&f).as_deref(), Some("old"));
    }

    /// **A new folder has a row of its own**, its name one no entry has;
    /// Escape takes the row away and makes nothing.
    #[test]
    fn a_new_folder_is_named_in_a_row_of_its_own() {
        let mut f = with_tools(r#"["new_folder"]"#);
        select(&mut f, 2);
        assert!(f.set("tool", &Value::from("new_folder")));
        assert_eq!(names(&f), ["..", "", "old/", "kick.wav", "notes.txt"]);
        assert_eq!(
            super::super::in_place::selected(&f).as_deref(),
            Some("New folder")
        );
        assert_eq!(f.selected_file().as_deref(), Some("/takes/kick.wav"));
        key_in(&mut f, &Key::Escape);
        assert_eq!(names(&f), ["..", "old/", "kick.wav", "notes.txt"]);
        assert_eq!(asked(&mut f), None);
        f.set("tool", &Value::from("new_folder"));
        type_in(&mut f, "drums");
        key_in(&mut f, &Key::Enter);
        let ask = f.wants_change().expect("asked");
        assert_eq!(ask.change, Change::MakeFolder("/takes/drums".into()));
        let moved = f.changed(&ask, Ok(())).expect("taken");
        assert_eq!(moved[0].len(), 1, "no file is selected");
        assert_eq!(moved[1][1], OscType::String("/takes/drums".into()));
        let mut after = listing();
        after.entries[0].name = "New folder".into();
        answer(&mut f, Ok(after));
        f.set("tool", &Value::from("new_folder"));
        assert_eq!(
            super::super::in_place::selected(&f).as_deref(),
            Some("New folder 2")
        );
    }

    /// **A name that cannot be given is refused where it is typed**, until
    /// it is typed again.
    #[test]
    fn a_name_taken_is_refused_and_kept_to_be_typed_again() {
        let mut f = with_tools(r#"["rename"]"#);
        select(&mut f, 2);
        key_in(&mut f, &Key::F(2));
        type_in(&mut f, "a/b");
        assert_eq!(
            said(key_in(&mut f, &Key::Enter)),
            ["refused rename A name has no slash in it."]
        );
        assert_eq!(said(key_in(&mut f, &Key::Backspace)), ["unrefused rename"]);
        assert_eq!(asked(&mut f), None);
        f.set("tool", &Value::from("rename"));
        assert_eq!(f.naming.as_ref().unwrap().typed(), "a/.wav", "goes on");
        // the name it has is no change, and one another entry has is refused
        key_in(&mut f, &Key::Escape);
        key_in(&mut f, &Key::F(2));
        assert_eq!(said(key_in(&mut f, &Key::Enter)), [""; 0]);
        assert!(f.naming.is_none() && asked(&mut f).is_none());
        key_in(&mut f, &Key::F(2));
        type_in(&mut f, "notes");
        for key in [Key::End, Key::Backspace, Key::Backspace, Key::Backspace] {
            key_in(&mut f, &key);
        }
        type_in(&mut f, "txt");
        assert_eq!(
            said(key_in(&mut f, &Key::Enter)),
            ["refused rename notes.txt: there is one already."]
        );
    }

    /// **Leaving gives the name typed**, as a press elsewhere in the list
    /// does; with nothing typed, nothing is changed.
    #[test]
    fn leaving_gives_a_name_that_was_typed() {
        let mut f = with_tools(r#"["new_folder", "rename"]"#);
        f.set("tool", &Value::from("new_folder"));
        f.in_place_given(true);
        assert_eq!(asked(&mut f), None);
        assert!(f.naming.is_none());
        f.set("tool", &Value::from("new_folder"));
        key_in(&mut f, &Key::End);
        type_in(&mut f, " b");
        // a press elsewhere on the list gives it, and that is all it does
        // (the host's: `gestures::in_place`)
        f.in_place_given(true);
        assert_eq!(
            asked(&mut f),
            Some(Change::MakeFolder("/takes/New folder b".into()))
        );
        assert_eq!(f.selected_file(), None, "the press only ended the name");
    }

    fn verb_in(f: &mut Files, verb: Verb) -> Option<Events> {
        let mut clipboard = crate::host::clipboard::Clip::default();
        let mut input = KeyInput {
            mods: Mods::default(),
            clipboard: &mut clipboard,
            cursor: None,
            range: None,
            now_ms: 0.0,
        };
        f.verb(verb, &mut input)
    }

    /// **A file is made in the folder selected**, or the one the file
    /// selected is in, its name typed from nothing; made, it is selected,
    /// its folder open, and said to be made.
    #[test]
    fn a_tree_makes_a_file_and_says_it_was_made() {
        let mut f = chooser(r#"{"path":"/work","tree":true,"tools":["new_file"]}"#);
        serve(&mut f, WORK);
        f.set_open("/work/synths", true);
        serve(&mut f, WORK);
        f.select_paths(&["/work/synths/bass.py".into()]);
        assert!(f.use_tool(Tool::NewFile));
        assert_eq!(f.naming.as_ref().unwrap().typed(), "");
        // nothing typed, nothing made
        f.in_place_given(true);
        assert!(f.naming.is_none() && asked(&mut f).is_none());
        f.select_paths(&["/work/synths/bass.py".into()]);
        f.use_tool(Tool::NewFile);
        assert_eq!(
            said(key_in(&mut f, &Key::Enter)),
            ["refused new_file Type a name."]
        );
        type_in(&mut f, "lead.py");
        key_in(&mut f, &Key::Enter);
        let ask = f.wants_change().expect("asked");
        assert_eq!(ask.change, Change::MakeFile("/work/synths/lead.py".into()));
        let reports = f.changed(&ask, Ok(())).expect("taken");
        let path = OscType::String("/work/synths/lead.py".into());
        assert_eq!(reports[0][1], path, "selected, as a file");
        assert!(reports.contains(&vec![OscType::String("made".into()), path]));
    }

    /// **An entry dragged onto a folder is moved there**, a file or a
    /// folder; never into itself or where it is, and not by a press that
    /// barely moved or where the owner left the cut out.
    #[test]
    fn an_entry_dragged_onto_a_folder_moves_there() {
        let m = Metrics::default();
        let mut f = chooser(r#"{"path":"/work","tree":true,"tools":["cut"]}"#);
        serve(&mut f, WORK);
        f.set_open("/work/synths", true);
        serve(&mut f, WORK);
        assert_eq!(
            tree(&f),
            ["audio", "synths", "  pads", "  bass.py", "main.py"]
        );
        // the rows stay where they are: nothing is listed again
        let row: Vec<(f64, f64)> = (0..5).map(|k| on_row(&f, &m, k)).collect();
        // what the machine does with a carry: the press, the drag that
        // starts it, and the list asked about it where it is let go
        let drag = |f: &mut Files, from: usize, to: (f64, f64)| {
            f.press(on_row(f, &m, from), &input(&m));
            let Some(carry) = f.drag(to, &input(&m)).take_carry() else {
                f.release(to, true, &input(&m));
                return (None, None);
            };
            f.release(to, false, &input(&m));
            assert_eq!(carry.kind, "files");
            f.carry_over(&carry, to, &input(&m));
            let over = f.drop_at.clone();
            f.carry_dropped(&carry, to, &input(&m));
            f.carry_gone();
            (over, f.wants_change().map(|a| a.change))
        };
        // a file onto a folder, and onto a file of another folder
        let (over, change) = drag(&mut f, 4, row[0]);
        assert_eq!(over.as_deref(), Some("/work/audio"));
        assert_eq!(
            change,
            Some(Change::Rename(
                "/work/main.py".into(),
                "/work/audio/main.py".into()
            ))
        );
        let (_, change) = drag(&mut f, 4, row[3]);
        assert_eq!(
            change,
            Some(Change::Rename(
                "/work/main.py".into(),
                "/work/synths/main.py".into()
            ))
        );
        // a folder into another, and onto the rows of none: the folder shown
        let (_, change) = drag(&mut f, 2, row[0]);
        assert_eq!(
            change,
            Some(Change::Rename(
                "/work/synths/pads".into(),
                "/work/audio/pads".into()
            ))
        );
        let (_, change) = drag(&mut f, 2, (20.0, 290.0));
        assert_eq!(
            change,
            Some(Change::Rename(
                "/work/synths/pads".into(),
                "/work/pads".into()
            ))
        );
        // into itself, where it is, and a press that barely moved
        for (from, to) in [(1, row[2]), (1, row[1]), (3, row[1])] {
            let (over, change) = drag(&mut f, from, to);
            assert_eq!((over, change), (None, None), "{from}");
        }
        let (x, y) = row[4];
        assert_eq!(drag(&mut f, 4, (x + 2.0, y - 2.0)).1, None);
        // the owner's to enable
        f.set("tools", &Value::from("[]"));
        assert_eq!(drag(&mut f, 4, row[0]).1, None);
        assert!(f.pressed.is_none() && f.drop_at.is_none());
    }

    /// **Files from outside the folder shown are copied into the folder
    /// under the pointer**, all of them, one after the other, a name taken
    /// kept and the copy named beside it; never with the paste left out, and
    /// never a carry of files inside and outside together.
    #[test]
    fn files_from_outside_are_copied_into_the_folder_under_the_pointer() {
        let m = Metrics::default();
        let mut f = chooser(r#"{"path":"/work","tree":true,"tools":["paste"]}"#);
        serve(&mut f, WORK);
        f.set_open("/work/audio", true);
        serve(&mut f, WORK);
        assert_eq!(tree(&f), ["audio", "  take.wav", "synths", "main.py"]);
        let desk = Carry::new(
            "files",
            serde_json::json!(["/desk/take.wav", "/desk/new.wav"]),
            Default::default(),
        );
        // over a file of the folder, the folder it is in
        let to = on_row(&f, &m, 1);
        assert!(f.carry_over(&desk, to, &input(&m)));
        assert_eq!(f.drop_at.as_deref(), Some("/work/audio"));
        f.carry_dropped(&desk, to, &input(&m));
        f.carry_gone();
        let first = f.wants_change().expect("asked");
        assert_eq!(
            first.change,
            Change::Copy("/desk/take.wav".into(), "/work/audio/take copy.wav".into())
        );
        assert!(f.wants_change().is_none(), "one at a time");
        f.changed(&first, Ok(()));
        let second = f.wants_change().expect("the next once answered");
        assert_eq!(
            second.change,
            Change::Copy("/desk/new.wav".into(), "/work/audio/new.wav".into())
        );
        // inside and outside together, and with no paste: refused
        let mixed = Carry::new(
            "files",
            serde_json::json!(["/desk/take.wav", "/work/main.py"]),
            Default::default(),
        );
        assert!(!f.carry_over(&mixed, to, &input(&m)));
        f.set("tools", &Value::from("[]"));
        assert!(!f.carry_over(&desk, to, &input(&m)));
    }

    /// **A cut and a paste move, a copy and a paste copy**, into the folder
    /// selected; a copy beside its original takes a name of its own, and a
    /// cut is pasted once. The window's verbs are the tools.
    #[test]
    fn a_cut_moves_and_a_copy_copies_where_it_is_pasted() {
        let mut f =
            chooser(r#"{"path":"/work","tree":true,"tools":["cut","copy","paste","delete"]}"#);
        serve(&mut f, WORK);
        let clip = crate::host::clipboard::Clip::default();
        let state = |f: &Files, name: &str| {
            let verb = clausters_editing::verbs::find(clausters_editing::verbs::WINDOW, name)
                .expect("a window verb");
            f.action_state(&verb, ActionTarget::Text { widget: 1 }, &clip)
                .expect("the chooser's")
                .enabled
        };
        assert!(!state(&f, "copy") && !state(&f, "paste"));
        assert_eq!(
            verb_in(&mut f, Verb::Paste),
            Some(Events::refused("paste", "nothing is cut or copied"))
        );
        f.select_paths(&["/work/main.py".into()]);
        assert_eq!(verb_in(&mut f, Verb::Copy), Some(Events::none()));
        assert!(state(&f, "paste"));
        verb_in(&mut f, Verb::Paste);
        assert_eq!(
            asked(&mut f),
            Some(Change::Copy(
                "/work/main.py".into(),
                "/work/main copy.py".into()
            ))
        );
        f.select_paths(&["/work/audio".into()]);
        verb_in(&mut f, Verb::Paste);
        assert_eq!(
            asked(&mut f),
            Some(Change::Copy(
                "/work/main.py".into(),
                "/work/audio/main.py".into()
            ))
        );
        // a cut, pasted once
        f.select_paths(&["/work/synths".into()]);
        verb_in(&mut f, Verb::Cut);
        f.select_paths(&["/work/audio".into()]);
        verb_in(&mut f, Verb::Paste);
        assert_eq!(
            asked(&mut f),
            Some(Change::Rename(
                "/work/synths".into(),
                "/work/audio/synths".into()
            ))
        );
        assert!(!state(&f, "paste"));
        // and the delete is asked of the owner
        assert_eq!(said(verb_in(&mut f, Verb::Delete)), ["delete /work/audio"]);
        assert_eq!(asked(&mut f), None);
    }

    /// **No storage takes a folder into itself.**
    #[test]
    fn a_folder_is_not_moved_or_copied_into_itself() {
        let into = |c: Change| c.refused().is_some();
        assert!(into(Change::Rename("/w/a".into(), "/w/a/b/a".into())));
        assert!(into(Change::Copy("/w/a".into(), "/w/a/a".into())));
        assert!(!into(Change::Copy("/w/a".into(), "/w/ab".into())));
        assert!(!into(Change::Rename("/w/a".into(), "/w/a".into())));
    }
}
