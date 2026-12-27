//! **What is in a directory**, for an element that shows one -- the file
//! chooser.
//!
//! The listing is the host's, not a client's: the same chooser lists the disk
//! in a window and the page's own storage (OPFS) in a tab, so neither client
//! implements it. It is asked the way a bulk resource is: an element says which
//! directory it wants listed ([`Element::wants_listing`]), the front lists it --
//! at once natively ([`list_dir`]), asynchronously in a page, where OPFS answers
//! with promises (`host::web::files`) -- and hands the answer back
//! ([`Host::deliver_listing`](super::Host::deliver_listing)). The element never touches a filesystem, so the
//! agnostic core stays free of one.
//!
//! Three things are kept apart here. **Listing** is a service at the
//! platform's edge: the disk adapter ([`list_dir`]) and the page's
//! (`host::web::files`) answer an [`Ask`] and know nothing of who asked.
//! **What a chooser is doing** -- the directory it shows, the ask it waits on,
//! what came back or why nothing did -- is a [`Chooser`], which draws nothing
//! and touches no filesystem. **What a chosen path means** is the
//! application's: the chooser reports paths, and reading or opening them is
//! done by whoever asked for the choice (the audio editor's Open form names
//! them for its client to read).
//!
//! Every ask carries a **ticket**, unique in the process, and an answer is
//! taken only by the ask it belongs to. So a listing that comes back after
//! the chooser went somewhere else -- the hand climbed up while a slow
//! directory was being read, the dialog was cancelled and opened again, the
//! window was drawn again -- replaces nothing, even when it names the same
//! directory as the ask now waiting.
//!
//! **A chooser shows a folder, or a tree of them** ([`Chooser::set_tree`]): in
//! a tree the folders open in place, each listed under an ask of its own when
//! it is opened, and a change of the storage lists the open ones again. What
//! was there stays shown until the new listing arrives.
//!
//! A **path** means what it means to every verb that takes one: a path on the
//! disk natively, a path in the page's storage in a tab, where `/` is the
//! storage's root (`docs/decisions.md`, "A path in a page is its own storage").
//!
//! **What is in the storage is changed here too** ([`Change`]): a new folder,
//! a rename, a delete (which on the disk is a move to the desktop's trash,
//! `host::trash`), and in a page the copies to and from the disk (an upload, a
//! download). A hand asks for one with
//! a chooser's [`Tool`]s, those its owner enabled, or the owner itself (its
//! `change` prop); the front carries it out over the storage it lists -- `std::fs`
//! natively ([`change_disk`]), OPFS in a page -- and the chooser reports
//! `"changed"` with what went wrong, if anything, and lists its directory
//! again. So every file dialog manages the storage it shows with one
//! implementation, whoever built the dialog.
//!
//! [`Element::wants_listing`]: super::widget::Element::wants_listing

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};

pub use clausters_apps::files::{Tool, copy_name, moved, name, of_kinds, within};
use serde_json::Value;

/// One entry of a directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DirEntry {
    pub name: String,
    pub dir: bool,
    /// The size in bytes (`0` for a directory).
    pub size: u64,
    /// When it was last changed, in seconds since the epoch, where the
    /// storage says.
    pub modified: Option<i64>,
}

/// A directory's listing: the path it was resolved to -- absolute on the disk,
/// rooted at `/` in a page -- and everything in it, the hidden entries too,
/// directories first, then by name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listing {
    pub path: String,
    pub entries: Vec<DirEntry>,
    /// **How much of the storage is used**, where the storage says: a page's,
    /// whose origin is given a quota. The disk has no quota of the program's,
    /// so a listing of it carries none.
    pub usage: Option<Usage>,
}

/// **How much of a page's storage is used**, in bytes, of the quota the
/// browser gives its origin.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Usage {
    pub used: u64,
    pub quota: u64,
}

/// **A change to the storage a chooser lists**, asked by its owner: every
/// path as a listing's, absolute on the disk, from `/` in a page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    /// A folder made, with the ones on its way.
    MakeFolder(String),
    /// An empty file made, where nothing has its path.
    MakeFile(String),
    /// A file or a folder given another path: renamed, or moved into another
    /// folder. Nothing that has the path already is replaced, and a folder
    /// never goes into itself.
    Rename(String, String),
    /// A file or a folder copied whole to a path nothing has, never into
    /// itself.
    Copy(String, String),
    /// A file or a folder of the disk moved to the desktop's trash; in a
    /// page, which has none, a file or a folder of its storage removed for
    /// good, with what it holds.
    Remove(String),
    /// Files from the disk copied into this folder of a page's storage, as
    /// the browser asks for them.
    Upload(String),
    /// A folder from the disk copied whole into this one of a page's storage.
    UploadFolder(String),
    /// A file of a page's storage handed to the browser to keep on the disk,
    /// or a folder, as one zip of it.
    Download(String),
}

impl Change {
    /// **The change a `change` prop asks for**: `{"op", "path"}`, with `to`
    /// for a rename and a copy; `op` one of `make_folder`, `make_file`,
    /// `rename`, `copy`, `remove`, `upload`
    /// and `upload_folder` (`path` the folder they go into) and `download`. It rides as the
    /// object or as its string carrier, as `theme` does, OSC having no
    /// structural argument.
    pub fn read(v: &Value) -> Result<Change, String> {
        if let Value::String(json) = v {
            let carried = serde_json::from_str::<Value>(json)
                .map_err(|_| "a change is an object of `op` and its paths".to_string())?;
            return Change::read(&carried);
        }
        let text = |key: &str| {
            v.get(key)
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .ok_or_else(|| format!("a change names its {key}"))
        };
        let op = v.get("op").and_then(Value::as_str).unwrap_or_default();
        Ok(match op {
            "make_folder" => Change::MakeFolder(text("path")?),
            "make_file" => Change::MakeFile(text("path")?),
            "rename" => Change::Rename(text("path")?, text("to")?),
            "copy" => Change::Copy(text("path")?, text("to")?),
            "remove" => Change::Remove(text("path")?),
            "upload" => Change::Upload(text("path")?),
            "upload_folder" => Change::UploadFolder(text("path")?),
            "download" => Change::Download(text("path")?),
            other => return Err(format!("{other:?} is no change of the storage")),
        })
    }

    /// **The changes a `change` prop asks for**, one after the other: one
    /// change ([`Change::read`]), or a list of them, as the object or its
    /// string carrier. A list with one that is no change asks for none.
    pub fn read_all(v: &Value) -> Result<Vec<Change>, String> {
        if let Value::String(json) = v {
            let carried = serde_json::from_str::<Value>(json)
                .map_err(|_| "a change is an object of `op` and its paths".to_string())?;
            return Change::read_all(&carried);
        }
        match v {
            Value::Array(changes) => changes.iter().map(Change::read).collect(),
            one => Change::read(one).map(|change| vec![change]),
        }
    }

    /// Whether the storage is listed again after it: everything but a
    /// download, which changes nothing in it.
    pub fn relists(&self) -> bool {
        !matches!(self, Change::Download(_))
    }

    /// **Why it cannot be carried out on any storage**, before one is
    /// touched: a folder moved or copied into itself.
    pub fn refused(&self) -> Option<String> {
        match self {
            Change::Rename(from, to) | Change::Copy(from, to) if to != from && within(to, from) => {
                Some(format!("{from} does not go into itself"))
            }
            _ => None,
        }
    }
}

/// How many characters of `name` are its stem: all but its last extension,
/// and all of a name that has none (or only starts with a dot).
#[must_use]
pub fn stem_len(name: &str) -> usize {
    match name.rfind('.') {
        Some(dot) if dot > 0 => name[..dot].chars().count(),
        _ => name.chars().count(),
    }
}

/// **A change asked to be carried out**: which, and the ticket its answer
/// must carry back ([`Chooser::changed`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangeAsk {
    pub ticket: u64,
    pub change: Change,
}

/// **Carries `change` out on the disk**, as `std::fs` does it, a delete as
/// the desktop does ([`to_trash`](super::trash::to_trash)). An upload and a
/// download are a page's, whose storage is not the disk. Nothing that is
/// there is written over: a path taken refuses the change.
#[cfg(not(target_arch = "wasm32"))]
pub fn change_disk(change: &Change) -> Result<(), String> {
    use std::fs;
    if let Some(why) = change.refused() {
        return Err(why);
    }
    // a link that leads nowhere is there too, which `exists` denies
    let free = |to: &str| match fs::symlink_metadata(to) {
        Ok(_) => Err(format!("{to}: there is one already")),
        Err(_) => Ok(()),
    };
    let done = match change {
        Change::MakeFolder(path) => fs::create_dir_all(path),
        Change::MakeFile(path) => fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)
            .map(drop),
        Change::Rename(from, to) => {
            free(to)?;
            fs::rename(from, to)
        }
        Change::Copy(from, to) => {
            free(to)?;
            copy_disk(std::path::Path::new(from), std::path::Path::new(to))
        }
        Change::Remove(path) => return super::trash::to_trash(std::path::Path::new(path)),
        Change::Upload(_) | Change::UploadFolder(_) | Change::Download(_) => {
            return Err("the disk is this program's storage: nothing is copied to it".into());
        }
    };
    done.map_err(|e| match change {
        Change::Rename(from, _) | Change::Copy(from, _) => format!("{from}: {e}"),
        Change::MakeFolder(p)
        | Change::MakeFile(p)
        | Change::Remove(p)
        | Change::Upload(p)
        | Change::UploadFolder(p)
        | Change::Download(p) => format!("{p}: {e}"),
    })
}

/// **Copies `from` to `to`, which nothing has**: a file's bytes, a link as
/// a link, a folder and everything in it. A copy that fails midway leaves
/// what it wrote, which is only ever new entries.
#[cfg(not(target_arch = "wasm32"))]
fn copy_disk(from: &std::path::Path, to: &std::path::Path) -> std::io::Result<()> {
    use std::fs;
    let kind = fs::symlink_metadata(from)?.file_type();
    if kind.is_dir() {
        fs::create_dir(to)?;
        for entry in fs::read_dir(from)? {
            let name = entry?.file_name();
            copy_disk(&from.join(&name), &to.join(&name))?;
        }
        Ok(())
    } else if kind.is_symlink() {
        link(&fs::read_link(from)?, to)
    } else {
        // `copy` would replace a file that came to be there meanwhile
        let mut source = fs::File::open(from)?;
        let mut target = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(to)?;
        std::io::copy(&mut source, &mut target)?;
        target.set_permissions(source.metadata()?.permissions())
    }
}

/// A link at `at` to what `target` names.
#[cfg(all(not(target_arch = "wasm32"), unix))]
fn link(target: &std::path::Path, at: &std::path::Path) -> std::io::Result<()> {
    std::os::unix::fs::symlink(target, at)
}

/// A link at `at` to what `target` names, a folder's or a file's as the target
/// is.
#[cfg(windows)]
fn link(target: &std::path::Path, at: &std::path::Path) -> std::io::Result<()> {
    let resolved = at.parent().map_or(target.to_path_buf(), |p| p.join(target));
    if resolved.is_dir() {
        std::os::windows::fs::symlink_dir(target, at)
    } else {
        std::os::windows::fs::symlink_file(target, at)
    }
}

impl Listing {
    /// Puts the entries in the order a chooser shows them first:
    /// directories first, then by name, ignoring case. The hidden ones stay,
    /// for a chooser asked to show them ([`Chooser::set_show_hidden`]).
    pub fn ordered(path: String, mut entries: Vec<DirEntry>) -> Listing {
        Order::default().sort(&mut entries);
        Listing {
            path,
            entries,
            usage: None,
        }
    }
}

/// **What a chooser's entries are ordered by**: a column, and which way.
/// Directories come first whatever the order, as every file dialog keeps
/// them, and entries alike in the column go by name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Order {
    pub by: By,
    /// Smallest first: A to Z, the smallest, the oldest.
    pub up: bool,
}

/// **A column a chooser orders by.**
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum By {
    Name,
    Size,
    Modified,
}

impl Default for Order {
    fn default() -> Self {
        Order {
            by: By::Name,
            up: true,
        }
    }
}

impl Order {
    /// **An order off the wire**: `[column, "up"|"down"]`, the column
    /// counted as the chooser's are (the name, the size, the date), as a
    /// `table`'s `sort` is.
    #[must_use]
    pub fn read(v: &Value) -> Option<Order> {
        let carried;
        let v = match v {
            Value::String(json) => {
                carried = serde_json::from_str::<Value>(json).ok()?;
                &carried
            }
            v => v,
        };
        let a = v.as_array()?;
        let by = match a.first()?.as_u64()? {
            0 => By::Name,
            1 => By::Size,
            2 => By::Modified,
            _ => return None,
        };
        let up = a.get(1).and_then(Value::as_str) != Some("down");
        Some(Order { by, up })
    }

    /// The column it orders by, counted as on the wire.
    #[must_use]
    pub fn column(self) -> usize {
        match self.by {
            By::Name => 0,
            By::Size => 1,
            By::Modified => 2,
        }
    }

    /// **The order a press on column `column`'s header gives**: the other
    /// way on the column ordered by, else that column the way it reads
    /// first -- a name A to Z, a size and a date the largest and newest
    /// first, as a reader looking for the big or the recent one expects.
    #[must_use]
    pub fn pressed(self, column: usize) -> Option<Order> {
        let by = match column {
            0 => By::Name,
            1 => By::Size,
            2 => By::Modified,
            _ => return None,
        };
        Some(if by == self.by {
            Order { by, up: !self.up }
        } else {
            Order {
                by,
                up: by == By::Name,
            }
        })
    }

    /// Wire form: `[column, "up"|"down"]`.
    #[must_use]
    pub fn to_value(self) -> Value {
        Value::from(vec![
            Value::from(self.column()),
            Value::from(if self.up { "up" } else { "down" }),
        ])
    }

    /// Puts `entries` in this order.
    pub fn sort(self, entries: &mut [DirEntry]) {
        entries.sort_by(|a, b| {
            let name = || a.name.to_lowercase().cmp(&b.name.to_lowercase());
            let column = match self.by {
                By::Name => name(),
                By::Size => a.size.cmp(&b.size).then_with(name),
                By::Modified => a.modified.cmp(&b.modified).then_with(name),
            };
            b.dir
                .cmp(&a.dir)
                .then(if self.up { column } else { column.reverse() })
        });
    }
}

/// **Whether an entry is hidden**: its name starts with a dot.
#[must_use]
pub fn hidden(name: &str) -> bool {
    name.starts_with('.')
}

/// **A directory asked to be listed**: which, and the ticket its answer must
/// carry back ([`Chooser::listed`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ask {
    pub ticket: u64,
    pub path: String,
}

/// A ticket no ask has had yet: one counter for the process, so two choosers,
/// or one chooser built again by a redraw, never share one -- and a file an
/// element asks to read takes one from the same counter.
pub(crate) fn ticket() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// **Where a chooser's listing stands.**
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Status {
    /// A directory is to be asked for, and has not been yet.
    Asking,
    /// It was asked for, and the answer is not back.
    Waiting,
    /// The answer is in.
    Listed,
    /// It could not be listed, and this is why.
    Failed(String),
}

/// **One folder a chooser holds**: what it has, and where its listing stands.
#[derive(Debug, Clone)]
struct Folder {
    entries: Vec<DirEntry>,
    status: Status,
    /// The ticket of its ask; only its answer is taken.
    ticket: u64,
}

impl Folder {
    /// A folder to be asked for, nothing known of it.
    fn asking() -> Folder {
        Folder {
            entries: Vec::new(),
            status: Status::Asking,
            ticket: ticket(),
        }
    }

    /// It is asked for again, what it had shown until the answer.
    fn again(&mut self) {
        self.status = Status::Asking;
        self.ticket = ticket();
    }
}

/// **One entry a chooser shows**: what it is, the folder it is in, how deep
/// that is under the one shown, and for a folder of a tree whether it is open.
#[derive(Debug, Clone, Copy)]
pub struct Shown<'a> {
    pub entry: &'a DirEntry,
    pub folder: &'a str,
    pub depth: u32,
    pub open: Option<bool>,
}

impl Shown<'_> {
    /// Its path.
    #[must_use]
    pub fn path(&self) -> String {
        join(self.folder, &self.entry.name)
    }
}

/// **What a file chooser is doing**, apart from how it is drawn: the
/// directory it shows, the extensions it lets through, the ask it waits on
/// and what the last answer held.
#[derive(Debug, Clone)]
pub struct Chooser {
    /// The directory shown -- as asked until its listing arrives, then as the
    /// listing resolved it.
    path: String,
    /// The extensions a file must have to be shown, lowercase and without
    /// the dot; empty shows every file.
    filter: Vec<String>,
    /// What that directory has.
    root: Folder,
    /// Whether the folders in it open in place.
    tree: bool,
    /// The folders open in it, by path.
    open: BTreeMap<String, Folder>,
    /// The storage's use, as the last listing said it.
    usage: Option<Usage>,
    /// A change asked for and not carried out yet.
    change: Option<ChangeAsk>,
    /// The changes asked with it, each asked once the one before is
    /// answered ([`Chooser::ask_changes`]).
    queued: std::collections::VecDeque<Change>,
    /// The ticket of the change being carried out.
    changing: Option<u64>,
    /// Whether the hidden entries are shown.
    show_hidden: bool,
    /// What the entries are ordered by.
    order: Order,
}

impl Chooser {
    /// A chooser over `path`, which it will ask for, showing the files whose
    /// extension is in `filter`.
    pub fn new(path: impl Into<String>, filter: Vec<String>) -> Self {
        Chooser {
            path: path.into(),
            filter: normal_filter(filter),
            root: Folder::asking(),
            tree: false,
            open: BTreeMap::new(),
            usage: None,
            change: None,
            queued: std::collections::VecDeque::new(),
            changing: None,
            show_hidden: false,
            order: Order::default(),
        }
    }

    /// How much of the storage is used, where the storage says.
    pub fn usage(&self) -> Option<Usage> {
        self.usage
    }

    /// **Asks for `change`** of the storage, to be carried out once: a
    /// change asked before it is replaced.
    pub fn ask_change(&mut self, change: Change) {
        self.queued.clear();
        self.change = Some(ChangeAsk {
            ticket: ticket(),
            change,
        });
    }

    /// **Asks for `changes`**, one after the other: each is asked once the
    /// one before is answered, whatever the answer, as a copy of several
    /// files into a folder is. Replaces what was asked before, as
    /// [`Self::ask_change`] does.
    pub fn ask_changes(&mut self, changes: Vec<Change>) {
        let mut changes = std::collections::VecDeque::from(changes);
        let Some(first) = changes.pop_front() else {
            return;
        };
        self.ask_change(first);
        self.queued = changes;
    }

    /// **The change to carry out**, once: asked, it waits for its answer.
    pub fn take_change(&mut self) -> Option<ChangeAsk> {
        let ask = self.change.take()?;
        self.changing = Some(ask.ticket);
        Some(ask)
    }

    /// **The answer to a change**, taken only when it is the one carried
    /// out; what is shown is then listed again where the change moved
    /// something. Answers whether it was taken.
    pub fn changed(&mut self, ticket: u64, relists: bool) -> bool {
        if self.changing != Some(ticket) {
            return false;
        }
        self.changing = None;
        if relists {
            self.refresh();
        }
        if let Some(change) = self.queued.pop_front() {
            self.change = Some(ChangeAsk {
                ticket: self::ticket(),
                change,
            });
        }
        true
    }

    /// **Everything shown is listed again**, and stays as it is until each
    /// answer arrives.
    pub fn refresh(&mut self) {
        self.root.again();
        self.open.values_mut().for_each(Folder::again);
    }

    /// **The folders open in place**, or not: a tree, or the one directory.
    pub fn set_tree(&mut self, tree: bool) {
        self.tree = tree;
        self.open.clear();
    }

    /// Whether the folders open in place.
    pub fn is_tree(&self) -> bool {
        self.tree
    }

    /// **Folder `path` of the tree is opened**, and asked for, or closed, which
    /// forgets what it had.
    pub fn set_open(&mut self, path: &str, open: bool) {
        if !self.tree || path == self.path {
        } else if open {
            self.open
                .entry(path.to_string())
                .or_insert_with(Folder::asking);
        } else {
            self.open.remove(path);
        }
    }

    /// The folders open in the tree, by path.
    pub fn opened(&self) -> impl Iterator<Item = &str> {
        self.open.keys().map(String::as_str)
    }

    /// **`from` given the path `to`**: what is open in it stays open.
    pub fn renamed(&mut self, from: &str, to: &str) {
        self.open = std::mem::take(&mut self.open)
            .into_iter()
            .map(|(path, folder)| (moved(&path, from, to).unwrap_or(path), folder))
            .collect();
    }

    /// What folder `path` has, where the chooser holds it.
    fn folder(&self, path: &str) -> Option<&Folder> {
        if path == self.path {
            Some(&self.root)
        } else {
            self.open.get(path)
        }
    }

    /// **Why `name` cannot be given to an entry of `folder`**, or `None` when
    /// it can: it is no name, or an entry has it, whether it is shown or not.
    #[must_use]
    pub fn refuses(&self, folder: &str, name: &str) -> Option<String> {
        if name.is_empty() {
            Some("Type a name.".into())
        } else if name.contains(['/', '\\']) {
            Some("A name has no slash in it.".into())
        } else if name == "." || name == ".." {
            Some(format!("{name} is no name."))
        } else if self
            .folder(folder)
            .is_some_and(|f| f.entries.iter().any(|e| e.name == name))
        {
            Some(format!("{name}: there is one already."))
        } else {
            None
        }
    }

    /// The directory shown.
    pub fn path(&self) -> &str {
        &self.path
    }

    /// Where its listing stands.
    pub fn status(&self) -> &Status {
        &self.root.status
    }

    /// Whether every folder it holds was listed, or could not be.
    pub fn settled(&self) -> bool {
        std::iter::once(&self.root)
            .chain(self.open.values())
            .all(|f| matches!(f.status, Status::Listed | Status::Failed(_)))
    }

    /// Shows the hidden entries, or leaves them out, from now on.
    pub fn set_show_hidden(&mut self, on: bool) {
        self.show_hidden = on;
    }

    /// Whether the hidden entries are shown.
    pub fn shows_hidden(&self) -> bool {
        self.show_hidden
    }

    /// **Orders the entries by `order`**, from now on.
    pub fn set_order(&mut self, order: Order) {
        self.order = order;
        order.sort(&mut self.root.entries);
        for folder in self.open.values_mut() {
            order.sort(&mut folder.entries);
        }
    }

    /// What the entries are ordered by.
    pub fn order(&self) -> Order {
        self.order
    }

    /// Lets through the files whose extension is in `filter`, from now on.
    pub fn set_filter(&mut self, filter: Vec<String>) {
        self.filter = normal_filter(filter);
    }

    /// **Goes to directory `to`**: what the last one held is gone, and `to` is
    /// asked for under a new ticket -- also when it is the directory shown,
    /// which is how a chooser opened again reads it afresh.
    pub fn go(&mut self, to: impl Into<String>) {
        self.path = to.into();
        self.root = Folder::asking();
        self.open.clear();
    }

    /// **A directory to list**, once each: asked, it waits for its answer.
    pub fn ask(&mut self) -> Option<Ask> {
        let (path, folder) = std::iter::once((&self.path, &mut self.root))
            .chain(self.open.iter_mut())
            .find(|(_, f)| f.status == Status::Asking)?;
        folder.status = Status::Waiting;
        Some(Ask {
            ticket: folder.ticket,
            path: path.clone(),
        })
    }

    /// **An answer**, taken only when it is one the chooser waits on --
    /// whatever directory it names. Answers whether it was taken.
    ///
    /// The directory shown is called from then on as the listing resolved it;
    /// one open in a tree keeps the path it has there, since a link to a
    /// folder is listed from somewhere else.
    pub fn listed(&mut self, ticket: u64, listing: Result<Listing, String>) -> bool {
        let waits = |f: &Folder| f.status == Status::Waiting && f.ticket == ticket;
        let order = self.order;
        let (at, folder) = if waits(&self.root) {
            (None, &mut self.root)
        } else if let Some((path, folder)) = self.open.iter_mut().find(|(_, f)| waits(f)) {
            (Some(path.clone()), folder)
        } else {
            return false;
        };
        match listing {
            Ok(Listing {
                path,
                entries,
                usage,
            }) => {
                folder.entries = entries;
                order.sort(&mut folder.entries);
                folder.status = Status::Listed;
                self.usage = usage;
                if at.is_none() {
                    self.path = path;
                }
            }
            Err(why) => {
                folder.entries.clear();
                folder.status = Status::Failed(why);
            }
        }
        self.forget_gone(&at.unwrap_or_else(|| self.path.clone()));
        true
    }

    /// The folders open under `folder` that it no longer has.
    fn forget_gone(&mut self, folder: &str) {
        let Some(here) = self.folder(folder) else {
            return;
        };
        let gone: Vec<String> = self
            .open
            .keys()
            .filter(|path| parent(path).as_deref() == Some(folder))
            .filter(|path| !here.entries.iter().any(|e| e.dir && e.name == name(path)))
            .cloned()
            .collect();
        for gone in gone {
            self.open.retain(|path, _| moved(path, &gone, "").is_none());
        }
    }

    /// The directory above the one shown, where there is one. A path still as
    /// asked (`.`) has none until its listing resolves it.
    pub fn up(&self) -> Option<String> {
        parent(&self.path)
    }

    /// The entries shown, in its order: every directory, and the files the
    /// filter lets through; the hidden ones only when it shows them. In a tree
    /// what an open folder has follows it.
    pub fn shown(&self) -> Vec<Shown<'_>> {
        let mut out = Vec::with_capacity(self.root.entries.len());
        self.show(&self.path, &self.root, 0, &mut out);
        out
    }

    /// What is shown of `folder`, at `path`, and of the ones open in it.
    fn show<'a>(&'a self, path: &'a str, folder: &'a Folder, depth: u32, out: &mut Vec<Shown<'a>>) {
        for entry in self.passing(&folder.entries) {
            let open =
                (self.tree && entry.dir).then(|| self.open.get_key_value(&join(path, &entry.name)));
            out.push(Shown {
                entry,
                folder: path,
                depth,
                open: open.map(|o| o.is_some()),
            });
            if let Some(Some((path, folder))) = open {
                self.show(path, folder, depth + 1, out);
            }
        }
    }

    /// The ones of `entries` it shows.
    fn passing<'a>(&'a self, entries: &'a [DirEntry]) -> impl Iterator<Item = &'a DirEntry> {
        entries
            .iter()
            .filter(|e| self.show_hidden || !hidden(&e.name))
            .filter(|e| e.dir || of_kinds(&e.name, &self.filter))
    }

    /// What is drawn where no entry is: the wait, the reason, or that the
    /// directory holds nothing to show.
    pub fn placeholder(&self) -> Option<&str> {
        match &self.root.status {
            Status::Failed(why) => Some(why),
            _ if self.passing(&self.root.entries).next().is_some() => None,
            Status::Asking | Status::Waiting => Some("listing..."),
            // a folder chooser over files, or a kind the folder has none of
            Status::Listed if !self.root.entries.is_empty() => Some("(nothing of this kind)"),
            Status::Listed => Some("(empty)"),
        }
    }
}

/// Extensions as a filter compares them: lowercase, without the dot, and no
/// empty one.
pub(crate) fn normal_filter(filter: Vec<String>) -> Vec<String> {
    filter
        .into_iter()
        .map(|e| e.trim_start_matches('.').to_lowercase())
        .filter(|e| !e.is_empty())
        .collect()
}

/// **The extensions a `filter` names**: a list, or one extension alone --
/// and a list rides `/gui_set` as its JSON, OSC having no list argument, so
/// a string that is a JSON list is that list.
pub(crate) fn filter_of(v: Option<&Value>) -> Vec<String> {
    match v {
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_string)
            .collect(),
        Some(Value::String(one)) => match serde_json::from_str::<Value>(one) {
            Ok(list @ Value::Array(_)) => filter_of(Some(&list)),
            _ => vec![one.clone()],
        },
        _ => Vec::new(),
    }
}

/// The directory `path` is in, lexically: `None` at a root.
pub fn parent(path: &str) -> Option<String> {
    let trimmed = path.trim_end_matches(['/', '\\']);
    if trimmed.is_empty() {
        return None; // "/" is a root
    }
    let cut = trimmed.rfind(['/', '\\'])?;
    Some(if cut == 0 {
        "/".to_string()
    } else {
        trimmed[..cut].to_string()
    })
}

/// `name` inside directory `path`.
pub fn join(path: &str, name: &str) -> String {
    if path.ends_with('/') || path.ends_with('\\') {
        format!("{path}{name}")
    } else {
        format!("{path}/{name}")
    }
}

/// Lists `path` on the disk, resolving it to an absolute path first.
#[cfg(not(target_arch = "wasm32"))]
pub fn list_dir(path: &str) -> Result<Listing, String> {
    let resolved = std::fs::canonicalize(path).map_err(|e| format!("{path}: {e}"))?;
    let read = std::fs::read_dir(&resolved).map_err(|e| format!("{path}: {e}"))?;
    let entries = read
        .filter_map(Result::ok)
        .filter_map(|e| {
            // the entry a link names, as a dialog shows it: a link to a
            // folder is a folder to go into
            let meta = std::fs::metadata(e.path()).or_else(|_| e.metadata()).ok()?;
            Some(DirEntry {
                name: e.file_name().to_string_lossy().into_owned(),
                dir: meta.is_dir(),
                size: if meta.is_dir() { 0 } else { meta.len() },
                modified: meta
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .and_then(|d| i64::try_from(d.as_secs()).ok()),
            })
        })
        .collect();
    Ok(Listing::ordered(
        resolved.to_string_lossy().into_owned(),
        entries,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(name: &str, dir: bool) -> DirEntry {
        DirEntry {
            name: name.into(),
            dir,
            size: 0,
            modified: None,
        }
    }

    #[test]
    fn a_listing_puts_directories_first_and_keeps_the_hidden_entries() {
        let l = Listing::ordered(
            "/x".into(),
            vec![
                entry("b.wav", false),
                entry("Zeta", true),
                entry(".git", true),
                entry("a.wav", false),
                entry("alpha", true),
            ],
        );
        let names: Vec<&str> = l.entries.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, vec![".git", "alpha", "Zeta", "a.wav", "b.wav"]);
    }

    fn dated(name: &str, size: u64, modified: i64) -> DirEntry {
        DirEntry {
            name: name.into(),
            dir: false,
            size,
            modified: Some(modified),
        }
    }

    /// **A chooser shows the hidden entries only when asked**, and orders
    /// what it shows by a column either way, its directories first.
    #[test]
    fn a_chooser_orders_by_a_column_and_shows_hidden_entries_when_asked() {
        let mut c = Chooser::new("/takes", Vec::new());
        let ask = c.ask().unwrap();
        let listing = Listing::ordered(
            "/takes".into(),
            vec![
                dated("b.wav", 30, 300),
                dated("a.wav", 10, 200),
                dated(".hum.wav", 20, 100),
                entry("old", true),
                entry(".cache", true),
            ],
        );
        assert!(c.listed(ask.ticket, Ok(listing)));
        let names = |c: &Chooser| -> Vec<String> {
            c.shown().iter().map(|e| e.entry.name.clone()).collect()
        };
        assert_eq!(names(&c), ["old", "a.wav", "b.wav"]);
        c.set_show_hidden(true);
        assert_eq!(names(&c), [".cache", "old", ".hum.wav", "a.wav", "b.wav"]);
        let biggest = Order::default().pressed(1).unwrap();
        assert_eq!(
            biggest,
            Order {
                by: By::Size,
                up: false
            },
            "largest first"
        );
        c.set_order(biggest);
        assert_eq!(names(&c), ["old", ".cache", "b.wav", ".hum.wav", "a.wav"]);
        c.set_order(biggest.pressed(1).unwrap());
        assert_eq!(names(&c), [".cache", "old", "a.wav", ".hum.wav", "b.wav"]);
        c.set_order(Order::read(&Value::from(r#"[2,"up"]"#)).unwrap());
        assert_eq!(
            names(&c),
            [".cache", "old", ".hum.wav", "a.wav", "b.wav"],
            "oldest first"
        );
        // a listing that comes after is put in the order chosen
        c.go("/takes");
        let ask = c.ask().unwrap();
        c.listed(
            ask.ticket,
            Ok(Listing::ordered(
                "/takes".into(),
                vec![dated("z.wav", 1, 1), dated("y.wav", 1, 9)],
            )),
        );
        assert_eq!(names(&c), ["z.wav", "y.wav"]);
        assert_eq!(
            Order::read(&serde_json::json!([3, "up"])),
            None,
            "no fourth column"
        );
    }

    #[test]
    fn a_path_walks_up_to_its_root_and_down_by_a_name() {
        assert_eq!(parent("/home/user").as_deref(), Some("/home"));
        assert_eq!(parent("/home").as_deref(), Some("/"));
        assert_eq!(parent("/"), None);
        assert_eq!(join("/", "a"), "/a");
        assert_eq!(join("/a", "b.wav"), "/a/b.wav");
    }

    fn takes() -> Listing {
        Listing::ordered(
            "/takes".into(),
            vec![
                entry("old", true),
                entry("kick.wav", false),
                entry("notes.txt", false),
            ],
        )
    }

    #[test]
    fn a_chooser_asks_once_and_takes_only_the_answer_to_its_ask() {
        let mut c = Chooser::new("takes", vec![".WAV".into()]);
        assert_eq!(c.placeholder(), Some("listing..."));
        let ask = c.ask().expect("asked");
        assert_eq!(ask.path, "takes");
        assert_eq!(c.ask(), None, "asked once");
        assert!(
            !c.listed(ask.ticket + 1, Ok(takes())),
            "another ask's answer"
        );
        assert_eq!(c.status(), &Status::Waiting);
        assert!(c.listed(ask.ticket, Ok(takes())));
        assert_eq!(c.path(), "/takes", "as the listing resolved it");
        let names: Vec<&str> = c.shown().iter().map(|e| e.entry.name.as_str()).collect();
        assert_eq!(
            names,
            vec!["old", "kick.wav"],
            "the filter lets wav through"
        );
        assert!(!c.listed(ask.ticket, Ok(takes())), "taken once");
    }

    /// **Navigation while loading**: the hand leaves a directory before its
    /// listing is back, and comes back to it; the first answer is stale even
    /// though it names the directory now asked for.
    #[test]
    fn a_listing_that_comes_back_late_replaces_nothing() {
        let mut c = Chooser::new("/takes", Vec::new());
        let first = c.ask().unwrap();
        c.go(c.up().unwrap());
        let up = c.ask().unwrap();
        c.go("/takes");
        let again = c.ask().unwrap();
        assert_eq!(first.path, again.path);
        assert!(
            !c.listed(first.ticket, Ok(takes())),
            "late, for the same path"
        );
        assert!(!c.listed(up.ticket, Ok(Listing::ordered("/".into(), Vec::new()))));
        assert_eq!(c.status(), &Status::Waiting);
        assert!(c.listed(again.ticket, Ok(takes())));
        assert_eq!(c.shown().len(), 3);
    }

    #[test]
    fn a_chooser_that_cannot_list_says_why_and_keeps_its_way_up() {
        let mut c = Chooser::new("/nowhere/deep", Vec::new());
        let ask = c.ask().unwrap();
        assert!(c.listed(ask.ticket, Err("/nowhere/deep: not found".into())));
        assert_eq!(c.placeholder(), Some("/nowhere/deep: not found"));
        assert_eq!(c.up().as_deref(), Some("/nowhere"));
        c.go("/takes");
        assert_eq!(
            c.placeholder(),
            Some("listing..."),
            "the error went with it"
        );
    }

    #[test]
    fn going_to_the_directory_shown_reads_it_again() {
        let mut c = Chooser::new("/takes", Vec::new());
        let ask = c.ask().unwrap();
        c.listed(ask.ticket, Ok(takes()));
        c.go("/takes");
        assert!(c.shown().is_empty(), "what it held is gone");
        let fresh = c.ask().unwrap();
        assert_ne!(fresh.ticket, ask.ticket);
    }

    /// **A rename takes no other entry's place**, a link that leads nowhere
    /// among them.
    #[cfg(unix)]
    #[test]
    fn a_rename_on_the_disk_replaces_nothing() {
        let dir = std::env::temp_dir().join(format!("clausters-change-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        std::fs::write(dir.join("a.wav"), b"a").unwrap();
        std::fs::write(dir.join("b.wav"), b"b").unwrap();
        std::os::unix::fs::symlink(dir.join("nowhere"), dir.join("link")).unwrap();
        let at = |name: &str| dir.join(name).to_string_lossy().into_owned();
        for taken in ["b.wav", "sub", "link"] {
            let refused = change_disk(&Change::Rename(at("a.wav"), at(taken)));
            assert!(refused.unwrap_err().contains("already"), "{taken}");
        }
        assert_eq!(std::fs::read(dir.join("b.wav")).unwrap(), b"b");
        assert!(std::fs::read_link(dir.join("link")).is_ok() && dir.join("a.wav").exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// **A file made or a copy writes over nothing**, and a folder is copied
    /// whole, its links as links, never into itself.
    #[cfg(unix)]
    #[test]
    fn a_file_made_or_copied_on_the_disk_replaces_nothing() {
        let dir = std::env::temp_dir().join(format!("clausters-copy-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("a/in")).unwrap();
        std::fs::write(dir.join("a/in/x.py"), b"x").unwrap();
        std::os::unix::fs::symlink("in/x.py", dir.join("a/link")).unwrap();
        std::fs::write(dir.join("b.py"), b"b").unwrap();
        let at = |name: &str| dir.join(name).to_string_lossy().into_owned();
        assert!(change_disk(&Change::MakeFile(at("b.py"))).is_err());
        assert_eq!(std::fs::read(dir.join("b.py")).unwrap(), b"b");
        change_disk(&Change::MakeFile(at("new.py"))).unwrap();
        assert_eq!(std::fs::read(dir.join("new.py")).unwrap(), b"");
        assert!(change_disk(&Change::Copy(at("new.py"), at("b.py"))).is_err());
        assert_eq!(std::fs::read(dir.join("b.py")).unwrap(), b"b");
        change_disk(&Change::Copy(at("a"), at("c"))).unwrap();
        assert_eq!(std::fs::read(dir.join("c/in/x.py")).unwrap(), b"x");
        assert_eq!(
            std::fs::read_link(dir.join("c/link")).unwrap(),
            std::path::Path::new("in/x.py")
        );
        let refused = change_disk(&Change::Copy(at("a"), at("a/in/a")));
        assert!(refused.unwrap_err().contains("itself"));
        assert!(!dir.join("a/in/a").exists());
        let refused = change_disk(&Change::Rename(at("a"), at("a/in/a")));
        assert!(refused.unwrap_err().contains("itself"));
        change_disk(&Change::Rename(at("b.py"), at("a/in/b.py"))).unwrap();
        assert_eq!(std::fs::read(dir.join("a/in/b.py")).unwrap(), b"b");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn the_disk_is_listed_from_an_absolute_path() {
        let dir = std::env::temp_dir().join(format!("clausters-files-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        std::fs::write(dir.join("take.wav"), [0u8; 12]).unwrap();
        let l = list_dir(dir.to_str().unwrap()).unwrap();
        assert!(l.path.starts_with('/') || l.path.contains(':'));
        assert_eq!(
            (l.entries[0].name.as_str(), l.entries[0].dir),
            ("sub", true)
        );
        assert_eq!(l.entries[1].size, 12);
        let changed = l.entries[1].modified.expect("the disk says when");
        assert!((changed - crate::host::dates::now()).abs() < 3600);
        assert!(list_dir(dir.join("nothing").to_str().unwrap()).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
