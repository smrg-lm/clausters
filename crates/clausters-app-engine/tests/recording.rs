//! **A recording into the multitrack, over an engine driven by hand**: what
//! comes in at the input is a ramp that says the instant it came in at, so
//! each frame of a file, and each second of a region, names where it was
//! recorded. Notes are handed to the engine as a front hands a port's.

#![cfg(feature = "synth")]

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use clausters_app_engine::app::App;
use clausters_app_engine::device::EngineConfig;
use clausters_app_engine::{AppEngine, BLOCK_SIZE, Engine};
use clausters_apps::editing::{Editing, Member};
use clausters_core::wire::osc::OscType;
use clausters_document::NodeId;
use clausters_document::events::{Event, EventSequence};
use clausters_document::multitrack::{Multitrack, Region, TakeLane, Track};
use serde_json::{Value, json};

const SR: f64 = 48_000.0;
/// The window, whose multitrack is widget 7 and whose ruler is 8.
const WINDOW: i64 = 9;
/// How long the ramp is, in frames: longer than any test.
const RAMP: f64 = 1_048_576.0;

struct Rig {
    held: Arc<Mutex<AppEngine>>,
    engine: Engine,
    input: Box<dyn FnMut(f32)>,
    /// What a control bus says.
    control: Box<dyn Fn(usize) -> f32>,
    /// Input frames fed so far, which are the engine's samples.
    fed: u64,
    app: App,
    editing: Editing,
    member: u32,
    folder: PathBuf,
    /// What was refused, and what was told as news.
    said: Vec<String>,
    told: Vec<String>,
    /// Whether the window was told to close.
    closed: bool,
    /// The boxes the window draws as they are recorded, and the pieces it was
    /// told of them.
    growing: String,
    grown: Vec<Value>,
    /// How often a wait was shown.
    waits: usize,
}

impl Rig {
    /// A multitrack of two stereo tracks saved in a folder of its own.
    fn new(name: &str) -> Rig {
        let mut multitrack = Multitrack::new();
        for id in [1, 3] {
            multitrack
                .tracks
                .push(Track::new(NodeId(id), NodeId(id + 1)));
        }
        Rig::over(name, multitrack, &[])
    }

    /// What `request` opens, beside a folder of its own, over an engine that
    /// holds `defs`.
    fn opened(name: &str, request: Value, defs: &[&str]) -> Rig {
        let folder = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("recording-{name}"));
        // what a run of this test that failed left
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let (mut held, engine, mut ring) = AppEngine::detached_with_input(SR as f32, 2, 2);
        let buses = held.handle().control_buses().clone();
        assert_eq!(held.shape().inputs, 2, "and no bus of the window on them");
        held.set_inputs(2);
        for def in defs {
            let spec = serde_json::from_str(def).unwrap();
            held.translator().define_synth(spec).unwrap();
        }
        let held = Arc::new(Mutex::new(held));
        let mut app = App::new(Arc::clone(&held));
        let mut editing = Editing::new();
        app.hold(&mut editing);
        let opened = app.call(&mut editing, &request);
        let member = opened["member"].as_u64().expect("a member") as u32;
        Rig {
            held,
            engine,
            input: Box::new(move |sample| ring.push(sample).expect("room for a block")),
            control: Box::new(move |bus| buses.get(bus)),
            fed: 0,
            app,
            editing,
            member,
            folder,
            said: Vec::new(),
            told: Vec::new(),
            closed: false,
            growing: String::new(),
            grown: Vec::new(),
            waits: 0,
        }
    }

    /// `sequence` open in a roll.
    fn roll(name: &str, sequence: &EventSequence) -> Rig {
        let request = json!({"verb": "openNotes", "key": "roll", "sequence": sequence,
            "rate": SR, "editable": true, "midi_in": true});
        let mut rig = Rig::opened(name, request, &[]);
        rig.act(json!({"verb": "open"}));
        for call in [
            json!({"verb": "window", "widget": 7}),
            json!({"verb": "sync", "window": WINDOW}),
        ] {
            rig.act(json!({"verb": "set", "call": call}));
        }
        rig
    }

    /// `multitrack` saved in a folder of its own, over an engine that holds
    /// `defs`.
    fn over(name: &str, multitrack: Multitrack, defs: &[&str]) -> Rig {
        let request =
            json!({"verb": "openMultitrack", "key": "mt", "multitrack": multitrack, "rate": SR});
        let mut rig = Rig::opened(name, request, defs);
        let path = rig.folder.join("multitrack.json");
        rig.act(json!({"verb": "open", "saveTo": path}));
        for call in [
            json!({"verb": "window", "widget": 7, "ruler": 8}),
            json!({"verb": "setWindow", "window": WINDOW}),
        ] {
            rig.act(json!({"verb": "verb", "call": call}));
        }
        rig
    }

    fn act(&mut self, action: Value) {
        let ran = self
            .app
            .act(&mut self.editing, self.member, action.clone(), 1, None);
        assert!(
            ran.end.as_ref().is_none_or(Result::is_ok),
            "{action}: {:?}",
            ran.end
        );
        self.heard(&ran.effects);
    }

    fn heard(&mut self, effects: &[Value]) {
        self.closed |= effects.iter().any(|e| e["kind"] == "closeWindow");
        self.waits += effects.iter().filter(|e| e["kind"] == "progress").count();
        for props in effects.iter().filter(|e| e["kind"] == "set") {
            if let Some(names) = props["props"]["growing"].as_str() {
                self.growing = names.into();
            }
            if let Some(pieces) = props["props"]["grown"].as_array() {
                self.grown.extend(pieces.iter().cloned());
            }
        }
        for said in effects.iter().filter(|e| e["kind"] == "say") {
            let line = said["reason"].as_str().unwrap().to_string();
            match said["news"] == true {
                true => self.told.push(line),
                false => self.said.push(line),
            }
        }
    }

    /// A window's verb, as its menu or a script sends it.
    fn verb(&mut self, verb: &str, args: Value) {
        let version = self.editing.version();
        self.act(json!({"verb": "event", "addr": "/gui_event",
            "args": [WINDOW, 0, version, verb, args.to_string()]}));
    }

    /// The window as the work's only holder, with a form to ask in.
    fn asks(&mut self) {
        let form = json!({"dialog": 60, "save": 61, "discard": 62, "cancel": 63});
        self.act(json!({"verb": "verb", "call":
            {"verb": "sync", "asks": true, "closeForm": form}}));
    }

    /// A button of that form pressed.
    fn click(&mut self, button: i32) {
        let version = self.editing.version();
        self.act(json!({"verb": "event", "addr": "/gui_event",
            "args": [button, 0, version, "click"]}));
    }

    /// Track 1 armed and `secs` recorded on it, the recording going on.
    fn recorded(&mut self, secs: f64) {
        self.verb("arm", json!({"track": 1}));
        self.verb("record", json!({}));
        self.blocks(blocks_of(secs));
    }

    fn unsaved(&self) -> bool {
        let title = self.editing.window_title(self.member).unwrap();
        title.starts_with('*')
    }

    fn transport(&mut self) -> usize {
        let read = self.app.query(&mut self.editing, self.member, "transport");
        read["transport"].as_u64().expect("a transport") as usize
    }

    /// The span the window draws as being recorded.
    fn drawn(&self) -> Value {
        let Some(Member::Multitrack(editor)) = self.editing.member(self.member) else {
            panic!("a multitrack member");
        };
        editor.picture(7)["recording"].clone()
    }

    /// How many regions the file holds.
    fn filed(&self) -> usize {
        let text = std::fs::read_to_string(self.folder.join("multitrack.json")).unwrap();
        text.matches("\"position\"").count()
    }

    /// `n` blocks, the application's turn after each and one before them, when
    /// the engine has taken in nothing of what was just asked.
    fn blocks(&mut self, n: usize) -> f32 {
        let mut out = vec![0.0f32; BLOCK_SIZE * 2];
        let mut peak = 0.0f32;
        self.turn();
        for _ in 0..n {
            for _ in 0..BLOCK_SIZE {
                let ramp = (self.fed as f64 / RAMP) as f32;
                (self.input)(ramp);
                (self.input)(-ramp);
                self.fed += 1;
            }
            self.engine.process_block(&mut out);
            peak = out.iter().fold(peak, |p, s| p.max(s.abs()));
            self.turn();
            std::thread::sleep(Duration::from_micros(100));
        }
        peak
    }

    /// What its MIDI outputs sent since this was last asked, by port.
    fn sent(&self) -> Vec<(String, Vec<u8>)> {
        let sent = self.held.lock().unwrap().midi_sent();
        (sent.into_iter())
            .map(|sent| (sent.port.to_string(), sent.bytes))
            .collect()
    }

    /// The application's turn.
    fn turn(&mut self) {
        for ran in self.app.landed(&mut self.editing) {
            self.heard(&ran.effects);
        }
    }

    /// A message that comes now, at an input nobody chose.
    fn midi(&mut self, bytes: [u8; 3]) {
        self.midi_at("Any", bytes);
    }

    /// A message of the MIDI input `from`, that comes now.
    fn midi_at(&mut self, from: &str, bytes: [u8; 3]) {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap();
        (self.held.lock().unwrap()).midi_in(&bytes, now.as_secs_f64(), Some(from));
    }

    /// A note of `key` struck after `before` seconds and held for `secs`.
    fn play(&mut self, key: u8, before: f64, secs: f64) {
        self.blocks(blocks_of(before));
        self.midi([0x90, key, 100]);
        self.blocks(blocks_of(secs));
        self.midi([0x80, key, 0]);
    }

    /// The notes `region` shows, each its second on the timeline, its key and
    /// how long it is.
    fn notes(&self, region: &Region) -> Vec<(f64, f64, f64)> {
        let Some(Member::Multitrack(editor)) = self.editing.member(self.member) else {
            panic!("a multitrack member");
        };
        let window = region.content.as_window().unwrap();
        let shared = editor.sequence(window.source.source).expect("a sequence");
        let placed = clausters_editing::notes_playback::placed(&shared.lock().unwrap());
        let at = region.position.0 - window.start;
        (placed.events.iter())
            .map(|e| {
                (
                    e.start + at,
                    e.keys["midinote"].as_f64().unwrap(),
                    e.end - e.start,
                )
            })
            .collect()
    }

    /// The notes of the roll: each its beat, its key and how long it is held.
    fn rolled(&self) -> Vec<(f64, f64, f64)> {
        let Some(Member::Notes(editor)) = self.editing.member(self.member) else {
            panic!("a roll");
        };
        let sequence = editor.sequence().lock().unwrap();
        (sequence.events.iter())
            .map(|e| {
                let key = e.data.0["midinote"].as_f64().unwrap();
                (e.at.0, key, e.sustain())
            })
            .collect()
    }

    /// Whether a meter stands at what comes in, which nothing else plays.
    fn metered(&self) -> bool {
        let now = (self.fed as f64 / RAMP) as f32;
        (0..8192).any(|bus| ((self.control)(bus) - now).abs() < now * 0.05)
    }

    fn multitrack(&self) -> Multitrack {
        let Some(Member::Multitrack(editor)) = self.editing.member(self.member) else {
            panic!("a multitrack member");
        };
        editor.multitrack().clone()
    }

    /// How many tracks made again ring out.
    fn ringing(&self) -> usize {
        let tree = self.held.lock().unwrap().translator().query_tree(0, 0);
        let called =
            |arg: &OscType| matches!(arg, OscType::String(name) if name.contains("ringing"));
        tree.unwrap().iter().filter(|arg| called(arg)).count()
    }

    /// The transport stopped and what it recorded landed.
    fn stop(&mut self) {
        self.act(json!({"verb": "stop", "mark": 0.0}));
        self.settle();
    }

    /// Blocks until `done`, while the transport may roll on.
    fn until(&mut self, done: impl Fn(&Rig) -> bool) {
        // what lands is written on threads of their own, in their own time
        let since = std::time::Instant::now();
        while since.elapsed().as_secs() < 10 {
            if done(self) {
                return;
            }
            self.blocks(20);
            std::thread::sleep(Duration::from_millis(1));
        }
        panic!("it never came to be: {:?}", self.said);
    }

    fn settle(&mut self) {
        for _ in 0..80 {
            self.blocks(20);
            if !self.app.busy() {
                return;
            }
        }
        panic!("the recording never landed: {:?}", self.said);
    }

    /// The file `region` is a window of, and the frame it starts on.
    fn read(&self, region: &Region, name: &str) -> (Vec<f32>, usize) {
        let bytes = std::fs::read(self.made_for("audio", name).unwrap()).unwrap();
        let at = bytes.windows(4).position(|w| w == b"data").unwrap() + 8;
        let stated = u32::from_le_bytes(bytes[at - 4..at].try_into().unwrap());
        assert_eq!(stated as usize, bytes.len() - at, "a file closed whole");
        let samples = bytes[at..]
            .as_chunks::<4>()
            .0
            .iter()
            .map(|b| f32::from_le_bytes(*b))
            .collect();
        let start = region.content.as_window().unwrap().start;
        (samples, (start * SR).round() as usize)
    }

    /// The one file recorded on the track called `name`, which is named by it
    /// and by when it was made.
    fn made_for(&self, folder: &str, name: &str) -> Option<std::path::PathBuf> {
        let named = |path: &std::path::Path| {
            let stem = path.file_stem().unwrap().to_string_lossy().into_owned();
            let made = stem.strip_prefix(name).and_then(|s| s.strip_prefix('-'));
            made.is_some_and(|made| {
                made.len() == 15 && made.chars().all(|c| c == '-' || c.is_ascii_digit())
            })
        };
        let files = std::fs::read_dir(self.folder.join(folder)).ok()?;
        let mut files = files.map(|entry| entry.unwrap().path());
        files.find(|path| named(path))
    }

    /// The instant the frame `into` seconds into `region` came in, in the
    /// engine's samples.
    fn came_in(&self, region: &Region, name: &str, into: f64) -> i64 {
        let (samples, start) = self.read(region, name);
        let frame = start + (into * SR).round() as usize;
        assert_eq!(samples[2 * frame], -samples[2 * frame + 1], "two channels");
        (f64::from(samples[2 * frame]) * RAMP).round() as i64
    }

    fn clear(self) {
        let folder = self.folder.clone();
        drop(self);
        // the folder this test made
        std::fs::remove_dir_all(folder).unwrap();
    }
}

fn comp(multitrack: &Multitrack, track: usize) -> &TakeLane {
    multitrack.tracks[track].active_take_lane().unwrap()
}

/// How many of the engine's samples a second is.
fn blocks_of(secs: f64) -> usize {
    (secs * SR / BLOCK_SIZE as f64).round() as usize
}

#[test]
fn a_recording_lands_where_it_was_played() {
    let mut rig = Rig::new("plain");
    // nothing armed: it says so and nothing rolls
    rig.verb("record", json!({}));
    assert_eq!(rig.said, ["no track is armed"]);
    rig.said.clear();
    rig.verb("arm", json!({"track": 1}));
    rig.act(json!({"verb": "locate", "at": 1.0}));
    rig.verb("record", json!({}));
    let began = rig.fed;
    rig.blocks(blocks_of(0.5));
    assert!(rig.metered(), "the track's meter shows what comes in");
    rig.blocks(blocks_of(1.0));
    rig.stop();
    assert!(rig.said.is_empty(), "{:?}", rig.said);
    assert!(rig.app.take_recorded(), "whoever holds the window is told");
    assert!(!rig.app.take_recorded(), "once");
    let multitrack = rig.multitrack();
    let lane = comp(&multitrack, 0);
    assert_eq!(lane.regions.len(), 1, "one region, on the armed track");
    assert!(comp(&multitrack, 1).regions.is_empty());
    assert_eq!(multitrack.tracks[0].take_lanes.len(), 1, "a first take");
    let region = &lane.regions[0];
    assert!((region.position.0 - 1.0).abs() < 1e-6);
    assert!((region.length.0 - 1.5).abs() < 0.05, "{:?}", region.length);
    // the pass rolled in one of the first blocks, and from there on the file
    // is what came in, frame for frame
    let first = rig.came_in(region, "Track 1", 0.0);
    assert!((first - began as i64).abs() <= 4 * BLOCK_SIZE as i64);
    assert_eq!(
        rig.came_in(region, "Track 1", 1.0) - first,
        SR as i64,
        "nothing dropped"
    );
    // one undo takes it back
    rig.act(json!({"verb": "undo"}));
    assert!(comp(&rig.multitrack(), 0).regions.is_empty());
    rig.clear();
}

#[test]
fn a_take_under_way_is_unsaved_work() {
    let mut rig = Rig::new("unsaved");
    rig.asks();
    rig.act(json!({"verb": "save"}));
    rig.settle();
    assert!(!rig.unsaved());
    rig.recorded(0.5);
    assert!(rig.unsaved(), "as it is recorded");
    rig.verb("close", json!({}));
    assert!(!rig.closed, "a close asks");
    assert_eq!(rig.drawn(), json!([]), "and ends it");
    assert!(rig.unsaved(), "as it lands");
    rig.click(61);
    assert!(!rig.closed, "nothing is written before it lands");
    rig.until(|rig| rig.closed);
    assert_eq!(rig.filed(), 1, "the save has the take");
    rig.clear();
}

/// **Nothing interrupts a recording**: the engine asked to run with something
/// else meanwhile says no, and the take lands whole.
#[test]
fn an_engine_is_not_booted_again_under_a_recording() {
    let mut rig = Rig::new("reopen");
    rig.recorded(0.5);
    let config = EngineConfig {
        sample_rate: Some(96_000),
        ..EngineConfig::default()
    };
    let (taken, ran) = rig.app.reopen(&mut rig.editing, &config);
    assert!(taken.unwrap_err().contains("being recorded"));
    assert!(ran.is_empty(), "no member was touched");
    rig.blocks(blocks_of(0.5));
    rig.stop();
    let multitrack = rig.multitrack();
    let region = &comp(&multitrack, 0).regions[0];
    assert!((region.length.0 - 1.0).abs() < 0.05, "{:?}", region.length);
    rig.clear();
}

#[test]
fn a_save_takes_in_what_was_being_recorded() {
    let mut rig = Rig::new("save");
    rig.asks();
    rig.recorded(0.5);
    rig.act(json!({"verb": "save"}));
    assert!(rig.unsaved());
    rig.until(|rig| !rig.unsaved());
    assert_eq!(rig.filed(), 1);
    rig.clear();
}

#[test]
fn a_kept_window_closes_once_the_take_landed() {
    let mut rig = Rig::new("kept");
    rig.recorded(0.5);
    rig.verb("close", json!({}));
    assert!(!rig.closed);
    rig.settle();
    assert!(rig.closed);
    assert_eq!(comp(&rig.multitrack(), 0).regions.len(), 1);
    rig.clear();
}

#[test]
fn an_undo_never_takes_the_edit_before_a_recording() {
    let mut rig = Rig::new("undo");
    rig.verb("record_safe", json!({"track": 3, "on": true}));
    rig.recorded(0.5);
    rig.act(json!({"verb": "stop", "mark": 0.0}));
    rig.act(json!({"verb": "undo"}));
    assert!(
        rig.multitrack().tracks[1].record_safe,
        "refused as it lands"
    );
    rig.settle();
    assert_eq!(comp(&rig.multitrack(), 0).regions.len(), 1);
    rig.act(json!({"verb": "undo"}));
    assert!(comp(&rig.multitrack(), 0).regions.is_empty());
    assert!(rig.multitrack().tracks[1].record_safe);
    rig.clear();
}

/// **While one rolls, an undo takes back what was done since it began** and
/// nothing before, which is said.
#[test]
fn an_undo_while_recording_stops_at_where_it_began() {
    let mut rig = Rig::new("undo-rolling");
    rig.verb("record_safe", json!({"track": 3, "on": true}));
    rig.recorded(0.2);
    rig.verb("record_safe", json!({"track": 3, "on": false}));
    assert!(!rig.multitrack().tracks[1].record_safe);
    rig.act(json!({"verb": "undo"}));
    assert!(rig.multitrack().tracks[1].record_safe, "made meanwhile");
    assert!(rig.said.is_empty(), "{:?}", rig.said);
    rig.act(json!({"verb": "undo"}));
    assert!(rig.multitrack().tracks[1].record_safe, "made before");
    assert_eq!(
        rig.said,
        ["end the recording to undo what was done before it"]
    );
    rig.act(json!({"verb": "go_to_state", "state": 0}));
    assert!(rig.multitrack().tracks[1].record_safe);
    rig.stop();
    rig.act(json!({"verb": "undo"}));
    rig.act(json!({"verb": "undo"}));
    assert!(!rig.multitrack().tracks[1].record_safe);
    rig.clear();
}

#[test]
fn a_recording_dropped_with_its_file_is_drawn_no_more() {
    let mut rig = Rig::new("dropped");
    rig.recorded(0.2);
    assert_ne!(rig.drawn(), json!([]));
    rig.act(json!({"verb": "new_file"}));
    assert_eq!(rig.drawn(), json!([]));
    rig.blocks(40);
    assert_eq!(rig.drawn(), json!([]));
    rig.clear();
}

/// An effect that gives what it is given 512 samples later, and says so.
const LATE: &str = r#"{
    "name": "late",
    "controls": [{"name": "in", "default": 0.0}, {"name": "out", "default": 0.0}],
    "ugens": [
        {"kind": "In", "inputs": [{"control": 0}]},
        {"kind": "FFT", "inputs": [{"ugen": 0}, {"const": 1.0}], "fft_size": 512},
        {"kind": "IFFT", "inputs": [{"ugen": 1}]},
        {"kind": "ReplaceOut", "inputs": [{"control": 1}, {"ugen": 2}]}
    ]
}"#;

/// **A recording along an effect that is late lands where it was heard**:
/// everything comes out later by what the effect takes, the metronome too, so
/// what is played along with it is read that much later.
#[test]
fn a_recording_counts_what_the_effects_add() {
    const LATENCY: i64 = 512;
    let mut multitrack = Multitrack::new();
    for id in [1, 3] {
        multitrack
            .tracks
            .push(Track::new(NodeId(id), NodeId(id + 1)));
    }
    multitrack.tracks[1].effects = vec![clausters_document::multitrack::Effect::new(1, "late")];
    let mut rig = Rig::over("late", multitrack, &[LATE]);
    rig.verb("arm", json!({"track": 1}));
    rig.verb("metronome", json!({}));
    rig.act(json!({"verb": "locate", "at": 0.0}));
    rig.verb("record", json!({}));
    let began = rig.fed as i64;
    let slack = 4 * BLOCK_SIZE as i64;
    while rig.blocks(1) < 1e-3 {
        assert!((rig.fed as i64) < began + 48_000, "no click");
    }
    let click = rig.fed as i64 - began;
    assert!((LATENCY..=LATENCY + slack).contains(&click), "{click}");
    rig.blocks(blocks_of(1.0));
    rig.stop();
    assert!(rig.said.is_empty(), "{:?}", rig.said);
    let multitrack = rig.multitrack();
    let region = &comp(&multitrack, 0).regions[0];
    assert!(region.position.0.abs() < 1e-6, "{region:?}");
    let first = rig.came_in(region, "Track 1", 0.0) - began;
    assert!((LATENCY..=LATENCY + slack).contains(&first), "{first}");
    assert!(
        (first - click).abs() <= BLOCK_SIZE as i64,
        "{first}, {click}"
    );
    rig.clear();
}

/// **An effect taken out as it records counts until then**: the take is cut
/// there, and each side of it reads what came in as its own second was heard.
#[test]
fn a_latency_that_changes_as_it_records_is_counted_from_there() {
    const LATENCY: i64 = 512;
    let mut multitrack = Multitrack::new();
    for id in [1, 3] {
        multitrack
            .tracks
            .push(Track::new(NodeId(id), NodeId(id + 1)));
    }
    multitrack.tracks[1].effects = vec![clausters_document::multitrack::Effect::new(1, "late")];
    let mut rig = Rig::over("moved", multitrack, &[LATE]);
    rig.verb("arm", json!({"track": 1}));
    rig.act(json!({"verb": "locate", "at": 0.0}));
    rig.verb("record", json!({}));
    rig.blocks(blocks_of(1.0));
    rig.verb("remove_effect", json!({"owner": {"track": 3}, "effect": 1}));
    rig.blocks(blocks_of(1.0));
    rig.stop();
    assert!(rig.said.is_empty(), "{:?}", rig.said);
    let multitrack = rig.multitrack();
    let regions = &comp(&multitrack, 0).regions;
    let [before, after] = &regions[..] else {
        panic!("cut once: {regions:?}");
    };
    assert_eq!(before.end(), after.position);
    // it counts until it has faded out and is let go of, a tenth of a second on
    assert!((after.position.0 - 1.1).abs() < 0.05, "{after:?}");
    // what came in as the timeline's zero was played, by each side
    let zero = |region: &Region, into: f64| {
        let at = ((region.position.0 + into) * SR).round() as i64;
        rig.came_in(region, "Track 1", into) - at
    };
    let gone = zero(before, 0.5) - zero(after, 0.5);
    assert!((gone - LATENCY).abs() <= 1, "{gone}");
    rig.clear();
}

/// **A hand's pass is written where it was heard**, after an effect that is
/// late: the level brought up as it plays comes up at the same instant of the
/// sound when the curve it left is played.
#[test]
fn a_pass_written_after_a_late_effect_is_heard_where_the_hand_was() {
    use clausters_document::multitrack::{Automation, AutomationMode};
    use clausters_document::timebase::Second;
    use clausters_document::{Opaque, Point};
    let mut multitrack = Multitrack::new();
    let mut track = Track::new(NodeId(1), NodeId(2));
    track.effects = vec![clausters_document::multitrack::Effect::new(1, "late")];
    track.automation_mode = Some(AutomationMode::Latch);
    let mut gain = Automation::new(NodeId(9), Opaque(json!({"port": "gain"})));
    gain.points = vec![Point {
        at: Second(0.0),
        value: 0.0,
        data: Opaque::none(),
    }];
    track.automation = vec![gain];
    multitrack.tracks.push(track);
    let mut rig = Rig::over("pass", multitrack, &[LATE]);
    // a ramp that starts at nothing is heard once it has grown
    rig.blocks(blocks_of(1.0));
    rig.recorded(1.0);
    rig.stop();
    rig.blocks(blocks_of(0.2));
    let id = {
        let Some(Member::Multitrack(editor)) = rig.editing.member(rig.member) else {
            panic!("a multitrack member");
        };
        let named = editor.picture(7)["params"].clone();
        let named = named.as_array().expect("the header's controls").clone();
        let at = named.iter().position(|v| v == "gain").expect("its level");
        named[at + 1].clone()
    };
    let hand = |rig: &mut Rig, tag: &str, value: Value| {
        let version = rig.editing.version();
        rig.act(json!({"verb": "event", "addr": "/gui_event",
            "args": [id, 0, version, tag, value]}));
    };
    let play = |rig: &mut Rig| {
        rig.act(json!({"verb": "play", "range": null, "looping": false}));
    };
    // where the transport is as it is first heard, in blocks: a play takes
    // what the machine gives it to start, which is no part of where the pass is
    let transport = rig.transport();
    let heard = |rig: &mut Rig| {
        let found = (0..blocks_of(0.8)).any(|_| rig.blocks(1) > 1e-3);
        assert!(found, "it is heard");
        let held = rig.held.lock().unwrap();
        held.transport_position(transport) / BLOCK_SIZE as u64
    };
    play(&mut rig);
    let held = rig.blocks(blocks_of(0.4));
    assert!(held < 1e-3, "the curve holds it down");
    hand(&mut rig, "begin", json!(7));
    hand(&mut rig, "value", json!(1.0));
    let by_hand = heard(&mut rig);
    hand(&mut rig, "end", json!(7));
    rig.stop();
    rig.blocks(blocks_of(0.2));
    let points = &rig.multitrack().tracks[0].automation[0].points;
    assert!(points.iter().any(|p| p.value == 1.0), "{points:?}");
    play(&mut rig);
    let by_curve = heard(&mut rig);
    let apart = by_hand.abs_diff(by_curve);
    assert!(apart <= 3, "{by_hand} by hand, {by_curve} by its curve");
    rig.clear();
}

/// An effect that gives what it is given 0.3 s later, and says nothing of it.
const ECHO: &str = r#"{
    "name": "echo",
    "controls": [{"name": "in", "default": 0.0}, {"name": "out", "default": 0.0}],
    "ugens": [
        {"kind": "In", "inputs": [{"control": 0}]},
        {"kind": "DelayN", "inputs": [{"ugen": 0}, {"const": 0.3}], "max_delay": 0.5},
        {"kind": "ReplaceOut", "inputs": [{"control": 1}, {"ugen": 1}]}
    ]
}"#;

/// **What an effect still had to sound is of the pass it was in**: a play
/// begins from silence wherever the last one stopped, and a pass that was
/// paused goes on with it.
#[test]
fn a_tail_is_heard_after_a_pause_and_not_in_the_next_play() {
    let mut multitrack = Multitrack::new();
    (multitrack.tracks).push(Track::new(NodeId(1), NodeId(2)));
    multitrack.tracks[0].effects = vec![clausters_document::multitrack::Effect::new(1, "echo")];
    let mut rig = Rig::over("tail", multitrack, &[ECHO]);
    // a ramp that starts at nothing is heard once it has grown
    rig.blocks(blocks_of(1.0));
    rig.recorded(0.25);
    rig.stop();
    let from = |rig: &mut Rig, at: f64| {
        rig.act(json!({"verb": "play", "range": [at, at + 1.0], "looping": false}));
    };
    from(&mut rig, 0.0);
    assert!(rig.blocks(blocks_of(0.27)) < 1e-4, "the echo is late");
    rig.act(json!({"verb": "pause"}));
    rig.blocks(40);
    rig.act(json!({"verb": "play", "range": null, "looping": false}));
    assert!(rig.blocks(blocks_of(0.1)) > 1e-3, "a pause keeps the tail");
    rig.stop();
    from(&mut rig, 4.0);
    assert!(rig.blocks(blocks_of(0.5)) < 1e-4, "a play begins silent");
    rig.clear();
}

/// **What an effect still had to sound goes on as its track is made another
/// width**: the graph it was rings out beside the new one, follows the track's
/// mute, and is freed once it is silent.
#[test]
fn a_tail_goes_on_as_its_track_is_made_wider() {
    for muted in [false, true] {
        let mut multitrack = Multitrack::new();
        (multitrack.tracks).push(Track::new(NodeId(1), NodeId(2)));
        multitrack.tracks[0].effects = vec![clausters_document::multitrack::Effect::new(1, "echo")];
        let mut rig = Rig::over("wider", multitrack, &[ECHO]);
        rig.verb("record_inputs", json!({"track": 1, "inputs": [0]}));
        rig.blocks(blocks_of(1.0));
        rig.recorded(0.25);
        rig.stop();
        rig.act(json!({"verb": "play", "range": [0.0, 20.0], "looping": false}));
        assert!(rig.blocks(blocks_of(0.27)) < 1e-4, "the echo is late");
        let Some(Member::Multitrack(editor)) = rig.editing.member(rig.member) else {
            panic!("a multitrack member");
        };
        let shared = editor.shared();
        shared.lock().unwrap().tracks[0].take_lanes[0].regions[0].pan = 0.5;
        rig.act(json!({"verb": "sound"}));
        rig.blocks(1);
        assert_eq!(rig.ringing(), 1);
        if muted {
            shared.lock().unwrap().tracks[0].muted = true;
            rig.act(json!({"verb": "sound"}));
        }
        rig.blocks(blocks_of(0.05));
        let heard = rig.blocks(blocks_of(0.15));
        assert_eq!(heard > 1e-3, !muted, "{heard}");
        rig.blocks(blocks_of(9.0));
        assert_eq!(rig.ringing(), 0, "silent, and freed");
        rig.clear();
    }
}

/// An effect that sounds over nothing: what it is given and a quarter.
const HUM: &str = r#"{
    "name": "hum",
    "controls": [{"name": "in", "default": 0.0}, {"name": "out", "default": 0.0}],
    "ugens": [
        {"kind": "In", "inputs": [{"control": 0}]},
        {"kind": "BinaryOpUGen", "op": "add", "inputs": [{"ugen": 0}, {"const": 0.25}]},
        {"kind": "ReplaceOut", "inputs": [{"control": 1}, {"ugen": 1}]}
    ]
}"#;

/// **What was left out for want of buses is heard on the next play** once a
/// track removed while the multitrack played made room for it, and not over
/// the pass it was removed in.
#[test]
fn a_play_makes_what_there_is_room_for_again() {
    let mut multitrack = Multitrack::new();
    for n in 0..200 {
        (multitrack.tracks).push(Track::new(NodeId(1 + 2 * n), NodeId(2 + 2 * n)));
    }
    let last = multitrack.tracks.last_mut().unwrap();
    last.effects = vec![clausters_document::multitrack::Effect::new(1, "hum")];
    let mut rig = Rig::over("room", multitrack, &[HUM]);
    rig.blocks(20);
    let short = |line: &String| line.starts_with("not all of it is heard") && line.contains("bus");
    assert!(rig.told.iter().any(short), "{:?}", rig.told);
    let play = json!({"verb": "play", "range": [0.0, 20.0], "looping": false});
    rig.act(play.clone());
    assert_eq!(rig.blocks(100), 0.0, "the last track has no room");
    let left = json!(rig.multitrack().tracks[100..]);
    rig.act(json!({"verb": "handle", "label": "edit", "call":
        {"verb": "apply", "intent": {"intent": "settracks", "tracks": left}}}));
    assert_eq!(rig.multitrack().tracks.len(), 100);
    assert_eq!(rig.blocks(100), 0.0, "nothing is made again over a pass");
    rig.stop();
    rig.act(play);
    let heard = rig.blocks(100);
    assert!(heard > 0.1, "{heard}");
    rig.clear();
}

/// **What an effect makes of nothing is no tail**: the track's own makes it
/// too, so the one that rings out beside it fades out, and is heard once.
#[test]
fn what_an_effect_makes_of_nothing_is_no_tail() {
    let mut multitrack = Multitrack::new();
    (multitrack.tracks).push(Track::new(NodeId(1), NodeId(2)));
    multitrack.tracks[0].effects = vec![clausters_document::multitrack::Effect::new(1, "hum")];
    let mut rig = Rig::over("hums", multitrack, &[HUM]);
    rig.verb("record_inputs", json!({"track": 1, "inputs": [0]}));
    rig.blocks(blocks_of(1.0));
    rig.recorded(0.25);
    rig.stop();
    rig.act(json!({"verb": "play", "range": [0.0, 40.0], "looping": false}));
    rig.blocks(blocks_of(0.5));
    let Some(Member::Multitrack(editor)) = rig.editing.member(rig.member) else {
        panic!("a multitrack member");
    };
    (editor.shared().lock().unwrap()).tracks[0].take_lanes[0].regions[0].pan = 0.5;
    rig.act(json!({"verb": "sound"}));
    rig.blocks(1);
    assert_eq!(rig.ringing(), 1);
    let twice = rig.blocks(blocks_of(1.0));
    rig.blocks(blocks_of(19.0));
    assert_eq!(rig.ringing(), 0, "it faded out");
    let once = rig.blocks(blocks_of(0.5));
    assert!(once > 0.1 && twice > once * 1.4, "{once} {twice}");
    rig.clear();
}

#[test]
fn a_punch_over_a_loop_keeps_each_pass() {
    let mut rig = Rig::new("punch");
    rig.verb("arm", json!({"track": 1}));
    rig.verb("punch", json!({"start": 0.25, "end": 0.75}));
    let version = rig.editing.version();
    rig.act(json!({"verb": "event", "addr": "/gui_event",
        "args": [7, 0, version, "selection", 0.0, SR, true]}));
    rig.verb("loop", json!(1));
    rig.verb("record", json!({}));
    rig.blocks(blocks_of(2.9));
    rig.stop();
    assert!(rig.said.is_empty(), "{:?}", rig.said);
    let multitrack = rig.multitrack();
    let region = &comp(&multitrack, 0).regions[0];
    let span = (region.position.0, region.end().0);
    assert!((span.0 - 0.25).abs() < 1e-6 && (span.1 - 0.75).abs() < 1e-6);
    let lanes = &multitrack.tracks[0].take_lanes;
    assert_eq!(lanes.len(), 4, "the comp and a lane for each pass");
    let first = rig.came_in(&lanes[1].regions[0], "Track 1", 0.0);
    for (n, lane) in lanes[1..].iter().enumerate() {
        let came = rig.came_in(&lane.regions[0], "Track 1", 0.0);
        assert_eq!(came - first, n as i64 * SR as i64, "pass {n}");
    }
    rig.clear();
}

#[test]
fn past_a_punch_the_transport_plays_on() {
    let mut rig = Rig::new("past");
    // a box to play past the punch
    rig.recorded(2.0);
    rig.stop();
    rig.verb("punch", json!({"start": 0.25, "end": 0.5}));
    rig.act(json!({"verb": "locate", "at": 0.0}));
    rig.verb("record", json!({}));
    rig.blocks(blocks_of(1.2));
    assert!(rig.app.busy(), "it rolls");
    assert_eq!(rig.multitrack().tracks[0].take_lanes.len(), 3, "it landed");
    let transport = rig.transport();
    let position = (rig.held.lock().unwrap()).transport_position(transport);
    assert!(position > SR as u64, "{position}");
    rig.stop();
    rig.clear();
}

#[test]
fn a_track_disarmed_as_it_records_is_ended_by_record() {
    let mut rig = Rig::new("disarmed");
    rig.recorded(0.5);
    rig.verb("arm", json!({"track": 1, "on": false}));
    assert_ne!(rig.drawn(), json!([]), "it goes on");
    let Some(Member::Multitrack(editor)) = rig.editing.member(rig.member) else {
        panic!("a multitrack member");
    };
    assert!(editor.actions(true, true, None)["record"].enabled);
    rig.verb("record", json!({}));
    assert_eq!(rig.drawn(), json!([]));
    rig.until(|rig| !comp(&rig.multitrack(), 0).regions.is_empty());
    rig.stop();
    rig.clear();
}

/// **A recording says where it goes as it begins and as it lands**, a track out
/// of sight marked as one, and one all outside the punch says that.
#[test]
fn a_recording_says_the_tracks_it_is_on() {
    let mut rig = Rig::new("told");
    rig.verb("hide_tracks", json!({"tracks": [1], "hidden": true}));
    rig.recorded(0.3);
    assert_eq!(rig.told, ["recording on Track 1 (hidden)"]);
    rig.stop();
    assert_eq!(rig.told[1..], ["recorded on Track 1 (hidden)"]);

    rig.told.clear();
    rig.verb("punch", json!({"start": 0.5, "end": 0.75}));
    rig.act(json!({"verb": "locate", "at": 1.0}));
    rig.verb("record", json!({}));
    assert_eq!(
        rig.said,
        ["the punch ends before the recording starts: \
          move the cursor before it, or take it away"]
    );
    rig.act(json!({"verb": "locate", "at": 0.0}));
    rig.verb("record", json!({}));
    rig.blocks(blocks_of(0.2));
    rig.stop();
    assert_eq!(
        rig.told[1..],
        ["nothing of Track 1 (hidden) fell in the punch: its file is a source"]
    );
    rig.clear();
}

/// **A track removed while it is recorded leaves its file a source**, and the
/// landing says so.
#[test]
fn a_recording_whose_track_is_removed_says_where_it_went() {
    let mut rig = Rig::new("removed");
    rig.recorded(0.3);
    let left = json!(rig.multitrack().tracks[1..]);
    rig.act(json!({"verb": "handle", "label": "edit", "call":
        {"verb": "apply", "intent": {"intent": "settracks", "tracks": left}}}));
    assert_eq!(rig.multitrack().tracks.len(), 1);
    rig.stop();
    assert_eq!(
        rig.told[1..],
        ["the track of Track 1 was removed: what it recorded is a source"]
    );
    rig.clear();
}

#[test]
fn a_track_made_safe_is_armed_no_more() {
    let mut rig = Rig::new("safe");
    rig.verb("arm", json!({"track": 1}));
    rig.blocks(40);
    assert!(rig.metered());
    rig.verb("record_safe", json!({"track": 1, "on": true}));
    rig.blocks(40);
    assert!(!rig.metered(), "its meter falls");
    rig.verb("record_safe", json!({"track": 1, "on": false}));
    rig.verb("record", json!({}));
    assert_eq!(rig.said, ["no track is armed"]);
    rig.clear();
}

#[test]
fn a_track_records_as_wide_as_it_plays() {
    let mut rig = Rig::new("width");
    rig.verb("record_inputs", json!({"track": 1, "inputs": [0, 8]}));
    rig.recorded(0.3);
    rig.stop();
    let left_out = "Track 1: the device has no input 9";
    assert_eq!(
        rig.said,
        [left_out, left_out],
        "as it is armed and recorded"
    );
    rig.verb("record_inputs", json!({"track": 1, "inputs": []}));
    rig.act(json!({"verb": "locate", "at": 1.0}));
    rig.verb("record", json!({}));
    rig.blocks(blocks_of(0.3));
    rig.stop();
    let Some(Member::Multitrack(editor)) = rig.editing.member(rig.member) else {
        panic!("a multitrack member");
    };
    let channels: Vec<_> = editor.takes().map(|(_, file)| file.channels).collect();
    assert_eq!(channels, [1, 1]);
    rig.clear();
}

#[test]
fn a_count_and_a_pre_roll_come_before() {
    let mut rig = Rig::new("count");
    rig.verb("arm", json!({"track": 3}));
    // a bar of four beats at the multitrack's own tempo, a beat a second
    let bar = {
        let multitrack = rig.multitrack();
        let counts = clausters_editing::metronome::Counts::of_multitrack(&multitrack);
        8.0 - counts.before(8.0, 1)
    };
    rig.verb("count_in", json!({"bars": 1}));
    rig.act(json!({"verb": "locate", "at": 0.0}));
    let from = rig.fed;
    rig.verb("record", json!({}));
    let clicks = rig.blocks(blocks_of(0.5));
    assert!(clicks > 0.1, "the count is heard: {clicks}");
    rig.blocks(blocks_of(bar));
    rig.stop();
    let multitrack = rig.multitrack();
    let region = &comp(&multitrack, 1).regions[0];
    let first = rig.came_in(region, "Track 2", 0.0);
    let waited = (first - from as i64) as f64 / SR;
    assert!((waited - bar).abs() < 0.02, "{waited} of {bar}");
    assert!((region.length.0 - 0.5).abs() < 0.05, "{:?}", region.length);
    // the pre-roll is in the file, and not on the track
    rig.verb("count_in", json!({"bars": 0}));
    rig.verb("pre_roll", json!({"bars": 1}));
    rig.act(json!({"verb": "locate", "at": 2.0 * bar}));
    rig.verb("record", json!({}));
    rig.blocks(blocks_of(bar + 0.5));
    rig.stop();
    assert!(rig.said.is_empty(), "{:?}", rig.said);
    let multitrack = rig.multitrack();
    let region = comp(&multitrack, 1).regions.last().unwrap();
    assert!((region.position.0 - 2.0 * bar).abs() < 1e-6);
    let start = region.content.as_window().unwrap().start;
    assert!((start - bar).abs() < 1e-6, "a bar into its file: {start}");
    assert!((region.length.0 - 0.5).abs() < 0.05, "{:?}", region.length);
    // stopped before the bar is over, nothing goes on the track
    let regions = comp(&multitrack, 1).regions.len();
    rig.act(json!({"verb": "locate", "at": 2.0 * bar}));
    rig.verb("record", json!({}));
    rig.blocks(blocks_of(0.5 * bar));
    rig.stop();
    assert_eq!(comp(&rig.multitrack(), 1).regions.len(), regions);
    rig.clear();
}

#[test]
fn a_recording_begun_from_a_pause_is_as_long_as_it_was() {
    let mut rig = Rig::new("paused");
    rig.verb("arm", json!({"track": 1}));
    // paused two seconds past the cursor
    rig.act(json!({"verb": "play"}));
    rig.blocks(blocks_of(2.0));
    rig.act(json!({"verb": "pause"}));
    rig.blocks(4);
    rig.verb("record", json!({}));
    rig.blocks(blocks_of(0.5));
    rig.act(json!({"verb": "stop", "mark": 0.0}));
    let stopped = rig.fed;
    rig.until(|rig| !comp(&rig.multitrack(), 0).regions.is_empty());
    let landed = (rig.fed - stopped) as f64 / SR;
    assert!(landed < 1.0, "it landed {landed} s after the stop");
    let multitrack = rig.multitrack();
    let region = &comp(&multitrack, 0).regions[0];
    assert!((region.length.0 - 0.5).abs() < 0.05, "{:?}", region.length);
    let at = region.position.0;
    assert!((at - 2.0).abs() < 0.05, "from the pause, and not {at}");
    rig.settle();
    rig.clear();
}

#[test]
fn a_recording_begins_and_ends_in_a_pass_that_rolls_on() {
    let mut rig = Rig::new("rolling");
    rig.verb("arm", json!({"track": 1}));
    rig.act(json!({"verb": "play", "range": null, "looping": false}));
    rig.blocks(blocks_of(0.5));
    rig.verb("record", json!({}));
    rig.blocks(blocks_of(0.6));
    rig.verb("record", json!({}));
    rig.blocks(blocks_of(0.8));
    let rolling = rig.app.query(&mut rig.editing, rig.member, "transport")["rolling"].clone();
    assert_eq!(rolling, true, "the pass goes on");
    rig.stop();
    assert!(rig.said.is_empty(), "{:?}", rig.said);
    let multitrack = rig.multitrack();
    let region = &comp(&multitrack, 0).regions[0];
    assert!((region.position.0 - 0.6).abs() < 0.02, "{region:?}");
    assert!((region.length.0 - 0.5).abs() < 0.02, "{region:?}");
    rig.clear();
}

/// **An input is heard with the transport stopped**, at its track's level, and
/// not through one that is off or muted.
#[test]
fn an_input_is_heard_while_nothing_plays() {
    let mut rig = Rig::new("monitor");
    rig.blocks(blocks_of(0.5));
    assert_eq!(rig.blocks(20), 0.0, "off");
    rig.verb("monitor", json!({"track": 1, "monitor": "on"}));
    rig.blocks(50);
    let heard = rig.blocks(1);
    let now = (rig.fed as f64 / RAMP) as f32;
    assert!((heard - now).abs() < 0.002, "{heard} of {now}");
    // only while armed
    rig.verb("monitor", json!({"track": 1, "monitor": "auto"}));
    rig.blocks(50);
    assert_eq!(rig.blocks(1), 0.0);
    rig.verb("arm", json!({"track": 1}));
    rig.blocks(50);
    assert!(rig.blocks(1) > 0.01);
    rig.act(json!({"verb": "play", "range": null, "looping": false}));
    rig.blocks(50);
    assert_eq!(rig.blocks(1), 0.0, "it plays what it holds");
    rig.clear();
}

/// **An input is not made late by an effect of another track**, and it is by
/// its own track's: what a player hears of what they play.
#[test]
fn an_input_waits_for_its_own_track_and_no_other() {
    use clausters_document::multitrack::Effect;
    let late = |own: &[&str], other: &[&str]| {
        let chain = |of: &[&str]| -> Vec<Effect> {
            (1..)
                .zip(of)
                .map(|(id, def)| Effect::new(id, *def))
                .collect()
        };
        let mut multitrack = Multitrack::new();
        for (id, of) in [(1, own), (3, other)] {
            let mut track = Track::new(NodeId(id), NodeId(id + 1));
            track.effects = chain(of);
            multitrack.tracks.push(track);
        }
        let name = format!("live-{}-{}", own.len(), other.len());
        let mut rig = Rig::over(&name, multitrack, &[LATE]);
        rig.verb("monitor", json!({"track": 1, "monitor": "on"}));
        rig.blocks(blocks_of(0.5));
        let heard = (f64::from(rig.blocks(1)) * RAMP).round() as i64;
        let late = rig.fed as i64 - 1 - heard;
        rig.clear();
        late
    };
    let close = |late: i64, to: i64| assert!((late - to).abs() <= 2, "{late} for {to}");
    close(late(&[], &[]), 0);
    close(late(&[], &["late"]), 0);
    close(late(&["late"], &[]), 512);
    close(late(&["late"], &["late", "late"]), 512);
}

/// **What was recorded plays as loud as it was heard**: one input on a track
/// that was two wide, which its take makes one.
#[test]
fn a_take_plays_as_loud_as_its_input_was_heard() {
    let mut rig = Rig::new("as-loud");
    rig.verb("record_inputs", json!({"track": 1, "inputs": [0]}));
    rig.verb("arm", json!({"track": 1}));
    rig.verb("monitor", json!({"track": 1, "monitor": "on"}));
    rig.act(json!({"verb": "locate", "at": 0.0}));
    rig.verb("record", json!({}));
    rig.blocks(blocks_of(1.0));
    let heard = f64::from(rig.blocks(1)) * RAMP / rig.fed as f64;
    rig.stop();
    // heard on as the track is another width
    rig.blocks(blocks_of(0.2));
    let after = f64::from(rig.blocks(1)) * RAMP / rig.fed as f64;
    for level in [heard, after] {
        assert!((level - 0.5f64.sqrt()).abs() < 0.01, "{heard}, {after}");
    }
    rig.verb("monitor", json!({"track": 1, "monitor": "off"}));
    let multitrack = rig.multitrack();
    let region = &comp(&multitrack, 0).regions[0];
    let (samples, start) = rig.read(region, "Track 1");
    let came = f64::from(samples[start + (0.5 * SR) as usize]) * RAMP;
    let from = region.position.0 + 0.5;
    rig.blocks(40);
    rig.act(json!({"verb": "play", "range": [from, from + 1.0], "looping": false}));
    let played = f64::from(rig.blocks(40)) * RAMP / (came + 40.0 * BLOCK_SIZE as f64);
    assert!((played - after).abs() < 0.05, "{played} of {after}");
    rig.clear();
}

/// **A track that holds nothing is as wide as what comes into it**, so one
/// input panned hard is as loud as the take it leaves, which its track pans
/// as one channel.
#[test]
fn an_input_is_panned_as_its_take_will_be() {
    for pan in [-1.0f32, 0.0, 1.0] {
        let mut multitrack = Multitrack::new();
        let mut track = Track::new(NodeId(1), NodeId(2));
        track.pan = pan.into();
        multitrack.tracks.push(track);
        let mut rig = Rig::over("as-panned", multitrack, &[]);
        rig.verb("record_inputs", json!({"track": 1, "inputs": [0]}));
        rig.verb("arm", json!({"track": 1}));
        rig.verb("monitor", json!({"track": 1, "monitor": "on"}));
        rig.act(json!({"verb": "locate", "at": 0.0}));
        rig.blocks(blocks_of(0.2));
        let empty = f64::from(rig.blocks(1)) * RAMP / rig.fed as f64;
        rig.verb("record", json!({}));
        rig.blocks(blocks_of(0.5));
        rig.stop();
        rig.blocks(blocks_of(0.2));
        let held = f64::from(rig.blocks(1)) * RAMP / rig.fed as f64;
        let worth = match pan {
            0.0 => 0.5f64.sqrt(),
            _ => 1.0,
        };
        for level in [empty, held] {
            assert!((level - worth).abs() < 0.01, "pan {pan}: {empty}, {held}");
        }
        // the track itself is as the document says
        assert_eq!(rig.multitrack().tracks[0].channels, 2);
        rig.clear();
    }
}

/// An effect that halves what it is given.
const HALF: &str = r#"{
    "name": "half",
    "controls": [{"name": "in", "default": 0.0}, {"name": "out", "default": 0.0}],
    "ugens": [
        {"kind": "In", "inputs": [{"control": 0}]},
        {"kind": "Mul", "inputs": [{"ugen": 0}, {"const": 0.5}]},
        {"kind": "ReplaceOut", "inputs": [{"control": 1}, {"ugen": 1}]}
    ]
}"#;

/// **An input is heard through its track**, whatever the transport does: its
/// effects, its sends and its fader are the input's too, and a mute silences
/// it.
#[test]
fn an_input_is_heard_through_its_track() {
    use clausters_document::multitrack::{Bus, Effect, Feed, Send};
    // what is heard of track 1 as `of` leaves it, as a part of what comes in:
    // stopped, playing and stopped again
    let heard = |name: &str, of: &dyn Fn(&mut Multitrack)| -> [f64; 4] {
        let mut multitrack = Multitrack::new();
        for id in [1, 3] {
            multitrack
                .tracks
                .push(Track::new(NodeId(id), NodeId(id + 1)));
        }
        multitrack.buses = vec![Bus::new(NodeId(50), 2)];
        let mut group = Track::new(NodeId(60), NodeId(61));
        group.feed = Feed::Bus(NodeId(50));
        multitrack.tracks.push(group);
        of(&mut multitrack);
        let mut rig = Rig::over(&format!("through-{name}"), multitrack, &[HALF]);
        rig.blocks(blocks_of(0.5));
        rig.verb("monitor", json!({"track": 1, "monitor": "on"}));
        let part = |rig: &mut Rig| {
            rig.blocks(blocks_of(0.3));
            f64::from(rig.blocks(1)) * RAMP / rig.fed as f64
        };
        let stopped = part(&mut rig);
        rig.act(json!({"verb": "play", "range": null, "looping": false}));
        let playing = part(&mut rig);
        rig.act(json!({"verb": "stop"}));
        let again = part(&mut rig);
        rig.verb("monitor", json!({"track": 1, "monitor": "off"}));
        let off = part(&mut rig);
        rig.clear();
        [stopped, playing, again, off]
    };
    let near = |found: [f64; 4], expected: f64| {
        for (at, found) in found.into_iter().enumerate() {
            let expected = if at == 3 { 0.0 } else { expected };
            assert!((found - expected).abs() < 0.01, "{at}: {found}");
        }
    };
    near(heard("plain", &|_| ()), 1.0);
    near(heard("fader", &|m| m.tracks[0].level = 0.25), 0.25);
    near(heard("muted", &|m| m.tracks[0].muted = true), 0.0);
    let half = || vec![Effect::new(1, "half")];
    near(heard("effect", &|m| m.tracks[0].effects = half()), 0.5);
    near(heard("master", &|m| m.master.effects = half()), 0.5);
    near(
        heard("sent", &|m| {
            m.tracks[0].effects = half();
            m.tracks[0].sends = vec![Send::new(1, NodeId(50))];
        }),
        1.0,
    );
    // a VCA has no strip, so there is nothing an input would be heard through
    let vca = |m: &mut Multitrack| {
        let set = json!({"id": 70, "vca": 1, "members": [3]});
        m.links.push(serde_json::from_value(set).unwrap());
    };
    near(heard("vca", &vca), 0.0);
}

/// A multitrack of a track of notes, played by the default def, and one of
/// sound.
fn with_notes() -> Multitrack {
    let mut multitrack = Multitrack::new();
    for id in [1, 3] {
        multitrack
            .tracks
            .push(Track::new(NodeId(id), NodeId(id + 1)));
    }
    let default = clausters_document::multitrack::Effect::new(0, "default");
    multitrack.tracks[0].instrument = Some(default);
    multitrack
}

/// The box named `name` as its pieces leave it: where it starts, in seconds,
/// and its notes, each its second on the timeline, its key and its length.
fn boxed(grown: &[Value], name: &str) -> (f64, Vec<(f64, f64, f64)>) {
    let (mut at, mut notes): (f64, Vec<f64>) = (0.0, Vec::new());
    for piece in grown.iter().filter(|p| p["name"] == name) {
        at = piece["at"].as_f64().unwrap() / SR;
        notes.truncate(piece["first"].as_u64().unwrap() as usize * 5);
        let new = piece["notes"].as_array().unwrap();
        notes.extend(new.iter().map(|n| n.as_f64().unwrap()));
    }
    let notes = notes.as_chunks::<5>().0.iter();
    let mut notes: Vec<_> = notes.map(|n| (at + n[0] / SR, n[2], n[1] / SR)).collect();
    notes.sort_by(|a, b| a.0.total_cmp(&b.0));
    (at, notes)
}

/// The notes of `found` at the seconds and with the keys and lengths of
/// `expected`, within a few blocks.
fn near(found: &[(f64, f64, f64)], expected: &[(f64, f64, f64)]) {
    assert_eq!(found.len(), expected.len(), "{found:?}");
    for (a, b) in found.iter().zip(expected) {
        let close = (a.0 - b.0).abs() < 0.02 && (a.2 - b.2).abs() < 0.02;
        assert!(close && a.1 == b.1, "{found:?} for {expected:?}");
    }
}

/// **What is played lands on a track of notes where it was played**, in a
/// file of the multitrack's whose beats are the timeline's, beside a sound
/// recorded in the same pass.
#[test]
fn notes_land_where_they_were_played() {
    let mut rig = Rig::over("notes", with_notes(), &[]);
    rig.verb("arm", json!({"track": 1}));
    rig.verb("arm", json!({"track": 3}));
    // the second beat of a bar of four, at a beat a second
    rig.act(json!({"verb": "locate", "at": 1.0}));
    rig.verb("record", json!({}));
    rig.play(60, 0.5, 0.25);
    rig.play(64, 0.25, 0.25);
    rig.blocks(blocks_of(0.25));
    rig.stop();
    assert!(rig.said.is_empty(), "{:?}", rig.said);
    let multitrack = rig.multitrack();
    let region = &comp(&multitrack, 0).regions[0];
    let sound = &comp(&multitrack, 1).regions[0];
    assert_eq!(
        (region.position, region.length),
        (sound.position, sound.length)
    );
    assert!((region.position.0 - 1.0).abs() < 1e-6, "{region:?}");
    near(&rig.notes(region), &[(1.5, 60.0, 0.25), (2.0, 64.0, 0.25)]);
    // the file is counted from the bar's start
    assert!((region.content.as_window().unwrap().start - 1.0).abs() < 1e-6);
    let bytes = std::fs::read(rig.made_for("sequences", "Track 1").unwrap()).unwrap();
    let file = clausters_midi::read_smf(&bytes).unwrap();
    let beat = f64::from(file.events[0].0) / f64::from(file.ppq);
    assert!((beat - 1.5).abs() < 0.05, "{beat}");
    // and the box plays them
    rig.act(json!({"verb": "locate", "at": 1.4}));
    rig.verb("arm", json!({"track": 3}));
    rig.act(json!({"verb": "play", "range": null, "looping": false}));
    assert!(rig.blocks(blocks_of(0.3)) > 0.01);
    rig.clear();
}

/// **A loop's passes are takes of the one file**, and one on which nothing was
/// played leaves neither a box nor a file.
#[test]
fn a_loop_of_notes_keeps_each_pass() {
    let mut rig = Rig::over("notes-loop", with_notes(), &[]);
    rig.verb("arm", json!({"track": 1}));
    rig.act(json!({"verb": "locate", "at": 0.0}));
    rig.verb("record", json!({}));
    rig.blocks(blocks_of(0.3));
    rig.stop();
    assert_eq!(rig.said, ["nothing was played on Track 1"]);
    assert!(comp(&rig.multitrack(), 0).regions.is_empty());
    assert!(rig.made_for("sequences", "Track 1").is_none());
    rig.said.clear();

    let version = rig.editing.version();
    rig.act(json!({"verb": "event", "addr": "/gui_event",
        "args": [7, 0, version, "selection", SR, SR, true]}));
    rig.verb("loop", json!(1));
    rig.verb("record", json!({}));
    rig.play(60, 0.25, 0.25);
    rig.play(62, 0.75, 0.25);
    // the second round to its end, and no more than an instant of a third
    rig.blocks(blocks_of(0.52));
    rig.stop();
    assert!(rig.said.is_empty(), "{:?}", rig.said);
    let multitrack = rig.multitrack();
    assert_eq!(
        multitrack.tracks[0].take_lanes.len(),
        3,
        "the comp and two takes"
    );
    let last = &comp(&multitrack, 0).regions[0];
    let shown = |&(at, ..): &(f64, f64, f64)| at >= last.position.0 && at < last.end().0;
    let notes: Vec<_> = rig.notes(last).into_iter().filter(shown).collect();
    near(&notes, &[(1.25, 62.0, 0.25)]);
    rig.clear();
}

/// **A player hears themselves through the track's instrument**, with the
/// transport stopped, while it is monitored and not muted.
#[test]
fn notes_are_heard_as_they_come_in() {
    let mut rig = Rig::over("notes-monitor", with_notes(), &[]);
    rig.midi([0x90, 60, 100]);
    assert_eq!(rig.blocks(50), 0.0, "off");
    rig.midi([0x80, 60, 0]);
    assert!(!rig.editing.takes_midi());
    rig.verb("arm", json!({"track": 1}));
    rig.verb("monitor", json!({"track": 1, "monitor": "auto"}));
    assert!(rig.editing.takes_midi());
    rig.blocks(50);
    rig.midi([0x90, 60, 100]);
    assert!(rig.blocks(100) > 0.01);
    rig.midi([0x80, 60, 0]);
    rig.blocks(blocks_of(2.0));
    assert!(rig.blocks(10) < 1e-3, "let go");
    rig.verb("arm", json!({"track": 1}));
    rig.blocks(50);
    rig.midi([0x90, 60, 100]);
    assert_eq!(rig.blocks(50), 0.0, "disarmed");
    rig.clear();
}

/// **A track takes the MIDI input it names**: what comes in at another is
/// neither heard through it nor recorded, and with none named every one is.
#[test]
fn a_track_takes_the_midi_input_it_names() {
    let mut rig = Rig::over("notes-input", with_notes(), &[]);
    rig.verb("midi_input", json!({"track": 1, "input": "Keys"}));
    rig.verb("arm", json!({"track": 1}));
    rig.verb("monitor", json!({"track": 1, "monitor": "on"}));
    rig.blocks(50);
    rig.midi_at("Pads", [0x90, 60, 100]);
    assert_eq!(rig.blocks(50), 0.0, "another input's");
    rig.midi_at("Pads", [0x80, 60, 0]);
    rig.midi_at("Keys", [0x90, 60, 100]);
    assert!(rig.blocks(100) > 0.01);
    rig.midi_at("Keys", [0x80, 60, 0]);
    rig.blocks(blocks_of(2.0));
    rig.verb("record", json!({}));
    rig.blocks(blocks_of(0.25));
    for (from, key) in [("Pads", 40), ("Keys", 62)] {
        rig.midi_at(from, [0x90, key, 100]);
        rig.blocks(blocks_of(0.25));
        rig.midi_at(from, [0x80, key, 0]);
    }
    rig.stop();
    let multitrack = rig.multitrack();
    let last = comp(&multitrack, 0).regions.last().unwrap();
    let keys: Vec<f64> = rig.notes(last).iter().map(|&(_, key, _)| key).collect();
    assert_eq!(keys, [62.0]);
    rig.verb("midi_input", json!({"track": 1, "input": ""}));
    rig.blocks(blocks_of(2.0));
    rig.midi_at("Pads", [0x90, 60, 100]);
    assert!(rig.blocks(100) > 0.01, "every input again");
    rig.clear();
}

/// **What a track, a box of its notes and what comes in play out of a MIDI
/// output** is sent there and sounds nowhere else, and a silenced track sends
/// nothing.
#[test]
fn a_track_plays_out_of_a_midi_output() {
    let mut rig = Rig::over("notes-output", with_notes(), &[]);
    rig.verb("arm", json!({"track": 1}));
    rig.act(json!({"verb": "locate", "at": 0.0}));
    rig.verb("record", json!({}));
    rig.play(60, 0.25, 0.25);
    rig.stop();
    rig.verb("arm", json!({"track": 1}));
    let pass = |rig: &mut Rig| -> Vec<(String, Vec<u8>)> {
        rig.act(json!({"verb": "locate", "at": 0.0}));
        rig.act(json!({"verb": "play", "range": null, "looping": false}));
        let peak = rig.blocks(blocks_of(0.7));
        rig.act(json!({"verb": "stop", "mark": 0.0}));
        rig.blocks(4);
        let sent = rig.sent();
        assert_eq!(peak > 0.01, sent.is_empty(), "{peak}, {sent:?}");
        sent
    };
    assert!(pass(&mut rig).is_empty(), "the instrument's");
    let note = |port: &str| {
        [vec![0x90, 60, 100], vec![0x80, 60, 0]]
            .map(|bytes| (port.to_string(), bytes))
            .to_vec()
    };
    rig.verb("midi_output", json!({"track": 1, "output": "Rack"}));
    assert_eq!(pass(&mut rig), note("Rack"));
    let region = comp(&rig.multitrack(), 0).regions[0].id.0;
    let named = json!({"regions": [region], "output": "Drums"});
    rig.verb("region_midi_output", named);
    assert_eq!(pass(&mut rig), note("Drums"));
    rig.act(json!({"verb": "undo"}));
    assert_eq!(pass(&mut rig), note("Rack"));

    // what comes in goes out as it comes, and a note still down at a stop is
    // let go
    rig.verb("arm", json!({"track": 1}));
    rig.verb("monitor", json!({"track": 1, "monitor": "on"}));
    rig.blocks(20);
    rig.midi([0x93, 64, 90]);
    assert_eq!(rig.blocks(20), 0.0);
    assert_eq!(rig.sent(), [("Rack".to_string(), vec![0x93, 64, 90])]);
    rig.midi([0x83, 64, 0]);
    rig.blocks(20);
    assert_eq!(rig.sent().len(), 1);
    rig.act(json!({"verb": "play", "range": null, "looping": false}));
    rig.blocks(blocks_of(0.35));
    rig.act(json!({"verb": "stop", "mark": 0.0}));
    rig.blocks(4);
    let sent: Vec<_> = rig.sent().into_iter().map(|(_, bytes)| bytes).collect();
    assert_eq!(sent, [[0x90, 60, 100], [0x80, 60, 64]]);
    rig.verb("midi_output", json!({"track": 1, "output": ""}));
    assert!(rig.multitrack().tracks[0].midi_output.is_none());
    rig.clear();
}

/// **A roll plays out of the MIDI output its window chose**, from the moment it
/// is chosen, and so does what comes in at it.
#[test]
fn a_roll_plays_out_of_a_midi_output() {
    let mut notes = a_sequence();
    let more = json!({"midinote": 50, "dur": 1.0, "amp": 0.5, "channel": 1});
    notes.events.push(Event::new(1.0, more));
    let mut rig = Rig::roll("roll-output", &notes);
    rig.act(json!({"verb": "play", "beat": 0.0, "range": null, "looping": false}));
    rig.blocks(blocks_of(0.25));
    assert!(rig.sent().is_empty());
    rig.verb("midi_output", json!({"output": "Rack"}));
    rig.blocks(blocks_of(0.4));
    let sent = rig.sent();
    assert!(
        sent.contains(&("Rack".into(), vec![0x91, 50, 64])),
        "{sent:?}"
    );
    rig.act(json!({"verb": "stop", "mark": 0.0}));
    rig.blocks(4);
    assert_eq!(rig.sent(), [("Rack".to_string(), vec![0x81, 50, 64])]);
    rig.verb("arm", json!({}));
    rig.blocks(20);
    rig.midi([0x90, 70, 90]);
    rig.blocks(20);
    assert_eq!(rig.sent(), [("Rack".to_string(), vec![0x90, 70, 90])]);
    rig.clear();
}

/// Two beats a second, a note on the first beat.
fn a_sequence() -> EventSequence {
    let mut s = EventSequence::new(vec![Event::new(
        0.0,
        json!({"midinote": 48, "dur": 1.0, "amp": 0.0}),
    )]);
    s.tempo_map = Some(clausters_core::timing::tempomap::TempoMap::new(2.0));
    s
}

/// **What is played over a roll goes into its sequence where it was played**,
/// beside what it had, and one undo takes it back.
#[test]
fn a_roll_takes_what_is_played() {
    let mut rig = Rig::roll("roll", &a_sequence());
    rig.verb("record", json!({}));
    assert!(rig.editing.takes_midi(), "a recording arms the roll");
    assert!(rig.editing.recording());
    rig.play(60, 0.5, 0.25);
    rig.play(64, 0.25, 0.25);
    rig.blocks(blocks_of(0.12));
    // drawn as they were played, where they land: a beat is half a second
    assert_eq!(rig.growing, "1");
    near(
        &boxed(&rig.grown, "1").1,
        &[(0.5, 60.0, 0.25), (1.0, 64.0, 0.25)],
    );
    // and nothing is told while nothing is played
    let told = rig.grown.len();
    rig.blocks(blocks_of(0.3));
    assert_eq!(rig.grown.len(), told);
    // the verb again ends it, and the transport rolls on
    rig.verb("record", json!({}));
    assert!(!rig.editing.recording());
    assert_eq!(rig.growing, "", "the notes are the roll's");
    assert!(rig.said.is_empty(), "{:?}", rig.said);
    let kept = [(0.0, 48.0), (1.0, 60.0), (2.0, 64.0)];
    let found = rig.rolled();
    assert_eq!(found.len(), 3, "{found:?}");
    for (note, (beat, key)) in found.iter().zip(kept) {
        assert!((note.0 - beat).abs() < 0.04 && note.1 == key, "{found:?}");
    }
    assert!((found[1].2 - 0.5).abs() < 0.04, "{found:?}");
    rig.act(json!({"verb": "undo"}));
    assert_eq!(rig.rolled().len(), 1);
    rig.act(json!({"verb": "redo"}));
    assert_eq!(rig.rolled().len(), 3);
    // begun while it plays, and ended by a stop, with nothing played
    rig.verb("record", json!({}));
    rig.blocks(blocks_of(0.3));
    rig.act(json!({"verb": "stop", "mark": 0.0}));
    assert_eq!(rig.said, ["nothing was played"]);
    assert_eq!(rig.rolled().len(), 3);
    rig.clear();
}

/// **An `I` saved in a file waits for a hand**: the window opens with the
/// input closed and says so, and a press over it opens the input and leaves
/// the track heard always, with no entry of the history.
#[test]
fn a_monitor_saved_in_a_file_waits_for_the_input() {
    let mut multitrack = Multitrack::new();
    let mut track = Track::new(NodeId(1), NodeId(2));
    track.monitor = clausters_document::multitrack::recording::Monitor::On;
    multitrack.tracks.push(track);
    let mut rig = Rig::over("waits", multitrack, &[]);
    let waiting = |rig: &Rig| {
        let Some(Member::Multitrack(editor)) = rig.editing.member(rig.member) else {
            panic!("the multitrack");
        };
        let window = editor.clone().window(7, 8).to_string();
        window.contains(r#""inputs_wait":"1""#)
    };
    assert!(!waiting(&rig), "the engine's input is open");
    rig.held.lock().unwrap().set_inputs(0);
    rig.app.hold(&mut rig.editing);
    assert!(waiting(&rig));
    rig.held.lock().unwrap().set_inputs(2);
    rig.verb("monitor", json!({"track": 1}));
    assert!(!waiting(&rig));
    let track = &rig.multitrack().tracks[0];
    assert!(track.monitor == clausters_document::multitrack::recording::Monitor::On);
    rig.clear();
}

/// **An input that opens after it was asked for is said to be open**, as a
/// browser's is once the person allows it.
#[test]
fn an_input_that_opens_later_is_told() {
    let mut rig = Rig::new("allowed");
    rig.held.lock().unwrap().set_inputs(0);
    rig.verb("arm", json!({"track": 1}));
    rig.blocks(4);
    assert_eq!(rig.said, ["the engine has no input to record"]);
    rig.held.lock().unwrap().set_inputs(2);
    rig.blocks(4);
    assert_eq!(rig.told, ["the input is open"], "once, and no refusal");
    rig.clear();
}

/// **A roll closed while it is armed listens no more**: the input it opened
/// is let go of with its window.
#[test]
fn a_roll_closed_armed_lets_the_input_go() {
    let mut rig = Rig::roll("roll-closed", &a_sequence());
    rig.verb("arm", json!({"on": true}));
    assert!(rig.editing.takes_midi());
    rig.verb("close", json!({}));
    rig.settle();
    assert!(!rig.editing.takes_midi());
    rig.clear();
}

/// **An armed roll is heard through what its notes play**, and let go is not.
#[test]
fn an_armed_roll_is_heard() {
    let mut rig = Rig::roll("roll-heard", &a_sequence());
    rig.midi([0x90, 60, 100]);
    assert_eq!(rig.blocks(50), 0.0);
    rig.verb("arm", json!({"on": true}));
    rig.blocks(50);
    rig.midi([0x90, 60, 100]);
    assert!(rig.blocks(100) > 0.01);
    rig.verb("arm", json!({"on": false}));
    assert!(!rig.editing.takes_midi());
    rig.blocks(50);
    assert_eq!(rig.blocks(50), 0.0);
    rig.clear();
}

/// **What is recorded is drawn as it comes, where it lands**: a take's
/// buckets and the notes played, each piece what is new; and once the take
/// lands its peaks are there, so nobody waits for them, and the boxes drawn
/// meanwhile are let go.
#[test]
fn what_is_recorded_is_drawn_as_it_comes() {
    use clausters_core::analysis::peaks::measure::SUMMARY_BUCKET;
    let mut rig = Rig::over("grown", with_notes(), &[]);
    rig.act(json!({"verb": "verb", "call": {"verb": "sync", "recordingPiece": 0.5}}));
    rig.verb("arm", json!({"track": 1}));
    rig.verb("arm", json!({"track": 3}));
    rig.act(json!({"verb": "locate", "at": 1.0}));
    rig.verb("record", json!({}));
    rig.play(60, 0.5, 0.25);
    rig.blocks(blocks_of(0.1));
    rig.midi([0x90, 64, 100]);
    rig.blocks(blocks_of(0.25));
    // a key still down is drawn as far as it was held
    let (at, held) = boxed(&rig.grown, "1.1");
    assert!((at - 1.0).abs() < 1e-6, "{at}");
    assert_eq!(held.len(), 2, "{held:?}");
    assert!((0.1..0.27).contains(&held[1].2), "{held:?}");
    rig.midi([0x80, 64, 0]);
    // the file is read on a thread of its own, in its own time
    let since = std::time::Instant::now();
    let buckets = |rig: &Rig| -> usize {
        let of = rig.grown.iter().filter(|p| p["name"] == "3.1");
        of.map(|p| p["stats"].as_array().unwrap().len() / 6).sum()
    };
    while buckets(&rig) <= 100 {
        assert!(since.elapsed().as_secs() < 10, "nothing was drawn of it");
        rig.blocks(10);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(rig.growing, "1.1 3.1");
    let drawn = boxed(&rig.grown, "1.1").1;
    rig.stop();
    assert!(rig.said.is_empty(), "{:?}", rig.said);
    assert_eq!((rig.growing.as_str(), rig.waits), ("", 0));
    let multitrack = rig.multitrack();
    near(&rig.notes(&comp(&multitrack, 0).regions[0]), &drawn);
    // the buckets are those of what came in, each once and where it lands
    let region = &comp(&multitrack, 1).regions[0];
    let (samples, start) = rig.read(region, "Track 2");
    let mut next = 0;
    for piece in rig.grown.iter().filter(|p| p["name"] == "3.1") {
        let of = |key: &str| piece[key].as_f64().unwrap();
        assert_eq!((of("at"), of("rate"), of("channels")), (SR, 1.0, 2.0));
        assert_eq!(of("first") as usize, next);
        let base = start - of("start") as usize;
        for (n, bucket) in piece["stats"].as_array().unwrap().chunks(6).enumerate() {
            let frame = base + (next + n) * SUMMARY_BUCKET;
            let highest = f64::from(samples[2 * (frame + SUMMARY_BUCKET - 1)]);
            assert!((bucket[1].as_f64().unwrap() - highest).abs() < 1e-9);
        }
        next += piece["stats"].as_array().unwrap().len() / 6;
    }
    assert!(next > 100, "{next} buckets");
    let peaks: Vec<_> = (std::fs::read_dir(rig.folder.join("peaks")).unwrap())
        .map(|f| f.unwrap().file_name().into_string().unwrap())
        .collect();
    assert!(peaks.iter().any(|f| f.ends_with(".peaks")), "{peaks:?}");
    rig.clear();
}

/// **A round of a loop is drawn from where the loop starts**, in place of the
/// one before it, with what was played in it.
#[test]
fn a_round_of_a_loop_is_drawn_from_its_start() {
    let mut rig = Rig::over("grown-loop", with_notes(), &[]);
    rig.verb("arm", json!({"track": 1}));
    let version = rig.editing.version();
    rig.act(json!({"verb": "event", "addr": "/gui_event",
        "args": [7, 0, version, "selection", SR, SR, true]}));
    rig.verb("loop", json!(1));
    rig.verb("record", json!({}));
    rig.play(60, 0.25, 0.25);
    rig.blocks(blocks_of(0.3));
    assert_eq!(rig.growing, "1.1");
    rig.play(62, 0.45, 0.25);
    rig.blocks(blocks_of(0.2));
    assert_eq!(rig.growing, "1.2");
    let (at, first) = boxed(&rig.grown, "1.1");
    let (again, second) = boxed(&rig.grown, "1.2");
    assert!((at - 1.0).abs() < 1e-6 && (again - 1.0).abs() < 1e-6);
    near(&first, &[(1.25, 60.0, 0.25)]);
    near(&second, &[(1.25, 62.0, 0.25)]);
    rig.stop();
    rig.clear();
}

/// **An input's level has buses of its own**: the track's strip plays silence
/// while it records and goes on saying so on its own, so a meter read in the
/// middle of a block never falls to nothing between the two.
#[test]
fn an_input_is_metered_where_nothing_else_writes() {
    let mut rig = Rig::new("meter");
    rig.act(json!({"verb": "play", "range": null, "looping": false}));
    rig.blocks(20);
    let shown = |rig: &Rig| {
        let Some(Member::Multitrack(editor)) = rig.editing.member(rig.member) else {
            panic!("a multitrack member");
        };
        let meters = editor.picture(7)["meters"].clone();
        let meters = meters.as_array().unwrap().as_chunks::<4>().0;
        let of = meters.iter().find(|m| m[0] == "1").expect("track 1's");
        of[1].as_u64().unwrap() as usize
    };
    let strip = shown(&rig);
    // the stop still fading out as the recording is asked for
    rig.act(json!({"verb": "stop", "mark": 0.0}));
    rig.recorded(1.0);
    let input = shown(&rig);
    assert_ne!(input, strip);
    let now = (rig.fed as f64 / RAMP) as f32;
    let level = |bus: usize| (rig.control)(bus);
    assert!((level(input) - now).abs() < now * 0.05, "{}", level(input));
    assert!(level(strip) < now * 0.05, "{}", level(strip));
    rig.stop();
    rig.verb("arm", json!({"track": 1}));
    rig.blocks(1);
    assert_eq!(shown(&rig), strip, "let go, the track's own");
    assert_eq!(comp(&rig.multitrack(), 0).regions.len(), 1, "and it landed");
    rig.clear();
}
