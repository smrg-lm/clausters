use super::*;
use crate::editing::held::HeldEngine;
use crate::multitrack::file::MultitrackFile;
use crate::takes::{Header, HeldTake};
use clausters_core::wire::ids::{IdShare, IdSpaces, ServerShape};
use clausters_document::{Document, Lifetime, file::Source};
use clausters_editing::apply::{Applier, Endpoint, Medium, Step};
use std::sync::atomic::{AtomicU64, Ordering};

mod costs;
mod reaches;

thread_local! {
    /// **Whether the fixture's transport rolls, and where it is**, in
    /// samples: per test, since each runs on a thread of its own.
    static ROLLING: std::cell::Cell<Option<u64>> = const { std::cell::Cell::new(None) };
    /// The plugins that fail next, by their nodes, and why.
    static PLUGIN_FAULTS: std::cell::RefCell<Vec<(Vec<i32>, String)>> =
        const { std::cell::RefCell::new(Vec::new()) };
    /// What a plugin's own editor moves next, as the engine tells it.
    static PLUGIN_EDITS: std::cell::RefCell<Vec<crate::editing::held::PluginEdit>> =
        const { std::cell::RefCell::new(Vec::new()) };
    /// The nodes whose plugin's editor was asked for.
    /// The presets kept, by def.
    static PRESETS: std::cell::RefCell<clausters_document::multitrack::presets::ByDef> =
        const { std::cell::RefCell::new(std::collections::BTreeMap::new()) };
    static EDITORS_OPENED: std::cell::RefCell<Vec<i32>> =
        const { std::cell::RefCell::new(Vec::new()) };
    /// The state every plugin node answers with, when one does.
    static PLUGIN_STATE: std::cell::RefCell<Option<Vec<u8>>> =
        const { std::cell::RefCell::new(None) };
    /// The states given back to plugin nodes, by node.
    static STATES_LOADED: std::cell::RefCell<Vec<(i32, Vec<u8>)>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

thread_local! {
    /// The defs a test sends beside those the engine has.
    static DEFS_SENT: std::cell::RefCell<Vec<Value>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// The ops a playback asked for, as they were asked, and the takes handed over.
#[derive(Debug)]
struct Counted(Applier);
thread_local! {
    static OPS: std::cell::RefCell<Vec<clausters_editing::instance::Op>> =
        const { std::cell::RefCell::new(Vec::new()) };
    static TAKES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}
impl Medium for Counted {
    fn apply(
        &mut self,
        ops: Vec<clausters_editing::instance::Op>,
        ids: &mut IdSpaces,
    ) -> Result<Vec<Step>, clausters_core::wire::ids::IdError> {
        OPS.with_borrow_mut(|kept| kept.extend(ops.iter().cloned()));
        Medium::apply(&mut self.0, ops, ids)
    }
    fn bus(&self, handle: &str) -> Option<(i32, usize)> {
        Medium::bus(&self.0, handle)
    }
    fn node(&self, handle: &str) -> Option<i32> {
        Medium::node(&self.0, handle)
    }
    fn buffer(&self, handle: &str) -> Option<i32> {
        Medium::buffer(&self.0, handle)
    }
    fn node_count(&self) -> usize {
        Medium::node_count(&self.0)
    }
}

#[derive(Debug)]
struct Engine;
impl HeldEngine for Engine {
    fn medium(&mut self) -> Box<dyn Medium + Send> {
        Box::new(Counted(Applier::new(Endpoint::default())))
    }
    fn rate(&self) -> f64 {
        48_000.0
    }
    /// A track's take handed over: a buffer a channel, and the fixture plays
    /// nothing.
    fn take(&mut self, _: MemberId, take: &HeldTake, _: &mut IdSpaces) -> Result<Vec<i32>, String> {
        TAKES.set(TAKES.get() + 1);
        Ok((0..take.channels as i32).collect())
    }
    fn revision(&self, _: MemberId, _: u64) -> Option<u64> {
        None
    }
    fn close(&mut self, _: MemberId, _: u64, _: &mut IdSpaces) {}
    fn close_member(&mut self, _: MemberId, _: &mut IdSpaces) {}
    fn rolling(&self, _: i32) -> bool {
        ROLLING.get().is_some()
    }
    fn position(&self, _: i32) -> Option<u64> {
        ROLLING.get()
    }
    fn tree_revision(&self) -> u64 {
        0
    }
    fn def_stamp(&self) -> u64 {
        DEF_STAMP.load(Ordering::Relaxed)
    }
    fn make_plugin_def(
        &mut self,
        name: &str,
        _: &clausters_core::graphs::plugin_catalog::PluginReference,
    ) {
        PLUGINS_MADE.lock().unwrap().push(name.to_string());
    }
    fn open_plugin_editor(&mut self, node: i32) -> Result<(), String> {
        EDITORS_OPENED.with_borrow_mut(|opened| opened.push(node));
        Ok(())
    }
    fn plugin_news(&mut self) -> crate::editing::held::PluginNews {
        crate::editing::held::PluginNews {
            edits: PLUGIN_EDITS.take(),
            faults: PLUGIN_FAULTS.take(),
            ..Default::default()
        }
    }
    fn presets(&self) -> clausters_document::multitrack::presets::ByDef {
        PRESETS.with_borrow(Clone::clone)
    }
    fn keep_preset(
        &mut self,
        preset: &clausters_document::multitrack::presets::Preset,
    ) -> Result<(), String> {
        PRESETS.with_borrow_mut(|kept| {
            kept.entry(preset.def.clone())
                .or_default()
                .push(preset.clone());
        });
        Ok(())
    }
    fn plugin_state(&mut self, _: i32) -> Result<Vec<u8>, String> {
        PLUGIN_STATE
            .with_borrow(Clone::clone)
            .ok_or_else(|| "no plugin".into())
    }
    fn load_plugin_state(
        &mut self,
        node: i32,
        state: &[u8],
        _: &std::collections::BTreeMap<String, f64>,
    ) -> bool {
        STATES_LOADED.with_borrow_mut(|loaded| loaded.push((node, state.to_vec())));
        true
    }
    fn settle_freed(&mut self) {}
    fn control(&self, _: usize) -> f32 {
        0.0
    }
    fn starved(&self) -> u64 {
        0
    }
    /// One reverb in the def store, which the effects' panel browses, and a
    /// plugin's while a test holds it.
    fn defs(&self) -> Vec<Value> {
        let mut defs = vec![json!({"name": "verb", "family": "synth", "kind": "effect",
            "tags": ["reverb"], "channels": "mono", "inputs": 1, "outputs": 1,
            "controls": [{"name": "in", "default": 0}, {"name": "out", "default": 0},
                         {"name": "room", "default": 0.5, "min": 0.0, "max": 1.0},
                         {"name": "freeze", "default": 0, "min": 0, "max": 1, "step": 1},
                         {"name": "mode", "default": 0, "min": 0, "max": 2, "step": 1,
                          "labels": ["Room", "Hall", "Plate"]}]})];
        defs.extend(DEFS_SENT.with_borrow(Clone::clone));
        if PLUGIN_HELD.load(Ordering::Relaxed) {
            defs.push(
                json!({"name": "pverb", "family": "plugin", "kind": "effect",
                "inputs": 1, "outputs": 1, "controls": [],
                "reference": {"format": "clap", "path": "/plugins/pverb.clap",
                    "id": "org.example.pverb", "inputs": [{"id": 0, "channels": 1}],
                    "outputs": [{"id": 0, "channels": 1}]}}),
            );
        }
        defs
    }
}

/// The engine's defs, as a test sends one.
static DEF_STAMP: AtomicU64 = AtomicU64::new(1);

/// Whether the engine holds the plugin's def `pverb`, and the plugin defs
/// it was asked to make.
static PLUGIN_HELD: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static PLUGINS_MADE: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

#[derive(Default)]
struct Disk {
    repairs: usize,
    /// The Broadcast Wave time reference every file it reads states.
    time_reference: Option<u64>,
    /// The files it was asked to delete.
    deleted: Vec<String>,
    /// How often it was asked to stop the work under way.
    called_off: usize,
}
impl Caller for Disk {
    fn header(&mut self, path: &str) -> Result<Header, String> {
        if path.ends_with("gone.wav") {
            return Err(format!("{path}: could not be found"));
        }
        Ok(Header {
            frames: 128,
            channels: 1,
            rate: 48_000.0,
            codec: if path.ends_with(".mp3") { "mp3" } else { "wav" }.into(),
            sample_format: Some("float".into()),
            tags: Vec::new(),
            time_reference: self.time_reference,
        })
    }
    fn carry(&mut self, _: &[Step]) -> Result<(), String> {
        self.repairs += 1;
        Ok(())
    }
    fn delete(&mut self, files: &[String]) {
        self.deleted.extend_from_slice(files);
        for file in files {
            let _ = std::fs::remove_file(file);
        }
    }
    fn call_off(&mut self, _: MemberId) {
        self.called_off += 1;
    }
}

/// The peaks a measure of one of the fixture's files writes at `peaks`.
fn measure(peaks: &str) {
    clausters_core::analysis::peaks::MultiPyramid::build_interleaved(&[0.5; 128], 1, 64)
        .write_cache(peaks)
        .unwrap();
}

struct Fixture {
    editing: Editing,
    member: MemberId,
    ids: IdSpaces,
    disk: Disk,
    folder: std::path::PathBuf,
}
impl Fixture {
    fn new() -> Self {
        Self::at_rate(0.0)
    }
    /// One whose window puts a second at `rate` samples, for a gesture
    /// that says its times on the axis.
    fn at_rate(rate: f64) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let folder = std::env::temp_dir().join(format!(
            "multitrack-operation-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&folder).unwrap();
        let mut editing = Editing::new();
        editing.hold_engine(Box::new(Engine));
        let opened: Value = serde_json::from_str(&call_json(
            &mut editing,
            &json!({"verb":"openMultitrack", "key":"song", "multitrack":{}, "rate": rate})
                .to_string(),
        ))
        .unwrap();
        Self {
            editing,
            member: opened["member"].as_u64().unwrap() as u32,
            ids: IdSpaces::new(ServerShape::DEFAULT, IdShare::WHOLE),
            disk: Disk::default(),
            folder,
        }
    }
    fn open(&mut self, name: &str, sources: u64) -> Render {
        let mut doc = MultitrackFile::new(Document::empty());
        for id in 1..=sources {
            doc.sources.insert(
                SourceId(id),
                Source::file(format!("{name}-{id}.wav"), Lifetime::Session),
            );
        }
        let path = self.folder.join(format!("{name}.json"));
        std::fs::write(&path, serde_json::to_vec(&doc).unwrap()).unwrap();
        let ran = self.editing.start(
            self.member,
            &json!({"verb":"open", "path":path}),
            None,
            &mut self.disk,
            &mut self.ids,
        );
        assert!(matches!(ran.end, Some(Ok(_))), "{:?}", ran.end);
        ran.render.expect("a measurement is pending")
    }
    fn land(&mut self, run: u64, result: Result<(), String>) -> Ran {
        self.editing.land(
            self.member,
            run,
            result,
            None,
            &mut self.disk,
            &mut self.ids,
        )
    }
    fn peaks(&self, id: u64) -> Option<String> {
        let Some(Member::Multitrack(editor)) = self.editing.member(self.member) else {
            panic!()
        };
        editor
            .take(SourceId(id))
            .unwrap()
            .peaks
            .as_ref()
            .map(ToString::to_string)
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.folder).unwrap();
    }
}

#[test]
fn save_confirms_only_the_snapshot_written_and_failure_keeps_the_previous_destination() {
    let mut f = Fixture::new();
    let measured = f.open("save", 1);
    f.land(measured.run, Ok(()));
    let destination = f.folder.join("saved.json");
    let save = f.editing.start(
        f.member,
        &json!({"verb":"save", "path":destination}),
        None,
        &mut f.disk,
        &mut f.ids,
    );
    assert!(save.end.is_none(), "a save is not confirmed before storage");
    let storage = save.render.unwrap();
    let [Step::Store { path, contents }] = &storage.steps[..] else {
        panic!("a storage step")
    };
    let captured: MultitrackFile = serde_json::from_slice(contents).unwrap();
    assert_eq!(
        captured.sources[&SourceId(1)].location,
        clausters_document::file::Location::File {
            path: "save-1.wav".into()
        }
    );
    if let Some(Member::Multitrack(editor)) = f.editing.member_mut(f.member) {
        editor.multitrack().channels = 6;
    }
    f.editing.moved();
    std::fs::write(path, contents).unwrap();
    let saved = f.land(storage.run, Ok(()));
    assert_eq!(saved.end, Some(Ok(json!({"destination":destination}))));
    let Some(Member::Multitrack(editor)) = f.editing.member(f.member) else {
        panic!()
    };
    assert_ne!(
        editor.document_snapshot(),
        *editor.file().saved.as_ref().unwrap()
    );
    let read_back: MultitrackFile =
        serde_json::from_slice(&std::fs::read(&destination).unwrap()).unwrap();
    assert_eq!(read_back, captured);
    let checkpoint = editor.file().saved.clone();
    let retry_path = f.folder.join("retry.json");
    let failed = f
        .editing
        .start(
            f.member,
            &json!({"verb":"save", "path":retry_path}),
            None,
            &mut f.disk,
            &mut f.ids,
        )
        .render
        .unwrap();
    let failure = f.land(failed.run, Err("write refused".into()));
    assert!(matches!(failure.end, Some(Err(_))));
    let Member::Multitrack(editor) = f.editing.member(f.member).unwrap() else {
        panic!()
    };
    assert_eq!(
        editor.file().path.as_deref().unwrap(),
        destination.to_string_lossy()
    );
    assert_eq!(editor.file().saved, checkpoint);
    let retry = f
        .editing
        .start(
            f.member,
            &json!({"verb":"save", "path":retry_path}),
            None,
            &mut f.disk,
            &mut f.ids,
        )
        .render
        .unwrap();
    let [Step::Store { path, contents }] = &retry.steps[..] else {
        panic!()
    };
    std::fs::write(path, contents).unwrap();
    f.land(retry.run, Ok(()));
    let Member::Multitrack(editor) = f.editing.member(f.member).unwrap() else {
        panic!()
    };
    assert_eq!(
        editor.file().path.as_deref().unwrap(),
        retry_path.to_string_lossy()
    );
    assert_eq!(editor.file().saved.as_ref().unwrap().multitrack.channels, 6);
}

#[test]
fn measurements_publish_together_and_duplicate_landings_cannot_advance_a_batch() {
    let mut f = Fixture::new();
    let first = f.open("first", 2);
    let work = f.editing.multitrack_waits[&first.run].clone();
    let next = f.land(first.run, Ok(())).render.unwrap();
    assert_ne!(first.run, next.run);
    assert!(f.peaks(1).is_none() && f.peaks(2).is_none());
    let duplicate = f.land(first.run, Ok(()));
    assert!(duplicate.render.is_none() && duplicate.effects.is_empty());
    assert!(
        f.editing
            .multitrack_runtime
            .operations
            .busy(work.ticket.target)
    );
    let done = f.land(next.run, Ok(()));
    assert!(f.peaks(1).is_some() && f.peaks(2).is_some());
    assert_eq!(done.effects, [json!({"kind":"resync"})]);
    assert!(
        !f.editing
            .multitrack_runtime
            .operations
            .busy(work.ticket.target)
    );
    assert!(!f.editing.can_undo(), "a cache is not an edit");
}

#[test]
fn a_reply_of_a_previous_multitrack_cannot_attach_peaks_to_reused_source_ids() {
    let mut f = Fixture::new();
    let old = f.open("old", 1);
    let new = f.open("new", 1);
    let old_reply = f.land(old.run, Ok(()));
    assert!(f.peaks(1).is_none());
    assert!(old_reply.effects.iter().all(|e| e["kind"] != "resync"));
    f.land(new.run, Ok(()));
    assert!(f.peaks(1).unwrap().contains("new-1"));
}

#[test]
fn a_partial_failure_publishes_nothing_and_releases_its_lock_at_once() {
    let mut f = Fixture::new();
    let first = f.open("partial", 2);
    let work = f.editing.multitrack_waits[&first.run].clone();
    let second = f.land(first.run, Ok(())).render.unwrap();
    let failed = f.land(second.run, Err("measurement failed".into()));
    assert!(f.peaks(1).is_none() && f.peaks(2).is_none());
    // a multitrack's work has nothing to recover: the refusal is repaired
    // at once, and the multitrack takes edits again
    assert!(
        !f.editing
            .multitrack_runtime
            .operations
            .busy(work.ticket.target)
    );
    assert!(failed.effects.iter().any(|e| {
        e["reason"]
            .as_str()
            .unwrap_or("")
            .contains("measurement failed")
    }));
    assert_eq!(f.disk.repairs, 0, "no recovery was carried");
    assert!(f.land(second.run, Ok(())).effects.is_empty());
    assert!(!f.editing.can_undo());
}

#[test]
fn a_failed_multitrack_walk_keeps_contents_and_order_then_undo_and_redo_work() {
    use crate::application::operations::Result as IoResult;
    use crate::application::services::Application;
    let mut f = Fixture::new();
    let measured = f.open("history", 1);
    f.land(measured.run, Ok(()));
    let edited = f.editing.start(f.member, &json!({"verb":"handle", "label":"marker",
        "call":{"verb":"apply", "intent":{"intent":"setmarker", "marker":7, "at":2.0, "name":"cue"}}}),
        None, &mut f.disk, &mut f.ids);
    assert!(matches!(edited.end, Some(Ok(_))), "{:?}", edited.end);
    let expected = f
        .editing
        .services
        .histories
        .peek_walk(Direction::Undo)
        .unwrap();
    let scope = f.editing.services.histories.selected();
    let seat = &f.editing.seats[f.member as usize];
    let Member::Multitrack(editor) = &seat.member else {
        panic!()
    };
    let request = Request {
        target: Target {
            member: f.member,
            object: editor.document_binding(),
            server: seat.server,
        },
        command: Command::Restore,
    };
    let plan = editor.prepare(request, &f.editing.services).unwrap();
    let ticket = f
        .editing
        .multitrack_runtime
        .prepare_walk(
            &mut f.editing.services.resources,
            scope,
            Direction::Undo,
            expected.clone(),
            vec![(f.member, plan)],
        )
        .unwrap();
    let mut finished = f
        .editing
        .multitrack_runtime
        .operations
        .finish_ready(ticket)
        .unwrap();
    finished.result = IoResult::Failed("participant refused".into());
    let walk = f.editing.multitrack_runtime.take_walk(ticket).unwrap();
    let refused = f.editing.settle_multitrack_walk(finished, walk);
    assert!(!refused.stepped);
    assert_eq!(
        f.editing.services.histories.peek_walk(Direction::Undo),
        Some(expected)
    );
    assert!(!f.editing.multitrack_runtime.operations.busy(ticket.target));
    let audio = f
        .editing
        .open_independent(Member::Audio(Box::new(audio::AudioEditor::empty())));
    f.editing.select(Some(audio));
    assert!(
        !f.editing.can_undo(),
        "the other application's order is independent"
    );
    assert_eq!(f.editing.query(f.member, "history")["canUndo"], true);
    f.editing.select(Some(audio));
    let undone = f.editing.start(
        f.member,
        &json!({"verb":"undo"}),
        None,
        &mut f.disk,
        &mut f.ids,
    );
    assert_eq!(undone.end, Some(Ok(json!(true))));
    let Member::Multitrack(editor) = f.editing.member(f.member).unwrap() else {
        panic!()
    };
    assert!(editor.multitrack().markers.is_empty());
    let redone = f.editing.start(
        f.member,
        &json!({"verb":"redo"}),
        None,
        &mut f.disk,
        &mut f.ids,
    );
    assert_eq!(redone.end, Some(Ok(json!(true))));
    let Member::Multitrack(editor) = f.editing.member(f.member).unwrap() else {
        panic!()
    };
    assert_eq!(editor.multitrack().markers.len(), 1);
}

#[test]
fn a_closed_view_cannot_be_repopulated_by_a_late_measurement() {
    let mut f = Fixture::new();
    let pending = f.open("closed", 1);
    let closed = f.editing.start(
        f.member,
        &json!({"verb":"close"}),
        None,
        &mut f.disk,
        &mut f.ids,
    );
    assert!(
        closed
            .effects
            .iter()
            .any(|effect| effect["kind"] == "closeWindow")
    );
    let late = f.land(pending.run, Ok(()));
    assert!(f.peaks(1).is_none());
    assert!(late.effects.iter().all(|effect| effect["kind"] != "resync"));
}

#[test]
fn the_close_form_waits_for_storage_and_a_failed_save_keeps_the_window() {
    let mut f = Fixture::new();
    let measured = f.open("closing", 1);
    f.land(measured.run, Ok(()));
    let Member::Multitrack(editor) = f.editing.member_mut(f.member).unwrap() else {
        panic!()
    };
    editor.set_close_form(Some(crate::closing::Ids {
        dialog: 51,
        save: 52,
        discard: 53,
        cancel: 54,
    }));
    editor.set_asks_to_close(true);
    editor.window(40, 41);
    editor.multitrack().channels = 6;
    let answer = |f: &mut Fixture, seq| {
        f.editing.start(
            f.member,
            &json!({"verb":"event", "addr":"/gui_event", "args":[52, seq, 0, "click"]}),
            None,
            &mut f.disk,
            &mut f.ids,
        )
    };
    let saving = answer(&mut f, 1);
    assert!(saving.end.is_none());
    assert!(
        saving
            .effects
            .iter()
            .all(|effect| effect["kind"] != "closeWindow")
    );
    let failed = f.land(saving.render.unwrap().run, Err("write failed".into()));
    assert!(matches!(failed.end, Some(Err(_))));
    assert!(f.editing.tracks.contains_key(&f.member));
    assert!(
        failed
            .effects
            .iter()
            .all(|effect| effect["kind"] != "closeWindow")
    );
    let retry = answer(&mut f, 2).render.unwrap();
    let [Step::Store { path, contents }] = &retry.steps[..] else {
        panic!()
    };
    std::fs::write(path, contents).unwrap();
    let closed = f.land(retry.run, Ok(()));
    assert!(
        closed
            .effects
            .iter()
            .any(|effect| effect["kind"] == "closeWindow")
    );
    assert!(
        closed
            .effects
            .iter()
            .all(|effect| effect["kind"] != "resync")
    );
    assert!(!f.editing.tracks.contains_key(&f.member));
    assert!(f.land(retry.run, Ok(())).effects.is_empty());
}

#[test]
fn cancellation_drains_only_its_own_measurement_and_invalidation_retires_its_reply() {
    let mut f = Fixture::new();
    let first = f.open("cancelled", 2);
    let work = f.editing.multitrack_waits[&first.run].clone();
    let dispatch = f.editing.multitrack_runtime.control(
        &mut f.editing.services.resources,
        Control::Cancel {
            ticket: work.ticket,
        },
        f.editing.version,
    );
    assert!(matches!(dispatch, Dispatch::Response(protocol) if protocol.draining));
    assert!(f.land(first.run, Ok(())).render.is_none());
    assert!(f.peaks(1).is_none() && f.peaks(2).is_none());
    assert!(
        !f.editing
            .multitrack_runtime
            .operations
            .busy(work.ticket.target)
    );
    let second = f.open("lost", 1);
    let work = f.editing.multitrack_waits[&second.run].clone();
    f.editing.invalidate_server(work.ticket.target.server);
    assert!(f.land(second.run, Ok(())).effects.is_empty());
    assert!(f.peaks(1).is_none());
    assert!(
        !f.editing
            .multitrack_runtime
            .operations
            .busy(work.ticket.target)
    );
}

#[test]
fn malformed_handle_input_is_refused_before_selecting_an_order_or_creating_playback() {
    let mut f = Fixture::new();
    let selected = f.editing.services.histories.selected();
    let version = f.editing.version;
    for action in [
        json!({"verb":"handle", "call":{"verb":"apply", "intent":{"intent":"setmarker", "marker":7}}}),
        json!({"verb":"handle", "call":{"verb":"record", "legs":[{"forward":{"intent":"setmarker", "marker":7,"at":2.0}}]}}),
        json!({"verb":"play", "range":[0.0]}),
    ] {
        let ran = f
            .editing
            .start(f.member, &action, None, &mut f.disk, &mut f.ids);
        assert!(matches!(ran.end, Some(Err(_))));
        assert!(ran.effects.is_empty());
        assert!(ran.render.is_none());
        assert_eq!(f.editing.services.histories.selected(), selected);
        assert_eq!(f.editing.version, version);
        assert!(f.editing.tracks.is_empty());
    }
    assert!(!f.editing.can_undo());
}

#[test]
fn typed_handle_edits_can_be_grouped_and_walked_as_one_entry() {
    let mut f = Fixture::new();
    let forward = json!({"intent":"setmarker", "marker":7, "at":2.0, "name":"cue"});
    let edited = f.editing.start(
        f.member,
        &json!({"verb":"handle", "record":false,
        "call":{"verb":"apply", "intent":forward}}),
        None,
        &mut f.disk,
        &mut f.ids,
    );
    let answer = edited.end.unwrap().unwrap();
    assert_eq!(answer["applied"], true);
    assert!(!f.editing.can_undo());
    let recorded = f.editing.start(
        f.member,
        &json!({"verb":"handle", "label":"marker block",
        "call":{"verb":"record", "legs":[{"forward":forward, "backward":answer["current"]}]}}),
        None,
        &mut f.disk,
        &mut f.ids,
    );
    assert_eq!(recorded.end, Some(Ok(json!(true))));
    for verb in ["undo", "redo"] {
        let ran = f.editing.start(
            f.member,
            &json!({"verb":verb}),
            None,
            &mut f.disk,
            &mut f.ids,
        );
        assert_eq!(ran.end, Some(Ok(json!(true))));
        let queried = f.editing.start(
            f.member,
            &json!({"verb":"handle", "call":{"verb":"ids", "of":"markers"}}),
            None,
            &mut f.disk,
            &mut f.ids,
        );
        assert_eq!(
            queried.end,
            Some(Ok(
                json!({"ids": if verb == "undo" { vec![] } else { vec![7] }})
            ))
        );
    }
}

#[test]
fn replacing_a_multitrack_hands_back_the_one_let_go_and_closes_its_order() {
    let mut f = Fixture::new();
    let measured = f.open("first", 1);
    f.land(measured.run, Ok(()));
    f.marker(f.member, 7);
    let first_scope = f.editing.services.histories.selected();
    assert!(f.editing.can_undo());
    let path = f.folder.join("second.json");
    let mut doc = MultitrackFile::new(Document::empty());
    doc.sources
        .insert(SourceId(1), Source::file("second-1.wav", Lifetime::Session));
    std::fs::write(&path, serde_json::to_vec(&doc).unwrap()).unwrap();
    let opened = f.editing.start(
        f.member,
        &json!({"verb":"open", "path":path}),
        None,
        &mut f.disk,
        &mut f.ids,
    );
    assert!(matches!(opened.end, Some(Ok(_))), "{:?}", opened.end);
    // the multitrack let go of is handed back as the window left it
    let released = opened
        .effects
        .iter()
        .find(|effect| effect["kind"] == "released")
        .expect("the first multitrack is released");
    let markers = &released["snapshot"]["file"]["multitrack"]["markers"];
    assert_eq!(markers.as_array().map(Vec::len), Some(1), "{released}");
    assert!(
        released["snapshot"]["path"]
            .as_str()
            .unwrap()
            .ends_with("first.json")
    );
    // and its order went with it: nothing walks a multitrack nobody holds
    assert!(
        !f.editing.can_undo(),
        "the second multitrack's order is its own"
    );
    f.editing.services.histories.select(first_scope);
    assert!(!f.editing.can_undo());
    assert_eq!(f.markers(f.member), Some(Ok(json!({"ids":[]}))));
}

#[test]
fn closing_the_file_keeps_the_window_and_an_empty_window_never_selects_another_order() {
    let mut f = Fixture::new();
    let edited = f.editing.start(
        f.member,
        &json!({"verb":"handle", "label":"marker",
        "call":{"verb":"apply", "intent":{"intent":"setmarker", "marker":7, "at":2.0}}}),
        None,
        &mut f.disk,
        &mut f.ids,
    );
    assert!(matches!(edited.end, Some(Ok(_))));
    let original = match f.editing.member(f.member).unwrap() {
        Member::Multitrack(editor) => editor.shared(),
        _ => panic!(),
    };
    let closed = f.editing.start(
        f.member,
        &json!({"verb":"close_file"}),
        None,
        &mut f.disk,
        &mut f.ids,
    );
    assert_eq!(closed.end, Some(Ok(Value::Null)));
    assert!(
        closed
            .effects
            .iter()
            .any(|effect| effect["kind"] == "publish")
    );
    assert!(
        closed
            .effects
            .iter()
            .all(|effect| effect["kind"] != "closeWindow")
    );
    assert_eq!(
        f.editing.multitrack_query(f.member, "file"),
        json!({"empty":true})
    );
    // the multitrack closed took its order with it; what is selected now is
    // the context, and nothing refused selects another
    let scope = f.editing.services.histories.selected();
    for action in [
        json!({"verb":"undo"}),
        json!({"verb":"play"}),
        json!({"verb":"save", "path":f.folder.join("none.json")}),
        json!({"verb":"handle", "call":{"verb":"state"}}),
    ] {
        let ran = f
            .editing
            .start(f.member, &action, None, &mut f.disk, &mut f.ids);
        assert_eq!(ran.end.unwrap().unwrap_err().message, "no file is open");
        assert!(ran.render.is_none());
        assert_eq!(f.editing.services.histories.selected(), scope);
    }
    assert!(
        !f.editing.can_undo(),
        "the closed multitrack's order is gone"
    );
    assert_eq!(original.lock().unwrap().markers.len(), 1);
    let history: Value = serde_json::from_str(&call_json(
        &mut f.editing,
        &json!({"verb":"state", "member":f.member}).to_string(),
    ))
    .unwrap();
    assert_eq!(history["canUndo"], false);
    assert_eq!(f.editing.services.histories.selected(), scope);
    let actions = f.editing.action_states(f.member);
    assert_eq!(actions["undo"]["reason"], "no file is open");
    let new = f.editing.start(
        f.member,
        &json!({"verb":"new_file"}),
        None,
        &mut f.disk,
        &mut f.ids,
    );
    assert_eq!(new.end, Some(Ok(Value::Null)));
    let file = f.editing.multitrack_query(f.member, "file");
    assert_eq!(file["empty"], false);
    assert_eq!(file["path"], Value::Null);
    assert_eq!(file["dirty"], false);
    assert!(!f.editing.can_undo());
    assert_eq!(original.lock().unwrap().markers.len(), 1);
}

#[test]
fn opening_without_a_multitrack_is_distinct_from_an_empty_open_multitrack() {
    let mut f = Fixture::new();
    let empty: Value = serde_json::from_str(&call_json(
        &mut f.editing,
        &json!({"verb":"openMultitrack","key":"no-session","empty":true}).to_string(),
    ))
    .unwrap();
    let empty = empty["member"].as_u64().unwrap() as u32;
    assert_eq!(
        f.editing.multitrack_query(empty, "file"),
        json!({"empty":true})
    );
    assert_eq!(f.editing.multitrack_query(f.member, "file")["empty"], false);
    let before = f.editing.services.histories.selected();
    let denied = f.editing.start(
        empty,
        &json!({"verb":"undo"}),
        None,
        &mut f.disk,
        &mut f.ids,
    );
    assert_eq!(denied.end.unwrap().unwrap_err().message, "no file is open");
    assert_eq!(f.editing.services.histories.selected(), before);
    let shown: Value = serde_json::from_str(&call_json(
        &mut f.editing,
        &json!({"verb":"member","member":empty,"call":{"verb":"window","widget":40,"ruler":41}})
            .to_string(),
    ))
    .unwrap();
    assert!(
        shown["children"].is_array(),
        "chrome remains composable: {shown}"
    );
}

#[test]
fn a_failed_open_keeps_the_binding_and_an_event_from_before_replacement_is_refused() {
    let mut f = Fixture::new();
    let Some(Member::Multitrack(editor)) = f.editing.member_mut(f.member) else {
        panic!()
    };
    editor.window(40, 41);
    editor.set_window(Some(39));
    let version = f.editing.version;
    let replaced = f.editing.start(
        f.member,
        &json!({"verb":"new_file"}),
        None,
        &mut f.disk,
        &mut f.ids,
    );
    assert!(matches!(replaced.end, Some(Ok(_))));
    let before = f.editing.multitrack_query(f.member, "file");
    let failed = f.editing.start(
        f.member,
        &json!({"verb":"open","path":f.folder.join("missing.json")}),
        None,
        &mut f.disk,
        &mut f.ids,
    );
    assert!(matches!(failed.end, Some(Err(_))));
    assert_eq!(f.editing.multitrack_query(f.member, "file"), before);
    let late = f.editing.start(
        f.member,
        &json!({"verb":"event","addr":"/gui_event", "args":[39,1,version,"overlap_layer"]}),
        None,
        &mut f.disk,
        &mut f.ids,
    );
    assert!(
        late.effects
            .iter()
            .any(|effect| effect["kind"] == "echo" && effect["answer"]["reason"].is_string()),
        "{late:?}"
    );
    assert!(!f.editing.can_undo());
    assert_eq!(f.editing.multitrack_query(f.member, "file"), before);
}

#[test]
fn a_snapshot_reopens_unsaved_contents_sources_and_checkpoint() {
    let mut f = Fixture::new();
    let measured = f.open("kept", 1);
    f.land(measured.run, Ok(()));
    let original = f.editing.multitrack_query(f.member, "file")["object"].clone();
    let applied = f.editing.start(
        f.member,
        &json!({"verb":"handle",
        "call":{"verb":"apply","intent":{"intent":"setmarker","marker":7,"at":3.0}}}),
        None,
        &mut f.disk,
        &mut f.ids,
    );
    assert_eq!(applied.end.unwrap().unwrap()["applied"], true);
    let captured = f.editing.multitrack_query(f.member, "snapshot");
    assert!(captured["path"].as_str().unwrap().ends_with("kept.json"));
    assert!(captured["file"]["sources"]["1"].is_object());
    let closed = f.editing.closing(f.member, "closeWindow");
    assert_eq!(closed["snapshot"], captured);
    let opened = f.editing.start(
        f.member,
        &json!({"verb":"open", "snapshot":captured}),
        None,
        &mut f.disk,
        &mut f.ids,
    );
    assert!(matches!(opened.end, Some(Ok(_))), "{opened:?}");
    let file = f.editing.multitrack_query(f.member, "file");
    assert_ne!(file["object"], original);
    assert_eq!(
        file["dirty"], true,
        "reopening does not confirm unsaved contents"
    );
    assert_eq!(f.editing.multitrack_query(f.member, "snapshot"), captured);
}

impl Fixture {
    fn second(&mut self) -> MemberId {
        let opened: Value = serde_json::from_str(&call_json(
            &mut self.editing,
            &json!({"verb":"openMultitrack", "key":"other", "multitrack":{}}).to_string(),
        ))
        .unwrap();
        opened["member"].as_u64().unwrap() as u32
    }
    fn marker(&mut self, member: MemberId, marker: i64) {
        let edited = self.editing.start(
            member,
            &json!({"verb":"handle", "call":{"verb":"apply",
                "intent":{"intent":"setmarker", "marker":marker, "at":2.0, "name":"cue"}}}),
            None,
            &mut self.disk,
            &mut self.ids,
        );
        assert_eq!(edited.end.unwrap().unwrap()["applied"], true);
    }
    fn markers(&mut self, member: MemberId) -> Option<Result<Value, Raised>> {
        self.editing
            .start(
                member,
                &json!({"verb":"handle", "call":{"verb":"ids", "of":"markers"}}),
                None,
                &mut self.disk,
                &mut self.ids,
            )
            .end
    }
}

#[test]
fn two_multitracks_in_one_application_keep_their_histories_apart() {
    let mut f = Fixture::new();
    let other = f.second();
    f.marker(f.member, 7);
    let undone = f.editing.start(
        other,
        &json!({"verb":"undo"}),
        None,
        &mut f.disk,
        &mut f.ids,
    );
    assert_eq!(undone.end, Some(Ok(json!(false))), "nothing to undo there");
    assert_eq!(f.markers(f.member), Some(Ok(json!({"ids":[7]}))));
    f.marker(other, 8);
    let undone = f.editing.start(
        f.member,
        &json!({"verb":"undo"}),
        None,
        &mut f.disk,
        &mut f.ids,
    );
    assert_eq!(undone.end, Some(Ok(json!(true))));
    assert_eq!(f.markers(f.member), Some(Ok(json!({"ids":[]}))));
    assert_eq!(f.markers(other), Some(Ok(json!({"ids":[8]}))));
}

#[test]
fn a_roll_joins_its_own_multitracks_order_whatever_its_key() {
    let mut f = Fixture::new();
    let other = f.second();
    let sequence = || -> crate::notes::Shared { Default::default() };
    let roll = |f: &mut Fixture, parent| {
        let opened: Value =
            serde_json::from_str(
                &f.editing
                    .open_notes_in(parent, "sequence:1", sequence(), "{}"),
            )
            .unwrap();
        opened["member"].as_u64().unwrap() as u32
    };
    let first = f.member;
    let first_roll = roll(&mut f, first);
    let other_roll = roll(&mut f, other);
    assert_ne!(
        f.editing.structure(first_roll),
        f.editing.structure(other_roll),
        "one key under two editors is two structures"
    );
    f.marker(first, 7);
    f.editing.select(Some(first_roll));
    assert!(
        f.editing.can_undo(),
        "the roll walks its multitrack's order"
    );
    f.editing.select(Some(other_roll));
    assert!(!f.editing.can_undo(), "and not the other multitrack's");
}

/// **A file that is not there is a row of the sources, marked**, and the
/// window says which it is: its box is silent, and nothing else tells why.
#[test]
fn a_missing_file_is_listed_marked_and_said() {
    let mut f = Fixture::new();
    let mut doc = MultitrackFile::new(Document::empty());
    for (id, name) in [(1, "here.wav"), (2, "takes/gone.wav")] {
        let source = Source::file(name.to_string(), Lifetime::Session);
        doc.sources
            .insert(SourceId(id), source.shaped(2, 96_000, 48_000.0));
    }
    std::fs::write(f.folder.join("here.wav"), b"sound").unwrap();
    let path = f.folder.join("missing-take.json");
    std::fs::write(&path, serde_json::to_vec(&doc).unwrap()).unwrap();
    let ran = f.editing.start(
        f.member,
        &json!({"verb":"open", "path":path}),
        None,
        &mut f.disk,
        &mut f.ids,
    );
    let said = (ran.effects.iter()).find(|e| e["kind"] == "say");
    assert_eq!(
        said.expect("it is said")["reason"],
        "did not open: takes/gone.wav"
    );
    let Some(Member::Multitrack(editor)) = f.editing.member(f.member) else {
        panic!()
    };
    let rows = editor.source_rows();
    let shown: Vec<_> = (rows.iter())
        .map(|row| (row.name.as_str(), row.mark.as_str(), row.used))
        .collect();
    assert_eq!(shown, [("here", "", Some(0)), ("gone", "!", Some(0))]);
    // and it is not placed, which would be a box of no length
    let refused = editor.placed(&[SourceId(2)]).unwrap_err();
    assert_eq!(refused, "takes/gone.wav is not there");
}

#[test]
fn a_multitrack_open_in_one_window_is_refused_in_another() {
    let mut f = Fixture::new();
    let other = f.second();
    for (member, window) in [(f.member, 39), (other, 49)] {
        let Some(Member::Multitrack(editor)) = f.editing.member_mut(member) else {
            panic!()
        };
        editor.set_window(Some(window));
    }
    let measured = f.open("held", 1);
    f.land(measured.run, Ok(()));
    let path = f.folder.join("held.json");
    // written another way, it is the same file
    let written = f.folder.join(".").join("held.json");
    assert_eq!(
        f.editing.window_holding_file(written.to_str().unwrap()),
        Some(39)
    );
    let before = f.editing.multitrack_query(other, "file");
    let again = f.editing.start(
        other,
        &json!({"verb":"open", "path":written}),
        None,
        &mut f.disk,
        &mut f.ids,
    );
    let Some(Err(raised)) = &again.end else {
        panic!("{:?}", again.end)
    };
    assert!(
        raised
            .message
            .ends_with("is open in another window, in the multitrack editor"),
        "{raised:?}"
    );
    assert_eq!(f.editing.multitrack_query(other, "file"), before);
    // the window that holds it opens it again from its file
    let reread = f.editing.start(
        f.member,
        &json!({"verb":"open", "path":path}),
        None,
        &mut f.disk,
        &mut f.ids,
    );
    assert!(!matches!(reread.end, Some(Err(_))), "{reread:?}");
    // a window that went holds nothing
    f.editing.window_gone(f.member, &mut f.ids);
    assert_eq!(f.editing.window_holding_file(path.to_str().unwrap()), None);
}

impl Fixture {
    /// The window as a standalone host holds it: numbered, with its close
    /// form and its dialogs, asking before it loses work when `asks`.
    fn windowed(&mut self, asks: bool) -> crate::forms::Ids {
        let ids: crate::forms::Ids = crate::multitrack::dialogs::names()
            .into_iter()
            .enumerate()
            .map(|(k, name)| (name, 60 + k as i32))
            .collect();
        let Some(Member::Multitrack(editor)) = self.editing.member_mut(self.member) else {
            panic!()
        };
        editor.set_close_form(Some(crate::closing::Ids {
            dialog: 51,
            save: 52,
            discard: 53,
            cancel: 54,
        }));
        editor.set_asks_to_close(asks);
        editor.set_saves(true);
        editor.set_dialogs(ids.clone());
        editor.window(40, 41);
        editor.set_window(Some(39));
        ids
    }
    fn gesture(&mut self, widget: i32, seq: i64, tag: &str, values: Value) -> Ran {
        let mut args = vec![
            json!(widget),
            json!(seq),
            json!(self.editing.version),
            json!(tag),
        ];
        args.extend(values.as_array().cloned().unwrap_or_default());
        self.editing.start(
            self.member,
            &json!({"verb":"event", "addr":"/gui_event", "args":args}),
            None,
            &mut self.disk,
            &mut self.ids,
        )
    }
    fn path(&mut self) -> Value {
        self.editing.multitrack_query(self.member, "file")["path"].clone()
    }
    /// **A gesture on the parameter `name`**, as any view of it reports it:
    /// its begin, its values each at a frame of the transport, and its end at
    /// the last of them. `None` for a frame leaves the transport as it is.
    fn drags(&mut self, name: &str, seq: i64, values: &[(Option<u64>, f64)], end: Option<u64>) {
        let id = self.editor().parameter(name);
        self.gesture(id, seq, "begin", json!([7]));
        for (at, value) in values {
            if let Some(at) = at {
                ROLLING.set(Some(*at));
            }
            self.gesture(id, seq, &value.to_string(), json!([value]));
        }
        if let Some(at) = end {
            ROLLING.set(Some(at));
        }
        self.gesture(id, seq, "end", json!([7]));
        if end.is_some() {
            ROLLING.set(None);
        }
    }
    /// One value of the parameter `name`, with no gesture around it.
    fn sets(&mut self, name: &str, seq: i64, tag: &str, values: Value) -> Ran {
        let id = self.editor().parameter(name);
        self.gesture(id, seq, tag, values)
    }
    /// What the window declares of the parameter `name`.
    fn declares(&self, name: &str) -> Value {
        let id = self.editor().parameter(name);
        let window = self.editor().clone().window(40, 41);
        let declared = window["params"].as_array().expect("params");
        declared
            .iter()
            .find(|p| p["id"] == id)
            .unwrap_or_else(|| panic!("{name} is declared"))
            .clone()
    }
    /// The parameter `widget` of the window shows, as it names it.
    fn shown_by(&self, widget: i32) -> Value {
        let window = self.editor().clone().window(40, 41);
        let control = find(&window, &|n| n["id"] == widget).expect("a control");
        control.get("index").unwrap_or(&control["value"])["param"].clone()
    }
}

/// The first node of `tree`, depth first, that `wanted` takes.
fn find<'a>(tree: &'a Value, wanted: &dyn Fn(&Value) -> bool) -> Option<&'a Value> {
    if wanted(tree) {
        return Some(tree);
    }
    let children = match tree {
        Value::Array(list) => list.iter().collect::<Vec<_>>(),
        Value::Object(map) => map.values().collect(),
        _ => Vec::new(),
    };
    children.into_iter().find_map(|c| find(c, wanted))
}

fn shows_close_form(ran: &Ran) -> bool {
    ran.effects.iter().any(|effect| {
        effect["kind"] == "echo"
            && effect["answer"].to_string().contains(r#""widget":51"#)
            && effect["answer"].to_string().contains(r#""open":1"#)
    })
}

#[test]
fn file_new_with_unsaved_work_asks_and_dont_save_replaces_the_multitrack() {
    let mut f = Fixture::new();
    let measured = f.open("asked", 1);
    f.land(measured.run, Ok(()));
    f.windowed(true);
    f.marker(f.member, 7);
    let asked = f.gesture(39, 1, "new_file", json!([]));
    assert!(shows_close_form(&asked), "{asked:?}");
    assert!(f.path().as_str().unwrap().ends_with("asked.json"));
    // Cancel keeps the multitrack as it is
    f.gesture(54, 2, "click", json!([]));
    assert!(f.path().as_str().unwrap().ends_with("asked.json"));
    assert_eq!(f.markers(f.member), Some(Ok(json!({"ids":[7]}))));
    // asked again, Don't save lets it go
    assert!(shows_close_form(&f.gesture(39, 3, "new_file", json!([]))));
    let replaced = f.gesture(53, 4, "click", json!([]));
    assert!(
        replaced
            .effects
            .iter()
            .any(|effect| effect["kind"] == "released"),
        "{replaced:?}"
    );
    assert_eq!(f.path(), Value::Null);
    assert_eq!(f.markers(f.member), Some(Ok(json!({"ids":[]}))));
    assert!(
        !f.editing.can_undo(),
        "the new multitrack has a history of its own"
    );
}

#[test]
fn file_close_after_save_waits_for_the_write_and_an_edit_meanwhile_keeps_it() {
    let mut f = Fixture::new();
    let measured = f.open("saving", 1);
    f.land(measured.run, Ok(()));
    f.windowed(true);
    f.marker(f.member, 7);
    assert!(shows_close_form(&f.gesture(39, 1, "close_file", json!([]))));
    let saving = f.gesture(52, 2, "click", json!([]));
    let render = saving.render.expect("the save waits on storage");
    assert!(f.path().as_str().unwrap().ends_with("saving.json"));
    // an edit while the save is written is work it does not hold
    f.marker(f.member, 8);
    let [Step::Store { path, contents }] = &render.steps[..] else {
        panic!()
    };
    std::fs::write(path, contents).unwrap();
    let landed = f.land(render.run, Ok(()));
    assert!(
        landed
            .effects
            .iter()
            .any(|effect| effect["kind"] == "say" && effect["reason"].is_string()),
        "{landed:?}"
    );
    assert!(f.path().as_str().unwrap().ends_with("saving.json"));
    // saved again with nothing moving, the close follows the write
    assert!(shows_close_form(&f.gesture(39, 3, "close_file", json!([]))));
    let render = f.gesture(52, 4, "click", json!([])).render.unwrap();
    let [Step::Store { path, contents }] = &render.steps[..] else {
        panic!()
    };
    std::fs::write(path, contents).unwrap();
    let closed = f.land(render.run, Ok(()));
    assert!(matches!(closed.end, Some(Ok(_))), "{closed:?}");
    assert_eq!(
        f.editing.multitrack_query(f.member, "file"),
        json!({"empty": true})
    );
}

/// **A save asked while a source is measured waits for it**, in place of being
/// refused, and then writes; one more asked meanwhile is told so.
#[test]
fn a_save_waits_for_the_work_under_way() {
    let mut f = Fixture::new();
    let measured = f.open("waiting", 1);
    f.windowed(true);
    f.marker(f.member, 7);
    let act = |f: &mut Fixture| {
        let save = json!({"verb": "save", "path": null});
        (f.editing).start(f.member, &save, None, &mut f.disk, &mut f.ids)
    };
    let asked = act(&mut f);
    assert!(asked.render.is_none() && asked.end.is_none(), "{asked:?}");
    assert!(f.editing.save_waits(f.member) && f.editing.recording());
    let again = act(&mut f);
    assert!(matches!(&again.end, Some(Err(why)) if why.message.contains("already waits")));
    // not before it ends
    let turn = |f: &mut Fixture| f.editing.recordings(&mut f.disk, &mut f.ids);
    assert!(turn(&mut f).iter().all(|(_, ran)| ran.render.is_none()));
    f.land(measured.run, Ok(()));
    let mut ran = turn(&mut f);
    let (_, ran) = ran.pop().expect("the save goes on");
    let render = ran.render.expect("the save waits on storage");
    assert!(matches!(&render.steps[..], [Step::Store { .. }]));
    assert!(!f.editing.save_waits(f.member));
}

#[test]
fn a_window_a_client_holds_changes_its_multitrack_without_asking() {
    let mut f = Fixture::new();
    let measured = f.open("held", 1);
    f.land(measured.run, Ok(()));
    f.windowed(false);
    f.marker(f.member, 7);
    let closed = f.gesture(39, 1, "close_file", json!([]));
    assert!(!shows_close_form(&closed));
    assert!(
        closed
            .effects
            .iter()
            .any(|effect| effect["kind"] == "released"),
        "{closed:?}"
    );
    assert_eq!(
        f.editing.multitrack_query(f.member, "file"),
        json!({"empty": true})
    );
}

#[test]
fn file_open_chooses_a_multitrack_in_the_form_and_opens_it_in_the_window() {
    let mut f = Fixture::new();
    let mut other = MultitrackFile::new(Document::empty());
    other
        .sources
        .insert(SourceId(1), Source::file("chosen-1.wav", Lifetime::Session));
    let path = f.folder.join("chosen.json");
    std::fs::write(&path, serde_json::to_vec(&other).unwrap()).unwrap();
    let ids = f.windowed(true);
    let shown = f.gesture(39, 1, "open_file", json!([]));
    assert!(
        shown.effects.iter().any(|effect| effect["kind"] == "echo"
            && effect["answer"]
                .to_string()
                .contains(&format!(r#""widget":{}"#, ids["open"]))),
        "{shown:?}"
    );
    let picked = f.gesture(ids["open"], 3, "chosen", json!(["Multitrack", path]));
    assert!(
        picked
            .effects
            .iter()
            .any(|effect| effect["kind"] == "publish"),
        "{picked:?}"
    );
    assert_eq!(f.path(), json!(path));
}

/// **A multitrack's file another program changed is read again** when the
/// window comes back with nothing unsaved: the window holds what the file
/// holds now, at the same path.
#[test]
fn a_multitrack_changed_on_disk_is_read_again_when_the_window_comes_back() {
    let mut f = Fixture::new();
    let file = |source: &str| {
        let mut doc = MultitrackFile::new(Document::empty());
        doc.sources
            .insert(SourceId(1), Source::file(source, Lifetime::Session));
        serde_json::to_vec(&doc).unwrap()
    };
    let path = f.folder.join("held.json");
    std::fs::write(&path, file("first-1.wav")).unwrap();
    let ids = f.windowed(true);
    f.gesture(39, 1, "open_file", json!([]));
    f.gesture(ids["open"], 2, "chosen", json!(["Multitrack", path]));
    assert_eq!(f.path(), json!(path));
    std::fs::write(&path, file("second-1.wav")).unwrap();
    let mut back = f.gesture(39, 3, "activated", json!([1]));
    assert!(
        back.effects.iter().any(|effect| effect["kind"] == "echo"
            && effect["answer"]["reason"] == "held.json changed on disk and was read again"),
        "{back:?}"
    );
    assert_eq!(f.path(), json!(path));
    let snapshot = f.editing.multitrack_query(f.member, "snapshot").to_string();
    assert!(snapshot.contains("second-1.wav"), "{snapshot}");
    assert!(!snapshot.contains("first-1.wav"), "{snapshot}");
    // gone: the window asks, and Save writes it there again
    while let Some(work) = back.render.take() {
        back = f.land(work.run, Err("no such take".into()));
    }
    std::fs::remove_file(&path).unwrap();
    let back = f.gesture(39, 4, "activated", json!([1]));
    let said = json!(back.effects).to_string();
    assert!(
        said.contains("no longer in") && said.contains("Ignore"),
        "{said}"
    );
    let saving = f.gesture(ids["gone:ok"], 5, "click", json!([]));
    assert!(
        saving.effects.iter().all(|e| e["kind"] != "say"),
        "{saving:?}"
    );
    let storage = saving.render.expect("the file is written");
    let [Step::Store { path: to, contents }] = &storage.steps[..] else {
        panic!("{storage:?}");
    };
    std::fs::write(to, contents).unwrap();
    f.land(storage.run, Ok(()));
    let again = std::fs::read_to_string(&path).unwrap();
    assert!(again.contains("second-1.wav"), "{again}");
}

/// **A take written anew is read again when the window comes back**: what was
/// measured of it goes, it is measured again and handed to the engine again,
/// and the window says which file. A script's play looks too, and a window
/// that finds the file as it was does nothing.
#[test]
fn a_take_changed_on_disk_is_read_again_when_the_window_comes_back() {
    let mut f = Fixture::new();
    let take = f.folder.join("take.wav");
    std::fs::write(&take, b"as it was").unwrap();
    let mut doc = MultitrackFile::new(Document::empty());
    doc.sources.insert(
        SourceId(1),
        Source::file(take.to_str().unwrap(), Lifetime::Session),
    );
    doc.multitrack = serde_json::from_value(json!({"tracks": [{"id": 10, "take_lanes": [{
        "id": 11, "regions": [{"id": 12, "position": 0.0, "length": 0.002,
            "content": {"fill": "window", "window": {"source": {"source": 1, "lifetime": "session"},
                "start": 0.0, "duration": 0.002}}}]}]}]}))
    .unwrap();
    let path = f.folder.join("song.json");
    std::fs::write(&path, serde_json::to_vec(&doc).unwrap()).unwrap();
    let ids = f.windowed(true);
    f.gesture(39, 1, "open_file", json!([]));
    let opened = f.gesture(ids["open"], 2, "chosen", json!(["Multitrack", path]));
    let measured = |f: &mut Fixture, run: u64| {
        f.land(run, Ok(()));
        let peaks = f.peaks(1).expect("its peaks");
        measure(&peaks);
        peaks
    };
    let peaks = measured(&mut f, opened.render.expect("a measure").run);
    let same = f.gesture(39, 3, "activated", json!([1]));
    assert!(same.render.is_none(), "{same:?}");

    std::fs::write(&take, b"another program's").unwrap();
    let taken = TAKES.get();
    let back = f.gesture(39, 4, "activated", json!([1]));
    let said = "take.wav changed on disk and was read again";
    assert!(
        back.effects.iter().any(|effect| effect["reason"] == said),
        "{back:?}"
    );
    assert_eq!(TAKES.get(), taken + 1, "handed to the engine again");
    assert!(f.disk.deleted.contains(&peaks), "{:?}", f.disk.deleted);
    measured(&mut f, back.render.expect("measured again").run);

    std::fs::write(&take, b"and another's").unwrap();
    let play = json!({"verb": "play", "range": null, "looping": false});
    let played = f
        .editing
        .start(f.member, &play, None, &mut f.disk, &mut f.ids);
    assert_eq!(TAKES.get(), taken + 2);
    assert!(played.render.is_some(), "{played:?}");
}

/// **Peaks older than their file are not its**: a multitrack opened over a
/// file written after it was measured measures it again, and so over peaks of
/// another length.
#[test]
fn peaks_of_the_file_before_are_measured_again_at_the_open() {
    use crate::multitrack::sources::{Place, take};
    use clausters_core::analysis::peaks::MultiPyramid;
    let mut f = Fixture::new();
    let path = f.folder.join("take.wav").to_str().unwrap().to_string();
    let place = Place::of(f.folder.join("song.json").to_str().unwrap());
    let peaks = place.peaks_for(&path);
    std::fs::create_dir_all(place.folder_of("peaks")).unwrap();
    let write = |frames: usize| {
        MultiPyramid::build_interleaved(&vec![0.5; frames], 1, 64)
            .write_cache(&peaks)
            .unwrap();
    };
    let mut measures = || {
        let (file, measure) = take(&path, &place, &mut |p| f.disk.header(p)).unwrap();
        assert_eq!(file.peaks.is_some(), measure.is_none());
        measure.is_some()
    };
    std::fs::write(&path, b"one").unwrap();
    write(128);
    assert!(!measures(), "of the file as it is");
    write(64);
    assert!(measures(), "of another length");
    write(128);
    std::thread::sleep(std::time::Duration::from_millis(20));
    std::fs::write(&path, b"two").unwrap();
    assert!(measures(), "of the file before");
}

#[test]
fn a_multitrack_opened_read_only_is_so_alone_and_the_one_in_its_place_saves() {
    let mut f = Fixture::new();
    let mut doc = MultitrackFile::new(Document::empty());
    doc.sources
        .insert(SourceId(1), Source::file("kept-1.wav", Lifetime::Session));
    let path = f.folder.join("kept.json");
    std::fs::write(&path, serde_json::to_vec(&doc).unwrap()).unwrap();
    f.windowed(false);
    let opened = f.editing.start(
        f.member,
        &json!({"verb":"open", "path":path, "saveTo":null}),
        None,
        &mut f.disk,
        &mut f.ids,
    );
    assert!(matches!(opened.end, Some(Ok(_))), "{opened:?}");
    let save = |f: &mut Fixture| f.editing.action_states(f.member)["save"].clone();
    assert!(save(&mut f)["reason"].is_string(), "{}", save(&mut f));
    let saving = f.gesture(39, 1, "save", json!([]));
    assert!(saving.render.is_none(), "nothing written over the file");
    f.gesture(39, 2, "new_file", json!([]));
    assert!(save(&mut f)["reason"].is_null(), "{}", save(&mut f));
    // the new multitrack has no file: its Save asks where, in Save as
    let asked = f.gesture(39, 3, "save", json!([]));
    assert!(asked.render.is_none(), "{asked:?}");
}

fn a_roll(f: &mut Fixture, parent: MemberId, key: &str) -> MemberId {
    let sequence: crate::notes::Shared = Default::default();
    let opened: Value =
        serde_json::from_str(
            &f.editing
                .open_notes_in(parent, key, sequence, r#"{"rate": 100.0}"#),
        )
        .unwrap();
    let member = opened["member"].as_u64().unwrap() as MemberId;
    for call in [
        json!({"verb": "window", "widget": 80}),
        json!({"verb": "sync", "window": 79}),
    ] {
        call_json(
            &mut f.editing,
            &json!({"verb": "member", "member": member, "call": call}).to_string(),
        );
    }
    member
}

/// **An undo the multitrack's key takes corrects the roll it moved**, as
/// one a client asks for does: the roll walks the multitrack's history, so
/// its window is answered with the step too, not only the multitrack's.
#[test]
fn a_keyed_undo_in_the_multitrack_corrects_its_roll() {
    use clausters_document::EventSequence;
    use clausters_document::events::Event as SeqEvent;

    let mut f = Fixture::new();
    let first = f.member;
    let Some(Member::Multitrack(editor)) = f.editing.member_mut(first) else {
        panic!()
    };
    editor.window(40, 41);
    editor.set_window(Some(39));
    let sequence: crate::notes::Shared =
        std::sync::Arc::new(std::sync::Mutex::new(EventSequence::new(vec![
            SeqEvent::new(0.0, json!({"midinote": 60, "sustain": 1.0, "amp": 0.1})),
        ])));
    let opened: Value = serde_json::from_str(&f.editing.open_notes_in(
        first,
        "sequence:5",
        sequence.clone(),
        r#"{"rate": 100.0}"#,
    ))
    .unwrap();
    let roll = opened["member"].as_u64().unwrap() as MemberId;
    for call in [
        json!({"verb": "window", "widget": 80}),
        json!({"verb": "sync", "window": 79}),
    ] {
        call_json(
            &mut f.editing,
            &json!({"verb": "member", "member": roll, "call": call}).to_string(),
        );
    }
    let moved = json!([
        80,
        1,
        f.editing.version,
        "notes",
        1,
        50.0,
        100.0,
        67.0,
        13.0,
        0.0
    ]);
    let edited = f.editing.start(
        roll,
        &json!({"verb": "event", "addr": "/gui_event", "args": moved}),
        None,
        &mut f.disk,
        &mut f.ids,
    );
    assert!(
        edited.end.is_none() || matches!(edited.end, Some(Ok(_))),
        "{edited:?}"
    );
    assert_eq!(
        sequence.lock().unwrap().events[0].data.0["midinote"],
        json!(67.0)
    );
    f.editing.select(Some(first));
    let undone = f.gesture(39, 2, "undo", json!([]));
    assert_eq!(
        sequence.lock().unwrap().events[0].data.0["midinote"],
        json!(60)
    );
    assert!(
        undone.effects.iter().any(|effect| effect["kind"] == "echo"
            && effect["answer"].to_string().contains(r#""widget":80"#)),
        "the roll is corrected: {undone:?}"
    );
}

#[test]
fn a_multitrack_let_go_takes_the_order_its_rolls_are_in() {
    let mut f = Fixture::new();
    let first = f.member;
    let roll = a_roll(&mut f, first, "sequence:5");
    f.marker(first, 7);
    f.editing.select(Some(roll));
    assert!(
        f.editing.can_undo(),
        "the roll walks its multitrack's order"
    );
    let replaced = f.editing.start(
        first,
        &json!({"verb":"new_file"}),
        None,
        &mut f.disk,
        &mut f.ids,
    );
    assert!(matches!(replaced.end, Some(Ok(_))), "{replaced:?}");
    f.editing.select(Some(roll));
    assert!(
        !f.editing.can_undo(),
        "nothing walks a multitrack let go of"
    );
    f.editing.select(Some(first));
    assert!(
        !f.editing.can_undo(),
        "and the new multitrack has its own order"
    );
}

#[test]
fn a_rolls_file_close_closes_it_and_lets_its_transport_go() {
    let mut f = Fixture::new();
    let first = f.member;
    let roll = a_roll(&mut f, first, "sequence:5");
    let opened = f
        .editing
        .start(roll, &json!({"verb":"open"}), None, &mut f.disk, &mut f.ids);
    assert!(matches!(opened.end, Some(Ok(_))), "{opened:?}");
    assert!(f.editing.rolls.contains_key(&roll));
    let closed = f.editing.start(
        roll,
        &json!({"verb":"event", "addr":"/gui_event", "args":[79, 1, f.editing.version, "menu", "close"]}),
        None,
        &mut f.disk,
        &mut f.ids,
    );
    assert!(
        closed
            .effects
            .iter()
            .any(|effect| effect["kind"] == "closeWindow"),
        "{closed:?}"
    );
    assert!(!f.editing.rolls.contains_key(&roll));
}

/// **A roll's history is its tune's**: a new one, a file opened or a close
/// begins another, with nothing to undo and nothing listed but its start, so
/// no step writes a note of the tune let go of into the next.
#[test]
fn a_roll_that_lets_its_tune_go_has_nothing_of_it_to_undo() {
    use clausters_document::EventSequence;
    use clausters_document::events::Event as SeqEvent;
    use std::sync::{Arc, Mutex};
    let mut f = Fixture::new();
    let note = SeqEvent::new(0.0, json!({"midinote": 60, "sustain": 1.0, "amp": 0.1}));
    let tune = EventSequence::new(vec![note]);
    let path = f.folder.join("tune.clseq");
    std::fs::write(&path, crate::notes::file::write(&tune).unwrap()).unwrap();
    for next in [
        json!({"verb": "new_file"}),
        json!({"verb": "open_file", "path": path}),
        json!({"verb": "close_file"}),
    ] {
        let sequence = Arc::new(Mutex::new(tune.clone()));
        let opened: Value = serde_json::from_str(&f.editing.open_notes_at(
            crate::editing::Place::Apart,
            &next.to_string(),
            sequence.clone(),
            r#"{"rate": 100.0}"#,
        ))
        .unwrap();
        let member = opened["member"].as_u64().unwrap() as MemberId;
        for call in [
            json!({"verb": "window", "widget": 80}),
            json!({"verb": "sync", "window": 79}),
        ] {
            call_json(
                &mut f.editing,
                &json!({"verb": "member", "member": member, "call": call}).to_string(),
            );
        }
        let moved = json!([80, 1, 0, "notes", 1, 50.0, 100.0, 67.0, 13.0, 0.0]);
        let event = crate::turn::Event {
            addr: "/gui_event".into(),
            args: moved.as_array().unwrap().clone(),
        };
        f.editing.event(member, &event).unwrap();
        f.editing.select(Some(member));
        assert!(f.editing.can_undo(), "{next}: edited");
        let done = f
            .editing
            .start(member, &next, None, &mut f.disk, &mut f.ids);
        assert!(!matches!(done.end, Some(Err(_))), "{next}: {done:?}");
        let after = sequence.lock().unwrap().clone();
        f.editing.select(Some(member));
        assert!(!f.editing.can_undo(), "{next}: nothing to undo");
        f.editing.step(Direction::Undo);
        assert_eq!(*sequence.lock().unwrap(), after, "{next}");
    }
}

/// **A copy in another kind of file leaves the window as it was**: a score
/// opened in a roll is saved as a sequence, under a name asked for, and a MIDI
/// file written of it is neither the roll's file nor what it has saved.
#[test]
fn a_copy_written_leaves_the_roll_with_its_file_and_its_unsaved_work() {
    use clausters_document::EventSequence;
    use clausters_document::events::Event as SeqEvent;
    use std::sync::{Arc, Mutex};
    let mut f = Fixture::new();
    let keys = json!({"midinote": 60, "dur": 1.0, "instrument": "pluck"});
    let mut page = EventSequence::new(vec![SeqEvent::new(0.0, keys)]);
    page.page = true;
    let sequence = Arc::new(Mutex::new(page));
    let opened: Value = serde_json::from_str(&f.editing.open_notes_at(
        crate::editing::Place::Apart,
        "copy",
        sequence.clone(),
        r#"{"rate": 100.0}"#,
    ))
    .unwrap();
    let member = opened["member"].as_u64().unwrap() as MemberId;
    let score = f.folder.join("tune.mei").to_string_lossy().into_owned();
    let own = f.folder.join("tune.clseq").to_string_lossy().into_owned();
    let midi = f.folder.join("tune.mid").to_string_lossy().into_owned();
    for call in [
        json!({"verb": "window", "widget": 80}),
        json!({"verb": "sync", "window": 79, "asks": true, "path": score}),
    ] {
        let call = json!({"verb": "member", "member": member, "call": call});
        call_json(&mut f.editing, &call.to_string());
    }
    let save = |f: &mut Fixture, asked: Value| {
        (f.editing).start(member, &asked, None, &mut f.disk, &mut f.ids)
    };
    // the score is not the roll's to write over
    let refused = save(&mut f, json!({"verb": "save"}));
    assert!(matches!(refused.end, Some(Err(_))), "{refused:?}");
    for (path, copy) in [(&own, false), (&midi, true)] {
        if copy {
            sequence.lock().unwrap().events[0].at = clausters_document::Beat(1.0);
            f.editing.version += 1;
        }
        let saved = save(&mut f, json!({"verb": "save", "path": path}));
        let run = saved.render.expect("the save waits on storage").run;
        let landed = (f.editing).land(member, run, Ok(()), None, &mut f.disk, &mut f.ids);
        assert_eq!(landed.end, Some(Ok(json!({"destination": path}))));
        let said = serde_json::to_string(&landed.effects).unwrap();
        assert_eq!(
            said.contains("a copy is written to tune.mid, without its notation and the defs"),
            copy
        );
        assert_eq!(said.contains(r#""news":true"#), copy, "no refusal: {said}");
        assert_eq!(f.editing.document_path(member), Some(own.clone()));
        let title = f.editing.window_title(member).unwrap();
        assert_eq!(title.starts_with('*'), copy, "{title}");
    }
}

/// **A window beside a roll keeps the tune the roll lets go of**, with its
/// edits: the roll goes on over a sequence of its own, and from there neither
/// edits, nor walks back, what the other holds.
#[test]
fn a_view_beside_a_roll_keeps_the_tune_it_lets_go_of() {
    use crate::editing::Place;
    use clausters_document::EventSequence;
    use clausters_document::events::Event as SeqEvent;
    use std::sync::{Arc, Mutex};
    for next in ["new_file", "close_file"] {
        let mut f = Fixture::new();
        let note = SeqEvent::new(0.0, json!({"midinote": 60, "sustain": 1.0, "amp": 0.1}));
        let tune: crate::notes::Shared = Arc::new(Mutex::new(EventSequence::new(vec![note])));
        let open = |f: &mut Fixture, place, widget: i32| -> MemberId {
            let opened: Value = serde_json::from_str(&f.editing.open_notes_at(
                place,
                "tune",
                tune.clone(),
                r#"{"rate": 100.0}"#,
            ))
            .unwrap();
            let member = opened["member"].as_u64().unwrap() as MemberId;
            for call in [
                json!({"verb": "window", "widget": widget}),
                json!({"verb": "sync", "window": widget - 1}),
            ] {
                let call = json!({"verb": "member", "member": member, "call": call});
                call_json(&mut f.editing, &call.to_string());
            }
            member
        };
        let roll = open(&mut f, Place::Apart, 80);
        let beside = open(&mut f, Place::Beside(roll), 90);
        let edit = |f: &mut Fixture, member: MemberId, widget: i32, pitch: f64| {
            let version = f.editing.version();
            let moved = json!([
                widget, version, 0, "notes", 1, 50.0, 100.0, pitch, 13.0, 0.0
            ]);
            let event = crate::turn::Event {
                addr: "/gui_event".into(),
                args: moved.as_array().unwrap().clone(),
            };
            f.editing.event(member, &event).unwrap();
        };
        let pitch = || tune.lock().unwrap().events[0].keys()["midinote"].clone();
        edit(&mut f, roll, 80, 67.0);
        assert_eq!(pitch(), 67.0);

        let verb = json!({"verb": next});
        let done = f.editing.start(roll, &verb, None, &mut f.disk, &mut f.ids);
        assert!(!matches!(done.end, Some(Err(_))), "{next}: {done:?}");
        assert_eq!(pitch(), 67.0, "{next}: the tune is as it was");
        f.editing.select(Some(roll));
        assert!(!f.editing.can_undo(), "{next}: nothing of it in the roll");
        f.editing.step(Direction::Undo);
        assert_eq!(pitch(), 67.0, "{next}");

        f.editing.select(Some(beside));
        assert!(f.editing.can_undo(), "{next}: the other keeps its history");
        f.editing.step(Direction::Undo);
        assert_eq!(pitch(), 60, "{next}: and walks the tune");
        edit(&mut f, beside, 90, 72.0);
        assert_eq!(pitch(), 72.0, "{next}");
    }
}

/// **A roll that saved a file and closed holds it no more**: its window
/// is freed by the application, which no `/gui_closed` answers, so the
/// close itself lets the file go and a later open of it is not refused as
/// open in another window.
#[test]
fn a_roll_saved_and_closed_lets_its_file_be_opened_again() {
    let mut f = Fixture::new();
    let open = |f: &mut Fixture, key: &str| -> MemberId {
        let opened: Value = serde_json::from_str(&f.editing.open_notes(
            key,
            Default::default(),
            r#"{"rate": 100.0}"#,
        ))
        .unwrap();
        let member = opened["member"].as_u64().unwrap() as MemberId;
        for call in [
            json!({"verb": "window", "widget": 80}),
            json!({"verb": "sync", "window": 79}),
        ] {
            call_json(
                &mut f.editing,
                &json!({"verb": "member", "member": member, "call": call}).to_string(),
            );
        }
        member
    };
    let roll = open(&mut f, "first");
    let start = |f: &mut Fixture, member: MemberId, action: Value| {
        f.editing
            .start(member, &action, None, &mut f.disk, &mut f.ids)
    };
    start(&mut f, roll, json!({"verb": "open"}));
    let path = f.folder.join("roll.json");
    let saved = start(&mut f, roll, json!({"verb": "save", "path": path}));
    let render = saved.render.expect("the save waits on storage");
    let [Step::Store { path: to, contents }] = &render.steps[..] else {
        panic!("a storage step")
    };
    std::fs::write(to, contents).unwrap();
    f.editing
        .land(roll, render.run, Ok(()), None, &mut f.disk, &mut f.ids);
    let held = path.to_str().unwrap();
    assert_eq!(f.editing.window_holding_file(held), Some(79));
    // a document of another window is not saved over it, however it is named
    let there = std::fs::read(&path).unwrap();
    let second = open(&mut f, "beside");
    let call = json!({"verb": "sync", "window": 89});
    call_json(
        &mut f.editing,
        &json!({"verb": "member", "member": second, "call": call}).to_string(),
    );
    if let Some(Member::Multitrack(editor)) = f.editing.member_mut(f.member) {
        editor.set_window(Some(39));
    }
    start(&mut f, second, json!({"verb": "open"}));
    for member in [second, f.member] {
        let onto = f.folder.join(".").join("roll.json");
        let refused = start(&mut f, member, json!({"verb": "save", "path": onto}));
        assert!(refused.render.is_none(), "nothing is written");
        let Some(Err(raised)) = refused.end else {
            panic!("{refused:?}")
        };
        assert!(
            raised.message.contains("open in another window"),
            "{raised:?}"
        );
    }
    assert_eq!(std::fs::read(&path).unwrap(), there);
    // File > Close, as the host goes: the effect, then the member forgotten
    let at = f.editing.version;
    let closed = start(
        &mut f,
        roll,
        json!({"verb": "event", "addr": "/gui_event", "args": [79, 1, at, "menu", "close"]}),
    );
    assert!(
        closed
            .effects
            .iter()
            .any(|effect| effect["kind"] == "closeWindow"),
        "{closed:?}"
    );
    f.editing.window_gone(roll, &mut f.ids);
    assert_eq!(f.editing.window_holding_file(held), None);
    let other = open(&mut f, "second");
    start(&mut f, other, json!({"verb": "open"}));
    let reopened = start(&mut f, other, json!({"verb": "open_file", "path": path}));
    assert!(
        !reopened
            .effects
            .iter()
            .any(|effect| effect["kind"] == "say"),
        "{reopened:?}"
    );
}

/// **Two views of one sequence are one history and two conversations**: an
/// edit in one is corrected in the other and undone from either, a gesture
/// the other made against the picture before it is refused as overtaken
/// there alone, and the grid each snaps to stays its own.
#[test]
fn two_rolls_share_edits_and_history_and_keep_their_conversations() {
    use clausters_document::EventSequence;
    use clausters_document::events::Event as SeqEvent;
    use std::sync::{Arc, Mutex};

    let sequence = Arc::new(Mutex::new(EventSequence::new(vec![SeqEvent::new(
        0.0,
        json!({"midinote": 60, "sustain": 1.0, "amp": 0.1}),
    )])));
    let mut editing = Editing::new();
    let mut open = |widget: i64, window: i64| {
        let opened: Value = serde_json::from_str(&editing.open_notes(
            "seq",
            sequence.clone(),
            r#"{"rate": 100.0}"#,
        ))
        .unwrap();
        let member = opened["member"].as_u64().unwrap() as MemberId;
        for call in [
            json!({"verb": "window", "widget": widget}),
            json!({"verb": "sync", "window": window}),
        ] {
            call_json(
                &mut editing,
                &json!({"verb": "member", "member": member, "call": call}).to_string(),
            );
        }
        member
    };
    let (left, right) = (open(40, 39), open(50, 49));
    assert_eq!(editing.structure(left), editing.structure(right));
    let gesture = |widget: i64, against: i64, tag: &str, values: Vec<Value>| {
        let mut args = vec![json!(widget), json!(1), json!(against), json!(tag)];
        args.extend(values);
        crate::turn::Event {
            addr: "/gui_event".into(),
            args,
        }
    };
    let moved = |pitch: f64| {
        vec![
            json!(1),
            json!(50.0),
            json!(100.0),
            json!(pitch),
            json!(13.0),
            json!(0.0),
        ]
    };
    let against = editing.version();
    let turned = editing
        .event(left, &gesture(40, against, "notes", moved(67.0)))
        .unwrap();
    assert!(turned.outcome.changed());
    assert!(
        turned.corrections.iter().any(|c| c.member == right),
        "the other window is corrected"
    );
    let stale = editing
        .event(right, &gesture(50, against, "notes", moved(72.0)))
        .unwrap();
    assert!(
        !stale.outcome.changed(),
        "overtaken in the window that drew the old picture"
    );
    assert_eq!(
        sequence.lock().unwrap().get(1).unwrap().data.0["midinote"],
        json!(67.0)
    );
    let now = editing.version();
    let left_turn = editing
        .event(left, &gesture(40, now, "notes", moved(69.0)))
        .unwrap();
    assert!(left_turn.outcome.changed(), "and only there");
    let at = editing.version();
    editing
        .event(left, &gesture(39, at, "snap", vec![]))
        .unwrap();
    let (snap_left, snap_right) = match (editing.member(left), editing.member(right)) {
        (Some(Member::Notes(a)), Some(Member::Notes(b))) => (a.snap(), b.snap()),
        _ => panic!(),
    };
    assert_ne!(snap_left, snap_right, "the view's own");
    editing.select(Some(right));
    assert!(
        editing.step(Direction::Undo).stepped,
        "undone from the other"
    );
    assert_eq!(
        sequence.lock().unwrap().get(1).unwrap().data.0["midinote"],
        json!(67.0)
    );
}

/// **The notes of two boxes have two names in the history**: what the
/// multitrack calls each, and not what notes are.
#[test]
fn the_history_names_the_notes_of_a_box_by_the_box() {
    let mut f = Fixture::new();
    let first = f.member;
    let names: Vec<String> = [5, 6]
        .into_iter()
        .map(|source| {
            let sequence: crate::notes::Shared = Default::default();
            f.editing
                .bind_sequence(first, SourceId(source), sequence.clone());
            let opened: Value = serde_json::from_str(&f.editing.open_notes_in(
                first,
                &format!("sequence:{source}"),
                sequence,
                r#"{"rate": 100.0}"#,
            ))
            .unwrap();
            let roll = opened["member"].as_u64().unwrap() as MemberId;
            let structure = f.editing.structure(roll).unwrap();
            let history = f.editing.services.histories.selected_history();
            f.editing.structure_name(structure, history)
        })
        .collect();
    assert_eq!(names, ["sequence 5", "sequence 6"]);
}

/// **A roll closed and opened again is the same member over the same
/// object**, and its entries are still walked.
#[test]
fn a_roll_closed_and_reopened_keeps_its_object_and_its_entries() {
    let mut f = Fixture::new();
    let first = f.member;
    let sequence: crate::notes::Shared = Default::default();
    let open = |f: &mut Fixture, sequence: &crate::notes::Shared| -> MemberId {
        let opened: Value = serde_json::from_str(&f.editing.open_notes_in(
            first,
            "sequence:5",
            sequence.clone(),
            r#"{"rate": 100.0}"#,
        ))
        .unwrap();
        opened["member"].as_u64().unwrap() as MemberId
    };
    let roll = open(&mut f, &sequence);
    f.marker(first, 7);
    f.editing.window_gone(roll, &mut f.ids);
    let again = open(&mut f, &sequence);
    assert_eq!(again, roll);
    let Some(Member::Notes(editor)) = f.editing.member(again) else {
        panic!()
    };
    assert!(std::sync::Arc::ptr_eq(editor.sequence(), &sequence));
    f.editing.select(Some(again));
    assert!(f.editing.can_undo());
}

/// **A score is an application's member**: opened in the context that holds
/// the engine it takes a transport from, a handler's verb and a gesture are
/// its turns, its file goes through the application's storage, a read that
/// fails leaves it, and File > Close closes it and lets the transport go.
#[cfg(feature = "notation")]
#[test]
fn a_score_runs_through_the_applications_door() {
    use clausters_notation::{AnyEngraver, Score, sheet_to_mei, voice_to_sheet};
    use std::sync::{Arc, Mutex};

    let mut f = Fixture::new();
    let mei = sheet_to_mei(&voice_to_sheet(&[], "4/4", "G2", "C")).unwrap();
    let engraver = AnyEngraver::new(crate::editing::tests::Kept(Mutex::new(String::new())));
    let score = Arc::new(Mutex::new(Score::open(engraver, &mei).unwrap()));
    let opened: Value =
        serde_json::from_str(&f.editing.open_score("score:1", score.clone(), "{}")).unwrap();
    let member = opened["member"].as_u64().unwrap() as MemberId;
    for call in [
        json!({"verb": "window", "widget": 80, "scroll": 81, "status": 82}),
        json!({"verb": "sync", "window": 79}),
    ] {
        call_json(
            &mut f.editing,
            &json!({"verb": "member", "member": member, "call": call}).to_string(),
        );
    }
    let start = |f: &mut Fixture, action: Value| {
        f.editing
            .start(member, &action, None, &mut f.disk, &mut f.ids)
    };
    let transport = start(&mut f, json!({"verb": "open"}));
    assert!(
        transport
            .effects
            .iter()
            .any(|effect| effect["kind"] == "transport"),
        "{transport:?}"
    );
    assert!(f.editing.rolls.contains_key(&member));
    assert_eq!(
        f.editing.query(member, "transport")["rolling"],
        false,
        "it answers as a roll does"
    );
    // nothing selected: refused, with why, and still answered
    let refused = start(
        &mut f,
        json!({"verb": "act", "call": {"action": "articulation", "name": "stacc"}}),
    );
    let end = refused.end.unwrap().unwrap();
    assert_eq!(end["changed"], false);
    assert!(end["refused"].is_string(), "{end}");
    // the file: no path yet, then written and its own
    let no_file = start(&mut f, json!({"verb": "save"}));
    assert!(matches!(no_file.end, Some(Err(_))), "{no_file:?}");
    let path = f.folder.join("score.mei");
    let saved = start(&mut f, json!({"verb": "save", "path": path}));
    assert!(
        saved.end.is_none(),
        "a save is not confirmed before storage"
    );
    let render = saved.render.expect("the save waits on storage");
    let [Step::Store { path: to, contents }] = &render.steps[..] else {
        panic!("a storage step")
    };
    std::fs::write(to, contents).unwrap();
    let landed = land(&mut f, member, render.run, Ok(()));
    assert_eq!(
        landed.end.unwrap().unwrap()["destination"],
        json!(path),
        "answered where"
    );
    let mei = score.lock().unwrap().mei();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), mei);
    let again = start(&mut f, json!({"verb": "save"}));
    assert!(again.render.is_some(), "{again:?}");
    let render = again.render.unwrap();
    land(&mut f, member, render.run, Ok(()));
    // a read that fails leaves the score
    let missing = f.folder.join("missing.mei");
    let failed = start(&mut f, json!({"verb": "open_file", "path": missing}));
    assert!(matches!(failed.end, Some(Err(_))), "{failed:?}");
    assert_eq!(score.lock().unwrap().mei(), mei);
    // File > Close, nothing to lose
    let at = f.editing.version;
    let closed = start(
        &mut f,
        json!({"verb": "event", "addr": "/gui_event", "args": [79, 1, at, "menu", "close"]}),
    );
    assert!(
        closed
            .effects
            .iter()
            .any(|effect| effect["kind"] == "closeWindow"),
        "{closed:?}"
    );
    assert!(!f.editing.rolls.contains_key(&member));
}

/// A store of a score member landed.
#[cfg(feature = "notation")]
fn land(f: &mut Fixture, member: MemberId, run: u64, result: Result<(), String>) -> Ran {
    f.editing
        .land(member, run, result, None, &mut f.disk, &mut f.ids)
}

/// A score member of `f`'s, its window numbered, holding `f`'s one blank.
#[cfg(feature = "notation")]
fn score_member(f: &mut Fixture, request: Value) -> (MemberId, crate::score::Shared) {
    use clausters_notation::{AnyEngraver, Score, sheet_to_mei, voice_to_sheet};
    use std::sync::{Arc, Mutex};
    let mei = sheet_to_mei(&voice_to_sheet(&[], "4/4", "G2", "C")).unwrap();
    let engraver = AnyEngraver::new(crate::editing::tests::Kept(Mutex::new(String::new())));
    let score = Arc::new(Mutex::new(Score::open(engraver, &mei).unwrap()));
    let opened: Value = serde_json::from_str(&f.editing.open_score_at(
        crate::editing::Place::Apart,
        "score:file",
        score.clone(),
        &request.to_string(),
    ))
    .unwrap();
    let member = opened["member"].as_u64().unwrap() as MemberId;
    let ids: Vec<(String, i64)> = crate::score::dialogs::names()
        .into_iter()
        .zip(200..)
        .collect();
    let numbered: serde_json::Map<String, Value> =
        ids.iter().map(|(n, i)| (n.clone(), json!(i))).collect();
    for call in [
        json!({"verb": "window", "widget": 80, "scroll": 81, "status": 82,
            "dialogs": numbered}),
        json!({"verb": "sync", "window": 79, "asks": true}),
    ] {
        call_json(
            &mut f.editing,
            &json!({"verb": "member", "member": member, "call": call}).to_string(),
        );
    }
    f.editing.start(
        member,
        &json!({"verb": "open"}),
        None,
        &mut f.disk,
        &mut f.ids,
    );
    (member, score)
}

/// The file a score member's window has: its path and whether it is dirty.
#[cfg(feature = "notation")]
fn score_file(f: &mut Fixture, member: MemberId) -> Value {
    f.editing.query(member, "file")
}

/// **A save that fails changes nothing**, and what waited for it stays: the
/// close form's Save with a read-only target leaves the window, its document
/// and the file it had; a save that lands confirms the revision it prepared,
/// so an edit made meanwhile keeps the window open and the score unsaved.
#[cfg(feature = "notation")]
#[test]
fn a_score_s_save_is_confirmed_before_what_waits_for_it() {
    let mut f = Fixture::new();
    let (member, score) = score_member(&mut f, json!({}));
    let path = f.folder.join("kept.mei");
    let start = |f: &mut Fixture, action: Value| {
        f.editing
            .start(member, &action, None, &mut f.disk, &mut f.ids)
    };
    let edit = json!({"verb": "act", "call": {"action": "page", "landscape": true}});
    let saving = start(&mut f, json!({"verb": "save", "path": path}));
    let render = saving.render.unwrap();
    assert_eq!(score_file(&mut f, member)["path"], Value::Null, "not yet");
    let failed = land(&mut f, member, render.run, Err("the disk is full".into()));
    assert!(matches!(failed.end, Some(Err(_))), "{failed:?}");
    assert_eq!(score_file(&mut f, member)["path"], Value::Null);
    // a landing again is nobody's
    assert!(land(&mut f, member, render.run, Ok(())).end.is_none());
    // the prepared revision is what is written, whatever is typed meanwhile
    let saving = start(&mut f, json!({"verb": "save", "path": path}));
    let render = saving.render.unwrap();
    let prepared = score.lock().unwrap().mei();
    start(&mut f, edit.clone());
    let [Step::Store { path: to, contents }] = &render.steps[..] else {
        panic!("a storage step")
    };
    assert_eq!(contents, prepared.as_bytes());
    std::fs::write(to, contents).unwrap();
    let landed = land(&mut f, member, render.run, Ok(()));
    assert!(matches!(landed.end, Some(Ok(_))), "{landed:?}");
    let file = score_file(&mut f, member);
    assert_eq!(file["path"], json!(path));
    assert_eq!(
        file["dirty"], true,
        "the edit is work the save does not hold"
    );
    assert_eq!(std::fs::read_to_string(&path).unwrap(), prepared);
    // another document meanwhile: the file is not taken for it
    let saving = start(&mut f, json!({"verb": "save"}));
    start(&mut f, json!({"verb": "new_file"}));
    let landed = land(&mut f, member, saving.render.unwrap().run, Ok(()));
    assert!(matches!(landed.end, Some(Err(_))), "{landed:?}");
    assert_eq!(score_file(&mut f, member)["path"], Value::Null);
}

/// **Close file unbinds**: the window stays with no document, its order
/// gone and its verbs refused, what it left handed over; New gives it another
/// with a new order, and Open a file another window holds is refused.
#[cfg(feature = "notation")]
#[test]
fn close_file_lets_the_document_go_and_the_window_stays() {
    let mut f = Fixture::new();
    let (member, _) = score_member(&mut f, json!({}));
    let start = |f: &mut Fixture, action: Value| {
        f.editing
            .start(member, &action, None, &mut f.disk, &mut f.ids)
    };
    let edit = json!({"verb": "act", "call": {"action": "page", "landscape": true}});
    start(&mut f, edit.clone());
    f.editing.select(Some(member));
    assert!(f.editing.can_undo());
    let closed = start(&mut f, json!({"verb": "close_file"}));
    assert!(matches!(closed.end, Some(Ok(_))), "{closed:?}");
    let released = closed
        .effects
        .iter()
        .find(|e| e["kind"] == "released")
        .expect("handed over");
    assert!(released["snapshot"]["mei"].is_string());
    assert!(closed.effects.iter().any(|e| e["kind"] == "publish"));
    assert_eq!(score_file(&mut f, member)["empty"], true);
    f.editing.select(Some(member));
    assert!(!f.editing.can_undo(), "the order went with it");
    assert_eq!(f.editing.query(member, "history")["canUndo"], false);
    // a verb with no document is refused, with why
    let refused = start(&mut f, edit.clone());
    let Some(Err(raised)) = refused.end else {
        panic!("{refused:?}")
    };
    assert_eq!(raised.message, "no file is open");
    // a score let go over the empty window opens, as its picture says it does
    let at = f.editing.version;
    let files = json!(["/music/a.mei"]).to_string();
    let args = json!([80, 1, at, "dropped", "files", files, "null"]);
    let dropped = start(
        &mut f,
        json!({"verb": "event", "addr": "/gui_event", "args": args}),
    );
    let opens = (dropped.effects.iter()).find(|e| e["kind"] == "open_files");
    assert_eq!(
        opens.expect("it opens")["paths"],
        json!(["/music/a.mei"]),
        "{dropped:?}"
    );
    let refused = start(&mut f, json!({"verb": "save", "path": "/tmp/nothing.mei"}));
    assert!(refused.render.is_none(), "{refused:?}");
    // closing the file again is nothing
    assert!(matches!(
        start(&mut f, json!({"verb": "close_file"})).end,
        Some(Ok(_))
    ));
    // a read that fails leaves it with none
    let missing = f.folder.join("missing.mei");
    let failed = start(&mut f, json!({"verb": "open_file", "path": missing}));
    assert!(matches!(failed.end, Some(Err(_))), "{failed:?}");
    assert_eq!(score_file(&mut f, member)["empty"], true);
    // New binds a new document, which has an order of its own
    let made = start(&mut f, json!({"verb": "new_file"}));
    assert!(
        made.effects.iter().any(|e| e["kind"] == "publish"),
        "{made:?}"
    );
    assert_eq!(score_file(&mut f, member)["empty"], false);
    f.editing.select(Some(member));
    assert!(!f.editing.can_undo(), "the first document is no entry");
    start(&mut f, edit);
    f.editing.select(Some(member));
    assert!(f.editing.can_undo());
    // a file is read back as what was saved
    let path = f.folder.join("back.mei");
    let saved = start(&mut f, json!({"verb": "save", "path": path}));
    let render = saved.render.unwrap();
    let [Step::Store { path: to, contents }] = &render.steps[..] else {
        panic!("a storage step")
    };
    std::fs::write(to, contents).unwrap();
    land(&mut f, member, render.run, Ok(()));
    let written = std::fs::read_to_string(&path).unwrap();
    start(&mut f, json!({"verb": "close_file"}));
    let opened = start(&mut f, json!({"verb": "open_file", "path": path}));
    assert!(matches!(opened.end, Some(Ok(_))), "{opened:?}");
    let file = score_file(&mut f, member);
    assert_eq!(
        (file["path"].clone(), file["dirty"].clone()),
        (json!(path), json!(false))
    );
    let mei = match f.editing.member(member) {
        Some(Member::Score(editor)) => editor.score().lock().unwrap().mei(),
        _ => panic!(),
    };
    assert_eq!(mei, written);
    // **which document the window holds is no entry**: Open and New over one
    // walk nothing back, what they replaced handed over and its order gone
    start(&mut f, turned(false));
    f.editing.select(Some(member));
    assert!(f.editing.can_undo());
    let made = start(&mut f, json!({"verb": "new_file"}));
    assert!(matches!(made.end, Some(Ok(_))), "{made:?}");
    let left = made
        .effects
        .iter()
        .find(|e| e["kind"] == "released")
        .expect("what it replaced is handed over");
    assert_eq!(left["snapshot"]["path"], json!(path));
    f.editing.select(Some(member));
    assert!(!f.editing.can_undo(), "no step back across the change");
    assert_eq!(score_file(&mut f, member)["path"], Value::Null);
    // a read that fails leaves the document and its order
    start(&mut f, turned(true));
    let held = match f.editing.member(member) {
        Some(Member::Score(editor)) => editor.score().lock().unwrap().mei(),
        _ => panic!(),
    };
    let bad = f.folder.join("missing-too.mei");
    let failed = start(&mut f, json!({"verb": "open_file", "path": bad}));
    assert!(matches!(failed.end, Some(Err(_))), "{failed:?}");
    match f.editing.member(member) {
        Some(Member::Score(editor)) => assert_eq!(editor.score().lock().unwrap().mei(), held),
        _ => panic!(),
    }
    f.editing.select(Some(member));
    assert!(f.editing.can_undo());
}

/// The page turned, an edit of the document that has a history.
#[cfg(feature = "notation")]
fn turned(landscape: bool) -> Value {
    json!({"verb": "act", "call": {"action": "page", "landscape": landscape}})
}

/// **A window opened with nothing has no document**, and is not a new score.
#[cfg(feature = "notation")]
#[test]
fn a_score_window_opened_over_nothing_has_no_document() {
    let mut f = Fixture::new();
    let (member, _) = score_member(&mut f, json!({"empty": true}));
    assert_eq!(score_file(&mut f, member)["empty"], true);
    let at = f.editing.version;
    let start = |f: &mut Fixture, action: Value| {
        f.editing
            .start(member, &action, None, &mut f.disk, &mut f.ids)
    };
    let refused = start(
        &mut f,
        json!({"verb": "event", "addr": "/gui_event", "args": [79, 1, at, "menu", "save"]}),
    );
    assert!(matches!(refused.end, Some(Err(_))), "{refused:?}");
    let made = start(
        &mut f,
        json!({"verb": "event", "addr": "/gui_event", "args": [79, 1, at, "menu", "new_file"]}),
    );
    assert!(
        made.effects.iter().any(|e| e["kind"] == "publish"),
        "{made:?}"
    );
    assert_eq!(score_file(&mut f, member)["empty"], false);
    assert_eq!(score_file(&mut f, member)["dirty"], false);
}

/// A report from a widget of a score window's dialogs, at the version it draws.
#[cfg(feature = "notation")]
fn score_said(f: &mut Fixture, member: MemberId, name: &str, seq: i64) -> Ran {
    let widget = 200
        + crate::score::dialogs::names()
            .iter()
            .position(|n| n == name)
            .unwrap() as i32;
    let at = f.editing.version;
    f.editing.start(
        member,
        &json!({"verb": "event", "addr": "/gui_event",
            "args": [widget, seq, at, "click"]}),
        None,
        &mut f.disk,
        &mut f.ids,
    )
}

/// A pick of a score window's File menu, at the version it draws.
#[cfg(feature = "notation")]
fn score_menu(f: &mut Fixture, member: MemberId, verb: &str, seq: i64) -> Ran {
    let at = f.editing.version;
    f.editing.start(
        member,
        &json!({"verb": "event", "addr": "/gui_event",
            "args": [79, seq, at, "menu", verb]}),
        None,
        &mut f.disk,
        &mut f.ids,
    )
}

#[cfg(feature = "notation")]
fn closes(ran: &Ran) -> bool {
    ran.effects
        .iter()
        .any(|effect| effect["kind"] == "closeWindow")
}

/// **The close form's Save waits for the write**, as the multitrack's does: a
/// failure keeps the window, its document and what it had to lose; an edit made
/// while it is written keeps the window too; a write with nothing moving closes.
#[cfg(feature = "notation")]
#[test]
fn a_score_s_close_form_waits_for_its_write() {
    let mut f = Fixture::new();
    let (member, _) = score_member(&mut f, json!({}));
    let path = f.folder.join("asked.mei");
    let render = f
        .editing
        .start(
            member,
            &json!({"verb": "save", "path": path}),
            None,
            &mut f.disk,
            &mut f.ids,
        )
        .render
        .unwrap();
    land(&mut f, member, render.run, Ok(()));
    let edit = turned(true);
    f.editing
        .start(member, &edit, None, &mut f.disk, &mut f.ids);
    // the form is up, and Cancel keeps everything
    let asked = score_menu(&mut f, member, "close", 1);
    assert!(!closes(&asked), "{asked:?}");
    assert!(!closes(&score_said(&mut f, member, "close:cancel", 2)));
    assert_eq!(score_file(&mut f, member)["dirty"], true);
    // Save, and the write fails
    score_menu(&mut f, member, "close", 3);
    let saving = score_said(&mut f, member, "close:ok", 4);
    assert!(!closes(&saving), "{saving:?}");
    let failed = land(
        &mut f,
        member,
        saving.render.expect("the save waits on storage").run,
        Err("the disk is full".into()),
    );
    assert!(!closes(&failed), "{failed:?}");
    assert!(matches!(failed.end, Some(Err(_))), "{failed:?}");
    assert_eq!(score_file(&mut f, member)["dirty"], true);
    assert!(f.editing.rolls.contains_key(&member));
    // again, and work the save does not hold arrives meanwhile
    score_menu(&mut f, member, "close", 5);
    let saving = score_said(&mut f, member, "close:ok", 6);
    let render = saving.render.expect("the save waits on storage");
    f.editing
        .start(member, &turned(false), None, &mut f.disk, &mut f.ids);
    let landed = land(&mut f, member, render.run, Ok(()));
    assert!(!closes(&landed), "{landed:?}");
    assert!(
        landed.effects.iter().any(|e| e["kind"] == "say"),
        "{landed:?}"
    );
    assert_eq!(score_file(&mut f, member)["dirty"], true);
    // with nothing moving, the close follows the write
    score_menu(&mut f, member, "close", 7);
    let saving = score_said(&mut f, member, "close:ok", 8);
    assert!(!closes(&saving), "not before the write");
    let render = saving.render.expect("the save waits on storage");
    let landed = land(&mut f, member, render.run, Ok(()));
    assert!(closes(&landed), "{landed:?}");
    assert!(!f.editing.rolls.contains_key(&member));
    // the landing again is nobody's
    let again = land(&mut f, member, render.run, Ok(()));
    assert!(again.effects.is_empty() && again.end.is_none(), "{again:?}");
}

/// **A store that takes its time**: a second save is refused while it is out,
/// the order can be walked meanwhile, and what is confirmed is what was written.
/// A walk back to what the file holds is nothing left to lose.
#[cfg(feature = "notation")]
#[test]
fn a_score_s_slow_store_keeps_its_revision_and_its_order() {
    let mut f = Fixture::new();
    let (member, score) = score_member(&mut f, json!({}));
    let path = f.folder.join("slow.mei");
    let start = |f: &mut Fixture, action: Value| {
        f.editing
            .start(member, &action, None, &mut f.disk, &mut f.ids)
    };
    let saving = start(&mut f, json!({"verb": "save", "path": path}));
    let run = saving.render.unwrap().run;
    let written = score.lock().unwrap().mei();
    let refused = start(&mut f, json!({"verb": "save", "path": path}));
    assert!(refused.render.is_none(), "{refused:?}");
    assert!(matches!(refused.end, Some(Err(_))), "{refused:?}");
    start(&mut f, turned(true));
    assert_ne!(score.lock().unwrap().mei(), written);
    let landed = land(&mut f, member, run, Ok(()));
    assert!(matches!(landed.end, Some(Ok(_))), "{landed:?}");
    assert_eq!(score_file(&mut f, member)["dirty"], true);
    let walked = start(&mut f, json!({"verb": "undo"}));
    assert!(matches!(walked.end, Some(Ok(_))), "{walked:?}");
    assert_eq!(score.lock().unwrap().mei(), written);
    assert_eq!(score_file(&mut f, member)["dirty"], false);
    let walked = start(&mut f, json!({"verb": "redo"}));
    assert!(matches!(walked.end, Some(Ok(_))), "{walked:?}");
    assert_eq!(score_file(&mut f, member)["dirty"], true);
    // and the file is free to be written again
    let again = start(&mut f, json!({"verb": "save"}));
    assert!(again.render.is_some(), "{again:?}");
}

/// **The window closed while a save is out**: the landing saves the file the
/// holder has and draws nothing of what closed; the operation is settled and
/// holds nothing. A server lost before the reply retires it the same way.
#[cfg(feature = "notation")]
#[test]
fn a_score_s_store_landing_after_its_window_or_its_server_went() {
    let mut f = Fixture::new();
    let (member, _) = score_member(&mut f, json!({}));
    let path = f.folder.join("late.mei");
    let saving = f.editing.start(
        member,
        &json!({"verb": "save", "path": path}),
        None,
        &mut f.disk,
        &mut f.ids,
    );
    let run = saving.render.unwrap().run;
    let target = f.editing.files.waits[&run].ticket.target;
    // the window's close, as the host's goes, over work the save does not hold
    f.editing
        .start(member, &turned(true), None, &mut f.disk, &mut f.ids);
    let mark = score_menu(&mut f, member, "close", 1);
    assert!(!closes(&mark), "work unsaved: the form asks: {mark:?}");
    assert!(closes(&score_said(&mut f, member, "close:discard", 2)));
    f.editing.window_gone(member, &mut f.ids);
    f.editing.close_order_of(member);
    let landed = land(&mut f, member, run, Ok(()));
    assert!(matches!(landed.end, Some(Ok(_))), "{landed:?}");
    assert_eq!(f.editing.window_holding_file(path.to_str().unwrap()), None);
    assert!(
        !landed
            .effects
            .iter()
            .any(|e| matches!(e["kind"].as_str(), Some("publish" | "closeWindow"))),
        "{landed:?}"
    );
    assert!(f.editing.files.waits.is_empty());
    assert!(!f.editing.files.score.operations.busy(target));

    // a server lost
    let mut f = Fixture::new();
    let (member, _) = score_member(&mut f, json!({}));
    let saving = f.editing.start(
        member,
        &json!({"verb": "save", "path": path}),
        None,
        &mut f.disk,
        &mut f.ids,
    );
    let run = saving.render.unwrap().run;
    let target = f.editing.files.waits[&run].ticket.target;
    f.editing.invalidate_server(target.server);
    let landed = land(&mut f, member, run, Ok(()));
    assert!(landed.effects.is_empty() && landed.end.is_none());
    assert_eq!(score_file(&mut f, member)["path"], Value::Null);
    assert!(!f.editing.files.score.operations.busy(target));
}

/// **A new multitrack's first Save asks where, after one saved from the close
/// form**: the multitrack before it was written and let go, by File > New or
/// by Close file and then New, and the new one, given a track by the hand,
/// is saved under no path of the one before -- its Save brings up Save as.
/// The hand's gestures carry the version the window was last told, as a
/// host's do.
#[test]
fn a_new_multitracks_first_save_after_a_close_form_save_asks_where() {
    // the version a window was last told: the highest an answer carried
    fn told(ran: &Ran, was: i64) -> i64 {
        ran.effects
            .iter()
            .filter(|e| e["kind"] == "echo")
            .filter_map(|e| e["answer"]["docVersion"].as_i64())
            .fold(was, i64::max)
    }
    for first in ["new_file", "close_file"] {
        let mut f = Fixture::new();
        let measured = f.open(first, 1);
        f.land(measured.run, Ok(()));
        f.windowed(true);
        f.marker(f.member, 7);
        let mut seen = f.editing.version;
        let hand =
            |f: &mut Fixture, seen: &mut i64, widget: i32, seq: i64, tag: &str, values: Value| {
                let mut args = vec![json!(widget), json!(seq), json!(*seen), json!(tag)];
                args.extend(values.as_array().cloned().unwrap_or_default());
                let ran = f.editing.start(
                    f.member,
                    &json!({"verb":"event", "addr":"/gui_event", "args":args}),
                    None,
                    &mut f.disk,
                    &mut f.ids,
                );
                *seen = told(&ran, *seen);
                ran
            };
        assert!(shows_close_form(&hand(
            &mut f,
            &mut seen,
            39,
            1,
            first,
            json!([])
        )));
        let render = hand(&mut f, &mut seen, 52, 2, "click", json!([]))
            .render
            .unwrap();
        let [Step::Store { path, contents }] = &render.steps[..] else {
            panic!()
        };
        std::fs::write(path, contents).unwrap();
        let landed = f.land(render.run, Ok(()));
        seen = told(&landed, seen);
        assert!(matches!(landed.end, Some(Ok(_))), "{landed:?}");
        if first == "close_file" {
            let made = hand(&mut f, &mut seen, 39, 3, "new_file", json!([]));
            assert!(!shows_close_form(&made), "{made:?}");
        }
        assert_eq!(f.path(), Value::Null, "{first}");
        let added = hand(
            &mut f,
            &mut seen,
            40,
            4,
            "tracks",
            json!(["track 1", "", 100, 0, 0, 1, 0, 0, 1]),
        );
        assert!(
            f.editing.can_undo(),
            "{first}: the track is an edit: {added:?}"
        );
        let asked = hand(&mut f, &mut seen, 39, 5, "save", json!([]));
        assert!(asked.render.is_none(), "{first}: {asked:?}");
        let answer = asked
            .effects
            .iter()
            .find(|e| e["kind"] == "echo")
            .map(|e| e["answer"].clone())
            .unwrap_or_default();
        assert!(answer["reason"].is_null(), "{first}: {answer}");
        assert!(
            answer.to_string().contains(r#""open":1"#),
            "{first}: {answer}"
        );
    }
}

impl Fixture {
    fn tracks(&self) -> Vec<(Option<String>, Vec<Option<SourceId>>)> {
        let Some(Member::Multitrack(editor)) = self.editing.member(self.member) else {
            panic!()
        };
        editor
            .multitrack()
            .tracks
            .iter()
            .map(|t| {
                let sources = t
                    .take_lanes
                    .iter()
                    .flat_map(|l| l.regions.iter().map(|r| r.content.source()))
                    .collect();
                (t.name.clone(), sources)
            })
            .collect()
    }
    fn import(&mut self, request: Value) -> Ran {
        self.editing
            .start(self.member, &request, None, &mut self.disk, &mut self.ids)
    }

    /// **A point put by a hand on the last curve of the first track**, at
    /// `value`, as the multitrack's `"points"` report (widget 40, `seq`): a
    /// curve is made with none and drives nothing until one is put on it.
    fn point_on_last_curve(&mut self, seq: i64, value: f64) -> Ran {
        let curve = self.editor().multitrack().tracks[0]
            .automation
            .last()
            .expect("a curve")
            .id;
        let linear = clausters_core::math::envshape::SHAPE_LINEAR;
        self.gesture(
            40,
            seq,
            "points",
            json!([curve.0.to_string(), 0.0, value, linear, 0.0]),
        )
    }
}

/// **A part begun from nothing**: a track of notes made by its verb records
/// notes, a box made on it over the time range is empty and as long as the
/// range, and each is an entry of the history.
#[test]
fn a_track_and_a_box_of_notes_are_made_from_nothing() {
    use clausters_document::multitrack::recording::of_notes;
    let mut f = Fixture::new();
    f.windowed(true);
    let had = f.tracks().len();
    // under the last track, from the menu there
    f.gesture(40, 1, "add_notes_track", json!(["", 1]));
    let made = f.editor().multitrack().tracks.last().unwrap().clone();
    assert_eq!(f.tracks().len(), had + 1);
    assert!(of_notes(&made, |_| false), "it takes notes, empty");
    let ran = f.import(json!({"verb": "import", "kind": "notes",
        "track": made.id.0, "at": 1.0, "end": 3.0}));
    let source = ran.end.expect("at once").expect("made")["sources"][0]
        .as_u64()
        .unwrap();
    let track = f.editor().multitrack().tracks.last().unwrap().clone();
    let [region] = &track.take_lanes[0].regions[..] else {
        panic!("one box")
    };
    assert_eq!((region.position.0, region.length.0), (1.0, 2.0));
    assert_eq!(region.name, track.name);
    let held = f.editor().sequence(SourceId(source)).expect("a sequence");
    assert!(held.lock().unwrap().events.is_empty());
    // the hand's: on the track it holds, the one just made, a bar from the
    // cursor on
    assert_eq!(f.editor().held_tracks(), [track.id]);
    f.gesture(39, 2, "add_notes", json!([]));
    let regions = |f: &Fixture| {
        let multitrack = f.editor().multitrack();
        let track = multitrack.tracks.last().unwrap();
        track.take_lanes[0].regions.len()
    };
    assert_eq!(regions(&f), 2);
    f.gesture(39, 3, "undo", json!([]));
    assert_eq!(regions(&f), 1);
}

/// **A Broadcast Wave keeps its time stamp** *(2026-12-11)*: its time
/// reference, read at the import, is where a spot to the original time puts
/// a region over it, counted from a zero at midnight, and the source table
/// a save writes says it.
#[test]
fn an_imported_broadcast_wave_is_spotted_to_its_time_reference() {
    let mut f = Fixture::new();
    let measured = f.open("stamped", 1);
    f.land(measured.run, Ok(()));
    // recorded three seconds and a half past midnight
    f.disk.time_reference = Some(168_000);
    let ran = f.import(json!({"verb":"import", "kind":"audio",
        "paths":["/music/take.wav"], "at": 0.0}));
    let mut measure = ran.render;
    while let Some(next) = measure {
        measure = f.land(next.run, Ok(())).render;
    }
    let region = f.editor().multitrack().regions().next().unwrap().id.0;
    let source = f
        .editor()
        .multitrack()
        .regions()
        .next()
        .unwrap()
        .content
        .source();
    f.windowed(true);
    f.gesture(40, 1, "marked", json!([region.to_string()]));
    f.gesture(39, 2, "spot_stamp", json!([]));
    let at = f.editor().multitrack().regions().next().unwrap().position;
    assert_eq!(at.get(), 3.5, "at its time reference");

    let save = f.import(json!({"verb":"save", "path": f.folder.join("stamped.json")}));
    let storage = save.render.expect("written");
    let [Step::Store { contents, .. }] = &storage.steps[..] else {
        panic!("a storage step")
    };
    let captured: MultitrackFile = serde_json::from_slice(contents).unwrap();
    assert_eq!(captured.sources[&source.unwrap()].stamp, Some(3.5));
}

/// Files read where they are are placed at once: a track each, one entry
/// of the history that one undo takes back whole, and their peaks measured
/// after, the boxes already there. The import ends with the measurement,
/// so a save asked next finds nothing pending.
#[test]
fn an_import_of_referenced_files_is_one_entry_of_the_history() {
    let mut f = Fixture::new();
    let measured = f.open("import", 1);
    f.land(measured.run, Ok(()));
    f.windowed(true);
    let ran = f.import(json!({"verb":"import", "kind":"audio",
        "paths":["/music/kick.wav", "/music/snare.wav"], "at": 2.0}));
    assert!(
        ran.end.is_none(),
        "the import ends when its peaks are measured"
    );
    let mut measure = ran.render;
    assert!(measure.is_some(), "the peaks are measured after");
    let mut end = None;
    while let Some(next) = measure {
        let landed = f.land(next.run, Ok(()));
        end = landed.end;
        measure = landed.render;
    }
    let Some(Ok(answer)) = &end else {
        panic!("{end:?}")
    };
    let sources: Vec<SourceId> = serde_json::from_value(answer["sources"].clone()).unwrap();
    assert_eq!(sources.len(), 2);
    assert!(!sources.contains(&SourceId(1)), "minted past the table");
    assert_eq!(
        f.tracks(),
        [
            (Some("kick".into()), vec![Some(sources[0])]),
            (Some("snare".into()), vec![Some(sources[1])]),
        ]
    );
    let Some(Member::Multitrack(editor)) = f.editing.member(f.member) else {
        panic!()
    };
    // the tracks it landed on are brought into view, once the window has them
    let made: Vec<String> = editor
        .multitrack()
        .tracks
        .iter()
        .map(|t| t.id.0.to_string())
        .collect();
    let at = |name: &str| ran.effects.iter().rposition(|e| e["kind"] == name);
    let echo = &ran.effects[at("echo").expect("the window told")];
    assert!(
        echo.to_string()
            .contains(&json!({"reveal": made}).to_string()),
        "{echo}"
    );
    assert!(at("echo") > at("resync"));
    assert_eq!(&*editor.take(sources[0]).unwrap().path, "/music/kick.wav");
    assert!(f.peaks(sources[0].0).is_some());
    let saved = f.import(json!({"verb":"save"}));
    assert!(saved.render.is_some(), "nothing pending refuses the save");
    f.import(json!({"verb":"undo"}));
    assert!(f.tracks().is_empty(), "one undo takes the import back");
    f.import(json!({"verb":"redo"}));
    assert_eq!(f.tracks().len(), 2);
}

/// **A file imported twice is one source**, in one import or in two, and a
/// box over it each time.
#[test]
fn a_file_imported_again_is_the_source_it_was() {
    let mut f = Fixture::new();
    let measured = f.open("import-twice", 1);
    f.land(measured.run, Ok(()));
    f.windowed(true);
    let import = |f: &mut Fixture, paths: Value| {
        let mut ran = f.import(json!({"verb":"import", "kind":"audio", "paths": paths}));
        while let Some(next) = ran.render.take() {
            ran = f.land(next.run, Ok(()));
        }
        let answer = ran.end.expect("over").expect("imported");
        serde_json::from_value::<Vec<SourceId>>(answer["sources"].clone()).unwrap()
    };
    let twice = import(&mut f, json!(["/music/kick.wav", "/music/kick.wav"]));
    assert_eq!(twice[0], twice[1]);
    let again = import(&mut f, json!(["/music/snare.wav", "/music/kick.wav"]));
    assert_ne!(again[0], again[1]);
    assert_eq!(again[1], twice[0]);
    let kicks = (f.tracks().iter().flat_map(|(_, sources)| sources.clone()))
        .filter(|source| *source == Some(twice[0]))
        .count();
    assert_eq!(kicks, 3);
}

/// A copy is made before anything is placed: the run waits on the copy,
/// and only once it lands is the box there, reading the copy.
#[test]
fn an_import_that_copies_is_placed_once_the_copy_lands() {
    let mut f = Fixture::new();
    let measured = f.open("copy", 1);
    f.land(measured.run, Ok(()));
    let ran = f.import(json!({"verb":"import", "kind":"audio",
        "paths":["/music/kick.wav"], "copy": true}));
    assert!(ran.end.is_none(), "the run ends when the copy lands");
    let copy = ran.render.expect("the copy is carried out");
    let [Step::Copy { from, to }] = &copy.steps[..] else {
        panic!("{:?}", copy.steps)
    };
    assert_eq!(from, "/music/kick.wav");
    let expected = f.folder.join("audio").join("kick.wav");
    assert_eq!(to, &expected.to_string_lossy());
    assert!(
        f.tracks().is_empty(),
        "nothing placed before the file is there"
    );
    let mut landed = f.land(copy.run, Ok(()));
    while let Some(measure) = landed.render {
        assert!(
            landed.end.is_none(),
            "the import ends after its measurement"
        );
        landed = f.land(measure.run, Ok(()));
    }
    assert!(matches!(landed.end, Some(Ok(_))), "{:?}", landed.end);
    let placed = f.tracks();
    assert_eq!(placed.len(), 1);
    let source = placed[0].1[0].unwrap();
    let Some(Member::Multitrack(editor)) = f.editing.member(f.member) else {
        panic!()
    };
    assert_eq!(&*editor.take(source).unwrap().path, to.as_str());
}

/// **A decode finds the folders it writes into**: in a multitrack whose
/// folder has neither `audio/` nor `peaks/` yet, a compressed file is
/// decoded into the one with its peaks in the other, so both are there
/// before the decode runs.
#[test]
fn a_decode_writes_into_folders_that_are_there() {
    let mut f = Fixture::new();
    let path = f.folder.join("decode.json");
    let doc = MultitrackFile::new(Document::empty());
    std::fs::write(&path, serde_json::to_vec(&doc).unwrap()).unwrap();
    let opened = f.import(json!({"verb":"open", "path":path}));
    assert!(matches!(opened.end, Some(Ok(_))), "{:?}", opened.end);
    assert!(!f.folder.join("peaks").exists(), "nothing was measured");
    let ran = f.import(json!({"verb":"import", "kind":"audio",
        "paths":["/music/song.mp3"]}));
    let decode = ran.render.expect("the decode is carried out");
    let [Step::Render(render)] = &decode.steps[..] else {
        panic!("{:?}", decode.steps)
    };
    assert!(render.path.ends_with(".w64"), "{}", render.path);
    assert!(!render.peaks.is_empty(), "a decode writes its peaks too");
    for written in decode.steps.iter().flat_map(Step::writes) {
        let folder = std::path::Path::new(written).parent().unwrap();
        assert!(folder.is_dir(), "{} is not there", folder.display());
    }
    let landed = f.land(decode.run, Ok(()));
    assert!(matches!(landed.end, Some(Ok(_))), "{:?}", landed.end);
    assert_eq!(f.tracks().len(), 1);
}

/// A failed copy places nothing and says why.
#[test]
fn a_failed_copy_places_nothing() {
    let mut f = Fixture::new();
    let measured = f.open("failed", 1);
    f.land(measured.run, Ok(()));
    let copy = f
        .import(json!({"verb":"import", "kind":"audio",
            "paths":["/music/kick.wav"], "copy": true}))
        .render
        .unwrap();
    let landed = f.land(copy.run, Err("no room".into()));
    assert!(matches!(landed.end, Some(Err(_))), "{:?}", landed.end);
    assert!(f.tracks().is_empty());
}

/// File > Import > Audio file...: the files chosen in the host's dialog,
/// then whether they are copied asked, and the import carried out as a
/// script's is.
#[test]
fn file_import_chooses_the_files_then_asks_whether_to_copy_them() {
    let mut f = Fixture::new();
    let measured = f.open("menu", 1);
    f.land(measured.run, Ok(()));
    let ids = f.windowed(true);
    let shown = f.gesture(39, 1, "import_audio", json!([]));
    let opened = |ran: &Ran, id: i32| {
        ran.effects.iter().any(|effect| {
            effect["kind"] == "echo"
                && effect["answer"]
                    .to_string()
                    .contains(&format!(r#""widget":{id}"#))
        })
    };
    assert!(opened(&shown, ids["import"]), "{shown:?}");
    let picked = f.gesture(
        ids["import"],
        2,
        "chosen",
        json!(["Audio", "/music/kick.wav", "/music/snare.wav"]),
    );
    assert!(opened(&picked, ids["import_audio:files"]), "{picked:?}");
    assert!(f.tracks().is_empty(), "nothing placed while it asks");
    f.gesture(ids["import_audio:files"], 3, "1", json!([]));
    let accepted = f.gesture(ids["import_audio:ok"], 4, "click", json!([]));
    let copies = accepted.render.expect("the copies are carried out");
    assert_eq!(copies.steps.len(), 2);
    assert!(
        copies
            .steps
            .iter()
            .all(|step| matches!(step, Step::Copy { .. }))
    );
    f.land(copies.run, Ok(()));
    let names: Vec<_> = f.tracks().into_iter().map(|(name, _)| name).collect();
    assert_eq!(names, [Some("kick".into()), Some("snare".into())]);
}

/// **What follows from an act is not refused for what the act did**: the
/// button that accepted an import goes up, and the tracks held are told after
/// a step of the history, both naming the version there was before. An edit
/// made against that version still is.
#[test]
fn what_only_says_what_the_hand_does_is_never_stale() {
    let mut f = Fixture::new();
    let measured = f.open("menu", 1);
    f.land(measured.run, Ok(()));
    let ids = f.windowed(true);
    f.gesture(39, 1, "import_audio", json!([]));
    f.gesture(
        ids["import"],
        2,
        "chosen",
        json!(["Audio", "/music/kick.wav"]),
    );
    let before = f.editing.version;
    let accepted = f.gesture(ids["import_audio:ok"], 3, "click", json!([]));
    if let Some(copies) = accepted.render {
        f.land(copies.run, Ok(()));
    }
    assert_eq!(f.tracks().len(), 1);
    assert!(f.editing.version > before);
    let mut late = |widget: i32, tag: &str, values: Value| {
        let mut args = vec![json!(widget), json!(9), json!(before), json!(tag)];
        args.extend(values.as_array().cloned().unwrap_or_default());
        let ran = f.editing.start(
            f.member,
            &json!({"verb":"event", "addr":"/gui_event", "args":args}),
            None,
            &mut f.disk,
            &mut f.ids,
        );
        let said = Value::from(ran.effects).to_string();
        said.contains("the data changed since this edit")
    };
    assert!(!late(ids["import_audio:ok"], "0", json!([0])), "the button");
    assert!(!late(40, "tracks_marked", json!([])), "the tracks held");
    assert!(!late(40, "marked", json!([])), "the boxes held");
    for verb in ["play", "stop", "to_start", "record"] {
        assert!(!late(40, verb, json!([])), "{verb} names no data");
    }
    assert!(late(40, "cut", json!([])), "an edit is judged");
}

/// **An import no track takes leaves nothing**: onto a folder it is refused,
/// and the files are not in the sources either.
#[test]
fn an_import_refused_leaves_its_files_out_of_the_sources() {
    let mut f = Fixture::new();
    let measured = f.open("refused", 1);
    f.land(measured.run, Ok(()));
    f.windowed(true);
    f.gesture(39, 1, "make_folder", json!([]));
    let folder = f.editor().multitrack().tracks[0].id.0;
    let before = f.editor().known_sources();
    let ran = f.import(json!({"verb":"import", "kind":"audio",
        "paths":["/music/kick.wav"], "at": 0.0, "track": folder}));
    let said = format!("{:?}{:?}", ran.end, ran.effects);
    assert!(ran.render.is_none(), "nothing is made: {said}");
    assert!(matches!(ran.end, Some(Err(_))), "{said}");
    assert_eq!(f.editor().known_sources(), before);
    assert_eq!(f.editor().source_rows().len(), 1);
}

/// **What the tracks held share is checked in their menu**, and nothing is
/// where they differ.
#[test]
fn a_menu_checks_what_the_tracks_held_share() {
    let mut f = Fixture::new();
    let measured = f.open("checks", 2);
    f.land(measured.run, Ok(()));
    f.windowed(true);
    let items = json!([{"source": 1, "seconds": 0.1}, {"source": 2, "seconds": 0.1}]);
    f.drop(1, "sources", items, json!({"at": 0.0, "track": null}));
    let ids: Vec<String> = (f.editor().multitrack().tracks.iter())
        .map(|t| t.id.0.to_string())
        .collect();
    let checked = |f: &Fixture, verb: &str| {
        serde_json::to_value(f.editor().actions(false, false, None)).unwrap()[verb]["checked"]
            .clone()
    };
    f.gesture(40, 3, "tracks_marked", json!([ids[0]]));
    assert_eq!(checked(&f, "track_timebase_time"), json!(true));
    f.gesture(39, 4, "track_timebase_beats", json!([]));
    f.gesture(39, 5, "record_safe", json!([]));
    f.gesture(39, 6, "automation_latch", json!([]));
    for (verb, on) in [
        ("track_timebase_beats", true),
        ("track_timebase_time", false),
        ("record_safe", true),
        ("arm", false),
        ("automation_latch", true),
        ("automation_read", false),
    ] {
        assert_eq!(checked(&f, verb), json!(on), "{verb}");
    }
    f.gesture(40, 7, "tracks_marked", json!([ids[0], ids[1]]));
    for verb in ["track_timebase_beats", "track_timebase_time", "record_safe"] {
        assert_eq!(checked(&f, verb), json!(false), "{verb}: they differ");
    }
}

/// A cancelled chooser imports nothing and leaves no import waiting.
#[test]
fn a_cancelled_import_leaves_nothing() {
    let mut f = Fixture::new();
    let measured = f.open("cancel", 1);
    f.land(measured.run, Ok(()));
    let ids = f.windowed(true);
    f.gesture(39, 1, "import_audio", json!([]));
    f.gesture(ids["import"], 2, "cancel", json!([]));
    let Some(Member::Multitrack(editor)) = f.editing.member(f.member) else {
        panic!()
    };
    assert!(!editor.importing());
    assert!(f.tracks().is_empty());
}

/// A Standard MIDI File of one note, as a user's file is.
fn midi_file(pitch: u8) -> Vec<u8> {
    let sequence = clausters_document::EventSequence::from_midi(
        480,
        &[(0, vec![0x90, pitch, 100]), (480, vec![0x80, pitch, 0])],
        &[],
    )
    .unwrap();
    crate::notes::file::midi_file(&sequence, false)
}

impl Fixture {
    /// A multitrack in the fixture's folder whose sources are `sources`,
    /// opened; its measurements landed.
    fn open_with(&mut self, name: &str, sources: Vec<(u64, Source)>) -> std::path::PathBuf {
        let mut doc = MultitrackFile::new(Document::empty());
        for (id, source) in sources {
            doc.sources.insert(SourceId(id), source);
        }
        let path = self.folder.join(format!("{name}.json"));
        std::fs::write(&path, serde_json::to_vec(&doc).unwrap()).unwrap();
        let ran = self.editing.start(
            self.member,
            &json!({"verb":"open", "path":path}),
            None,
            &mut self.disk,
            &mut self.ids,
        );
        assert!(matches!(ran.end, Some(Ok(_))), "{:?}", ran.end);
        let mut pending = ran.render;
        while let Some(next) = pending {
            pending = self.land(next.run, Ok(())).render;
        }
        path
    }
    /// The multitrack at `path` opened again in the window.
    fn open_with_path(&mut self, path: &std::path::Path) {
        let ran = self.editing.start(
            self.member,
            &json!({"verb":"open", "path":path}),
            None,
            &mut self.disk,
            &mut self.ids,
        );
        assert!(matches!(ran.end, Some(Ok(_))), "{:?}", ran.end);
        let mut pending = ran.render;
        while let Some(next) = pending {
            pending = self.land(next.run, Ok(())).render;
        }
    }
    /// The multitrack saved where it was opened, its storage carried out as
    /// the application carries it out: every file it writes, written.
    fn save_here(&mut self) -> Vec<String> {
        let save = self.editing.start(
            self.member,
            &json!({"verb":"save"}),
            None,
            &mut self.disk,
            &mut self.ids,
        );
        let storage = save.render.expect("a save stores");
        let mut paths = Vec::new();
        for step in &storage.steps {
            let Step::Store { path, contents } = step else {
                panic!("{step:?}")
            };
            std::fs::write(path, contents).unwrap();
            paths.push(path.clone());
        }
        let saved = self.land(storage.run, Ok(()));
        assert!(matches!(saved.end, Some(Ok(_))), "{:?}", saved.end);
        paths
    }
    fn first_pitch(&self, source: u64) -> f64 {
        let Some(Member::Multitrack(editor)) = self.editing.member(self.member) else {
            panic!()
        };
        let sequence = editor.sequence(SourceId(source)).expect("a sequence");
        let sequence = sequence.lock().unwrap();
        sequence.events[0].data.0["midinote"].as_f64().unwrap()
    }
}

/// **A sequence's file is a source**: the user's `.mid` opens as the
/// sequence its box reads; a save with nothing edited writes no sequence;
/// an edit is written into the multitrack's `sequences/`, the user's file left
/// byte for byte, and the multitrack opened again reads the edit.
#[test]
fn a_midi_file_is_a_source_and_an_edit_never_rewrites_it() {
    let mut f = Fixture::new();
    // the user's own folder, beside the multitrack's and not in it
    let outside = f.folder.with_extension("user");
    let user = outside.join("song.mid");
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(&user, midi_file(60)).unwrap();
    let original = std::fs::read(&user).unwrap();
    let doc = f.open_with(
        "seq",
        vec![(
            1,
            Source::file(user.to_string_lossy().to_string(), Lifetime::External),
        )],
    );
    assert_eq!(f.first_pitch(1), 60.0);
    // a file of notes is among the sources
    let rows = f.editor().source_rows();
    assert_eq!((rows.len(), rows[0].name.as_str()), (1, "song"));
    assert_eq!(rows[0].mark, "*", "outside the multitrack's folder");
    assert!(f.editor().placed(&[SourceId(1)]).unwrap()[0].duration > 0.0);
    // nothing edited: the multitrack alone
    assert_eq!(f.save_here(), [doc.to_string_lossy().to_string()]);
    // an edit of the sequence
    {
        let Some(Member::Multitrack(editor)) = f.editing.member(f.member) else {
            panic!()
        };
        let shared = editor.sequence(SourceId(1)).unwrap().clone();
        shared.lock().unwrap().events[0].data.0["midinote"] = json!(62.0);
    }
    f.editing.moved();
    let written = f.save_here();
    let copy = f.folder.join("sequences").join("song.mid");
    assert_eq!(
        written,
        [
            copy.to_string_lossy().to_string(),
            doc.to_string_lossy().to_string()
        ]
    );
    assert_eq!(std::fs::read(&user).unwrap(), original, "the user's file");
    let saved: MultitrackFile = serde_json::from_slice(&std::fs::read(&doc).unwrap()).unwrap();
    assert_eq!(
        saved.sources[&SourceId(1)].location,
        clausters_document::file::Location::File {
            path: "sequences/song.mid".into()
        }
    );
    // opened again, it reads the edit, and a save writes it no more
    f.open_with_path(&doc);
    assert_eq!(f.first_pitch(1), 62.0);
    assert_eq!(f.save_here().len(), 1);
    std::fs::remove_dir_all(&outside).unwrap();
}

/// **In a project a multitrack keeps its files in the project's folders**, by
/// names that move with it: two multitracks share a take's peaks, an edit in a
/// box never writes over a file of the user's that is in the project, and the
/// project opens whole from another folder, measuring nothing.
#[test]
fn a_multitrack_in_a_project_keeps_its_files_there() {
    let mut f = Fixture::new();
    clausters_core::formats::project::Project::create(&f.folder).unwrap();
    for folder in ["multitrack", "audio", "roll"] {
        std::fs::create_dir_all(f.folder.join(folder)).unwrap();
    }
    let lead = f.folder.join("roll/lead.mid");
    std::fs::write(&lead, midi_file(60)).unwrap();
    let original = std::fs::read(&lead).unwrap();
    let at = |f: &Fixture, path: &str| f.folder.join(path).to_string_lossy().into_owned();
    let sources = |f: &Fixture| {
        vec![
            (1, Source::file(at(f, "audio/take.wav"), Lifetime::External)),
            (2, Source::file("../roll/lead.mid", Lifetime::External)),
        ]
    };
    std::fs::write(f.folder.join("audio/take.wav"), b"a take").unwrap();
    let table = sources(&f);
    let a = f.open_with("multitrack/a", table);
    let peaks = |f: &Fixture| {
        let Some(Member::Multitrack(editor)) = f.editing.member(f.member) else {
            panic!()
        };
        editor.take(SourceId(1)).unwrap().peaks.clone().unwrap()
    };
    let measured = peaks(&f);
    assert!(measured.starts_with(&at(&f, "peaks/take-")), "{measured}");
    assert!(!f.folder.join("multitrack/peaks").exists());
    measure(&measured);
    // another multitrack of the project finds them
    let table = sources(&f);
    f.open_with("multitrack/b", table);
    assert_eq!(peaks(&f), measured);
    // an edit of the user's roll is written beside the other sequences
    f.open_with_path(&a);
    {
        let Some(Member::Multitrack(editor)) = f.editing.member(f.member) else {
            panic!()
        };
        let shared = editor.sequence(SourceId(2)).unwrap().clone();
        shared.lock().unwrap().events[0].data.0["midinote"] = json!(62.0);
    }
    f.editing.moved();
    assert_eq!(
        f.save_here(),
        [at(&f, "sequences/lead.mid"), at(&f, "multitrack/a.json")]
    );
    assert_eq!(std::fs::read(&lead).unwrap(), original);
    let saved: Value = serde_json::from_slice(&std::fs::read(&a).unwrap()).unwrap();
    assert_eq!(
        saved["sources"]["1"]["location"]["path"],
        "../audio/take.wav"
    );
    assert_eq!(
        saved["sources"]["2"]["location"]["path"],
        "../sequences/lead.mid"
    );
    // moved whole, it opens and measures nothing
    let moved = f.folder.with_extension("moved");
    std::fs::rename(&f.folder, &moved).unwrap();
    f.folder = moved;
    let ran = f.editing.start(
        f.member,
        &json!({"verb":"open", "path": f.folder.join("multitrack/a.json")}),
        None,
        &mut f.disk,
        &mut f.ids,
    );
    assert!(ran.render.is_none(), "nothing is measured");
    assert_eq!(f.first_pitch(2), 62.0);
    assert!(peaks(&f).starts_with(&at(&f, "peaks/take-")));
}

/// **A multitrack saved into another folder goes on reading its files**: a
/// name read from the folder it was in is written from the one it is in now.
#[test]
fn a_save_into_another_folder_still_names_the_files() {
    let mut f = Fixture::new();
    let there = f.folder.join("there");
    std::fs::create_dir_all(&there).unwrap();
    f.open_with(
        "here",
        vec![(1, Source::file("take.wav", Lifetime::External))],
    );
    let path = there.join("copy.json");
    let save = f.editing.start(
        f.member,
        &json!({"verb":"save", "path": path}),
        None,
        &mut f.disk,
        &mut f.ids,
    );
    let storage = save.render.expect("a save stores");
    let [Step::Store { contents, .. }] = &storage.steps[..] else {
        panic!("{:?}", storage.steps)
    };
    let saved: Value = serde_json::from_slice(contents).unwrap();
    assert_eq!(
        saved["sources"]["1"]["location"]["path"],
        json!(f.folder.join("take.wav"))
    );
}

/// A multitrack with no file yet, in a project, has a place from the start: a
/// copy goes into the project, where its save will name it from.
#[test]
fn an_untitled_multitrack_in_a_project_copies_into_it() {
    let mut f = Fixture::new();
    clausters_core::formats::project::Project::create(&f.folder).unwrap();
    let opened: Value = serde_json::from_str(&call_json(
        &mut f.editing,
        &json!({"verb": "openMultitrack", "key": "untitled", "multitrack": {},
                "project": f.folder})
        .to_string(),
    ))
    .unwrap();
    f.member = opened["member"].as_u64().unwrap() as u32;
    let ran = f.import(json!({"verb":"import", "kind":"audio",
        "paths":["/music/kick.wav"], "copy": true}));
    let copy = ran.render.expect("the copy is carried out");
    let [Step::Copy { to, .. }] = &copy.steps[..] else {
        panic!("{:?}", copy.steps)
    };
    assert_eq!(to, &f.folder.join("audio/kick.wav").to_string_lossy());
}

/// A multitrack written with its sequences inside writes a MIDI one out at
/// its next save, and keeps one of the `events` format inside.
#[test]
fn a_sequence_held_inside_is_written_out_at_the_next_save() {
    let mut f = Fixture::new();
    let midi = clausters_document::EventSequence::from_midi(
        480,
        &[(0, vec![0x90, 64, 100]), (480, vec![0x80, 64, 0])],
        &[],
    )
    .unwrap();
    let mut events = midi.clone();
    events.midi = None;
    let inside = |sequence: clausters_document::EventSequence| {
        let mut source = Source::file("", Lifetime::Session);
        source.location = clausters_document::file::Location::Events {
            sequence: Box::new(sequence),
        };
        source
    };
    let doc = f.open_with("inside", vec![(1, inside(midi)), (2, inside(events))]);
    f.editing.moved();
    let written = f.save_here();
    assert_eq!(written.len(), 2, "{written:?}");
    let saved: MultitrackFile = serde_json::from_slice(&std::fs::read(&doc).unwrap()).unwrap();
    assert_eq!(
        saved.sources[&SourceId(1)].location,
        clausters_document::file::Location::File {
            path: "sequences/sequence-1.mid".into()
        }
    );
    assert!(matches!(
        saved.sources[&SourceId(2)].location,
        clausters_document::file::Location::Events { .. }
    ));
}

/// **MIDI files imported**: a track for each MIDI track, the boxes reading
/// their sequences, the file's tempo taken by an empty multitrack, all one
/// entry that one undo takes back, their sources staying; and the file whole, a source the save
/// names where it is.
#[test]
fn an_import_of_a_midi_file_places_its_tracks_and_takes_its_tempo_in_one_entry() {
    let mut f = Fixture::new();
    let outside = f.folder.with_extension("midi");
    std::fs::create_dir_all(&outside).unwrap();
    let song = outside.join("song.mid");
    std::fs::write(
        &song,
        crate::multitrack::import::tests::smf(&[("Lead", 72), ("Bass", 40)]),
    )
    .unwrap();
    let doc = f.open_with("midi", Vec::new());
    let tempo = |f: &Fixture| {
        let Some(Member::Multitrack(editor)) = f.editing.member(f.member) else {
            panic!()
        };
        editor.multitrack().tempo.clone()
    };
    let ran = f.import(json!({"verb":"import", "kind":"midi", "paths":[song]}));
    assert!(matches!(ran.end, Some(Ok(_))), "{:?}", ran.end);
    let names: Vec<_> = f.tracks().into_iter().map(|(name, _)| name).collect();
    assert_eq!(names, [Some("Lead".into()), Some("Bass".into())]);
    let lead = f.tracks()[0].1[0].unwrap();
    assert_eq!(f.first_pitch(lead.0), 72.0);
    assert!((tempo(&f)[0].tempo - 2.0).abs() < 1e-9, "the file's tempo");
    f.import(json!({"verb":"undo"}));
    assert!(f.tracks().is_empty());
    assert!(tempo(&f).is_empty(), "the tempo taken back with the tracks");
    // the file whole: the multitrack names it where it is
    f.import(json!({"verb":"import", "kind":"midi", "paths":[song], "split": false}));
    f.editing.moved();
    let written = f.save_here();
    // and the sequences of the import undone, which are the multitrack's
    let sequence = |n: u32| f.folder.join(format!("sequences/sequence-{n}.mid"));
    let files = [sequence(1), sequence(2), doc.clone()];
    assert_eq!(written, files.map(|p| p.to_string_lossy().to_string()));
    let saved: MultitrackFile = serde_json::from_slice(&std::fs::read(&doc).unwrap()).unwrap();
    let source = f.tracks()[0].1[0].unwrap();
    assert_eq!(
        saved.sources[&source].location,
        clausters_document::file::Location::File {
            path: song.to_string_lossy().to_string()
        }
    );
    std::fs::remove_dir_all(&outside).unwrap();
}

/// **A lookup asked whole is answered whole through the window**, as the
/// handle answers it in a client's own process: a track's `active` lane,
/// whose default is left out of what is written, is there to read.
#[test]
fn a_held_lookup_asked_whole_writes_every_default() {
    let mut f = Fixture::new();
    let measured = f.open("whole", 1);
    f.land(measured.run, Ok(()));
    let added = f.import(json!({"verb":"handle", "call":{"verb":"apply",
        "intent":{"intent":"settracks", "tracks":[
            {"id": 1, "take_lanes": [{"id": 2, "regions": []}]}]}}}));
    assert!(matches!(added.end, Some(Ok(_))), "{:?}", added.end);
    let asked = |f: &mut Fixture, whole: bool| {
        let ran = f.import(json!({"verb":"handle",
            "call":{"verb":"track", "id": 1, "whole": whole}}));
        let Some(Ok(answer)) = ran.end else {
            panic!("{:?}", ran.end)
        };
        answer
    };
    assert_eq!(asked(&mut f, true)["active"], json!(0));
    assert!(asked(&mut f, false).get("active").is_none());
}

/// **A save over a multitrack another program changed asks first**: the
/// window's Save puts the question up, and a script's save that names no
/// path is refused; Save as asks for another name, and Overwrite writes.
#[test]
fn a_save_over_a_multitrack_another_program_changed_asks_first() {
    let mut f = Fixture::new();
    let measured = f.open("changed", 1);
    f.land(measured.run, Ok(()));
    let ids = f.windowed(true);
    f.marker(f.member, 7);
    let path = f.folder.join("changed.json");
    let theirs = serde_json::to_vec(&MultitrackFile::new(Document::empty())).unwrap();
    std::fs::write(&path, &theirs).unwrap();
    let shows = |ran: &Ran, name: &str| {
        (ran.effects.iter())
            .filter(|effect| effect["kind"] == "echo")
            .filter_map(|effect| effect["answer"]["corrections"].as_array())
            .flatten()
            .any(|c| c["widget"] == ids[name] && c["props"]["open"] == 1)
    };
    let asked = f.gesture(39, 1, "save", json!([]));
    assert!(asked.render.is_none(), "nothing written yet");
    assert!(shows(&asked, "over"), "{asked:?}");
    // Cancel writes nothing
    let cancelled = f.gesture(ids["over:cancel"], 2, "click", json!([]));
    assert!(cancelled.render.is_none());
    // a script names the path, or is refused
    let refused = f.editing.start(
        f.member,
        &json!({"verb":"save"}),
        None,
        &mut f.disk,
        &mut f.ids,
    );
    let Some(Err(why)) = &refused.end else {
        panic!("{refused:?}")
    };
    assert!(why.message.contains("another program"), "{why:?}");
    // Save as asks where
    f.gesture(39, 3, "save", json!([]));
    let apart = f.gesture(ids["over:discard"], 4, "click", json!([]));
    assert!(shows(&apart, "file"), "{apart:?}");
    f.gesture(ids["file"], 5, "cancelled", json!([]));
    assert_eq!(std::fs::read(&path).unwrap(), theirs);
    // over it all the same
    f.gesture(39, 6, "save", json!([]));
    let over = f.gesture(ids["over:ok"], 7, "click", json!([]));
    let render = over.render.expect("the save is written");
    let [Step::Store { path: to, contents }] = &render.steps[..] else {
        panic!()
    };
    assert_eq!(std::path::Path::new(to), path);
    std::fs::write(to, contents).unwrap();
    f.land(render.run, Ok(()));
    // what it wrote asks nothing
    let again = f.gesture(39, 8, "save", json!([]));
    let render = again.render.expect("written at once");
    f.land(render.run, Ok(()));
    // the close form's Save asks the same, and the close waits for its answer
    f.marker(f.member, 8);
    std::fs::write(&path, &theirs).unwrap();
    assert!(shows_close_form(&f.gesture(39, 9, "close_file", json!([]))));
    let asked = f.gesture(52, 10, "click", json!([]));
    assert!(shows(&asked, "over") && asked.render.is_none(), "{asked:?}");
    let render = f
        .gesture(ids["over:ok"], 11, "click", json!([]))
        .render
        .unwrap();
    let [Step::Store { path: to, contents }] = &render.steps[..] else {
        panic!()
    };
    std::fs::write(to, contents).unwrap();
    f.land(render.run, Ok(()));
    assert_eq!(
        f.editing.multitrack_query(f.member, "file"),
        json!({"empty": true})
    );
}

impl Fixture {
    /// The editor of member `self.member`.
    fn editor(&self) -> &crate::multitrack::editor::MultitrackEditor {
        let Some(Member::Multitrack(editor)) = self.editing.member(self.member) else {
            panic!()
        };
        editor
    }
    /// A carry let go over the tracks, as the multitrack element reports it.
    fn drop(&mut self, seq: i64, kind: &str, items: Value, place: Value) -> Ran {
        self.gesture(
            40,
            seq,
            "dropped",
            json!([kind, items.to_string(), place.to_string()]),
        )
    }
}

/// **The sources dragged onto the tracks are placed where they were let
/// go**: two rows of the list, a region each at the second of the drop on
/// a track of its own, the list's *Used* counting them, and one undo
/// taking both back.
#[test]
fn sources_dropped_on_the_tracks_are_placed_and_one_undo_takes_them() {
    let mut f = Fixture::new();
    let measured = f.open("drop", 2);
    f.land(measured.run, Ok(()));
    let ids = f.windowed(true);
    let shown = f.gesture(39, 1, "toggle_panel:sources", json!([]));
    assert!(
        shown.effects.iter().any(|e| e["kind"] == "publish"),
        "the window is drawn again with the list: {shown:?}"
    );
    let window = f.editor().clone().window(40, 41).to_string();
    assert!(
        window.contains(&format!(r#""id":{}"#, ids["sources"])),
        "the list is composed"
    );
    let used: Vec<_> = f.editor().source_rows().iter().map(|r| r.used).collect();
    assert_eq!(used, [Some(0), Some(0)]);
    let items = json!([{"source": 1, "seconds": 0.1}, {"source": 2, "seconds": 0.1}]);
    f.drop(2, "sources", items, json!({"at": 1.5, "track": null}));
    assert_eq!(
        f.tracks(),
        [
            (Some("drop-1".into()), vec![Some(SourceId(1))]),
            (Some("drop-2".into()), vec![Some(SourceId(2))]),
        ]
    );
    let starts: Vec<f64> = f
        .editor()
        .multitrack()
        .regions()
        .map(|r| r.position.get())
        .collect();
    assert_eq!(starts, [1.5, 1.5]);
    let used: Vec<_> = f.editor().source_rows().iter().map(|r| r.used).collect();
    assert_eq!(used, [Some(1), Some(1)]);
    // a row chosen: the inspector says what its file is
    let chosen = f.gesture(ids["sources"], 3, "select", json!([1]));
    let answer = json!(chosen.effects).to_string();
    assert!(
        answer.contains(&format!(r#""widget":{}"#, ids[crate::inspector::FILE])),
        "{answer}"
    );
    assert!(answer.contains("drop-2"), "{answer}");
    assert_eq!(f.editor().inspected_source(), Some(SourceId(2)));
    f.import(json!({"verb":"undo"}));
    assert!(f.tracks().is_empty(), "one undo takes both");
}

/// **A file of the project's tree let go over a track is imported
/// there**, as the import's verb brings it in at the drop's second.
#[test]
fn a_file_dropped_on_the_tracks_is_imported_there() {
    let mut f = Fixture::new();
    let measured = f.open("files", 1);
    f.land(measured.run, Ok(()));
    f.windowed(true);
    let ran = f.drop(
        1,
        "files",
        json!(["/music/kick.wav"]),
        json!({"at": 2.0, "track": null}),
    );
    let mut measure = ran.render;
    while let Some(next) = measure {
        measure = f.land(next.run, Ok(())).render;
    }
    let tracks = f.tracks();
    assert_eq!(tracks.len(), 1);
    assert_eq!(tracks[0].0.as_deref(), Some("kick"));
    let start = f
        .editor()
        .multitrack()
        .regions()
        .next()
        .unwrap()
        .position
        .get();
    assert_eq!(start, 2.0);
    let mixed = f.drop(
        2,
        "files",
        json!(["/music/kick.wav", "/music/song.mid"]),
        json!({"at": 0.0, "track": null}),
    );
    assert!(
        json!(mixed.effects)
            .to_string()
            .contains("one kind at a time"),
        "{mixed:?}"
    );
}

/// **An import into the sources only places nothing**: the files are the
/// multitrack's sources, which its list shows to place later.
#[test]
fn an_import_into_the_sources_only_places_nothing() {
    let mut f = Fixture::new();
    let measured = f.open("pool", 1);
    f.land(measured.run, Ok(()));
    let ran = f.import(json!({"verb":"import", "kind":"audio",
        "paths":["/music/pad.wav"], "place": false}));
    let mut measure = ran.render;
    while let Some(next) = measure {
        measure = f.land(next.run, Ok(())).render;
    }
    assert!(f.tracks().is_empty());
    let names: Vec<_> = f
        .editor()
        .source_rows()
        .into_iter()
        .map(|r| r.name)
        .collect();
    assert_eq!(names, ["pool-1", "pad"]);
    let placed = f.import(json!({"verb":"place", "sources":[2], "at": 1.0}));
    assert!(matches!(placed.end, Some(Ok(_))), "{:?}", placed.end);
    assert_eq!(f.tracks().len(), 1);
}

/// **The list of sources counts the boxes after any edit**: a box deleted,
/// put back by an undo or duplicated is said there, and an edit that changes no
/// count says nothing of the list.
#[test]
fn a_source_s_boxes_are_counted_after_every_edit() {
    let mut f = Fixture::new();
    let measured = f.open("counted", 1);
    f.land(measured.run, Ok(()));
    let ids = f.windowed(true);
    f.gesture(39, 1, "toggle_panel:sources", json!([]));
    f.editor().clone().window(40, 41);
    let items = json!([{"source": 1, "seconds": 0.1}]);
    f.drop(2, "sources", items, json!({"at": 0.0, "track": null}));
    // the count the window's list is told, by the answer or by the whole
    // window told again
    let said = |f: &mut Fixture, ran: &Ran| {
        let mut told = json!(ran.effects);
        let Some(Member::Multitrack(editor)) = f.editing.member_mut(f.member) else {
            panic!("a multitrack")
        };
        if ran.effects.iter().any(|e| e["kind"] == "resync") {
            told = serde_json::to_value(editor.resync_all(0)).unwrap();
        }
        let list = json!(ids["sources"]);
        find(&told, &|n| n["widget"] == list)
            .and_then(|n| n["props"]["rows"][0].as_array()?.get(2).cloned())
    };
    let tracks = f.editor().multitrack().tracks.clone();
    let mut emptied = tracks.clone();
    emptied[0].take_lanes[0].regions.clear();
    let same = edit(&mut f, json!({"intent": "settracks", "tracks": tracks}));
    assert_eq!(said(&mut f, &same), None, "no count moved");
    let deleted = edit(&mut f, json!({"intent": "settracks", "tracks": emptied}));
    assert_eq!(said(&mut f, &deleted), Some(json!("0")));
    let undone = f.import(json!({"verb": "undo"}));
    assert_eq!(said(&mut f, &undone), Some(json!("1")));
}

/// **Sound files let go over the list of sources are imported into the
/// sources only**, on no track; a MIDI file is not taken there.
#[test]
fn sound_files_dropped_on_the_sources_list_go_into_the_sources_only() {
    let mut f = Fixture::new();
    let measured = f.open("listed", 1);
    f.land(measured.run, Ok(()));
    let ids = f.windowed(true);
    f.gesture(39, 1, "toggle_panel:sources", json!([]));
    let window = f.editor().clone().window(40, 41);
    fn find(tree: &Value, id: i32) -> Option<&Value> {
        if tree["id"] == id {
            return Some(tree);
        }
        tree["children"]
            .as_array()?
            .iter()
            .find_map(|child| find(child, id))
    }
    let list = find(&window, ids["sources"]).expect("the list");
    assert_eq!(list["takes"]["kind"], "files");
    assert!(
        list["takes"]["filter"]
            .as_array()
            .unwrap()
            .contains(&json!("wav"))
    );
    let ran = f.gesture(
        ids["sources"],
        2,
        "dropped",
        json!(["files", json!(["/music/pad.wav"]).to_string(), "null"]),
    );
    let mut measure = ran.render;
    while let Some(next) = measure {
        measure = f.land(next.run, Ok(())).render;
    }
    assert!(f.tracks().is_empty(), "placed on no track");
    let names: Vec<_> = f
        .editor()
        .source_rows()
        .into_iter()
        .map(|r| r.name)
        .collect();
    assert_eq!(names, ["listed-1", "pad"]);
}

impl Fixture {
    /// What the list of sources shows: each name, and how many read it.
    fn listed(&self) -> Vec<(String, usize)> {
        let rows = self.editor().source_rows();
        rows.into_iter()
            .map(|row| (row.name.clone(), row.used.unwrap_or_default()))
            .collect()
    }
    /// The sources the file would hold were it saved now.
    fn saves(&self) -> Vec<u64> {
        let saved = self.editor().document_snapshot();
        saved.sources.keys().map(|id| id.0).collect()
    }
}

/// Whether `ran` answered `wanted` as a refusal.
fn refused(ran: &Ran, wanted: &str) -> bool {
    json!(ran.effects).to_string().contains(wanted)
}

/// **The sources no box reads leave the multitrack together**: unsaved work
/// and no entry of the history, so an undo does not bring them back, and with
/// none left the verb says so.
#[test]
fn the_unused_sources_are_removed_and_an_undo_leaves_them_out() {
    let mut f = Fixture::new();
    let measured = f.open("unused", 3);
    let mut next = Some(measured);
    while let Some(measure) = next {
        next = f.land(measure.run, Ok(())).render;
    }
    f.import(json!({"verb":"place", "sources":[2], "at": 0.0}));
    let saved = f.editor().document_snapshot();
    if let Some(Member::Multitrack(editor)) = f.editing.member_mut(f.member) {
        editor.set_checkpoint(Some(saved));
    }
    let ids = f.windowed(true);
    f.gesture(39, 1, "toggle_panel:sources", json!([]));
    f.editor().clone().window(40, 41);
    assert!(!f.editor().unsaved_contents());
    let asked = f.gesture(39, 2, "remove_unused_sources", json!([]));
    assert!(refused(&asked, "No box reads these 2 sources"), "{asked:?}");
    assert_eq!(f.saves(), [1, 2, 3], "nothing goes before the answer");
    f.gesture(ids["remove_unused:cancel"], 3, "click", json!([]));
    assert_eq!(f.saves(), [1, 2, 3]);
    f.gesture(ids["sources"], 4, "select", json!([0]));
    f.gesture(39, 5, "remove_sources", json!([]));
    f.gesture(ids["remove_unused:discard"], 6, "click", json!([]));
    assert_eq!(f.saves(), [1, 2, 3], "one unused is asked about too");
    f.gesture(39, 7, "remove_unused_sources", json!([]));
    f.gesture(ids["remove_unused:ok"], 8, "click", json!([]));
    assert_eq!(f.listed(), [("unused-2".to_string(), 1)]);
    assert_eq!(f.saves(), [2]);
    assert!(f.editor().unsaved_contents(), "it is work to save");
    let none = f.gesture(39, 9, "remove_unused_sources", json!([]));
    assert!(refused(&none, "every source is in use"), "{none:?}");
    f.import(json!({"verb":"undo"}));
    assert!(f.tracks().is_empty(), "the place undone");
    assert_eq!(f.saves(), [2], "and the removal not");
}

/// **A source stays in the multitrack when its last box goes**, of sound or
/// of notes, and whether the box is deleted or its import undone: it is in
/// the list and in the file saved, and closing without saving would lose it.
/// Only its own removal takes it out.
#[test]
fn a_source_no_box_reads_any_more_is_kept_and_saved() {
    use clausters_document::file::Location;
    let mut f = Fixture::new();
    let measured = f.open("kept", 1);
    f.land(measured.run, Ok(()));
    let saved = f.editor().document_snapshot();
    if let Some(Member::Multitrack(editor)) = f.editing.member_mut(f.member) {
        editor.set_checkpoint(Some(saved));
    }
    let ids = f.windowed(true);
    // a sound file, its import undone
    let ran = f.import(json!({"verb":"import", "kind":"audio", "paths":["/music/pad.wav"]}));
    let mut measure = ran.render;
    while let Some(next) = measure {
        measure = f.land(next.run, Ok(())).render;
    }
    f.import(json!({"verb":"undo"}));
    assert!(f.editor().unsaved_contents(), "the file has not got it");
    // a part begun on a track, its box deleted
    let ran = f.import(json!({"verb":"import", "kind":"audio", "paths":["/music/pad.wav"]}));
    let mut measure = ran.render;
    while let Some(next) = measure {
        measure = f.land(next.run, Ok(())).render;
    }
    let track = f.editor().multitrack().tracks[0].id.0;
    let part = json!([{"track": track, "start": 0.0, "end": 2.0}]);
    let ran = f.gesture(39, 1, "add_notes", part);
    if let Some(render) = ran.render {
        f.land(render.run, Ok(()));
    }
    let notes = |f: &Fixture| {
        let saved = f.editor().document_snapshot();
        let mut events = saved.sources.values();
        events.any(|s| matches!(s.location, Location::Events { .. }))
    };
    assert!(notes(&f));
    let mut emptied = f.editor().multitrack().tracks.clone();
    for lane in emptied.iter_mut().flat_map(|t| &mut t.take_lanes) {
        lane.regions.clear();
    }
    edit(&mut f, json!({"intent": "settracks", "tracks": emptied}));
    let used: Vec<usize> = f.listed().into_iter().map(|(_, used)| used).collect();
    assert_eq!(used, [0, 0, 0], "each is in the list, unused");
    // the notes are nowhere but in the multitrack, and the alert says so
    let asked = f.gesture(39, 2, "remove_unused_sources", json!([]));
    assert!(refused(&asked, "notes in no file of their own go too"));
    f.gesture(ids["remove_unused:cancel"], 3, "click", json!([]));
    let destination = f.folder.join("kept-again.json");
    let save = f.import(json!({"verb":"save", "path": destination}));
    let storage = save.render.expect("the file is written");
    let Some(Step::Store { contents, .. }) = storage.steps.last() else {
        panic!("a storage step")
    };
    let written: MultitrackFile = serde_json::from_slice(contents).unwrap();
    assert_eq!(written.sources.len(), 3, "and in the file");
}

/// **A source in use warns before it goes**: Cancel leaves everything, the
/// button apart holds its boxes, and the accept takes them with it, as one
/// entry an undo puts back with the source they read.
#[test]
fn a_source_in_use_asks_before_it_is_removed_with_its_boxes() {
    let mut f = Fixture::new();
    f.one_region("used");
    let ids = f.windowed(true);
    f.gesture(39, 1, "toggle_panel:sources", json!([]));
    f.editor().clone().window(40, 41);
    let nothing = f.gesture(39, 2, "remove_sources", json!([]));
    assert!(refused(&nothing, "choose a source"), "{nothing:?}");
    f.gesture(ids["sources"], 3, "select", json!([0]));
    let asked = f.gesture(39, 4, "remove_sources", json!([]));
    let said = json!(asked.effects).to_string();
    assert!(said.contains("1 box reads used-1"), "{said}");
    assert!(said.contains("stays on the disk"), "{said}");
    f.gesture(ids["remove_sources:cancel"], 5, "click", json!([]));
    assert_eq!(f.listed().len(), 1);
    f.gesture(39, 6, "remove_sources", json!([]));
    f.gesture(ids["remove_sources:discard"], 7, "click", json!([]));
    assert_eq!(f.listed().len(), 1, "its boxes held and nothing removed");
    f.gesture(39, 8, "remove_sources", json!([]));
    f.gesture(ids["remove_sources:ok"], 9, "click", json!([]));
    assert_eq!(f.tracks()[0].1, [], "the box went");
    assert!(f.listed().is_empty());
    assert!(f.saves().is_empty());
    f.import(json!({"verb":"undo"}));
    assert_eq!(f.tracks()[0].1, [Some(SourceId(1))]);
    assert_eq!(f.listed(), [("used-1".to_string(), 1)]);
    assert_eq!(f.saves(), [1], "the file holds what its box reads");
    f.import(json!({"verb":"redo"}));
    assert!(f.saves().is_empty());
}

/// **A source whose file is missing is read from where it is now**: asked for
/// in a dialog that names it, the other missing ones beside it found with it,
/// and the file naming them there at its save. No entry of the history, and a
/// file that does not read leaves the source as it was.
#[test]
fn a_missing_file_is_found_again_and_the_ones_beside_it() {
    let mut f = Fixture::new();
    let moved = f.folder.join("moved");
    std::fs::create_dir_all(&moved).unwrap();
    let mut doc = MultitrackFile::new(Document::empty());
    for (id, name) in [(1, "a/gone.wav"), (2, "a/kick.wav"), (3, "a/far.wav")] {
        let source = Source::file(name.to_string(), Lifetime::Session);
        doc.sources
            .insert(SourceId(id), source.shaped(1, 64, 48_000.0));
    }
    let path = f.folder.join("lost.json");
    std::fs::write(&path, serde_json::to_vec(&doc).unwrap()).unwrap();
    let opened = f.import(json!({"verb": "open", "path": path}));
    let mut measure = opened.render;
    while let Some(next) = measure {
        measure = f.land(next.run, Ok(())).render;
    }
    let ids = f.windowed(true);
    let saved = f.editor().document_snapshot();
    if let Some(Member::Multitrack(editor)) = f.editing.member_mut(f.member) {
        editor.set_checkpoint(Some(saved));
    }
    let marks = |f: &Fixture| -> Vec<String> {
        let rows = f.editor().source_rows();
        rows.iter().map(|row| row.mark.clone()).collect()
    };
    assert_eq!(marks(&f), ["!", "!", "!"]);
    for name in ["pad.wav", "kick.wav"] {
        std::fs::write(moved.join(name), b"sound").unwrap();
    }

    f.gesture(ids["sources"], 1, "select", json!([0]));
    let asked = f.gesture(39, 2, "find_source", json!([]));
    assert!(refused(&asked, "Find gone.wav"), "{asked:?}");
    f.gesture(ids["find_source"], 3, "cancelled", json!([]));
    assert_eq!(marks(&f), ["!", "!", "!"]);
    assert!(!f.editor().unsaved_contents());

    let there = moved.join("gone.wav");
    let bad = f.gesture(
        39,
        4,
        "find_source",
        json!([{"sources": [1], "path": there}]),
    );
    assert!(refused(&bad, "could not be found"), "{bad:?}");
    let there = moved.join("pad.wav");
    let ran = f.gesture(
        39,
        5,
        "find_source",
        json!([{"sources": [1], "path": there}]),
    );
    let news = "found pad.wav and 1 more missing file beside it, which is not of the length it was";
    assert!(refused(&ran, news), "{ran:?}");
    let mut measure = ran.render;
    while let Some(next) = measure {
        measure = f.land(next.run, Ok(())).render;
    }
    assert_eq!(marks(&f), ["", "", "!"]);
    assert_eq!(f.editor().take(SourceId(1)).unwrap().frames, 128);
    assert!(
        f.editor().unsaved_contents(),
        "the file names the old place"
    );
    let save = f.import(json!({"verb": "save", "path": path}));
    let steps = save.render.expect("the file is written").steps;
    let Some(Step::Store { contents, .. }) = steps.last() else {
        panic!("a storage step")
    };
    let written: MultitrackFile = serde_json::from_slice(contents).unwrap();
    let named: Vec<String> = (written.sources.values())
        .map(|source| match &source.location {
            clausters_document::file::Location::File { path } => path.clone(),
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(named, ["moved/pad.wav", "moved/kick.wav", "a/far.wav"]);

    let kept = f.gesture(
        39,
        6,
        "find_source",
        json!([{"sources": [2], "path": there}]),
    );
    assert!(refused(&kept, "is not missing"), "{kept:?}");
}

/// **Delete with the keys on the list is about the sources chosen**, and asks
/// as their removal does; the boxes held stay.
#[test]
fn delete_on_the_list_asks_about_the_sources_chosen() {
    let mut f = Fixture::new();
    f.one_region("keys");
    let ids = f.windowed(true);
    f.gesture(39, 1, "toggle_panel:sources", json!([]));
    let window = f.editor().clone().window(40, 41).to_string();
    assert!(window.contains(r#""deletes":1"#), "the list takes the key");
    let asked = f.gesture(ids["sources"], 2, "delete", json!([0]));
    assert!(refused(&asked, "1 box reads keys-1"), "{asked:?}");
    f.gesture(ids["remove_sources:cancel"], 3, "click", json!([]));
    assert_eq!(f.tracks()[0].1, [Some(SourceId(1))]);
    assert_eq!(f.listed().len(), 1);
}

/// **A script names the sources and is asked nothing**: one in use is refused
/// with why unless its boxes go too, one a frozen track plays stays, and a
/// file imported again is in the list again.
#[test]
fn a_script_removes_sources_by_name() {
    let mut f = Fixture::new();
    f.one_region("named");
    f.windowed(true);
    let kept = f.gesture(39, 1, "remove_sources", json!([{"sources": [1]}]));
    assert!(refused(&kept, "1 box reads named-1"), "{kept:?}");
    let track = f.editor().multitrack().tracks[0].id.0;
    let ran = f.import(json!({"verb":"freeze", "track": track}));
    f.land(ran.render.expect("its render").run, Ok(()));
    let render = f.editor().multitrack().tracks[0].frozen.clone();
    let render = render.expect("frozen").source.source.0;
    let named = json!([{"sources": [render], "boxes": true}]);
    let kept = f.gesture(39, 2, "remove_sources", named);
    assert!(refused(&kept, "unfreeze the track first"), "{kept:?}");
    f.import(json!({"verb":"unfreeze", "track": track}));
    let named = json!([{"sources": [1], "boxes": true}]);
    f.gesture(39, 3, "remove_sources", named);
    assert!(!f.saves().contains(&1));
    let gone = f.gesture(39, 4, "remove_sources", json!([{"sources": [1]}]));
    assert!(refused(&gone, "is not in the multitrack"), "{gone:?}");
    let path = f
        .editor()
        .take(SourceId(1))
        .expect("kept for an undo")
        .path
        .to_string();
    let ran = f.import(json!({"verb":"import", "kind":"audio",
        "paths":[path], "place": false}));
    let mut measure = ran.render;
    while let Some(next) = measure {
        measure = f.land(next.run, Ok(())).render;
    }
    assert!(f.saves().contains(&1), "{:?}", f.saves());
}

/// **The sources chosen are placed and opened from the list's menu**, as a
/// carry and a double click do.
#[test]
fn the_sources_chosen_are_placed_opened_and_their_boxes_held() {
    let mut f = Fixture::new();
    f.one_region("menu");
    let ids = f.windowed(true);
    f.gesture(39, 1, "toggle_panel:sources", json!([]));
    f.editor().clone().window(40, 41);
    f.gesture(ids["sources"], 2, "select", json!([0]));
    f.gesture(39, 3, "place_sources", json!([]));
    assert_eq!(f.tracks().len(), 2, "on a track of its own");
    let opened = f.gesture(39, 4, "open_source", json!([]));
    assert!(
        opened.effects.iter().any(|e| e["kind"] == "open_files"),
        "{:?}",
        opened.effects
    );
    f.gesture(39, 5, "select_source_boxes", json!([]));
    f.gesture(39, 6, "mute_regions", json!([]));
    let multitrack = f.editor().multitrack().clone();
    assert!(
        multitrack.regions().all(|r| r.muted),
        "both boxes were held"
    );
}

/// **Analyze measures a source for the inspector**: the measure is a
/// render of its statistics, and once it lands the client is answered them
/// and the file's info carries them.
#[test]
fn analyze_measures_a_source_for_the_inspector() {
    let mut f = Fixture::new();
    let workspace = f.folder.to_string_lossy().into_owned();
    let opened: Value = serde_json::from_str(&call_json(
        &mut f.editing,
        &json!({"verb":"openMultitrack", "key":"analyzed", "multitrack":{},
            "workspace": workspace})
        .to_string(),
    ))
    .unwrap();
    f.member = opened["member"].as_u64().unwrap() as u32;
    let measured = f.open("stats", 1);
    f.land(measured.run, Ok(()));
    let ran = f.import(json!({"verb":"analyze", "source": 1}));
    assert!(ran.end.is_none(), "the run ends when the measure lands");
    let render = ran.render.expect("a measure");
    let Some(Step::Measure { statistics, .. }) = render.steps.first() else {
        panic!("{:?}", render.steps)
    };
    // what the endpoint writes: the statistics of a half-scale square
    let mut fold = clausters_core::analysis::statistics::Statistics::new(1, 48_000.0);
    fold.push(&[0.5, -0.5, 0.5, -0.5]);
    fold.finish().write(statistics).unwrap();
    let landed = f.land(render.run, Ok(()));
    let Some(Ok(answer)) = &landed.end else {
        panic!("{:?}", landed.end)
    };
    assert_eq!(answer["statistics"]["channels"][0]["peak"], 0.5);
    let info: Value = serde_json::from_str(&call_json(
        &mut f.editing,
        &json!({"verb": "member", "member": f.member,
            "call": {"verb": "file_info", "source": 1}})
        .to_string(),
    ))
    .unwrap();
    assert_eq!(info["statistics"]["channels"][0]["peak"], 0.5);
    assert_eq!(info["name"], "stats-1");
}

/// **The inspector edits the boxes held, absolutely and relatively**: it
/// follows what the window says the hand holds, a value typed is written on
/// every box held in one entry, and with *Relative* on (the default) boxes that
/// differ show how far they are moved, all of them by the same.
#[test]
fn the_inspector_edits_the_boxes_held_absolutely_and_relatively() {
    let mut f = Fixture::new();
    let measured = f.open("inspect", 2);
    f.land(measured.run, Ok(()));
    let ids = f.windowed(true);
    let items = json!([{"source": 1, "seconds": 0.1}, {"source": 2, "seconds": 0.1}]);
    f.drop(1, "sources", items, json!({"at": 1.0, "track": null}));
    f.gesture(39, 2, "toggle_panel:inspector", json!([]));
    let window = f.editor().clone().window(40, 41).to_string();
    assert!(
        window.contains(r#""tell_marks":1"#),
        "the window tells the hand"
    );
    assert!(window.contains(&format!(r#""id":{}"#, ids["region:level"])));
    let boxes: Vec<String> = f
        .editor()
        .multitrack()
        .regions()
        .map(|r| r.id.0.to_string())
        .collect();
    let levels = |f: &Fixture| -> Vec<i64> {
        f.editor()
            .multitrack()
            .regions()
            .map(|r| (20.0 * r.level.log10()).round() as i64)
            .collect()
    };
    let shown = f.gesture(40, 3, "marked", json!(boxes));
    assert!(json!(shown.effects).to_string().contains("Level (dB)"));
    f.gesture(ids["region:relative"], 4, "0", json!([]));
    f.sets("held/40/level", 4, "-6", json!([]));
    assert_eq!(levels(&f), [-6, -6], "both, absolutely");
    f.gesture(40, 5, "marked", json!([boxes[1]]));
    f.sets("held/40/level", 6, "-12", json!([]));
    f.gesture(40, 7, "marked", json!(boxes));
    let said = json!(f.gesture(ids["region:relative"], 8, "1", json!([])).effects).to_string();
    assert!(!said.contains("\"reason\""), "{said}");
    let value = |f: &Fixture| f.declares("held/40/level")["value"].clone();
    assert_eq!(value(&f), json!(0.0), "not the level of either");
    f.sets("held/40/level", 9, "3", json!([]));
    assert_eq!(levels(&f), [-3, -9], "each by the same");
    assert_eq!(value(&f), json!(3.0));
    f.sets("held/40/level", 9, "60", json!([]));
    assert_eq!(levels(&f), [24, 18], "as far as the first at its end");
    f.sets("held/40/level", 9, "3", json!([]));
    assert_eq!(levels(&f), [-3, -9], "counted from where they were");
    let undone = f.import(json!({"verb":"undo"}));
    assert_eq!(value(&f), json!(0.0), "from none again");
    let level = f.editor().parameter("held/40/level");
    let told = json!(undone.effects).to_string();
    assert!(told.contains(&level.to_string()), "and told: {told}");
    f.import(json!({"verb":"redo"}));
    f.sets("held/40/mute", 10, "1", json!([]));
    assert!(f.editor().multitrack().regions().all(|r| r.muted));
    f.import(json!({"verb":"undo"}));
    assert!(
        f.editor().multitrack().regions().all(|r| !r.muted),
        "one entry"
    );
    assert_eq!(levels(&f), [-3, -9]);
}

/// **Every field of the inspector is one parameter**: its control names it, the
/// window declares it, and a drag of it over two boxes is one entry that one
/// undo takes back whole, each box counted from what it had as the hand took
/// the field, so a step left out changes nothing.
#[test]
fn a_drag_of_any_field_of_the_boxes_is_one_entry() {
    let mut f = Fixture::at_rate(48_000.0);
    let measured = f.open("fields", 2);
    f.land(measured.run, Ok(()));
    let ids = f.windowed(true);
    let items = json!([{"source": 1, "seconds": 2.0}, {"source": 2, "seconds": 2.0}]);
    f.drop(1, "sources", items, json!({"at": 10.0, "track": null}));
    f.gesture(39, 2, "toggle_panel:inspector", json!([]));
    let boxes: Vec<String> = f
        .editor()
        .multitrack()
        .regions()
        .map(|r| r.id.0.to_string())
        .collect();
    let mut tracks = f.editor().multitrack().tracks.clone();
    let lanes = tracks.iter_mut().flat_map(|t| t.take_lanes.iter_mut());
    for region in lanes.flat_map(|lane| lane.regions.iter_mut()) {
        region.length = clausters_document::timebase::Second(2.0);
    }
    edit(&mut f, json!({"intent": "settracks", "tracks": tracks}));
    f.gesture(40, 4, "marked", json!(boxes));
    let mt = |f: &Fixture| f.editor().multitrack().tracks.clone();
    let mut seq = 5;
    for (name, steps) in [
        ("position", [11.0, 30.0, 12.0]),
        ("length", [1.5, 0.2, 1.0]),
        ("level", [-3.0, -90.0, -6.0]),
        ("pan", [0.5, 1.0, -0.25]),
        ("fade_in", [0.1, 1.9, 0.5]),
        ("fade_out", [0.1, 1.9, 0.5]),
        ("pitch", [1.0, 40.0, 7.0]),
        ("mute", [1.0, 0.0, 1.0]),
        ("keep_pitch", [0.0, 1.0, 0.0]),
        ("formants", [1.0, 0.0, 1.0]),
        ("color", [1.0, 5.0, 3.0]),
    ] {
        let parameter = format!("held/40/{name}");
        assert_eq!(
            f.shown_by(ids[&format!("region:{name}")]),
            f.editor().parameter(&parameter),
            "{name}"
        );
        let before = mt(&f);
        let switch = matches!(name, "keep_pitch");
        let steps = match switch && !before[0].take_lanes[0].regions[0].keep_pitch {
            true => [1.0, 0.0, 1.0],
            false => steps,
        };
        f.drags(&parameter, seq, &steps.map(|v| (None, v)), None);
        let dragged = mt(&f);
        assert_ne!(dragged, before, "{name}");
        assert_eq!(f.declares(&parameter)["value"], json!(steps[2]), "{name}");
        f.import(json!({"verb": "undo"}));
        assert_eq!(mt(&f), before, "{name}: one undo takes it all back");
        // its last step alone is what the whole drag left
        f.drags(&parameter, seq + 1, &[(None, steps[2])], None);
        assert_eq!(mt(&f), dragged, "{name}: the steps between change nothing");
        f.import(json!({"verb": "undo"}));
        f.import(json!({"verb": "redo"}));
        assert_eq!(mt(&f), dragged, "{name}: forward again");
        f.import(json!({"verb": "undo"}));
        seq += 2;
    }
}

/// **A value dragged away and back leaves no step**: the undo after it takes
/// back what was done before, and says nothing of a step that cannot be.
#[test]
fn an_undo_after_a_value_dragged_back_takes_the_edit_before() {
    let mut f = Fixture::at_rate(48_000.0);
    let measured = f.open("dragged back", 1);
    f.land(measured.run, Ok(()));
    f.windowed(true);
    let items = json!([{"source": 1, "seconds": 0.1}]);
    f.drop(1, "sources", items, json!({"at": 0.0, "track": null}));
    let gain = format!("track/{}/gain", f.editor().multitrack().tracks[0].id.0);
    let value = |f: &Fixture| f.declares(&gain)["value"].clone();
    let opened = value(&f);
    f.drags(&gain, 3, &[(None, 0.5)], None);
    f.drags(&gain, 6, &[(None, 0.7), (None, 0.6), (None, 0.5)], None);
    assert_eq!(value(&f), json!(0.5));
    let undone = f.import(json!({"verb": "undo"}));
    assert_eq!(value(&f), opened, "{:?}", undone.effects);
    f.import(json!({"verb": "redo"}));
    assert_eq!(value(&f), json!(0.5));
}

/// **Boxes moved together keep the seconds between them**, on either side of a
/// change of tempo: a bar is a reference over what was recorded.
#[test]
fn boxes_moved_by_their_field_move_by_the_same_seconds() {
    let mut f = Fixture::at_rate(48_000.0);
    let measured = f.open("tempos", 1);
    f.land(measured.run, Ok(()));
    f.windowed(true);
    let items = json!([{"source": 1, "seconds": 1.0}]);
    f.drop(1, "sources", items, json!({"at": 0.0, "track": null}));
    f.gesture(39, 2, "toggle_panel:inspector", json!([]));
    let mut tracks = f.editor().multitrack().tracks.clone();
    let lane = &mut tracks[0].take_lanes[0];
    let mut copy = lane.regions[0].clone();
    copy.id = clausters_document::NodeId(900);
    copy.position = clausters_document::timebase::Second(20.0);
    lane.regions.push(copy);
    edit(&mut f, json!({"intent": "settracks", "tracks": tracks}));
    // the second box lies where the tempo is twice the first's
    let tempo = json!([{"at": 0.0, "tempo": 1.0}, {"at": 10.0, "tempo": 2.0}]);
    edit(&mut f, json!({"intent": "settempomap", "tempo": tempo}));
    let regions = |f: &Fixture| -> Vec<(String, f64)> {
        let multitrack = f.editor().multitrack();
        let regions = multitrack.tracks[0].take_lanes[0].regions.iter();
        regions
            .map(|r| (r.id.0.to_string(), r.position.0))
            .collect()
    };
    let before = regions(&f);
    let held: Vec<&String> = before.iter().map(|(id, _)| id).collect();
    f.gesture(40, 3, "marked", json!(held));
    f.sets("held/40/position", 4, "4", json!([]));
    let went: Vec<f64> = regions(&f)
        .iter()
        .zip(&before)
        .map(|(now, was)| now.1 - was.1)
        .collect();
    assert_eq!(went, [4.0, 4.0]);
    assert_eq!(f.declares("held/40/position")["value"], json!(4.0));
}

/// **A box dragged over another by its field leaves it as it was**: with the
/// policy that replaces, a step cuts what is under the box, and the next one
/// gives it back; what another edit does meanwhile stays, and the drag counts
/// from there on.
#[test]
fn a_box_dragged_by_its_field_gives_back_what_it_passed_over() {
    let mut f = Fixture::at_rate(48_000.0);
    let measured = f.open("passing", 1);
    f.land(measured.run, Ok(()));
    f.windowed(true);
    let items = json!([{"source": 1, "seconds": 2.0}]);
    f.drop(1, "sources", items, json!({"at": 0.0, "track": null}));
    f.gesture(39, 2, "toggle_panel:inspector", json!([]));
    f.gesture(39, 3, "overlap_replace", json!([]));
    let mut tracks = f.editor().multitrack().tracks.clone();
    let lane = &mut tracks[0].take_lanes[0];
    let first = lane.regions[0].id;
    lane.regions[0].length = clausters_document::timebase::Second(2.0);
    for (id, at) in [(900, 10.0), (901, 20.0)] {
        let mut copy = lane.regions[0].clone();
        copy.id = clausters_document::NodeId(id);
        copy.position = clausters_document::timebase::Second(at);
        lane.regions.push(copy);
    }
    edit(&mut f, json!({"intent": "settracks", "tracks": tracks}));
    f.gesture(40, 4, "marked", json!([first.0.to_string()]));
    let spans = |f: &Fixture| -> Vec<(u64, f64, f64)> {
        let multitrack = f.editor().multitrack();
        let regions = multitrack.tracks[0].take_lanes[0].regions.iter();
        let mut spans: Vec<_> = regions
            .map(|r| (r.id.0, r.position.0, r.length.0))
            .collect();
        spans.sort_by(|a, b| a.1.total_cmp(&b.1));
        spans
    };
    let before = spans(&f);
    let length = before[0].2;
    let id = f.editor().parameter("held/40/position");
    f.gesture(id, 5, "begin", json!([7]));
    f.gesture(id, 5, "10.5", json!([10.5]));
    assert_ne!(spans(&f)[0], before[1], "the second is cut under it");
    f.gesture(id, 5, "5", json!([5.0]));
    assert_eq!(
        spans(&f),
        [(first.0, 5.0, length), before[1], before[2]],
        "and whole again as it goes on"
    );
    // a script moves the last one, the hand still down
    let mut tracks = f.editor().multitrack().tracks.clone();
    let regions = &mut tracks[0].take_lanes[0].regions;
    regions.iter_mut().find(|r| r.id.0 == 901).unwrap().position =
        clausters_document::timebase::Second(30.0);
    edit(&mut f, json!({"intent": "settracks", "tracks": tracks}));
    f.gesture(id, 5, "6", json!([6.0]));
    f.gesture(id, 5, "end", json!([7]));
    assert_eq!(
        spans(&f),
        [(first.0, 6.0, length), before[1], (901, 30.0, length)]
    );
    f.import(json!({"verb": "undo"}));
    assert_eq!(spans(&f)[0], (first.0, 5.0, length), "what came after it");
    f.import(json!({"verb": "undo"}));
    f.import(json!({"verb": "undo"}));
    assert_eq!(spans(&f), before);
}

/// **A chain is edited by the hand and by a script, each one entry**: the
/// **A plugin's effect keeps what makes its def again**: inserted from the
/// catalog it carries the def's reference, and a multitrack that names it
/// where the engine holds no such def asks the engine to make it, once.
#[test]
fn a_plugin_s_effect_makes_its_def_where_it_is_missing() {
    let mut f = Fixture::new();
    let measured = f.open("plugin", 1);
    f.land(measured.run, Ok(()));
    f.windowed(true);
    let items = json!([{"source": 1, "seconds": 0.1}]);
    f.drop(1, "sources", items, json!({"at": 0.0, "track": null}));
    PLUGIN_HELD.store(true, Ordering::Relaxed);
    f.gesture(39, 2, "toggle_panel:effects", json!([]));
    let track = f.editor().multitrack().tracks[0].id;
    f.gesture(
        39,
        3,
        "insert_effect",
        json!([{"owner": {"track": track.0}, "def": "pverb"}]),
    );
    let chain = f.editor().multitrack().tracks[0].effects.clone();
    let plugin = chain[0].plugin.as_ref().expect("the def's reference");
    assert_eq!(plugin.id, "org.example.pverb");
    // opened where the def was never made
    PLUGIN_HELD.store(false, Ordering::Relaxed);
    PLUGINS_MADE.lock().unwrap().clear();
    for seq in [4, 5] {
        f.gesture(
            39,
            seq,
            "insert_effect",
            json!([{"owner": {"track": track.0}, "def": "verb"}]),
        );
    }
    assert_eq!(*PLUGINS_MADE.lock().unwrap(), ["pverb"], "asked once");
}

/// **A def sent while the effects' panel is shown is listed at once**: the
/// catalog is read again when the engine's defs changed, and only while a
/// panel shows it.
#[test]
fn the_effects_panel_follows_the_defs_sent() {
    let mut f = Fixture::new();
    let measured = f.open("follow", 1);
    f.land(measured.run, Ok(()));
    f.windowed(true);
    f.gesture(39, 2, "toggle_panel:effects", json!([]));
    assert!(f.editor().effects_panel());
    f.editing.follow_defs(&mut f.ids);
    assert!(
        f.editing.follow_defs(&mut f.ids).is_empty(),
        "nothing sent since"
    );
    DEF_STAMP.fetch_add(1, Ordering::Relaxed);
    assert_eq!(
        f.editing.follow_defs(&mut f.ids),
        vec![f.member],
        "drawn again"
    );
    assert!(f.editing.follow_defs(&mut f.ids).is_empty());
    f.gesture(39, 3, "toggle_panel:effects", json!([]));
    assert!(!f.editor().effects_panel());
    DEF_STAMP.fetch_add(1, Ordering::Relaxed);
    assert!(
        f.editing.follow_defs(&mut f.ids).is_empty(),
        "no panel, nothing read"
    );
}

/// effects' panel reads the catalog when it opens, a script inserts on a
/// track by its id, the panel's control sets a value and its bypass bypasses,
/// a chain is copied to the master, and one undo puts back one edit.
#[test]
fn a_chain_is_edited_by_the_panel_and_by_a_script() {
    use clausters_document::multitrack::ChainOwner;
    let mut f = Fixture::new();
    let measured = f.open("effects", 1);
    f.land(measured.run, Ok(()));
    let ids = f.windowed(true);
    let items = json!([{"source": 1, "seconds": 0.1}]);
    f.drop(1, "sources", items, json!({"at": 0.0, "track": null}));
    let shown = f.gesture(39, 2, "toggle_panel:effects", json!([]));
    assert!(json!(shown.effects).to_string().contains("publish"));
    assert!(f.editor().effects_panel());
    let window = f.editor().clone().window(40, 41).to_string();
    assert!(window.contains(&format!(r#""id":{}"#, ids["fx:catalog"])));
    assert!(
        window.contains(r#""verb""#),
        "the catalog's reverb is listed"
    );

    let track = f.editor().multitrack().tracks[0].id;
    let said = f.gesture(
        39,
        3,
        "insert_effect",
        json!([{"owner": {"track": track.0}, "def": "verb"}]),
    );
    assert!(!json!(said.effects).to_string().contains("\"reason\""));
    let chain = |f: &Fixture, owner| f.editor().multitrack().chain(owner).cloned().unwrap();
    assert_eq!(chain(&f, ChainOwner::Track(track))[0].def, "verb");

    // the panel shows the track's chain: its control and its bypass
    f.gesture(
        39,
        4,
        "show_effects",
        json!([{"owner": {"track": track.0}}]),
    );
    f.gesture(ids["fx:ctl:0"], 5, "0.25", json!([0.25]));
    assert_eq!(chain(&f, ChainOwner::Track(track))[0].values["room"], 0.25);
    f.gesture(ids["fx:bypass"], 6, "1", json!([1]));
    assert!(chain(&f, ChainOwner::Track(track))[0].bypass);
    // undone, the row of the chain loses its mark: the panel is made again
    let undone = f.import(json!({"verb":"undo"}));
    assert!(json!(undone.effects).to_string().contains("publish"));
    f.gesture(ids["fx:bypass"], 6, "1", json!([1]));

    f.gesture(39, 7, "copy_effects", json!([{"into": "master"}]));
    let master = chain(&f, ChainOwner::Master);
    assert_eq!(master.len(), 1);
    assert_eq!(master[0].values["room"], 0.25, "copied with its values");
    f.import(json!({"verb":"undo"}));
    assert!(chain(&f, ChainOwner::Master).is_empty(), "one entry");
    assert!(chain(&f, ChainOwner::Track(track))[0].bypass);

    let refused = f.gesture(
        39,
        8,
        "remove_effect",
        json!([{"owner": {"track": track.0}, "effect": 9}]),
    );
    assert!(json!(refused.effects).to_string().contains("no effect 9"));
}

/// **An effect is copied, pasted and replaced from its slot of the mixer and
/// by the verbs**, each change of a chain one entry; a copy is none, and what
/// it listened to stays behind where the multitrack has no such bus.
#[test]
fn an_effect_is_copied_to_another_chain_and_replaced() {
    use clausters_document::multitrack::{ChainOwner, Effect};
    let mut f = Fixture::new();
    let measured = f.open("copied", 1);
    f.land(measured.run, Ok(()));
    let ids = f.windowed(true);
    let items = json!([{"source": 1, "seconds": 0.1}]);
    f.drop(1, "sources", items, json!({"at": 0.0, "track": null}));
    f.gesture(39, 2, "toggle_panel:mixer", json!([]));
    let track = f.editor().multitrack().tracks[0].id;
    let owner = json!({"track": track.0});
    let insert = json!([{"owner": owner, "def": "verb", "name": "Hall"}]);
    f.gesture(39, 3, "insert_effect", insert);
    let set = json!([{"owner": owner, "effect": 1, "control": "room", "value": 0.25}]);
    f.gesture(39, 4, "set_effect", set);
    let chain = |f: &Fixture, owner| -> Vec<(u64, String, f64)> {
        let chain = f.editor().multitrack().chain(owner).cloned().unwrap();
        let room = |e: &Effect| e.values.get("room").copied().unwrap_or(-1.0);
        (chain.iter())
            .map(|e| (e.id, e.called().to_string(), room(e)))
            .collect()
    };
    let (of_track, master) = (ChainOwner::Track(track), ChainOwner::Master);
    let hall = |id| (id, "Hall".to_string(), 0.25);

    let none = f.gesture(39, 5, "paste_effect", json!([{"owner": "master"}]));
    assert!(
        json!(none.effects)
            .to_string()
            .contains("no effect was copied")
    );
    let pastes = |f: &mut Fixture| {
        let Some(Member::Multitrack(editor)) = f.editing.member_mut(f.member) else {
            panic!()
        };
        let tree = editor.window(40, 41).to_string();
        tree.matches(r#""enabled":true,"label":"Paste effect""#)
            .count()
    };
    assert_eq!(pastes(&mut f), 0);

    let slot = ids["mx:0:e0"];
    let copied = f.gesture(slot, 6, "menu", json!(["copy_effect"]));
    assert!(!json!(copied.effects).to_string().contains("\"reason\""));
    assert!(pastes(&mut f) > 0, "the menus offer what was copied");
    f.gesture(ids["mx:m:icon_effects"], 7, "menu", json!(["paste_effect"]));
    assert_eq!(chain(&f, master), [hall(1)]);
    f.gesture(slot, 8, "menu", json!(["paste_effect"]));
    assert_eq!(chain(&f, of_track), [hall(1), hall(2)]);
    f.import(json!({"verb": "undo"}));
    assert_eq!(chain(&f, of_track), [hall(1)]);
    f.import(json!({"verb": "undo"}));
    assert!(
        chain(&f, master).is_empty(),
        "one entry each, the copy none"
    );

    let replace = json!([{"owner": owner, "effect": 1, "def": "verb"}]);
    f.gesture(39, 9, "replace_effect", replace);
    let fresh = chain(&f, of_track);
    assert_eq!(
        (fresh.len(), fresh[0].1.as_str(), fresh[0].2),
        (1, "verb", -1.0)
    );
    f.gesture(slot, 10, "menu", json!(["replace_effect"]));
    let back = chain(&f, of_track);
    assert_eq!(
        (back.len(), back[0].1.as_str(), back[0].2),
        (1, "Hall", 0.25)
    );
}

/// **A point of an equalizer dragged is one entry**, though it moves two
/// controls: the view names each one's parameter, the frequency's on the page
/// the panel does not show as well, and one undo puts both back.
#[test]
fn a_band_dragged_is_one_entry() {
    let mut f = Fixture::new();
    let measured = f.open("bands", 1);
    f.land(measured.run, Ok(()));
    let ids = f.windowed(true);
    let items = json!([{"source": 1, "seconds": 0.1}]);
    f.drop(1, "sources", items, json!({"at": 0.0, "track": null}));
    let mut controls: Vec<Value> = (0..20)
        .map(|n| json!({"name": format!("c{n}"), "default": 0.0, "min": 0.0, "max": 1.0}))
        .collect();
    controls.extend([
        json!({"name": "f1", "default": 1000.0, "min": 20.0, "max": 20_000.0,
               "band": "body freq"}),
        json!({"name": "g1", "default": 0.0, "min": -18.0, "max": 18.0, "band": "body gain"}),
    ]);
    let eq = json!({"name": "eq", "family": "synth", "kind": "effect", "inputs": 1,
                    "outputs": 1, "controls": controls});
    DEFS_SENT.set(vec![eq]);
    f.gesture(39, 2, "toggle_panel:effects", json!([]));
    let track = f.editor().multitrack().tracks[0].id;
    let owner = json!({"track": track.0});
    f.gesture(
        39,
        3,
        "insert_effect",
        json!([{"owner": owner, "def": "eq"}]),
    );
    f.gesture(39, 4, "show_effects", json!([{"owner": owner}]));

    let window = f.editor().clone().window(40, 41);
    let view = find(&window, &|n| n["id"] == ids["fx:bands"]).expect("the bands");
    let param = |part: &str| view["bands"][0]["params"][part].as_i64().unwrap() as i32;
    let (freq, gain) = (param("freq"), param("gain"));
    let declared = window["params"].as_array().unwrap();
    for id in [freq, gain] {
        assert!(declared.iter().any(|p| p["id"] == id), "{id} is declared");
    }
    let values = |f: &Fixture| f.editor().multitrack().tracks[0].effects[0].values.clone();
    let before = values(&f);
    for (id, tag, value) in [
        (freq, "begin", 7.0),
        (gain, "begin", 7.0),
        (freq, "500", 500.0),
        (gain, "3", 3.0),
        (freq, "400", 400.0),
        (gain, "6", 6.0),
        (freq, "end", 7.0),
        (gain, "end", 7.0),
    ] {
        f.gesture(id, 5, tag, json!([value]));
    }
    assert_eq!((values(&f)["f1"], values(&f)["g1"]), (400.0, 6.0));
    f.import(json!({"verb": "undo"}));
    assert_eq!(values(&f), before, "one step back");
    DEFS_SENT.set(Vec::new());
}

/// **A track's instrument is chosen by hand and by a script**: the verb sets
/// it and the default comes back with none named, each one entry; the strip's
/// button shows the panel over the track with the instrument chosen; the
/// panel sets its control and removes it, and neither moves nor bypasses it.
#[test]
fn a_track_s_instrument_is_chosen_in_its_strip_and_by_a_script() {
    use clausters_document::multitrack::ChainOwner;
    use clausters_document::multitrack::effects::INSTRUMENT;
    let mut f = Fixture::new();
    let measured = f.open("instrument", 1);
    f.land(measured.run, Ok(()));
    let ids = f.windowed(true);
    let items = json!([{"source": 1, "seconds": 0.1}]);
    f.drop(1, "sources", items, json!({"at": 0.0, "track": null}));
    let track = f.editor().multitrack().tracks[0].id;
    let owner = ChainOwner::Track(track);
    let held = |f: &Fixture| f.editor().multitrack().effect(owner, INSTRUMENT).cloned();
    f.gesture(39, 2, "toggle_panel:mixer", json!([]));
    f.gesture(39, 3, "toggle_panel:effects", json!([]));
    f.gesture(
        39,
        4,
        "show_effects",
        json!([{"owner": {"track": track.0}}]),
    );
    let button = |f: &Fixture| {
        let window = f.editor().clone().window(40, 41);
        find(&window, &|n| n["id"] == ids["mx:0:instrument"]).cloned()
    };
    assert!(button(&f).is_none(), "a track of samples plays no notes");

    f.gesture(
        39,
        5,
        "set_instrument",
        json!([{"track": track.0, "def": "verb"}]),
    );
    assert_eq!(held(&f).expect("set").def, "verb");
    assert_eq!(button(&f).expect("shown")["label"], "Instrument: verb");
    f.gesture(
        39,
        6,
        "insert_effect",
        json!([{"owner": {"track": track.0}, "def": "verb"}]),
    );

    // the strip's button, and the panel's control over what it chose: its
    // browser at the instruments, from the panel's top
    let top = json!({"widget": ids["panel:effects"], "props": {"view_y": 0.0}}).to_string();
    let index = |f: &Fixture, id: &str| {
        let window = f.editor().clone().window(40, 41);
        find(&window, &|n| n["id"] == ids[id]).expect("shown")["index"].clone()
    };
    let pressed = f.gesture(ids["mx:0:fx"], 6, "click", json!([]));
    assert!(json!(pressed.effects).to_string().contains(&top));
    assert_eq!(index(&f, "fx:kind"), crate::effects::EFFECTS);
    let pressed = f.gesture(ids["mx:0:instrument"], 7, "click", json!([]));
    assert!(json!(pressed.effects).to_string().contains(&top));
    assert_eq!(index(&f, "fx:kind"), crate::effects::INSTRUMENTS);
    // and the effects' button leaves the instruments for the effects
    f.gesture(ids["mx:0:fx"], 7, "click", json!([]));
    assert_eq!(index(&f, "fx:kind"), crate::effects::EFFECTS);
    f.gesture(ids["mx:0:instrument"], 7, "click", json!([]));
    f.gesture(ids["fx:ctl:0"], 8, "0.25", json!([0.25]));
    assert_eq!(held(&f).unwrap().values["room"], 0.25);
    assert!(
        f.editor().multitrack().tracks[0].effects[0]
            .values
            .is_empty()
    );
    f.gesture(ids["fx:bypass"], 9, "1", json!([1]));
    f.gesture(ids["fx:down"], 10, "click", json!([]));
    assert!(!held(&f).unwrap().bypass);
    let refused = f.gesture(
        39,
        11,
        "move_effect",
        json!([{"owner": {"track": track.0}, "effect": INSTRUMENT, "to": 1}]),
    );
    assert!(json!(refused.effects).to_string().contains("not moved"));

    // copied elsewhere, a chain leaves it where it is
    f.gesture(
        39,
        12,
        "copy_effects",
        json!([{"owner": {"track": track.0}, "into": "master"}]),
    );
    assert_eq!(f.editor().multitrack().master.effects.len(), 1);

    f.gesture(ids["fx:remove"], 13, "click", json!([]));
    assert_eq!(held(&f), None, "the default");
    assert_eq!(f.editor().multitrack().tracks[0].effects.len(), 1);
    f.import(json!({"verb": "undo"}));
    assert_eq!(held(&f).expect("one entry").values["room"], 0.25);
}

/// **An effect's control over a curve is one more view of its parameter**:
/// the panel's slider reads the curve's bus and says so beside it, and a
/// hand on it holds the parameter and edits nothing.
#[test]
fn an_effects_control_over_a_curve_reads_it_and_holds_it() {
    use clausters_document::multitrack::ChainOwner;
    let mut f = Fixture::new();
    let measured = f.open("effect curve", 1);
    f.land(measured.run, Ok(()));
    let ids = f.windowed(true);
    let items = json!([{"source": 1, "seconds": 0.1}]);
    f.drop(1, "sources", items, json!({"at": 0.0, "track": null}));
    let track = f.editor().multitrack().tracks[0].id;
    f.gesture(
        39,
        2,
        "insert_effect",
        json!([{"owner": {"track": track.0}, "def": "verb"}]),
    );
    f.gesture(39, 3, "toggle_panel:effects", json!([]));
    f.gesture(
        39,
        4,
        "show_effects",
        json!([{"owner": {"track": track.0}}]),
    );
    let mt = |f: &Fixture| f.editor().multitrack().clone();
    let effect = mt(&f).chain(ChainOwner::Track(track)).unwrap()[0].clone();
    // **a curve made by a gesture**: the window is composed again over its
    // bus after the answer, whose corrections were read before the engine
    // made it, so they cannot take the bus back off the views
    f.gesture(
        40,
        7,
        "curve",
        json!([track.0.to_string(), format!("fx/{}/room", effect.id), 0.9]),
    );
    // made with no points, it drives nothing, and the control is the hand's
    let named = format!("track/{}/fx/{}/room", track.0, effect.id);
    let param = f.editor().parameter(&named);
    assert_eq!(
        f.shown_by(ids["fx:ctl:0"]),
        param,
        "a view of its parameter"
    );
    assert!(f.declares(&named)["reads"].is_null(), "a resting curve");
    let made = f.point_on_last_curve(8, 0.9);
    let kinds: Vec<&str> = made
        .effects
        .iter()
        .filter_map(|e| e["kind"].as_str())
        .collect();
    let resynced = kinds
        .iter()
        .rposition(|k| *k == "resync")
        .expect("composed again");
    let answered = kinds.iter().rposition(|k| *k == "echo").expect("answered");
    assert!(answered < resynced, "the answer first: {kinds:?}");

    let room_is = f.declares(&named);
    assert!(
        room_is["reads"].is_i64(),
        "it reads the curve's bus: {room_is}"
    );
    let window = f.editor().clone().window(40, 41);
    let text = find(&window, &|n| n["id"] == ids["fx:val:0"]).expect("its text");
    assert_eq!(text["text"], "Curve");

    let room = |f: &Fixture| {
        mt(f).chain(ChainOwner::Track(track)).unwrap()[0]
            .values
            .get("room")
            .copied()
    };
    let before = room(&f);
    f.drags(&named, 5, &[(None, 0.25)], None);
    assert_eq!(room(&f), before, "held, not set");

    // **the curve's points gone, the parameter reads no bus** and the control
    // draws no readout of its own, as a control no curve drives
    f.import(json!({"verb": "undo"}));
    assert!(
        mt(&f).tracks[0].automation[0].points.is_empty(),
        "the point undone"
    );
    let corrected = f.editor().effects_corrections();
    let control = corrected
        .iter()
        .find(|c| c.widget == i64::from(ids["fx:ctl:0"]))
        .expect("the room's control corrected");
    assert!(f.declares(&named)["reads"].is_null());
    assert_eq!(control.props["readout"], json!(false));
    let text = corrected
        .iter()
        .find(|c| c.widget == i64::from(ids["fx:val:0"]))
        .expect("its text corrected");
    assert_ne!(text.props["text"], "Curve");
}

/// **An effect removed takes its curve with it, in one entry**: the lane goes
/// from the window with the row of the chain, and one undo brings both back.
/// One put in where a curve of an older file still names an id takes another.
#[test]
fn an_effect_removed_takes_its_curve_in_one_entry() {
    use clausters_document::multitrack::ChainOwner;
    let mut f = Fixture::new();
    let measured = f.open("effect removed", 1);
    f.land(measured.run, Ok(()));
    let ids = f.windowed(true);
    let items = json!([{"source": 1, "seconds": 0.1}]);
    f.drop(1, "sources", items, json!({"at": 0.0, "track": null}));
    let track = f.editor().multitrack().tracks[0].id;
    let owner = json!({"track": track.0});
    f.gesture(39, 2, "toggle_panel:effects", json!([]));
    f.gesture(39, 3, "show_effects", json!([{"owner": owner}]));
    let insert = json!([{"owner": owner, "def": "verb"}]);
    f.gesture(39, 4, "insert_effect", insert.clone());
    let chain = |f: &Fixture| -> Vec<u64> {
        let multitrack = f.editor().multitrack();
        let chain = multitrack.chain(ChainOwner::Track(track)).unwrap();
        chain.iter().map(|e| e.id).collect()
    };
    let effect = chain(&f)[0];
    let over = json!([track.0.to_string(), format!("fx/{effect}/room"), 0.9]);
    f.gesture(40, 5, "curve", over);
    f.point_on_last_curve(6, 0.9);
    let curves = |f: &Fixture| f.editor().multitrack().tracks[0].automation.clone();
    let drawn = curves(&f);
    assert_eq!(drawn.len(), 1);

    let remove = json!([{"owner": owner, "effect": effect}]);
    f.gesture(39, 7, "remove_effect", remove);
    assert!(chain(&f).is_empty() && curves(&f).is_empty());
    f.import(json!({"verb": "undo"}));
    assert_eq!((chain(&f), curves(&f)), (vec![effect], drawn), "one entry");
    let view = f.editor().clone().window(40, 41);
    assert_eq!(
        find(&view, &|n| n["id"] == ids["fx:chain"]).unwrap()["rows"]
            .as_array()
            .map(Vec::len),
        Some(1),
        "its row is back"
    );

    // a file written before, whose curve names an effect that is gone
    f.editor().shared().lock().unwrap().tracks[0]
        .effects
        .clear();
    f.gesture(39, 8, "insert_effect", insert);
    assert_eq!(chain(&f), [effect + 1], "the curve drives no other effect");
}

/// A fixture holding two boxes, the first under curves over `ports` of its
/// strip, its inspector shown and the first box held; with the widgets'
/// ids.
fn inspected_under_curves(ports: &[&str]) -> (Fixture, crate::forms::Ids) {
    let mut f = Fixture::new();
    let measured = f.open("inspector curves", 1);
    f.land(measured.run, Ok(()));
    let ids = f.windowed(true);
    let items = json!([{"source": 1, "seconds": 0.1}]);
    f.drop(
        1,
        "sources",
        items.clone(),
        json!({"at": 0.0, "track": null}),
    );
    f.drop(2, "sources", items, json!({"at": 0.0, "track": null}));
    for port in ports {
        let multitrack = f.editor().multitrack().clone();
        let mut tracks = multitrack.tracks.clone();
        let mut curve = clausters_document::multitrack::Automation::new(
            clausters_document::NodeId(clausters_document::multitrack::ids::fresh(&multitrack)),
            clausters_document::Opaque(json!({ "port": port })),
        );
        // a mute curve that says "muted" throughout leaves the box unplayed
        let value = if *port == "mute" { 0.0 } else { 0.5 };
        let at = |at: f64| clausters_document::Point {
            at: clausters_document::timebase::Second(at),
            value,
            data: clausters_document::Opaque::none(),
        };
        curve.points = vec![at(0.0), at(0.1)];
        tracks[0].take_lanes[0].regions[0].automation.push(curve);
        edit(&mut f, json!({"intent": "settracks", "tracks": tracks}));
    }
    f.gesture(39, 3, "toggle_panel:inspector", json!([]));
    let first = f.editor().multitrack().tracks[0].take_lanes[0].regions[0].id;
    f.gesture(40, 4, "marked", json!([first.0.to_string()]));
    (f, ids)
}

/// What the inspector's widget `name` is corrected with.
fn inspected(f: &Fixture, ids: &crate::forms::Ids, name: &str) -> serde_json::Map<String, Value> {
    match f
        .editor()
        .inspector_corrections()
        .into_iter()
        .find(|c| c.widget == i64::from(ids[name]))
        .expect("corrected")
        .props
    {
        Value::Object(props) => props,
        other => panic!("{other}"),
    }
}

/// **The inspector's pan over one box's curve is a view of its
/// parameter**: a box with a pan is played apart, its pan on its clip, so
/// the field reads the curve's bus and says so, and a hand on it holds the
/// parameter and edits nothing.
#[test]
fn the_inspector_s_pan_reads_a_box_s_curve() {
    let (mut f, ids) = inspected_under_curves(&["pan"]);
    let props = inspected(&f, &ids, "region:pan");
    assert!(f.declares("held/40/pan")["reads"].is_i64());
    assert_eq!(
        f.shown_by(ids["region:pan"]),
        f.editor().parameter("held/40/pan")
    );
    assert_eq!(props["label"], "Pan: curve");
    assert_eq!(props["enabled"], true);
    let box_ = |f: &Fixture| f.editor().multitrack().tracks[0].take_lanes[0].regions[0].clone();
    let before = box_(&f);
    f.drags("held/40/pan", 5, &[(None, 0.25)], None);
    assert_eq!(box_(&f), before, "held, not set");
}

/// **A box's mute over a curve shows it and edits nothing**: it is
/// played in its take's reading, so its curve is read only for this view,
/// and a hand there would be heard nowhere, so it is refused and says why.
/// Its level is the box's own under a gain curve, which plays times it, and
/// is edited as ever. Over two boxes, one of them under a curve, no field
/// reads. With the curves gone each field is the boxes' own value again,
/// told so.
#[test]
fn the_inspector_shows_a_box_s_mute_curve_and_refuses_a_hand() {
    let (mut f, ids) = inspected_under_curves(&["gain", "mute", "pan"]);
    let mt = |f: &Fixture| f.editor().multitrack().clone();
    let mute = inspected(&f, &ids, "region:mute");
    assert!(f.declares("held/40/mute")["reads"].is_i64());
    assert_eq!(
        (&mute["label"], &mute["enabled"]),
        (&json!("Mute: curve"), &json!(false))
    );
    let level = inspected(&f, &ids, "region:level");
    assert!(f.declares("held/40/level")["reads"].is_null());
    assert_eq!(
        (&level["label"], &level["enabled"]),
        (&json!("Level (dB)"), &json!(true))
    );
    assert!(f.declares("held/40/pan")["reads"].is_i64());
    let before = mt(&f);
    let param = f.editor().parameter("held/40/mute");
    let refused = f.gesture(param, 7, "1", json!([1]));
    assert!(
        json!(refused.effects)
            .to_string()
            .contains("a curve of the box"),
        "{:?}",
        refused.effects
    );
    assert_eq!(mt(&f), before);

    // two boxes, one under a curve: none reads, none edits
    let boxes: Vec<String> = mt(&f)
        .tracks
        .iter()
        .map(|t| t.take_lanes[0].regions[0].id.0.to_string())
        .collect();
    f.gesture(40, 8, "marked", json!(boxes));
    let pan = inspected(&f, &ids, "region:pan");
    assert!(f.declares("held/40/pan")["reads"].is_null());
    assert_eq!(pan["enabled"], false);
    f.drags("held/40/pan", 9, &[(None, 0.5)], None);
    assert_eq!(mt(&f), before, "the other box is not set either");

    // the curves gone, each is the boxes' own value, told so
    let mut tracks = mt(&f).tracks;
    tracks[0].take_lanes[0].regions[0].automation.clear();
    edit(&mut f, json!({"intent": "settracks", "tracks": tracks}));
    for name in ["region:pan", "region:mute"] {
        let props = inspected(&f, &ids, name);
        let field = name.replace("region:", "held/40/");
        assert!(f.declares(&field)["reads"].is_null(), "{name}");
        assert_eq!(props["enabled"], true, "{name}");
        assert!(
            !props["label"].as_str().unwrap().contains("curve"),
            "{name}"
        );
    }
}

/// **A plugin's own editor is a view and a writer of its effect's
/// parameters**: opened by the panel's verb over the node the effect sounds
/// as, its gesture is one edit of the effect's value, one entry of the
/// history, and over a curve it holds the parameter rather than set it.
#[test]
fn a_plugins_own_editor_moves_its_effects_parameter() {
    use crate::editing::held::PluginEdit;
    use clausters_document::multitrack::ChainOwner;
    let mut f = Fixture::new();
    let measured = f.open("plugin editor", 1);
    f.land(measured.run, Ok(()));
    f.windowed(true);
    let items = json!([{"source": 1, "seconds": 0.1}]);
    f.drop(1, "sources", items, json!({"at": 0.0, "track": null}));
    let track = f.editor().multitrack().tracks[0].id;
    let owner = json!({"track": track.0});
    f.gesture(
        39,
        2,
        "insert_effect",
        json!([{"owner": owner, "def": "verb"}]),
    );
    let effect = f
        .editor()
        .multitrack()
        .chain(ChainOwner::Track(track))
        .unwrap()[0]
        .id;
    f.gesture(
        39,
        3,
        "open_effect_editor",
        json!([{"owner": owner, "effect": effect}]),
    );
    let opened = EDITORS_OPENED.take();
    assert_eq!(opened.len(), 1, "the editor is asked for once");
    let slot = opened[0];

    // the plugin is a member of the effect's slot: the engine names it and
    // the groups it is in
    // one that fails as it plays is named in the window that sounds it
    PLUGIN_FAULTS.set(vec![(vec![slot + 1000, slot], "it died".into())]);
    let told = f.editing.plugin_edits();
    let [(_, crate::editing::PluginTold::Stopped(said))] = &told[..] else {
        panic!("{told:?}")
    };
    assert!(said.starts_with("verb stopped") && said.ends_with("it died"));

    let moved = |action: &str, value: f64| PluginEdit {
        within: vec![slot + 1000, slot],
        param: 7,
        action: action.into(),
        value,
    };
    let carry = |f: &mut Fixture| {
        for (member, told) in f.editing.plugin_edits() {
            let crate::editing::PluginTold::Moved(event) = told else {
                panic!("refused: {told:?}")
            };
            f.editing
                .start(member, &event, None, &mut f.disk, &mut f.ids);
        }
    };
    let value = |f: &Fixture| {
        f.editor()
            .multitrack()
            .chain(ChainOwner::Track(track))
            .unwrap()[0]
            .values
            .get("param:7")
            .copied()
    };
    for (action, value) in [
        ("begin", 0.0),
        ("parameter", 0.3),
        ("parameter", 0.6),
        ("end", 0.0),
    ] {
        PLUGIN_EDITS.set(vec![moved(action, value)]);
        carry(&mut f);
    }
    assert_eq!(
        value(&f),
        Some(0.6),
        "the editor's last value is the effect's"
    );
    // the undo and the redo pressed in the plugin's window are the
    // multitrack's
    for (step, left) in [("undo", None), ("redo", Some(0.6)), ("undo", None)] {
        PLUGIN_EDITS.set(vec![moved(step, 0.0)]);
        carry(&mut f);
        assert_eq!(value(&f), left, "{step}: the gesture was one entry");
    }

    // over a curve, the editor's gesture holds the parameter
    f.gesture(
        40,
        4,
        "curve",
        json!([track.0.to_string(), format!("fx/{effect}/param:7"), 0.9]),
    );
    f.point_on_last_curve(5, 0.9);
    let before = value(&f);
    PLUGIN_EDITS.set(vec![moved("begin", 0.0), moved("parameter", 0.2)]);
    carry(&mut f);
    assert_eq!(value(&f), before, "held, not set");
    PLUGIN_EDITS.set(vec![moved("end", 0.0)]);
    carry(&mut f);
    assert_eq!(value(&f), before);
}

/// **A plugin's state is saved with its effect, and given back to it when
/// the multitrack opens** *(2026-12-11)*: a save reads the state each
/// plugin is in and the file keeps it in the effect, which leaves nothing
/// unsaved and no entry of the history; opened again, the node the effect
/// sounds as is given that state, once.
#[test]
fn a_plugin_s_state_is_saved_and_given_back_when_the_multitrack_opens() {
    use clausters_document::multitrack::ChainOwner;
    let mut f = Fixture::new();
    let measured = f.open("plugin state", 1);
    f.land(measured.run, Ok(()));
    f.windowed(true);
    let items = json!([{"source": 1, "seconds": 0.1}]);
    f.drop(1, "sources", items, json!({"at": 0.0, "track": null}));
    let track = f.editor().multitrack().tracks[0].id;
    f.gesture(
        39,
        2,
        "insert_effect",
        json!([{"owner": {"track": track.0}, "def": "verb"}]),
    );
    let entries = f.editing.version;
    PLUGIN_STATE.set(Some(vec![3, 1, 4]));
    let path = f.folder.join("with state.json");
    let save = f.import(json!({"verb":"save", "path": path}));
    let storage = save.render.expect("written");
    let [Step::Store { contents, .. }] = &storage.steps[..] else {
        panic!("a storage step")
    };
    let captured: MultitrackFile = serde_json::from_slice(contents).unwrap();
    let effect = &captured.multitrack.chain(ChainOwner::Track(track)).unwrap()[0];
    assert_eq!(effect.state, Some(json!([3, 1, 4])), "kept in the effect");
    f.land(storage.run, Ok(()));
    assert!(
        !f.editor().unsaved_at(f.editing.version),
        "a state read is no edit"
    );
    assert_eq!(f.editing.version, entries, "nor an entry of the history");

    // opened again: the node is given the state, once
    PLUGIN_STATE.set(None);
    std::fs::write(&path, contents).unwrap();
    STATES_LOADED.take();
    let opened = f.import(json!({"verb":"open", "path": path}));
    let mut measure = opened.render;
    while let Some(next) = measure {
        measure = f.land(next.run, Ok(())).render;
    }
    let loaded = STATES_LOADED.take();
    assert_eq!(loaded.len(), 1, "{loaded:?}");
    assert_eq!(loaded[0].1, [3, 1, 4]);
    f.gesture(40, 3, "marked", json!([]));
    f.import(json!({"verb":"undo"}));
    assert!(STATES_LOADED.take().is_empty(), "a node seen keeps its own");
}

/// **A preset gives a sounding plugin its state, and an undo gives back the
/// one it had**: kept with the state the node is in, loaded into the node,
/// and undone to what the node was in when it was loaded, not to what the
/// file held. The undo of any other edit gives the node nothing.
#[test]
fn a_preset_s_state_reaches_the_node_that_plays_the_plugin() {
    let mut f = Fixture::new();
    let measured = f.open("preset state", 1);
    f.land(measured.run, Ok(()));
    f.windowed(true);
    let items = json!([{"source": 1, "seconds": 0.1}]);
    f.drop(1, "sources", items, json!({"at": 0.0, "track": null}));
    let track = f.editor().multitrack().tracks[0].id;
    let owner = json!({"track": track.0});
    f.gesture(
        39,
        2,
        "insert_effect",
        json!([{"owner": owner, "def": "verb"}]),
    );
    PLUGIN_STATE.set(Some(vec![1]));
    let preset = json!([{"owner": owner, "effect": 1, "preset": "Big"}]);
    f.gesture(39, 3, "save_preset", preset.clone());
    let kept = PRESETS.with_borrow(Clone::clone);
    assert_eq!(kept["verb"][0].state, Some(json!([1])), "as the node is");

    STATES_LOADED.take();
    PLUGIN_STATE.set(Some(vec![2]));
    f.gesture(39, 4, "load_preset", preset);
    let loaded = |states: Vec<(i32, Vec<u8>)>| -> Vec<Vec<u8>> {
        states.into_iter().map(|(_, state)| state).collect()
    };
    assert_eq!(loaded(STATES_LOADED.take()), [vec![1]]);
    let set = json!([{"owner": owner, "effect": 1, "control": "room", "value": 0.2}]);
    f.gesture(39, 5, "set_effect", set);
    f.import(json!({"verb":"undo"}));
    assert!(STATES_LOADED.take().is_empty(), "a value's undo gives none");
    f.import(json!({"verb":"undo"}));
    assert_eq!(loaded(STATES_LOADED.take()), [vec![2]], "as it was found");
}

/// **A track feeds another's effect by a send**: a bus, the send before its
/// fader and the effect listening to it are one entry of the history; asked
/// again it is the same bus, none is what the effect is given, and what
/// cannot feed it is refused.
#[test]
fn a_track_feeds_a_sidechain_by_a_send_of_one_edit() {
    use clausters_document::multitrack::{ChainOwner, Multitrack, Tap};
    DEFS_SENT.set(vec![json!({"name": "duck", "family": "synth",
        "kind": "effect", "channels": "mono", "inputs": 1, "outputs": 1,
        "sidechain": {"control": "sidechain", "channels": 1}, "controls": []})]);
    let mut f = Fixture::new();
    let measured = f.open("sidechain", 1);
    f.land(measured.run, Ok(()));
    let ids = f.windowed(true);
    let items = json!([{"source": 1, "seconds": 0.1}]);
    f.drop(
        1,
        "sources",
        items.clone(),
        json!({"at": 0.0, "track": null}),
    );
    f.drop(2, "sources", items, json!({"at": 0.0, "track": null}));
    let [pad, kick] = [0, 1].map(|n| f.editor().multitrack().tracks[n].id);
    let owner = json!({"track": pad.0});
    let args = |more: Value| {
        let mut args = json!({"owner": owner, "effect": 1});
        args.as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        json!([args])
    };
    f.gesture(
        39,
        3,
        "insert_effect",
        json!([{"owner": owner, "def": "duck"}]),
    );
    // what it holds, whichever version it is at
    let held = |f: &mut Fixture| Multitrack {
        version: 0,
        ..f.editor().multitrack().clone()
    };
    let before = held(&mut f);
    f.gesture(39, 4, "set_sidechain", args(json!({"track": kick.0})));
    let fed = held(&mut f);
    let bus = fed.buses[0].id;
    let effect = |m: &Multitrack| m.effect(ChainOwner::Track(pad), 1).unwrap().sidechain;
    assert_eq!(effect(&fed), Some(bus));
    // the panel lists the buses, then the other tracks
    let send = &fed.track(kick).unwrap().sends[0];
    assert_eq!((send.to, send.tap), (bus, Tap::PreFader));
    assert_eq!(
        fed.tracks.len(),
        before.tracks.len(),
        "no track is fed by it"
    );

    // let go of, the bus and the send made for it go with it
    f.gesture(39, 5, "set_sidechain", args(json!({})));
    assert_eq!(held(&mut f), before);
    f.gesture(39, 6, "set_sidechain", args(json!({"track": kick.0})));
    assert_eq!(held(&mut f), fed, "the bus it is sent to already");
    f.gesture(39, 7, "set_sidechain", args(json!({"track": pad.0})));
    f.gesture(39, 8, "set_sidechain", args(json!({"bus": 999})));
    assert_eq!(held(&mut f), fed, "refused");
    // the panel lists the buses, then the other tracks
    f.gesture(39, 9, "toggle_panel:effects", json!([]));
    f.gesture(39, 10, "show_effects", json!([{"owner": owner}]));
    let window = f.editor().clone().window(40, 41).to_string();
    let listed = r#""options":["Own input","Sidechain sidechain-1","Track: sidechain-1"]"#;
    assert!(window.contains(listed), "{window}");
    f.gesture(ids["fx:sidechain"], 11, "0", json!([0]));
    assert_eq!(effect(&held(&mut f)), None);
    // the bus gone from the list, the track is the first after its own input
    f.gesture(ids["fx:sidechain"], 12, "1", json!([1]));
    assert_eq!(held(&mut f), fed);
    // and so they do with the effect
    f.gesture(39, 13, "remove_effect", args(json!({})));
    let left = held(&mut f);
    assert!(left.buses.is_empty() && left.track(kick).unwrap().sends.is_empty());
    for _ in 0..6 {
        f.import(json!({"verb":"undo"}));
    }
    assert_eq!(held(&mut f), before, "one entry each");
}

/// **The mixer and the routing, by the hand and by a script**: a group made
/// from a send, a second track's send to it before the fader, a fader moved
/// on a strip, an exclusive solo, a cell of the routing grid, an output and
/// a folder, each one entry of the history.
#[test]
fn the_routing_is_edited_by_the_mixer_and_by_a_script() {
    use clausters_document::multitrack::{Feed, Tap};
    let mut f = Fixture::new();
    let measured = f.open("mixer", 1);
    f.land(measured.run, Ok(()));
    let ids = f.windowed(true);
    let items = json!([{"source": 1, "seconds": 0.1}]);
    f.drop(
        1,
        "sources",
        items.clone(),
        json!({"at": 0.0, "track": null}),
    );
    f.drop(2, "sources", items, json!({"at": 0.0, "track": null}));
    let tracks = |f: &Fixture| f.editor().multitrack().tracks.clone();
    let (a, b) = (tracks(&f)[0].id, tracks(&f)[1].id);

    f.gesture(39, 3, "toggle_panel:mixer", json!([]));
    assert!(f.editor().mixer_panel());
    let window = f.editor().clone().window(40, 41).to_string();
    assert!(window.contains(&format!(r#""id":{}"#, ids["mx:0:level"])));
    assert!(window.contains(r#""Master""#), "the master's strip");
    // **bands along the tracks' foot, scrolled sideways only**: the mixer
    // and the routing, each a panel of the window's dock, tabs of one band,
    // the master's strip first
    f.gesture(39, 30, "toggle_panel:routing", json!([]));
    let window = f.editor().clone().window(40, 41);
    let mixer = crate::panels::panel_in(&window, "mixer").expect("the mixer");
    assert_eq!(
        (
            &mixer["panel"],
            &mixer["side"],
            &mixer["flow"],
            &mixer["axis"]
        ),
        (&json!("band"), &json!("bottom"), &json!("row"), &json!("x"))
    );
    assert_eq!(
        mixer["h"], "mixer_h",
        "its strips fill whatever it is given"
    );
    let routing = crate::panels::panel_in(&window, "routing").expect("the routing");
    assert_eq!(
        (&routing["panel"], &routing["shown"]),
        (&json!("band"), &json!(true))
    );
    let first = find(mixer, &|n| {
        ["master_w", "strip_w"].iter().any(|width| n["w"] == *width)
    })
    .expect("a strip");
    assert_eq!(first["children"][0]["text"], "Master", "the master first");
    let grid = find(routing, &|n| n["flow"] == "grid").expect("a grid");
    assert_eq!(grid["children"][0]["text"], "From / To");
    f.gesture(39, 31, "toggle_panel:routing", json!([]));

    // a bus from a send of the first track, by a script
    f.gesture(39, 4, "new_bus", json!([{"track": a.0, "name": "Reverb"}]));
    let multitrack = f.editor().multitrack().clone();
    let bus = multitrack.buses[0].id;
    assert_eq!(multitrack.buses[0].name.as_deref(), Some("Reverb"));
    let group = multitrack.tracks.last().unwrap();
    assert_eq!(group.feed, Feed::Bus(bus));
    assert_eq!(group.name.as_deref(), Some("Reverb"));
    assert_eq!(multitrack.tracks[0].sends[0].to, bus);
    f.import(json!({"verb": "undo"}));
    assert!(f.editor().multitrack().buses.is_empty(), "one entry");
    assert_eq!(tracks(&f).len(), 2);
    f.import(json!({"verb": "redo"}));

    // **a strip's sends are added from a menu**, its caption no entry of it:
    // a new bus, or the bus there is; the strip says what it reads and
    // where it goes
    f.gesture(39, 40, "toggle_panel:routing", json!([]));
    let window = f.editor().clone().window(40, 41);
    let adds = find(&window, &|n| n["id"] == ids["mx:1:send"]).expect("the send's button");
    assert_eq!(adds["type"], "button");
    assert_eq!(adds["tip"], "Add send");
    let entries: Vec<&str> = adds["menu"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["label"].as_str().unwrap())
        .collect();
    assert_eq!(entries, ["New bus", "Reverb"]);
    let input = find(&window, &|n| n["id"] == ids["mx:2:input"]).expect("the bus track's input");
    assert_eq!(
        input["options"][input["index"].as_u64().unwrap() as usize],
        "Reverb"
    );
    let output = find(&window, &|n| n["id"] == ids["mx:0:output"]).expect("an output");
    assert_eq!(output["options"][0], "Master");
    // the routing grid says how a cell is reached, and has no cell from the
    // bus's track to its own bus
    let cell = find(&window, &|n| n["id"] == ids["mx:r0:1"]).expect("a cell");
    assert_eq!(
        (cell["value"].clone(), cell["label"].clone()),
        (json!(1), json!("Send"))
    );
    let cell = find(&window, &|n| n["id"] == ids["mx:r0:0"]).expect("a cell");
    assert_eq!(cell["label"], "Out");
    assert!(
        find(&window, &|n| n["id"] == ids["mx:r2:1"]).is_none(),
        "no cell to itself"
    );
    f.gesture(39, 41, "toggle_panel:routing", json!([]));

    // **a button's entry named as an action of the window is performed on the
    // window**, so of a part's own list only a choice of the window's is
    let actions = f.editor().actions(false, false, None);
    let performed = |entry: &Value| {
        let name = entry["verb"].as_str().unwrap_or_default();
        let state = actions.get(name.split(':').next().unwrap_or_default())?;
        (state.kind != clausters_editing::verbs::ActionKind::Choice).then(|| name.to_string())
    };
    find(&window, &|n| {
        if n["type"] == "button" && ids.values().any(|id| n["id"] == *id) {
            let menu = n["menu"].as_array().cloned().unwrap_or_default();
            let taken: Vec<String> = menu.iter().filter_map(performed).collect();
            assert!(taken.is_empty(), "{}: {taken:?}", n["label"]);
        }
        false
    });
    // and a new bus from there is that strip's
    f.gesture(ids["mx:1:send"], 42, "menu", json!(["send_to:new"]));
    assert_eq!(f.editor().multitrack().buses.len(), 2);
    assert_eq!(tracks(&f)[1].sends.len(), 1);
    f.gesture(39, 43, "undo", json!([]));
    assert!(tracks(&f)[1].sends.is_empty());

    // the second track's send, before the fader, from its menu
    f.gesture(ids["mx:1:send"], 5, "menu", json!(["send_to:0"]));
    let send = &tracks(&f)[1].sends[0];
    assert_eq!(send.to, bus, "the bus picked");
    f.import(json!({"verb": "undo"}));
    f.gesture(
        39,
        5,
        "add_send",
        json!([{"track": b.0, "to": bus.0, "tap": "pre_fader", "level": 0.5}]),
    );
    let send = &tracks(&f)[1].sends[0];
    assert_eq!((send.to, send.tap, send.level), (bus, Tap::PreFader, 0.5));

    // the hand: a strip's fader, the second send's tap; **the header's dial
    // is the same parameter**, so nothing says the level a second time
    let moved = f.sets(&format!("track/{}/gain", a.0), 6, "0.5", json!([0.5]));
    assert_eq!(tracks(&f)[0].level, 0.5);
    let told = serde_json::to_value(&moved.effects).unwrap();
    assert!(
        find(&told, &|n| n["props"]["value"] == 0.5).is_none(),
        "{told}"
    );
    // **a send's own menu says where it is taken**, and takes it away
    let window = f.editor().clone().window(40, 41);
    let send = find(&window, &|n| n["id"] == ids["mx:1:t0"]).expect("a send");
    assert_eq!(send["label"], "Reverb P", "before the fader");
    assert_eq!(send["menu"][1]["checked"], true);
    f.gesture(ids["mx:1:t0"], 7, "menu", json!(["tap:2"]));
    assert_eq!(tracks(&f)[1].sends[0].tap, Tap::PostFader);
    let window = f.editor().clone().window(40, 41);
    let send = find(&window, &|n| n["id"] == ids["mx:1:t0"]).expect("a send");
    assert_eq!(send["label"], "Reverb");
    f.gesture(ids["mx:1:t0"], 7, "menu", json!(["send_remove"]));
    assert!(tracks(&f)[1].sends.is_empty());
    f.gesture(39, 7, "undo", json!([]));
    assert_eq!(tracks(&f)[1].sends.len(), 1);

    // an exclusive solo: the second track's lets go of the first's
    f.gesture(39, 8, "solo_exclusive", json!([]));
    f.sets(&format!("track/{}/solo", a.0), 9, "1", json!([1]));
    f.sets(&format!("track/{}/solo", b.0), 10, "1", json!([1]));
    let soloed: Vec<bool> = tracks(&f).iter().map(|t| t.soloed).collect();
    assert_eq!(soloed, [false, true, false]);

    // the routing grid: the master let go of leaves the track's output
    // nowhere and its sends as they are, and a script sends it to the bus
    use clausters_document::multitrack::Output;
    f.gesture(ids["mx:r0:0"], 11, "0", json!([0]));
    assert_eq!(tracks(&f)[0].output, Output::Off);
    f.gesture(39, 12, "set_output", json!([{"track": a.0, "bus": bus.0}]));
    assert_eq!(tracks(&f)[0].output, Output::Bus(bus));
    f.gesture(ids["mx:r0:0"], 13, "1", json!([1]));
    assert_eq!(tracks(&f)[0].output, Output::Parent, "back to the master");
    let sent: Vec<_> = tracks(&f)[0].sends.iter().map(|s| s.to).collect();
    assert_eq!(sent, [bus], "and its cell is lit still, by a send");
    let refused = f.gesture(39, 13, "set_output", json!([{"track": a.0, "bus": 999}]));
    assert!(json!(refused.effects).to_string().contains("no bus 999"));

    // where a strip is metered: before its fader by a script, before its
    // effects by the strip's choice, a verb with no tap refused
    f.gesture(
        39,
        20,
        "set_meter_tap",
        json!([{"track": a.0, "tap": "pre_fader"}]),
    );
    assert_eq!(tracks(&f)[0].meter_tap, Tap::PreFader);
    f.gesture(ids["mx:1:point"], 21, "menu", json!(["tap:0"]));
    assert_eq!(tracks(&f)[1].meter_tap, Tap::PreEffects);
    let refused = f.gesture(39, 22, "set_meter_tap", json!([{"track": a.0}]));
    assert!(json!(refused.effects).to_string().contains("names its tap"));

    // the master's width: 5.1 by a script, stereo again by its strip's
    // choice, a width no master has refused
    f.gesture(39, 23, "set_master_width", json!([{"channels": 6}]));
    assert_eq!(f.editor().multitrack().channels, 6);
    f.gesture(ids["mx:m:width"], 24, "1", json!([1]));
    assert_eq!(f.editor().multitrack().channels, 2);
    let refused = f.gesture(39, 25, "set_master_width", json!([{"channels": 9}]));
    assert!(json!(refused.effects).to_string().contains("channels wide"));

    // a group over the two, summing them
    f.gesture(39, 14, "make_group", json!([{"tracks": [a.0, b.0]}]));
    let folder = tracks(&f)[0].clone();
    assert_eq!(folder.children, vec![a, b]);
    assert!(folder.sums());
    assert_eq!(f.editor().multitrack().buses.len(), 2);

    // **the routing says where a track is heard**: a track the group sums
    // goes to the group's bus, and its output and its cell say so
    f.gesture(39, 26, "toggle_panel:routing", json!([]));
    let window = f.editor().clone().window(40, 41);
    let output = find(&window, &|n| n["id"] == ids["mx:1:output"]).expect("an output");
    assert_eq!(
        output["options"][output["index"].as_u64().unwrap() as usize],
        folder.name.clone().unwrap()
    );
    let master = find(&window, &|n| n["id"] == ids["mx:r1:0"]).expect("a cell");
    assert_eq!(master["value"], json!(0), "not the master");
    let group = find(&window, &|n| n["id"] == ids["mx:r1:2"]).expect("a cell");
    assert_eq!(
        (group["value"].clone(), group["label"].clone()),
        (json!(1), json!("Out"))
    );
    // **and it leaves the group's sum without leaving the group**: to the
    // master by its cell, to nothing with the group's let go of, and back by
    // the choice's first entry, the group
    let group_bus = folder.feed.bus().unwrap();
    let heard = |f: &Fixture| {
        let multitrack = f.editor().multitrack();
        clausters_document::multitrack::routing::output_of(&multitrack, &multitrack.tracks[1])
    };
    let track = |f: &Fixture| tracks(f)[1].clone();
    f.gesture(ids["mx:r1:0"], 27, "1", json!([1]));
    assert_eq!(
        (track(&f).output, heard(&f)),
        (Output::Master, Output::Master)
    );
    f.gesture(ids["mx:r1:2"], 28, "1", json!([1]));
    assert_eq!(
        (track(&f).output, heard(&f)),
        (Output::Parent, Output::Bus(group_bus))
    );
    f.gesture(ids["mx:r1:2"], 28, "0", json!([0]));
    assert_eq!((track(&f).output, heard(&f)), (Output::Off, Output::Off));
    let window = f.editor().clone().window(40, 41);
    let output = find(&window, &|n| n["id"] == ids["mx:1:output"]).expect("an output");
    let options = output["options"].as_array().unwrap();
    assert_eq!(options[1], "Master");
    assert_eq!(output["index"], options.len() - 1, "none, the last");
    assert_eq!(options.last().unwrap(), "None");
    f.gesture(ids["mx:1:output"], 28, "0", json!([0]));
    assert_eq!(track(&f).output, Output::Parent);
    assert!(
        tracks(&f)[0].children.contains(&track(&f).id),
        "in it still"
    );
    f.gesture(39, 29, "toggle_panel:routing", json!([]));

    // folded by a script and unfolded by its header's toggle: the window's
    // state, so no edit, and the multitrack is told which
    let before = tracks(&f);
    f.gesture(39, 15, "fold", json!([{"track": folder.id.0}]));
    assert_eq!(f.editor().folded(), vec![folder.id]);
    assert_eq!(
        f.editor().picture(40)["folded"],
        json!(folder.id.0.to_string())
    );
    assert_eq!(
        f.editor().picture(40)["folders"],
        json!([
            a.0.to_string(),
            folder.id.0.to_string(),
            b.0.to_string(),
            folder.id.0.to_string()
        ])
    );
    f.gesture(40, 16, "fold", json!([folder.id.0.to_string()]));
    assert!(f.editor().folded().is_empty());
    assert_eq!(tracks(&f), before, "a fold is no edit");
    let refused = f.gesture(39, 17, "fold", json!([{"track": a.0}]));
    assert!(
        json!(refused.effects)
            .to_string()
            .contains("is not a folder")
    );
    // the menu's: every folder folded, then every one unfolded
    f.gesture(39, 18, "fold", json!([]));
    assert_eq!(f.editor().folded(), vec![folder.id]);
    f.gesture(39, 19, "fold", json!([]));
    assert!(f.editor().folded().is_empty());
}

/// **The tracks, listed**: a row chosen holds its track and brings it into
/// view, its check hides it as one edit, which takes its row and its strip
/// away and those of what it holds, and a row dragged goes where it is let
/// go. A script does the same by name.
#[test]
fn the_list_of_the_tracks_holds_hides_and_moves_them() {
    let mut f = Fixture::new();
    let measured = f.open("listed", 1);
    f.land(measured.run, Ok(()));
    let ids = f.windowed(true);
    let items = json!([{"source": 1, "seconds": 0.1}]);
    for seq in 1..=3 {
        let place = json!({"at": 0.0, "track": null});
        f.drop(seq, "sources", items.clone(), place);
    }
    let order = |f: &Fixture| {
        let editor = f.editor();
        let multitrack = editor.multitrack();
        multitrack.tracks.iter().map(|t| t.id.0).collect::<Vec<_>>()
    };
    let [a, b, c] = order(&f)[..] else { panic!() };
    f.gesture(
        39,
        4,
        "make_folder",
        json!([{"tracks": [a, b], "name": "Drums"}]),
    );
    let folder = order(&f)[0];
    assert_eq!(order(&f), [folder, a, b, c]);
    f.gesture(39, 5, "toggle_panel:tracks", json!([]));
    f.gesture(39, 6, "toggle_panel:mixer", json!([]));
    fn find(node: &Value, id: i32) -> Option<Value> {
        if node["id"] == json!(id) {
            return Some(node.clone());
        }
        let mut children = node["children"].as_array()?.iter();
        children.find_map(|child| find(child, id))
    }
    let shown = |f: &Fixture, name: &str| find(&f.editor().clone().window(40, 41), ids[name]);
    let list = shown(&f, "track_list").expect("the list");
    let named: Vec<&Value> = list["rows"].as_array().unwrap().iter().collect();
    assert_eq!(named[0]["cells"], json!(["Drums", "Folder"]));
    assert_eq!(
        (&named[0]["open"], &named[1]["depth"]),
        (&json!(true), &json!(1))
    );
    assert_eq!(list["carry"]["items"], json!([folder, a, b, c]));

    // a row chosen in a folder the stack folds: unfolded, held, in view
    f.gesture(40, 7, "fold", json!([folder.to_string()]));
    let list = ids["track_list"];
    let told = json!(f.gesture(list, 8, "select", json!([2])).effects).to_string();
    assert!(told.contains(&format!(r#""reveal":["{b}"]"#)), "{told}");
    assert!(told.contains(r#""folded":"""#), "{told}");
    assert_eq!(f.editor().held_tracks()[0].0, b);

    // the folder's check: one edit, and what it holds goes with it
    let strips = |f: &Fixture| {
        (0..4)
            .filter(|n| shown(f, &format!("mx:{n}:level")).is_some())
            .count()
    };
    assert_eq!(strips(&f), 3);
    f.gesture(list, 9, "check", json!([0, 0]));
    let away = |f: &Fixture| f.editor().picture(40)["tracks_hidden"].clone();
    let words = |mut ids: Vec<u64>| {
        ids.sort_unstable();
        let words: Vec<String> = ids.iter().map(u64::to_string).collect();
        json!(words.join(" "))
    };
    assert_eq!(away(&f), words(vec![folder, a, b]));
    assert_eq!(strips(&f), 1);
    f.gesture(39, 10, "undo", json!([]));
    assert_eq!((away(&f), strips(&f)), (json!(""), 3));

    // the last row dragged between the folder's two
    let args = json!(["tracks", format!("[{c}]"), r#"{"row":2}"#]);
    f.gesture(list, 11, "dropped", args);
    assert_eq!(order(&f), [folder, a, c, b]);

    // and a script's
    let script = |f: &mut Fixture, seq: i64, verb: &str, args: Value| {
        f.gesture(39, seq, verb, json!([args]));
    };
    script(
        &mut f,
        12,
        "move_tracks",
        json!({"tracks": [c], "before": null}),
    );
    assert_eq!(order(&f), [folder, a, b, c]);
    script(&mut f, 13, "hold_tracks", json!({"tracks": [a, c]}));
    script(&mut f, 14, "hide_tracks", json!({}));
    assert_eq!(away(&f), words(vec![a, c]));
    script(&mut f, 15, "show_every_track", json!({}));
    assert_eq!(away(&f), json!(""));
}

/// **What is written about a track** is the inspector's field over the one
/// track held: what is typed without a pause is one entry, whose answer
/// leaves the field as the hand has it, and the field left, or another track
/// held, begins the next. Held by none or by two, it takes nothing. A script
/// writes it by the track.
#[test]
fn a_track_s_comment_is_typed_in_the_inspector_and_written_by_a_script() {
    let mut f = Fixture::new();
    let measured = f.open("commented", 1);
    f.land(measured.run, Ok(()));
    let ids = f.windowed(true);
    let items = json!([{"source": 1, "seconds": 0.1}]);
    for seq in 1..=2 {
        let place = json!({"at": 0.0, "track": null});
        f.drop(seq, "sources", items.clone(), place);
    }
    let comments = |f: &Fixture| -> Vec<Option<String>> {
        let editor = f.editor();
        let multitrack = editor.multitrack();
        multitrack
            .tracks
            .iter()
            .map(|t| t.comment.clone())
            .collect()
    };
    let tracks: Vec<u64> = {
        let editor = f.editor();
        let multitrack = editor.multitrack();
        multitrack.tracks.iter().map(|t| t.id.0).collect()
    };
    let field = ids["track:comment"];
    let shown = |f: &Fixture| {
        let corrections = f.editor().inspector_corrections();
        let mut of = corrections.into_iter();
        of.find(|c| c.widget == i64::from(field)).unwrap().props
    };
    f.gesture(39, 3, "toggle_panel:inspector", json!([]));
    assert_eq!(shown(&f)["enabled"], json!(false));
    f.gesture(field, 4, "nobody's", json!([]));
    assert_eq!(comments(&f), [None, None]);

    // typed in one go, one entry, and the field is not told its own text
    f.gesture(40, 5, "tracks_marked", json!([tracks[0].to_string()]));
    assert_eq!(shown(&f)["enabled"], json!(true));
    for (seq, text) in (6..).zip(["m", "mi", "mic\n2"]) {
        let told = f.gesture(field, seq, text, json!([]));
        let told = json!(told.effects).to_string();
        assert!(!told.contains("Comment: "), "{told}");
    }
    assert_eq!(comments(&f), [Some("mic\n2".into()), None]);
    assert_eq!(shown(&f)["value"], json!("mic\n2"));
    // left, what comes next is another
    f.gesture(field, 9, "focus", json!([0]));
    f.gesture(field, 10, "focus", json!([]));
    assert_eq!(comments(&f)[0].as_deref(), Some("focus"), "a text as any");
    f.gesture(39, 11, "undo", json!([]));
    assert_eq!(comments(&f), [Some("mic\n2".into()), None]);
    f.gesture(39, 12, "undo", json!([]));
    assert_eq!(comments(&f), [None, None]);
    assert_eq!(shown(&f)["value"], json!(""));

    // the field is of the track held, and of no two
    f.gesture(
        39,
        13,
        "comment_track",
        json!([{"track": tracks[1], "comment": "double"}]),
    );
    assert_eq!(comments(&f), [None, Some("double".into())]);
    let args = json!([{"tracks": [tracks[1]]}]);
    let told = json!(f.gesture(39, 14, "hold_tracks", args).effects).to_string();
    assert!(told.contains("double"), "{told}");
    let both: Vec<String> = tracks.iter().map(u64::to_string).collect();
    f.gesture(40, 15, "tracks_marked", json!(both));
    assert_eq!(shown(&f)["enabled"], json!(false));
    // a group is a track as any
    f.gesture(39, 17, "make_group", json!([{"tracks": tracks}]));
    let group = f.editor().multitrack().tracks[0].id.0;
    f.gesture(40, 18, "tracks_marked", json!([group.to_string()]));
    f.gesture(field, 19, "the drums", json!([]));
    assert_eq!(comments(&f)[0].as_deref(), Some("the drums"));
    f.gesture(39, 20, "undo", json!([]));
    f.gesture(39, 21, "undo", json!([]));
    f.gesture(39, 16, "comment_track", json!([{"track": tracks[1]}]));
    assert_eq!(comments(&f), [None, None]);
}

/// **A folder is a container, and its sum a switch**: made empty, filled
/// by a script, by the header's menu and by a drag, emptied, each one edit
/// undone whole; it has no strip until it sums, and its sum turned off
/// takes away the bus nothing else uses.
#[test]
fn a_folder_is_filled_emptied_and_summed_by_the_hand_and_by_a_script() {
    let mut f = Fixture::new();
    let measured = f.open("folders", 1);
    f.land(measured.run, Ok(()));
    f.windowed(true);
    let items = json!([{"source": 1, "seconds": 0.1}]);
    for seq in 1..=3 {
        f.drop(
            seq,
            "sources",
            items.clone(),
            json!({"at": 0.0, "track": null}),
        );
    }
    let tracks = |f: &Fixture| f.editor().multitrack().tracks.clone();
    let order = |f: &Fixture| tracks(f).iter().map(|t| t.id).collect::<Vec<_>>();
    let (a, b, c) = (tracks(&f)[0].id, tracks(&f)[1].id, tracks(&f)[2].id);

    // an empty folder, with nothing held: after every track, no strip
    f.gesture(39, 4, "make_folder", json!([{"name": "Drums"}]));
    let folder = tracks(&f)[3].clone();
    assert!(folder.is_folder() && folder.children.is_empty());
    assert!(!folder.has_strip());
    assert_eq!(f.editor().multitrack().buses.len(), 0);
    assert_eq!(
        f.editor().picture(40)["folder_sums"],
        json!([folder.id.0.to_string(), 0])
    );

    // a script puts the first two in it: they follow it
    f.gesture(
        39,
        5,
        "set_folder",
        json!([{"tracks": [a.0, b.0], "folder": folder.id.0}]),
    );
    assert_eq!(order(&f), vec![c, folder.id, a, b]);
    assert_eq!(tracks(&f)[1].children, vec![a, b]);
    // undone whole
    f.gesture(39, 6, "undo", json!([]));
    assert_eq!(order(&f), vec![a, b, c, folder.id]);
    f.gesture(39, 7, "redo", json!([]));
    assert_eq!(order(&f), vec![c, folder.id, a, b]);

    // the header's menu takes the second out
    f.gesture(40, 8, "set_folder", json!([b.0.to_string(), ""]));
    assert_eq!(tracks(&f)[1].children, vec![a]);
    assert_eq!(order(&f), vec![c, folder.id, a, b]);
    // and puts the third in
    f.gesture(
        40,
        9,
        "set_folder",
        json!([c.0.to_string(), folder.id.0.to_string()]),
    );
    assert_eq!(order(&f), vec![folder.id, a, c, b]);

    // a drag: the last row moved under the folder's header goes in
    let (last, first) = (b.0.to_string(), a.0.to_string());
    let answered = f.gesture(40, 10, "track_moved", json!([last, first, 0]));
    assert_eq!(tracks(&f)[0].children, vec![b, a, c]);
    // **and the window is told what it holds now**, which the hand did not
    // draw: the containment the drag made, so the group's row shows the
    // track as it lands rather than at the next answer that sends it
    let told = json!(answered.effects).to_string();
    assert!(told.contains("\"folders\":["), "{told}");
    // and one moved after the folder's last track, at the end, comes out
    f.gesture(40, 11, "track_moved", json!([last, "", 0]));
    assert_eq!(tracks(&f)[0].children, vec![a, c], "after its last track");
    // the last one too, let go under the stack or under the row below it
    f.gesture(40, 12, "track_moved", json!([c.0.to_string(), "", 0]));
    assert_eq!(tracks(&f)[0].children, vec![a], "and b is not taken in");
    assert_eq!(order(&f), vec![folder.id, a, b, c]);
    f.gesture(39, 13, "undo", json!([]));
    let refused = f.gesture(
        39,
        14,
        "set_folder",
        json!([{"tracks": [folder.id.0], "folder": a.0}]),
    );
    assert!(json!(refused.effects).to_string().contains("not a folder"));

    // the sum on: a bus of its own feeds it, its tracks go to it
    f.gesture(39, 13, "folder_sum", json!([{"track": folder.id.0}]));
    let summing = tracks(&f)[0].clone();
    assert!(summing.sums() && summing.has_strip());
    let bus = summing.feed.bus().expect("fed by a bus");
    assert_eq!(f.editor().multitrack().buses.len(), 1);
    let child = tracks(&f)[1].clone();
    let routed =
        clausters_document::multitrack::routing::output_of(&f.editor().multitrack(), &child);
    assert_eq!(routed, clausters_document::multitrack::Output::Bus(bus));
    // and off from the header's menu: no strip, no bus
    f.gesture(40, 14, "folder_sum", json!([folder.id.0.to_string()]));
    assert!(!tracks(&f)[0].has_strip());
    assert!(f.editor().multitrack().buses.is_empty());
    let refused = f.gesture(39, 15, "folder_sum", json!([{"track": a.0}]));
    assert!(json!(refused.effects).to_string().contains("not a folder"));

    // emptied, it is still a folder
    f.gesture(39, 16, "set_folder", json!([{"tracks": [a.0, b.0, c.0]}]));
    assert!(
        tracks(&f)
            .iter()
            .any(|t| t.id == folder.id && t.is_folder() && t.children.is_empty())
    );
}

/// **A strip is the same lines whatever its track holds**: its input, its
/// effects and its sends are an icon each and open one at a time over its
/// fader, by the hand and by a script, the window's state and no edit.
#[test]
fn a_strip_opens_a_section_over_its_fader() {
    let mut f = Fixture::new();
    let measured = f.open("sections", 1);
    f.land(measured.run, Ok(()));
    let ids = f.windowed(true);
    let items = json!([{"source": 1, "seconds": 0.1}]);
    for seq in [1, 2] {
        let at = json!({"at": 0.0, "track": null});
        f.drop(seq, "sources", items.clone(), at);
    }
    let a = f.editor().multitrack().tracks[0].id;
    let owner = json!({"track": a.0});
    f.gesture(39, 3, "toggle_panel:mixer", json!([]));
    let mixer = |f: &Fixture| {
        let window = f.editor().clone().window(40, 41);
        crate::panels::panel_in(&window, "mixer")
            .expect("the mixer")
            .clone()
    };
    let shown = |f: &Fixture, name: &str| find(&mixer(f), &|n| n["id"] == ids[name]).cloned();
    // a strip without what its icons and its cards hold: the lines it is
    fn lines(strip: &Value) -> Value {
        let mut strip = strip.clone();
        let mut open = vec![&mut strip];
        while let Some(node) = open.pop() {
            let Some(node) = node.as_object_mut() else {
                continue;
            };
            node.retain(|key, _| {
                ["type", "flow", "children", "h", "weight", "margin", "gap"].contains(&key.as_str())
            });
            let stack = node.get("flow") == Some(&json!("stack"));
            if let Some(Value::Array(children)) = node.get_mut("children") {
                if stack {
                    children.truncate(1);
                }
                open.extend(children);
            }
        }
        strip
    }
    let strip = |f: &Fixture, n: usize| {
        let mixer = mixer(f);
        let row = find(&mixer, &|n| n["children"][0]["w"] == "master_w").expect("the strips");
        // the master, then a line and a strip each
        row["children"][2 + 2 * n].clone()
    };
    let bare = lines(&strip(&f, 1));
    assert_eq!(shown(&f, "mx:0:icon_effects").unwrap()["opacity"], 0.5);

    // more effects and sends than a strip had room for: counted, and no taller
    for (k, def) in ["verb"; 9].iter().enumerate() {
        let insert = json!([{"owner": owner, "def": def, "name": format!("e{k}")}]);
        f.gesture(39, 10 + k as i64, "insert_effect", insert);
    }
    f.gesture(39, 20, "new_bus", json!([{"track": a.0, "name": "Reverb"}]));
    assert_eq!(lines(&strip(&f, 0)), bare);
    let icon = |f: &Fixture, of: &str| {
        let icon = shown(f, &format!("mx:0:icon_{of}")).expect("an icon");
        (
            icon["label"].as_str().unwrap().to_string(),
            icon["value"].clone(),
        )
    };
    assert_eq!(icon(&f, "effects"), ("9".into(), json!(0)));
    assert_eq!(icon(&f, "sends"), ("1".into(), json!(0)));
    assert!(shown(&f, "mx:0:e8").is_some(), "each has its slot");
    let feed = shown(&f, "mx:2:icon_input").unwrap();
    assert_eq!(
        (&feed["icon"], &feed["tip"]),
        (&json!("log-in"), &json!("Input: Reverb"))
    );
    // **each section has its color**, and its icon is ringed with it while
    // something is set there, its card open or not
    let ringed = |f: &Fixture, strip: usize, of: &str| {
        let icon = shown(f, &format!("mx:{strip}:icon_{of}")).unwrap();
        (icon["lit"].as_str().unwrap().to_string(), icon["ring"] == 1)
    };
    assert_eq!(ringed(&f, 0, "effects"), ("effects".into(), true));
    assert_eq!(ringed(&f, 0, "sends"), ("sends".into(), true));
    assert_eq!(ringed(&f, 1, "sends"), ("sends".into(), false));
    assert_eq!(ringed(&f, 0, "input"), ("accent".into(), false));
    assert_eq!(ringed(&f, 2, "input"), ("accent".into(), true));

    // **an icon pressed opens its card, another takes its place**, and its
    // `x` shows the fader again: a page each, corrected and never recomposed
    let page = |f: &Fixture| shown(f, "mx:0:pages").unwrap()["index"].clone();
    let count = f.editor().multitrack().clone();
    assert_eq!(page(&f), 0);
    let opened = f.gesture(ids["mx:0:icon_effects"], 30, "1", json!([1]));
    let told = json!(opened.effects);
    assert!(find(&told, &|n| n["index"] == 2).is_some(), "{told}");
    assert_eq!((page(&f), icon(&f, "effects").1), (json!(2), json!(1)));
    f.gesture(ids["mx:0:icon_sends"], 31, "1", json!([1]));
    assert_eq!((page(&f), icon(&f, "effects").1), (json!(3), json!(0)));
    f.gesture(ids["mx:0:icon_sends"], 32, "0", json!([0]));
    assert_eq!(page(&f), 0, "pressed again, it closes");
    f.gesture(ids["mx:0:icon_input"], 33, "1", json!([1]));
    f.click(ids["mx:0:close_input"], 34);
    assert_eq!(page(&f), 0);

    // the same by a script, the master's too, and what no strip has refused
    let section = |f: &mut Fixture, seq, args: Value| {
        json!(f.gesture(39, seq, "strip_section", json!([args])).effects).to_string()
    };
    section(
        &mut f,
        35,
        json!({"owner": owner.clone(), "section": "effects"}),
    );
    section(&mut f, 36, json!({"owner": "master", "section": "effects"}));
    assert_eq!(page(&f), 2);
    assert_eq!(shown(&f, "mx:m:pages").unwrap()["index"], 1);
    let refused = section(&mut f, 37, json!({"owner": "master", "section": "sends"}));
    assert!(refused.contains("no such section"), "{refused}");
    section(&mut f, 38, json!({"owner": "master"}));
    assert_eq!(shown(&f, "mx:m:pages").unwrap()["index"], 0);
    assert_eq!(*f.editor().multitrack(), count, "none of it an edit");

    // **the secondary button's menus**: an effect's, its section's, a send's
    f.gesture(ids["mx:0:e2"], 40, "menu", json!(["effect_bypass"]));
    let chain = |f: &Fixture| f.editor().multitrack().tracks[0].effects.clone();
    assert!(chain(&f)[2].bypass && !chain(&f)[1].bypass);
    f.gesture(ids["mx:0:e2"], 41, "menu", json!(["effect_remove"]));
    assert_eq!(chain(&f).len(), 8);
    assert_eq!(page(&f), 2, "the card stays open over an edit");
    f.gesture(ids["mx:0:menu_effects"], 42, "menu", json!(["fx_bypass"]));
    assert!(chain(&f).iter().all(|e| e.bypass));
    f.gesture(ids["mx:0:card_sends"], 43, "menu", json!(["send_to:0"]));
    let sends = |f: &Fixture| f.editor().multitrack().tracks[0].sends.len();
    assert_eq!(sends(&f), 2);
    f.gesture(ids["mx:0:menu_sends"], 44, "menu", json!(["sends_remove"]));
    assert_eq!(sends(&f), 0);
    // a track with boxes is fed by what it holds, and says it with nothing
    // else to choose; an empty one may be fed by a bus
    let feeds = |f: &mut Fixture, n: usize, seq| {
        let entry = json!(["input_to:1"]);
        let ran = f.gesture(ids[&format!("mx:{n}:menu_input")], seq, "menu", entry);
        json!(ran.effects).to_string()
    };
    let input = shown(&f, "mx:1:input").unwrap();
    assert_eq!(input["options"], json!(["Audio"]));
    assert_eq!(input["enabled"], false);
    feeds(&mut f, 1, 45);
    let held = f.editor().multitrack().tracks[1].feed.bus();
    assert_eq!(held, None, "an entry it does not list");
    f.gesture(39, 46, "add_track", json!([{"beside": a.0, "below": true}]));
    feeds(&mut f, 1, 47);
    let fed = f.editor().multitrack().tracks[1].feed.bus();
    let bus = f.editor().multitrack().buses[0].id;
    assert_eq!(fed, Some(bus));

    // **a group is fed by the tracks it sums**: its strip says so, and no
    // input takes the sum, and its strip, away
    let b = f.editor().multitrack().tracks[2].id;
    f.gesture(39, 50, "make_group", json!([{"tracks": [b.0]}]));
    let group = f
        .editor()
        .multitrack()
        .tracks
        .iter()
        .find(|t| t.sums())
        .cloned();
    let group = group.expect("a group");
    let refused = f.gesture(
        39,
        51,
        "set_input",
        json!([{"track": group.id.0, "bus": null}]),
    );
    let refused = json!(refused.effects).to_string();
    assert!(refused.contains("fed by the tracks it sums"), "{refused}");
    assert!(f.editor().multitrack().track(group.id).unwrap().sums());

    // an effect pressed is the chain shown with it chosen
    f.click(ids["mx:0:e5"], 48);
    assert!(f.editor().effects_panel());
}

/// **Links and the VCA, by the hand and by a script**: a link of two
/// tracks carries a fader moved on a strip by its offset, its edit link
/// holds the boxes over the same time, a toggle of its list stops a
/// shared attribute, a VCA is a track of its own that moves no fader, and a
/// quick link carries a mute without being stored, on through the link.
#[test]
fn links_and_a_vca_are_made_by_the_mixer_and_by_a_script() {
    use clausters_document::multitrack::MixLink;
    let mut f = Fixture::new();
    let measured = f.open("links", 1);
    f.land(measured.run, Ok(()));
    let ids = f.windowed(true);
    let items = json!([{"source": 1, "seconds": 0.1}]);
    f.drop(
        1,
        "sources",
        items.clone(),
        json!({"at": 0.0, "track": null}),
    );
    f.drop(
        2,
        "sources",
        items.clone(),
        json!({"at": 0.0, "track": null}),
    );
    f.drop(3, "sources", items, json!({"at": 0.0, "track": null}));
    let tracks = |f: &Fixture| f.editor().multitrack().tracks.clone();
    let (a, b, c) = (tracks(&f)[0].id, tracks(&f)[1].id, tracks(&f)[2].id);
    f.gesture(39, 4, "toggle_panel:mixer", json!([]));
    f.gesture(39, 4, "show_panel:links", json!([]));

    // a link of the first two, by a script; the second's fader at half
    f.gesture(
        39,
        5,
        "make_link",
        json!([{"tracks": [a.0, b.0], "name": "Drums"}]),
    );
    let group = f.editor().multitrack().links[0].clone();
    assert_eq!(group.members, vec![a, b]);
    assert_eq!(group.mix, MixLink::ALL.to_vec());
    let window = f.editor().clone().window(40, 41).to_string();
    assert!(window.contains(&format!(r#""id":{}"#, ids["mx:g0:gain"])));
    f.sets(&format!("track/{}/gain", b.0), 6, "0.5", json!([0.5]));
    let levels: Vec<f64> = tracks(&f).iter().map(|t| t.level).collect();
    assert_eq!(levels, [0.5, 0.5, 1.0], "the member moved with it");
    f.sets(&format!("track/{}/gain", a.0), 7, "0.25", json!([0.25]));
    assert_eq!(tracks(&f)[1].level, 0.25, "by the same ratio");
    f.import(json!({"verb": "undo"}));
    assert_eq!(tracks(&f)[1].level, 0.5, "one entry");

    // its edit link holds the second's box with the first's
    let box_of = |f: &Fixture, i: usize| tracks(f)[i].take_lanes[0].regions[0].id;
    let held = f.gesture(40, 8, "marked", json!([box_of(&f, 0).0.to_string()]));
    let told = format!(
        r#""selected":["{}","{}"]"#,
        box_of(&f, 0).0,
        box_of(&f, 1).0
    );
    assert!(
        json!(held.effects)
            .to_string()
            .replace("\\", "")
            .contains(&told),
        "{:?}",
        held.effects
    );

    // the gain toggle of its row off: a fader moves alone
    f.gesture(ids["mx:g0:gain"], 9, "0", json!([0]));
    assert!(
        !f.editor().multitrack().links[0]
            .mix
            .contains(&MixLink::Gain)
    );
    f.sets(&format!("track/{}/gain", a.0), 10, "1", json!([1.0]));
    assert_eq!(tracks(&f)[1].level, 0.5);

    // the same reverb on both: a control set on one is set on the other's,
    // in one entry, and a send's level carries by its ratio
    for (seq, t) in [(30, a), (31, b)] {
        f.gesture(
            39,
            seq,
            "insert_effect",
            json!([{"owner": {"track": t.0}, "def": "verb"}]),
        );
    }
    let room = |f: &Fixture, i: usize| tracks(f)[i].effects[0].values.get("room").copied();
    f.gesture(
        39,
        32,
        "set_effect",
        json!([{"owner": {"track": a.0}, "effect": 1, "control": "room", "value": 0.75}]),
    );
    assert_eq!(room(&f, 1), Some(0.75), "the member's reverb");
    f.import(json!({"verb": "undo"}));
    assert_eq!(
        (room(&f, 0), room(&f, 1)),
        (None, None),
        "one entry, both back"
    );
    // its height toggle on: the window's rows are told it
    f.gesture(ids["mx:g0:height"], 33, "1", json!([1]));
    assert!(
        f.editor().multitrack().links[0]
            .edit
            .contains(&clausters_document::multitrack::links::EditLink::Height)
    );
    assert_eq!(
        f.editor().picture(40)["heights"],
        json!([
            a.0.to_string(),
            group.id.0.to_string(),
            b.0.to_string(),
            group.id.0.to_string()
        ])
    );

    // a VCA over the third: a track of its own, the member's fader stays
    f.gesture(39, 11, "make_vca", json!([{"tracks": [c.0]}]));
    let multitrack = f.editor().multitrack().clone();
    let vca = multitrack.links[1].vca.expect("a VCA");
    assert_eq!(
        multitrack.track(vca).unwrap().name.as_deref(),
        Some("VCA 1")
    );
    let window = f.editor().clone().window(40, 41).to_string();
    assert!(window.contains(r#""VCA""#), "its strip");

    // a quick link over the first and the third carries a mute, unstored
    f.gesture(40, 12, "marked", json!([box_of(&f, 2).0.to_string()]));
    f.gesture(39, 13, "quick_link", json!([{"tracks": [a.0, c.0]}]));
    assert!(f.editor().quick_link().is_some());
    f.sets(&format!("track/{}/mute", c.0), 14, "1", json!([1]));
    let muted: Vec<bool> = tracks(&f).iter().map(|t| t.muted).collect();
    assert_eq!(
        &muted[..3],
        [true, true, true],
        "the quick link's carries it to the first, the link's to the second"
    );
    assert_eq!(
        f.editor().multitrack().links.len(),
        2,
        "the quick link is not stored"
    );

    f.gesture(39, 16, "remove_link", json!([{"link": group.id.0}]));
    assert_eq!(f.editor().multitrack().links.len(), 1);

    // **one press on a button is one link**: the host reports a press
    // five times (its value up and down, press, release, click)
    f.gesture(40, 17, "marked", json!([box_of(&f, 0).0.to_string()]));
    f.click(ids["mx:link"], 18);
    let links = f.editor().multitrack().links.clone();
    assert_eq!(links.len(), 2, "one link");
    assert_eq!(
        links[1].name.as_deref(),
        Some("Link 1"),
        "named by the first number free"
    );
    let before = tracks(&f).len();
    f.click(ids["mx:vca"], 19);
    assert_eq!(f.editor().multitrack().links.len(), 3, "one VCA");
    assert_eq!(tracks(&f).len(), before + 1, "a track of its own");
    // **a VCA removed takes its track**: nothing is left to scale
    f.click(ids["mx:g2:remove"], 20);
    assert_eq!(f.editor().multitrack().links.len(), 2, "one removed");
    assert_eq!(tracks(&f).len(), before, "its track with it");

    // **the tracks held by their headers are the link's**, before the
    // tracks of a box held
    f.gesture(
        40,
        21,
        "tracks_marked",
        json!([b.0.to_string(), c.0.to_string()]),
    );
    f.click(ids["mx:link"], 22);
    let links = f.editor().multitrack().links.clone();
    assert_eq!(
        links.last().unwrap().members,
        vec![b, c],
        "the headers' tracks"
    );
    f.gesture(40, 23, "tracks_marked", json!([]));
    f.click(ids["mx:link"], 24);
    let links = f.editor().multitrack().links.clone();
    // the boxes held: the first's and, by the quick link, the third's
    assert_eq!(
        links.last().unwrap().members,
        vec![a, c],
        "none: the boxes' tracks"
    );
}

impl Fixture {
    /// **A button pressed and let go on it**, reported as the host reports
    /// it: its value up, `"press"`, its value down, `"release"`, `"click"`.
    fn click(&mut self, widget: i32, seq: i64) {
        self.gesture(widget, seq, "1", json!([1]));
        self.gesture(widget, seq, "press", json!([]));
        self.gesture(widget, seq, "0", json!([0]));
        self.gesture(widget, seq, "release", json!([]));
        self.gesture(widget, seq, "click", json!([]));
    }

    /// A multitrack over one source, placed at the start: the region's id.
    fn one_region(&mut self, name: &str) -> u64 {
        let measured = self.open(name, 1);
        self.land(measured.run, Ok(()));
        let placed = self.import(json!({"verb":"place", "sources":[1], "at": 0.0}));
        assert!(matches!(placed.end, Some(Ok(_))), "{:?}", placed.end);
        let multitrack = self.editor().multitrack().clone();
        multitrack.regions().next().expect("placed").id.0
    }
}

/// **A render in place is one operation and one entry of the history**:
/// its score rendered into the multitrack's folder, reading the track as it
/// plays, and only once the file is written is the region there, over the
/// source it is; one undo takes it back.
#[test]
fn a_render_in_place_lands_once_its_file_is_written() {
    let mut f = Fixture::new();
    let region = f.one_region("in-place");
    let ran = f.import(json!({"verb":"render", "render": {
        "scope": {"kind": "regions", "regions": [region]},
        "tap": "clip", "destination": "in_place", "originals": "removed"}}));
    assert!(ran.end.is_none(), "the run ends when the file lands");
    let batch = ran.render.expect("the render is carried out");
    let [Step::Render(render)] = &batch.steps[..] else {
        panic!("{:?}", batch.steps)
    };
    assert!(render.path.ends_with(".w64"), "{}", render.path);
    assert!(render.path.starts_with(&*f.folder.to_string_lossy()));
    assert!(!render.peaks.is_empty(), "its peaks written with it");
    assert!(render.reads.iter().all(|r| r.placed.is_some()));
    assert_eq!(f.tracks()[0].1, [Some(SourceId(1))], "not yet");

    let landed = f.land(batch.run, Ok(()));
    let Some(Ok(answer)) = &landed.end else {
        panic!("{:?}", landed.end)
    };
    assert_eq!(answer["sources"], json!([2]));
    assert_eq!(f.tracks()[0].1, [Some(SourceId(2))]);
    let take = f.editor().take(SourceId(2)).cloned().expect("a take");
    assert_eq!(&*take.path, render.path.as_str());
    f.import(json!({"verb":"undo"}));
    assert_eq!(f.tracks()[0].1, [Some(SourceId(1))]);
}

/// **A group's row shows its sum or its minimap, and a sum measured is a
/// render the window draws**: no edit, its file in the working folder and no
/// source of the multitrack; an edit of what it was measured over takes it
/// off the row, the undo puts it back, and measuring again lets go of the
/// file before.
#[test]
fn a_group_shows_either_view_and_its_sum_measured() {
    let mut f = Fixture::new();
    let folder = f.folder.join("work").to_string_lossy().into_owned();
    let opened: Value = serde_json::from_str(&call_json(
        &mut f.editing,
        &json!({"verb":"openMultitrack", "key":"summed", "multitrack":{}, "workspace": folder})
            .to_string(),
    ))
    .unwrap();
    f.member = opened["member"].as_u64().unwrap() as u32;
    f.one_region("sum");
    f.windowed(true);
    let track = f.editor().multitrack().tracks[0].id;
    f.gesture(39, 1, "make_group", json!([{"tracks": [track.0]}]));
    let group = f.editor().multitrack().tracks[0].id;
    let said = |f: &Fixture, name: &str| f.editor().picture(40)[name].clone();
    assert_eq!(said(&f, "summed"), json!(group.0.to_string()));

    // the two views, from the header's menu and from a script
    let (version, sources) = (f.editing.version, f.editor().known_sources());
    f.gesture(40, 2, "folder_view", json!([group.0.to_string()]));
    assert_eq!(said(&f, "summed"), json!(""));
    let to = json!([{"track": group.0, "view": "sum"}]);
    f.gesture(39, 3, "folder_view", to);
    assert_eq!(f.editor().summed(), [group]);
    let refused = f.gesture(39, 4, "folder_view", json!([{"track": track.0}]));
    let refused = json!(refused.effects).to_string();
    assert!(refused.contains("not a folder"), "{refused}");

    f.gesture(
        39,
        6,
        "folder_view",
        json!([{"track": group.0, "view": "minimap"}]),
    );
    let measure = json!({"verb": "measure_sum", "track": group.0});
    let ran = f.import(measure.clone());
    let batch = ran.render.expect("a render");
    let [Step::Render(render)] = &batch.steps[..] else {
        panic!("{:?}", batch.steps)
    };
    assert!(render.path.starts_with(&folder), "{}", render.path);
    for file in [&render.path, &render.peaks] {
        let to = std::path::Path::new(file).parent().unwrap();
        assert!(to.is_dir(), "a folder to write {file} in");
    }
    assert_eq!(said(&f, "sums"), json!([]), "not yet");
    let landed = f.land(batch.run, Ok(()));
    assert!(matches!(landed.end, Some(Ok(_))), "{:?}", landed.end);
    assert_eq!(f.editing.version, version, "no edit");
    assert_eq!(f.editor().known_sources(), sources, "and no source");
    assert_eq!(f.editor().measured(), [group]);
    assert_eq!(f.editor().summed(), [group], "its row shows it");
    let sums = said(&f, "sums");
    assert_eq!(sums[0], json!(group.0.to_string()));
    let list = said(&f, "lists")[sums[1].to_string()].to_string();
    assert!(list.contains(&render.path), "{list}");

    // an edit of what reaches it, and one that does not
    f.gesture(
        39,
        5,
        "rename_track",
        json!([{"track": track.0, "name": "a"}]),
    );
    assert_eq!(f.editor().measured(), [group]);
    let mut tracks = f.editor().multitrack().tracks.clone();
    tracks[1].level = 0.25;
    f.editor().multitrack().tracks = tracks;
    assert!(f.editor().measured().is_empty());
    assert_eq!(said(&f, "sums"), json!([]));
    f.editor().multitrack().tracks[1].level = 1.0;
    assert_eq!(f.editor().measured(), [group], "as it was measured");

    let again = f.import(measure).render.expect("again");
    let [Step::Render(second)] = &again.steps[..] else {
        panic!()
    };
    assert_ne!(second.path, render.path, "a file of its own");
    assert!(f.editor().measured().is_empty(), "the one before let go");
    f.land(again.run, Ok(()));

    // a box of notes sounds in it, so an edit of its sequence takes it off
    let note = json!({"midinote": 60, "sustain": 1.0});
    let sequence = std::sync::Arc::new(std::sync::Mutex::new(
        clausters_document::EventSequence::new(vec![clausters_document::events::Event::new(
            0.0, note,
        )]),
    ));
    f.editing
        .bind_sequence(f.member, SourceId(9), sequence.clone());
    let mut tracks = f.editor().multitrack().tracks.clone();
    let mut notes = tracks[1].take_lanes[0].regions[0].clone();
    notes.id = clausters_document::NodeId(900);
    if let clausters_document::multitrack::Content::Window { window, .. } = &mut notes.content {
        window.source.source = SourceId(9);
    }
    tracks[1].take_lanes[0].regions.push(notes);
    f.editor().multitrack().tracks = tracks;
    let batch = f
        .import(json!({"verb": "measure_sum", "track": group.0}))
        .render
        .expect("with the notes");
    f.land(batch.run, Ok(()));
    assert_eq!(f.editor().measured(), [group]);
    let told = |f: &mut Fixture| {
        let answer = f.editor().sequence_moved(&sequence, 7);
        serde_json::to_value(answer.expect("a box shows it")).unwrap()
    };
    assert!(!told(&mut f).to_string().contains(r#""sums":[]"#));
    sequence.lock().unwrap().events[0].at = clausters_document::timebase::Beat(0.25);
    assert!(f.editor().measured().is_empty());
    assert!(
        told(&mut f).to_string().contains(r#""sums":[]"#),
        "its row is told"
    );
}

/// A render whose file fails to be written leaves the multitrack as it was
/// and says why.
#[test]
fn a_render_that_fails_lands_nothing() {
    let mut f = Fixture::new();
    let region = f.one_region("failed");
    let ran = f.import(json!({"verb":"render", "render": {
        "scope": {"kind": "regions", "regions": [region]},
        "tap": "clip", "destination": "in_place", "originals": "removed"}}));
    let batch = ran.render.expect("carried out");
    let landed = f.land(batch.run, Err("the disk is full".into()));
    assert!(matches!(landed.end, Some(Err(_))), "{:?}", landed.end);
    assert_eq!(f.tracks()[0].1, [Some(SourceId(1))]);
    assert!(f.editor().take(SourceId(2)).is_none());
}

/// **A mixdown writes where it is asked** and leaves the multitrack alone:
/// no source, no entry of the history.
#[test]
fn a_mixdown_writes_a_file_and_edits_nothing() {
    let mut f = Fixture::new();
    f.one_region("mixdown");
    let to = f.folder.join("mix.wav").to_string_lossy().into_owned();
    let ran = f.import(json!({"verb":"render", "render": {
        "scope": {"kind": "session"}, "tap": "master",
        "destination": "file", "originals": "kept"},
        "path": to, "format": "int24"}));
    let batch = ran.render.expect("carried out");
    let [Step::Render(render)] = &batch.steps[..] else {
        panic!()
    };
    assert_eq!(
        (render.path.as_str(), render.format.as_str()),
        (to.as_str(), "int24")
    );
    let version = f.editing.version;
    let landed = f.land(batch.run, Ok(()));
    let Some(Ok(answer)) = &landed.end else {
        panic!("{:?}", landed.end)
    };
    assert_eq!(answer["files"], json!([to]));
    assert_eq!(answer["sources"], json!([]));
    assert_eq!(f.editing.version, version, "nothing edited");
}

/// **A freeze plays the track from its render, and an unfreeze puts its
/// regions back at once**: nothing to write.
#[test]
fn a_frozen_track_unfreezes_at_once() {
    let mut f = Fixture::new();
    f.one_region("frozen");
    f.windowed(true);
    f.gesture(39, 1, "toggle_panel:mixer", json!([]));
    f.gesture(39, 2, "toggle_panel:effects", json!([]));
    // its strip and its chain say so, its header by the window's `frozen`
    let said = |f: &Fixture| {
        let window = f.editor().clone().window(40, 41).to_string();
        ["Effects: the track is frozen", "The track is frozen"].map(|text| window.contains(text))
    };
    let track = f.editor().multitrack().tracks[0].id;
    f.gesture(
        39,
        3,
        "show_effects",
        json!([{"owner": {"track": track.0}}]),
    );
    let track = track.0;
    assert_eq!(said(&f), [false, false]);
    let ran = f.import(json!({"verb":"freeze", "track": track}));
    let batch = ran.render.expect("its render");
    let landed = f.land(batch.run, Ok(()));
    assert!(f.editor().multitrack().tracks[0].frozen.is_some());
    assert_eq!(said(&f), [true, true]);
    assert!(
        landed.effects.iter().any(|e| e["kind"] == "publish"),
        "the window says it once it has landed: {:?}",
        landed.effects
    );
    let ran = f.import(json!({"verb":"unfreeze", "track": track}));
    assert_eq!(said(&f), [false, false]);
    assert!(ran.render.is_none(), "nothing is written");
    assert!(matches!(ran.end, Some(Ok(_))), "{:?}", ran.end);
    assert!(f.editor().multitrack().tracks[0].frozen.is_none());
    f.import(json!({"verb":"undo"}));
    assert!(f.editor().multitrack().tracks[0].frozen.is_some());
}

/// **A multitrack's work is called off from its window**: what the panel's
/// button and Escape send reaches whoever carries the work out, though every
/// edit is refused meanwhile, and the freeze that stops leaves the track as it
/// was.
#[test]
fn a_freeze_is_called_off_while_it_is_written() {
    let mut f = Fixture::new();
    f.one_region("let go");
    f.windowed(true);
    let before = f.editor().multitrack().clone();
    let track = before.tracks[0].id.0;
    let ran = f.import(json!({"verb":"freeze", "track": track}));
    let batch = ran.render.expect("its render");
    let ran = f.gesture(39, 1, "call_off", json!([]));
    assert_eq!(f.disk.called_off, 1);
    assert!(!json!(ran.effects).to_string().contains("pending work"));
    let landed = f.land(batch.run, Err("called off".into()));
    assert!(matches!(landed.end, Some(Err(_))), "{:?}", landed.end);
    assert_eq!(*f.editor().multitrack(), before);
}

/// **What an undo does not take back is no change**: a freeze landed and
/// undone leaves its render among the sources and the file as it was saved,
/// while a file put in the list of sources alone is work to save.
#[test]
fn a_freeze_undone_leaves_nothing_to_save() {
    let mut f = Fixture::new();
    f.one_region("star");
    let saved = f.editor().document_snapshot();
    if let Some(Member::Multitrack(editor)) = f.editing.member_mut(f.member) {
        editor.set_checkpoint(Some(saved));
    }
    let track = f.editor().multitrack().tracks[0].id.0;
    let ran = f.import(json!({"verb":"freeze", "track": track}));
    f.land(ran.render.expect("its render").run, Ok(()));
    assert!(f.editor().unsaved_contents());
    f.import(json!({"verb":"undo"}));
    assert!(!f.editor().unsaved_contents(), "undone");
    let ran = f.import(json!({"verb":"import", "kind":"audio",
        "paths":["/music/pad.wav"], "place": false}));
    let mut measure = ran.render;
    while let Some(next) = measure {
        measure = f.land(next.run, Ok(())).render;
    }
    assert!(f.editor().unsaved_contents(), "listed by a hand");
}

/// **A process over a def the engine does not hold is refused** before
/// anything is written: the render would leave it out.
#[test]
fn a_process_over_an_unknown_def_is_refused() {
    let mut f = Fixture::new();
    let region = f.one_region("unknown");
    let ran = f.import(json!({"verb":"process", "region": region,
        "processes": [{"id": 1, "def": "nobody.has"}]}));
    assert!(ran.render.is_none());
    let Some(Err(raised)) = &ran.end else {
        panic!("{:?}", ran.end)
    };
    assert!(
        raised.message.contains("no def of that name"),
        "{}",
        raised.message
    );
}

/// **File > Export > Mixdown... asks its axes, then where**: the form
/// opens over a mixdown's, its answer asks for the file, and the file
/// chosen is what the render writes.
#[test]
fn a_mixdown_from_the_menu_asks_its_axes_then_its_file() {
    let mut f = Fixture::new();
    f.one_region("menu-mixdown");
    let ids = f.windowed(true);
    let opened = |ran: &Ran, id: i32| {
        ran.effects.iter().any(|effect| {
            effect["kind"] == "echo"
                && effect["answer"]
                    .to_string()
                    .contains(&format!(r#""widget":{id}"#))
        })
    };
    let shown = f.gesture(39, 1, "mixdown", json!([]));
    assert!(opened(&shown, ids["render"]), "{shown:?}");
    let asked = f.gesture(ids["render:ok"], 2, "click", json!([]));
    assert!(asked.render.is_none(), "nothing rendered before the file");
    assert!(opened(&asked, ids["render_file"]), "{asked:?}");
    let to = f.folder.join("mix.wav").to_string_lossy().into_owned();
    let chosen = f.gesture(ids["render_file"], 3, "chosen", json!(["WAV", to]));
    let batch = chosen.render.expect("the render is carried out");
    let [Step::Render(render)] = &batch.steps[..] else {
        panic!("{:?}", batch.steps)
    };
    assert_eq!(render.path, to);
    assert_eq!(render.format, "float");
}

/// **File > Export > Stems... is of every track as it opens, and never
/// writes over a file without asking**: with nothing held it takes in
/// everything; a folder that holds one of its names is asked about, another
/// folder keeps it; and one a source is read from is refused, whoever asks.
#[test]
fn stems_ask_before_they_replace_and_never_write_over_a_source() {
    let mut f = Fixture::new();
    f.one_region("menu-stems");
    let ids = f.windowed(true);
    let up = |ran: &Ran, id: i32| {
        let answers = ran.effects.iter().map(|e| &e["answer"]["corrections"]);
        answers
            .filter_map(Value::as_array)
            .flatten()
            .any(|c| c["widget"] == id && c["props"]["open"] == 1)
    };
    let named = |f: &mut Fixture, name: &str| {
        let mut tracks = f.editor().multitrack().tracks.clone();
        tracks[0].name = Some(name.into());
        edit(f, json!({"intent": "settracks", "tracks": tracks}));
    };
    named(&mut f, "drums");
    let folder = f.folder.join("st");
    std::fs::create_dir(&folder).unwrap();
    std::fs::write(folder.join("drums.wav"), "kept").unwrap();
    let into = json!(["", folder.to_string_lossy()]);

    f.gesture(39, 1, "stems", json!([]));
    let form = f.gesture(ids["render:ok"], 2, "click", json!([]));
    assert!(up(&form, ids["render_folder"]), "{form:?}");
    let asked = f.gesture(ids["render_folder"], 3, "chosen", into.clone());
    assert!(asked.render.is_none(), "nothing written before the answer");
    assert!(up(&asked, ids["render_over"]), "{asked:?}");
    assert!(json!(asked.effects).to_string().contains("drums.wav"));
    let other = f.gesture(ids["render_over:discard"], 4, "click", json!([]));
    assert!(other.render.is_none() && up(&other, ids["render_folder"]));
    f.gesture(ids["render_folder"], 5, "chosen", into.clone());
    let batch = f
        .gesture(ids["render_over:ok"], 6, "click", json!([]))
        .render
        .expect("carried out");
    let [Step::Render(render)] = &batch.steps[..] else {
        panic!("{:?}", batch.steps)
    };
    assert_eq!(render.path, folder.join("drums.wav").to_string_lossy());
    f.land(batch.run, Ok(()));

    // the folder the take is read from, the track named as its file
    let take = std::path::PathBuf::from(&*f.editor().take(SourceId(1)).unwrap().path);
    named(&mut f, &take.file_stem().unwrap().to_string_lossy());
    let beside = take.parent().unwrap().to_string_lossy().into_owned();
    f.gesture(39, 7, "stems", json!([]));
    f.gesture(ids["render:ok"], 8, "click", json!([]));
    let refused = f.gesture(ids["render_folder"], 9, "chosen", json!(["", beside]));
    assert!(refused.render.is_none());
    assert!(json!(refused.effects).to_string().contains("plays"));
    for (destination, path) in [
        ("file_per_track", beside),
        ("file", take.to_string_lossy().into()),
    ] {
        let ran = f.import(json!({"verb": "render", "render": {
            "scope": {"kind": "session"}, "tap": "master",
            "destination": destination, "originals": "kept"}, "path": path}));
        assert!(ran.render.is_none());
        assert!(matches!(ran.end, Some(Err(_))), "{destination}");
    }
}

/// **A render a depth of integers cuts says so**, and by how much, once its
/// file is written; one of floats cuts nothing and says what it wrote.
#[test]
fn a_render_says_what_its_depth_cut() {
    let mut f = Fixture::new();
    let work = f.folder.to_string_lossy().into_owned();
    let opened: Value = serde_json::from_str(&call_json(
        &mut f.editing,
        &json!({"verb":"openMultitrack", "key":"cut", "multitrack":{}, "workspace": work})
            .to_string(),
    ))
    .unwrap();
    f.member = opened["member"].as_u64().unwrap() as u32;
    f.one_region("cut");
    for (format, cut) in [("int16", true), ("float", false)] {
        let to = f.folder.join("loud.wav").to_string_lossy().into_owned();
        let ran = f.import(json!({"verb": "render", "render": {
            "scope": {"kind": "session"}, "tap": "master",
            "destination": "file", "originals": "kept"}, "path": to, "format": format}));
        let batch = ran.render.expect("the render is carried out");
        let [Step::Render(render)] = &batch.steps[..] else {
            panic!("{:?}", batch.steps)
        };
        assert_eq!(!render.statistics.is_empty(), cut, "{format}");
        if cut {
            let mut loud = clausters_core::analysis::statistics::Statistics::new(1, 48_000.0);
            loud.push(&[0.5, -2.0]);
            loud.finish().write(&render.statistics).unwrap();
        }
        let measured = render.statistics.clone();
        let landed = f.land(batch.run, Ok(()));
        let said = json!(landed.effects).to_string();
        assert!(said.contains("loud.wav rendered"), "{said}");
        assert_eq!(said.contains("(by 6.0 dB) was cut"), cut, "{said}");
        assert_eq!(f.disk.deleted.contains(&measured), cut);
    }
}

/// **A render's file is rounded with the dither asked for**, and one of a
/// depth that takes none is refused.
#[test]
fn a_render_to_16_bits_takes_a_dither() {
    use clausters_core::dsp::dither::Dither;
    let mut f = Fixture::new();
    let work = f.folder.to_string_lossy().into_owned();
    let opened: Value = serde_json::from_str(&call_json(
        &mut f.editing,
        &json!({"verb":"openMultitrack", "key":"cut", "multitrack":{}, "workspace": work})
            .to_string(),
    ))
    .unwrap();
    f.member = opened["member"].as_u64().unwrap() as u32;
    f.one_region("dithered");
    let to = f.folder.join("cd.wav").to_string_lossy().into_owned();
    let asked = |format: &str| {
        json!({"verb": "render", "render": {
            "scope": {"kind": "session"}, "tap": "master",
            "destination": "file", "originals": "kept"},
            "path": to, "format": format, "dither": "shaped"})
    };
    let refused = f.import(asked("int24"));
    assert!(refused.render.is_none());
    assert!(matches!(refused.end, Some(Err(_))));
    let ran = f.import(asked("int16"));
    let batch = ran.render.expect("the render is carried out");
    let [Step::Render(render)] = &batch.steps[..] else {
        panic!("{:?}", batch.steps)
    };
    assert_eq!(render.dither, Dither::Shaped);
}

/// **A render to files is asked every format a file is written in**, and
/// writes it: the kind of file, the rate, the depth and the dither. They are
/// disabled where nothing is written to a file.
#[test]
fn a_render_to_files_is_written_in_the_format_asked() {
    use clausters_core::dsp::dither::Dither;
    let mut f = Fixture::at_rate(48_000.0);
    f.one_region("format");
    let ids = f.windowed(true);
    let shown = |ran: &Ran, name: &str, prop: &str| {
        let id = ids[name];
        let answers = ran.effects.iter().map(|e| &e["answer"]["corrections"]);
        let all: Vec<&Value> = answers.filter_map(Value::as_array).flatten().collect();
        let last = all.iter().rev().find(|c| c["widget"] == id);
        last.map(|c| c["props"][prop].clone())
    };
    let form = f.gesture(39, 1, "stems", json!([]));
    assert_eq!(shown(&form, "render:rate", "value"), Some(json!("48000")));
    assert_eq!(shown(&form, "render:dither", "enabled"), Some(json!(false)));
    f.gesture(ids["render:format"], 2, "4", json!([4]));
    // in place, there is no file to ask a format of
    let placed = f.gesture(ids["render:destination"], 3, "3", json!([3]));
    let files = f.gesture(ids["render:destination"], 4, "1", json!([1]));
    for name in ["container", "rate", "format", "dither"] {
        let name = format!("render:{name}");
        assert_eq!(
            shown(&placed, &name, "enabled"),
            Some(json!(false)),
            "{name}"
        );
        assert_eq!(shown(&files, &name, "enabled"), Some(json!(true)), "{name}");
    }
    f.gesture(ids["render:container"], 5, "1", json!([1]));
    f.gesture(ids["render:dither"], 6, "2", json!([2]));
    f.gesture(ids["render:rate"], 7, "fast", json!([]));
    let refused = f.gesture(ids["render:ok"], 8, "click", json!([]));
    assert!(json!(refused.effects).to_string().contains("whole number"));
    f.gesture(ids["render:rate"], 9, "44100", json!([]));
    f.gesture(ids["render:ok"], 10, "click", json!([]));
    let into = json!(["", f.folder.to_string_lossy()]);
    let batch = f
        .gesture(ids["render_folder"], 11, "chosen", into)
        .render
        .expect("carried out");
    let [Step::Render(render)] = &batch.steps[..] else {
        panic!("{:?}", batch.steps)
    };
    assert!(render.path.ends_with(".w64"), "{}", render.path);
    assert_eq!((render.rate, render.to_rate), (48_000.0, Some(44_100.0)));
    assert_eq!((&*render.format, render.dither), ("int16", Dither::Shaped));
    f.land(batch.run, Ok(()));

    // one file is saved in a dialog that starts at the kind chosen
    f.gesture(39, 12, "mixdown", json!([]));
    f.gesture(ids["render:container"], 13, "2", json!([2]));
    let asked = f.gesture(ids["render:ok"], 14, "click", json!([]));
    let kinds = shown(&asked, "render_file", "kinds").expect("its dialog");
    assert_eq!(kinds[0][0], "RF64");
    assert_eq!(kinds.as_array().map(Vec::len), Some(3));
}

/// **What lands on the multitrack takes no format of a file**: a script that
/// asks for one is refused, and so is a kind or a depth no file is of.
#[test]
fn a_render_refuses_a_format_it_does_not_write() {
    let mut f = Fixture::at_rate(48_000.0);
    f.one_region("refused-format");
    let folder = f.folder.to_string_lossy().into_owned();
    for (destination, asked) in [
        ("new_track", json!({"sample_rate": 44_100})),
        ("new_track", json!({"format": "int16"})),
        (
            "file_per_track",
            json!({"path": folder, "container": "mp3"}),
        ),
        ("file_per_track", json!({"path": folder, "format": "int12"})),
        (
            "file_per_track",
            json!({"path": folder, "sample_rate": 0.5}),
        ),
    ] {
        let mut request = json!({"verb": "render", "render": {
            "scope": {"kind": "session"}, "tap": "master",
            "destination": destination, "originals": "kept"}});
        let held = request.as_object_mut().unwrap();
        held.extend(asked.as_object().unwrap().clone());
        let ran = f.import(request);
        assert!(ran.render.is_none(), "{asked}");
        assert!(matches!(ran.end, Some(Err(_))), "{asked}");
    }
}

/// **A render that cannot be leaves its form up**, saying why: what was
/// chosen in it is there to be corrected.
#[test]
fn a_refused_render_leaves_its_form_up() {
    let mut f = Fixture::new();
    f.one_region("refused-form");
    let ids = f.windowed(true);
    f.gesture(39, 1, "render", json!([]));
    // the time range, with none selected
    f.gesture(ids["render:scope"], 2, "1", json!([1]));
    let refused = f.gesture(ids["render:ok"], 3, "click", json!([]));
    let said = json!(refused.effects).to_string();
    assert!(said.contains("no time range is selected"), "{said}");
    let down = format!(r#"{{"props":{{"open":0}},"widget":{}}}"#, ids["render"]);
    assert!(!said.contains(&down), "{said}");
}

/// **A track's menu's Freeze freezes it, and Unfreeze unfreezes it at
/// once**, and the window is told which tracks are frozen; a group's
/// freezes the tracks it holds.
#[test]
fn the_menu_freezes_and_unfreezes_a_track_and_a_group() {
    let mut f = Fixture::new();
    f.one_region("menu-freeze");
    f.windowed(true);
    let track = f.editor().multitrack().tracks[0].id.0;
    let pressed = f.gesture(40, 1, "freeze", json!([track.to_string()]));
    let batch = pressed.render.expect("its render");
    let landed = f.land(batch.run, Ok(()));
    assert!(matches!(landed.end, Some(Ok(_))), "{:?}", landed.end);
    assert!(f.editor().multitrack().tracks[0].frozen.is_some());
    let props = clausters_editing::multitrack::frozen(&f.editor().multitrack());
    assert_eq!(props, track.to_string());
    let refused = f.gesture(40, 2, "freeze", json!([track.to_string()]));
    assert!(refused.render.is_none(), "frozen already");
    let again = f.gesture(40, 3, "unfreeze", json!([track.to_string()]));
    assert!(again.render.is_none(), "an unfreeze writes nothing");
    assert!(f.editor().multitrack().tracks[0].frozen.is_none());

    // a group's freezes what it holds, and its unfreeze unfreezes it
    f.gesture(39, 4, "make_group", json!([{"tracks": [track]}]));
    let group = f.editor().multitrack().tracks[0].id.0;
    let pressed = f.gesture(40, 5, "freeze", json!([group.to_string()]));
    let batch = pressed.render.expect("its render");
    f.land(batch.run, Ok(()));
    let frozen = |f: &Fixture| {
        f.editor()
            .multitrack()
            .track(clausters_document::NodeId(track))
            .is_some_and(|t| t.frozen.is_some())
    };
    assert!(frozen(&f), "the track the group holds");
    f.gesture(40, 6, "unfreeze", json!([group.to_string()]));
    assert!(!frozen(&f));
    // several at once, a group beside what it holds: each track once
    let several = json!([group.to_string(), track.to_string()]);
    let pressed = f.gesture(40, 7, "freeze", several.clone());
    let batch = pressed.render.expect("its render");
    f.land(batch.run, Ok(()));
    assert!(frozen(&f));
    f.gesture(40, 8, "unfreeze", several);
    assert!(!frozen(&f));
}

/// **A box held, glued**: Edit > Glue renders it where it is, in place of
/// it, without asking.
#[test]
fn a_glue_of_the_boxes_held_asks_nothing() {
    let mut f = Fixture::new();
    let region = f.one_region("glue");
    f.windowed(true);
    f.gesture(40, 1, "marked", json!([region.to_string()]));
    let glued = f.gesture(39, 2, "glue", json!([]));
    let batch = glued.render.expect("its render");
    f.land(batch.run, Ok(()));
    assert_eq!(f.tracks()[0].1, [Some(SourceId(2))]);
}

/// **A join over a box read backwards renders it first** *(2026-12-11, the
/// user)*: the box is rendered as it reads, and only once its file is
/// written does the join land, one entry of the history, its source made of
/// the other box's span and the render; one undo puts both boxes back.
#[test]
fn a_join_over_a_box_read_backwards_lands_once_its_render_is_written() {
    let mut f = Fixture::at_rate(48_000.0);
    let head = f.one_region("join-backwards");
    let tail = 1_000;
    edit(
        &mut f,
        json!({"intent": "splitregion", "region": head, "at": 64.0 / 48_000.0,
               "left": head, "right": tail}),
    );
    f.windowed(true);
    f.gesture(40, 1, "marked", json!([tail.to_string()]));
    f.gesture(39, 2, "reverse", json!([]));
    assert!(f.editor().multitrack().regions().any(|r| r.reverse));

    let joined = f.gesture(40, 3, "join", json!([head.to_string(), tail.to_string()]));
    let batch = joined.render.expect("the backwards box rendered first");
    let [Step::Render(render)] = &batch.steps[..] else {
        panic!("{:?}", batch.steps)
    };
    assert!(render.path.starts_with(&*f.folder.to_string_lossy()));
    assert_eq!(f.tracks()[0].1.len(), 2, "not joined yet");

    let landed = f.land(batch.run, Ok(()));
    assert!(matches!(landed.end, Some(Ok(_))), "{:?}", landed.end);
    let [Some(join)] = f.tracks()[0].1[..] else {
        panic!("one box: {:?}", f.tracks())
    };
    let parts = f
        .editor()
        .segments_of(join)
        .expect("a join the window knows");
    let spans: Vec<_> = parts
        .iter()
        .map(|p| (p.source.source, p.source.range.map(|r| (r.start, r.end))))
        .collect();
    assert_eq!(
        spans,
        [(SourceId(1), Some((0, 64))), (SourceId(2), Some((0, 64)))],
        "the head's span of the take, then the tail's render"
    );
    let region = f.editor().multitrack().regions().next().cloned().unwrap();
    assert!(!region.reverse, "the join reads forwards");

    f.import(json!({"verb":"undo"}));
    assert_eq!(f.tracks()[0].1, [Some(SourceId(1)), Some(SourceId(1))]);
    f.import(json!({"verb":"redo"}));
    assert_eq!(f.tracks()[0].1, [Some(join)]);
}

/// **A box's processes are a chain the effects' verbs edit**, and an edit
/// of it is a render over what the box read before: one over a def the
/// engine does not hold is refused before anything is written.
#[test]
fn a_process_inserted_as_an_effect_is_a_render() {
    let mut f = Fixture::new();
    let region = f.one_region("chain");
    f.windowed(true);
    let ran = f.gesture(
        39,
        1,
        "insert_effect",
        json!([{"owner": {"processes": region}, "def": "nobody.has"}]),
    );
    assert!(ran.render.is_none());
    let said = ran
        .effects
        .iter()
        .any(|e| e["kind"] == "say" && e["reason"].to_string().contains("no def of that name"));
    assert!(said, "{:?}", ran.effects);
}

/// One edit of the multitrack, as a script's handle applies it.
fn edit(f: &mut Fixture, intent: Value) -> Ran {
    let edited = f.editing.start(
        f.member,
        &json!({"verb": "handle", "label": "edit", "call": {"verb": "apply", "intent": intent}}),
        None,
        &mut f.disk,
        &mut f.ids,
    );
    assert!(matches!(edited.end, Some(Ok(_))), "{:?}", edited.end);
    edited
}

/// **The timeline's verbs, by a script**: a track's timebase and automation
/// mode, a snapshot taken and recalled, a section added, copied and
/// deleted, a trim added and coalesced, a curve region made and copied,
/// and lanes exploded and collapsed; each one entry of the history.
#[test]
fn the_timeline_s_verbs_edit_the_multitrack_by_a_script() {
    use clausters_document::multitrack::{AutomationMode, Timebase};
    let mut f = Fixture::new();
    let measured = f.open("timeline", 1);
    f.land(measured.run, Ok(()));
    f.windowed(true);
    let items = json!([{"source": 1, "seconds": 0.1}]);
    f.drop(1, "sources", items, json!({"at": 0.0, "track": null}));
    let mt = |f: &Fixture| f.editor().multitrack().clone();
    let track = mt(&f).tracks[0].id;
    let t = json!({"tracks": [track.0]});

    f.gesture(39, 2, "track_timebase_beats", json!([t.clone()]));
    assert_eq!(mt(&f).tracks[0].timebase, Some(Timebase::Beats));
    f.gesture(39, 3, "automation_latch", json!([t.clone()]));
    assert_eq!(
        mt(&f).tracks[0].automation_mode,
        Some(AutomationMode::Latch)
    );
    f.gesture(
        39,
        4,
        "record_inputs",
        json!([{"track": track.0, "inputs": [2, 3]}]),
    );
    assert_eq!(mt(&f).tracks[0].record_inputs, vec![2, 3]);

    // a snapshot of the fader at half, recalled after it moved
    let mut tracks = mt(&f).tracks;
    tracks[0].level = 0.5;
    edit(&mut f, json!({"intent": "settracks", "tracks": tracks}));
    f.gesture(39, 5, "take_snapshot", json!([{"name": "verse"}]));
    let shot = mt(&f).snapshots[0].id;
    let mut tracks = mt(&f).tracks;
    tracks[0].level = 1.0;
    edit(&mut f, json!({"intent": "settracks", "tracks": tracks}));
    f.gesture(
        39,
        6,
        "recall_snapshot",
        json!([{"snapshot": shot.0, "attributes": ["level"]}]),
    );
    assert_eq!(mt(&f).tracks[0].level, 0.5);
    f.import(json!({"verb": "undo"}));
    assert_eq!(mt(&f).tracks[0].level, 1.0, "one entry");

    // a section over the box, copied after it, then deleted
    f.gesture(
        39,
        7,
        "add_section",
        json!([{"start": 0.0, "end": 0.1, "name": "a"}]),
    );
    let section = mt(&f).sections[0].id;
    f.gesture(
        39,
        8,
        "copy_section",
        json!([{"section": section.0, "to": 0.5}]),
    );
    assert_eq!(mt(&f).tracks[0].take_lanes[0].regions.len(), 2);
    assert_eq!(mt(&f).sections.len(), 2);
    f.import(json!({"verb": "undo"}));
    assert_eq!(mt(&f).tracks[0].take_lanes[0].regions.len(), 1, "one entry");

    // a trim over a gain curve, coalesced
    let mut tracks = mt(&f).tracks;
    let mut curve = clausters_document::multitrack::Automation::new(
        clausters_document::NodeId(clausters_document::multitrack::ids::fresh(&mt(&f))),
        clausters_document::Opaque(json!({"port": "gain"})),
    );
    curve.points = vec![clausters_document::Point {
        at: clausters_document::timebase::Second(0.0),
        value: 1.0,
        data: clausters_document::Opaque::none(),
    }];
    curve.visible = true;
    let curve_id = curve.id;
    tracks[0].automation.push(curve);
    edit(&mut f, json!({"intent": "settracks", "tracks": tracks}));
    f.gesture(39, 9, "add_trim", json!([t.clone()]));
    assert!(mt(&f).tracks[0].automation.iter().any(|c| c.trim));
    f.gesture(39, 10, "coalesce_trims", json!([t.clone()]));
    assert!(!mt(&f).tracks[0].automation.iter().any(|c| c.trim));

    // a curve region over the curve, copied later; the window is told it
    let made = f.gesture(
        39,
        11,
        "make_curve_region",
        json!([{"curve": curve_id.0, "start": 0.0, "end": 0.05}]),
    );
    let told = json!(made.effects).to_string();
    assert!(
        told.contains(&format!(r#"curve_regions":["{}""#, curve_id.0))
            || told.contains(&format!(r#""curve_regions":["{}""#, curve_id.0)),
        "{told}"
    );
    let region = mt(&f).tracks[0].automation[0].regions[0].id;
    f.gesture(
        39,
        12,
        "copy_curve_regions",
        json!([{"regions": [region.0], "to": 1.0}]),
    );
    assert_eq!(mt(&f).tracks[0].automation[0].regions.len(), 2);

    // the curve turned off, on again, and removed, each one entry
    f.gesture(39, 13, "curve_enable", json!([{"curve": curve_id.0}]));
    assert!(!mt(&f).tracks[0].automation[0].enabled, "off");
    f.gesture(
        39,
        14,
        "curve_enable",
        json!([{"curve": curve_id.0, "enabled": true}]),
    );
    assert!(mt(&f).tracks[0].automation[0].enabled, "on");
    f.gesture(39, 15, "curve_remove", json!([{"curve": curve_id.0}]));
    assert!(mt(&f).automation(curve_id).is_none(), "removed");
    f.import(json!({"verb": "undo"}));
    assert!(mt(&f).automation(curve_id).is_some(), "one entry");

    // a second lane, exploded into a track and collapsed back
    let mut tracks = mt(&f).tracks;
    let lane = clausters_document::NodeId(clausters_document::multitrack::ids::fresh(&mt(&f)));
    tracks[0]
        .take_lanes
        .push(clausters_document::multitrack::TakeLane::new(lane));
    edit(&mut f, json!({"intent": "settracks", "tracks": tracks}));
    f.gesture(39, 13, "explode_lanes", json!([t.clone()]));
    assert_eq!(mt(&f).tracks.len(), 2);
    let both: Vec<u64> = mt(&f).tracks.iter().map(|t| t.id.0).collect();
    f.gesture(39, 14, "collapse_tracks", json!([{"tracks": both}]));
    assert_eq!(mt(&f).tracks.len(), 1);
    assert_eq!(mt(&f).tracks[0].take_lanes.len(), 2);
}

/// **A hand writes a curve in touch while the transport rolls**: what it
/// held between the instants it held it, the curve after it as it was,
/// one entry; in read it writes nothing.
#[test]
fn a_hand_in_touch_writes_the_curve_it_holds() {
    let mut f = Fixture::new();
    let measured = f.open("touch", 1);
    f.land(measured.run, Ok(()));
    f.windowed(true);
    let items = json!([{"source": 1, "seconds": 0.1}]);
    f.drop(1, "sources", items, json!({"at": 0.0, "track": null}));
    let mt = |f: &Fixture| f.editor().multitrack().clone();
    let mut tracks = mt(&f).tracks;
    let track = tracks[0].id;
    let mut curve = clausters_document::multitrack::Automation::new(
        clausters_document::NodeId(clausters_document::multitrack::ids::fresh(&mt(&f))),
        clausters_document::Opaque(json!({"port": "gain"})),
    );
    let flat = |at: f64| clausters_document::Point {
        at: clausters_document::timebase::Second(at),
        value: 1.0,
        data: clausters_document::Opaque::none(),
    };
    curve.points = vec![flat(0.0), flat(10.0)];
    tracks[0].automation.push(curve);
    edit(&mut f, json!({"intent": "settracks", "tracks": tracks}));
    let curve_at = |f: &Fixture, at: f64| {
        clausters_document::multitrack::nodes::value_at(
            &mt(f).tracks[0].automation[0].points,
            clausters_document::timebase::Second(at),
        )
    };
    let gain = format!("track/{}/gain", track.0);
    // read: nothing written
    f.drags(&gain, 2, &[(Some(48_000), 0.5)], Some(96_000));
    assert_eq!(curve_at(&f, 1.5), 1.0, "read writes nothing");
    f.gesture(39, 4, "automation_touch", json!([{"tracks": [track.0]}]));
    let steps = [(Some(48_000), 0.5), (Some(96_000), 0.25)];
    f.drags(&gain, 5, &steps, Some(96_000));
    assert!(
        (curve_at(&f, 1.5) - 0.375).abs() < 1e-6,
        "{}",
        curve_at(&f, 1.5)
    );
    assert_eq!(curve_at(&f, 5.0), 1.0, "the curve after it as it was");
    f.import(json!({"verb": "undo"}));
    assert_eq!(curve_at(&f, 1.5), 1.0, "one entry");
}

/// **A hand on a control no curve moves edits its value, whatever the mode**:
/// no pass is written and no curve made, so there is no place to be late to.
#[test]
fn a_control_with_no_curve_is_edited_while_a_mode_writes() {
    let mut f = Fixture::new();
    let measured = f.open("uncurved", 1);
    f.land(measured.run, Ok(()));
    f.windowed(false);
    let items = json!([{"source": 1, "seconds": 0.1}]);
    f.drop(1, "sources", items, json!({"at": 0.0, "track": null}));
    let track = f.editor().multitrack().tracks[0].id.0;
    f.gesture(39, 2, "automation_latch", json!([{"tracks": [track]}]));
    let gain = format!("track/{track}/gain");
    f.drags(&gain, 3, &[(Some(960), 0.5)], Some(1_920));
    let mt = f.editor().multitrack().clone();
    assert!((mt.tracks[0].level - 0.5).abs() < 1e-6);
    assert!(mt.tracks[0].automation.is_empty());
}

/// **A curve armed by itself is written into by a hand on its control**, on a
/// track that is not armed for recording and whose mode writes nothing; and
/// one with no points is given the line it rests at, so a hand on its control
/// writes from the first pass.
#[test]
fn an_armed_curve_is_written_into_whatever_the_track_records() {
    let mut f = Fixture::new();
    let measured = f.open("armed", 1);
    f.land(measured.run, Ok(()));
    f.windowed(false);
    let items = json!([{"source": 1, "seconds": 0.1}]);
    f.drop(1, "sources", items, json!({"at": 0.0, "track": null}));
    let mt = |f: &Fixture| f.editor().multitrack().clone();
    let mut tracks = mt(&f).tracks;
    let (track, level) = (tracks[0].id, tracks[0].level);
    let id = clausters_document::multitrack::ids::fresh(&mt(&f));
    tracks[0]
        .automation
        .push(clausters_document::multitrack::Automation::new(
            clausters_document::NodeId(id),
            clausters_document::Opaque(json!({"port": "gain"})),
        ));
    edit(&mut f, json!({"intent": "settracks", "tracks": tracks}));
    let curve = id.to_string();
    let points = |f: &Fixture| mt(f).tracks[0].automation[0].points.clone();
    let at = |f: &Fixture, secs: f64| {
        clausters_document::multitrack::nodes::value_at(
            &points(f),
            clausters_document::timebase::Second(secs),
        )
    };
    assert!(points(&f).is_empty());

    f.gesture(40, 2, "curve_arm", json!([curve]));
    assert_eq!(f.editor().curves_armed().len(), 1);
    assert!(f.editor().armed().is_empty(), "nothing is armed to record");
    assert!(!points(&f).is_empty(), "its resting line");
    assert!((at(&f, 0.05) - level).abs() < 1e-6, "at the track's level");
    let gain = format!("track/{}/gain", track.0);
    let steps = [(Some(960), 0.5), (Some(1_920), 0.25)];
    f.drags(&gain, 3, &steps, Some(1_920));
    assert!((at(&f, 0.03) - 0.375).abs() < 1e-6, "{}", at(&f, 0.03));
    assert_eq!(mt(&f).tracks[0].level, level, "the level itself stays");

    // let go, a hand writes nothing
    f.gesture(40, 10, "curve_arm", json!([curve]));
    assert!(f.editor().curves_armed().is_empty());
    let before = points(&f);
    f.drags(&gain, 11, &[(Some(960), 0.9)], Some(1_920));
    assert_eq!(points(&f), before);

    // a mode that writes arms every curve, and one is not let go alone
    f.gesture(39, 15, "automation_latch", json!([{"tracks": [track.0]}]));
    assert_eq!(f.editor().curves_armed().len(), 1);
    f.gesture(40, 16, "curve_arm", json!([curve]));
    assert_eq!(f.editor().curves_armed().len(), 1);

    // held by its header, it is what a verb over curves acts on
    f.gesture(39, 17, "automation_read", json!([{"tracks": [track.0]}]));
    f.gesture(40, 18, "curves_marked", json!([curve]));
    f.gesture(39, 19, "curve_enable", json!([]));
    assert!(!mt(&f).tracks[0].automation[0].enabled);
    f.gesture(40, 20, "curve_remove", json!([curve]));
    assert!(mt(&f).tracks[0].automation.is_empty());
}

/// **The switch of a header or of a box bypasses its whole chain**, and gives
/// it back as it was: an effect bypassed by itself before stays so.
#[test]
fn a_chain_is_bypassed_whole_and_given_back_as_it_was() {
    let mut f = Fixture::new();
    let measured = f.open("chain", 1);
    f.land(measured.run, Ok(()));
    f.windowed(false);
    let items = json!([{"source": 1, "seconds": 0.1}]);
    f.drop(1, "sources", items, json!({"at": 0.0, "track": null}));
    let mt = |f: &Fixture| f.editor().multitrack().clone();
    let track = mt(&f).tracks[0].id.0;
    let region = mt(&f).tracks[0].take_lanes[0].regions[0].id.0;
    let effect = |id: u64, bypass: bool| json!({"id": id, "def": "fx", "bypass": bypass});
    for owner in [json!({"track": track}), json!({"region": region})] {
        let effects = json!([effect(1, false), effect(2, true)]);
        let set = json!({"intent": "seteffects", "owner": owner, "effects": effects});
        edit(&mut f, set);
    }
    let bypassed = |f: &Fixture| -> [Vec<bool>; 2] {
        let mt = mt(f);
        let of = |chain: &[clausters_document::multitrack::effects::Effect]| {
            chain.iter().map(|e| e.bypass).collect()
        };
        let track = &mt.tracks[0];
        [
            of(&track.effects),
            of(&track.take_lanes[0].regions[0].effects),
        ]
    };
    let heard = |f: &Fixture| clausters_editing::multitrack::effects(&mt(f));
    let (t, r) = (track.to_string(), region.to_string());
    assert_eq!(heard(&f), [json!(t), json!(1), json!(r), json!(1)]);
    f.gesture(40, 2, "bypass_effects", json!([t]));
    assert_eq!(bypassed(&f), [vec![true, true], vec![false, true]]);
    assert_eq!(heard(&f), [json!(t), json!(0), json!(r), json!(1)]);
    f.gesture(40, 3, "bypass_effects", json!([r]));
    assert_eq!(bypassed(&f)[1], [true, true]);
    f.gesture(40, 4, "bypass_effects", json!([t]));
    assert_eq!(bypassed(&f), [vec![false, true], vec![true, true]]);
    // and a script says which
    let args = json!([{"owner": {"track": track}, "bypass": false}]);
    f.gesture(39, 5, "bypass_effects", args);
    assert_eq!(bypassed(&f)[0], [false, true], "as it is");
}

/// **A strip's fader over a curve is a view of the same parameter as the
/// header's dial**: it reads the curve's bus, a hand on it holds the
/// parameter rather than editing the track's level, the track's write mode
/// records the hold, and its let-go gives the parameter back.
#[test]
fn a_fader_over_a_curve_holds_the_parameter_its_dial_shows() {
    let mut f = Fixture::new();
    let measured = f.open("fader", 1);
    f.land(measured.run, Ok(()));
    let ids = f.windowed(true);
    let items = json!([{"source": 1, "seconds": 0.1}]);
    f.drop(1, "sources", items, json!({"at": 0.0, "track": null}));
    let mt = |f: &Fixture| f.editor().multitrack().clone();
    let mut tracks = mt(&f).tracks;
    let track = tracks[0].id;
    let level = tracks[0].level;
    let mut curve = clausters_document::multitrack::Automation::new(
        clausters_document::NodeId(clausters_document::multitrack::ids::fresh(&mt(&f))),
        clausters_document::Opaque(json!({"port": "gain"})),
    );
    let flat = |at: f64| clausters_document::Point {
        at: clausters_document::timebase::Second(at),
        value: 1.0,
        data: clausters_document::Opaque::none(),
    };
    curve.points = vec![flat(0.0), flat(10.0)];
    tracks[0].automation.push(curve);
    edit(&mut f, json!({"intent": "settracks", "tracks": tracks}));
    f.gesture(39, 2, "toggle_panel:mixer", json!([]));
    let gain = format!("track/{}/gain", track.0);
    let param = f.editor().parameter(&gain);
    assert_eq!(f.shown_by(ids["mx:0:level"]), param, "the fader");
    let window = f.editor().clone().window(40, 41);
    let headers = find(&window, &|n| n["id"] == 40).expect("the multitrack")["params"].clone();
    let dial = json!([track.0.to_string(), "gain", param]);
    let mut triples = headers.as_array().unwrap().chunks(3);
    assert!(triples.any(|t| json!(t) == dial), "the header's: {headers}");
    let fader = f.declares(&gain);
    assert!(fader["reads"].is_i64(), "it reads the curve's bus: {fader}");
    assert!(
        fader["default"].is_null(),
        "a hand holds it, never resets it"
    );

    f.gesture(39, 3, "automation_touch", json!([{"tracks": [track.0]}]));
    let steps = [(Some(48_000), 0.5), (Some(96_000), 0.5)];
    f.drags(&gain, 4, &steps, Some(96_000));
    assert_eq!(
        mt(&f).tracks[0].level,
        level,
        "the track's own level is not edited"
    );
    let written = clausters_document::multitrack::nodes::value_at(
        &mt(&f).tracks[0].automation[0].points,
        clausters_document::timebase::Second(1.5),
    );
    assert!(
        (written - 0.5).abs() < 1e-6,
        "touch wrote the hold: {written}"
    );

    // **the curve gone, the parameter reads no bus** and is its own value
    let mut tracks = mt(&f).tracks;
    tracks[0].automation.clear();
    edit(&mut f, json!({"intent": "settracks", "tracks": tracks}));
    let fader = f.declares(&gain);
    assert!(fader["reads"].is_null(), "{fader}");
    assert_eq!(fader["value"], json!(level));
}

/// **A value the document took is answered with none, and one it did not with
/// what stands**: an answer that says no value took the one reported.
#[test]
fn a_value_is_stated_back_only_where_it_is_not_the_one_reported() {
    let mut f = Fixture::new();
    let measured = f.open("fader", 1);
    f.land(measured.run, Ok(()));
    f.windowed(true);
    f.drop(
        1,
        "sources",
        json!([{"source": 1, "seconds": 0.1}]),
        json!({"at": 0.0, "track": null}),
    );
    let track = f.editor().multitrack().tracks[0].id.0;
    let pan = format!("track/{track}/pan");
    let id = f.editor().parameter(&pan);
    let mut said = |seq: i64, value: f64| -> Option<f64> {
        let ran = f.gesture(id, seq, &value.to_string(), json!([value]));
        let effects = serde_json::to_value(&ran.effects).unwrap();
        let answer = find(&effects, &|n| n["seq"] == seq).expect("an answer");
        answer["corrections"]
            .as_array()?
            .iter()
            .find(|c| c["widget"] == id)?["props"]["value"]
            .as_f64()
    };
    assert_eq!(said(3, 0.5), None, "taken");
    assert_eq!(said(4, 0.5), None, "where it stands already");
    assert_eq!(said(5, 3.0), Some(0.5), "refused: no place there");
    assert_eq!(said(6, 0.75), None, "and taken again");
}

/// **A gesture is one entry of the history, whichever parameter it is on**: a
/// track's level, a send, a box's level and an effect's control, each undone
/// whole, and the one before it left.
#[test]
fn a_gesture_on_any_parameter_is_one_entry() {
    use clausters_document::multitrack::ChainOwner;
    let mut f = Fixture::new();
    let measured = f.open("one entry", 1);
    f.land(measured.run, Ok(()));
    f.windowed(true);
    let items = json!([{"source": 1, "seconds": 0.1}]);
    f.drop(1, "sources", items, json!({"at": 0.0, "track": null}));
    let mt = |f: &Fixture| f.editor().multitrack().clone();
    let track = mt(&f).tracks[0].id;
    let region = mt(&f).tracks[0].take_lanes[0].regions[0].id;
    f.gesture(
        39,
        2,
        "new_bus",
        json!([{"track": track.0, "name": "Verb"}]),
    );
    let owner = json!({"track": track.0});
    f.gesture(
        39,
        3,
        "insert_effect",
        json!([{"owner": owner, "def": "verb"}]),
    );
    f.gesture(39, 4, "toggle_panel:effects", json!([]));
    f.gesture(39, 5, "show_effects", json!([{ "owner": owner }]));
    f.gesture(39, 6, "toggle_panel:mixer", json!([]));
    f.gesture(39, 7, "toggle_panel:inspector", json!([]));
    f.gesture(40, 8, "marked", json!([region.0.to_string()]));
    let effect = mt(&f).chain(ChainOwner::Track(track)).unwrap()[0].id;
    let send = mt(&f).tracks[0].sends[0].id;
    let mut seq = 10;
    // the document without its version, which an undo moves on
    let held = |f: &Fixture| (mt(f).tracks, mt(f).master);
    for name in [
        format!("track/{}/gain", track.0),
        format!("track/{}/send/{send}/gain", track.0),
        "held/40/level".to_string(),
        format!("track/{}/fx/{effect}/room", track.0),
        "master/gain".to_string(),
    ] {
        let start = held(&f);
        f.drags(&name, seq, &[(None, 0.3), (None, 0.2), (None, 0.1)], None);
        let first = held(&f);
        assert_ne!(first, start, "{name} moved");
        f.drags(&name, seq + 1, &[(None, 0.5), (None, 0.6)], None);
        assert_ne!(held(&f), first);
        f.import(json!({"verb": "undo"}));
        assert_eq!(held(&f), first, "{name}: the second gesture whole");
        f.import(json!({"verb": "undo"}));
        assert_eq!(held(&f), start, "{name}: and the first");
        seq += 2;
    }
}

/// **What else is edited while a hand holds a fader stays**: a script moves
/// another track between two steps of the drag, and what the hand does next
/// is an entry of its own, since the script's came between.
#[test]
fn a_script_s_edit_during_a_drag_is_an_entry_between() {
    let mut f = Fixture::new();
    let measured = f.open("two writers", 1);
    f.land(measured.run, Ok(()));
    f.windowed(true);
    let items = json!([{"source": 1, "seconds": 0.1}]);
    f.drop(
        1,
        "sources",
        items.clone(),
        json!({"at": 0.0, "track": null}),
    );
    f.drop(2, "sources", items, json!({"at": 0.0, "track": null}));
    let level = |f: &Fixture, k: usize| f.editor().multitrack().tracks[k].level;
    let names: Vec<String> = f
        .editor()
        .multitrack()
        .tracks
        .iter()
        .map(|t| format!("track/{}/gain", t.id.0))
        .collect();
    let before = level(&f, 0);
    let held = f.editor().parameter(&names[0]);
    f.gesture(held, 3, "begin", json!([7]));
    f.gesture(held, 3, "0.5", json!([0.5]));
    let values = json!({ (names[1].clone()): 0.25 });
    edit(&mut f, json!({"intent": "setparameters", "values": values}));
    f.gesture(held, 3, "0.4", json!([0.4]));
    f.gesture(held, 3, "end", json!([7]));
    assert_eq!((level(&f, 0), level(&f, 1)), (0.4, 0.25));
    f.import(json!({"verb": "undo"}));
    assert_eq!(
        (level(&f, 0), level(&f, 1)),
        (0.5, 0.25),
        "from the script on"
    );
    f.import(json!({"verb": "undo"}));
    f.import(json!({"verb": "undo"}));
    assert_eq!(level(&f, 0), before);
}

/// **A hold is a hold to its end**: the curve under it deleted while the hand
/// is down, what the hand does next edits nothing, and its end lets go of the
/// parameter, which is the document's value.
#[test]
fn a_curve_deleted_under_a_hold_leaves_the_hold_one() {
    let mut f = Fixture::new();
    let measured = f.open("deleted", 1);
    f.land(measured.run, Ok(()));
    f.windowed(true);
    let items = json!([{"source": 1, "seconds": 0.1}]);
    f.drop(1, "sources", items, json!({"at": 0.0, "track": null}));
    let track = f.editor().multitrack().tracks[0].id.0;
    f.gesture(40, 2, "curve", json!([track.to_string(), "gain", 0.9]));
    f.point_on_last_curve(3, 0.9);
    let before = f.editor().multitrack().tracks[0].level;
    let id = f.editor().parameter(&format!("track/{track}/gain"));
    f.gesture(id, 4, "begin", json!([7]));
    f.gesture(id, 4, "0.5", json!([0.5]));
    let mut tracks = f.editor().multitrack().tracks.clone();
    tracks[0].automation.clear();
    edit(&mut f, json!({"intent": "settracks", "tracks": tracks}));
    f.gesture(id, 4, "0.4", json!([0.4]));
    let ran = f.gesture(id, 4, "end", json!([7]));
    assert_eq!(f.editor().multitrack().tracks[0].level, before);
    let said = serde_json::to_value(&ran.effects).unwrap();
    let stands = find(&said, &|n| n["widget"] == id).expect("told where it stands");
    assert_eq!(stands["props"]["value"], json!(before));
    f.drags(&format!("track/{track}/gain"), 5, &[(None, 0.4)], None);
    assert_eq!(
        f.editor().multitrack().tracks[0].level,
        0.4,
        "the next edits"
    );
}

/// **An edit costs what it changes**: one step of a level over a multitrack of
/// many curves makes no table, reads no region, asks the engine for the one
/// set and says nothing of any box; an edit of a curve makes that curve's
/// table alone.
#[test]
fn a_step_of_a_level_costs_that_level() {
    use clausters_editing::instance::Op;
    let mut f = Fixture::at_rate(48_000.0);
    let measured = f.open("cost", 1);
    f.land(measured.run, Ok(()));
    f.windowed(true);
    for seq in 0..8 {
        let items = json!([{"source": 1, "seconds": 0.1}]);
        f.drop(seq + 1, "sources", items, json!({"at": 0.0, "track": null}));
    }
    let mut tracks = f.editor().multitrack().tracks.clone();
    let mut fresh = clausters_document::multitrack::ids::fresh(&f.editor().multitrack());
    let mut curves = Vec::new();
    for track in &mut tracks {
        for port in ["pan", "width"] {
            let mut curve = clausters_document::multitrack::Automation::new(
                clausters_document::NodeId(fresh),
                clausters_document::Opaque(json!({ "port": port })),
            );
            curve.points = [0.0, 60.0]
                .map(|at| clausters_document::Point {
                    at: clausters_document::timebase::Second(at),
                    value: 0.5,
                    data: clausters_document::Opaque::none(),
                })
                .to_vec();
            curves.push(fresh);
            fresh += 1;
            track.automation.push(curve);
        }
    }
    let gain = format!("track/{}/gain", tracks[0].id.0);
    edit(&mut f, json!({"intent": "settracks", "tracks": tracks}));
    f.gesture(39, 20, "toggle_panel:mixer", json!([]));
    let tables = |f: &Fixture| f.editing.tracks[&f.member].tables_made();

    OPS.take();
    TAKES.set(0);
    let id = f.editor().parameter(&gain);
    f.gesture(id, 30, "begin", json!([7]));
    let said = f.gesture(id, 30, "0.5", json!([0.5]));
    let ops = OPS.take();
    assert_eq!((tables(&f), TAKES.get()), (0, 0), "no table and no take");
    assert!(
        matches!(ops.as_slice(), [Op::Set { ports, .. }] if ports.len() == 1),
        "the one set: {ops:?}"
    );
    let said = serde_json::to_string(&said.effects).unwrap();
    assert!(!said.contains("corrections"), "nothing to say: {said}");

    f.gesture(id, 30, "end", json!([7]));

    // and a script's, which no hand drew: the parameter is told, and nothing
    // of the window beside it
    let values = json!({ gain.clone(): 0.25 });
    let said = edit(&mut f, json!({"intent": "setparameters", "values": values}));
    let ops = OPS.take();
    assert_eq!((tables(&f), TAKES.get()), (0, 0), "no table and no take");
    assert!(
        matches!(ops.as_slice(), [Op::Set { ports, .. }] if ports.len() == 1),
        "the one set: {ops:?}"
    );
    let said = serde_json::to_string(&said.effects).unwrap();
    assert!(!said.contains("resync"), "not the window again: {said}");
    assert!(said.contains("0.25"), "the value: {said}");
    assert!(!said.contains("clips"), "and no box: {said}");

    // **and its undo and its redo**, by the window's key and by a script
    for (seq, verb, value) in [(32, "undo", "0.5"), (33, "redo", "0.25")] {
        for by_script in [false, true] {
            if by_script {
                // the same step again, asked for the other way
                f.gesture(
                    39,
                    seq,
                    if verb == "undo" { "redo" } else { "undo" },
                    json!([]),
                );
            }
            OPS.take();
            let said = if by_script {
                f.import(json!({ "verb": verb }))
            } else {
                f.gesture(39, seq, verb, json!([]))
            };
            let ops = OPS.take();
            assert_eq!((tables(&f), TAKES.get()), (0, 0), "no table and no take");
            assert!(
                matches!(ops.as_slice(), [Op::Set { ports, .. }] if ports.len() == 1),
                "the one set: {ops:?}"
            );
            let said = serde_json::to_string(&said.effects).unwrap();
            assert!(!said.contains("resync"), "not the window again: {said}");
            assert!(said.contains(value), "the value: {said}");
            assert!(!said.contains("clips"), "and no box: {said}");
        }
    }
    // the points as the window has them, one of one curve moved
    let mut every = f.editor().picture(40)["points"].as_array().unwrap().clone();
    let moved = curves[3].to_string();
    let at = every.iter().position(|v| *v == moved.as_str()).unwrap();
    every[at + 2] = json!(0.75);
    f.gesture(40, 31, "points", Value::Array(every));
    let ops = OPS.take();
    assert_eq!((tables(&f), TAKES.get()), (1, 0), "that curve's table");
    let buffers = ops.iter().filter(|op| matches!(op, Op::Buffer { .. }));
    assert_eq!(buffers.count(), 1, "{ops:?}");
}

/// **A parameter's value is stated once, under its own id**: every control of
/// the window that shows one names it, and no correction of a panel states a
/// value for a control that does.
#[test]
fn no_correction_states_the_value_of_a_control_that_shows_a_parameter() {
    let mut f = Fixture::new();
    let measured = f.open("once", 1);
    f.land(measured.run, Ok(()));
    f.windowed(true);
    let items = json!([{"source": 1, "seconds": 0.1}]);
    f.drop(1, "sources", items, json!({"at": 0.0, "track": null}));
    let track = f.editor().multitrack().tracks[0].id.0;
    let region = f.editor().multitrack().tracks[0].take_lanes[0].regions[0]
        .id
        .0;
    let owner = json!({"track": track});
    f.gesture(39, 2, "new_bus", json!([{"track": track, "name": "Verb"}]));
    f.gesture(
        39,
        3,
        "insert_effect",
        json!([{"owner": owner, "def": "verb"}]),
    );
    for (seq, panel) in (4i64..).zip(["effects", "mixer", "inspector"]) {
        f.gesture(39, seq, &format!("toggle_panel:{panel}"), json!([]));
    }
    f.gesture(39, 8, "show_effects", json!([{ "owner": owner }]));
    f.gesture(40, 9, "marked", json!([region.to_string()]));
    let window = f.editor().clone().window(40, 41);
    let declared: Vec<i64> = window["params"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["id"].as_i64().unwrap())
        .collect();
    let corrected = [
        f.editor().mixer_corrections(),
        f.editor().effects_corrections(),
        f.editor().inspector_corrections(),
    ]
    .concat();
    let mut shown = 0;
    for correction in &corrected {
        let Some(control) = find(&window, &|n| n["id"] == correction.widget) else {
            continue;
        };
        for key in ["value", "index"] {
            let Some(param) = control[key]["param"].as_i64() else {
                continue;
            };
            assert!(declared.contains(&param), "{control} names a declared one");
            assert!(correction.props.get(key).is_none(), "{correction:?}");
            shown += 1;
        }
    }
    assert!(shown >= 10, "{shown} controls were looked at");
}

/// **A curve over an effect's control is drawn over the control's range**,
/// and named with its effect, as the menu that offers it says: the catalog
/// knows both, and the curve keeps them.
#[test]
fn a_curve_over_an_effects_control_is_drawn_over_its_range() {
    let mut f = Fixture::new();
    let measured = f.open("effect range", 1);
    f.land(measured.run, Ok(()));
    f.windowed(true);
    let items = json!([{"source": 1, "seconds": 0.1}]);
    f.drop(1, "sources", items, json!({"at": 0.0, "track": null}));
    let track = f.editor().multitrack().tracks[0].id;
    let insert = json!([{"owner": {"track": track.0}, "def": "verb"}]);
    f.gesture(39, 2, "insert_effect", insert);
    f.gesture(39, 3, "toggle_panel:effects", json!([]));
    let port = format!(
        "fx/{}/mode",
        f.editor().multitrack().tracks[0].effects[0].id
    );
    f.gesture(40, 4, "curve", json!([track.0.to_string(), port]));
    let curves = f.editor().picture(40)["curves"].clone();
    assert_eq!(curves[2], json!("mode (verb)"), "{curves}");
    assert_eq!((&curves[3], &curves[4]), (&json!(0.0), &json!(2.0)));
}

/// **A track's write mode records a hand on its sends and its effects** as
/// it records one on its fader: in *Touch* the send's level and the
/// effect's control write their own curves, each pass one entry, and in
/// *Trim* the send's level writes an offset into a trim curve of its own
/// target.
#[test]
fn a_write_mode_records_a_hold_on_a_send_and_an_effect() {
    use clausters_document::multitrack::ChainOwner;
    use clausters_document::multitrack::target::CurveTarget;
    let mut f = Fixture::new();
    let measured = f.open("write sends", 1);
    f.land(measured.run, Ok(()));
    let ids = f.windowed(true);
    let items = json!([{"source": 1, "seconds": 0.1}]);
    f.drop(1, "sources", items, json!({"at": 0.0, "track": null}));
    let mt = |f: &Fixture| f.editor().multitrack().clone();
    let track = mt(&f).tracks[0].id;
    f.gesture(
        39,
        2,
        "new_bus",
        json!([{"track": track.0, "name": "Verb"}]),
    );
    f.gesture(
        39,
        3,
        "insert_effect",
        json!([{"owner": {"track": track.0}, "def": "verb"}]),
    );
    let effect = mt(&f).chain(ChainOwner::Track(track)).unwrap()[0].id;
    let send = mt(&f).tracks[0].sends[0].id;
    let fx = CurveTarget {
        owner: Some(format!("fx/{effect}")),
        port: "room".into(),
    };
    let to_bus = CurveTarget {
        owner: Some(format!("send/{send}")),
        port: "gain".into(),
    };
    let mut tracks = mt(&f).tracks;
    let fresh = clausters_document::multitrack::ids::fresh(&mt(&f));
    for (k, target) in (0u64..).zip([&fx, &to_bus]) {
        let mut curve = clausters_document::multitrack::Automation::new(
            clausters_document::NodeId(fresh + k),
            target.write(),
        );
        let flat = |at: f64| clausters_document::Point {
            at: clausters_document::timebase::Second(at),
            value: 0.9,
            data: clausters_document::Opaque::none(),
        };
        curve.points = vec![flat(0.0), flat(10.0)];
        tracks[0].automation.push(curve);
    }
    edit(&mut f, json!({"intent": "settracks", "tracks": tracks}));
    f.gesture(39, 4, "toggle_panel:effects", json!([]));
    f.gesture(
        39,
        5,
        "show_effects",
        json!([{"owner": {"track": track.0}}]),
    );
    f.gesture(39, 6, "toggle_panel:mixer", json!([]));
    let curve_at = |f: &Fixture, target: &CurveTarget, trim: bool, at: f64| {
        let tracks = mt(f).tracks;
        let curve = tracks[0]
            .automation
            .iter()
            .find(|c| c.trim == trim && CurveTarget::read(&c.target).as_ref() == Some(target))
            .expect("a curve")
            .clone();
        clausters_document::multitrack::nodes::value_at(
            &curve.points,
            clausters_document::timebase::Second(at),
        )
    };
    let held = |f: &mut Fixture, name: &str, seq: i64, value: f64| {
        let steps = [(Some(48_000), value), (Some(96_000), value)];
        f.drags(name, seq, &steps, Some(96_000));
    };
    let room = format!("track/{}/fx/{effect}/room", track.0);
    let level = format!("track/{}/send/{send}/gain", track.0);
    assert_eq!(f.shown_by(ids["fx:ctl:0"]), f.editor().parameter(&room));
    assert_eq!(f.shown_by(ids["mx:0:s0"]), f.editor().parameter(&level));

    f.gesture(39, 7, "automation_touch", json!([{"tracks": [track.0]}]));
    held(&mut f, &room, 10, 0.5);
    assert!(
        (curve_at(&f, &fx, false, 1.5) - 0.5).abs() < 1e-6,
        "the effect"
    );
    assert!(
        (curve_at(&f, &fx, false, 5.0) - 0.9).abs() < 1e-6,
        "after it"
    );
    held(&mut f, &level, 20, 0.5);
    assert!(
        (curve_at(&f, &to_bus, false, 1.5) - 0.5).abs() < 1e-6,
        "the send"
    );
    f.import(json!({"verb": "undo"}));
    assert!(
        (curve_at(&f, &to_bus, false, 1.5) - 0.9).abs() < 1e-6,
        "one entry"
    );
    assert!(
        (curve_at(&f, &fx, false, 1.5) - 0.5).abs() < 1e-6,
        "its own"
    );

    f.gesture(39, 30, "automation_trim", json!([{"tracks": [track.0]}]));
    held(&mut f, &level, 31, 0.25);
    assert!(
        (curve_at(&f, &to_bus, true, 1.5) + 0.65).abs() < 1e-6,
        "an offset from the send's curve, at 0.9 there"
    );
    assert!(
        (curve_at(&f, &to_bus, false, 1.5) - 0.9).abs() < 1e-6,
        "kept"
    );
}

/// **A switch over a curve is latched, not set**: an effect's toggle and
/// list and a strip's mute over a curve read its bus; a click while the
/// transport is stopped is refused with the reason, one while it rolls is
/// latched until the stop, and a track's write mode writes it as steps.
#[test]
fn a_switch_over_a_curve_latches_while_it_plays() {
    use clausters_document::multitrack::ChainOwner;
    use clausters_document::multitrack::target::CurveTarget;
    let mut f = Fixture::new();
    let measured = f.open("switches", 1);
    f.land(measured.run, Ok(()));
    let ids = f.windowed(true);
    let items = json!([{"source": 1, "seconds": 0.1}]);
    f.drop(1, "sources", items, json!({"at": 0.0, "track": null}));
    let mt = |f: &Fixture| f.editor().multitrack().clone();
    let track = mt(&f).tracks[0].id;
    f.gesture(
        39,
        2,
        "insert_effect",
        json!([{"owner": {"track": track.0}, "def": "verb"}]),
    );
    let effect = mt(&f).chain(ChainOwner::Track(track)).unwrap()[0].id;
    let freeze = CurveTarget {
        owner: Some(format!("fx/{effect}")),
        port: "freeze".into(),
    };
    let mode = CurveTarget {
        owner: Some(format!("fx/{effect}")),
        port: "mode".into(),
    };
    let mute = CurveTarget::strip("mute");
    let mut tracks = mt(&f).tracks;
    let fresh = clausters_document::multitrack::ids::fresh(&mt(&f));
    for (k, target) in (0u64..).zip([&freeze, &mode, &mute]) {
        let mut curve = clausters_document::multitrack::Automation::new(
            clausters_document::NodeId(fresh + k),
            target.write(),
        );
        let flat = |at: f64| clausters_document::Point {
            at: clausters_document::timebase::Second(at),
            value: 0.0,
            data: clausters_document::Opaque(json!({"shape": 8})),
        };
        curve.points = vec![flat(0.0), flat(10.0)];
        tracks[0].automation.push(curve);
    }
    edit(&mut f, json!({"intent": "settracks", "tracks": tracks}));
    f.gesture(39, 3, "toggle_panel:effects", json!([]));
    f.gesture(
        39,
        4,
        "show_effects",
        json!([{"owner": {"track": track.0}}]),
    );
    f.gesture(39, 5, "toggle_panel:mixer", json!([]));
    let window = f.editor().clone().window(40, 41);
    let on_effect = format!("track/{}/fx/{effect}", track.0);
    let switches = [
        ("fx:ctl:1", "toggle", format!("{on_effect}/freeze")),
        ("fx:ctl:2", "choice", format!("{on_effect}/mode")),
        ("mx:0:mute", "toggle", format!("track/{}/mute", track.0)),
    ];
    for (name, kind, parameter) in &switches {
        let control = find(&window, &|n| n["id"] == ids[*name]).expect("a switch");
        assert_eq!(control["type"], *kind);
        assert_eq!(f.shown_by(ids[*name]), f.editor().parameter(parameter));
        assert!(
            f.declares(parameter)["reads"].is_i64(),
            "it reads its curve"
        );
    }
    let params = switches.map(|(_, _, name)| f.editor().parameter(&name));
    let text = find(&window, &|n| n["id"] == ids["fx:val:1"]).expect("its text");
    assert_eq!(text["text"], "Curve");

    // stopped: refused, with the reason
    let refused = f.gesture(params[0], 6, "1", json!([1]));
    assert!(
        json!(refused.effects)
            .to_string()
            .contains("a curve drives it"),
        "{:?}",
        refused.effects
    );
    assert!(f.editor().latched().is_empty());

    // rolling, in touch: latched until the stop, written as steps
    f.gesture(39, 7, "automation_touch", json!([{"tracks": [track.0]}]));
    ROLLING.set(Some(48_000));
    f.gesture(params[0], 8, "1", json!([1]));
    f.gesture(params[1], 9, "2", json!([2.0]));
    f.gesture(params[2], 10, "1", json!([1]));
    assert_eq!(f.editor().latched().len(), 3, "each latched");
    ROLLING.set(Some(96_000));
    f.gesture(39, 11, "stop", json!([]));
    ROLLING.set(None);
    assert!(f.editor().latched().is_empty(), "let go at the stop");
    let curve_at = |f: &Fixture, target: &CurveTarget, at: f64| {
        let tracks = mt(f).tracks;
        let curve = tracks[0]
            .automation
            .iter()
            .find(|c| CurveTarget::read(&c.target).as_ref() == Some(target))
            .expect("a curve")
            .clone();
        clausters_document::multitrack::nodes::value_at(
            &curve.points,
            clausters_document::timebase::Second(at),
        )
    };
    for (target, value) in [(&freeze, 1.0), (&mode, 2.0), (&mute, 1.0)] {
        assert_eq!(curve_at(&f, target, 0.5), 0.0, "before the click");
        assert_eq!(curve_at(&f, target, 1.5), value, "a step, held to the stop");
        assert_eq!(curve_at(&f, target, 2.5), 0.0, "past the stop");
    }
    assert_eq!(
        mt(&f).chain(ChainOwner::Track(track)).unwrap()[0]
            .values
            .get("freeze"),
        None,
        "the effect's own value is not set"
    );
    assert!(!mt(&f).tracks[0].muted, "nor the track's own mute");
}

/// **View > Markers lists the markers of the multitrack's ruler**, by the
/// panel the other applications show theirs with.
#[test]
fn the_markers_panel_lists_the_rulers() {
    let mut f = Fixture::new();
    let measured = f.open("markers", 1);
    f.land(measured.run, Ok(()));
    let ids = f.windowed(true);
    f.gesture(39, 2, "toggle_panel:markers", json!([]));
    let window = f.editor().clone().window(40, 41).to_string();
    let list = ids["markers_list"];
    let node = format!(r#""id":{list},"ruler":41,"shows":"markers","type":"table""#);
    assert!(window.contains(&node), "{window}");
}

/// **The arrangement's panel acts through the timeline's verbs**: a
/// snapshot taken and a section added to the chain by its buttons, a take
/// lane chosen and played, each one entry of the history.
#[test]
fn the_arrange_panel_s_buttons_are_the_timeline_s_verbs() {
    let mut f = Fixture::new();
    let measured = f.open("arrange", 1);
    f.land(measured.run, Ok(()));
    let ids = f.windowed(true);
    let items = json!([{"source": 1, "seconds": 0.1}]);
    f.drop(1, "sources", items, json!({"at": 0.0, "track": null}));
    let mt = |f: &Fixture| f.editor().multitrack().clone();
    f.gesture(39, 2, "toggle_panel:arrange", json!([]));
    assert!(f.editor().arrange_panel());
    let window = f.editor().clone().window(40, 41).to_string();
    assert!(window.contains(&format!(r#""id":{}"#, ids["arrange:snapshots"])));
    f.click(ids["arrange:take"], 3);
    assert_eq!(mt(&f).snapshots.len(), 1, "one press, one snapshot");

    f.gesture(39, 4, "add_section", json!([{"start": 0.0, "end": 0.1}]));
    f.gesture(ids["arrange:sections"], 5, "selected", json!([[0]]));
    f.click(ids["arrange:to_chain"], 6);
    assert_eq!(mt(&f).chain, vec![mt(&f).sections[0].id]);
    f.gesture(ids["arrange:play_chain"], 6, "value", json!([1]));
    assert!(f.editor().plays_chain());
    f.gesture(ids["arrange:play_chain"], 6, "value", json!([0]));
    assert!(!f.editor().plays_chain());
    let undone = f.import(json!({"verb": "undo"}));
    assert!(mt(&f).chain.is_empty(), "one entry");
    assert!(
        undone.effects.iter().any(|e| e["kind"] == "publish"),
        "the panel's rows moved: the window composed again"
    );

    // a second lane on the track, chosen and played
    let mut tracks = mt(&f).tracks;
    let lane = clausters_document::NodeId(clausters_document::multitrack::ids::fresh(&mt(&f)));
    tracks[0]
        .take_lanes
        .push(clausters_document::multitrack::TakeLane::new(lane));
    edit(&mut f, json!({"intent": "settracks", "tracks": tracks}));
    let held = mt(&f).tracks[0].take_lanes[0].regions[0].id;
    f.gesture(40, 7, "marked", json!([held.0.to_string()]));
    f.gesture(ids["arrange:lanes"], 8, "selected", json!([[1]]));
    f.click(ids["arrange:play_lane"], 9);
    assert_eq!(mt(&f).tracks[0].active, 1);
    let window = f.editor().clone().window(40, 41).to_string();
    assert!(window.contains("Takes"), "the held track's lanes");
}

/// **A track's take lanes shown as rows, and a span promoted from one**:
/// shown by a script and hidden by the header's toggle, the window's state
/// and no edit; told to the multitrack with the boxes on them; a group that
/// shares its lanes shown brings its members; a span the hand swept over a
/// lane promoted into the comp, one entry; a track of one lane refused.
#[test]
fn a_track_s_take_lanes_are_shown_and_comped_from() {
    let mut f = Fixture::at_rate(48_000.0);
    let measured = f.open("lanes", 1);
    f.land(measured.run, Ok(()));
    f.windowed(true);
    let items = json!([{"source": 1, "seconds": 0.1}]);
    f.drop(
        1,
        "sources",
        items.clone(),
        json!({"at": 0.0, "track": null}),
    );
    f.drop(2, "sources", items, json!({"at": 0.0, "track": null}));
    let mt = |f: &Fixture| f.editor().multitrack().clone();
    let (a, b) = (mt(&f).tracks[0].id, mt(&f).tracks[1].id);
    // a take of its own on a second lane of the first track
    let mut tracks = mt(&f).tracks;
    let mut take = tracks[0].take_lanes[0].clone();
    take.id = clausters_document::NodeId(clausters_document::multitrack::ids::fresh(&mt(&f)));
    take.regions[0].id = clausters_document::NodeId(take.id.0 + 1);
    take.regions[0].name = Some("take 2".into());
    let (lane, boxed) = (take.id, take.regions[0].id);
    tracks[0].take_lanes.push(take);
    edit(&mut f, json!({"intent": "settracks", "tracks": tracks}));

    let refused = f.gesture(39, 3, "show_lanes", json!([{"track": b.0}]));
    assert!(json!(refused.effects).to_string().contains("one take lane"));
    let before = mt(&f);
    f.gesture(39, 4, "show_lanes", json!([{"track": a.0}]));
    assert_eq!(f.editor().lanes_shown(), vec![a]);
    let picture = f.editor().picture(40);
    assert_eq!(picture["lanes_shown"], json!(a.0.to_string()));
    assert_eq!(picture["lanes"][0], json!(lane.0.to_string()));
    assert_eq!(picture["lanes"][1], json!(a.0.to_string()));
    assert_eq!(picture["lane_clips"][0], json!(boxed.0.to_string()));
    assert_eq!(picture["lane_clips"][1], json!(lane.0.to_string()));
    assert_eq!(mt(&f), before, "showing lanes is no edit");
    // hidden by the header's toggle
    f.gesture(40, 5, "show_lanes", json!([a.0.to_string()]));
    assert!(f.editor().lanes_shown().is_empty());
    assert_eq!(f.editor().picture(40)["lane_clips"], json!([]));

    // a link that shares them: the second track gets a lane, and showing
    // the first's shows both
    let mut tracks = mt(&f).tracks;
    let other = clausters_document::NodeId(clausters_document::multitrack::ids::fresh(&mt(&f)));
    tracks[1]
        .take_lanes
        .push(clausters_document::multitrack::TakeLane::new(other));
    edit(&mut f, json!({"intent": "settracks", "tracks": tracks}));
    f.gesture(39, 6, "make_link", json!([{"tracks": [a.0, b.0]}]));
    f.gesture(39, 7, "show_lanes", json!([{"track": a.0}]));
    assert_eq!(f.editor().lanes_shown(), vec![a, b]);

    // a span swept over the lane, in the axis' samples: promoted, one entry
    let rate = f.editor().picture(40)["sample_rate"].as_f64().unwrap();
    let comp = |f: &Fixture| mt(f).tracks[0].take_lanes[0].regions.clone();
    let was = comp(&f);
    let length = was[0].length.0;
    f.gesture(
        40,
        8,
        "promote",
        json!([
            lane.0.to_string(),
            0.25 * length * rate,
            0.5 * length * rate
        ]),
    );
    let now = comp(&f);
    assert_eq!(now.len(), was.len() + 2, "cut in two around the take");
    assert!(
        now.iter().any(|r| r.name.as_deref() == Some("take 2")),
        "the take written into the comp"
    );
    f.import(json!({"verb": "undo"}));
    assert_eq!(comp(&f), was, "one entry");

    // a sweep over the first track's row and its lane's names the first
    // track's content once, and the next row is the second track's
    f.gesture(40, 9, "selection", json!([0.0, 0.5 * length * rate, 0, 3]));
    let area = f.editor().area().expect("a range");
    let named: Vec<_> = area.rects.iter().map(|r| (r.track, r.curve)).collect();
    assert_eq!(named, [(a, None), (b, None)]);
}

/// **The box held of the comp read from its next alternate**, one entry.
#[test]
fn the_next_alternate_replaces_the_box_held() {
    let mut f = Fixture::new();
    let measured = f.open("alternate", 1);
    f.land(measured.run, Ok(()));
    f.windowed(true);
    let items = json!([{"source": 1, "seconds": 0.1}]);
    f.drop(1, "sources", items, json!({"at": 0.0, "track": null}));
    let mt = |f: &Fixture| f.editor().multitrack().clone();
    let mut tracks = mt(&f).tracks;
    let mut take = tracks[0].take_lanes[0].clone();
    take.id = clausters_document::NodeId(clausters_document::multitrack::ids::fresh(&mt(&f)));
    take.regions[0].id = clausters_document::NodeId(take.id.0 + 1);
    take.regions[0].name = Some("take 2".into());
    tracks[0].take_lanes.push(take);
    edit(&mut f, json!({"intent": "settracks", "tracks": tracks}));
    let held = mt(&f).tracks[0].take_lanes[0].regions[0].id;
    f.gesture(40, 2, "marked", json!([held.0.to_string()]));
    f.gesture(39, 3, "next_alternate", json!([]));
    assert_eq!(
        mt(&f).tracks[0].take_lanes[0].regions[0].name.as_deref(),
        Some("take 2")
    );
    f.import(json!({"verb": "undo"}));
    assert_ne!(
        mt(&f).tracks[0].take_lanes[0].regions[0].name.as_deref(),
        Some("take 2"),
        "one entry"
    );
}

/// **What the hand holds publishes no window**: with the effects' and the
/// arrangement's panels shown, tracks held and then a box correct the panels
/// that show them (the chains offered, the take lanes listed), so the menu the
/// press opens stays and the tracks are let go of with it.
#[test]
fn a_box_held_corrects_the_panels_that_follow_it() {
    let mut f = Fixture::new();
    let measured = f.open("held follows", 1);
    f.land(measured.run, Ok(()));
    let ids = f.windowed(true);
    let items = json!([{"source": 1, "seconds": 0.1}]);
    f.drop(1, "sources", items, json!({"at": 0.0, "track": null}));
    f.gesture(39, 2, "toggle_panel:effects", json!([]));
    f.gesture(39, 3, "toggle_panel:arrange", json!([]));
    let (track, held) = {
        let multitrack = f.editor().multitrack();
        let track = &multitrack.tracks[0];
        (track.id, track.take_lanes[0].regions[0].id)
    };
    let told = |ran: &Ran, name: &str| {
        assert!(
            !ran.effects.iter().any(|e| e["kind"] == "publish"),
            "{name}: {:?}",
            ran.effects
        );
        let id = json!(ids[name]);
        let said = json!(ran.effects);
        find(&said, &|n| n["widget"] == id).unwrap_or_else(|| panic!("{name}: {said}"))["props"]
            .clone()
    };
    let tracks = f.gesture(40, 4, "tracks_marked", json!([track.0.to_string()]));
    let lanes = told(&tracks, "arrange:lanes");
    assert_eq!(lanes["rows"].as_array().map(Vec::len), Some(1));
    let boxed = f.gesture(40, 5, "marked", json!([held.0.to_string()]));
    let chains = told(&boxed, "fx:owner");
    let offered = chains["options"].to_string();
    assert!(offered.contains("Box "), "{offered}");
    let let_go = f.gesture(40, 6, "tracks_marked", json!([]));
    told(&let_go, "arrange:lanes");
    let none = f.gesture(40, 7, "marked", json!([]));
    assert!(
        !told(&none, "fx:owner")["options"]
            .to_string()
            .contains("Box ")
    );
    assert_eq!(told(&none, "arrange:lanes")["rows"], json!([]));
}

/// **An undo that changes the chain shown composes the effects' panel
/// again**: its rows are widgets, so an insert undone is a row gone.
#[test]
fn an_undone_insert_takes_its_row_from_the_effects_panel() {
    let mut f = Fixture::new();
    let measured = f.open("undone insert", 1);
    f.land(measured.run, Ok(()));
    f.windowed(true);
    let items = json!([{"source": 1, "seconds": 0.1}]);
    f.drop(1, "sources", items, json!({"at": 0.0, "track": null}));
    f.gesture(39, 2, "show_effects", json!([{"owner": "master"}]));
    f.gesture(
        39,
        3,
        "insert_effect",
        json!([{"owner": "master", "def": "verb"}]),
    );
    let undone = f.import(json!({"verb": "undo"}));
    assert!(
        f.editor().multitrack().master.effects.is_empty(),
        "one entry"
    );
    assert!(
        undone.effects.iter().any(|e| e["kind"] == "publish"),
        "the panel's rows moved: the window composed again"
    );
    let redone = f.import(json!({"verb": "redo"}));
    assert!(redone.effects.iter().any(|e| e["kind"] == "publish"));
}

/// **The effects' panel opens over the track in hand**, and never over the
/// master unless it is asked for: with none in hand it is the first track's.
/// The button of a track's header and of a box's name line opens it over that
/// track or that box, whatever is held.
#[test]
fn the_effects_panel_is_of_the_track_or_the_box_asked_for() {
    use clausters_document::NodeId;
    use clausters_document::multitrack::ChainOwner;
    let chain = |f: &Fixture, owner: ChainOwner| -> usize {
        let multitrack = f.editor().multitrack();
        multitrack.chain(owner).map_or(0, Vec::len)
    };
    let mut f = Fixture::new();
    let region = f.one_region("whose");
    f.windowed(true);
    let first = f.editor().multitrack().tracks[0].id;
    let rows = json!([first.0.to_string(), "", 100, 0, "track 9", "", 100, 0]);
    f.gesture(40, 1, "tracks", rows);
    let second = f.editor().multitrack().tracks[1].id;
    let insert = |f: &mut Fixture, seq: i64, owner: ChainOwner| {
        let before = chain(f, owner);
        f.gesture(39, seq, "insert_effect", json!([{"def": "verb"}]));
        assert_eq!(chain(f, owner), before + 1, "{owner:?}");
    };
    f.gesture(40, 2, "tracks_marked", json!([]));
    f.gesture(39, 3, "toggle_panel:effects", json!([]));
    insert(&mut f, 4, ChainOwner::Track(first));
    f.gesture(39, 5, "toggle_panel:effects", json!([]));
    f.gesture(40, 6, "tracks_marked", json!([second.0.to_string()]));
    f.gesture(39, 7, "toggle_panel:effects", json!([]));
    insert(&mut f, 8, ChainOwner::Track(second));
    f.gesture(39, 9, "toggle_panel:effects", json!([]));
    f.gesture(40, 10, "show_effects", json!([first.0.to_string()]));
    assert!(f.editor().effects_panel(), "the button opens it");
    insert(&mut f, 11, ChainOwner::Track(first));
    f.gesture(40, 12, "show_effects", json!([region.to_string()]));
    insert(&mut f, 13, ChainOwner::Region(NodeId(region)));
    f.gesture(39, 14, "show_effects", json!([{"owner": "master"}]));
    insert(&mut f, 15, ChainOwner::Master);
}

/// **A strip's effects follow an undo with the mixer alone shown**: each is a
/// widget of the strip, so the window is composed again.
#[test]
fn an_undone_insert_leaves_the_mixer_s_strip() {
    for owner in ["master", "track"] {
        let mut f = Fixture::new();
        f.one_region("undone strip");
        f.windowed(true);
        f.gesture(39, 2, "toggle_panel:mixer", json!([]));
        let owner = match owner {
            "track" => json!({"track": f.editor().multitrack().tracks[0].id.0}),
            master => json!(master),
        };
        let insert = json!([{"owner": owner, "def": "verb"}]);
        f.gesture(39, 3, "insert_effect", insert);
        for verb in ["undo", "redo"] {
            let walked = f.import(json!({ "verb": verb }));
            let publish = walked.effects.iter().any(|e| e["kind"] == "publish");
            assert!(publish, "{verb} over {owner}");
        }
    }
}

/// **A track a hand adds is what it holds**, whichever panel has the window
/// composed again by it, and the boxes held no longer are.
#[test]
fn a_track_added_by_a_hand_is_held_with_a_panel_open() {
    for panel in ["", "links", "mixer", "routing", "effects"] {
        let mut f = Fixture::new();
        let region = f.one_region("held");
        f.windowed(true);
        if !panel.is_empty() {
            f.gesture(39, 2, &format!("toggle_panel:{panel}"), json!([]));
        }
        let track = f.editor().multitrack().tracks[0].id.0.to_string();
        f.gesture(40, 3, "marked", json!([region.to_string()]));
        let rows = json!([track, "", 100, 0, "track 9", "", 100, 0]);
        f.gesture(40, 4, "tracks", rows);
        let made = f.editor().multitrack().tracks[1].id;
        assert_eq!(f.editor().held_tracks(), [made], "{panel}");
        let window = f.editor().clone().window(40, 41);
        let drawn = find(&window, &|n| n["id"] == 40).expect("the tracks");
        assert_eq!(drawn["held_tracks"], json!([made.0.to_string()]), "{panel}");
        assert_eq!(drawn["selected"], json!([]), "{panel}");
    }
}

/// **The effect chosen is chosen by its id**: a move undone leaves it the one
/// the panel shows, wherever it went back to; and **a name typed for a preset
/// is of the effect it was typed over**: with another chosen, or another
/// chain, there is no name and nothing to save.
#[test]
fn the_effect_chosen_and_its_preset_s_name_go_together() {
    let mut f = Fixture::new();
    let measured = f.open("chosen", 1);
    f.land(measured.run, Ok(()));
    let ids = f.windowed(true);
    let items = json!([{"source": 1, "seconds": 0.1}]);
    f.drop(1, "sources", items, json!({"at": 0.0, "track": null}));
    let track = f.editor().multitrack().tracks[0].id;
    let owner = json!({"track": track.0});
    f.gesture(39, 2, "toggle_panel:effects", json!([]));
    for (seq, owner) in [(3, &owner), (4, &owner), (5, &json!("master"))] {
        let insert = json!([{"owner": owner, "def": "verb"}]);
        f.gesture(39, seq, "insert_effect", insert);
    }
    f.gesture(39, 6, "show_effects", json!([{"owner": owner}]));
    let widget = |f: &Fixture, name: &str| {
        let window = f.editor().clone().window(40, 41);
        find(&window, &|n| n["id"] == ids[name])
            .expect("the panel's")
            .clone()
    };
    let keeps = |f: &Fixture| widget(f, "fx:preset:keep")["enabled"] == true;

    f.gesture(ids["fx:chain"], 7, "select", json!([0]));
    f.gesture(ids["fx:preset:name"], 8, "Big", json!([]));
    assert!(keeps(&f));
    f.gesture(ids["fx:down"], 9, "click", json!([]));
    assert_eq!(widget(&f, "fx:chain")["selected"], json!([1]));
    assert!(keeps(&f), "the same effect, moved");
    f.import(json!({"verb": "undo"}));
    assert_eq!(widget(&f, "fx:chain")["selected"], json!([0]));

    f.gesture(ids["fx:chain"], 10, "select", json!([1]));
    assert_eq!(widget(&f, "fx:preset:name")["value"], "");
    assert!(!keeps(&f), "nothing is typed for this one");
    f.gesture(ids["fx:preset:name"], 11, "Big", json!([]));
    f.gesture(39, 12, "show_effects", json!([{"owner": "master"}]));
    assert_eq!(widget(&f, "fx:preset:name")["value"], "");
    assert!(!keeps(&f), "nor for another chain's");
}

/// **A track's menu makes a track, a group or a folder beside it, at its
/// level**: below a group's last track the new track stays in the group,
/// below the group it goes after what the group holds, and a group or a
/// folder made so is empty; one edit each, and a script names the same.
#[test]
fn a_row_is_made_beside_a_track_at_its_level() {
    let mut f = Fixture::new();
    let measured = f.open("beside", 1);
    f.land(measured.run, Ok(()));
    f.windowed(true);
    let items = json!([{"source": 1, "seconds": 0.1}]);
    for seq in 1..=3 {
        f.drop(
            seq,
            "sources",
            items.clone(),
            json!({"at": 0.0, "track": null}),
        );
    }
    let tracks = |f: &Fixture| f.editor().multitrack().tracks.clone();
    let (a, b, c) = (tracks(&f)[0].id, tracks(&f)[1].id, tracks(&f)[2].id);
    f.gesture(39, 4, "make_group", json!([{"tracks": [a.0, b.0]}]));
    let group = tracks(&f)[0].id;
    // below the group's last track, from its header's menu: in the group
    f.gesture(40, 5, "add_track", json!([b.0.to_string(), 1]));
    let made = tracks(&f)[3].clone();
    assert_eq!(tracks(&f)[0].children, vec![a, b, made.id]);
    assert!(!made.is_folder());
    // below the group itself: after what it holds, at its level
    f.gesture(40, 6, "make_folder", json!([group.0.to_string(), 1]));
    let folder = tracks(&f)[4].clone();
    assert!(folder.is_folder() && folder.children.is_empty() && !folder.sums());
    assert_eq!(tracks(&f)[5].id, c);
    assert!(
        clausters_document::multitrack::routing::folder_of(&f.editor().multitrack(), folder.id)
            .is_none()
    );
    // above a track, by a script: a group there, summing, empty
    f.gesture(
        39,
        7,
        "make_group",
        json!([{"tracks": [], "beside": c.0, "below": false}]),
    );
    let made = tracks(&f)[5].clone();
    assert!(made.sums() && made.children.is_empty());
    assert_eq!(tracks(&f)[6].id, c);
    // each one edit
    f.import(json!({"verb": "undo"}));
    assert_eq!(tracks(&f)[5].id, c);
}

/// **A bus keeps its name whatever becomes of the others**: a group converted
/// to a folder takes its own away, and the ones added are called as they were.
#[test]
fn a_bus_added_keeps_its_name_when_another_goes() {
    let mut f = Fixture::new();
    let measured = f.open("buses", 1);
    f.land(measured.run, Ok(()));
    f.windowed(true);
    let items = json!([{"source": 1, "seconds": 0.1}]);
    f.drop(1, "sources", items, json!({"at": 0.0, "track": null}));
    let track = f.editor().multitrack().tracks[0].id.0;
    f.gesture(39, 2, "make_group", json!([{"tracks": [track]}]));
    f.gesture(39, 3, "add_bus", json!([]));
    f.gesture(39, 4, "add_bus", json!([{"name": ""}]));
    let names = |f: &Fixture| -> Vec<Option<String>> {
        let multitrack = f.editor().multitrack();
        multitrack.buses.iter().map(|b| b.name.clone()).collect()
    };
    let named = |name: &str| Some(name.to_string());
    let whole = [named("Group 1"), named("Bus 1"), named("Bus 2")];
    assert_eq!(names(&f), whole);
    let group = f.editor().multitrack().tracks[0].id.0;
    f.gesture(39, 5, "folder_sum", json!([{"track": group, "sum": false}]));
    assert_eq!(names(&f), whole[1..]);
    f.import(json!({"verb": "undo"}));
    assert_eq!(names(&f), whole);
    // its row deleted from its header, in one step of the history
    f.gesture(40, 6, "tracks", json!([track.to_string(), "", 80.0, 0.0]));
    assert_eq!(names(&f), whole[1..]);
    assert_eq!(f.editor().multitrack().tracks.len(), 1);
    f.import(json!({"verb": "undo"}));
    assert_eq!(names(&f), whole);
    assert_eq!(f.editor().multitrack().tracks.len(), 2);
}

/// **A track is named by its header or a script**, one edit, and a name
/// left empty gives it its kind's default; a track, a group or a folder
/// made is named so from the start.
#[test]
fn a_track_is_renamed_and_an_empty_name_gives_its_default() {
    let mut f = Fixture::new();
    let measured = f.open("rename", 1);
    f.land(measured.run, Ok(()));
    f.windowed(true);
    let items = json!([{"source": 1, "seconds": 0.1}]);
    f.drop(1, "sources", items, json!({"at": 0.0, "track": null}));
    let tracks = |f: &Fixture| f.editor().multitrack().tracks.clone();
    let a = tracks(&f)[0].id;
    f.gesture(40, 2, "add_track", json!([a.0.to_string(), 1]));
    let made = tracks(&f)[1].clone();
    assert!(
        made.name
            .as_deref()
            .is_some_and(|n| n.starts_with("Track "))
    );
    f.gesture(
        40,
        3,
        "rename_track",
        json!([made.id.0.to_string(), "Bass"]),
    );
    assert_eq!(tracks(&f)[1].name.as_deref(), Some("Bass"));
    f.gesture(
        39,
        4,
        "rename_track",
        json!([{"track": made.id.0, "name": ""}]),
    );
    let named = tracks(&f)[1].name.clone().expect("a default");
    assert!(named.starts_with("Track "), "{named}");
    f.gesture(39, 5, "make_folder", json!([{"tracks": [made.id.0]}]));
    let folder = tracks(&f)[1].clone();
    assert_eq!(folder.name.as_deref(), Some("Folder 1"));
    f.gesture(40, 6, "rename_track", json!([folder.id.0.to_string(), " "]));
    assert_eq!(tracks(&f)[1].name.as_deref(), Some("Folder 1"), "no edit");
    f.import(json!({"verb": "undo"}));
    assert_eq!(tracks(&f).len(), 2, "the folder undone");
}

/// **The three verbs over the multitrack's panels**, by name: shown,
/// hidden, switched, read by a client, and a name it has not refused with
/// the window as it was.
#[test]
fn the_panel_verbs_show_hide_and_switch_each_panel_by_name() {
    let mut f = Fixture::new();
    let measured = f.open("panels", 2);
    f.land(measured.run, Ok(()));
    f.windowed(true);
    let read = |f: &Fixture, name: &str| {
        crate::panels::shown(f.editor(), name).unwrap_or_else(|| panic!("{name}"))
    };
    let mut seq = 1;
    for name in [
        "sources",
        "inspector",
        "effects",
        "arrange",
        "mixer",
        "routing",
    ] {
        let before = read(&f, name);
        f.gesture(39, seq, &format!("toggle_panel:{name}"), json!([]));
        assert_eq!(read(&f, name), !before, "{name}");
        f.gesture(39, seq + 1, &format!("show_panel:{name}"), json!([]));
        assert!(read(&f, name), "{name}");
        f.gesture(39, seq + 2, &format!("hide_panel:{name}"), json!([]));
        assert!(!read(&f, name), "{name}");
        seq += 3;
    }
    f.gesture(39, seq, "show_panel:routing", json!([]));
    assert!(!read(&f, "mixer"), "a band of its own, beside the mixer's");
    let refused = f.gesture(39, seq + 1, "show_panel:events", json!([]));
    assert!(
        format!("{refused:?}").contains("no panel named events"),
        "{refused:?}"
    );
    let panels = crate::panels::read(f.editor());
    assert_eq!(panels["routing"], true);
    assert_eq!(panels["sources"], false);
}

/// **The tempo and the meters are written by verbs and by their panel**: a
/// tempo at a beat moves the regions placed in beats, a run of one field's
/// values is one entry, and the ruler counts by what was written.
#[test]
fn the_tempo_panel_writes_the_two_maps() {
    use clausters_document::multitrack::Timebase;
    let mut f = Fixture::new();
    let measured = f.open("tempo", 1);
    f.land(measured.run, Ok(()));
    let ids = f.windowed(true);
    let items = json!([{"source": 1, "seconds": 0.1}]);
    f.drop(1, "sources", items, json!({"at": 4.0, "track": null}));
    let mt = |f: &Fixture| f.editor().multitrack().clone();
    let mut tracks = mt(&f).tracks;
    tracks[0].timebase = Some(Timebase::Beats);
    edit(&mut f, json!({"intent": "settracks", "tracks": tracks}));

    f.gesture(39, 2, "set_tempo", json!([{"beat": 0.0, "tempo": 2.0}]));
    assert_eq!(mt(&f).tempo[0].tempo, 2.0);
    let region = |f: &Fixture| mt(f).tracks[0].take_lanes[0].regions[0].position.get();
    assert_eq!(region(&f), 2.0, "beat four, at two beats a second");
    f.gesture(
        39,
        3,
        "set_meter",
        json!([{"beat": 5.0, "beats": 3, "unit": 4}]),
    );
    assert_eq!((mt(&f).meter[0].at.0, mt(&f).meter[0].beats), (4.0, 3));

    f.gesture(39, 4, "toggle_panel:tempo", json!([]));
    let window = f.editor().clone().window(40, 41).to_string();
    assert!(window.contains("120 BPM"), "{window}");
    f.gesture(ids["tempo_list"], 5, "select", json!([0]));
    for (seq, bpm) in [(6, 121.0), (7, 122.0), (8, 90.0)] {
        f.gesture(ids["tempo_list:bpm"], seq, &bpm.to_string(), json!([]));
    }
    assert_eq!(mt(&f).tempo[0].tempo, 1.5);
    f.import(json!({"verb": "undo"}));
    assert_eq!(mt(&f).tempo[0].tempo, 2.0, "one entry");
    // after the tempo and the 4/4 it starts in, which no entry states
    f.gesture(ids["tempo_list"], 9, "select", json!([2]));
    f.click(ids["tempo_list:remove"], 10);
    assert!(mt(&f).meter.is_empty());
    f.gesture(39, 11, "remove_tempo", json!([{"beat": 0.0}]));
    assert!(mt(&f).tempo.is_empty());
    assert_eq!(region(&f), 4.0);
}

/// **Each tempo typed in the panel is one entry of the history.**
#[test]
fn a_tempo_typed_is_one_entry() {
    let mut f = Fixture::new();
    let measured = f.open("typed", 1);
    f.land(measured.run, Ok(()));
    f.windowed(true);
    f.gesture(39, 1, "toggle_panel:tempo", json!([]));
    let bpm = crate::tempo_panel::parameter(40, "tempo_list:bpm");
    for (seq, value) in [(2, 70.0), (3, 80.0), (4, 92.0)] {
        f.drags(&bpm, seq, &[(None, value)], None);
    }
    let tempo = |f: &Fixture| f.editor().multitrack().tempo[0].tempo * 60.0;
    let near = |a: f64, b: f64| assert!((a - b).abs() < 1e-6, "{a} and {b}");
    near(tempo(&f), 92.0);
    f.import(json!({"verb": "undo"}));
    near(tempo(&f), 80.0);
    f.import(json!({"verb": "redo"}));
    near(tempo(&f), 92.0);
}
