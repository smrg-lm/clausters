//! **A file heard on its own**: played by the application's half that holds
//! the engine, on a transport and at a level of its own, said stopped at its
//! end, and let go of whole.

#![cfg(feature = "synth")]

use std::sync::{Arc, Mutex};

use clausters::server::engine::{BLOCK_SIZE, Engine, engine_pair};
use clausters_app_engine::AppEngine;
use clausters_app_engine::app::App;
use clausters_apps::takes::{Heard, Listen};

const SR: f64 = 48_000.0;

/// A mono float file of `frames` frames at `rate`, every one `0.5`.
fn file(name: &str, rate: u32, frames: usize) -> String {
    let path = std::env::temp_dir().join(format!("listening-{name}-{}.wav", std::process::id()));
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: rate,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut w = hound::WavWriter::create(&path, spec).unwrap();
    for _ in 0..frames {
        w.write_sample(0.5f32).unwrap();
    }
    w.finalize().unwrap();
    path.to_string_lossy().into_owned()
}

struct Rig {
    engine: Engine,
    held: Arc<Mutex<AppEngine>>,
    app: App,
    said: Vec<Heard>,
}

impl Rig {
    fn new() -> Rig {
        let (engine, handle) = engine_pair(SR as f32, 2);
        let held = Arc::new(Mutex::new(AppEngine::over(handle)));
        let app = App::new(Arc::clone(&held));
        Rig {
            engine,
            held,
            app,
            said: Vec::new(),
        }
    }

    fn ask(&mut self, ask: Listen) {
        self.said.extend(self.app.listen(ask));
    }

    fn play(&mut self, path: &str, level: f64) {
        self.ask(Listen::Play {
            path: path.into(),
            level,
        });
    }

    /// `n` blocks, the application's turn after each: the left side.
    fn blocks(&mut self, n: usize) -> Vec<f32> {
        let mut out = vec![0.0f32; BLOCK_SIZE * 2];
        let mut left = Vec::new();
        for _ in 0..n {
            self.engine.process_block(&mut out);
            left.extend(out.as_chunks::<2>().0.iter().map(|f| f[0]));
            let mut held = self.held.lock().unwrap();
            held.pump();
            held.fill_readers();
            drop(held);
            self.said.extend(self.app.heard());
        }
        left
    }

    fn nodes(&self) -> usize {
        self.held
            .lock()
            .unwrap()
            .handle()
            .counters()
            .synths
            .load(std::sync::atomic::Ordering::Relaxed) as usize
    }
}

/// **What a file is, is said without playing it**, and one that is no sound
/// says why.
#[test]
fn a_files_header_is_said() {
    let path = file("header", 44_100, 441);
    let mut rig = Rig::new();
    rig.ask(Listen::About(path.clone()));
    rig.ask(Listen::About("/nowhere/at/all.wav".into()));
    match &rig.said[0] {
        Heard::About { path: of, header } => {
            let header = header.as_ref().unwrap();
            assert_eq!(of, &path);
            assert_eq!((header.frames, header.channels), (441, 1));
            assert_eq!(header.rate, 44_100.0);
        }
        other => panic!("{other:?}"),
    }
    assert!(matches!(&rig.said[1], Heard::About { header: Err(_), .. }));
    let _ = std::fs::remove_file(&path);
}

/// **It sounds at its level, glides to another, and is said stopped at its
/// end, once.**
#[test]
fn a_file_is_heard_at_its_own_level_to_its_end() {
    let path = file("plays", SR as u32, 24_000);
    let mut rig = Rig::new();
    rig.play(&path, 0.5);
    let heard = rig.blocks(150);
    assert_eq!(rig.said, [Heard::Playing(path.clone())]);
    assert_eq!(heard[9_000], 0.25, "at half its level");
    rig.ask(Listen::Level(1.0));
    let heard = rig.blocks(80);
    assert!((heard[4_000] - 0.5).abs() < 1e-3, "at its own");
    let step = heard.windows(2).map(|w| (w[1] - w[0]).abs());
    assert!(step.fold(0.0, f32::max) < 0.01, "with no step");
    rig.blocks(300);
    assert_eq!(rig.said.len(), 2, "{:?}", rig.said);
    assert_eq!(rig.said[1], Heard::Stopped(None));
    assert!(rig.blocks(4).iter().all(|s| *s == 0.0));
    let _ = std::fs::remove_file(&path);
}

/// **A file at another rate lasts what it lasts**: half a second at 24 kHz is
/// half a second.
#[test]
fn a_file_at_another_rate_plays_at_its_own_speed() {
    let path = file("rate", 24_000, 12_000);
    let mut rig = Rig::new();
    rig.play(&path, 1.0);
    let heard = rig.blocks(600);
    let sounding = heard.iter().filter(|s| s.abs() > 0.25).count();
    assert!((23_000..=24_100).contains(&sounding), "{sounding} samples");
    let _ = std::fs::remove_file(&path);
}

/// **One file after another, and nothing left behind**: a stop fades with no
/// click, the next file takes the place of the last, and a close frees every
/// node once the stop has faded.
#[test]
fn what_it_made_goes_when_it_closes() {
    let (a, b) = (
        file("one", SR as u32, 48_000),
        file("two", SR as u32, 48_000),
    );
    let mut rig = Rig::new();
    rig.blocks(2);
    let before = rig.nodes();
    rig.play(&a, 1.0);
    rig.blocks(60);
    rig.ask(Listen::Stop);
    rig.blocks(20);
    rig.play(&b, 1.0);
    assert_eq!(rig.blocks(60)[3_000], 0.5);
    let one = rig.nodes();
    rig.ask(Listen::Close);
    let heard = rig.blocks(60);
    let step = heard.windows(2).map(|w| (w[1] - w[0]).abs());
    assert!(step.fold(0.0, f32::max) < 0.01, "the close is a fade");
    assert!(one > before);
    assert_eq!(rig.nodes(), before);
    // and it plays again after
    rig.play(&a, 1.0);
    assert_eq!(rig.blocks(60)[3_000], 0.5);
    for path in [a, b] {
        let _ = std::fs::remove_file(&path);
    }
}
