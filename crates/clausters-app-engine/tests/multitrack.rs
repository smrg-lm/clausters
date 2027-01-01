//! **A multitrack's track read by the application is the track the clip
//! readers played**: one region, through the document's reading and the
//! core's arithmetic, against the same region planned as a clip and played
//! by the engine's reader def -- with fades, a playrate, a source at another
//! rate and a loop.

#![cfg(feature = "synth")]

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::{Arc, Mutex};

use clausters::dsp::buffer::Buffer;
use clausters::server::engine::{BLOCK_SIZE, Cmd, engine_pair};
use clausters_app_engine::take::{Headers, PlacedRead};
use clausters_app_engine::{AppEngine, EngineMedium};
use clausters_core::graphs::mixer;
use clausters_core::wire::ids::{IdShare, IdSpaces, ServerShape, Space};
use clausters_document::multitrack::nodes::{self, SourceInfo};
use clausters_document::multitrack::read::{PlacedList, PlacedSource};
use clausters_document::multitrack::read::{SourceShape, track_reads};
use clausters_document::multitrack::{Content, Fade, Multitrack, Region, TakeLane, Track, Window};
use clausters_document::parts::TakeFile;
use clausters_document::timebase::Second;
use clausters_document::{Lifetime, NodeId, Opaque, SourceId, SourceRef};
use clausters_editing::apply::Medium;
use clausters_editing::instance::{Op, Port, Ports};

const SR: f64 = 48_000.0;

/// A mono float file at `rate`, a smooth signal so a reading between two
/// frames is a small number.
fn source(name: &str, rate: u32, frames: usize) -> (String, Vec<f32>) {
    let values: Vec<f32> = (0..frames)
        .map(|n| (n as f32 * 0.003).sin() * 0.5)
        .collect();
    let path = std::env::temp_dir().join(format!("mt-read-{name}-{}.wav", std::process::id()));
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: rate,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut w = hound::WavWriter::create(&path, spec).unwrap();
    for &v in &values {
        w.write_sample(v).unwrap();
    }
    w.finalize().unwrap();
    (path.to_string_lossy().into_owned(), values)
}

fn multitrack(region: Region) -> Multitrack {
    let mut track = Track::new(NodeId(1), NodeId(2));
    track.channels = 1;
    track.take_lanes[0] = TakeLane {
        regions: vec![region],
        ..TakeLane::new(NodeId(2))
    };
    Multitrack {
        tracks: vec![track],
        channels: 1,
        ..Multitrack::default()
    }
}

/// **The region, read by the application** at the engine's rate.
fn read(multitrack: &Multitrack, path: &str, rate: f64, frames: usize, n: usize) -> Vec<f32> {
    let shapes = HashMap::from([(
        SourceId(9),
        SourceShape {
            channels: 1,
            frames: frames as u64,
            rate,
        },
    )]);
    let track = track_reads(
        multitrack,
        SR,
        &shapes,
        &BTreeSet::new(),
        &mut Default::default(),
    )
    .remove(0);
    let sources = BTreeMap::from([(
        SourceId(9),
        PlacedSource::File(TakeFile {
            path: path.into(),
            peaks: None,
            channels: 1,
            frames: frames as u64,
            rate,
            version: 0,
        }),
    )]);
    let list = PlacedList {
        tier: Default::default(),
        regions: track.regions.into(),
        sources: Arc::new(sources),
        frames: track.frames,
    };
    let placed =
        PlacedRead::over(&list, 1, &mut Headers::default(), &Arc::default()).expect("it reads");
    placed.read(0, n, 0)
}

/// **The same region, planned as a clip and played by its reader def** on
/// an engine, block by block.
fn played(multitrack: &Multitrack, values: &[f32], rate: f64, n: usize) -> Vec<f32> {
    let (mut engine, handle) = engine_pair(SR as f32, 2);
    let app = Arc::new(Mutex::new(AppEngine::over(handle)));
    let mut ids = IdSpaces::new(ServerShape::DEFAULT, IdShare::WHOLE);
    let bufnum = ids.alloc(Space::Buffers, 1).unwrap() as i32;
    let transport = ids.alloc(Space::Transports, 1).unwrap() as i32;
    let buffer = Buffer::new(values.to_vec(), 1, values.len(), rate);
    assert!(app.lock().unwrap().push(vec![Cmd::SetBuffer {
        index: bufnum as usize,
        buffer: Some(Arc::new(buffer)),
    }]));
    let sources = HashMap::from([(
        SourceId(9),
        SourceInfo {
            buffer: bufnum,
            channels: 1,
            duration: Some(values.len() as f64 / rate),
        },
    )]);
    let plan = nodes::plan(multitrack, SR, &sources);
    let reader = plan.tracks[0].clips[0].readers[0].clone();
    let ports: Ports = [
        ("out0", 0.0),
        ("out1", 1.0),
        ("buf", f64::from(reader.buffer)),
        ("chan", 0.0),
        ("at", reader.at),
        ("span", reader.span),
        ("start", reader.start),
        ("loop", f64::from(u8::from(reader.looping))),
        ("rate", reader.rate),
        ("fade_in", reader.fade_in),
        ("fade_out", reader.fade_out),
        ("fade_in_shape", f64::from(reader.fade_in_shape.0)),
        ("fade_in_curve", reader.fade_in_shape.1),
        ("fade_out_shape", f64::from(reader.fade_out_shape.0)),
        ("fade_out_curve", reader.fade_out_shape.1),
    ]
    .into_iter()
    .map(|(port, value)| (port.to_string(), Port::Number(value)))
    .collect();
    let mut medium = EngineMedium::new(Arc::clone(&app));
    medium
        .apply(
            vec![
                Op::Def {
                    family: "synth".into(),
                    spec: mixer::reader_def(),
                },
                Op::Follow {
                    handle: "group".into(),
                    transport,
                },
                Op::Synth {
                    handle: "reader".into(),
                    def: mixer::reader_name(),
                    target: "group".into(),
                    ports,
                },
                Op::TransportRun {
                    transport,
                    rolling: true,
                },
            ],
            &mut ids,
        )
        .expect("applied");
    let mut out = vec![0.0f32; BLOCK_SIZE * 2];
    let mut left = Vec::new();
    while left.len() < n {
        engine.process_block(&mut out);
        app.lock().unwrap().pump();
        left.extend(out.as_chunks::<2>().0.iter().map(|f| f[0]));
    }
    left.truncate(n);
    left
}

fn region(at: f64, len: f64, start: f64, playrate: f64, looping: bool) -> Region {
    let content = Content::Window {
        window: Window {
            source: SourceRef {
                source: SourceId(9),
                lifetime: Lifetime::Session,
                generation: 0,
                range: None,
            },
            start,
            duration: len,
        },
        playrate,
        args: Opaque::none(),
        looping,
    };
    let mut region = Region::new(NodeId(3), Second(at), Second(len), content);
    region.fade_in = Some(Fade::of(Second(0.01)));
    region.fade_out = Some(Fade::of(Second(0.02)));
    region
}

/// The largest difference between the two readings.
fn worst(a: &[f32], b: &[f32]) -> f32 {
    a.iter()
        .zip(b)
        .map(|(x, y)| (x - y).abs())
        .fold(0.0, f32::max)
}

#[test]
fn a_region_read_by_the_application_is_the_clip_it_was() {
    let cases = [
        ("plain", 48_000, region(0.02, 0.2, 0.05, 1.0, false)),
        ("rate", 44_100, region(0.02, 0.2, 0.05, 1.0, false)),
        ("playrate", 48_000, region(0.01, 0.2, 0.1, 0.75, false)),
        ("loop", 48_000, region(0.01, 0.3, 0.05, 1.0, true)),
        ("short", 48_000, region(0.0, 0.5, 0.15, 1.0, false)),
    ];
    for (name, rate, region) in cases {
        let frames = rate as usize / 5;
        let (path, values) = source(name, rate, frames);
        let multitrack = multitrack(region);
        let n = 30_000;
        let new = read(&multitrack, &path, f64::from(rate), frames, n);
        let old = played(&multitrack, &values, f64::from(rate), n);
        assert!(new.iter().any(|&s| s != 0.0), "{name}: the region sounds");
        let error = worst(&new, &old);
        assert!(error < 1e-4, "{name}: the readings differ by {error}");
        let _ = std::fs::remove_file(&path);
    }
}

/// **A multitrack plays on an engine the application holds**: its track's
/// regions read by the application into the track's fed buffers, played by
/// the track's feed reader through its strip and the master, with nothing
/// walked. Past the cue and the play's ramp, the output is the track as
/// the application reads it.
#[test]
fn a_multitrack_plays_its_tracks_on_an_engine_it_holds() {
    use clausters_app_engine::held::Readers;
    use clausters_apps::editing::held::HeldEngine;
    use clausters_apps::takes::{HeldList, HeldTake};
    use clausters_document::multitrack::nodes::PlannedFeed;
    use clausters_editing::playback::{MultitrackPlayback, View};

    let (path, values) = source("plays", 48_000, 24_000);
    let mut region = region(0.0, 0.5, 0.0, 1.0, false);
    region.fade_in = Some(Fade::of(Second(0.0)));
    let multitrack = multitrack(region);
    let expected = read(&multitrack, &path, SR, values.len(), 24_000);

    let (mut engine, handle) = engine_pair(SR as f32, 2);
    let app = Arc::new(Mutex::new(AppEngine::over(handle)));
    let mut ids = IdSpaces::new(ServerShape::DEFAULT, IdShare::WHOLE);
    let mut readers = Readers::new(Arc::clone(&app));
    let shapes = HashMap::from([(
        SourceId(9),
        SourceShape {
            channels: 1,
            frames: values.len() as u64,
            rate: SR,
        },
    )]);
    let track = track_reads(
        &multitrack,
        SR,
        &shapes,
        &BTreeSet::new(),
        &mut Default::default(),
    )
    .remove(0);
    let sources = BTreeMap::from([(
        SourceId(9),
        PlacedSource::File(TakeFile {
            path: path.as_str().into(),
            peaks: None,
            channels: 1,
            frames: values.len() as u64,
            rate: SR,
            version: 0,
        }),
    )]);
    let take = HeldTake {
        speed: 1.0,
        reader: 1,
        revision: 1,
        list: HeldList::Placed(PlacedList {
            tier: Default::default(),
            regions: track.regions.into(),
            sources: Arc::new(sources),
            frames: track.frames,
        }),
        channels: 1,
        rate: SR,
        gain: None,
        lands_on: None,
    };
    let buffers = readers.take(0, &take, &mut ids).expect("the take reads");
    let feeds = HashMap::from([(
        NodeId(1),
        PlannedFeed {
            buffers,
            frames: track.frames as f64,
        },
    )]);
    let mut playback = MultitrackPlayback::in_medium(EngineMedium::new(Arc::clone(&app)));
    let steps = playback
        .sync_fed(&multitrack, SR, &feeds, 1.0, &mut ids)
        .expect("synced");
    assert!(steps.is_empty(), "nothing to walk: {steps:?}");
    assert!(playback.play(false, View::default()).is_empty());
    let mut out = vec![0.0f32; BLOCK_SIZE * 2];
    let mut left = Vec::new();
    while left.len() < 24_000 {
        engine.process_block(&mut out);
        app.lock().unwrap().pump();
        left.extend(out.as_chunks::<2>().0.iter().map(|f| f[0]));
        app.lock().unwrap().fill_readers();
    }
    let first = left
        .iter()
        .position(|&s| s != 0.0)
        .expect("the track was heard");
    assert!(first < 12_000, "the cue took {first} samples");
    let rolled = first / BLOCK_SIZE * BLOCK_SIZE;
    for i in rolled + 256..rolled + 8_000 {
        let want = expected[i - rolled];
        assert!(
            (left[i] - want).abs() < 1e-5,
            "sample {i}: {} against {want}",
            left[i]
        );
    }
    let _ = std::fs::remove_file(&path);
}

/// **A multitrack member, driven by the application that holds its engine**:
/// opened over a take the application resolved, it plays its track on the
/// engine; a region moved by a route that is not a turn (a script's handle)
/// is heard where it now is once the multitrack is sounded again, its track's
/// readers the same nodes; and one made again for a master of another width is
/// heard too.
#[test]
fn a_multitrack_member_plays_and_follows_an_edit_in_its_application() {
    use clausters_app_engine::app::App;
    use clausters_apps::editing::{Editing, Member};

    let (path, values) = source("member", 48_000, 24_000);
    let mut region = region(0.0, 0.5, 0.0, 1.0, false);
    region.fade_in = Some(Fade::of(Second(0.0)));
    let multitrack = multitrack(region);
    let expected = read(&multitrack, &path, SR, values.len(), 24_000);

    let (mut engine, handle) = engine_pair(SR as f32, 2);
    let app_engine = Arc::new(Mutex::new(AppEngine::over(handle)));
    let mut app = App::new(Arc::clone(&app_engine));
    let mut editing = Editing::new();
    app.hold(&mut editing);
    let opened = app.call(
        &mut editing,
        &serde_json::json!({"verb": "openMultitrack", "key": "mt",
            "multitrack": serde_json::to_value(&multitrack).unwrap(), "rate": SR}),
    );
    let member = opened["member"].as_u64().expect("opened") as u32;
    let Some(Member::Multitrack(editor)) = editing.member_mut(member) else {
        panic!("not a multitrack");
    };
    editor.set_takes(HashMap::from([(
        SourceId(9),
        TakeFile {
            path: path.as_str().into(),
            peaks: None,
            channels: 1,
            frames: values.len() as u64,
            rate: SR,
            version: 0,
        },
    )]));
    let ran = app.act(
        &mut editing,
        member,
        serde_json::json!({"verb": "open"}),
        1,
        None,
    );
    assert!(matches!(ran.end, Some(Ok(_))), "{:?}", ran.end);
    let ran = app.act(
        &mut editing,
        member,
        serde_json::json!({"verb": "play"}),
        2,
        None,
    );
    assert!(matches!(ran.end, Some(Ok(_))), "{:?}", ran.end);
    let left = blocks(&mut engine, &app_engine, &mut app, &mut editing, 24_000);
    let first = left.iter().position(|&s| s != 0.0).expect("heard");
    let rolled = first / BLOCK_SIZE * BLOCK_SIZE;
    for i in rolled + 256..rolled + 4_000 {
        assert!((left[i] - expected[i - rolled]).abs() < 1e-5, "sample {i}");
    }
    let rolling = app.query(&mut editing, member, "transport");
    assert_eq!(rolling["rolling"], true, "{rolling}");
    let output = app.query(&mut editing, member, "output");
    assert_eq!(output["starved"], 0, "{output}");

    // the region moved a tenth of a second later, by a script's handle
    app.act(
        &mut editing,
        member,
        serde_json::json!({"verb": "stop", "mark": 0.0}),
        3,
        None,
    );
    let Some(Member::Multitrack(editor)) = editing.member(member) else {
        panic!("not a multitrack");
    };
    let shared = editor.shared();
    shared.lock().unwrap().tracks[0].take_lanes[0].regions[0].position = Second(0.1);
    let ran = app.act(
        &mut editing,
        member,
        serde_json::json!({"verb": "sound"}),
        4,
        None,
    );
    assert!(matches!(ran.end, Some(Ok(_))), "{:?}", ran.end);
    let _ = blocks(&mut engine, &app_engine, &mut app, &mut editing, 4_096);
    app.act(
        &mut editing,
        member,
        serde_json::json!({"verb": "play"}),
        5,
        None,
    );
    let left = blocks(&mut engine, &app_engine, &mut app, &mut editing, 24_000);
    // From the top the region is silent for a tenth of a second: what
    // sounds before it is at most the stream's fade out of the frames it
    // kept from before the edit, into the refill of the new take.
    let early = left[..4_700].iter().fold(0.0f32, |a, b| a.max(b.abs()));
    assert!(early < 0.01, "the region sounds before it starts: {early}");
    let late = left[4_800..12_000]
        .iter()
        .fold(0.0f32, |a, b| a.max(b.abs()));
    assert!(late > 0.3, "the region sounds where it is: {late}");

    // **A master of another width is the multitrack made again over the same
    // takes**, stopped or rolling, and its track goes on being heard
    let width = |channels: usize| {
        let mut multitrack = shared.lock().unwrap();
        multitrack.channels = channels;
        multitrack.tracks[0].take_lanes[0].regions[0].position = Second(0.0);
    };
    let mut act = |seq: u64, verb: serde_json::Value, n: usize| {
        let ran = app.act(&mut editing, member, verb, seq, None);
        assert!(matches!(ran.end, Some(Ok(_))), "{:?}", ran.end);
        blocks(&mut engine, &app_engine, &mut app, &mut editing, n)
    };
    let loudest = |left: &[f32]| left.iter().fold(0.0f32, |a, b| a.max(b.abs()));
    act(6, serde_json::json!({"verb": "stop", "mark": 0.0}), 4_096);
    width(2);
    act(7, serde_json::json!({"verb": "sound"}), 4_096);
    let left = act(8, serde_json::json!({"verb": "play"}), 6_000);
    assert!(loudest(&left) > 0.2, "made again while stopped");
    width(1);
    let left = act(9, serde_json::json!({"verb": "sound"}), 12_000);
    assert!(loudest(&left[6_000..]) > 0.2, "made again while it rolls");
    let _ = std::fs::remove_file(&path);
}

/// **Playing a multitrack writes nothing in it**: a track is as wide as what
/// it plays in the plan, and its own width stays the document's, so a mono
/// box taken off a stereo track and put back by an undo leaves the multitrack
/// that was opened.
#[test]
fn a_track_s_width_is_the_document_s_whatever_it_plays() {
    use clausters_app_engine::app::App;
    use clausters_apps::editing::{Editing, Member};
    use serde_json::json;

    let (path, values) = source("width", 48_000, 24_000);
    let mut multitrack = multitrack(region(0.0, 0.5, 0.0, 1.0, false));
    multitrack.tracks[0].channels = 2;
    let (engine, handle) = engine_pair(SR as f32, 2);
    let mut app = App::new(Arc::new(Mutex::new(AppEngine::over(handle))));
    let mut editing = Editing::new();
    app.hold(&mut editing);
    let opened = app.call(
        &mut editing,
        &json!({"verb": "openMultitrack", "key": "mt",
            "multitrack": serde_json::to_value(&multitrack).unwrap(), "rate": SR}),
    );
    let member = opened["member"].as_u64().expect("opened") as u32;
    let Some(Member::Multitrack(editor)) = editing.member_mut(member) else {
        panic!("not a multitrack");
    };
    editor.set_takes(HashMap::from([(
        SourceId(9),
        TakeFile {
            path: path.as_str().into(),
            peaks: None,
            channels: 1,
            frames: values.len() as u64,
            rate: SR,
            version: 0,
        },
    )]));
    let shared = editor.shared();
    let opened = shared.lock().unwrap().clone();
    let tracks = || shared.lock().unwrap().tracks.clone();
    let mut act = |action| {
        let ran = app.act(&mut editing, member, action, 1, None);
        assert!(matches!(ran.end, Some(Ok(_))), "{:?}", ran.end);
    };
    act(json!({"verb": "open"}));
    assert_eq!(tracks(), opened.tracks, "sounded");
    act(json!({"verb": "handle", "call": {"verb": "apply",
        "intent": {"intent": "settakelane", "take_lane": 2, "regions": []}}}));
    assert_eq!(tracks()[0].channels, 2, "empty");
    act(json!({"verb": "undo"}));
    assert_eq!(tracks(), opened.tracks, "undone");
    drop(engine);
    let _ = std::fs::remove_file(&path);
}

/// **A tempo takes a stopped transport to where the cursor's beat now is**,
/// and so does the step of the history that takes it back.
#[test]
fn a_stopped_transport_follows_the_cursor_s_beat_through_a_tempo() {
    use clausters_app_engine::app::App;
    use clausters_apps::editing::Editing;
    use serde_json::json;

    let multitrack = multitrack(region(0.0, 0.5, 0.0, 1.0, false));
    let (mut engine, handle) = engine_pair(SR as f32, 2);
    let app_engine = Arc::new(Mutex::new(AppEngine::over(handle)));
    let mut app = App::new(Arc::clone(&app_engine));
    let mut editing = Editing::new();
    app.hold(&mut editing);
    let opened = app.call(
        &mut editing,
        &json!({"verb": "openMultitrack", "key": "mt",
            "multitrack": serde_json::to_value(&multitrack).unwrap(), "rate": SR}),
    );
    let member = opened["member"].as_u64().expect("opened") as u32;
    let mut act = |action: serde_json::Value| {
        let ran = app.act(&mut editing, member, action, 1, None);
        assert!(!matches!(ran.end, Some(Err(_))), "{:?}", ran.end);
        let _ = blocks(&mut engine, &app_engine, &mut app, &mut editing, 4_096);
        let transport = app.query(&mut editing, member, "transport")["transport"]
            .as_u64()
            .expect("a transport") as usize;
        app_engine.lock().unwrap().transport_position(transport)
    };
    act(json!({"verb": "open"}));
    let tempo = |tempo: f64| {
        json!({"verb": "handle", "call": {"verb": "apply",
            "intent": {"intent": "settempomap", "tempo": [{"at": 0.0, "tempo": tempo}]}}})
    };
    act(tempo(2.0));
    let half = (SR / 2.0) as u64;
    assert_eq!(act(json!({"verb": "locate", "at": 0.5})), half);
    assert_eq!(act(tempo(1.0)), 2 * half, "beat 1 is at one second");
    assert_eq!(act(json!({"verb": "undo"})), half);
    assert_eq!(act(json!({"verb": "redo"})), 2 * half);
}

/// **Another multitrack in the window starts at the start**: the transport
/// goes back with the position cursor on New, Close and Open, whatever place
/// the last one left it at.
#[test]
fn another_multitrack_takes_the_transport_to_the_start() {
    use clausters_app_engine::app::App;
    use clausters_apps::editing::Editing;
    use serde_json::json;

    let multitrack = multitrack(region(0.0, 0.5, 0.0, 1.0, false));
    let folder = std::env::temp_dir().join(format!("clausters-restart-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join("restart.json");
    let (mut engine, handle) = engine_pair(SR as f32, 2);
    let app_engine = Arc::new(Mutex::new(AppEngine::over(handle)));
    let mut app = App::new(Arc::clone(&app_engine));
    let mut editing = Editing::new();
    app.hold(&mut editing);
    let opened = app.call(
        &mut editing,
        &json!({"verb": "openMultitrack", "key": "mt",
            "multitrack": serde_json::to_value(&multitrack).unwrap(), "rate": SR}),
    );
    let member = opened["member"].as_u64().expect("opened") as u32;
    let mut act = |action: serde_json::Value| {
        let ran = app.act(&mut editing, member, action, 1, None);
        assert!(!matches!(ran.end, Some(Err(_))), "{:?}", ran.end);
        let _ = blocks(&mut engine, &app_engine, &mut app, &mut editing, 4_096);
        let transport = app.query(&mut editing, member, "transport")["transport"]
            .as_u64()
            .expect("a transport") as usize;
        app_engine.lock().unwrap().transport_position(transport)
    };
    act(json!({"verb": "open"}));
    act(json!({"verb": "save", "path": path}));
    for change in [
        json!({"verb": "new_file"}),
        json!({"verb": "open", "path": path}),
        json!({"verb": "close_file"}),
    ] {
        assert_ne!(act(json!({"verb": "locate", "at": 0.25})), 0);
        assert_eq!(act(change.clone()), 0, "{change}");
    }
    std::fs::remove_file(&path).unwrap();
    let _ = std::fs::remove_dir(&folder);
}

/// Blocks of the engine, the application's turn and the readers' fill
/// after each: the left side.
fn blocks(
    engine: &mut clausters::server::engine::Engine,
    app_engine: &Mutex<AppEngine>,
    app: &mut clausters_app_engine::app::App,
    editing: &mut clausters_apps::editing::Editing,
    n: usize,
) -> Vec<f32> {
    let mut out = vec![0.0f32; BLOCK_SIZE * 2];
    let mut left = Vec::new();
    while left.len() < n {
        engine.process_block(&mut out);
        let _ = app.landed(editing);
        left.extend(out.as_chunks::<2>().0.iter().map(|f| f[0]));
        app_engine.lock().unwrap().fill_readers();
    }
    left
}

/// **A multitrack opens from its folder**: its take's header read, its peaks
/// measured into the multitrack's `peaks/` while the window is already open,
/// its track heard; and a save writes the take relative to the folder.
#[test]
fn a_multitrack_opens_from_its_files_and_saves_relative_paths() {
    use clausters_app_engine::app::App;
    use clausters_apps::editing::Editing;
    use clausters_apps::multitrack::file::MultitrackFile;
    use clausters_document::file::Source;
    use clausters_document::{Document, Lifetime};

    let folder = std::env::temp_dir().join(format!("mt-session-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    let (made, values) = source("session", 48_000, 24_000);
    std::fs::rename(&made, folder.join("take.wav")).unwrap();
    let mut region = region(0.0, 0.5, 0.0, 1.0, false);
    region.fade_in = Some(Fade::of(Second(0.0)));
    let doc = MultitrackFile::new(Document::empty())
        .with_multitrack(multitrack(region))
        .with_source(SourceId(9), Source::file("take.wav", Lifetime::Session));
    let path = folder.join("song.json");
    std::fs::write(&path, serde_json::to_string(&doc).unwrap()).unwrap();

    let (mut engine, handle) = engine_pair(SR as f32, 2);
    let app_engine = Arc::new(Mutex::new(AppEngine::over(handle)));
    let mut app = App::new(Arc::clone(&app_engine));
    let mut editing = Editing::new();
    app.hold(&mut editing);
    let opened = app.call(
        &mut editing,
        &serde_json::json!({"verb": "openMultitrack", "key": "mt",
            "multitrack": {}, "rate": SR}),
    );
    let member = opened["member"].as_u64().expect("opened") as u32;
    let ran = app.act(
        &mut editing,
        member,
        serde_json::json!({"verb": "open", "path": path.to_str().unwrap()}),
        1,
        None,
    );
    let Some(Ok(answer)) = &ran.end else {
        panic!("{:?}", ran.end);
    };
    assert_eq!(answer["unresolved"], serde_json::json!([]));
    // the peaks land while the window is open
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    let peaks = folder.join("peaks");
    loop {
        let landed = app.landed(&mut editing);
        if landed
            .iter()
            .any(|ran| ran.effects.iter().any(|e| e["kind"] == "resync"))
        {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the peaks never landed"
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let measured: Vec<_> = std::fs::read_dir(&peaks).unwrap().collect();
    assert!(
        !measured.is_empty(),
        "the peaks are in the multitrack's folder"
    );

    app.act(
        &mut editing,
        member,
        serde_json::json!({"verb": "play"}),
        2,
        None,
    );
    let left = blocks(&mut engine, &app_engine, &mut app, &mut editing, 12_000);
    let heard = left.iter().fold(0.0f32, |a, b| a.max(b.abs()));
    assert!(heard > 0.3, "the multitrack's track is heard: {heard}");
    let _ = values;

    let saved_to = folder.join("again.json");
    let ran = app.act(
        &mut editing,
        member,
        serde_json::json!({"verb": "save", "path": saved_to.to_str().unwrap()}),
        3,
        None,
    );
    assert!(ran.end.is_none(), "storage confirms asynchronously");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    loop {
        let landed = app.landed(&mut editing);
        if let Some(ran) = landed
            .iter()
            .find(|ran| ran.token == 3 && ran.end.is_some())
        {
            assert!(matches!(ran.end, Some(Ok(_))), "{:?}", ran.end);
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the save never confirmed"
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let saved: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&saved_to).unwrap()).unwrap();
    assert_eq!(saved["sources"]["9"]["location"]["path"], "take.wav");
    let _ = std::fs::remove_dir_all(&folder);
}

/// **A box of notes plays in the application**: a multitrack's sequence, bound
/// to the box over it, is the transport's event lane, fed on the
/// application's turn, and its notes sound through the box's track.
/// **A multitrack of one box of notes** over source 5, four notes in its first
/// second, written into `folder`; answers its path.
fn notes_file(folder: &std::path::Path) -> std::path::PathBuf {
    use clausters_apps::multitrack::file::MultitrackFile;
    use clausters_document::events::{Event, EventSequence};
    use clausters_document::file::{Location, Source};
    use clausters_document::{Document, Lifetime};

    let notes: Vec<Event> = (0..4)
        .map(|n| {
            Event::new(
                n as f64 * 0.25,
                serde_json::json!({"midinote": 72, "dur": 0.2}),
            )
        })
        .collect();
    let mut source = Source::file("", Lifetime::Session);
    source.location = Location::Events {
        sequence: Box::new(EventSequence::new(notes)),
    };
    let mut track = Track::new(NodeId(1), NodeId(2));
    track.take_lanes[0] = TakeLane {
        regions: vec![Region::new(
            NodeId(3),
            Second(0.0),
            Second(1.0),
            Content::Window {
                window: Window {
                    source: SourceRef {
                        source: SourceId(5),
                        lifetime: Lifetime::Session,
                        generation: 0,
                        range: None,
                    },
                    start: 0.0,
                    duration: 1.0,
                },
                playrate: 1.0,
                args: Opaque::none(),
                looping: false,
            },
        )],
        ..TakeLane::new(NodeId(2))
    };
    let doc = MultitrackFile::new(Document::empty())
        .with_multitrack(Multitrack {
            tracks: vec![track],
            ..Multitrack::default()
        })
        .with_source(SourceId(5), source);
    let path = folder.join("notes.json");
    std::fs::write(&path, serde_json::to_string(&doc).unwrap()).unwrap();
    path
}

#[test]
fn a_box_of_notes_plays_on_an_engine_the_application_holds() {
    use clausters_app_engine::app::App;
    use clausters_apps::editing::Editing;

    let folder = std::env::temp_dir().join(format!("mt-notes-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    let path = notes_file(&folder);

    let (mut engine, handle) = engine_pair(SR as f32, 2);
    let app_engine = Arc::new(Mutex::new(AppEngine::over(handle)));
    let mut app = App::new(Arc::clone(&app_engine));
    let mut editing = Editing::new();
    app.hold(&mut editing);
    let opened = app.call(
        &mut editing,
        &serde_json::json!({"verb": "openMultitrack", "key": "mt", "multitrack": {}, "rate": SR}),
    );
    let member = opened["member"].as_u64().unwrap() as u32;
    let ran = app.act(
        &mut editing,
        member,
        serde_json::json!({"verb": "open", "path": path.to_str().unwrap()}),
        1,
        None,
    );
    assert!(matches!(ran.end, Some(Ok(_))), "{:?}", ran.end);
    app.act(
        &mut editing,
        member,
        serde_json::json!({"verb": "play"}),
        2,
        None,
    );
    let left = blocks(&mut engine, &app_engine, &mut app, &mut editing, 24_000);
    let heard = left.iter().fold(0.0f32, |a, b| a.max(b.abs()));
    assert!(heard > 0.01, "the notes are heard: {heard}");
    let _ = std::fs::remove_dir_all(&folder);
}

/// **A roll plays on a transport of its own**: a notes member over the
/// box's sequence takes a transport when its window opens, and the space
/// bar plays its notes there while the multitrack stands still.
#[test]
fn a_roll_plays_its_notes_on_a_transport_of_its_own() {
    use clausters_app_engine::app::App;
    use clausters_apps::editing::{Editing, Member};

    let folder = std::env::temp_dir().join(format!("mt-roll-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    let path = notes_file(&folder);

    let (mut engine, handle) = engine_pair(SR as f32, 2);
    let app_engine = Arc::new(Mutex::new(AppEngine::over(handle)));
    let mut app = App::new(Arc::clone(&app_engine));
    let mut editing = Editing::new();
    app.hold(&mut editing);
    let opened = app.call(
        &mut editing,
        &serde_json::json!({"verb": "openMultitrack", "key": "mt", "multitrack": {}, "rate": SR}),
    );
    let multitrack = opened["member"].as_u64().unwrap() as u32;
    let ran = app.act(
        &mut editing,
        multitrack,
        serde_json::json!({"verb": "open", "path": path.to_str().unwrap()}),
        1,
        None,
    );
    assert!(matches!(ran.end, Some(Ok(_))), "{:?}", ran.end);

    // the roll, over the very sequence the box reads
    let shared = match editing.member(multitrack) {
        Some(Member::Multitrack(editor)) => editor.sequence(SourceId(5)).cloned().unwrap(),
        _ => panic!("not a multitrack"),
    };
    let request = serde_json::json!({"rate": SR, "title": "roll"}).to_string();
    let opened: serde_json::Value =
        serde_json::from_str(&editing.open_notes_in(multitrack, "sequence:5", shared, &request))
            .unwrap();
    let roll = opened["member"].as_u64().unwrap() as u32;
    const WINDOW: i64 = 900;
    app.call(
        &mut editing,
        &serde_json::json!({"verb": "member", "member": roll, "call": {"verb": "sync", "window": WINDOW}}),
    );
    let ran = app.act(
        &mut editing,
        roll,
        serde_json::json!({"verb": "open"}),
        2,
        None,
    );
    let transport = ran
        .effects
        .iter()
        .find(|e| e["kind"] == "transport")
        .and_then(|e| e["transport"].as_u64())
        .expect("the roll took a transport");
    assert_ne!(transport, 0, "not the multitrack's");

    let play = serde_json::json!({"verb": "event", "addr": "/gui_event",
        "args": [WINDOW, 1, 0, "play", 0]});
    app.act(&mut editing, roll, play.clone(), 3, None);
    assert_eq!(app.query(&mut editing, roll, "transport")["rolling"], true);
    let left = blocks(&mut engine, &app_engine, &mut app, &mut editing, 24_000);
    let heard = left.iter().fold(0.0f32, |a, b| a.max(b.abs()));
    assert!(heard > 0.01, "the roll's notes are heard: {heard}");
    assert_eq!(
        app.query(&mut editing, multitrack, "transport")["rolling"],
        false,
        "the multitrack stands still"
    );

    // the space bar again stops it, and its notes are released
    app.act(&mut editing, roll, play, 4, None);
    assert_eq!(app.query(&mut editing, roll, "transport")["rolling"], false);
    let _ = blocks(&mut engine, &app_engine, &mut app, &mut editing, 24_000);
    let after = blocks(&mut engine, &app_engine, &mut app, &mut editing, 4_800);
    let tail = after.iter().fold(0.0f32, |a, b| a.max(b.abs()));
    assert!(tail < 1e-3, "nothing sounds once it stopped: {tail}");
    app.forget(&mut editing, roll);

    // **a roll whose window is gone is taken again**: the next one over the
    // same sequence is the same member, so opening and closing adds none
    let shared = match editing.member(multitrack) {
        Some(Member::Multitrack(editor)) => editor.sequence(SourceId(5)).cloned().unwrap(),
        _ => panic!("not a multitrack"),
    };
    let again: serde_json::Value =
        serde_json::from_str(&editing.open_notes_in(multitrack, "sequence:5", shared, &request))
            .unwrap();
    assert_eq!(again["member"].as_u64(), Some(u64::from(roll)));
    assert_eq!(again["structure"], opened["structure"]);
    let _ = std::fs::remove_dir_all(&folder);
}

/// **A track wider than its multitrack plays at its own width, and is
/// downmixed onto the master by the standard table**: a four-channel take
/// on a stereo multitrack is heard as its front pair with the rear pair at
/// -3 dB on each side (ITU-R BS.775), each channel a constant so the sum is
/// read off the output.
#[test]
fn a_track_wider_than_stereo_folds_onto_the_master() {
    use clausters_app_engine::app::App;
    use clausters_apps::editing::Editing;
    use clausters_apps::multitrack::file::MultitrackFile;
    use clausters_document::file::Source;
    use clausters_document::{Document, Lifetime};

    let folder = std::env::temp_dir().join(format!("mt-wide-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    use std::f32::consts::FRAC_1_SQRT_2;
    const LEVELS: [f32; 4] = [0.1, 0.2, 0.3, 0.05];
    let frames = 24_000;
    let spec = hound::WavSpec {
        channels: 4,
        sample_rate: SR as u32,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut w = hound::WavWriter::create(folder.join("wide.wav"), spec).unwrap();
    for _ in 0..frames {
        for level in LEVELS {
            w.write_sample(level).unwrap();
        }
    }
    w.finalize().unwrap();
    let mut track = Track::new(NodeId(1), NodeId(2));
    track.take_lanes[0] = TakeLane {
        regions: vec![Region::new(
            NodeId(3),
            Second(0.0),
            Second(0.5),
            Content::Window {
                window: Window {
                    source: SourceRef {
                        source: SourceId(9),
                        lifetime: Lifetime::Session,
                        generation: 0,
                        range: None,
                    },
                    start: 0.0,
                    duration: 0.5,
                },
                playrate: 1.0,
                args: Opaque::none(),
                looping: false,
            },
        )],
        ..TakeLane::new(NodeId(2))
    };
    let doc = MultitrackFile::new(Document::empty())
        .with_multitrack(Multitrack {
            tracks: vec![track],
            channels: 2,
            ..Multitrack::default()
        })
        .with_source(SourceId(9), Source::file("wide.wav", Lifetime::Session));
    let path = folder.join("wide.json");
    std::fs::write(&path, serde_json::to_string(&doc).unwrap()).unwrap();

    let (mut engine, handle) = engine_pair(SR as f32, 2);
    let app_engine = Arc::new(Mutex::new(AppEngine::over(handle)));
    let mut app = App::new(Arc::clone(&app_engine));
    let mut editing = Editing::new();
    app.hold(&mut editing);
    let opened = app.call(
        &mut editing,
        &serde_json::json!({"verb": "openMultitrack", "key": "mt", "multitrack": {}, "rate": SR}),
    );
    let member = opened["member"].as_u64().unwrap() as u32;
    let ran = app.act(
        &mut editing,
        member,
        serde_json::json!({"verb": "open", "path": path.to_str().unwrap()}),
        1,
        None,
    );
    assert!(matches!(ran.end, Some(Ok(_))), "{:?}", ran.end);
    app.act(
        &mut editing,
        member,
        serde_json::json!({"verb": "play"}),
        2,
        None,
    );
    let mut out = vec![0.0f32; BLOCK_SIZE * 2];
    let mut heard = Vec::new();
    while heard.len() < 12_000 {
        engine.process_block(&mut out);
        let _ = app.landed(&mut editing);
        heard.extend(out.as_chunks::<2>().0.iter().map(|f| (f[0], f[1])));
        app_engine.lock().unwrap().fill_readers();
    }
    let (left, right) = heard[9_000];
    let near = |a: f32, b: f32| (a - b).abs() < 1e-3;
    assert!(
        near(left, LEVELS[0] + LEVELS[2] * FRAC_1_SQRT_2)
            && near(right, LEVELS[1] + LEVELS[3] * FRAC_1_SQRT_2),
        "the four channels downmix onto two: {left} {right}"
    );
    let meters = app.query(&mut editing, member, "output");
    let levels = meters["tracks"]["1"].as_array().map_or(0, Vec::len);
    assert_eq!(levels, 4, "the track meters its four channels: {meters}");
    let _ = std::fs::remove_dir_all(&folder);
}

/// A mono effect that scales what it is given by `by`.
const MONO_HALVE: &str = r#"{
    "name": "mono_halve",
    "controls": [{"name": "in", "default": 0.0}, {"name": "out", "default": 0.0},
                 {"name": "by", "default": 0.5}],
    "ugens": [
        {"kind": "In", "inputs": [{"control": 0}]},
        {"kind": "Mul", "inputs": [{"ugen": 0}, {"control": 2}]},
        {"kind": "ReplaceOut", "inputs": [{"control": 1}, {"ugen": 1}]}
    ]
}"#;

/// **A region with effects is read apart and its effects are heard**: the
/// application reads it into a take of its own, keyed by the region, which a
/// clip of the track plays through its chain; the engine's def store says
/// what the chain is fitted with.
#[test]
fn a_region_s_effects_are_heard_through_a_take_of_its_own() {
    use clausters_app_engine::held::Readers;
    use clausters_apps::editing::held::HeldEngine;
    use clausters_apps::takes::{HeldList, HeldTake};
    use clausters_core::wire::osc::{OscMessage, OscPacket, OscType, encode};
    use clausters_document::multitrack::Effect;
    use clausters_document::multitrack::nodes::{EffectDef, PlannedFeed};
    use clausters_editing::playback::{MultitrackPlayback, View};

    let (path, values) = source("effects", 48_000, 24_000);
    let mut region = region(0.0, 0.5, 0.0, 1.0, false);
    region.fade_in = Some(Fade::of(Second(0.0)));
    let dry = multitrack(region.clone());
    let expected = read(&dry, &path, SR, values.len(), 24_000);
    region.effects = vec![Effect::new(1, "mono_halve")];
    let multitrack = multitrack(region);

    let (mut engine, handle) = engine_pair(SR as f32, 2);
    let app = Arc::new(Mutex::new(AppEngine::over(handle)));
    let packet = OscPacket::Message(OscMessage {
        addr: "/def_send".into(),
        args: vec![
            OscType::String("synth".into()),
            OscType::String(MONO_HALVE.into()),
        ],
    });
    app.lock()
        .unwrap()
        .serve_local(&encode(&packet).unwrap(), 0);
    let mut ids = IdSpaces::new(ServerShape::DEFAULT, IdShare::WHOLE);
    let mut readers = Readers::new(Arc::clone(&app));
    // **the catalog the engine reads**: its width and its controls
    let row = readers
        .defs()
        .into_iter()
        .find(|row| row["name"] == "mono_halve")
        .expect("the def is in the catalog");
    assert_eq!(row["kind"], "effect");
    assert_eq!(row["inputs"], 1);
    let controls: Vec<&str> = row["controls"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["name"].as_str().unwrap())
        .collect();
    assert_eq!(controls, ["in", "out", "by"]);

    let shapes = HashMap::from([(
        SourceId(9),
        SourceShape {
            channels: 1,
            frames: values.len() as u64,
            rate: SR,
        },
    )]);
    let track = track_reads(
        &multitrack,
        SR,
        &shapes,
        &BTreeSet::new(),
        &mut Default::default(),
    )
    .remove(0);
    assert!(track.regions.is_empty(), "the region is read apart");
    let (placed, frames) = track.apart[0].clone();
    let sources = BTreeMap::from([(
        SourceId(9),
        PlacedSource::File(TakeFile {
            path: path.as_str().into(),
            peaks: None,
            channels: 1,
            frames: values.len() as u64,
            rate: SR,
            version: 0,
        }),
    )]);
    let take = HeldTake {
        speed: 1.0,
        reader: placed.region.0,
        revision: 1,
        list: HeldList::Placed(PlacedList {
            tier: Default::default(),
            regions: vec![placed.clone()].into(),
            sources: Arc::new(sources.clone()),
            frames,
        }),
        channels: 1,
        rate: SR,
        gain: None,
        lands_on: None,
    };
    let buffers = readers.take(0, &take, &mut ids).expect("the take reads");
    let feeds = HashMap::from([(
        placed.region,
        PlannedFeed {
            buffers,
            frames: frames as f64,
        },
    )]);
    let mut playback = MultitrackPlayback::in_medium(EngineMedium::new(Arc::clone(&app)));
    playback.set_effect_defs(HashMap::from([(
        "mono_halve".to_string(),
        EffectDef {
            inputs: 1,
            outputs: 1,
            controls: vec!["in".into(), "out".into(), "by".into()],
            ..Default::default()
        },
    )]));
    playback
        .sync_fed(&multitrack, SR, &feeds, 1.0, &mut ids)
        .expect("synced");
    assert!(playback.unplayed().is_empty(), "the effect is heard");
    playback.play(false, View::default());
    let mut out = vec![0.0f32; BLOCK_SIZE * 2];
    let mut left = Vec::new();
    while left.len() < 24_000 {
        engine.process_block(&mut out);
        app.lock().unwrap().pump();
        left.extend(out.as_chunks::<2>().0.iter().map(|f| f[0]));
        app.lock().unwrap().fill_readers();
    }
    let first = left
        .iter()
        .position(|&s| s != 0.0)
        .expect("the region was heard");
    let rolled = first / BLOCK_SIZE * BLOCK_SIZE;
    for i in rolled + 2048..rolled + 8_000 {
        let want = expected[i - rolled] * 0.5;
        assert!(
            (left[i] - want).abs() < 1e-4,
            "sample {i}: {} against {want}",
            left[i]
        );
    }

    // **and rendered offline it is what played**: the mixdown of the same
    // multitrack, its effect sent by the score from what the engine was sent
    use clausters_document::multitrack::render::{Render, plan};
    let job = plan(&multitrack, &Render::mixdown()).unwrap().remove(0);
    let out = std::env::temp_dir().join(format!("mt-rt-offline-{}.wav", std::process::id()));
    let sends = vec![clausters_core::wire::osc::OscMessage {
        addr: "/def_send".into(),
        args: vec![
            OscType::String("synth".into()),
            OscType::String(MONO_HALVE.into()),
        ],
    }];
    let step = clausters_editing::render::render(
        &job,
        SR,
        clausters_editing::render::takes(
            &job.multitrack,
            Default::default(),
            SR,
            &shapes,
            &Arc::new(sources),
        ),
        Default::default(),
        HashMap::from([(
            "mono_halve".to_string(),
            EffectDef {
                inputs: 1,
                outputs: 1,
                controls: vec!["in".into(), "out".into(), "by".into()],
                ..Default::default()
            },
        )]),
        sends,
        &clausters_editing::render::Output {
            path: out.to_string_lossy().into_owned(),
            peaks: String::new(),
            format: "float".into(),
            label: "Render".into(),
        },
    )
    .expect("a score");
    clausters_app_engine::steps::carry(&[step], |_, _, _| {}).expect("it renders");
    let offline: Vec<f32> = hound::WavReader::open(&out)
        .unwrap()
        .samples::<f32>()
        .map(Result::unwrap)
        .collect();
    for i in 2048..8_000 {
        assert!(
            (offline[i] - left[rolled + i]).abs() < 1e-6,
            "sample {i}: {} offline against {} in real time",
            offline[i],
            left[rolled + i]
        );
    }
    let _ = std::fs::remove_file(&out);
    let _ = std::fs::remove_file(&path);
}

/// **A region's pan is heard in the application**: a region panned is read
/// apart, as one with effects is, and its clip pans it -- a stereo region
/// panned to the right leaves the left side silent.
#[test]
fn a_region_s_pan_is_heard_through_a_take_of_its_own() {
    use clausters_app_engine::held::Readers;
    use clausters_apps::editing::held::HeldEngine;
    use clausters_apps::takes::{HeldList, HeldTake};
    use clausters_document::multitrack::nodes::PlannedFeed;
    use clausters_editing::playback::{MultitrackPlayback, View};

    let (path, values) = source("pan", 48_000, 24_000);
    // the same samples on two channels: a stereo take
    let spec = hound::WavSpec {
        channels: 2,
        sample_rate: 48_000,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut w = hound::WavWriter::create(&path, spec).unwrap();
    for &v in &values {
        w.write_sample(v).unwrap();
        w.write_sample(v).unwrap();
    }
    w.finalize().unwrap();
    let mut region = region(0.0, 0.5, 0.0, 1.0, false);
    region.fade_in = Some(Fade::of(Second(0.0)));
    region.pan = 1.0;
    let mut multitrack = multitrack(region);
    multitrack.channels = 2;
    multitrack.tracks[0].channels = 2;

    let (mut engine, handle) = engine_pair(SR as f32, 2);
    let app = Arc::new(Mutex::new(AppEngine::over(handle)));
    let mut ids = IdSpaces::new(ServerShape::DEFAULT, IdShare::WHOLE);
    let mut readers = Readers::new(Arc::clone(&app));
    let shapes = HashMap::from([(
        SourceId(9),
        SourceShape {
            channels: 2,
            frames: values.len() as u64,
            rate: SR,
        },
    )]);
    let track = track_reads(
        &multitrack,
        SR,
        &shapes,
        &BTreeSet::new(),
        &mut Default::default(),
    )
    .remove(0);
    assert!(track.regions.is_empty(), "the region is read apart");
    let (placed, frames) = track.apart[0].clone();
    let sources = BTreeMap::from([(
        SourceId(9),
        PlacedSource::File(TakeFile {
            path: path.as_str().into(),
            peaks: None,
            channels: 2,
            frames: values.len() as u64,
            rate: SR,
            version: 0,
        }),
    )]);
    let take = HeldTake {
        speed: 1.0,
        reader: placed.region.0,
        revision: 1,
        list: HeldList::Placed(PlacedList {
            tier: Default::default(),
            regions: vec![placed.clone()].into(),
            sources: Arc::new(sources),
            frames,
        }),
        channels: track.channels as u32,
        rate: SR,
        gain: None,
        lands_on: None,
    };
    let buffers = readers.take(0, &take, &mut ids).expect("the take reads");
    let feeds = HashMap::from([(
        placed.region,
        PlannedFeed {
            buffers,
            frames: frames as f64,
        },
    )]);
    let mut playback = MultitrackPlayback::in_medium(EngineMedium::new(Arc::clone(&app)));
    playback
        .sync_fed(&multitrack, SR, &feeds, 1.0, &mut ids)
        .expect("synced");
    playback.play(false, View::default());
    let mut out = vec![0.0f32; BLOCK_SIZE * 2];
    let mut frames_out: Vec<[f32; 2]> = Vec::new();
    while frames_out.len() < 24_000 {
        engine.process_block(&mut out);
        app.lock().unwrap().pump();
        frames_out.extend(out.as_chunks::<2>().0.iter().copied());
        app.lock().unwrap().fill_readers();
    }
    let peak = |side: usize| {
        frames_out[4096..20_000]
            .iter()
            .fold(0.0f32, |m, f| m.max(f[side].abs()))
    };
    assert!(peak(1) > 0.1, "the right side is heard: {}", peak(1));
    assert!(peak(0) < 1e-3, "the left side is silent: {}", peak(0));
    let _ = std::fs::remove_file(&path);
}

/// How many groups of the engine's tree are called `prefix` and something.
fn groups(app_engine: &Mutex<AppEngine>, prefix: &str) -> usize {
    use clausters_core::wire::osc::OscType;
    let mut engine = app_engine.lock().unwrap();
    let tree = engine.translator().query_tree(0, 0).unwrap();
    tree.iter()
        .filter(|arg| matches!(arg, OscType::String(name) if name.starts_with(prefix)))
        .count()
}

/// **What a region plays goes on with nothing missing as it is given an
/// effect, as it loses it and as its track is made wider**, on a pass that
/// plays on: the nodes that play it change, and the take they read was read
/// ahead for them.
#[test]
fn a_region_that_changes_readers_as_it_plays_is_heard_whole() {
    use clausters_app_engine::app::App;
    use clausters_apps::editing::{Editing, Member};
    use clausters_core::wire::osc::{OscMessage, OscPacket, OscType, encode};
    use clausters_document::multitrack::Effect;

    let frames = 96_000;
    let (path, values) = source("readers", 48_000, frames);
    let mut region = region(0.0, 2.0, 0.0, 1.0, false);
    region.fade_in = Some(Fade::of(Second(0.0)));
    let multitrack = multitrack(region);
    let expected = read(&multitrack, &path, SR, values.len(), frames);

    let (mut engine, handle) = engine_pair(SR as f32, 2);
    let app_engine = Arc::new(Mutex::new(AppEngine::over(handle)));
    let packet = OscPacket::Message(OscMessage {
        addr: "/def_send".into(),
        args: vec![
            OscType::String("synth".into()),
            OscType::String(MONO_HALVE.into()),
        ],
    });
    (app_engine.lock().unwrap()).serve_local(&encode(&packet).unwrap(), 0);
    let mut app = App::new(Arc::clone(&app_engine));
    let mut editing = Editing::new();
    app.hold(&mut editing);
    let opened = app.call(
        &mut editing,
        &serde_json::json!({"verb": "openMultitrack", "key": "mt",
            "multitrack": serde_json::to_value(&multitrack).unwrap(), "rate": SR}),
    );
    let member = opened["member"].as_u64().expect("opened") as u32;
    let Some(Member::Multitrack(editor)) = editing.member_mut(member) else {
        panic!("not a multitrack");
    };
    editor.set_takes(HashMap::from([(
        SourceId(9),
        TakeFile {
            path: path.as_str().into(),
            peaks: None,
            channels: 1,
            frames: values.len() as u64,
            rate: SR,
            version: 0,
        },
    )]));
    let shared = editor.shared();
    for (token, verb) in [(1, "open"), (2, "play")] {
        let asked = serde_json::json!({"verb": verb});
        let ran = app.act(&mut editing, member, asked, token, None);
        assert!(matches!(ran.end, Some(Ok(_))), "{:?}", ran.end);
    }
    let mut left = blocks(&mut engine, &app_engine, &mut app, &mut editing, 16_000);
    // the effect changes nothing of what goes through it
    fn through_one(region: &mut Region) {
        let mut same = Effect::new(1, "mono_halve");
        same.values.insert("by".into(), 1.0);
        region.effects = vec![same];
    }
    type Edit = fn(&mut Region);
    let edits: [(&str, Edit); 5] = [
        ("an effect", through_one),
        ("no effect", |r| r.effects.clear()),
        ("a pan", |r| r.pan = 0.2),
        ("a pan and no more", |r| r.pan = 0.1),
        ("no pan", |r| r.pan = 0.0),
    ];
    let mut at = Vec::new();
    for (token, (what, edit)) in edits.iter().enumerate() {
        edit(&mut shared.lock().unwrap().tracks[0].take_lanes[0].regions[0]);
        let asked = serde_json::json!({"verb": "sound"});
        let ran = app.act(&mut editing, member, asked, 3 + token as u64, None);
        assert!(matches!(ran.end, Some(Ok(_))), "{:?}", ran.end);
        at.push((*what, left.len()));
        left.extend(blocks(
            &mut engine,
            &app_engine,
            &mut app,
            &mut editing,
            12_000,
        ));
        // what it goes through is what it has, once the fades are over
        let region = &shared.lock().unwrap().tracks[0].take_lanes[0].regions[0];
        let apart = !region.effects.is_empty() || region.pan != 0.0;
        assert_eq!(groups(&app_engine, "clip:"), usize::from(apart), "{what}");
        let effects = groups(&app_engine, "mono_halve:1");
        assert_eq!(effects, region.effects.len(), "{what}");
    }
    let first = left.iter().position(|&s| s != 0.0).expect("heard");
    let rolled = first / BLOCK_SIZE * BLOCK_SIZE;
    for (what, from) in at {
        // as loud as it was, at the most a pan's law away from it
        let lost = (from..from + 12_000)
            .filter(|&i| {
                let want = expected[i - rolled];
                want.abs() > 0.01 && !(0.6..1.5).contains(&(left[i] / want))
            })
            .count();
        assert_eq!(lost, 0, "{what}: samples that are not the region's");
    }
    for i in 16_000..40_000 {
        let want = expected[i - rolled];
        assert!(
            (left[i] - want).abs() < 1e-4,
            "sample {i}: {} for {want}",
            left[i]
        );
    }
    let output = app.query(&mut editing, member, "output");
    assert_eq!(output["starved"], 0, "{output}");
    let _ = std::fs::remove_file(&path);
}
