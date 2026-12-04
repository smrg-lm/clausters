//! On-disk persistence of compiled defs, reloaded when the server starts.
//!
//! All persisted definitions live under a `defs/` subdirectory of the data
//! directory, one subdirectory per kind, so the data directory itself stays
//! free for other persistent aspects (`midi.json`, `boot.json`, and whatever
//! comes later):
//!
//! - `defs/synthdefs/<name>.json` -- the `SynthDefSpec` JSON of a `/def_send synth`
//!   UGen graph, stored verbatim. Reloading just re-parses and recompiles it
//!   (cheap); there is no compiled artifact to cache.
//! - `defs/faustdefs/<name>.json` -- a `crate::faust::record::FaustRecord`
//!   holding the original Faust source/JSON and metadata, plus a sibling
//!   `defs/faustdefs/<name>.<sha>.bc` bitcode cache (the "A" layer, see
//!   `faust::cache`). The JSON record is always the source of truth; the
//!   bitcode is a non-authoritative speed cache, which a page has none of.
//! - `defs/graphdefs/<name>.json` -- the `/def_send graph` GraphDef spec, verbatim.
//!
//! The original definition (the JSON) is the transparent source of truth in
//! both cases: it is what gets recompiled on a libfaust upgrade or a corrupt
//! cache. Writes are atomic (temp file + rename) so an interrupted startup
//! never leaves a half-written record.
//!
//! **A name identifies one def, across all three kinds.** Sending a def frees
//! the name in the other two -- last one wins -- so a stale record of another
//! kind can never shadow what a client just sent (see
//! [`DefStore::remove_other_kinds`]).
//!
//! **Ephemeral defs are not persisted.** A name starting with [`TMP_PREFIX`]
//! marks a def the client built to hold an expression that has no name of its
//! own (`clausters.defs.as_def`), and those must not accumulate in a store
//! that outlives the process: see [`is_ephemeral`].

use std::io;
use std::path::{Path, PathBuf};

use clausters_core::platform::files;
use clausters_core::platform::records::Layers;

/// Name prefix marking a def as **ephemeral**: built to carry an expression
/// rather than named by anyone, so it has no business outliving the process
/// that sent it. See [`is_ephemeral`].
pub const TMP_PREFIX: &str = "tmp_";

/// Whether `name` marks an ephemeral def -- one the server keeps in memory and
/// never writes to the persistent store.
///
/// The convention is the name itself rather than a wire flag, so it needs no
/// per-command argument and reads as what it is in a log line or a `/def_query`
/// listing. The cost is that a *user* def named `tmp_...` is ephemeral too;
/// that is the documented meaning of the prefix, not an accident.
pub fn is_ephemeral(name: &str) -> bool {
    name.starts_with(TMP_PREFIX)
}

/// Where an ephemeral def's unavoidable artifacts go: a subdirectory of the
/// OS temp directory, never the data directory. Only the Faust pair lands
/// here -- the record and its bitcode -- since a `/def_send synth` or `/def_send graph` has no
/// compiled artifact to keep; a replayed expression then still skips the
/// recompile while the persistent store stays clean, and the OS reclaims the
/// directory on its own schedule.
pub fn ephemeral_dir() -> PathBuf {
    std::env::temp_dir().join(EPHEMERAL_DIR)
}

/// The directory an ephemeral def's cache is kept in: under the OS temp
/// directory natively ([`ephemeral_dir`]), and at the root of the page's own
/// storage in a tab.
pub const EPHEMERAL_DIR: &str = "clausters-tmpdefs";

/// Resolves the data directory: an explicit `--data-dir`, then
/// `$CLAUSTERS_DATA_DIR`, then `clausters` in the platform's data folder --
/// the one the GUI host's store resolves too (`clausters_core::platform::folders`).
pub use clausters_core::platform::folders::data_dir as resolve_data_dir;

/// Which kind of def a name currently holds -- the argument to
/// [`DefStore::remove_other_kinds`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DefKind {
    Synth,
    Faust,
    Graph,
    Plugin,
}

/// The folders of the def kinds, under a data folder. They share one set of
/// names.
const SYNTHDEFS: &str = "defs/synthdefs";
const FAUSTDEFS: &str = "defs/faustdefs";
const GRAPHDEFS: &str = "defs/graphdefs";
const PLUGINDEFS: &str = "defs/plugindefs";
/// All four.
pub const KINDS: &[&str] = &[SYNTHDEFS, FAUSTDEFS, GRAPHDEFS, PLUGINDEFS];

/// The MIDI bindings, under a data folder.
const BINDINGS: &str = "midi.json";
/// The boot preset of standalone graphs, under a data folder.
const BOOT: &str = "boot.json";
/// Both, beside the folders of [`KINDS`].
pub const TABLES: &[&str] = &[BINDINGS, BOOT];

/// **The defs kept on disk**, or in a page's own storage
/// (`clausters_core::platform::files`), over one data folder or several ([`Layers`]): a
/// project's goes over the user's, its names hide the user's of any kind, and
/// it is the only one written. A folder is made at the first write into it.
pub struct DefStore {
    layers: Layers,
    synthdefs_dir: PathBuf,
    faustdefs_dir: PathBuf,
    graphdefs_dir: PathBuf,
    plugindefs_dir: PathBuf,
    /// `<data_dir>/midi.json` -- persisted MIDI bindings.
    bindings_path: PathBuf,
    /// Whether the bindings and the boot preset are kept too, or the defs
    /// alone ([`Self::defs_only`]).
    tables: bool,
}

impl DefStore {
    /// Opens the store of one data folder. Nothing is made until something is
    /// kept.
    pub fn open(data_dir: &Path) -> io::Result<Self> {
        Self::over(&[data_dir.to_path_buf()])
    }

    /// **Opens the store over `folders`**, the first one written and the rest
    /// read under it (`clausters_core::formats::project::Data::layers`). An error
    /// where there is none, or where the first is a file.
    pub fn over(folders: &[PathBuf]) -> io::Result<Self> {
        let layers = Layers::new(folders)
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no data folder"))?;
        let data_dir = layers.written();
        if files::metadata(data_dir).is_ok_and(|m| !m.is_dir) {
            return Err(io::Error::new(io::ErrorKind::NotADirectory, "not a folder"));
        }
        Ok(Self {
            synthdefs_dir: data_dir.join(SYNTHDEFS),
            faustdefs_dir: data_dir.join(FAUSTDEFS),
            graphdefs_dir: data_dir.join(GRAPHDEFS),
            plugindefs_dir: data_dir.join(PLUGINDEFS),
            bindings_path: data_dir.join(BINDINGS),
            layers,
            tables: true,
        })
    }

    /// **The defs and nothing else**: no MIDI binding is read or written and no
    /// graph starts, which are a server's. What an application's engine opens:
    /// it has no MIDI input to bind, and a graph that starts with the server
    /// would sound twice beside it.
    pub fn defs_only(mut self) -> Self {
        self.tables = false;
        self
    }

    /// **The record of the def named `name`**, its kind, its file and what is
    /// known of it, from the first folder that has one. Nothing is read.
    pub fn find(&self, name: &str) -> Option<(DefKind, PathBuf, files::Metadata)> {
        let (kind, path, known) = self.layers.find(name, KINDS)?;
        let kind = match kind {
            SYNTHDEFS => DefKind::Synth,
            FAUSTDEFS => DefKind::Faust,
            GRAPHDEFS => DefKind::Graph,
            _ => DefKind::Plugin,
        };
        Some((kind, path, known))
    }

    /// Every record of `kind` no folder above its own hides, as `(path, bytes)`.
    pub fn records(&self, kind: DefKind) -> Vec<(PathBuf, Vec<u8>)> {
        match kind {
            DefKind::Synth => self.load_synthdef_specs(),
            DefKind::Faust => self.load_faustdef_records(),
            DefKind::Graph => self.load_graphdef_specs(),
            DefKind::Plugin => self.load_plugindef_records(),
        }
    }

    /// The data folders, the one written first.
    pub fn folders(&self) -> &[PathBuf] {
        self.layers.folders()
    }

    /// The data folder the record at `path` is in.
    pub fn holding(&self, path: &Path) -> Option<&Path> {
        self.layers.holding(path)
    }

    /// Whether the record at `path` is in the folder this store writes: the
    /// one it may remove it from.
    pub fn writes(&self, path: &Path) -> bool {
        self.layers.writes(path)
    }

    /// Whether the folder written holds the Faust def `name`.
    pub fn writes_faustdef(&self, name: &str) -> bool {
        files::metadata(self.faustdefs_dir.join(file_name(name))).is_ok()
    }

    /// Every persisted plugin def's record, as `(path, raw JSON bytes)`:
    /// native references, retained when binaries are unavailable.
    pub fn load_plugindef_records(&self) -> Vec<(PathBuf, Vec<u8>)> {
        self.layers.read(PLUGINDEFS, KINDS)
    }

    /// Every persisted Faust def's record, as `(path, raw JSON bytes)`: what
    /// `faust::record` reads, its bitcode beside the record.
    pub fn load_faustdef_records(&self) -> Vec<(PathBuf, Vec<u8>)> {
        self.layers.read(FAUSTDEFS, KINDS)
    }

    /// Store a plugin def's `reference` and, when it was probed, the
    /// `surface` the probe found, so a restore need not load the plugin.
    pub fn save_plugindef(
        &self,
        name: &str,
        reference: &[u8],
        surface: Option<&[u8]>,
    ) -> io::Result<()> {
        let json = |bytes| {
            serde_json::from_slice::<serde_json::Value>(bytes)
                .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
        };
        let mut record = serde_json::json!({ "name": name, "reference": json(reference)? });
        if let Some(surface) = surface {
            record["surface"] = json(surface)?;
        }
        let record = serde_json::to_vec(&record)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        atomic_write(&self.plugindefs_dir.join(file_name(name)), &record)
    }
    pub fn remove_plugindef(&self, name: &str) {
        let _ = files::remove_file(self.plugindefs_dir.join(file_name(name)));
    }

    /// The Faust def directory this store writes, where `faust::cache` keeps
    /// records and bitcode.
    pub fn faustdefs_dir(&self) -> &Path {
        &self.faustdefs_dir
    }

    fn synthdef_path(&self, name: &str) -> PathBuf {
        self.synthdefs_dir.join(file_name(name))
    }

    /// Stores a `/def_send synth` SynthDef's spec JSON verbatim. Best-effort: errors
    /// are returned so the caller can log them, never fatal.
    pub fn save_synthdef(&self, name: &str, spec_json: &[u8]) -> io::Result<()> {
        atomic_write(&self.synthdef_path(name), spec_json)
    }

    /// Removes a persisted SynthDef (no error if absent).
    pub fn remove_synthdef(&self, name: &str) {
        let _ = files::remove_file(self.synthdef_path(name));
    }

    /// Reads every persisted SynthDef spec as `(path, raw JSON bytes)`, to be
    /// fed back through the normal `/def_send synth` path on startup.
    /// Unreadable entries are skipped. The path travels with the bytes because
    /// a spec that no longer compiles has to be nameable -- both in the warning
    /// and to whoever drops it.
    pub fn load_synthdef_specs(&self) -> Vec<(PathBuf, Vec<u8>)> {
        self.layers.read(SYNTHDEFS, KINDS)
    }

    fn graphdef_path(&self, name: &str) -> PathBuf {
        self.graphdefs_dir.join(file_name(name))
    }

    /// Stores a `/def_send graph` GraphDef's spec JSON verbatim. Like a
    /// SynthDef, the JSON is the transparent source of truth; there is no
    /// compiled artifact (a GraphDef only references other defs).
    pub fn save_graphdef(&self, name: &str, spec_json: &[u8]) -> io::Result<()> {
        atomic_write(&self.graphdef_path(name), spec_json)
    }

    /// Removes a persisted GraphDef (no error if absent).
    pub fn remove_graphdef(&self, name: &str) {
        let _ = files::remove_file(self.graphdef_path(name));
    }

    /// Frees `name` in every def kind **except** `keep`, in the folder written.
    /// In one under it the name is hidden whatever its kind.
    ///
    /// A name identifies one def, so a def arriving under a name another kind
    /// holds replaces it rather than sitting beside it. Without this the two
    /// records both survive a restart and the reload order decides which one
    /// answers -- which is how a stale mono SynthDef came to shadow a stereo
    /// FaustDef of the same name and report the wrong bus usage.
    pub fn remove_other_kinds(&self, name: &str, keep: DefKind) {
        if keep != DefKind::Plugin {
            self.remove_plugindef(name);
        }
        if keep != DefKind::Synth {
            self.remove_synthdef(name);
        }
        if keep != DefKind::Graph {
            self.remove_graphdef(name);
        }
        #[cfg(feature = "faust")]
        if keep != DefKind::Faust {
            crate::faust::forget(&self.faustdefs_dir, name);
        }
    }

    /// Reads every persisted GraphDef spec as `(path, raw JSON bytes)` for the
    /// startup reload, fed back through the normal `/def_send graph` path.
    pub fn load_graphdef_specs(&self) -> Vec<(PathBuf, Vec<u8>)> {
        self.layers.read(GRAPHDEFS, KINDS)
    }

    /// Writes the MIDI bindings to `midi.json`. Best-effort: the caller
    /// logs an error, never fatal.
    pub fn save_bindings(&self, bindings: &[crate::midi::PersistedBinding]) -> io::Result<()> {
        if !self.tables {
            return Ok(());
        }
        let json = serde_json::to_vec_pretty(bindings).map_err(io::Error::other)?;
        atomic_write(&self.bindings_path, &json)
    }

    /// Reads the persisted MIDI bindings (empty if absent or unreadable), whole
    /// from the first folder that has them: one is learned against the others.
    pub fn load_bindings(&self) -> Vec<crate::midi::PersistedBinding> {
        self.table(BINDINGS)
            .and_then(|(_, b)| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    /// Reads the boot preset of standalone graphs (empty if absent), whole from
    /// the first folder that has one. The file
    /// is authored by the user / a client; the server only reads it.
    pub fn load_boot(&self) -> Vec<crate::osc::graphdef::BootInstance> {
        self.table(BOOT)
            .and_then(|(_, b)| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    fn table(&self, name: &str) -> Option<(PathBuf, Vec<u8>)> {
        self.layers.first(name).filter(|_| self.tables)
    }
}

/// The record's file and its safe writes, shared with the GUI host's store
/// (`clausters_core::platform::records`).
pub use clausters_core::platform::records::{
    atomic_write, file_name, read_json_files, sanitize_name, temp_sibling,
};
