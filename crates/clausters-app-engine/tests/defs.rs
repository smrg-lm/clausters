//! **The defs an engine the application holds reads from disk**: a def another
//! program kept is played by its name, the one kept since included, and one
//! nobody kept is said.

#![cfg(feature = "synth")]

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use clausters::server::defstore::DefStore;
use clausters::server::engine::{BLOCK_SIZE, Engine, engine_pair};
use clausters_app_engine::app::App;
use clausters_app_engine::{AppEngine, EngineMedium};
use clausters_apps::editing::Editing;
use clausters_core::wire::ids::{IdShare, IdSpaces, ServerShape};
use clausters_core::wire::osc::{OscMessage, OscPacket, OscType, encode};
use clausters_document::events::{Event, EventSequence};
use clausters_editing::apply::Medium;
use clausters_editing::instance::Op;
use clausters_editing::notes_playback::NotesPlayback;
use serde_json::json;

const SR: f64 = 48_000.0;

/// A folder of the test's, gone with it.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Folder {
        let dir = std::env::temp_dir().join(format!("clausters-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Folder(dir)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A def that holds its output at `level`, kept in `folder` as a server keeps
/// one a script sent. Every level is as long as the others.
fn keep(folder: &Path, name: &str, level: &str) {
    DefStore::open(folder)
        .unwrap()
        .save_synthdef(name, spec(name, level).as_bytes())
        .unwrap();
}

fn spec(name: &str, level: &str) -> String {
    format!(
        r#"{{"name": "{name}", "ugens": [{{"kind": "Out", "inputs": [{{"const": 0.0}}, {{"const": {level}}}]}}]}}"#
    )
}

fn record(folder: &Path, name: &str) -> PathBuf {
    folder.join("defs/synthdefs").join(format!("{name}.json"))
}

fn notes(name: &str) -> EventSequence {
    EventSequence::new(vec![Event::new(
        0.0,
        json!({"instrument": name, "dur": 4.0}),
    )])
}

/// The loudest sample of `n` blocks, the application's turn after each.
fn peak(engine: &mut Engine, app: &Mutex<AppEngine>, n: usize) -> f32 {
    let mut out = vec![0.0f32; BLOCK_SIZE * 2];
    let mut peak = 0.0f32;
    for _ in 0..n {
        engine.process_block(&mut out);
        app.lock().unwrap().pump();
        peak = out
            .as_chunks::<2>()
            .0
            .iter()
            .fold(peak, |p, f| p.max(f[0].abs()));
    }
    peak
}

struct Played {
    engine: Engine,
    app: Arc<Mutex<AppEngine>>,
    ids: IdSpaces,
    playback: NotesPlayback<EngineMedium>,
}

impl Played {
    fn over(folders: &[PathBuf]) -> Played {
        let (engine, handle) = engine_pair(SR as f32, 2);
        let mut app = AppEngine::over(handle);
        app.keep_defs(folders);
        let app = Arc::new(Mutex::new(app));
        let mut ids = IdSpaces::new(ServerShape::DEFAULT, IdShare::WHOLE);
        let mut playback = NotesPlayback::in_medium(EngineMedium::new(Arc::clone(&app)));
        playback.alloc_transport(&mut ids).unwrap();
        Played {
            engine,
            app,
            ids,
            playback,
        }
    }

    /// The def [`keep`] keeps, sent by a client of the engine.
    fn send(&self, name: &str, level: &str) {
        let packet = encode(&OscPacket::Message(OscMessage {
            addr: "/def_send".into(),
            args: vec![
                OscType::String("synth".into()),
                OscType::Blob(spec(name, level).into_bytes()),
            ],
        }));
        let mut app = self.app.lock().unwrap();
        app.serve_local(&packet.unwrap(), 1);
        app.serve();
    }

    /// The level `sequence` sounds at when it is played from its start.
    fn play(&mut self, sequence: &EventSequence) -> f32 {
        self.playback
            .play(sequence, 0.0, SR, &mut self.ids)
            .unwrap();
        let level = peak(&mut self.engine, &self.app, 100);
        self.playback.stop(sequence, 0.0, SR);
        peak(&mut self.engine, &self.app, 100);
        level
    }

    fn unfound(&self) -> Vec<String> {
        let transport = self.playback.transport().unwrap() as usize;
        self.app.lock().unwrap().take_unfound(transport)
    }
}

/// **A def another program keeps is played**: one kept before the engine
/// opened, one kept since, and one kept again with another sound. A play with
/// nothing new reads no record, and a name nobody kept is told.
#[test]
fn a_play_has_the_def_as_it_is_kept_now() {
    let folder = Folder::new("app-defs");
    keep(&folder.0, "before", "0.25");
    let mut played = Played::over(std::slice::from_ref(&folder.0));
    assert_eq!(played.play(&notes("before")), 0.25);

    assert_eq!(played.play(&notes("since")), 0.0);
    assert_eq!(played.unfound(), ["since"]);
    assert!(played.unfound().is_empty(), "told once");
    keep(&folder.0, "since", "0.50");
    assert_eq!(played.play(&notes("since")), 0.5);
    assert!(played.unfound().is_empty());

    // the same file to look at is not read: its length and its time are the
    // ones it was read with
    let path = record(&folder.0, "since");
    let time = std::fs::metadata(&path).unwrap().modified().unwrap();
    keep(&folder.0, "since", "0.75");
    let file = std::fs::File::options().write(true).open(&path).unwrap();
    file.set_modified(time).unwrap();
    assert_eq!(played.play(&notes("since")), 0.5);
    file.set_modified(time + std::time::Duration::from_secs(1))
        .unwrap();
    assert_eq!(
        played.play(&notes("since")),
        0.75,
        "sent again, heard again"
    );
}

/// **A play that only resumes has the def as it is kept now**, with no data
/// given to its lane.
#[test]
fn a_resume_looks_its_defs_up_too() {
    let folder = Folder::new("app-defs-resume");
    let mut played = Played::over(std::slice::from_ref(&folder.0));
    let sequence = EventSequence::new(vec![Event::new(
        2.0,
        json!({"instrument": "late", "dur": 4.0}),
    )]);
    played
        .playback
        .play(&sequence, 0.0, SR, &mut played.ids)
        .unwrap();
    assert_eq!(peak(&mut played.engine, &played.app, 10), 0.0);
    assert_eq!(played.unfound(), ["late"]);
    played.playback.pause();
    peak(&mut played.engine, &played.app, 10);
    keep(&folder.0, "late", "0.50");
    played.playback.resume();
    assert_eq!(peak(&mut played.engine, &played.app, 1600), 0.5);
}

/// **The applications' own defs are theirs**: not written, and a record of the
/// same name is not read over them.
#[test]
fn an_application_s_own_def_is_not_the_store_s() {
    let folder = Folder::new("app-defs-own");
    let mut played = Played::over(std::slice::from_ref(&folder.0));
    let spec = json!({"name": "own", "ugens": [
        {"kind": "Out", "inputs": [{"const": 0.0}, {"const": 0.125}]}]});
    EngineMedium::new(Arc::clone(&played.app))
        .apply(
            vec![Op::Def {
                family: "synth".into(),
                spec,
            }],
            &mut played.ids,
        )
        .unwrap();
    assert!(!folder.0.join("defs").exists(), "nothing is written");
    keep(&folder.0, "own", "0.50");
    assert_eq!(played.play(&notes("own")), 0.125);
    played
        .app
        .lock()
        .unwrap()
        .keep_defs(std::slice::from_ref(&folder.0));
    assert_eq!(played.play(&notes("own")), 0.125);
}

/// **Another project's defs**: the ones of the one left are given up, and the
/// user's under both stay.
#[test]
fn the_engine_changes_its_folders() {
    let folder = Folder::new("app-defs-turn");
    let of = |name: &str| folder.0.join(name);
    keep(&of("user"), "both", "0.25");
    keep(&of("one"), "both", "0.50");
    keep(&of("one"), "alone", "0.50");
    let mut played = Played::over(&[of("one"), of("user")]);
    assert_eq!(played.play(&notes("both")), 0.5);
    assert_eq!(played.play(&notes("alone")), 0.5);
    // one a client sends is kept in the project, so it goes with it too
    played.send("sent", "0.50");
    assert!(record(&of("one"), "sent").exists());
    assert_eq!(played.play(&notes("sent")), 0.5);
    let told = |played: &Played, folders: &[PathBuf]| played.app.lock().unwrap().keep_defs(folders);
    told(&played, &[of("two"), of("user")]);
    assert_eq!(played.play(&notes("both")), 0.25);
    assert_eq!(played.play(&notes("alone")), 0.0);
    assert_eq!(played.unfound(), ["alone"]);
    assert_eq!(played.play(&notes("sent")), 0.0);
    told(&played, &[]);
    assert_eq!(played.play(&notes("both")), 0.0);
}

/// **A roll's window says which def nobody has**, when its play starts.
#[test]
fn a_roll_says_the_def_it_lacks() {
    let folder = Folder::new("app-defs-say");
    let (mut engine, handle) = engine_pair(SR as f32, 2);
    let mut held = AppEngine::over(handle);
    held.keep_defs(std::slice::from_ref(&folder.0));
    let mut app = App::new(Arc::new(Mutex::new(held)));
    let mut editing = Editing::new();
    app.hold(&mut editing);
    let opened = app.call(
        &mut editing,
        &json!({"verb": "openNotes", "key": "roll:lacks"}),
    );
    let member = opened["member"].as_u64().unwrap() as u32;
    for action in [
        json!({"verb": "open"}),
        json!({"verb": "handle", "call": {"verb": "loadrows",
            "keys": ["beat", "midinote", "sustain", "instrument"],
            "rows": [[0, 72, 0.25, "gone"]]}}),
        json!({"verb": "play"}),
    ] {
        let ran = app.act(&mut editing, member, action.clone(), 1, None);
        assert!(
            ran.end.as_ref().is_some_and(Result::is_ok),
            "{action}: {:?}",
            ran.end
        );
    }
    let mut out = vec![0.0f32; BLOCK_SIZE * 2];
    let mut said = Vec::new();
    for _ in 0..20 {
        engine.process_block(&mut out);
        said.extend(app.landed(&mut editing).into_iter().flat_map(|r| r.effects));
    }
    let reasons: Vec<_> = said.iter().filter(|e| e["kind"] == "say").collect();
    assert_eq!(reasons.len(), 1, "once: {said:?}");
    assert_eq!(
        reasons[0]["reason"],
        "no def is named \"gone\": its notes are silent"
    );
}

/// [`keep`], for a Faust def.
#[cfg(feature = "faust")]
fn keep_faust(folder: &Path, name: &str, level: &str) {
    use clausters::faust::cache::FaustRecord;
    use clausters::faust::compiler::CompilePayload;

    let source = CompilePayload::Source(format!("process = {level};"));
    FaustRecord::new(name, &source, String::new()).keep(&folder.join("defs/faustdefs"));
}

/// **A def still being compiled when its project is left is not the next
/// one's**: it lands and is nobody's, and the next one's of that name is.
#[cfg(feature = "faust")]
#[test]
fn a_faust_def_of_the_project_left_does_not_land_in_the_next() {
    let folder = Folder::new("app-defs-faust-left");
    let of = |name: &str| folder.0.join(name);
    keep_faust(&of("one"), "alone", "0.5");
    keep_faust(&of("one"), "both", "0.5");
    keep_faust(&of("two"), "both", "0.25");
    keep_faust(&of("two"), "last", "0.125");
    let mut played = Played::over(&[of("one")]);
    played.app.lock().unwrap().keep_defs(&[of("two")]);
    // the compiler takes them in turn, so this one is there after the rest
    for (name, level) in [("last", 0.125), ("both", 0.25), ("alone", 0.0)] {
        let start = std::time::Instant::now();
        let mut heard = 0.0;
        while heard == 0.0 && start.elapsed().as_secs() < 20 {
            heard = played.play(&notes(name));
            if level == 0.0 && played.unfound() == [name] {
                break;
            }
        }
        assert_eq!(heard, level, "{name}");
    }
}

/// **A play waits for the Faust def its notes name** to be compiled, and then
/// sounds it from its first note.
#[cfg(feature = "faust")]
#[test]
fn a_play_waits_for_its_faust_def() {
    let folder = Folder::new("app-defs-faust");
    let mut played = Played::over(std::slice::from_ref(&folder.0));
    keep_faust(&folder.0, "steady", "0.375");
    let sequence = notes("steady");
    played
        .playback
        .play(&sequence, 0.0, SR, &mut played.ids)
        .unwrap();
    let transport = played.playback.transport().unwrap() as usize;
    let at = |played: &Played| {
        let app = played.app.lock().unwrap();
        app.handle().current_transport_position(transport)
    };
    assert!(played.app.lock().unwrap().rolling(transport));
    let start = std::time::Instant::now();
    let mut heard = 0.0;
    while heard == 0.0 && start.elapsed().as_secs() < 20 {
        let before = at(&played);
        heard = peak(&mut played.engine, &played.app, 1);
        assert!(heard != 0.0 || before == 0, "it rolled before its def came");
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    assert_eq!(heard, 0.375);
    assert!(played.unfound().is_empty());
}

/// **The engine's defs are stamped**: a def sent changes the stamp, the same
/// name sent again changes it again, and nothing sent leaves it -- what a
/// catalog shown follows the defs by.
#[test]
fn a_def_sent_changes_the_stamp() {
    let folder = Folder::new("app-stamp");
    let played = Played::over(std::slice::from_ref(&folder.0));
    let stamp = || played.app.lock().unwrap().def_stamp();
    let empty = stamp();
    assert_eq!(stamp(), empty, "nothing sent");
    played.send("stamped", "0.25");
    let sent = stamp();
    assert_ne!(sent, empty, "a def came");
    played.send("stamped", "0.5");
    assert_ne!(stamp(), sent, "the same name sent again");
}

/// **A preset is kept in the engine's data folder**, the project's over the
/// user's, and what lists the defs is told to look again.
#[test]
fn a_preset_is_kept_beside_the_defs() {
    use clausters_app_engine::held::Readers;
    use clausters_apps::editing::held::HeldEngine;
    use clausters_document::multitrack::{Effect, presets::Preset};
    let (project, user) = (Folder::new("preset-project"), Folder::new("preset-user"));
    let played = Played::over(&[project.0.clone(), user.0.clone()]);
    let mut readers = Readers::new(Arc::clone(&played.app));
    let stamp = readers.def_stamp();
    let mut effect = Effect::new(1, "verb");
    effect.values.insert("room".into(), 0.9);
    readers
        .keep_preset(&Preset::of("Big", &effect, []))
        .unwrap();
    assert_ne!(readers.def_stamp(), stamp);
    assert_eq!(readers.presets()["verb"][0].values["room"], 0.9);
    assert!(project.0.join("presets/verb/Big.json").is_file());
    assert!(!user.0.join("presets").exists());

    let folderless = Played::over(&[]);
    let mut readers = Readers::new(Arc::clone(&folderless.app));
    assert!(readers.presets().is_empty());
    assert!(
        readers
            .keep_preset(&Preset::of("Big", &effect, []))
            .is_err()
    );
}
