//! **A multitrack rendered is what it plays**: a render job of the
//! document's planner, made a score by the editing crate and rendered by the
//! application's offline render, reading its tracks as it plays them.

#![cfg(feature = "synth")]

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use clausters_core::wire::osc::{OscMessage, OscType};
use clausters_document::multitrack::nodes::{EffectDef, SidechainInput};
use clausters_document::multitrack::read::{PlacedSource, SourceShape};
use clausters_document::multitrack::render::{self, Render, Tap};
use clausters_document::multitrack::{Content, Fade, Multitrack, Region, Track, Window};
use clausters_document::parts::TakeFile;
use clausters_document::timebase::Second;
use clausters_document::{Lifetime, NodeId, SourceId, SourceRef};
use clausters_editing::multitrack::{Buffers, placed_notes};
use clausters_editing::notes_playback::{Placement, placed};
use clausters_editing::render::{Output, render as score, takes};

const SR: f64 = 48_000.0;
/// A second of the source.
const FRAMES: usize = 48_000;

/// A mono float file of a constant `level`, a second long.
fn constant(name: &str, level: f32) -> String {
    let path = std::env::temp_dir().join(format!("mt-render-{name}-{}.wav", std::process::id()));
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: SR as u32,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut w = hound::WavWriter::create(&path, spec).unwrap();
    for _ in 0..FRAMES {
        w.write_sample(level).unwrap();
    }
    w.finalize().unwrap();
    path.to_string_lossy().into_owned()
}

/// A mono float file of a tone at `freq`, a second long.
fn tone(name: &str, freq: f64) -> String {
    let path = std::env::temp_dir().join(format!("mt-render-{name}-{}.wav", std::process::id()));
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: SR as u32,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut w = hound::WavWriter::create(&path, spec).unwrap();
    for f in 0..FRAMES {
        let x = (std::f64::consts::TAU * freq * f as f64 / SR).sin() * 0.5;
        w.write_sample(x as f32).unwrap();
    }
    w.finalize().unwrap();
    path.to_string_lossy().into_owned()
}

/// A mono track `id` playing source 1 from `at` for half a second, at
/// `level` on its fader, with butt edges.
fn track(id: u64, at: f64, level: f64) -> Track {
    let mut track = Track::new(NodeId(id), NodeId(id + 1));
    track.channels = 1;
    track.level = level;
    let mut region = Region::new(
        NodeId(id + 2),
        Second(at),
        Second(0.5),
        Content::window(Window {
            source: SourceRef {
                source: SourceId(1),
                lifetime: Lifetime::Session,
                generation: 0,
                range: None,
            },
            start: 0.0,
            duration: 1.0,
        }),
    );
    region.fade_in = Some(Fade::of(Second::ZERO));
    region.fade_out = Some(Fade::of(Second::ZERO));
    track.take_lanes[0].place(region);
    track
}

/// The job of `render` over `multitrack` at `index`, rendered into a file
/// read back, interleaved.
fn rendered(
    multitrack: &Multitrack,
    render: &Render,
    index: usize,
    path: &str,
) -> (Vec<f32>, usize) {
    let nothing = HashMap::new();
    rendered_with(multitrack, render, index, path, &(), nothing, Vec::new())
}

/// [`rendered`], the sequences its boxes of notes read answered by
/// `sequences`, with the effects' `defs`, and the defs that play the notes and
/// the effects sent by `sends`.
fn rendered_with(
    multitrack: &Multitrack,
    render: &Render,
    index: usize,
    path: &str,
    sequences: &dyn Buffers,
    defs: HashMap<String, EffectDef>,
    sends: Vec<OscMessage>,
) -> (Vec<f32>, usize) {
    let jobs = render::plan(multitrack, render).expect("it plans");
    let job = &jobs[index];
    let file = TakeFile {
        path: path.into(),
        peaks: None,
        channels: 1,
        frames: FRAMES as u64,
        rate: SR,
        version: 0,
    };
    let shapes = HashMap::from([(
        SourceId(1),
        SourceShape {
            channels: 1,
            frames: FRAMES as u64,
            rate: SR,
        },
    )]);
    let sources = Arc::new(BTreeMap::from([(SourceId(1), PlacedSource::File(file))]));
    // tests run in parallel and several render the same job: each call
    // writes a file of its own
    static CALLS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let call = CALLS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let out = std::env::temp_dir().join(format!(
        "mt-rendered-{index}-{}-{call}-{}.wav",
        std::process::id(),
        job.name.replace(' ', "-")
    ));
    let step = score(
        job,
        SR,
        takes(&job.multitrack, render.tier, SR, &shapes, &sources),
        placed_notes(&job.multitrack, sequences),
        defs,
        sends,
        &Output {
            path: out.to_string_lossy().into_owned(),
            peaks: String::new(),
            format: "float".into(),
            label: "Render".into(),
        },
    )
    .expect("a score");
    clausters_app_engine::steps::carry(&[step], |_, _, _| {}).expect("it renders");
    let mut reader = hound::WavReader::open(&out).unwrap();
    let channels = reader.spec().channels as usize;
    let samples: Vec<f32> = reader.samples::<f32>().map(Result::unwrap).collect();
    std::fs::remove_file(&out).unwrap();
    (samples, channels)
}

/// The frame `at` seconds in, channel `channel`.
fn at(samples: &[f32], channels: usize, secs: f64, channel: usize) -> f32 {
    samples[(secs * SR) as usize * channels + channel]
}

/// **A mixdown is the mix, from the start**: two mono tracks one after the
/// other, each at the centre of a stereo master at its fader, the master's
/// own fader last; as long as the session.
#[test]
fn a_mixdown_renders_the_mix_over_the_session() {
    let path = constant("mixdown", 0.5);
    let mut multitrack = Multitrack {
        channels: 2,
        tracks: vec![track(10, 0.0, 1.0), track(20, 0.5, 0.5)],
        ..Multitrack::default()
    };
    multitrack.master.level = 0.5;
    let (samples, channels) = rendered(&multitrack, &Render::mixdown(), 0, &path);
    assert_eq!(channels, 2);
    assert_eq!(samples.len() / channels, FRAMES, "the session's second");
    let centre = 0.5 / 2f32.sqrt();
    let first = at(&samples, channels, 0.25, 0);
    assert!(
        (first - centre * 0.5).abs() < 1e-3,
        "the first track: {first}"
    );
    let second = at(&samples, channels, 0.75, 1);
    assert!(
        (second - centre * 0.25).abs() < 1e-3,
        "the second, at its fader: {second}"
    );
    std::fs::remove_file(path).unwrap();
}

/// **A box's pan is heard on a mono track**: the box goes where its pan says,
/// by the law of one channel, and the box beside it is as it was, in the mix
/// and in what a freeze of the track keeps.
#[test]
fn a_box_is_panned_on_a_track_of_one_channel() {
    let path = constant("box-pan", 0.5);
    let shapes = HashMap::from([(
        SourceId(1),
        SourceShape {
            channels: 1,
            frames: FRAMES as u64,
            rate: SR,
        },
    )]);
    let mut one = track(10, 0.0, 1.0);
    let mut second = one.take_lanes[0].regions[0].clone();
    second.id = NodeId(13);
    second.position = Second(0.5);
    second.pan = 1.0;
    one.take_lanes[0].place(second);
    let multitrack = Multitrack {
        channels: 2,
        tracks: vec![one],
        ..Multitrack::default()
    };
    let wide = clausters_document::multitrack::read::as_wide_as_played(&multitrack, &shapes);
    let frozen = Render::in_place(vec![NodeId(12), NodeId(13)], Tap::PreFader);
    for render in [Render::mixdown(), frozen] {
        let (samples, channels) = rendered(&wide, &render, 0, &path);
        assert_eq!(channels, 2);
        let heard = |secs, channel| at(&samples, channels, secs, channel);
        let centre = 0.5 / 2f32.sqrt();
        for side in 0..2 {
            let beside = heard(0.25, side);
            assert!((beside - centre).abs() < 1e-3, "the box beside: {beside}");
        }
        assert!(heard(0.75, 0).abs() < 1e-3, "left: {}", heard(0.75, 0));
        assert!((heard(0.75, 1) - 0.5).abs() < 1e-3, "{}", heard(0.75, 1));
    }
    std::fs::remove_file(path).unwrap();
}

/// **Before the fader, alone**: a track's region rendered in place is the
/// track's width, its fader and the master left out, from where the region
/// starts.
#[test]
fn a_render_before_the_fader_is_the_track_alone() {
    let path = constant("prefader", 0.5);
    let mut multitrack = Multitrack {
        channels: 2,
        tracks: vec![track(10, 0.0, 0.25), track(20, 0.5, 1.0)],
        ..Multitrack::default()
    };
    multitrack.master.level = 0.1;
    let render = Render::in_place(vec![NodeId(12)], Tap::PreFader);
    let (samples, channels) = rendered(&multitrack, &render, 0, &path);
    assert_eq!(channels, 1, "the track's width");
    assert_eq!(samples.len(), FRAMES / 2, "the region's span");
    assert!(
        samples.iter().all(|s| (s - 0.5).abs() < 1e-4),
        "the take at unity: {:?}",
        &samples[..4]
    );
    // a span that starts past the session's start reads from there
    let render = Render::in_place(vec![NodeId(22)], Tap::PreFader);
    let (samples, _) = rendered(&multitrack, &render, 0, &path);
    assert_eq!(samples.len(), FRAMES / 2);
    assert!(samples.iter().all(|s| (s - 0.5).abs() < 1e-4));
    std::fs::remove_file(path).unwrap();
}

/// **Stems are each track's part of the mix**: the master's fader in it,
/// the other track not.
#[test]
fn a_stem_is_a_track_through_the_master() {
    let path = constant("stems", 0.5);
    let mut multitrack = Multitrack {
        channels: 2,
        tracks: vec![track(10, 0.0, 1.0), track(20, 0.0, 1.0)],
        ..Multitrack::default()
    };
    multitrack.master.level = 0.5;
    let render = Render::stems(vec![NodeId(10), NodeId(20)]);
    let (samples, channels) = rendered(&multitrack, &render, 1, &path);
    let centre = 0.5 / 2f32.sqrt();
    let level = at(&samples, channels, 0.25, 0);
    assert!(
        (level - centre * 0.5).abs() < 1e-3,
        "one track through the master: {level}"
    );
    std::fs::remove_file(path).unwrap();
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

/// **A region's process renders its list over what it read**, the effect
/// sent by the score: half of a constant, from the handle before the box.
#[test]
fn a_process_renders_its_effects_over_the_region_s_source() {
    use clausters_document::multitrack::Effect;
    use clausters_document::multitrack::render::process;

    let path = constant("process", 0.5);
    let mut multitrack = Multitrack {
        channels: 1,
        tracks: vec![track(10, 0.0, 1.0)],
        ..Multitrack::default()
    };
    multitrack.tracks[0].take_lanes[0].regions[0].length = Second(0.25);
    let (job, at) = process(&multitrack, NodeId(12), &[Effect::new(1, "mono_halve")]).unwrap();
    assert_eq!(at, 0.0, "no source before the box to take a handle from");
    let shapes = HashMap::from([(
        SourceId(1),
        SourceShape {
            channels: 1,
            frames: FRAMES as u64,
            rate: SR,
        },
    )]);
    let sources = Arc::new(BTreeMap::from([(
        SourceId(1),
        PlacedSource::File(TakeFile {
            path: path.as_str().into(),
            peaks: None,
            channels: 1,
            frames: FRAMES as u64,
            rate: SR,
            version: 0,
        }),
    )]));
    let out = std::env::temp_dir().join(format!("mt-processed-{}.wav", std::process::id()));
    let step = score(
        &job,
        SR,
        takes(&job.multitrack, Default::default(), SR, &shapes, &sources),
        Placement::default(),
        HashMap::from([(
            "mono_halve".to_string(),
            EffectDef {
                inputs: 1,
                outputs: 1,
                controls: vec!["in".into(), "out".into(), "by".into()],
                ..Default::default()
            },
        )]),
        vec![clausters_core::wire::osc::OscMessage {
            addr: "/def_send".into(),
            args: vec![
                clausters_core::wire::osc::OscType::String("synth".into()),
                clausters_core::wire::osc::OscType::String(MONO_HALVE.into()),
            ],
        }],
        &Output {
            path: out.to_string_lossy().into_owned(),
            peaks: String::new(),
            format: "float".into(),
            label: "Process".into(),
        },
    )
    .expect("a score");
    clausters_app_engine::steps::carry(&[step], |_, _, _| {}).expect("it renders");
    let samples: Vec<f32> = hound::WavReader::open(&out)
        .unwrap()
        .samples::<f32>()
        .map(Result::unwrap)
        .collect();
    assert_eq!(
        samples.len(),
        FRAMES,
        "the box and a handle after, as far as the source"
    );
    assert!(
        samples[..FRAMES / 4]
            .iter()
            .all(|s| (s - 0.25).abs() < 1e-5),
        "halved: {:?}",
        &samples[..4]
    );
    std::fs::remove_file(out).unwrap();
    std::fs::remove_file(path).unwrap();
}

/// The frequency of `x`, by its upward zero crossings.
fn frequency(x: &[f32]) -> f64 {
    let ups: Vec<usize> = (1..x.len())
        .filter(|&i| x[i - 1] < 0.0 && x[i] >= 0.0)
        .collect();
    SR * (ups.len() - 1) as f64 / (ups[ups.len() - 1] - ups[0]) as f64
}

/// **A region stretched is rendered at its pitch, in either tier**: half a
/// second of a tone stretched to a second plays a second at 440 Hz, read
/// in grains as heard or by the offline tier.
#[test]
fn a_stretched_region_renders_at_its_pitch_in_both_tiers() {
    let path = tone("stretched", 440.0);
    let mut multitrack = Multitrack {
        channels: 1,
        tracks: vec![track(10, 0.0, 1.0)],
        ..Multitrack::default()
    };
    let edits = clausters_document::multitrack::regions::stretch(
        &multitrack,
        &[NodeId(12)],
        2.0,
        &Default::default(),
    )
    .expect("it stretches");
    for edit in &edits {
        clausters_document::multitrack::edit::apply(
            &mut multitrack,
            edit,
            &clausters_document::intent::Against::unstated(),
            &clausters_document::intent::Rules::none(),
        );
    }
    let region = &multitrack.tracks[0].take_lanes[0].regions[0];
    assert_eq!(region.length, Second(1.0));
    assert!(region.keep_pitch);
    for tier in [
        clausters_core::dsp::stretch::Tier::RealTime,
        clausters_core::dsp::stretch::Tier::Offline,
    ] {
        let render = Render {
            tier,
            ..Render::mixdown()
        };
        let (samples, channels) = rendered(&multitrack, &render, 0, &path);
        let mono: Vec<f32> = samples.chunks(channels).map(|f| f[0]).collect();
        let f = frequency(&mono[6_000..42_000]);
        assert!((f - 440.0).abs() < 2.0, "{tier:?}: {f} Hz");
        let rms = (mono[6_000..42_000].iter().map(|v| v * v).sum::<f32>() / 36_000.0).sqrt();
        assert!(rms > 0.1, "{tier:?}: it sounds, {rms}");
    }
    std::fs::remove_file(&path).unwrap();
}

/// A SynthDef sent by its `spec`.
fn def(spec: &str) -> OscMessage {
    OscMessage {
        addr: "/def_send".into(),
        args: vec![
            OscType::String("synth".into()),
            OscType::String(spec.into()),
        ],
    }
}

/// A mono effect with a mono sidechain: what it is given, less its product
/// by what it listens to.
const DUCK: &str = r#"{
    "name": "duck",
    "controls": [{"name": "in", "default": 0.0}, {"name": "out", "default": 0.0},
                 {"name": "sidechain", "default": 0.0}],
    "ugens": [
        {"kind": "In", "inputs": [{"control": 0}]},
        {"kind": "In", "inputs": [{"control": 2}]},
        {"kind": "Mul", "inputs": [{"ugen": 0}, {"ugen": 1}]},
        {"kind": "Sub", "inputs": [{"ugen": 0}, {"ugen": 2}]},
        {"kind": "ReplaceOut", "inputs": [{"control": 1}, {"ugen": 3}]}
    ]
}"#;

/// **An effect listens to another track by the bus that feeds its
/// sidechain**: ducked by a track sent there before its fader and heard
/// nowhere, with the listener before or after it among the tracks and the
/// bus as wide as the sidechain or wider; by what it is given with no bus
/// named; and the same when the track is rendered alone, as a freeze is.
#[test]
fn an_effect_is_ducked_by_the_track_that_feeds_its_sidechain() {
    use clausters_document::multitrack::{Bus, Effect, Output, Send, Tap as SendTap};

    let path = constant("sidechain", 0.5);
    let defs = || {
        HashMap::from([(
            "duck".to_string(),
            EffectDef {
                inputs: 1,
                outputs: 1,
                controls: vec!["in".into(), "out".into(), "sidechain".into()],
                sidechain: Some(SidechainInput {
                    control: "sidechain".into(),
                    channels: 1,
                    unconnected: false,
                }),
                ..EffectDef::default()
            },
        )])
    };
    let key = |width: usize| {
        let mut key = track(20, 0.0, 0.0);
        let mut send = Send::new(1, NodeId(50));
        send.tap = SendTap::PreFader;
        key.sends = vec![send];
        key.output = Output::Off;
        (key, Bus::new(NodeId(50), width))
    };
    let ducked = |fed: Option<usize>, first: bool, render: &Render| -> f32 {
        let mut heard = track(10, 0.0, 1.0);
        let mut effect = Effect::new(1, "duck");
        effect.sidechain = fed.map(|_| NodeId(50));
        heard.effects = vec![effect];
        let (key, bus) = key(fed.unwrap_or(1));
        let multitrack = Multitrack {
            channels: 1,
            tracks: if first {
                vec![heard, key]
            } else {
                vec![key, heard]
            },
            buses: vec![bus],
            ..Multitrack::default()
        };
        let (samples, channels) =
            rendered_with(&multitrack, render, 0, &path, &(), defs(), vec![def(DUCK)]);
        at(&samples, channels, 0.25, 0)
    };
    let mix = Render::mixdown();
    let mut alone = Render::in_place(vec![NodeId(12)], Tap::PreFader);
    alone.destination = render::Destination::NewTrack;
    for first in [true, false] {
        for render in [&mix, &alone] {
            let level = ducked(Some(1), first, render);
            assert!((level - 0.25).abs() < 1e-3, "by the other track: {level}");
        }
    }
    // a mono track sent to a stereo bus is at -3 dB a side, which is what
    // the two sides folded to the mono sidechain are listened to at
    let level = ducked(Some(2), true, &mix);
    let folded = 0.5 * (1.0 - 0.5 / 2f32.sqrt());
    assert!((level - folded).abs() < 1e-3, "by a wider bus: {level}");
    let level = ducked(None, true, &mix);
    assert!((level - 0.25).abs() < 1e-3, "by itself: {level}");
    std::fs::remove_file(path).unwrap();
}

/// **An effect wider than its mono track is heard on it**: given the track
/// on both of its channels and folded back at the level of one, replacing
/// what it was given; its sidechain of two channels fed by the track, by a
/// bus, or by none.
#[test]
fn a_stereo_effect_sounds_on_a_mono_track() {
    use clausters_document::multitrack::Effect;

    let path = constant("widened", 0.5);
    let pair = |sidechain: bool| {
        HashMap::from([(
            "pair".to_string(),
            EffectDef {
                inputs: 2,
                outputs: 2,
                controls: vec!["in".into(), "out".into(), "left".into()],
                sidechain: sidechain.then(|| SidechainInput {
                    control: "sidechain".into(),
                    channels: 2,
                    unconnected: false,
                }),
                ..EffectDef::default()
            },
        )])
    };
    // each channel at a level of its own, the left one a control
    let spec = serde_json::json!({
        "name": "pair",
        "controls": [{"name": "in", "default": 0.0}, {"name": "out", "default": 0.0},
                     {"name": "left", "default": 1.0}, {"name": "sidechain", "default": 0.0}],
        "ugens": [
            {"kind": "In", "inputs": [{"control": 0}]},
            {"kind": "Mul", "inputs": [{"ugen": 0}, {"control": 2}]},
            {"kind": "Add", "inputs": [{"control": 0}, {"const": 1.0}]},
            {"kind": "In", "inputs": [{"ugen": 2}]},
            {"kind": "Mul", "inputs": [{"ugen": 3}, {"const": 0.5}]},
            {"kind": "Add", "inputs": [{"control": 1}, {"const": 1.0}]},
            {"kind": "ReplaceOut", "inputs": [{"control": 1}, {"ugen": 1}]},
            {"kind": "ReplaceOut", "inputs": [{"ugen": 5}, {"ugen": 4}]}
        ]
    });
    let multitrack = |bypass: bool| {
        let mut heard = track(10, 0.0, 1.0);
        let mut effect = Effect::new(1, "pair");
        effect.values.insert("left".into(), 0.25);
        effect.bypass = bypass;
        heard.effects = vec![effect];
        Multitrack {
            channels: 1,
            tracks: vec![heard],
            ..Multitrack::default()
        }
    };
    let mix = Render::mixdown();
    for sidechain in [false, true] {
        let sends = vec![def(&spec.to_string())];
        let (samples, channels) = rendered_with(
            &multitrack(false),
            &mix,
            0,
            &path,
            &(),
            pair(sidechain),
            sends,
        );
        let level = at(&samples, channels, 0.25, 0);
        let average = 0.5 * (0.25 + 0.5) / 2.0;
        assert!((level - average).abs() < 1e-3, "{sidechain}: {level}");
    }

    // with no def of its name, the render says which it is, whose and why,
    // and a bypassed one is not asked for
    let refused = |bypass: bool| {
        let jobs = render::plan(&multitrack(bypass), &mix).expect("it plans");
        let notes = placed_notes(&jobs[0].multitrack, &());
        let to = Output {
            path: String::new(),
            peaks: String::new(),
            format: "float".into(),
            label: "Render".into(),
        };
        score(
            &jobs[0],
            SR,
            Vec::new(),
            notes,
            HashMap::new(),
            Vec::new(),
            &to,
        )
        .err()
    };
    let why = refused(false).expect("refused");
    assert!(
        why.contains("\"pair\" of Track 1") && why.contains("no def of that name"),
        "{why}"
    );
    assert_eq!(refused(true), None);
    std::fs::remove_file(path).unwrap();
}

/// The sequence that source 2 is: a note of half amplitude from one second to
/// two, and another from three to five, by a def that sounds a constant.
struct Notes(clausters_document::EventSequence);

impl Notes {
    fn new() -> Self {
        let note = |at: f64, sustain: f64| {
            clausters_document::events::Event::new(
                at,
                serde_json::json!({"instrument": "test.voice", "amp": 0.5, "sustain": sustain}),
            )
        };
        Self(clausters_document::EventSequence::new(vec![
            note(1.0, 1.0),
            note(3.0, 2.0),
        ]))
    }

    /// The def its notes name.
    fn sends() -> Vec<OscMessage> {
        let voice = serde_json::json!({
            "name": "test.voice",
            "controls": [
                {"name": "out", "default": 0.0},
                {"name": "amp", "default": 0.5},
            ],
            "ugens": [
                {"kind": "Mul", "inputs": [{"control": 1}, {"const": 1.0}]},
                {"kind": "Out", "inputs": [{"control": 0}, {"ugen": 0}]},
            ],
        });
        vec![def(&voice.to_string())]
    }
}

impl Buffers for Notes {
    fn bufnum(&self, _source: SourceId) -> i64 {
        -1
    }

    fn source(&self, _bufnum: i64) -> Option<SourceId> {
        None
    }

    fn placed(&self, source: SourceId) -> Option<Placement> {
        (source == SourceId(2)).then(|| placed(&self.0))
    }
}

/// **A box of notes is heard in a render as in a play**: in the mix, through
/// its track's level, each note over its own time and nothing between them, by
/// a note that plays past the engine's look ahead; and in what a glue and a
/// freeze render, which take the place of the box.
#[test]
fn a_box_of_notes_is_rendered_as_it_plays() {
    let path = constant("notes", 0.25);
    let mut keys = track(10, 0.0, 0.5);
    let region = &mut keys.take_lanes[0].regions[0];
    region.length = Second(4.5);
    let Content::Window { window, .. } = &mut region.content else {
        unreachable!()
    };
    window.source.source = SourceId(2);
    window.duration = 6.0;
    let multitrack = Multitrack {
        tracks: vec![keys, track(20, 2.25, 1.0)],
        ..Multitrack::default()
    };
    let mix = Render {
        scope: render::Scope::Session,
        tap: Tap::Master,
        destination: render::Destination::File,
        originals: render::Originals::Kept,
        tail: 0.5,
        tier: Default::default(),
    };
    let glue = Render {
        scope: render::Scope::Regions {
            regions: vec![NodeId(12)],
        },
        tap: Tap::Clip,
        destination: render::Destination::InPlace,
        originals: render::Originals::Removed,
        tail: 0.0,
        tier: Default::default(),
    };
    let near = |got: f32, want: f32, what: &str| {
        assert!((got - want).abs() < 0.01, "{what}: {got}, not {want}");
    };
    let (samples, channels) = rendered_with(
        &multitrack,
        &mix,
        0,
        &path,
        &Notes::new(),
        HashMap::new(),
        Notes::sends(),
    );
    let level = at(&samples, channels, 1.5, 0);
    assert!(level > 0.1, "the first note is heard: {level}");
    near(at(&samples, channels, 0.5, 0), 0.0, "before the first note");
    near(at(&samples, channels, 4.25, 0), level, "deep in the second");
    near(at(&samples, channels, 4.75, 0), 0.0, "past the box");
    near(
        at(&samples, channels, 2.1, 0),
        0.0,
        "between the notes and before the take",
    );

    // the track alone before its fader: the note at its own level
    let (samples, channels) = rendered_with(
        &multitrack,
        &glue,
        0,
        &path,
        &Notes::new(),
        HashMap::new(),
        Notes::sends(),
    );
    near(at(&samples, channels, 1.5, 0), 0.5, "the first note, glued");
    near(at(&samples, channels, 2.5, 0), 0.0, "and the silence after");
    near(at(&samples, channels, 4.25, 0), 0.5, "the second");
    std::fs::remove_file(&path).unwrap();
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

/// **An effect that is late moves nothing in a render**: the mix with it is
/// the mix without it, sample for sample, from its first to its last, and so
/// is the track rendered alone, as a freeze is.
#[test]
fn a_render_starts_where_its_outputs_do() {
    use clausters_document::multitrack::Effect;

    let path = tone("late", 220.0);
    let defs = || {
        let late = EffectDef {
            inputs: 1,
            outputs: 1,
            controls: vec!["in".into(), "out".into()],
            ..EffectDef::default()
        };
        HashMap::from([("late".to_string(), late)])
    };
    let mix = |late: bool, render: &Render| {
        let mut through = track(20, 0.25, 1.0);
        if late {
            through.effects = vec![Effect::new(1, "late")];
        }
        let multitrack = Multitrack {
            tracks: vec![track(10, 0.0, 0.5), through],
            ..Multitrack::default()
        };
        let sends = vec![def(LATE)];
        rendered_with(&multitrack, render, 0, &path, &(), defs(), sends).0
    };
    let mut alone = Render::in_place(vec![NodeId(22)], Tap::PreFader);
    alone.destination = render::Destination::NewTrack;
    for render in [Render::mixdown(), alone] {
        let (plain, through) = (mix(false, &render), mix(true, &render));
        assert!(plain.iter().any(|x| x.abs() > 0.1), "it sounds");
        assert_eq!(plain.len(), through.len());
        for (i, (a, b)) in plain.iter().zip(&through).enumerate() {
            assert!((a - b).abs() < 1e-3, "{a} without it and {b} with, at {i}");
        }
    }
    std::fs::remove_file(path).unwrap();
}
