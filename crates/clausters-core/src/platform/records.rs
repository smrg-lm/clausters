//! **A named record kept as a file**: how the stores of this project name the
//! file a record is kept in, write it so a crash cannot tear it, and read a
//! directory of them back.
//!
//! The server's def store (`server::defstore`, with the Faust cache under it)
//! and the GUI host's store of GuiDefs keep their records the same way, side
//! by side in one data directory, so what they share is written once here: a
//! record named anything is a file whose stem cannot collide or escape its
//! directory ([`sanitize_name`], [`file_name`]), written through a temporary
//! sibling and a rename ([`atomic_write`]), and read back as every `*.json`
//! of its directory ([`read_json_files`]).
//!
//! Where they are kept is one data folder or several, the first of them
//! written and the rest read under it ([`Layers`]): a project's over the
//! user's (`crate::formats::project::Data::layers`).

use std::collections::HashSet;
use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use super::files::{self, Metadata};

/// Maps an arbitrary record name to a safe file stem by percent-encoding any
/// character outside `[A-Za-z0-9._-]`. Lossy is fine: the real name is stored
/// inside the record; this only has to avoid collisions and illegal path
/// characters.
pub fn sanitize_name(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for b in name.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// The file a JSON record named `name` is kept in: its safe stem, `.json`.
pub fn file_name(name: &str) -> String {
    format!("{}.json", sanitize_name(name))
}

/// A temporary sibling of `path`, for the write-then-rename dance. The name
/// carries this process's pid and a counter, so **two processes sharing a data
/// directory never pick the same one**: with a single `<stem>.tmp` per target,
/// the first to finish renames the file out from under the second, whose own
/// rename then fails with ENOENT. It ends in `.tmp`, which
/// [`read_json_files`] skips.
pub fn temp_sibling(path: &Path) -> PathBuf {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let stem = path
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    // a page has no process to name, and its tabs hardly share a write
    let process = if cfg!(target_arch = "wasm32") {
        0
    } else {
        std::process::id()
    };
    path.with_file_name(format!(".{stem}.{process}.{n}.tmp"))
}

/// Writes `bytes` to `path` atomically: a temporary sibling then a rename, so a
/// crash mid-write cannot leave a torn file at `path`. **Its folder is made
/// when it is not there**, which is the only time one is: a store that is only
/// read makes nothing.
pub fn atomic_write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let tmp = temp_sibling(path);
    if files::write(&tmp, bytes).is_err() {
        if let Some(folder) = path.parent() {
            files::create_dir_all(folder)?;
        }
        files::write(&tmp, bytes)?;
    }
    files::rename(&tmp, path).inspect_err(|_| {
        let _ = files::remove_file(&tmp);
    })
}

/// Reads all `*.json` files in `dir` as `(path, bytes)`, skipping unreadable
/// ones and an absent directory.
pub fn read_json_files(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    json_files(dir)
        .into_iter()
        .filter_map(|path| files::read(&path).ok().map(|bytes| (path, bytes)))
        .collect()
}

/// The `*.json` files of `dir`, unread; none for an absent directory.
fn json_files(dir: &Path) -> Vec<PathBuf> {
    files::read_dir(dir)
        .unwrap_or_default()
        .into_iter()
        .map(|entry| dir.join(entry.name))
        .filter(|path| path.extension().is_some_and(|e| e == "json"))
        .collect()
}

/// **The data folders a store keeps its records in**, the first one over the
/// rest: every one is read, and the first is the only one written.
///
/// A record is known by its file's stem, and stems are shared by every kind
/// of record that shares a name (a def is one def whatever its family), so
/// **a name of one folder hides that name in the folders under it, whatever
/// kind holds it there** ([`Layers::read`]): the hidden record is not even
/// read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Layers(Vec<PathBuf>);

impl Layers {
    /// The folders, the first one first; `None` for none, which is no store.
    /// One named twice counts once.
    pub fn new(folders: &[PathBuf]) -> Option<Layers> {
        let mut seen = HashSet::new();
        let folders: Vec<PathBuf> = folders
            .iter()
            .filter(|folder| seen.insert(crate::formats::project::absolute(folder)))
            .cloned()
            .collect();
        (!folders.is_empty()).then_some(Layers(folders))
    }

    /// The folder written.
    pub fn written(&self) -> &Path {
        &self.0[0]
    }

    /// Every folder, the first one first.
    pub fn folders(&self) -> &[PathBuf] {
        &self.0
    }

    /// **The records of `kind`** (a folder under each data folder) that no
    /// folder above theirs hides, where `kinds` are the folders that share its
    /// names, `kind` among them.
    pub fn read(&self, kind: &str, kinds: &[&str]) -> Vec<(PathBuf, Vec<u8>)> {
        let mut hidden: HashSet<OsString> = HashSet::new();
        let mut records = Vec::new();
        for (at, folder) in self.0.iter().enumerate() {
            records.extend(
                json_files(&folder.join(kind))
                    .into_iter()
                    .filter(|path| path.file_stem().is_some_and(|s| !hidden.contains(s)))
                    .filter_map(|path| files::read(&path).ok().map(|bytes| (path, bytes))),
            );
            if at + 1 < self.0.len() {
                for kind in kinds {
                    let held = json_files(&folder.join(kind));
                    hidden.extend(held.iter().filter_map(|p| p.file_stem().map(Into::into)));
                }
            }
        }
        records
    }

    /// **The file of the record named `name`**, which folder of `kinds` it is
    /// in and what is known of the file, from the first data folder that has
    /// one; nothing is read.
    pub fn find<'k>(&self, name: &str, kinds: &[&'k str]) -> Option<(&'k str, PathBuf, Metadata)> {
        let file = file_name(name);
        self.0.iter().find_map(|folder| {
            kinds.iter().find_map(|kind| {
                let path = folder.join(kind).join(&file);
                let known = files::metadata(&path).ok()?;
                Some((*kind, path, known))
            })
        })
    }

    /// **The file at `name`, whole, from the first folder that has it**: what
    /// is one table rather than a record for each name, which merged would be
    /// a table nobody made.
    pub fn first(&self, name: &str) -> Option<(PathBuf, Vec<u8>)> {
        self.0.iter().find_map(|folder| {
            let path = folder.join(name);
            files::read(&path).ok().map(|bytes| (path, bytes))
        })
    }

    /// The folder `path` is in: the nearest, where one is inside another.
    pub fn holding(&self, path: &Path) -> Option<&Path> {
        self.0
            .iter()
            .map(PathBuf::as_path)
            .filter(|folder| path.starts_with(folder))
            .max_by_key(|folder| folder.as_os_str().len())
    }

    /// Whether `path` is in the folder written.
    pub fn writes(&self, path: &Path) -> bool {
        self.holding(path) == Some(self.written())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_a_safe_stem() {
        assert_eq!(sanitize_name("My Inst/2"), "My%20Inst%2F2");
        assert_eq!(sanitize_name("a.b-c_1"), "a.b-c_1");
        assert_eq!(file_name("../x"), "..%2Fx.json");
    }

    #[test]
    fn a_record_is_written_whole_and_read_back_with_its_directory() {
        let dir = std::env::temp_dir().join(format!("clausters-records-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        atomic_write(&dir.join("a.json"), b"{}").unwrap();
        std::fs::write(dir.join("b.tmp"), b"half").unwrap();
        let read = read_json_files(&dir);
        assert_eq!(read.len(), 1, "a temporary file is not a record");
        assert_eq!(read[0].1, b"{}");
        assert!(read_json_files(&dir.join("absent")).is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A name of the first folder hides it in the one under it, whatever kind
    /// holds it there, and the first is the one written; a table comes whole
    /// from the first that has one.
    #[test]
    fn a_name_of_the_first_folder_hides_it_below() {
        let dir = std::env::temp_dir().join(format!("clausters-layers-{}", std::process::id()));
        let (over, under) = (dir.join("over"), dir.join("under"));
        let kinds = ["defs/a", "defs/b"];
        for (folder, kind, name) in [
            (&over, "defs/a", "x"),
            (&under, "defs/b", "x"),
            (&under, "defs/a", "x"),
            (&under, "defs/a", "y"),
        ] {
            atomic_write(&folder.join(kind).join(file_name(name)), name.as_bytes()).unwrap();
        }
        atomic_write(&under.join("table.json"), b"under").unwrap();
        let layers = Layers::new(&[over.clone(), under.clone(), over.clone()]).unwrap();
        let found = |name| {
            layers
                .find(name, &kinds)
                .map(|(kind, path, _)| (kind, path))
        };
        assert_eq!(found("x"), Some(("defs/a", over.join("defs/a/x.json"))));
        assert_eq!(found("y"), Some(("defs/a", under.join("defs/a/y.json"))));
        assert_eq!(found("z"), None);
        assert_eq!(layers.folders().len(), 2, "one named twice counts once");
        let read = |kind| {
            let mut paths: Vec<_> = layers.read(kind, &kinds).into_iter().map(|r| r.0).collect();
            paths.sort();
            paths
        };
        assert_eq!(
            read("defs/a"),
            [over.join("defs/a/x.json"), under.join("defs/a/y.json")]
        );
        assert!(read("defs/b").is_empty(), "hidden by another kind");
        assert!(layers.writes(&over.join("defs/a/x.json")));
        assert!(!layers.writes(&under.join("defs/a/y.json")));
        assert_eq!(layers.first("table.json").unwrap().1, b"under");
        atomic_write(&over.join("table.json"), b"over").unwrap();
        assert_eq!(layers.first("table.json").unwrap().1, b"over");
        assert!(Layers::new(&[]).is_none());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn two_writes_take_two_temporaries() {
        let path = Path::new("/data/defs/x.json");
        assert_ne!(temp_sibling(path), temp_sibling(path));
        assert!(temp_sibling(path).to_string_lossy().ends_with(".tmp"));
    }
}
