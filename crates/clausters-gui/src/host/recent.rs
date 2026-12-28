//! **What was used recently**: the files an application opened or saved
//! and the folders chosen, the latest first, one list for the host and for
//! every application it draws.
//!
//! The list is the host's because every application chooses its files
//! through the host's file dialog, and the host draws every menu. So it is
//! written where a choice is made and read where it is offered: the file
//! dialog notes the paths it chose ([`Recent::used`]) -- of a save the folder
//! alone, since its file is there once it is written, and a save may be
//! called off -- an application the host runs notes every file a window of it
//! shows or has written, however it was opened or saved, a window's owner notes a file it opened another way (the window's
//! `used` key, which is no prop), and two things read it:
//!
//! - **an application's Open Recent**: a menu entry that names the kinds
//!   of file it lists (`"recent"`, the extensions of the files its Open
//!   opens) is filled by the host as the menu opens, with those files, each
//!   called by its name and with its folder beside it ([`Recent::entries`]);
//!   a pick reports `"menu" "open_recent" <path>` to the window's owner,
//!   which opens it as its Open would, and the entry that clears the list
//!   is the host's own. One that says `"recent": "projects"` lists the
//!   projects the host has been in ([`Recent::set_project`]) the same way,
//!   a pick reporting `"menu" "open_recent_project" <folder>`;
//! - **the file dialog's places**: the folders of what was used
//!   ([`Recent::folders`]) under the project the host is in, and the folder a
//!   dialog with nowhere else to start starts in ([`Recent::start`]).
//!
//! **It is kept across runs** ([`Keep`]): natively in the data directory
//! (`recent.json`, beside the stores' `defs/`), in a page in its storage
//! under the same name. Natively the file is read again before every change
//! and every menu that shows it, so two programs sharing it -- the code
//! editor and a standalone multitrack -- each see what the other used.
//!
//! **A path that is gone leaves it**: one the dialog removed or renamed is
//! dropped or moved at once ([`Recent::removed`], [`Recent::renamed`]), and
//! natively a menu that shows the list first lets go of what the disk no
//! longer holds; a page's list is checked against its storage when it is
//! read at start, since the page's storage changes only by the page.

use std::path::Path;
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};

use crate::host::files::{moved, of_kinds};
use crate::host::menu::{Entry, EntryKind};

/// How many paths the list keeps, whichever kinds they are.
pub const KEPT: usize = 32;

/// How many files an Open Recent lists.
pub const LISTED: usize = 10;

/// How many folders a file dialog lists among its places.
pub const FOLDERS: usize = 6;

/// The file the list is kept in, under the data directory.
pub const FILE: &str = "recent.json";

/// The verb a recent file's pick reports, with its path.
pub use clausters_editing::verbs::OPEN_RECENT as OPEN;

/// The verb a recent project's pick reports, with its folder.
pub use clausters_editing::verbs::OPEN_RECENT_PROJECT as OPEN_PROJECT;

pub use crate::host::menu::Listed;

/// **One path used**: a file opened or saved, or a folder chosen.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Used {
    pub path: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub folder: bool,
    /// A folder the host has been in as a project.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub project: bool,
}

/// The list as its file holds it.
#[derive(Default, Serialize, Deserialize)]
struct Kept {
    #[serde(default)]
    used: Vec<Used>,
}

/// The list's bytes as [`Keep`] writes them.
#[must_use]
pub fn to_bytes(list: &[Used]) -> Vec<u8> {
    serde_json::to_vec_pretty(&Kept {
        used: list.to_vec(),
    })
    .unwrap_or_default()
}

/// The list its bytes hold, empty for bytes that hold none.
#[must_use]
pub fn from_bytes(bytes: &[u8]) -> Vec<Used> {
    let mut list = serde_json::from_slice::<Kept>(bytes)
        .map(|k| k.used)
        .unwrap_or_default();
    list.retain(|u| !u.path.is_empty());
    list.truncate(KEPT);
    list
}

/// **Where the list is kept**: the platform's side of it, the disk's file
/// natively and the page's storage in a tab.
pub trait Keep: Send {
    /// The list as it is kept now, `None` where it cannot be read at once
    /// (the list held is then the one to change).
    fn read(&self) -> Option<Vec<Used>>;
    /// Keeps `list`.
    fn write(&self, list: &[Used]);
    /// Whether nothing is at `path` any more, where the storage can say at
    /// once; `false` where it cannot.
    fn gone(&self, _path: &str) -> bool {
        false
    }
}

/// **The list**, and where it is kept.
#[derive(Default)]
pub struct Recent {
    list: Vec<Used>,
    keep: Option<Box<dyn Keep>>,
    /// The folder of the project the host is in.
    project: Option<String>,
    /// The folder the hand used last in this run, in this project.
    here: Option<String>,
    /// The level a file dialog's hand left, in this run ([`Recent::level`]).
    level: Option<f64>,
}

impl std::fmt::Debug for Recent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Recent")
            .field("list", &self.list)
            .field("kept", &self.keep.is_some())
            .finish()
    }
}

/// The list, shared by the host and every file dialog it presents.
pub type Shared = Arc<Mutex<Recent>>;

/// A path as the list holds it: a folder without its last slash, the root
/// as itself.
fn normal(path: &str, folder: bool) -> String {
    if !folder {
        return path.to_string();
    }
    let trimmed = path.trim_end_matches(['/', '\\']);
    if trimmed.is_empty() {
        "/".into()
    } else {
        trimmed.to_string()
    }
}

/// The folder `path` is in, empty for one that names none.
fn parent(path: &str) -> String {
    match path.rfind(['/', '\\']) {
        Some(0) => "/".into(),
        Some(i) => path[..i].to_string(),
        None => String::new(),
    }
}

impl Recent {
    /// The list kept by `keep`, read from it now.
    pub fn kept(keep: Box<dyn Keep>) -> Recent {
        let list = keep.read().unwrap_or_default();
        Recent {
            list,
            keep: Some(keep),
            ..Recent::default()
        }
    }

    /// **The host is in the project at `folder`**, or in none: the place a
    /// file dialog lists first, and the one it starts in until the hand uses
    /// another.
    /// A project is used as it is gone to: first among the projects an
    /// Open Recent Project lists.
    pub fn set_project(&mut self, folder: Option<String>) {
        self.project = folder.map(|f| normal(&f, true));
        self.here = None;
        if let Some(path) = self.project.clone() {
            self.change(|list| {
                list.retain(|u| u.path != path);
                list.insert(
                    0,
                    Used {
                        path,
                        folder: true,
                        project: true,
                    },
                );
            });
        }
    }

    /// The folder of the project the host is in.
    #[must_use]
    pub fn project(&self) -> Option<&str> {
        self.project.as_deref()
    }

    /// **The level a file is heard at**, one for every dialog: a hand that
    /// turned it down in one is not surprised by the next. The file's own
    /// until one moves it.
    #[must_use]
    pub fn level(&self) -> f64 {
        self.level.unwrap_or(1.0)
    }

    /// The level a hand left.
    pub fn set_level(&mut self, level: f64) {
        self.level = Some(level);
    }

    /// **Where a dialog with nowhere else to start starts**: the folder the
    /// hand used last in this run, the project, or the folder used last in
    /// another.
    #[must_use]
    pub fn start(&mut self) -> Option<String> {
        let here = self.here.clone().or_else(|| self.project.clone());
        here.or_else(|| self.folders().into_iter().next())
    }

    /// The list as it is kept now: what another program changed since is
    /// in it.
    fn refresh(&mut self) {
        if let Some(list) = self.keep.as_ref().and_then(|k| k.read()) {
            self.list = list;
        }
    }

    /// Changes the list as it is kept now, and keeps it.
    fn change(&mut self, change: impl FnOnce(&mut Vec<Used>)) {
        self.refresh();
        let before = self.list.clone();
        change(&mut self.list);
        self.list.truncate(KEPT);
        if self.list != before
            && let Some(keep) = &self.keep
        {
            keep.write(&self.list);
        }
    }

    /// **A hand went to folder `folder` in a dialog**, whether or not it chose
    /// anything there: the next dialog starts in it.
    pub fn went(&mut self, folder: &str) {
        if !folder.is_empty() {
            self.here = Some(normal(folder, true));
        }
    }

    /// The folder a hand went to last in this run.
    #[must_use]
    pub fn here(&self) -> Option<&str> {
        self.here.as_deref()
    }

    /// **`path` used**: first in the list, once -- a file opened or saved,
    /// or with `folder` a folder chosen.
    pub fn used(&mut self, path: &str, folder: bool) {
        if path.is_empty() {
            return;
        }
        let path = normal(path, folder);
        let here = if folder { path.clone() } else { parent(&path) };
        if !here.is_empty() {
            self.here = Some(here);
        }
        self.change(|list| {
            // a project chosen again as a folder is still a project
            let project = list.iter().any(|u| u.path == path && u.project);
            list.retain(|u| u.path != path);
            list.insert(
                0,
                Used {
                    path,
                    folder,
                    project,
                },
            );
        });
    }

    /// **`path` removed**: it leaves the list, with what was inside it.
    pub fn removed(&mut self, path: &str) {
        let at = normal(path, true);
        self.change(|list| list.retain(|u| moved(&u.path, &at, "").is_none()));
    }

    /// **`from` given the path `to`**: what the list holds of it moves.
    pub fn renamed(&mut self, from: &str, to: &str) {
        let (from, to) = (normal(from, true), normal(to, true));
        self.change(|list| {
            for u in list.iter_mut() {
                if let Some(path) = moved(&u.path, &from, &to) {
                    u.path = path;
                }
            }
        });
    }

    /// **What an Open Recent lists let go**: the files of its kinds, or the
    /// projects, which stay as folders used.
    pub fn clear(&mut self, listed: &Listed) {
        match listed {
            Listed::Files(kinds) => {
                self.change(|list| list.retain(|u| u.folder || !of_kinds(&u.path, kinds)));
            }
            Listed::Projects => self.change(|list| {
                for u in list.iter_mut() {
                    u.project = false;
                }
            }),
        }
    }

    /// The list as it is kept now, without what the storage no longer
    /// holds.
    fn checked(&mut self) {
        let Some(keep) = &self.keep else {
            return self.refresh();
        };
        let gone: Vec<String> = keep
            .read()
            .unwrap_or_else(|| self.list.clone())
            .into_iter()
            .filter(|u| keep.gone(&u.path))
            .map(|u| u.path)
            .collect();
        self.change(|list| list.retain(|u| !gone.contains(&u.path)));
    }

    /// **The files of `kinds` used recently**, the latest first, at most
    /// [`LISTED`].
    #[must_use]
    pub fn files(&self, kinds: &[String]) -> Vec<String> {
        self.list
            .iter()
            .filter(|u| !u.folder && of_kinds(&u.path, kinds))
            .take(LISTED)
            .map(|u| u.path.clone())
            .collect()
    }

    /// **The projects the host has been in**, the latest first, at most
    /// [`LISTED`].
    #[must_use]
    pub fn projects(&self) -> Vec<String> {
        self.list
            .iter()
            .filter(|u| u.project)
            .take(LISTED)
            .map(|u| u.path.clone())
            .collect()
    }

    /// **The folders used recently**, the latest first, once each, at most
    /// [`FOLDERS`]: a folder chosen, or the one a file used is in, as the
    /// list is kept now.
    pub fn folders(&mut self) -> Vec<String> {
        self.refresh();
        let mut out: Vec<String> = Vec::new();
        for u in &self.list {
            let folder = if u.folder {
                u.path.clone()
            } else {
                parent(&u.path)
            };
            if !folder.is_empty() && !out.contains(&folder) {
                out.push(folder);
            }
            if out.len() == FOLDERS {
                break;
            }
        }
        out
    }

    /// **The entries an Open Recent lists**: each file (or project), called
    /// by its name with its folder beside it, then the entry that clears
    /// them; a disabled line saying there are none when there are none.
    pub fn entries(&mut self, listed: &Listed) -> Vec<Entry> {
        self.checked();
        let (paths, verb, what) = match listed {
            Listed::Files(kinds) => (self.files(kinds), OPEN, "Files"),
            Listed::Projects => (self.projects(), OPEN_PROJECT, "Projects"),
        };
        let mut out: Vec<Entry> = if paths.is_empty() {
            let mut none = Entry::action(&format!("No Recent {what}"), "no_recent");
            none.enabled = false;
            vec![none]
        } else {
            paths.iter().map(|p| file_entry(p, verb)).collect()
        };
        out.push(Entry::separator());
        let mut clear = Entry::action(&format!("Clear Recent {what}"), "clear_recent");
        clear.kind = EntryKind::ClearRecent(listed.clone());
        clear.enabled = !paths.is_empty();
        out.push(clear);
        out
    }

    /// **Fills every Open Recent among `entries`**, at every depth: what a
    /// list shows as it opens.
    pub fn fill(&mut self, entries: &mut [Entry]) {
        for entry in entries {
            match &mut entry.kind {
                EntryKind::Submenu(children) => self.fill(children),
                EntryKind::Recent(listed) => {
                    let listed = listed.clone();
                    entry.kind = EntryKind::Submenu(self.entries(&listed));
                }
                _ => {}
            }
        }
    }
}

/// **The user's folder**, natively, which a recent file's folder is written
/// from (`~`); a page's storage has none.
#[must_use]
pub fn users_folder() -> Option<String> {
    if !clausters_core::platform::files::STORAGE_IS_THE_DISK {
        return None;
    }
    clausters_core::platform::folders::home().map(|home| home.to_string_lossy().into_owned())
}

/// A recent file (or project) as a list shows it: its name, and its folder
/// beside it, written from `~` under the user's folder; a pick reports
/// `verb` and the path.
fn file_entry(path: &str, verb: &str) -> Entry {
    let name = Path::new(path)
        .file_name()
        .map_or_else(|| path.to_string(), |n| n.to_string_lossy().into_owned());
    let dir = parent(path);
    let dir = match users_folder() {
        Some(home) if !home.is_empty() => match dir.strip_prefix(&home) {
            Some(rest) if rest.is_empty() || rest.starts_with(['/', '\\']) => format!("~{rest}"),
            _ => dir,
        },
        _ => dir,
    };
    let mut entry = Entry::action(&name, verb);
    entry.kind = EntryKind::RecentFile(path.to_string());
    entry.aside = (!dir.is_empty()).then_some(dir);
    entry
}

/// **The list kept in a file on the disk**: `recent.json` under a data
/// directory, read again before every change.
#[cfg(not(target_arch = "wasm32"))]
pub struct DiskKeep {
    file: std::path::PathBuf,
}

#[cfg(not(target_arch = "wasm32"))]
impl DiskKeep {
    /// The list kept under data directory `dir`.
    #[must_use]
    pub fn under(dir: &Path) -> DiskKeep {
        DiskKeep {
            file: dir.join(FILE),
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Keep for DiskKeep {
    fn read(&self) -> Option<Vec<Used>> {
        match std::fs::read(&self.file) {
            Ok(bytes) => Some(from_bytes(&bytes)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Some(Vec::new()),
            Err(_) => None,
        }
    }

    fn write(&self, list: &[Used]) {
        let written = self
            .file
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| {
                clausters_core::platform::records::atomic_write(&self.file, &to_bytes(list))
            });
        if let Err(e) = written {
            crate::host::diag::warn!(
                "{}: the files used recently are not kept: {e}",
                self.file.display()
            );
        }
    }

    fn gone(&self, path: &str) -> bool {
        !Path::new(path).exists()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(k: &[&str]) -> Vec<String> {
        k.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn a_folder_used_goes_first_once_and_the_oldest_go() {
        let mut recent = Recent::default();
        for k in 0..KEPT + 2 {
            recent.used(&format!("/takes/{k}"), true);
        }
        recent.used("/takes/3/", true);
        assert_eq!(recent.list.len(), KEPT);
        assert_eq!(
            recent.list[0].path, "/takes/3",
            "first, once, without its slash"
        );
        assert_eq!(
            recent.list.iter().filter(|u| u.path == "/takes/3").count(),
            1
        );
        assert!(
            !recent.list.iter().any(|u| u.path == "/takes/0"),
            "the oldest let go"
        );
        assert_eq!(recent.folders().len(), FOLDERS);
    }

    #[test]
    fn recent_files_keep_their_order() {
        let mut recent = Recent::default();
        for i in 0..12 {
            recent.used(&format!("/f{i}.py"), false);
        }
        recent.used("/f5.py", false);
        let files = recent.files(&kinds(&["py"]));
        assert_eq!(files.len(), LISTED);
        assert_eq!(files[0], "/f5.py");
        assert_eq!(files.iter().filter(|p| *p == "/f5.py").count(), 1);
    }

    /// An Open Recent lists the files of its kinds, and its clear lets go
    /// of those alone.
    #[test]
    fn an_open_recent_lists_and_clears_its_kinds() {
        let mut recent = Recent::default();
        recent.used("/takes/a.wav", false);
        recent.used("/code/b.py", false);
        recent.used("/takes", true);
        assert_eq!(recent.files(&kinds(&["wav", "flac"])), ["/takes/a.wav"]);
        assert_eq!(recent.files(&kinds(&["PY"])), ["/code/b.py"]);
        assert_eq!(recent.files(&[]), ["/code/b.py", "/takes/a.wav"]);
        recent.clear(&Listed::Files(kinds(&["py"])));
        assert_eq!(recent.files(&[]), ["/takes/a.wav"]);
        assert_eq!(
            recent.folders(),
            ["/takes"],
            "a folder is no file of a kind"
        );
    }

    /// The folders are the ones chosen and the ones the files are in.
    #[test]
    fn the_folders_are_chosen_or_hold_a_file() {
        let mut recent = Recent::default();
        recent.used("/takes/drums/k.wav", false);
        recent.used("/a.py", false);
        recent.used("/takes/drums", true);
        assert_eq!(recent.folders(), ["/takes/drums", "/"]);
    }

    #[test]
    fn a_path_removed_or_renamed_follows() {
        let mut recent = Recent::default();
        recent.used("/takes/a.wav", false);
        recent.used("/takes/old/b.wav", false);
        recent.used("/takesx/c.wav", false);
        recent.renamed("/takes/old", "/takes/new");
        assert!(recent.files(&[]).contains(&"/takes/new/b.wav".to_string()));
        recent.removed("/takes");
        assert_eq!(recent.files(&[]), ["/takesx/c.wav"], "what was inside goes");
    }

    /// The entries of an Open Recent: the files by name, their folder
    /// beside, the clear after; none is a line saying so.
    #[test]
    fn the_entries_name_the_files_and_end_in_the_clear() {
        let mut recent = Recent::default();
        let none = recent.entries(&Listed::Files(Vec::new()));
        assert_eq!(none[0].label, "No Recent Files");
        assert!(!none[0].enabled);
        assert!(!none.last().unwrap().enabled, "nothing to clear");
        recent.used("/srv/takes/a.wav", false);
        let listed = recent.entries(&Listed::Files(Vec::new()));
        assert_eq!(listed[0].label, "a.wav");
        assert_eq!(listed[0].aside.as_deref(), Some("/srv/takes"));
        assert_eq!(
            listed[0].kind,
            EntryKind::RecentFile("/srv/takes/a.wav".into())
        );
        assert_eq!(listed[0].verb.as_deref(), Some(OPEN));
        assert!(listed[1].is_separator());
        assert!(listed[2].enabled);
    }

    /// **The projects the host was in are listed apart**: the latest
    /// first, a pick reporting the project's verb, a folder chosen again
    /// still one, and the clear letting go of them as projects alone.
    #[test]
    fn the_projects_are_listed_apart_from_the_files() {
        let mut recent = Recent::default();
        recent.used("/work/a.py", false);
        recent.set_project(Some("/work/one/".into()));
        recent.set_project(Some("/work/two".into()));
        recent.used("/work/one", true);
        assert_eq!(recent.projects(), ["/work/one", "/work/two"]);
        assert_eq!(recent.files(&[]), ["/work/a.py"]);
        let listed = recent.entries(&Listed::Projects);
        assert_eq!(listed[0].label, "one");
        assert_eq!(listed[0].aside.as_deref(), Some("/work"));
        assert_eq!(listed[0].verb.as_deref(), Some(OPEN_PROJECT));
        assert_eq!(listed.last().unwrap().label, "Clear Recent Projects");
        recent.clear(&Listed::Projects);
        assert!(recent.projects().is_empty());
        assert!(recent.folders().contains(&"/work/one".to_string()));
        assert_eq!(recent.files(&[]), ["/work/a.py"]);
    }

    struct Memory(Arc<Mutex<Vec<u8>>>);

    impl Keep for Memory {
        fn read(&self) -> Option<Vec<Used>> {
            Some(from_bytes(&self.0.lock().unwrap()))
        }
        fn write(&self, list: &[Used]) {
            *self.0.lock().unwrap() = to_bytes(list);
        }
        fn gone(&self, path: &str) -> bool {
            path.contains("gone")
        }
    }

    /// **The list is read where it is kept before it changes**: two hosts
    /// keeping one list each see what the other used, and a path gone is
    /// let go when a menu shows the list.
    #[test]
    fn two_hosts_keep_one_list() {
        let bytes = Arc::new(Mutex::new(Vec::new()));
        let mut one = Recent::kept(Box::new(Memory(bytes.clone())));
        let mut two = Recent::kept(Box::new(Memory(bytes.clone())));
        one.used("/a.py", false);
        two.used("/b.wav", false);
        one.used("/gone.py", false);
        assert_eq!(one.files(&[]), ["/gone.py", "/b.wav", "/a.py"]);
        let entries = two.entries(&Listed::Files(Vec::new()));
        let names: Vec<&str> = entries.iter().map(|e| e.label.as_str()).collect();
        assert_eq!(&names[..2], ["b.wav", "a.py"], "what is gone is not listed");
        assert_eq!(from_bytes(&bytes.lock().unwrap()).len(), 2, "and leaves");
    }
}
