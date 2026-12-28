//! **The engine booted again with another configuration**, over a device that
//! takes some and refuses others: what the applications had on it is back as it
//! was, where it was, and a refusal leaves the engine that was there.

#![cfg(feature = "synth")]

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use clausters_app_engine::app::App;
use clausters_app_engine::device::{EngineConfig, EngineDevice, Opening};
use clausters_app_engine::{AppEngine, BLOCK_SIZE, Engine, EngineHandle};
use clausters_apps::editing::{Editing, Member, MemberId};
use clausters_apps::takes::{Heard, Listen};
use clausters_document::multitrack::{Content, Multitrack, Region, TakeLane, Track, Window};
use clausters_document::parts::TakeFile;
use clausters_document::timebase::Second;
use clausters_document::{Lifetime, NodeId, SourceId, SourceRef};
use serde_json::{Value, json};

const SR: u32 = 48_000;

/// What the device has now: the rates it takes, and the engine it processes.
#[derive(Default)]
struct Bench {
    rates: Vec<u32>,
    engine: Option<Engine>,
    channels: usize,
    inputs: usize,
}

/// A device a test processes by hand, two outputs wide by itself.
#[derive(Clone, Default)]
struct Card(Arc<Mutex<Bench>>);

impl EngineDevice for Card {
    fn open(&mut self, opening: Opening<'_>) -> Result<EngineHandle, String> {
        let mut bench = self.0.lock().unwrap();
        assert!(bench.engine.is_none(), "the one before was closed first");
        let mut rate = opening.config.sample_rate.unwrap_or(SR);
        if !bench.rates.contains(&rate) {
            if opening.exact {
                return Err(format!("the device does not run at {rate} Hz"));
            }
            rate = *bench.rates.first().ok_or("there is no device")?;
        }
        bench.channels = opening.config.channels.unwrap_or(2);
        let (engine, handle, _) = opening.engine(rate as f32, bench.channels, 0);
        bench.engine = Some(engine);
        Ok(handle)
    }

    fn close(&mut self) {
        let mut bench = self.0.lock().unwrap();
        (bench.engine, bench.inputs) = (None, 0);
    }

    fn open_input(&mut self) -> Result<usize, String> {
        let mut bench = self.0.lock().unwrap();
        bench.inputs = 1;
        Ok(1)
    }

    fn inputs(&self) -> usize {
        self.0.lock().unwrap().inputs
    }
}

/// The application over such a device, and the context of its editors.
struct Rig {
    card: Card,
    held: Arc<Mutex<AppEngine>>,
    app: App,
    editing: Editing,
    token: u64,
    folder: std::path::PathBuf,
}

fn rate(rate: u32) -> EngineConfig {
    EngineConfig {
        sample_rate: Some(rate),
        ..EngineConfig::default()
    }
}

impl Rig {
    fn new(name: &str) -> Rig {
        let card = Card::default();
        card.0.lock().unwrap().rates = vec![SR, 96_000];
        let engine = AppEngine::on(Box::new(card.clone()), &EngineConfig::default(), None);
        let held = Arc::new(Mutex::new(engine.unwrap()));
        let app = App::new(Arc::clone(&held));
        let mut editing = Editing::new();
        app.hold(&mut editing);
        let folder = std::env::temp_dir().join(format!("reopen-{name}-{}", std::process::id()));
        std::fs::create_dir(&folder).unwrap();
        Rig {
            card,
            held,
            app,
            editing,
            token: 0,
            folder,
        }
    }

    /// Two seconds of a tone at 48 kHz, in the test's folder.
    fn take(&self) -> TakeFile {
        let path = self.folder.join("take.wav");
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: SR,
            bits_per_sample: 32,
            sample_format: hound::SampleFormat::Float,
        };
        let mut w = hound::WavWriter::create(&path, spec).unwrap();
        for n in 0..2 * SR {
            w.write_sample((n as f32 * 0.05).sin() * 0.5).unwrap();
        }
        w.finalize().unwrap();
        TakeFile {
            path: path.to_string_lossy().as_ref().into(),
            peaks: None,
            channels: 1,
            frames: u64::from(2 * SR),
            rate: f64::from(SR),
            version: 0,
        }
    }

    /// A multitrack of the take on one track, its window open.
    fn multitrack(&mut self) -> MemberId {
        let take = self.take();
        let content = Content::Window {
            window: Window {
                source: SourceRef {
                    source: SourceId(9),
                    lifetime: Lifetime::Session,
                    generation: 0,
                    range: None,
                },
                start: 0.0,
                duration: 2.0,
            },
            playrate: 1.0,
            looping: false,
            args: Default::default(),
        };
        let mut track = Track::new(NodeId(1), NodeId(2));
        track.channels = 1;
        track.take_lanes[0] = TakeLane {
            regions: vec![Region::new(NodeId(3), Second(0.0), Second(2.0), content)],
            ..TakeLane::new(NodeId(2))
        };
        let multitrack = Multitrack {
            tracks: vec![track],
            channels: 1,
            ..Multitrack::default()
        };
        let opened = self.app.call(
            &mut self.editing,
            &json!({"verb": "openMultitrack", "key": "mt",
                "multitrack": serde_json::to_value(&multitrack).unwrap(), "rate": SR}),
        );
        let member = opened["member"].as_u64().expect("opened") as MemberId;
        let Some(Member::Multitrack(editor)) = self.editing.member_mut(member) else {
            panic!("not a multitrack");
        };
        editor.set_takes(HashMap::from([(SourceId(9), take)]));
        self.act(member, json!({"verb": "open"}));
        member
    }

    /// The take open in an audio editor's window.
    fn audio(&mut self) -> MemberId {
        let take = self.take();
        let work = self.folder.join("work");
        std::fs::create_dir(&work).unwrap();
        let opened = self.app.call(
            &mut self.editing,
            &json!({"verb": "openAudio", "key": &*take.path, "path": &*take.path,
                "workspace": work, "frames": take.frames, "channels": 1, "rate": SR}),
        );
        let member = opened["member"].as_u64().expect("opened") as MemberId;
        for call in [
            json!({"verb": "sync", "window": 900}),
            json!({"verb": "attach_view"}),
            json!({"verb": "window", "widget": 10}),
        ] {
            self.app.call(
                &mut self.editing,
                &json!({"verb": "member", "member": member, "call": call}),
            );
        }
        self.act(
            member,
            json!({"verb": "open", "empty": false, "window": true}),
        );
        member
    }

    /// `action` carried to its end, its renders waited for.
    fn act(&mut self, member: MemberId, action: Value) {
        self.token += 1;
        let token = self.token;
        let ran = (self.app).act(&mut self.editing, member, action, token, None);
        let mut end = ran.end;
        let deadline = Instant::now() + Duration::from_secs(20);
        while end.is_none() {
            assert!(Instant::now() < deadline, "it never ended");
            std::thread::sleep(Duration::from_millis(1));
            let landed = self.app.landed(&mut self.editing);
            end = (landed.into_iter()).find_map(|ran| ran.end.filter(|_| ran.token == token));
        }
        assert!(matches!(end, Some(Ok(_))), "{end:?}");
    }

    /// `secs` of the engine, the application's turn after each block: the
    /// loudest of each output.
    fn play(&mut self, secs: f64) -> Vec<f32> {
        let (blocks, channels) = {
            let rate = f64::from(self.held.lock().unwrap().sample_rate());
            let channels = self.card.0.lock().unwrap().channels;
            ((secs * rate) as usize / BLOCK_SIZE, channels)
        };
        let mut out = vec![0.0f32; BLOCK_SIZE * channels];
        let mut loudest = vec![0.0f32; channels];
        for _ in 0..blocks {
            if let Some(engine) = self.card.0.lock().unwrap().engine.as_mut() {
                engine.process_block(&mut out);
            }
            for frame in out.chunks_exact(channels) {
                for (most, sample) in loudest.iter_mut().zip(frame) {
                    *most = most.max(sample.abs());
                }
            }
            self.app.landed(&mut self.editing);
            self.held.lock().unwrap().fill_readers();
        }
        loudest
    }

    /// Where `member`'s transport is, in seconds, and whether it rolls.
    fn stands(&mut self, member: MemberId) -> (f64, bool) {
        let said = self.app.query(&mut self.editing, member, "transport");
        let transport = said["transport"].as_u64().expect("a transport") as usize;
        let engine = self.held.lock().unwrap();
        let secs = engine.transport_position(transport) as f64 / f64::from(engine.sample_rate());
        (secs, engine.rolling(transport))
    }

    fn reopen(&mut self, config: &EngineConfig) -> Result<(), String> {
        let (taken, _) = self.app.reopen(&mut self.editing, config);
        taken
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

/// **At another rate and over more outputs a multitrack is where it was**, and
/// plays on from there: its first private bus is after the outputs, which are
/// more now.
#[test]
fn a_multitrack_goes_on_from_where_it_was() {
    let mut rig = Rig::new("multitrack");
    let member = rig.multitrack();
    rig.act(member, json!({"verb": "play"}));
    assert!(rig.play(0.5)[0] > 0.3, "it plays");
    let (was, rolled) = rig.stands(member);
    assert!(rolled && was > 0.4, "{was}");

    let config = EngineConfig {
        channels: Some(8),
        workers: Some(1),
        ..rate(96_000)
    };
    rig.reopen(&config).unwrap();
    assert_eq!(rig.held.lock().unwrap().sample_rate(), 96_000.0);
    assert_eq!(rig.held.lock().unwrap().channels(), 8);
    let still = rig.play(0.1);
    assert!(still.iter().all(|s| *s == 0.0), "stopped: {still:?}");
    let (stands, rolls) = rig.stands(member);
    assert!((stands - was).abs() < 0.01 && !rolls, "{stands} for {was}");

    // the pass was left paused, so a play goes on with it
    rig.act(member, json!({"verb": "play"}));
    let heard = rig.play(0.5);
    assert!(heard[0] > 0.3 && heard[7] == 0.0, "{heard:?}");
    let (now, _) = rig.stands(member);
    assert!((now - stands - 0.5).abs() < 0.05, "{now} from {stands}");
}

/// **An audio editor's file is heard again** from where it was.
#[test]
fn an_audio_editor_goes_on_from_where_it_was() {
    let mut rig = Rig::new("audio");
    let member = rig.audio();
    rig.act(member, json!({"verb": "play", "at": 0.0}));
    assert!(rig.play(0.5)[0] > 0.3, "it plays");
    let (was, _) = rig.stands(member);
    rig.reopen(&rate(96_000)).unwrap();
    rig.play(0.05);
    let (stands, rolls) = rig.stands(member);
    assert!((stands - was).abs() < 0.01 && !rolls, "{stands} for {was}");
    let said = rig.app.query(&mut rig.editing, member, "transport");
    assert_eq!(said["paused"], true, "{said}");
    rig.act(member, json!({"verb": "play"}));
    assert!(rig.play(0.3)[0] > 0.3, "it plays again");
    let (now, _) = rig.stands(member);
    assert!((now - stands - 0.3).abs() < 0.05, "{now} from {stands}");
}

/// **A roll goes on from where it was**, its loop with it.
#[test]
fn a_roll_goes_on_from_where_it_was() {
    let mut rig = Rig::new("roll");
    let notes: Vec<Value> = (0..4)
        .map(|beat| json!([beat, {"midinote": 72, "dur": 1.0, "amp": 0.3}]))
        .collect();
    let opened = rig.app.call(
        &mut rig.editing,
        &json!({"verb": "openNotes", "key": "roll", "rate": SR,
            "sequence": {"events": notes.iter().map(|n| json!({"at": n[0], "data": n[1]}))
                .collect::<Vec<_>>()}}),
    );
    let member = opened["member"].as_u64().expect("opened") as MemberId;
    rig.act(member, json!({"verb": "open"}));
    rig.act(
        member,
        json!({"verb": "play", "range": [1.0, 2.0], "looping": true}),
    );
    assert!(rig.play(0.5)[0] > 0.01, "it plays");
    let (was, _) = rig.stands(member);
    rig.reopen(&rate(96_000)).unwrap();
    rig.play(0.05);
    let (stands, rolls) = rig.stands(member);
    assert!((stands - was).abs() < 0.01 && !rolls, "{stands} for {was}");
    rig.act(member, json!({"verb": "resume"}));
    let heard = rig.play(1.0);
    assert!(heard[0] > 0.01, "it plays again: {heard:?}");
    let (now, rolls) = rig.stands(member);
    assert!(rolls && (now - stands).abs() < 0.05, "{now}: once round");
}

/// **A configuration the device refuses leaves the engine it had**, says why,
/// and what plays on it plays; and with a device that opens nothing at all the
/// work is there, and is heard again when one is back.
#[test]
fn a_refused_configuration_leaves_the_one_before() {
    let mut rig = Rig::new("refused");
    let member = rig.multitrack();
    let why = rig.reopen(&rate(44_100)).unwrap_err();
    assert!(why.contains("44100"), "{why}");
    assert_eq!(
        rig.held.lock().unwrap().config(),
        &EngineConfig::default(),
        "what it runs with is what it had"
    );
    rig.act(member, json!({"verb": "play"}));
    assert!(rig.play(0.4)[0] > 0.3, "it plays as before");

    rig.card.0.lock().unwrap().rates.clear();
    assert!(rig.reopen(&rate(96_000)).is_err());
    assert_eq!(rig.play(0.05)[0], 0.0, "nothing processes it");
    rig.card.0.lock().unwrap().rates = vec![96_000];
    rig.reopen(&rate(96_000)).unwrap();
    rig.act(member, json!({"verb": "play"}));
    assert!(rig.play(0.4)[0] > 0.3, "it plays on the one that is back");
}

/// **The input is open after if it was before**, a file heard on its own is
/// said stopped, and the clock never goes back.
#[test]
fn the_input_and_the_clock_go_on() {
    let mut rig = Rig::new("input");
    let take = rig.take();
    rig.held.lock().unwrap().open_input().unwrap();
    let path = take.path.to_string();
    rig.app.listen(Listen::Play { path, level: 1.0 });
    assert!(rig.play(0.3)[0] > 0.3);
    let secs = |rig: &Rig| {
        let engine = rig.held.lock().unwrap();
        engine.reading().current_samples() as f64 / f64::from(engine.sample_rate())
    };
    let before = secs(&rig);
    rig.reopen(&rate(96_000)).unwrap();
    assert_eq!(rig.app.heard(), Some(Heard::Stopped(None)));
    assert_eq!(rig.held.lock().unwrap().inputs(), 1);
    let after = secs(&rig);
    assert!(
        after >= before && after - before < 0.01,
        "{before} to {after}"
    );
    rig.play(0.01);
    std::thread::sleep(Duration::from_millis(1));
    assert!(secs(&rig) > after);
}
