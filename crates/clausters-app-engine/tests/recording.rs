//! **A recording into the multitrack, over an engine driven by hand**: what
//! comes in at the input is a ramp that says the instant it came in at, so
//! each frame of a file, and each second of a region, names where it was
//! recorded.

#![cfg(feature = "synth")]

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use clausters_app_engine::app::App;
use clausters_app_engine::{AppEngine, BLOCK_SIZE, Engine};
use clausters_apps::editing::{Editing, Member};
use clausters_document::NodeId;
use clausters_document::multitrack::{Multitrack, Region, TakeLane, Track};
use serde_json::{Value, json};

const SR: f64 = 48_000.0;
/// The window, whose multitrack is widget 7 and whose ruler is 8.
const WINDOW: i64 = 9;
/// How long the ramp is, in frames: longer than any test.
const RAMP: f64 = 1_048_576.0;

struct Rig {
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
    said: Vec<String>,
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

    /// `multitrack` saved in a folder of its own, over an engine that holds
    /// `defs`.
    fn over(name: &str, multitrack: Multitrack, defs: &[&str]) -> Rig {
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
        let mut app = App::new(Arc::new(Mutex::new(held)));
        let mut editing = Editing::new();
        app.hold(&mut editing);
        let opened = app.call(
            &mut editing,
            &json!({"verb": "openMultitrack", "key": "mt", "multitrack": multitrack, "rate": SR}),
        );
        let member = opened["member"].as_u64().expect("a multitrack member") as u32;
        let mut rig = Rig {
            engine,
            input: Box::new(move |sample| ring.push(sample).expect("room for a block")),
            control: Box::new(move |bus| buses.get(bus)),
            fed: 0,
            app,
            editing,
            member,
            folder,
            said: Vec::new(),
        };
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
        for said in effects.iter().filter(|e| e["kind"] == "say") {
            self.said.push(said["reason"].as_str().unwrap().into());
        }
    }

    /// A window's verb, as its menu or a script sends it.
    fn verb(&mut self, verb: &str, args: Value) {
        let version = self.editing.version();
        self.act(json!({"verb": "event", "addr": "/gui_event",
            "args": [WINDOW, 0, version, verb, args.to_string()]}));
    }

    /// `n` blocks, the application's turn after each.
    fn blocks(&mut self, n: usize) -> f32 {
        let mut out = vec![0.0f32; BLOCK_SIZE * 2];
        let mut peak = 0.0f32;
        for _ in 0..n {
            for _ in 0..BLOCK_SIZE {
                let ramp = (self.fed as f64 / RAMP) as f32;
                (self.input)(ramp);
                (self.input)(-ramp);
                self.fed += 1;
            }
            self.engine.process_block(&mut out);
            peak = out.iter().fold(peak, |p, s| p.max(s.abs()));
            for ran in self.app.landed(&mut self.editing) {
                self.heard(&ran.effects);
            }
            std::thread::sleep(Duration::from_micros(100));
        }
        peak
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

    /// The transport stopped and what it recorded landed.
    fn stop(&mut self) {
        self.act(json!({"verb": "stop", "mark": 0.0}));
        self.settle();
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
        let bytes = std::fs::read(self.folder.join("audio").join(name)).unwrap();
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
    let first = rig.came_in(region, "Track 1.wav", 0.0);
    assert!((first - began as i64).abs() <= 4 * BLOCK_SIZE as i64);
    assert_eq!(
        rig.came_in(region, "Track 1.wav", 1.0) - first,
        SR as i64,
        "nothing dropped"
    );
    // one undo takes it back
    rig.act(json!({"verb": "undo"}));
    assert!(comp(&rig.multitrack(), 0).regions.is_empty());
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
    let first = rig.came_in(region, "Track 1.wav", 0.0) - began;
    assert!((LATENCY..=LATENCY + slack).contains(&first), "{first}");
    assert!(
        (first - click).abs() <= BLOCK_SIZE as i64,
        "{first}, {click}"
    );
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
    let first = rig.came_in(&lanes[1].regions[0], "Track 1.wav", 0.0);
    for (n, lane) in lanes[1..].iter().enumerate() {
        let came = rig.came_in(&lane.regions[0], "Track 1.wav", 0.0);
        assert_eq!(came - first, n as i64 * SR as i64, "pass {n}");
    }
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
    let first = rig.came_in(region, "Track 2.wav", 0.0);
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
