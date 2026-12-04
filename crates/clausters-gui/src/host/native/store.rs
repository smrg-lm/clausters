//! On-disk persistence of GuiDefs -- the GUI counterpart of the server's def store.
//!
//! A GuiDef persists the same way a `SynthDef`/`GraphDef` does on the server
//! (`crates/clausters-server/src/server/defstore.rs`): JSON under a `defs/` subdirectory of the data
//! folder, keyed by name, the JSON being the transparent source of truth. The
//! GUI keeps its own small store rather than linking the server's -- the same
//! independence the rest of the gui crate holds -- over the **same** data
//! folders, found by the same rule (`clausters_core::formats::project::Data`),
//! so SynthDefs (`defs/synthdefs`), GraphDefs (`defs/graphdefs`) and GuiDefs
//! (`defs/guidefs`) sit side by side.
//!
//! A GuiDef is identified on the wire by an integer id (`/gui_def <id> ...`), so a
//! saved record carries both the id and the verbatim tree JSON: `{ "id": <i32>,
//! "gui": <tree> }`. Loading replays it as a `/gui_def`.

use std::io;
use std::path::{Path, PathBuf};

use clausters_core::platform::records::{Layers, atomic_write};

use super::super::guistore;

/// The record and the file name, kept in the store every platform shares.
pub use super::super::guistore::{SavedGuiDef, sanitize_name};

/// **The GuiDefs kept on disk**, under `defs/guidefs` of one data folder or of
/// several ([`Layers`]): a project's goes over the user's and is the only one
/// written. The folder is made at the first GuiDef kept.
pub struct GuiStore {
    layers: Layers,
}

impl GuiStore {
    /// Opens the store of one data folder.
    pub fn open(data_dir: &Path) -> io::Result<Self> {
        Self::over(&[data_dir.to_path_buf()])
    }

    /// Opens the store over `folders`, the first one written and the rest read
    /// under it; an error where there is none.
    pub fn over(folders: &[PathBuf]) -> io::Result<Self> {
        let layers = Layers::new(folders)
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no data folder"))?;
        Ok(Self { layers })
    }

    /// The data folders, the one written first.
    pub fn folders(&self) -> &[PathBuf] {
        self.layers.folders()
    }

    /// The data folder the GuiDef `name` is read from, with whatever was kept
    /// beside it.
    pub fn folder_of(&self, name: &str) -> Option<&Path> {
        let (path, _) = self.layers.first(&record_at(name))?;
        self.layers.holding(&path)
    }

    /// Persists GuiDef `id` (its verbatim tree JSON) under `name`.
    pub fn save(&self, name: &str, id: i32, tree_json: &[u8]) -> io::Result<()> {
        let bytes = guistore::record(id, tree_json)?;
        atomic_write(&self.layers.written().join(record_at(name)), &bytes)
    }

    /// Loads the GuiDef saved under `name`: its id and tree JSON (ready to replay
    /// as a `/gui_def`).
    pub fn load(&self, name: &str) -> io::Result<(i32, Vec<u8>)> {
        let (_, bytes) = self.layers.first(&record_at(name)).ok_or_else(|| {
            io::Error::new(io::ErrorKind::NotFound, format!("no GuiDef named {name:?}"))
        })?;
        guistore::read_record(&bytes)
    }

    /// The names of every persisted GuiDef (file stems, sorted).
    pub fn list(&self) -> Vec<String> {
        let mut names: Vec<String> = self
            .layers
            .read(guistore::GUIDEFS, &[guistore::GUIDEFS])
            .into_iter()
            .filter_map(|(path, _)| {
                path.file_stem()
                    .and_then(|s| s.to_str())
                    .map(str::to_string)
            })
            .collect();
        names.sort();
        names
    }
}

/// The disk's store over `folders`, as a host opens it in each project
/// ([`Host::keep_defs`](super::super::Host::keep_defs)).
pub fn open(folders: &[PathBuf]) -> io::Result<Box<dyn super::super::DefStore>> {
    Ok(Box::new(GuiStore::over(folders)?))
}

/// Where the GuiDef `name` is kept, under a data folder.
fn record_at(name: &str) -> String {
    format!("{}/{}", guistore::GUIDEFS, guistore::file_name(name))
}

/// The filesystem store is the native fill of the [`DefStore`](super::super::DefStore)
/// seam: the protocol dispatch persists named GuiDefs and serves `/gui_load`
/// through this trait, so it never names the filesystem directly (a page's
/// host keeps its own, in the page's storage).
impl super::super::DefStore for GuiStore {
    fn save(&self, name: &str, id: i32, tree_json: &[u8]) -> io::Result<()> {
        GuiStore::save(self, name, id, tree_json)
    }

    fn load(&self, name: &str) -> io::Result<(i32, Vec<u8>)> {
        GuiStore::load(self, name)
    }
}

/// The GuiDef root's `boot` messages -- moved to the platform-agnostic
/// [`bundle`](super::super::bundle) module (the browser bundle boot needs it too);
/// re-exported so the native standalone path keeps its `store::` spelling.
pub use super::super::bundle::boot_messages;

#[cfg(test)]
mod tests {
    use super::*;
    use clausters_core::wire::osc::OscType;

    fn temp_dir() -> PathBuf {
        let mut p = std::env::temp_dir();
        p.push(format!("clausters_gui_store_{}", std::process::id()));
        p.push(format!("{:?}", std::time::Instant::now()));
        p
    }

    /// A save writes through a temporary of its own, as the server's store
    /// does: a fixed `<name>.tmp` was the same file for two hosts sharing a
    /// data directory, so whatever stood there (another host's half-written
    /// temporary, or a folder of that name) made the save fail.
    #[test]
    fn a_save_does_not_write_through_a_fixed_temporary() {
        let dir = temp_dir();
        let store = GuiStore::open(&dir).unwrap();
        std::fs::create_dir_all(dir.join("defs/guidefs/inst.tmp")).unwrap();
        store.save("inst", 7, br#"{"type":"window"}"#).unwrap();
        assert_eq!(store.load("inst").unwrap().0, 7);
    }

    #[test]
    fn save_then_load_round_trips_id_and_tree() {
        let dir = temp_dir();
        let store = GuiStore::open(&dir).unwrap();
        let tree =
            br#"{"type":"window","name":"inst","children":[{"id":10,"type":"knob","value":0.5}]}"#;
        store.save("inst", 7, tree).unwrap();

        let (id, json) = store.load("inst").unwrap();
        assert_eq!(id, 7);
        // The reloaded tree parses back to the same structure (int/float kept).
        let v: serde_json::Value = serde_json::from_slice(&json).unwrap();
        assert_eq!(v["type"], "window");
        assert_eq!(v["children"][0]["value"], 0.5);
        assert_eq!(store.list(), vec!["inst".to_string()]);

        std::fs::remove_dir_all(&dir).ok();
    }

    /// A project's GuiDefs go over the user's and are the ones written; what is
    /// only read makes no folder.
    #[test]
    fn a_project_s_guidef_hides_the_user_s() {
        let dir = temp_dir();
        let (project, user) = (dir.join("project"), dir.join("user"));
        let both = [project.clone(), user.clone()];
        let tree = br#"{"type":"window"}"#;
        GuiStore::open(&user).unwrap().save("a", 1, tree).unwrap();
        let store = GuiStore::over(&both).unwrap();
        assert_eq!(store.load("a").unwrap().0, 1);
        assert_eq!(store.folder_of("a"), Some(user.as_path()));
        assert!(!project.exists(), "nothing is made to read");
        store.save("a", 2, tree).unwrap();
        assert_eq!(store.load("a").unwrap().0, 2);
        assert_eq!(store.list(), ["a"]);
        assert_eq!(GuiStore::open(&user).unwrap().load("a").unwrap().0, 1);
        assert!(GuiStore::over(&[]).is_err());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn loading_a_missing_name_is_an_error() {
        let dir = temp_dir();
        let store = GuiStore::open(&dir).unwrap();
        assert!(store.load("nope").is_err());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn boot_messages_parse_with_the_int_float_distinction() {
        let json = br#"{"type":"window","boot":[
            ["/synth_new","drone",1000,0,0],
            ["/node_set",1000,"amp",0.2]
        ]}"#;
        let msgs = boot_messages(json);
        assert_eq!(msgs.len(), 2);
        assert_eq!(msgs[0].addr, "/synth_new");
        // Node ids stay integers; the amp is a float.
        assert_eq!(msgs[0].args[1], OscType::Int(1000));
        assert_eq!(msgs[1].args[2], OscType::Float(0.2));
        // A GuiDef without `boot` yields nothing.
        assert!(boot_messages(br#"{"type":"window"}"#).is_empty());
    }

    #[test]
    fn sanitize_keeps_safe_chars_and_escapes_the_rest() {
        assert_eq!(sanitize_name("My Inst/2"), "My%20Inst%2F2");
        assert_eq!(sanitize_name("a.b-c_1"), "a.b-c_1");
    }
}
