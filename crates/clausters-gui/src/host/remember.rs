//! **What windows were last left as**, by the key each one names: its
//! size, and the kept state of the widgets in it that name theirs.
//!
//! A window opens at the size its def declares, and a redefinition keeps
//! what a person did to it; this is what survives the window. It is keyed by
//! what the window is, which only its owner can name: a window's `remember`
//! prop. An application names its kind (the multitrack, the audio editor), a
//! script whatever key it likes. Inside the window, each widget that names
//! itself (its own `remember`, `crate::host::widget::kept`) keeps under that
//! name the state its element declares, as the props a `/gui_set` takes:
//! this memory holds them as they were handed to it and names no field, so
//! an element added later is kept with nothing written here.
//!
//! A size is kept in **logical** pixels, so a window moved to a display of
//! another density opens at the same extent there. The memory is a small
//! JSON object, `{"key": {"size": [w, h], "widgets": {"name": {...}}}}`,
//! read tolerantly: the older `{"key": [w, h]}` is a size, and a field it
//! does not know is kept as it was. It is written when a window that
//! changed it closes and when the host ends, where its [`Record`] keeps it:
//! natively a file beside the user configuration, in a page its storage. A
//! host with none (headless, under a test) remembers for as long as it runs.

use std::collections::BTreeMap;
#[cfg(not(target_arch = "wasm32"))]
use std::path::PathBuf;

use serde_json::{Map, Value, json};

/// **Where the memory is kept**: bytes read once and written whole.
pub trait Record: Send {
    /// What is kept, `None` while it cannot be read yet (a page's storage,
    /// read as the page starts) or where nothing is.
    fn read(&self) -> Option<Vec<u8>>;
    /// Keeps `bytes`.
    fn write(&self, bytes: Vec<u8>) -> Result<(), String>;
}

/// **The memory in a file of the disk**, written whole or not at all.
#[cfg(not(target_arch = "wasm32"))]
pub struct FileRecord(pub PathBuf);

#[cfg(not(target_arch = "wasm32"))]
impl Record for FileRecord {
    fn read(&self) -> Option<Vec<u8>> {
        std::fs::read(&self.0).ok()
    }
    fn write(&self, bytes: Vec<u8>) -> Result<(), String> {
        clausters_core::platform::records::atomic_write(&self.0, &bytes)
            .map_err(|e| format!("{}: {e}", self.0.display()))
    }
}

/// The file the native host keeps the memory in: `windows.json` beside
/// the user configuration (`$XDG_CONFIG_HOME/clausters/`), so the key table
/// and what the windows were left as are in one place.
#[cfg(not(target_arch = "wasm32"))]
pub fn default_path() -> Option<PathBuf> {
    let config = clausters_core::formats::config::user_config_path()?;
    Some(config.parent()?.join(FILE))
}

/// The memory's file, under the user configuration or a page's storage.
pub const FILE: &str = "windows.json";

/// **What one window was left as**: its size, the kept state of its
/// widgets by their names, and whatever else a later version wrote.
#[derive(Debug, Clone, Default, PartialEq)]
struct Left {
    size: Option<(u32, u32)>,
    widgets: Map<String, Value>,
    rest: Map<String, Value>,
}

/// What windows were last left as, keyed by their `remember` prop.
#[derive(Default)]
pub struct Remembered {
    windows: BTreeMap<String, Left>,
    /// Where the memory is kept, or `None` for a host that keeps none.
    record: Option<Box<dyn Record>>,
    /// Whether what the record keeps was read in.
    read: bool,
    /// Something moved since the memory was last written.
    changed: bool,
}

impl std::fmt::Debug for Remembered {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Remembered")
            .field("windows", &self.windows)
            .field("kept", &self.record.is_some())
            .finish()
    }
}

impl Remembered {
    /// The memory `record` keeps, read now where it can be.
    pub fn kept_by(record: Box<dyn Record>) -> Remembered {
        let mut remembered = Remembered {
            record: Some(record),
            ..Remembered::default()
        };
        remembered.read_in();
        remembered
    }

    /// The memory kept at `path`, read now: a missing or unreadable file is
    /// a memory with nothing in it yet.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn at(path: PathBuf) -> Remembered {
        Remembered::kept_by(Box::new(FileRecord(path)))
    }

    /// **What the record keeps, read in once it can be**: under what this
    /// run already holds, which is newer. Every change reads it first, and
    /// so does the host before it lays what was kept over a window.
    pub fn read_in(&mut self) {
        if self.read {
            return;
        }
        let Some(bytes) = self.record.as_ref().and_then(|r| r.read()) else {
            return;
        };
        self.read = true;
        for (key, left) in parse(&bytes) {
            self.windows.entry(key).or_insert(left);
        }
    }

    /// The size the window keyed `key` was last left at, logical, as far as
    /// the record was read in ([`Remembered::read_in`]).
    pub fn size(&self, key: &str) -> Option<(u32, u32)> {
        self.windows.get(key).and_then(|left| left.size)
    }

    /// The window keyed `key` is now `size` logical pixels.
    pub fn set_size(&mut self, key: &str, size: (u32, u32)) {
        self.read_in();
        let size = (size.0.max(1), size.1.max(1));
        let left = self.windows.entry(key.to_string()).or_default();
        if left.size != Some(size) {
            left.size = Some(size);
            self.changed = true;
        }
    }

    /// **The kept state of the widgets of the window keyed `key`**, by
    /// their names, as they were handed to [`Remembered::keep_widgets`].
    pub fn widgets(&mut self, key: &str) -> Map<String, Value> {
        self.read_in();
        self.windows
            .get(key)
            .map(|left| left.widgets.clone())
            .unwrap_or_default()
    }

    /// **The window keyed `key` left its widgets as `widgets`**, by their
    /// names: each replaces what was kept under its name, and a name not
    /// among them (a widget the window did not hold this time) keeps what
    /// it had.
    pub fn keep_widgets(&mut self, key: &str, widgets: Map<String, Value>) {
        self.read_in();
        let left = self.windows.entry(key.to_string()).or_default();
        for (name, state) in widgets {
            if left.widgets.get(&name) != Some(&state) {
                left.widgets.insert(name, state);
                self.changed = true;
            }
        }
    }

    /// Writes the memory if something moved since it was last written. A
    /// failure is logged and the memory stays as it is, to be written again.
    pub fn save(&mut self) {
        if !self.changed {
            return;
        }
        let Some(record) = &self.record else {
            self.changed = false;
            return;
        };
        match record.write(to_bytes(&self.windows)) {
            Ok(()) => self.changed = false,
            Err(e) => tracing::warn!("windows: not kept: {e}"),
        }
    }
}

/// The memory's text, read tolerantly.
fn parse(bytes: &[u8]) -> BTreeMap<String, Left> {
    let Ok(Value::Object(map)) = serde_json::from_slice(bytes) else {
        return BTreeMap::new();
    };
    let dim = |v: &Value| v.as_u64().and_then(|n| u32::try_from(n).ok());
    let size = |v: &Value| {
        let pair = v.as_array()?;
        Some((dim(pair.first()?)?, dim(pair.get(1)?)?))
    };
    map.into_iter()
        .filter_map(|(key, v)| {
            let left = match v {
                // the older shape: a size alone
                Value::Array(_) => Left {
                    size: Some(size(&v)?),
                    ..Left::default()
                },
                Value::Object(mut o) => Left {
                    size: o.remove("size").as_ref().and_then(size),
                    widgets: match o.remove("widgets") {
                        Some(Value::Object(widgets)) => widgets,
                        _ => Map::new(),
                    },
                    rest: o,
                },
                _ => return None,
            };
            Some((key, left))
        })
        .collect()
}

fn to_bytes(windows: &BTreeMap<String, Left>) -> Vec<u8> {
    let map: Map<String, Value> = windows
        .iter()
        .map(|(key, left)| {
            let mut o = left.rest.clone();
            if let Some((w, h)) = left.size {
                o.insert("size".into(), json!([w, h]));
            }
            if !left.widgets.is_empty() {
                o.insert("widgets".into(), Value::Object(left.widgets.clone()));
            }
            (key.clone(), Value::Object(o))
        })
        .collect();
    serde_json::to_vec_pretty(&Value::Object(map)).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    /// A record in memory, shared with the test.
    #[derive(Clone, Default)]
    struct Held(Arc<Mutex<Option<Vec<u8>>>>);

    impl Record for Held {
        fn read(&self) -> Option<Vec<u8>> {
            self.0.lock().unwrap().clone()
        }
        fn write(&self, bytes: Vec<u8>) -> Result<(), String> {
            *self.0.lock().unwrap() = Some(bytes);
            Ok(())
        }
    }

    #[test]
    fn a_size_and_the_widgets_survive_the_record() {
        let held = Held::default();
        let mut memory = Remembered::kept_by(Box::new(held.clone()));
        assert_eq!(memory.size("multitrack"), None);
        memory.set_size("multitrack", (900, 540));
        memory.keep_widgets(
            "multitrack",
            serde_json::from_value(json!({"tracks": {"view_len": 4.0}})).unwrap(),
        );
        memory.save();
        let mut again = Remembered::kept_by(Box::new(held));
        assert_eq!(again.size("multitrack"), Some((900, 540)));
        assert_eq!(again.widgets("multitrack")["tracks"]["view_len"], 4.0);
    }

    /// **A widget the window did not hold this time keeps what it had**, and
    /// a field this version does not know is written back as it was read.
    #[test]
    fn what_is_not_handed_again_is_kept() {
        let held = Held(Arc::new(Mutex::new(Some(
            br#"{"a":{"size":[10,20],"widgets":{"x":{"index":2}},"later":1},"b":[3,4]}"#.to_vec(),
        ))));
        let mut memory = Remembered::kept_by(Box::new(held.clone()));
        assert_eq!(memory.size("b"), Some((3, 4)), "the older shape");
        memory.keep_widgets(
            "a",
            serde_json::from_value(json!({"y": {"value": 1}})).unwrap(),
        );
        memory.save();
        let written: Value = serde_json::from_slice(&held.read().unwrap()).unwrap();
        assert_eq!(written["a"]["widgets"]["x"]["index"], 2);
        assert_eq!(written["a"]["widgets"]["y"]["value"], 1);
        assert_eq!(written["a"]["later"], 1);
        assert_eq!(written["b"]["size"], json!([3, 4]));
    }

    /// **A record read late** (a page's storage) is read in under what the
    /// run already holds.
    #[test]
    fn a_record_read_late_is_read_under_what_the_run_holds() {
        let held = Held::default();
        let mut memory = Remembered::kept_by(Box::new(held.clone()));
        memory.set_size("a", (5, 6));
        *held.0.lock().unwrap() = Some(br#"{"a":[1,2],"b":[3,4]}"#.to_vec());
        memory.read_in();
        assert_eq!(memory.size("a"), Some((5, 6)), "this run's is newer");
        assert_eq!(memory.size("b"), Some((3, 4)));
    }

    #[test]
    fn a_broken_entry_is_skipped() {
        let read = parse(br#"{"a":[10,20],"b":"x","c":[1],"d":[-1,4]}"#);
        assert_eq!(read.len(), 1);
        assert_eq!(read["a"].size, Some((10, 20)));
    }
}

/// **What each project was left as**, by its folder: one opaque entry per
/// owner that keeps something of it (`/gui_keep`), under the owner's own
/// key -- the host's own ([`HOST_ENTRY`]), an editor's, a script's.
///
/// Kept **among the user's data, never in the project's folder**: what a
/// person had open is not the project's, and a project shared or put under
/// version control carries none of it. Like [`Remembered`] it names no
/// field of an entry, reads its record tolerantly (a project or an entry it
/// cannot read is left out, the rest kept) and is written whole where its
/// [`Record`] keeps it: natively `projects.json` in the data directory, in a
/// page its storage. A host with none keeps it for as long as it runs.
#[derive(Default)]
pub struct Projects {
    projects: BTreeMap<String, Map<String, Value>>,
    record: Option<Box<dyn Record>>,
    read: bool,
    changed: bool,
}

/// The file the projects' entries are kept in.
pub const PROJECTS_FILE: &str = "projects.json";

/// **The key the host keeps its own entry of a project under**: the
/// applications' windows that were open over it.
pub const HOST_ENTRY: &str = "host";

/// The file the native host keeps the projects' entries in: `projects.json`
/// in the data directory (`$XDG_DATA_HOME/clausters/`).
#[cfg(not(target_arch = "wasm32"))]
pub fn projects_path() -> Option<PathBuf> {
    Some(clausters_core::platform::folders::data_dir(None)?.join(PROJECTS_FILE))
}

impl Projects {
    /// The entries `record` keeps, read now (or once it can be).
    pub fn kept_by(record: Box<dyn Record>) -> Projects {
        let mut projects = Projects {
            record: Some(record),
            ..Projects::default()
        };
        projects.read_in();
        projects
    }

    /// The entries kept at `path`.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn at(path: PathBuf) -> Projects {
        Projects::kept_by(Box::new(FileRecord(path)))
    }

    /// What the record keeps, read in under what this run holds.
    fn read_in(&mut self) {
        if self.read {
            return;
        }
        let Some(bytes) = self.record.as_ref().and_then(|r| r.read()) else {
            return;
        };
        self.read = true;
        let Ok(Value::Object(kept)) = serde_json::from_slice::<Value>(&bytes) else {
            return;
        };
        for (folder, entries) in kept {
            if let Value::Object(entries) = entries {
                let held = self.projects.entry(folder).or_default();
                for (key, entry) in entries {
                    held.entry(key).or_insert(entry);
                }
            }
        }
    }

    /// **What `key` keeps of the project at `folder`**, none where it keeps
    /// nothing yet.
    pub fn entry(&mut self, folder: &str, key: &str) -> Option<Value> {
        self.read_in();
        self.projects.get(folder)?.get(key).cloned()
    }

    /// **`key` keeps `entry` of the project at `folder`**, or nothing more
    /// (`None`); written now with `save`, or with the next that is.
    pub fn keep(&mut self, folder: &str, key: &str, entry: Option<Value>, save: bool) {
        self.read_in();
        let held = self.projects.entry(folder.to_string()).or_default();
        let before = held.get(key).cloned();
        match entry {
            Some(entry) => {
                held.insert(key.to_string(), entry);
            }
            None => {
                held.remove(key);
            }
        }
        if held.is_empty() {
            self.projects.remove(folder);
        }
        let after = self
            .projects
            .get(folder)
            .and_then(|held| held.get(key))
            .cloned();
        self.changed |= after != before;
        if save && self.changed {
            self.save();
        }
    }

    /// Writes the entries where they are kept, if they changed.
    fn save(&mut self) {
        let Some(record) = &self.record else {
            self.changed = false;
            return;
        };
        let text = serde_json::to_vec_pretty(&self.projects).unwrap_or_default();
        match record.write(text) {
            Ok(()) => self.changed = false,
            Err(e) => tracing::warn!("projects: not kept: {e}"),
        }
    }
}

#[cfg(test)]
mod project_tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    /// A record in memory, shared with the test.
    #[derive(Clone, Default)]
    struct Held(Arc<Mutex<Option<Vec<u8>>>>);

    impl Record for Held {
        fn read(&self) -> Option<Vec<u8>> {
            self.0.lock().unwrap().clone()
        }
        fn write(&self, bytes: Vec<u8>) -> Result<(), String> {
            *self.0.lock().unwrap() = Some(bytes);
            Ok(())
        }
    }

    /// An entry is kept by project and by owner, survives the record, and
    /// one taken away leaves the others; what cannot be read is left out.
    #[test]
    fn a_project_keeps_each_owners_entry() {
        let held = Held::default();
        let mut projects = Projects::kept_by(Box::new(held.clone()));
        projects.keep("/p", "editor", Some(json!({"open": ["a.py"]})), true);
        projects.keep("/p", HOST_ENTRY, Some(json!({"windows": []})), true);
        projects.keep("/q", "editor", Some(json!(1)), true);
        let mut again = Projects::kept_by(Box::new(held.clone()));
        assert_eq!(again.entry("/p", "editor"), Some(json!({"open": ["a.py"]})));
        assert_eq!(again.entry("/q", "editor"), Some(json!(1)));
        again.keep("/p", "editor", None, true);
        assert_eq!(again.entry("/p", "editor"), None);
        assert!(again.entry("/p", HOST_ENTRY).is_some());

        let broken = Held(Arc::new(Mutex::new(Some(
            b"{\"/p\": 3, \"/r\": {\"k\": 2}}".to_vec(),
        ))));
        let mut read = Projects::kept_by(Box::new(broken));
        assert_eq!(read.entry("/p", "k"), None);
        assert_eq!(read.entry("/r", "k"), Some(json!(2)));
    }
}
