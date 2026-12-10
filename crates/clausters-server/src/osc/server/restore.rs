//! **The defs a server restores from its store**: every one of them when the
//! store is attached, and one by name when what is about to play names it.
//!
//! A server reads its store once, as it starts. An application's engine reads
//! it again: a script with a server of its own sends a def, that server writes
//! it, and the application's next play looks the names it uses up
//! ([`OscServer::refresh_defs`]). What was read is told by the record's file,
//! its length and its time, so a name with nothing new reads nothing.
//!
//! A Faust def is compiled by its thread, so one that was read may not be there
//! yet ([`OscServer::awaits_defs`]).

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use super::*;
use crate::server::defstore::sanitize_name;

/// The def's name as the store spells it: the file stem, which is what
/// `DefStore` writes a def under.
fn def_name(path: &std::path::Path) -> std::borrow::Cow<'_, str> {
    path.file_stem()
        .map(|s| s.to_string_lossy())
        .unwrap_or_else(|| path.to_string_lossy())
}

/// The record a def was read from, and the file as it was then.
#[derive(Clone, Debug, PartialEq)]
struct Stamp {
    path: PathBuf,
    len: u64,
    modified: Option<f64>,
}

impl Stamp {
    fn new(path: PathBuf, known: &clausters_core::platform::files::Metadata) -> Stamp {
        Stamp {
            path,
            len: known.len,
            modified: known.modified_ms,
        }
    }
}

/// **What was restored from the store**, by the stem its record is kept under.
#[derive(Debug, Default)]
pub(in crate::osc::server) struct Restored {
    stamps: HashMap<String, Stamp>,
    /// The Faust defs read and not compiled yet, by name, with how many times
    /// each was read since.
    awaited: HashMap<String, usize>,
    /// The ones of a store given up before they were compiled: what lands of
    /// them first is that store's, and nobody's.
    given_up: HashMap<String, usize>,
}

impl Restored {
    /// The compile of `name` ended, either way. Answers whether it is the def
    /// of the store there is, and not of one given up meanwhile.
    #[cfg(feature = "faust")]
    pub(in crate::osc::server) fn landed(&mut self, name: &str) -> bool {
        let one_less = |of: &mut HashMap<String, usize>| {
            let Some(left) = of.get_mut(name) else {
                return false;
            };
            *left -= 1;
            if *left == 0 {
                of.remove(name);
            }
            true
        };
        // compiled in the order they were asked, so the older ones land first
        !one_less(&mut self.given_up) && one_less(&mut self.awaited)
    }

    /// Everything restored is given up, what is being compiled with it.
    /// Answers the stems that were.
    fn give_up(&mut self) -> HashMap<String, Stamp> {
        for (name, times) in self.awaited.drain() {
            *self.given_up.entry(name).or_default() += times;
        }
        std::mem::take(&mut self.stamps)
    }
}

/// Whether this build has the def family of `kind`.
const fn has_family(kind: DefKind) -> bool {
    match kind {
        DefKind::Synth => cfg!(feature = "synth"),
        DefKind::Faust => cfg!(feature = "faust"),
        DefKind::Graph => true,
        DefKind::Plugin => cfg!(all(
            any(feature = "plugin-clap", feature = "plugin-vst3"),
            target_os = "linux"
        )),
    }
}

impl OscServer {
    /// Enables on-disk persistence and reloads whatever defs the store
    /// already holds. SynthDefs are recompiled inline (cheap); Faust defs are
    /// queued on the compiler thread, restoring from the bitcode cache when
    /// possible, so the socket starts serving immediately and the library
    /// loads incrementally.
    ///
    /// Attached again, over other folders, the defs of the store before are
    /// given up first.
    pub fn attach_store(&mut self, store: DefStore) {
        self.give_up_restored();
        let mut dead: Vec<PathBuf> = Vec::new();
        // GraphDefs load after the synth/faust defs (their members may
        // reference those names); validation is structural, so any still-
        // missing member only fails later at /graph_new.
        for kind in [
            DefKind::Synth,
            DefKind::Faust,
            DefKind::Plugin,
            DefKind::Graph,
        ] {
            let records = store.records(kind);
            if !has_family(kind) {
                // A bundle's defs of a family this build lacks are inert: say it
                // once, so a standalone does not look like it "lost" instruments.
                if !records.is_empty() && kind != DefKind::Plugin {
                    warn!(
                        "persisted {kind:?}Defs found but this build lacks the `{}` feature; \
                         skipping them",
                        format!("{kind:?}").to_lowercase()
                    );
                }
                continue;
            }
            for (path, bytes) in records {
                if self.own_defs.contains(&*def_name(&path)) {
                    continue;
                }
                let restored = self.restore_def(kind, &path, bytes, &store);
                if let Ok(known) = clausters_core::platform::files::metadata(&path) {
                    self.restored.stamps.insert(
                        def_name(&path).into_owned(),
                        Stamp::new(path.clone(), &known),
                    );
                }
                let Err(e) = restored else { continue };
                if kind == DefKind::Plugin {
                    warn!(
                        "persisted plugin def '{}' unavailable: {e}; retained unless --prune-defs is requested",
                        path.display()
                    );
                    if self.prune_dead_defs {
                        dead.push(path);
                    }
                } else {
                    warn!(
                        "persisted {kind:?}Def '{}' failed to load: {e}",
                        def_name(&path)
                    );
                    dead.push(path);
                }
            }
        }
        self.retire_dead_defs(&dead, &store);
        // Boot order: defs -> graphdefs -> bindings -> boot preset, so a
        // binding's instrument and a boot graph's name already resolve.
        for pb in store.load_bindings() {
            let channel = pb.channel;
            let mut cmds = Vec::new();
            match self.translator.restore_binding(pb, &mut cmds) {
                Ok(()) => self.ship_boot_cmds(cmds),
                Err(e) => warn!("persisted MIDI binding (channel {channel}) failed: {e}"),
            }
        }
        for boot in store.load_boot() {
            let mut args = vec![
                OscType::String(boot.graph.clone()),
                OscType::Int(-1),
                OscType::Int(0),
                OscType::Int(0),
            ];
            for (port, value) in boot.ports {
                args.push(OscType::String(port));
                args.push(OscType::Float(value));
            }
            let msg = OscMessage {
                addr: "/graph_new".into(),
                args,
            };
            let mut cmds = Vec::new();
            match self.translator.translate(&msg, &mut cmds) {
                Ok(()) => self.ship_boot_cmds(cmds),
                Err(e) => warn!("boot graph '{}' failed: {e}", boot.graph),
            }
        }
        self.store = Some(store);
    }

    /// **One record read into the def it keeps**, of a family this build has. A
    /// Faust def is queued on its compiler thread, and is there when it lands.
    fn restore_def(
        &mut self,
        kind: DefKind,
        path: &Path,
        bytes: Vec<u8>,
        store: &DefStore,
    ) -> Result<(), String> {
        match kind {
            DefKind::Synth => self.translator.d_recv(&[OscType::Blob(bytes)]).map(drop),
            DefKind::Graph => self.translator.d_graph(&[OscType::Blob(bytes)]).map(drop),
            DefKind::Faust => self.restore_faust(path, bytes),
            DefKind::Plugin => self.restore_plugin(path, &bytes, store),
        }
    }

    #[cfg(feature = "faust")]
    fn restore_faust(&mut self, path: &Path, bytes: Vec<u8>) -> Result<(), String> {
        let (dir, record) = crate::faust::record::read_records(vec![(path.to_path_buf(), bytes)])
            .pop()
            .ok_or("its record cannot be read")?;
        let name = record.name.clone();
        let request = CompileRequest {
            name: name.clone(),
            payload: record.to_payload(),
            client: None,
            cache: Some(Box::new(CacheJob {
                // its own folder, where its bitcode is: one this store
                // only reads too, since what is written there is a cache
                dir,
                restore: Some(record),
                by_content: false,
            })),
        };
        if self.faust_compiler.submit(request).is_err() {
            return Err("the compiler thread is down".into());
        }
        self.faust_submitted += 1;
        *self.restored.awaited.entry(name).or_default() += 1;
        Ok(())
    }

    #[cfg(not(feature = "faust"))]
    fn restore_faust(&mut self, _path: &Path, _bytes: Vec<u8>) -> Result<(), String> {
        Err("no Faust def is restored by this build".into())
    }

    #[cfg(all(
        any(feature = "plugin-clap", feature = "plugin-vst3"),
        target_os = "linux"
    ))]
    fn restore_plugin(
        &mut self,
        path: &Path,
        bytes: &[u8],
        store: &DefStore,
    ) -> Result<(), String> {
        let record = serde_json::from_slice::<crate::plugin::PluginRecord>(bytes)
            .map_err(|e| e.to_string())?;
        let def = match record.surface {
            // The probe ran when the def was sent; a node's first
            // instance checks the binary still matches it.
            Some(surface) => crate::plugin::PluginDef::restore(record.reference, surface)?,
            // A record from before surfaces were kept is probed once
            // and rewritten with the surface it reports.
            None => {
                let def =
                    crate::plugin::PluginDef::probe(record.reference, self.handle.sample_rate)?;
                let rewritten = serde_json::to_vec(&def.reference)
                    .and_then(|reference| Ok((reference, serde_json::to_vec(&def.surface())?)))
                    .map_err(std::io::Error::from)
                    .and_then(|(reference, surface)| {
                        // only where this store writes: the record
                        // of a folder under it is left as it is
                        if !store.writes(path) {
                            return Ok(());
                        }
                        store.save_plugindef(&record.name, &reference, Some(&surface))
                    });
                if let Err(error) = rewritten {
                    warn!(
                        "persisted plugin def '{}' not rewritten with its surface: {error}",
                        path.display()
                    );
                }
                def
            }
        };
        self.translator
            .plugin_defs
            .insert(record.name, Arc::new(def));
        Ok(())
    }

    #[cfg(not(all(
        any(feature = "plugin-clap", feature = "plugin-vst3"),
        target_os = "linux"
    )))]
    fn restore_plugin(
        &mut self,
        _path: &Path,
        _bytes: &[u8],
        _store: &DefStore,
    ) -> Result<(), String> {
        Err("no plugin def is restored by this build".into())
    }

    /// The defs of the store it had, given up, the ones read from it and the
    /// ones a client sent that it keeps: what sounds keeps its own.
    fn give_up_restored(&mut self) {
        let was = self.restored.give_up();
        let Some(store) = &self.store else {
            return;
        };
        let names: Vec<String> = self
            .translator
            .def_names()
            .into_iter()
            .filter(|name| {
                let stem = sanitize_name(name);
                !self.own_defs.contains(&stem)
                    && (was.contains_key(&stem) || store.find(name).is_some())
            })
            .collect();
        self.translator.free_defs(&names);
    }

    /// **`name` is a def of the program that holds this server** (an
    /// application's own graph): no record of that name is restored over it.
    pub fn own_def(&mut self, name: &str) {
        self.own_defs.insert(sanitize_name(name));
    }

    /// **The defs `names` name, as the store has them now**, each with the
    /// defs a graph among them is made of: one this server lacks, or whose
    /// record is another than the one it was read from, is read. Answers
    /// whether any was, and the names nobody has.
    ///
    /// A def a client sent and no store keeps is the one it sent. One that is
    /// being compiled ([`Self::awaits_defs`]) is not missing yet.
    pub fn refresh_defs(&mut self, names: &[String]) -> (bool, Vec<String>) {
        let (mut read, mut missing) = (false, Vec::new());
        let store = self.store.take();
        let mut seen: HashSet<String> = HashSet::new();
        let mut left: Vec<String> = names.to_vec();
        while let Some(name) = left.pop() {
            if !seen.insert(name.clone()) {
                continue;
            }
            if let Some(store) = &store {
                read |= self.refresh_def(&name, store);
            }
            if let Some(graph) = self.translator.graph_defs.get(&name) {
                left.extend(graph.members.iter().map(|member| member.def.clone()));
            } else if !self.translator.has_def(&name) && !self.restored.awaited.contains_key(&name)
            {
                missing.push(name);
            }
        }
        self.store = store;
        missing.sort();
        (read, missing)
    }

    /// **The `/def_send`s an offline render carries for `names`**, read from
    /// the store's records: a render has no store of its own, so a score
    /// that plays a def the store keeps sends it first, as a client would.
    /// A graph's member defs come with it, before it. Answers the messages
    /// and the names the store holds no record of (a def a client sent and
    /// did not keep, or one of the server's own, which a render already
    /// has).
    pub fn def_sends(&self, names: &[String]) -> (Vec<OscMessage>, Vec<String>) {
        let (mut sends, mut missing) = (Vec::new(), Vec::new());
        let mut seen: HashSet<String> = HashSet::new();
        let mut left: Vec<String> = names.iter().rev().cloned().collect();
        let mut graphs = Vec::new();
        while let Some(name) = left.pop() {
            if !seen.insert(name.clone()) {
                continue;
            }
            let found = self.store.as_ref().and_then(|store| store.find(&name));
            let Some((kind, path, _)) = found else {
                missing.push(name);
                continue;
            };
            let Ok(bytes) = clausters_core::platform::files::read(&path) else {
                missing.push(name);
                continue;
            };
            let family = |family: &str| OscType::String(family.into());
            let record = || serde_json::from_slice::<serde_json::Value>(&bytes).ok();
            match kind {
                DefKind::Synth => sends.push(OscMessage {
                    addr: "/def_send".into(),
                    args: vec![family("synth"), OscType::Blob(bytes)],
                }),
                DefKind::Graph => {
                    if let Some(graph) = self.translator.graph_defs.get(&name) {
                        left.extend(graph.members.iter().map(|m| m.def.clone()));
                    }
                    graphs.push(OscMessage {
                        addr: "/def_send".into(),
                        args: vec![family("graph"), OscType::Blob(bytes)],
                    });
                }
                // a Faust record keeps the payload it was compiled from
                DefKind::Faust => {
                    match record().and_then(|r| Some(r["payload"].as_str()?.to_string())) {
                        Some(payload) => sends.push(OscMessage {
                            addr: "/def_send".into(),
                            args: vec![
                                family("faust"),
                                OscType::String(name),
                                OscType::String(payload),
                            ],
                        }),
                        None => missing.push(name),
                    }
                }
                // a plugin's record keeps the reference it was probed from
                DefKind::Plugin => match record().map(|r| r["reference"].clone()) {
                    Some(reference) if !reference.is_null() => sends.push(OscMessage {
                        addr: "/def_send".into(),
                        args: vec![
                            family("plugin"),
                            OscType::String(name),
                            OscType::String(reference.to_string()),
                        ],
                    }),
                    _ => missing.push(name),
                },
            }
        }
        // a graph after the defs its members are
        sends.extend(graphs.into_iter().rev());
        (sends, missing)
    }

    /// **Every def the store holds, looked up again**: one another program
    /// kept since the store was attached is read, as [`Self::refresh_defs`]
    /// reads one by name. What a catalog of the defs an application may
    /// insert lists, read when it is asked for.
    pub fn refresh_store(&mut self) {
        let Some(store) = &self.store else {
            return;
        };
        let names: Vec<String> = [
            DefKind::Synth,
            DefKind::Faust,
            DefKind::Plugin,
            DefKind::Graph,
        ]
        .into_iter()
        .flat_map(|kind| store.records(kind))
        .map(|(path, _)| def_name(&path).into_owned())
        .collect();
        let _ = self.refresh_defs(&names);
    }

    /// [`Self::refresh_defs`] of one name: whether its record was read.
    fn refresh_def(&mut self, name: &str, store: &DefStore) -> bool {
        let stem = sanitize_name(name);
        if defstore::is_ephemeral(name) || self.own_defs.contains(&stem) {
            return false;
        }
        let Some((kind, path, known)) = store.find(name) else {
            return false;
        };
        let stamp = Stamp::new(path, &known);
        if !has_family(kind) || self.restored.stamps.get(&stem) == Some(&stamp) {
            return false;
        }
        let path = stamp.path.clone();
        self.restored.stamps.insert(stem, stamp);
        let restored = clausters_core::platform::files::read(&path)
            .map_err(|e| e.to_string())
            .and_then(|bytes| self.restore_def(kind, &path, bytes, store));
        match restored {
            Ok(()) => {
                self.translator.forget_other_kinds(name, kind);
                true
            }
            Err(e) => {
                warn!("the {kind:?}Def '{name}' failed to load: {e}");
                false
            }
        }
    }

    /// The store let go of, and the defs restored from it given up.
    pub fn detach_store(&mut self) {
        self.give_up_restored();
        self.store = None;
    }

    /// Whether any def restored from the store is still being compiled.
    pub fn compiles_restored(&self) -> bool {
        !self.restored.awaited.is_empty()
    }

    /// Whether a def among `names`, or one a graph among them is made of, was
    /// read and is being compiled.
    pub fn awaits_defs(&self, names: &[String]) -> bool {
        if self.restored.awaited.is_empty() {
            return false;
        }
        let mut seen: HashSet<&str> = HashSet::new();
        let mut left: Vec<&str> = names.iter().map(String::as_str).collect();
        while let Some(name) = left.pop() {
            if !seen.insert(name) {
                continue;
            }
            if self.restored.awaited.contains_key(name) {
                return true;
            }
            if let Some(graph) = self.translator.graph_defs.get(name) {
                left.extend(graph.members.iter().map(|member| member.def.as_str()));
            }
        }
        false
    }

    /// What a reload does with the defs that did not load: name them, or --
    /// under `--prune-defs` -- drop them.
    ///
    /// Failing to load is **not** by itself a reason to delete: a def whose
    /// family this build lacks fails too, and a `--no-default-features` boot
    /// would eat the library. So the default is to say which def and where the
    /// library is, once, with the one command that clears it -- the warnings
    /// were repeating every boot forever with no way to tell what they were
    /// about (a `PlayBuf` that grew from four inputs to seven left seven of
    /// them on the author's machine).
    ///
    /// A server in a project drops the project's alone: the user's under it are
    /// what every other program of theirs uses, and they are named.
    fn retire_dead_defs(&self, dead: &[std::path::PathBuf], store: &DefStore) {
        for folder in store.folders() {
            let count = dead
                .iter()
                .filter(|path| store.holding(path) == Some(folder))
                .count();
            let pruned = self.prune_dead_defs && store.writes(folder);
            if count > 0 && !pruned {
                warn!(
                    "{count} persisted def(s) did not load, and will warn again at every boot; \
                     they are in {} -- drop them with `clausters --prune-defs`{}",
                    folder.join("defs").display(),
                    if store.writes(folder) {
                        ""
                    } else {
                        " --no-project"
                    }
                );
            }
        }
        if !self.prune_dead_defs {
            return;
        }
        for path in dead.iter().filter(|path| store.writes(path)) {
            match clausters_core::platform::files::remove_file(path) {
                Ok(()) => warn!("pruned the persisted def '{}'", def_name(path)),
                Err(e) => warn!("cannot prune {}: {e}", path.display()),
            }
        }
    }
}
