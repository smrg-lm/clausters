//! **What is in a directory**, for an element that shows one -- the file
//! chooser.
//!
//! The listing is the host's, not a client's: the same chooser lists the disk
//! in a window and the page's own storage (OPFS) in a tab, so neither client
//! implements it. It is asked the way a bulk resource is: an element says which
//! directory it wants listed ([`Element::wants_listing`]), the front lists it --
//! at once natively ([`list_dir`]), asynchronously in a page, where OPFS answers
//! with promises (`host::web::files`) -- and hands the answer back
//! ([`Host::deliver_listing`]). The element never touches a filesystem, so the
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
//! A **path** means what it means to every verb that takes one: a path on the
//! disk natively, a path in the page's storage in a tab, where `/` is the
//! storage's root (`docs/decisions.md`, "A path in a page is its own storage").
//!
//! **What is in the storage is changed here too** ([`Change`]): a new folder,
//! a rename, a delete, and in a page the copies to and from the disk (an
//! upload, a download). The owner asks a chooser for one (its `change`
//! prop), the front carries it out over the storage it lists -- `std::fs`
//! natively ([`change_disk`]), OPFS in a page -- and the chooser reports
//! `"changed"` with what went wrong, if anything, and lists its directory
//! again. So every file dialog manages the storage it shows with one
//! implementation, whoever built the dialog.
//!
//! [`Element::wants_listing`]: super::widget::Element::wants_listing

use std::sync::atomic::{AtomicU64, Ordering};

use serde_json::Value;

use super::Host;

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
    /// A file or a folder given another path.
    Rename(String, String),
    /// A file, or a folder and everything in it, removed.
    Remove(String),
    /// Files from the disk copied into this folder of a page's storage, as
    /// the browser asks for them.
    Upload(String),
    /// A file of a page's storage handed to the browser to keep on the disk.
    Download(String),
}

impl Change {
    /// **The change a `change` prop asks for**: `{"op", "path"}`, with `to`
    /// for a rename; `op` one of `make_folder`, `rename`, `remove`, `upload`
    /// (`path` the folder the files go into) and `download`. It rides as the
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
            "rename" => Change::Rename(text("path")?, text("to")?),
            "remove" => Change::Remove(text("path")?),
            "upload" => Change::Upload(text("path")?),
            "download" => Change::Download(text("path")?),
            other => return Err(format!("{other:?} is no change of the storage")),
        })
    }

    /// Whether the storage is listed again after it: everything but a
    /// download, which changes nothing in it.
    pub fn relists(&self) -> bool {
        !matches!(self, Change::Download(_))
    }
}

/// **A change asked to be carried out**: which, and the ticket its answer
/// must carry back ([`Chooser::changed`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangeAsk {
    pub ticket: u64,
    pub change: Change,
}

/// **Whether the storage a chooser lists is the disk**: a window's is, and
/// the copies to and from it (an upload, a download) mean nothing there; a
/// page's is its own, and has them.
pub const STORAGE_IS_THE_DISK: bool = !cfg!(target_arch = "wasm32");

/// **Carries `change` out on the disk**, as `std::fs` does it. An upload and
/// a download are a page's, whose storage is not the disk.
#[cfg(not(target_arch = "wasm32"))]
pub fn change_disk(change: &Change) -> Result<(), String> {
    use std::fs;
    use std::path::Path;
    let done = match change {
        Change::MakeFolder(path) => fs::create_dir_all(path),
        Change::Rename(from, to) => {
            if Path::new(to).exists() {
                return Err(format!("{to}: there is one already"));
            }
            fs::rename(from, to)
        }
        Change::Remove(path) if Path::new(path).is_dir() => fs::remove_dir_all(path),
        Change::Remove(path) => fs::remove_file(path),
        Change::Upload(_) | Change::Download(_) => {
            return Err("the disk is this program's storage: nothing is copied to it".into());
        }
    };
    done.map_err(|e| match change {
        Change::Rename(from, _) => format!("{from}: {e}"),
        Change::MakeFolder(p) | Change::Remove(p) | Change::Upload(p) | Change::Download(p) => {
            format!("{p}: {e}")
        }
    })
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
    entries: Vec<DirEntry>,
    status: Status,
    /// The ticket of the ask for `path`; only its answer is taken.
    ticket: u64,
    /// The storage's use, as the last listing said it.
    usage: Option<Usage>,
    /// A change asked for and not carried out yet.
    change: Option<ChangeAsk>,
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
            entries: Vec::new(),
            status: Status::Asking,
            ticket: ticket(),
            usage: None,
            change: None,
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
        self.change = Some(ChangeAsk {
            ticket: ticket(),
            change,
        });
    }

    /// **The change to carry out**, once: asked, it waits for its answer.
    pub fn take_change(&mut self) -> Option<ChangeAsk> {
        let ask = self.change.take()?;
        self.changing = Some(ask.ticket);
        Some(ask)
    }

    /// **The answer to a change**, taken only when it is the one carried
    /// out; the directory shown is then listed again where the change
    /// moved something. Answers whether it was taken.
    pub fn changed(&mut self, ticket: u64, relists: bool) -> bool {
        if self.changing != Some(ticket) {
            return false;
        }
        self.changing = None;
        if relists {
            let path = self.path.clone();
            self.go(path);
        }
        true
    }

    /// The directory shown.
    pub fn path(&self) -> &str {
        &self.path
    }

    /// Where its listing stands.
    pub fn status(&self) -> &Status {
        &self.status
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
        order.sort(&mut self.entries);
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
        self.entries.clear();
        self.status = Status::Asking;
        self.ticket = ticket();
    }

    /// **The directory to list**, once: asked, it waits for its answer.
    pub fn ask(&mut self) -> Option<Ask> {
        if self.status != Status::Asking {
            return None;
        }
        self.status = Status::Waiting;
        Some(Ask {
            ticket: self.ticket,
            path: self.path.clone(),
        })
    }

    /// **An answer**, taken only when it is the one the chooser waits on --
    /// whatever directory it names. Answers whether it was taken.
    pub fn listed(&mut self, ticket: u64, listing: Result<Listing, String>) -> bool {
        if self.status != Status::Waiting || ticket != self.ticket {
            return false;
        }
        match listing {
            Ok(Listing {
                path,
                entries,
                usage,
            }) => {
                self.path = path;
                self.entries = entries;
                self.order.sort(&mut self.entries);
                self.usage = usage;
                self.status = Status::Listed;
            }
            Err(why) => {
                self.entries.clear();
                self.status = Status::Failed(why);
            }
        }
        true
    }

    /// The directory above the one shown, where there is one. A path still as
    /// asked (`.`) has none until its listing resolves it.
    pub fn up(&self) -> Option<String> {
        parent(&self.path)
    }

    /// The entries shown, in its order: every directory, and the files the
    /// filter lets through; the hidden ones only when it shows them.
    pub fn shown(&self) -> Vec<&DirEntry> {
        self.entries
            .iter()
            .filter(|e| self.show_hidden || !hidden(&e.name))
            .filter(|e| {
                e.dir
                    || self.filter.is_empty()
                    || e.name
                        .rsplit_once('.')
                        .is_some_and(|(_, ext)| self.filter.contains(&ext.to_lowercase()))
            })
            .collect()
    }

    /// What is drawn where no entry is: the wait, the reason, or that the
    /// directory holds nothing to show.
    pub fn placeholder(&self) -> Option<&str> {
        match &self.status {
            Status::Asking | Status::Waiting => Some("listing..."),
            Status::Failed(why) => Some(why),
            Status::Listed if self.shown().is_empty() => Some("(empty)"),
            Status::Listed => None,
        }
    }
}

/// Extensions as a filter compares them: lowercase, without the dot, and no
/// empty one.
fn normal_filter(filter: Vec<String>) -> Vec<String> {
    filter
        .into_iter()
        .map(|e| e.trim_start_matches('.').to_lowercase())
        .filter(|e| !e.is_empty())
        .collect()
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

impl Host {
    /// Every directory an element of an open window is waiting to have listed,
    /// as `(window, widget, ask)` -- asked once each: the element clears its
    /// ask as it answers.
    pub fn pending_listings(&mut self) -> Vec<(i32, i32, Ask)> {
        let mut out = Vec::new();
        for (&def, tree) in self.window_defs.iter_mut() {
            tree.walk_mut(&mut |w| {
                if let (Some(id), Some(el)) = (w.id, w.kind.as_element_mut())
                    && let Some(ask) = el.wants_listing()
                {
                    out.push((def, id, ask));
                }
            });
        }
        out
    }

    /// **Every file an element of an open window waits to have read**, as
    /// `(window, widget, ask)`: each asked once, as a listing is.
    pub fn pending_reads(&mut self) -> Vec<(i32, i32, Ask)> {
        let mut out = Vec::new();
        for (&def, tree) in self.window_defs.iter_mut() {
            tree.walk_mut(&mut |w| {
                if let (Some(id), Some(el)) = (w.id, w.kind.as_element_mut()) {
                    for ask in el.wants_files() {
                        out.push((def, id, ask));
                    }
                }
            });
        }
        out
    }

    /// Hands widget `widget` of window `def` the bytes the read `ticket`
    /// read, answering whether it took them.
    pub fn deliver_read(
        &mut self,
        def: i32,
        widget: i32,
        ticket: u64,
        bytes: Result<Vec<u8>, String>,
    ) -> bool {
        self.window_def_mut(def)
            .and_then(|tree| tree.find_mut(widget))
            .and_then(|w| w.kind.as_element_mut())
            .is_some_and(|el| el.read(ticket, bytes))
    }

    /// **Every change of the storage an element of an open window asks
    /// for**, as `(window, widget, ask)`: each asked once, as a listing is.
    pub fn pending_changes(&mut self) -> Vec<(i32, i32, ChangeAsk)> {
        let mut out = Vec::new();
        for (&def, tree) in self.window_defs.iter_mut() {
            tree.walk_mut(&mut |w| {
                if let (Some(id), Some(el)) = (w.id, w.kind.as_element_mut())
                    && let Some(ask) = el.wants_change()
                {
                    out.push((def, id, ask));
                }
            });
        }
        out
    }

    /// Hands widget `widget` of window `def` the answer to the ask `ticket`,
    /// answering whether it took it -- an element that asked again since, or
    /// was freed or drawn again meanwhile, does not, and the window has
    /// nothing new to draw.
    pub fn deliver_listing(
        &mut self,
        def: i32,
        widget: i32,
        ticket: u64,
        listing: Result<Listing, String>,
    ) -> bool {
        // a file dialog's chooser: the dialog hears where it is too
        let heard = self.file_dialog_hears(widget).then(|| listing.clone());
        let taken = self
            .window_def_mut(def)
            .and_then(|tree| tree.find_mut(widget))
            .and_then(|w| w.kind.as_element_mut())
            .is_some_and(|el| el.listed(ticket, listing));
        if taken && let Some(listing) = heard {
            self.file_dialog_listed(widget, listing.as_ref().map_err(String::as_str));
        }
        taken
    }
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
        let names =
            |c: &Chooser| -> Vec<String> { c.shown().iter().map(|e| e.name.clone()).collect() };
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
        let names: Vec<&str> = c.shown().iter().map(|e| e.name.as_str()).collect();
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
