//! **The multitrack's playback, heard rather than inspected**: the steps
//! `clausters_editing::playback::MultitrackPlayback` answers, carried out on an
//! offline server.

#![cfg(feature = "synth")]

use std::collections::HashMap;

use clausters::rosc::OscType;
use clausters::server::nrtsession::{NrtSession, SessionConfig};
use clausters::server::workers::Dispatch;
use clausters_core::wire::ids::{IdShare, IdSpaces, ServerShape};
use clausters_document::multitrack::Window;
use clausters_document::multitrack::nodes::SourceInfo;
use clausters_document::multitrack::{Content, Fade, Multitrack, Region, Track};
use clausters_document::{Lifetime, NodeId, Second, SourceId, SourceRef};
use clausters_editing::apply::{Endpoint, Step};
use clausters_editing::playback::{MultitrackPlayback, View};

const SR: f64 = 48_000.0;
const BLOCK: usize = 64;

/// Sends one message, letting the server drain its ring first when a run of
/// steps has filled it -- as a real-time server drains it on its own.
fn send(s: &mut NrtSession, addr: &str, args: Vec<OscType>) {
    for _ in 0..64 {
        if s.send_msg(addr, args.clone()).expect("encode") {
            return;
        }
        s.settle_for(1);
    }
    panic!("ring full");
}

/// Carries the steps out: every message sent, every wait a settle.
fn run(s: &mut NrtSession, steps: Vec<Step>) {
    for step in steps {
        match step {
            Step::Send(m) => send(s, &m.addr, m.args),
            Step::AwaitDone { .. } | Step::Sync(_) => {
                s.settle_for(4);
            }
            Step::Render(_)
            | Step::Measure { .. }
            | Step::Replace { .. }
            | Step::Copy { .. }
            | Step::PutBack { .. }
            | Step::Store { .. }
            | Step::Mark { .. } => {
                panic!("a multitrack's playback renders and moves nothing")
            }
        }
    }
    s.settle_for(4);
}

/// **A box longer than its source is heard for as long as the source, and
/// the rest is exactly zero** -- not the source's last frame held on the
/// track until the box closes. A box of sixteen blocks over a take of four.
#[test]
fn a_box_longer_than_its_source_is_silent_past_its_end() {
    let mut s = NrtSession::open(&SessionConfig {
        sample_rate: SR,
        channels: 2,
        ..Default::default()
    })
    .expect("open");
    let take = 4 * BLOCK;
    send(
        &mut s,
        "/buffer_alloc",
        vec![OscType::Int(0), OscType::Int(take as i32), OscType::Int(1)],
    );
    s.settle_for(4);
    send(
        &mut s,
        "/buffer_fill",
        vec![
            OscType::Int(0),
            OscType::Int(0),
            OscType::Int(take as i32),
            OscType::Float(0.5),
        ],
    );
    s.settle_for(4);

    let long = (16 * BLOCK) as f64 / SR;
    let mut multitrack = Multitrack {
        tracks: vec![Track::new(NodeId(10), NodeId(11))],
        ..Multitrack::default()
    };
    let mut region = Region::new(
        NodeId(20),
        Second(0.0),
        Second(long),
        Content::window(Window {
            source: SourceRef {
                source: SourceId(1),
                lifetime: Lifetime::Session,
                generation: 0,
                range: None,
            },
            start: 0.0,
            duration: long,
        }),
    );
    // Butt edges: the take is shorter than the multitrack's default fade, and
    // what is measured here is where it stops, not how.
    region.fade_in = Some(Fade::of(Second(0.0)));
    region.fade_out = Some(Fade::of(Second(0.0)));
    multitrack.tracks[0].take_lanes[0].place(region);
    let sources = HashMap::from([(
        SourceId(1),
        SourceInfo {
            buffer: 0,
            channels: 1,
            duration: Some(take as f64 / SR),
        },
    )]);
    let mut ids = IdSpaces::new(ServerShape::DEFAULT, IdShare::WHOLE);
    let mut playback = MultitrackPlayback::new(Endpoint::default());
    let steps = playback
        .sync(&multitrack, SR, &sources, 1.0, &mut ids)
        .unwrap();
    run(&mut s, steps);
    let steps = playback.play(false, View::default());
    run(&mut s, steps);

    let out = s.run_to_vec((24 * BLOCK) as u64).expect("the render ran");
    let left: Vec<f32> = out.as_chunks::<2>().0.iter().map(|f| f[0]).collect();
    let heard = left
        .iter()
        .position(|x| x.abs() > 0.1)
        .expect("the take is heard");
    let last = left
        .iter()
        .rposition(|x| *x != 0.0)
        .expect("something sounded");
    assert!(
        last < heard + take,
        "heard for the take's {take} frames and no longer: sound until {last}, from {heard}"
    );
    assert!(
        left[heard + take..].iter().all(|x| *x == 0.0),
        "and past it, exactly zero"
    );
}

/// **A mono track in a stereo multitrack sounds, and widening it while it
/// sounds makes it again.** The document says how wide a track is; the plan
/// names the slot that width fills, and a track whose width moved is another
/// graph in another slot -- freed and made again with its clip, through the
/// same `sync` every other edit takes.
#[test]
fn a_track_s_width_is_the_document_s_and_may_change_while_it_plays() {
    let mut s = NrtSession::open(&SessionConfig {
        sample_rate: SR,
        channels: 2,
        ..Default::default()
    })
    .expect("open");
    let take = 4096 * BLOCK;
    send(
        &mut s,
        "/buffer_alloc",
        vec![OscType::Int(0), OscType::Int(take as i32), OscType::Int(1)],
    );
    s.settle_for(4);
    send(
        &mut s,
        "/buffer_fill",
        vec![
            OscType::Int(0),
            OscType::Int(0),
            OscType::Int(take as i32),
            OscType::Float(1.0),
        ],
    );
    s.settle_for(4);

    let long = take as f64 / SR;
    let mut track = Track::new(NodeId(10), NodeId(11));
    track.channels = 1;
    let mut multitrack = Multitrack {
        channels: 2,
        tracks: vec![track],
        ..Multitrack::default()
    };
    multitrack.tracks[0].take_lanes[0].place(Region::new(
        NodeId(20),
        Second(0.0),
        Second(long),
        Content::window(Window {
            source: SourceRef {
                source: SourceId(1),
                lifetime: Lifetime::Session,
                generation: 0,
                range: None,
            },
            start: 0.0,
            duration: long,
        }),
    ));
    let sources = HashMap::from([(
        SourceId(1),
        SourceInfo {
            buffer: 0,
            channels: 1,
            duration: Some(long),
        },
    )]);
    let mut ids = IdSpaces::new(ServerShape::DEFAULT, IdShare::WHOLE);
    let mut playback = MultitrackPlayback::new(Endpoint::default());
    let steps = playback
        .sync(&multitrack, SR, &sources, 1.0, &mut ids)
        .unwrap();
    run(&mut s, steps);
    let steps = playback.play(false, View::default());
    run(&mut s, steps);

    // The last block of a stretch, past every fader's lag.
    let sides = |s: &mut NrtSession| {
        let out = s.run_to_vec((48 * BLOCK) as u64).expect("the render ran");
        let frame = out.as_chunks::<2>().0.last().copied().expect("a frame");
        (frame[0], frame[1])
    };
    let centre = 1.0 / 2.0f32.sqrt();
    let (left, right) = sides(&mut s);
    assert!(
        (left - centre).abs() < 0.02 && (right - centre).abs() < 0.02,
        "a mono track is panned into the master, -3 dB a side: {left}, {right}"
    );

    // The same track, stereo now: the mono take is panned into *it*, and its
    // balance leaves the centre alone.
    multitrack.tracks[0].channels = 2;
    let steps = playback
        .sync(&multitrack, SR, &sources, 1.0, &mut ids)
        .unwrap();
    assert!(!steps.is_empty(), "a width is not something a set says");
    run(&mut s, steps);
    let (left, right) = sides(&mut s);
    assert!(
        (left - centre).abs() < 0.02 && (right - centre).abs() < 0.02,
        "made again and sounding as before: {left}, {right}"
    );
    // And settled: the same document again asks for nothing.
    let again = playback
        .sync(&multitrack, SR, &sources, 1.0, &mut ids)
        .unwrap();
    assert!(
        again.is_empty(),
        "nothing left to do: {} steps",
        again.len()
    );
}

/// **A track's gain automation reaches the notes of a box on it.** A box of
/// notes is a source of sound inside its track, so a curve over the track's
/// gain shapes a note the way it shapes a take: closed, the note is not
/// heard; open, it is, at the level its own `amp` says.
///
/// The note is a constant on the bus its `out` names, so what reaches the
/// hardware is the track's strip and nothing else.
#[test]
fn a_tracks_gain_curve_reaches_the_notes_of_its_boxes() {
    under_a_tracks_gain_curve(Vec::new());
}

/// **And a note that curves shape.** A note with a curve of its own plays in
/// a graph, beside the readers of its curves, and that graph sounds into the
/// box as a plain synth does: the track's curve is after the note's own.
#[test]
fn a_tracks_gain_curve_reaches_a_note_its_own_curves_shape() {
    use clausters_document::{Opaque, Point};
    use clausters_editing::notes_playback::PlacedCurve;

    let level = |at: f64| Point {
        at: Second(at),
        value: 0.5,
        data: Opaque::none(),
    };
    under_a_tracks_gain_curve(vec![PlacedCurve {
        id: "c".into(),
        scope: String::new(),
        target: serde_json::json!({"control": "amp"}),
        points: vec![level(0.0), level(1.0)],
    }]);
}

/// One note of half amplitude over a box of a second, with `curves` of its
/// own, on a track whose gain is closed and then open: heard only once it is
/// open, at its own level.
fn under_a_tracks_gain_curve(curves: Vec<clausters_editing::notes_playback::PlacedCurve>) {
    use clausters_document::multitrack::Automation;
    use clausters_document::{Opaque, Point};

    let opens = (64 * BLOCK) as f64 / SR;
    // The track's gain: closed, then open from `opens` on.
    let point = |at: f64, value: f64| Point {
        at: Second(at),
        value,
        data: Opaque::none(),
    };
    let mut gain = Automation::new(NodeId(30), Opaque(serde_json::json!({"port": "gain"})));
    gain.points = vec![
        point(0.0, 0.0),
        point(opens, 0.0),
        point(opens + BLOCK as f64 / SR, 1.0),
    ];
    let left = a_note_in_a_box(
        curves,
        |multitrack| {
            multitrack.tracks[0].automation = vec![gain];
        },
        |_| false,
    );
    let closed = &left[8 * BLOCK..56 * BLOCK];
    let open = &left[96 * BLOCK..160 * BLOCK];
    let peak = |frames: &[f32]| frames.iter().fold(0.0f32, |m, x| m.max(x.abs()));
    assert!(
        peak(closed) < 1e-3,
        "under a closed track the note is not heard: {}",
        peak(closed)
    );
    assert!(
        (peak(open) - 0.5).abs() < 0.02,
        "and under an open one it is, at its own level: {}",
        peak(open)
    );
}

/// **A box of notes fades at its own edges**, as a box of samples does: a
/// constant note over a box of a fifth of a second with a straight fade of
/// 50 ms at each end is at half its level half way into either, and silent
/// past the box's end.
#[test]
fn a_box_of_notes_fades_at_its_own_edges() {
    let linear = clausters_core::math::envshape::SHAPE_LINEAR;
    let left = a_note_in_a_box(
        Vec::new(),
        |multitrack| {
            let region = &mut multitrack.tracks[0].take_lanes[0].regions[0];
            region.length = Second(0.2);
            region.fade_in = Some(Fade::of(Second(0.05)).shaped(linear, 0.0));
            region.fade_out = Some(Fade::of(Second(0.05)).shaped(linear, 0.0));
        },
        |_| false,
    );
    let at = |secs: f64| left[(secs * SR) as usize];
    let near = |got: f32, want: f32, what: &str| {
        assert!((got - want).abs() < 0.01, "{what}: {got}, not {want}");
    };
    near(at(0.025), 0.25, "half way into the fade in");
    near(at(0.1), 0.5, "between the fades, the note's own level");
    near(at(0.175), 0.25, "half way into the fade out");
    near(at(0.21), 0.0, "and past the box, nothing");
}

/// **A box of notes moved to a track of another width is heard through that
/// track**, and not through the one it left: the first, muted, silences
/// nothing any more, and the second's level is the note's.
#[test]
fn a_box_of_notes_moved_to_a_track_of_another_width_is_heard_there() {
    let left = a_note_in_a_box(
        Vec::new(),
        |multitrack| {
            multitrack.tracks[0].level = 0.0;
            let mut mono = Track::new(NodeId(30), NodeId(31));
            mono.channels = 1;
            multitrack.tracks.push(mono);
        },
        |multitrack| {
            let region = multitrack.tracks[0].take_lanes[0].regions.remove(0);
            multitrack.tracks[1].take_lanes[0].place(region);
            true
        },
    );
    let peak = left.iter().fold(0.0f32, |m, x| m.max(x.abs()));
    assert!(peak > 0.2, "heard through the mono track: {peak}");
}

/// One note of half amplitude, a constant, over a box of a second that is
/// the only one on its track, with `curves` of its own and the multitrack as
/// `shape` leaves it: the left channel of what is heard, over its first
/// quarter second.
fn a_note_in_a_box(
    curves: Vec<clausters_editing::notes_playback::PlacedCurve>,
    shape: impl FnOnce(&mut Multitrack),
    edit: impl FnOnce(&mut Multitrack) -> bool,
) -> Vec<f32> {
    let mut s = NrtSession::open(&SessionConfig {
        sample_rate: SR,
        channels: 2,
        ..Default::default()
    })
    .expect("open");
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
    send(
        &mut s,
        "/def_send",
        vec![
            OscType::String("synth".into()),
            OscType::String(voice.to_string()),
        ],
    );
    s.settle_for(4);

    let note = serde_json::json!({"instrument": "test.voice", "amp": 0.5});
    note_heard(&mut s, note, curves, HashMap::new(), shape, edit)
}

/// `note` over a box of a second that is the only one on its track, as
/// [`a_note_in_a_box`] says, with what `defs` says of the defs its chains and
/// its instrument name, and after `edit`, made once everything is up, where it
/// says it made one.
#[allow(clippy::too_many_arguments)] // one note and everything it is heard through
fn note_heard(
    s: &mut NrtSession,
    note: serde_json::Value,
    curves: Vec<clausters_editing::notes_playback::PlacedCurve>,
    defs: HashMap<String, clausters_document::multitrack::nodes::EffectDef>,
    shape: impl FnOnce(&mut Multitrack),
    edit: impl FnOnce(&mut Multitrack) -> bool,
) -> Vec<f32> {
    use clausters_editing::notes_playback::{Placed, Placement};

    // A box of a second, whose source is a sequence: no buffer is behind it.
    let mut multitrack = Multitrack {
        tracks: vec![Track::new(NodeId(10), NodeId(11))],
        ..Multitrack::default()
    };
    multitrack.tracks[0].take_lanes[0].place(Region::new(
        NodeId(20),
        Second(0.0),
        Second(1.0),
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
    ));
    shape(&mut multitrack);

    let mut ids = IdSpaces::new(ServerShape::DEFAULT, IdShare::WHOLE);
    let mut playback = MultitrackPlayback::new(Endpoint::default());
    playback.set_effect_defs(defs);
    let steps = playback
        .sync(&multitrack, SR, &HashMap::new(), 1.0, &mut ids)
        .unwrap();
    run(s, steps);
    // One note over the whole box, of the box (its scope is the region).
    let placed = Placement {
        events: vec![Placed {
            start: 0.0,
            end: 1.0,
            keys: serde_json::from_value(note).unwrap(),
            id: "1".into(),
            scope: "20".into(),
            curves,
        }],
        curves: Vec::new(),
    };
    let steps = playback.notes(placed.clone(), &mut ids).unwrap();
    run(s, steps);
    // an edit of what is already made, when there is one
    if edit(&mut multitrack) {
        let steps = playback
            .sync(&multitrack, SR, &HashMap::new(), 1.0, &mut ids)
            .unwrap();
        run(s, steps);
        let steps = playback.notes(placed.clone(), &mut ids).unwrap();
        run(s, steps);
    }
    let steps = playback.play(false, View::default());
    run(s, steps);

    // In stretches, a serving turn between them: the lane is fed ahead of
    // the position by the turn, as a take is not.
    let mut left = Vec::new();
    for _ in 0..12 {
        let out = s.run_to_vec((16 * BLOCK) as u64).expect("the render ran");
        left.extend(out.as_chunks::<2>().0.iter().map(|f| f[0]));
        s.settle_for(1);
    }
    left
}

/// **A hosted plugin that is a track's instrument is given its notes and heard
/// through the track**: the fixture sounds a constant at each note's velocity,
/// which the track's level scales and which stops where the note ends.
#[cfg(all(target_os = "linux", feature = "plugin-clap"))]
#[test]
fn a_plugin_that_is_a_track_s_instrument_is_heard_through_it() {
    use clausters_document::multitrack::effects::INSTRUMENT;
    use clausters_document::multitrack::nodes::EffectDef;

    let dir = std::env::temp_dir().join(format!("clausters-app-keys-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("instrument.clap");
    let built = std::process::Command::new("cc")
        .args(["-std=c11", "-O2", "-fPIC", "-shared"])
        .arg("-I../../third_party/clap/include")
        .arg("../clausters-plugin-host/tests/fixtures/polyphonic.c")
        .arg("-o")
        .arg(&path)
        .status()
        .unwrap();
    assert!(built.success());
    let reference = serde_json::json!({"format": "clap", "path": path,
        "id": "org.clausters.fixture.instrument", "inputs": [],
        "outputs": [{"id": 0, "channels": 1}]});
    let heard = |level: f64| {
        let mut s = NrtSession::open(&SessionConfig {
            sample_rate: SR,
            channels: 2,
            ..Default::default()
        })
        .expect("open");
        send(
            &mut s,
            "/def_send",
            vec![
                OscType::String("plugin".into()),
                OscType::String("keys".into()),
                OscType::String(reference.to_string()),
            ],
        );
        s.settle_for(4);
        let def = EffectDef {
            outputs: 1,
            ..EffectDef::default()
        };
        // a control of another def's, which a plugin's note has none of
        let note = serde_json::json!({"instrument": {"track": 10}, "midinote": 60, "amp": 0.5,
            "cutoff": 800.0});
        let defs = HashMap::from([("keys".to_string(), def)]);
        note_heard(
            &mut s,
            note,
            Vec::new(),
            defs,
            |multitrack| {
                let mut keys = clausters_document::multitrack::Effect::new(INSTRUMENT, "keys");
                keys.plugin = serde_json::from_value(reference.clone()).ok();
                multitrack.tracks[0].instrument = Some(keys);
                multitrack.tracks[0].level = level;
            },
            |_| false,
        )
    };
    let peak = |left: &[f32]| left.iter().fold(0.0f32, |m, x| m.max(x.abs()));
    let (whole, half) = (heard(1.0), heard(0.5));
    assert!(peak(&whole) > 0.2, "the plugin is heard: {}", peak(&whole));
    let ratio = peak(&half) / peak(&whole);
    assert!(
        (ratio - 0.5).abs() < 0.02,
        "under its track's level: {ratio}"
    );
}

/// **A region's own fades are heard at its edges**, each an envelope segment in
/// its own shape: from silence on its first frame to full level `fade_in` in,
/// and back to silence on its last. A constant take, so the ramp is the only thing that moves; the
/// box sits well after the play's own declick, so that ramp is not the one
/// measured.
#[test]
fn a_region_fades_in_and_out_at_its_own_edges() {
    let mut s = NrtSession::open(&SessionConfig {
        sample_rate: SR,
        channels: 2,
        ..Default::default()
    })
    .expect("open");
    let take = 32 * BLOCK;
    send(
        &mut s,
        "/buffer_alloc",
        vec![OscType::Int(0), OscType::Int(take as i32), OscType::Int(1)],
    );
    s.settle_for(4);
    send(
        &mut s,
        "/buffer_fill",
        vec![
            OscType::Int(0),
            OscType::Int(0),
            OscType::Int(take as i32),
            OscType::Float(0.5),
        ],
    );
    s.settle_for(4);

    let fade = 4 * BLOCK;
    let secs = |frames: usize| frames as f64 / SR;
    let at = 32 * BLOCK;
    let mut multitrack = Multitrack {
        tracks: vec![Track::new(NodeId(10), NodeId(11))],
        ..Multitrack::default()
    };
    let mut region = Region::new(
        NodeId(20),
        Second(secs(at)),
        Second(secs(take)),
        Content::window(Window {
            source: SourceRef {
                source: SourceId(1),
                lifetime: Lifetime::Session,
                generation: 0,
                range: None,
            },
            start: 0.0,
            duration: secs(take),
        }),
    );
    // In: equal power, the default shape. Out: a straight line, chosen.
    region.fade_in = Some(Fade::of(Second(secs(fade))));
    region.fade_out = Some(
        Fade::of(Second(secs(fade))).shaped(clausters_core::math::envshape::SHAPE_LINEAR, 0.0),
    );
    multitrack.tracks[0].take_lanes[0].place(region);
    let sources = HashMap::from([(
        SourceId(1),
        SourceInfo {
            buffer: 0,
            channels: 1,
            duration: Some(secs(take)),
        },
    )]);
    let mut ids = IdSpaces::new(ServerShape::DEFAULT, IdShare::WHOLE);
    let mut playback = MultitrackPlayback::new(Endpoint::default());
    let steps = playback
        .sync(&multitrack, SR, &sources, 1.0, &mut ids)
        .unwrap();
    run(&mut s, steps);
    let steps = playback.play(false, View::default());
    run(&mut s, steps);

    let out = s
        .run_to_vec((at + take + 16 * BLOCK) as u64)
        .expect("the render ran");
    let left: Vec<f32> = out.as_chunks::<2>().0.iter().map(|f| f[0]).collect();
    let first = left
        .iter()
        .position(|x| *x != 0.0)
        .expect("the take is heard");
    let last = left.iter().rposition(|x| *x != 0.0).expect("it sounded");
    let full = left[first + take / 2];
    assert!(full > 0.1, "the middle is the take at full level: {full}");
    let near = |got: f32, want: f32, what: &str| {
        assert!(
            (got - want).abs() < 0.01 * full,
            "{what}: {got}, not {want}"
        );
    };
    // Rising, equal power: a quarter sine through the fade, its first frame
    // one step of it and half way at sin(pi/4).
    let quarter = |t: f32| (std::f32::consts::FRAC_PI_2 * t).sin();
    near(
        left[first],
        full * quarter(1.0 / fade as f32),
        "the first frame",
    );
    near(
        left[first + fade / 2 - 1],
        full * quarter(0.5),
        "half way in",
    );
    near(left[first + fade + 4], full, "past the fade in");
    // Falling in a straight line, onto the last frame of the box.
    assert_eq!(last + 1 - first, take, "the box sounds for its length");
    near(left[last - fade / 2], full * 0.5, "half way out");
    near(left[last - fade - 4], full, "before the fade out");
}

/// **Two regions that overlap crossfade at equal power**: two constant takes,
/// the second placed over the last quarter of the first, with the crossfade an
/// edit writes. Over the overlap the
/// first fades out and the second fades in, each over all of it, so half way
/// through each is at sin(pi/4) of its level -- and two uncorrelated sources
/// there would keep their summed power. Before and after, each plays alone at
/// full level.
#[test]
fn an_overlap_crossfades_at_equal_power() {
    let mut s = NrtSession::open(&SessionConfig {
        sample_rate: SR,
        channels: 2,
        ..Default::default()
    })
    .expect("open");
    let take = 32 * BLOCK;
    for buffer in 0..2 {
        send(
            &mut s,
            "/buffer_alloc",
            vec![
                OscType::Int(buffer),
                OscType::Int(take as i32),
                OscType::Int(1),
            ],
        );
        s.settle_for(4);
        send(
            &mut s,
            "/buffer_fill",
            vec![
                OscType::Int(buffer),
                OscType::Int(0),
                OscType::Int(take as i32),
                OscType::Float(0.5),
            ],
        );
        s.settle_for(4);
    }
    let secs = |frames: usize| frames as f64 / SR;
    let window = |source: u64| {
        Content::window(Window {
            source: SourceRef {
                source: SourceId(source),
                lifetime: Lifetime::Session,
                generation: 0,
                range: None,
            },
            start: 0.0,
            duration: secs(take),
        })
    };
    let at = 32 * BLOCK;
    let overlap = 8 * BLOCK;
    let mut multitrack = Multitrack {
        tracks: vec![Track::new(NodeId(10), NodeId(11))],
        ..Multitrack::default()
    };
    // No default fade, so the only fades are the crossfade's.
    multitrack.defaults.fade = None;
    let lane = &mut multitrack.tracks[0].take_lanes[0];
    lane.place(Region::new(
        NodeId(20),
        Second(secs(at)),
        Second(secs(take)),
        window(1),
    ));
    lane.place(Region::new(
        NodeId(21),
        Second(secs(at + take - overlap)),
        Second(secs(take)),
        window(2),
    ));
    // The crossfade the edit that made the overlap writes into the two
    // regions' fades.
    let defaults = multitrack.defaults.clone();
    let lane = &mut multitrack.tracks[0].take_lanes[0];
    for i in 0..lane.regions.len() {
        let (fade_in, fade_out) = lane.crossfaded(&lane.regions[i], &defaults, &|_| true);
        lane.regions[i].fade_in = fade_in;
        lane.regions[i].fade_out = fade_out;
    }
    let sources = HashMap::from([
        (
            SourceId(1),
            SourceInfo {
                buffer: 0,
                channels: 1,
                duration: Some(secs(take)),
            },
        ),
        (
            SourceId(2),
            SourceInfo {
                buffer: 1,
                channels: 1,
                duration: Some(secs(take)),
            },
        ),
    ]);
    let mut ids = IdSpaces::new(ServerShape::DEFAULT, IdShare::WHOLE);
    let mut playback = MultitrackPlayback::new(Endpoint::default());
    let steps = playback
        .sync(&multitrack, SR, &sources, 1.0, &mut ids)
        .unwrap();
    run(&mut s, steps);
    let steps = playback.play(false, View::default());
    run(&mut s, steps);

    let out = s
        .run_to_vec((at + 2 * take + 16 * BLOCK) as u64)
        .expect("the render ran");
    let left: Vec<f32> = out.as_chunks::<2>().0.iter().map(|f| f[0]).collect();
    let first = left.iter().position(|x| *x != 0.0).expect("it sounded");
    let alone = left[first + take / 4];
    assert!(alone > 0.1, "the first take alone: {alone}");
    // Half way through the overlap both are at sin(pi/4) of the level one
    // plays at alone, and these two are the same constant, so they sum to
    // twice that.
    let middle = left[first + take - overlap / 2];
    let quarter = std::f32::consts::FRAC_PI_4.sin();
    assert!(
        (middle - 2.0 * quarter * alone).abs() < 0.02 * alone,
        "half way through the crossfade: {middle}, not {}",
        2.0 * quarter * alone
    );
    // After it, the second alone at full level.
    let after = left[first + take + take / 4];
    assert!(
        (after - alone).abs() < 0.01 * alone,
        "the second take alone: {after}"
    );
}

/// A stereo effect that scales what it is given by `by`.
const HALVE: &str = r#"{
    "name": "halve",
    "controls": [{"name": "in", "default": 0.0}, {"name": "out", "default": 0.0},
                 {"name": "by", "default": 0.5}],
    "ugens": [
        {"kind": "In", "inputs": [{"control": 0}]},
        {"kind": "Mul", "inputs": [{"ugen": 0}, {"control": 2}]},
        {"kind": "BinaryOpUGen", "op": "add", "inputs": [{"control": 0}, {"const": 1}]},
        {"kind": "In", "inputs": [{"ugen": 2}]},
        {"kind": "Mul", "inputs": [{"ugen": 3}, {"control": 2}]},
        {"kind": "ReplaceOut", "inputs": [{"control": 1}, {"ugen": 1}]},
        {"kind": "BinaryOpUGen", "op": "add", "inputs": [{"control": 1}, {"const": 1}]},
        {"kind": "ReplaceOut", "inputs": [{"ugen": 6}, {"ugen": 4}]}
    ]
}"#;

/// **An effect on a region, on its track and on the master is heard**, each
/// scaling what it is given; a bypass is heard as what the effect was given,
/// a value set is heard, and a removal takes the effect out -- each through
/// the same `sync` every other edit takes.
#[test]
fn effects_on_a_region_a_track_and_the_master_are_heard() {
    use clausters_document::multitrack::Effect;
    use clausters_document::multitrack::nodes::EffectDef;

    let mut s = NrtSession::open(&SessionConfig {
        sample_rate: SR,
        channels: 2,
        ..Default::default()
    })
    .expect("open");
    send(
        &mut s,
        "/def_send",
        vec![
            OscType::String("synth".into()),
            OscType::String(HALVE.into()),
        ],
    );
    s.settle_for(4);
    let take = 4096 * BLOCK;
    send(
        &mut s,
        "/buffer_alloc",
        vec![OscType::Int(0), OscType::Int(take as i32), OscType::Int(2)],
    );
    s.settle_for(4);
    send(
        &mut s,
        "/buffer_fill",
        vec![
            OscType::Int(0),
            OscType::Int(0),
            OscType::Int(2 * take as i32),
            OscType::Float(1.0),
        ],
    );
    s.settle_for(4);

    let long = take as f64 / SR;
    let mut track = Track::new(NodeId(10), NodeId(11));
    track.channels = 2;
    let mut multitrack = Multitrack {
        channels: 2,
        tracks: vec![track],
        ..Multitrack::default()
    };
    multitrack.tracks[0].take_lanes[0].place(Region::new(
        NodeId(20),
        Second(0.0),
        Second(long),
        Content::window(Window {
            source: SourceRef {
                source: SourceId(1),
                lifetime: Lifetime::Session,
                generation: 0,
                range: None,
            },
            start: 0.0,
            duration: long,
        }),
    ));
    let sources = HashMap::from([(
        SourceId(1),
        SourceInfo {
            buffer: 0,
            channels: 2,
            duration: Some(long),
        },
    )]);
    let mut ids = IdSpaces::new(ServerShape::DEFAULT, IdShare::WHOLE);
    let mut playback = MultitrackPlayback::new(Endpoint::default());
    playback.set_effect_defs(HashMap::from([(
        "halve".to_string(),
        EffectDef {
            inputs: 2,
            outputs: 2,
            controls: vec!["in".into(), "out".into(), "by".into()],
            ..Default::default()
        },
    )]));
    let mut sync =
        |s: &mut NrtSession, multitrack: &Multitrack, playback: &mut MultitrackPlayback<_>| {
            let steps = playback
                .sync(multitrack, SR, &sources, 1.0, &mut ids)
                .unwrap();
            run(s, steps);
            assert!(playback.unplayed().is_empty(), "every effect is heard");
        };
    sync(&mut s, &multitrack, &mut playback);
    let steps = playback.play(false, View::default());
    run(&mut s, steps);
    let level = |s: &mut NrtSession| {
        let out = s.run_to_vec((48 * BLOCK) as u64).expect("the render ran");
        out.as_chunks::<2>().0.last().copied().expect("a frame")[0]
    };
    let dry = level(&mut s);
    assert!(dry > 0.5, "the take is heard: {dry}");

    let halve = |id: u64| Effect::new(id, "halve");
    multitrack.tracks[0].take_lanes[0].regions[0].effects = vec![halve(1)];
    multitrack.tracks[0].effects = vec![halve(1)];
    multitrack.master.effects = vec![halve(1)];
    sync(&mut s, &multitrack, &mut playback);
    let wet = level(&mut s);
    assert!(
        (wet / dry - 0.125).abs() < 0.01,
        "halved three times: {dry} -> {wet}"
    );

    // the track's bypassed: heard as what it was given, a fade away
    multitrack.tracks[0].effects[0].bypass = true;
    sync(&mut s, &multitrack, &mut playback);
    let bypassed = level(&mut s);
    assert!(
        (bypassed / dry - 0.25).abs() < 0.01,
        "a bypass is what the effect was given: {bypassed}"
    );

    // the master's set to a quarter, and the region's removed
    multitrack.master.effects[0]
        .values
        .insert("by".into(), 0.25);
    multitrack.tracks[0].take_lanes[0].regions[0]
        .effects
        .clear();
    sync(&mut s, &multitrack, &mut playback);
    let set = level(&mut s);
    assert!(
        (set / dry - 0.25).abs() < 0.01,
        "a value set and an effect removed: {set}"
    );

    // **a curve over the track's effect's `by`**, held at one, the effect
    // heard again: what the curve says wins over the value
    use clausters_document::multitrack::Automation;
    use clausters_document::{Opaque, Point};
    let mut by = Automation::new(
        NodeId(30),
        Opaque(serde_json::json!({"owner": "fx/1", "port": "by"})),
    );
    by.points = vec![Point {
        at: Second(0.0),
        value: 1.0,
        data: Opaque::none(),
    }];
    multitrack.tracks[0].effects[0].bypass = false;
    multitrack.tracks[0].automation = vec![by];
    sync(&mut s, &multitrack, &mut playback);
    let curved = level(&mut s);
    assert!(
        (curved / dry - 0.25).abs() < 0.01,
        "the track's effect follows its curve, not its value: {curved}"
    );
}

/// The buffer the routing tests' take is on: past what the playback
/// allocates for its curves, which start at 0.
const TAKE: i32 = 900;

/// A session at `channels` with a constant take of `level` on [`TAKE`],
/// `take_channels` wide.
fn routed_session(channels: usize, take_channels: i32, level: f32) -> (NrtSession, f64) {
    let mut s = NrtSession::open(&SessionConfig {
        sample_rate: SR,
        channels,
        ..Default::default()
    })
    .expect("open");
    send(
        &mut s,
        "/def_send",
        vec![
            OscType::String("synth".into()),
            OscType::String(HALVE.into()),
        ],
    );
    s.settle_for(4);
    let take = 4096 * BLOCK;
    send(
        &mut s,
        "/buffer_alloc",
        vec![
            OscType::Int(TAKE),
            OscType::Int(take as i32),
            OscType::Int(take_channels),
        ],
    );
    s.settle_for(4);
    send(
        &mut s,
        "/buffer_fill",
        vec![
            OscType::Int(TAKE),
            OscType::Int(0),
            OscType::Int(take_channels * take as i32),
            OscType::Float(level),
        ],
    );
    s.settle_for(4);
    (s, take as f64 / SR)
}

/// A track `id` playing source 1 over `long` seconds, `channels` wide.
fn source_track(id: u64, channels: usize, long: f64) -> Track {
    let mut track = Track::new(NodeId(id), NodeId(id + 1));
    track.channels = channels;
    track.take_lanes[0].place(Region::new(
        NodeId(id + 2),
        Second(0.0),
        Second(long),
        Content::window(Window {
            source: SourceRef {
                source: SourceId(1),
                lifetime: Lifetime::Session,
                generation: 0,
                range: None,
            },
            start: 0.0,
            duration: long,
        }),
    ));
    track
}

/// **The routing is heard**: a send at each tap reaches a group fed by its
/// bus, a track's output to the group leaves the master, a solo keeps the
/// group on its path heard and mutes the rest, and the master's fader is
/// the last stage.
#[test]
fn sends_outputs_a_group_and_a_solo_are_heard() {
    use clausters_document::multitrack::nodes::EffectDef;
    use clausters_document::multitrack::{Bus, Effect, Feed, Output, Send, Tap};

    let (mut s, long) = routed_session(2, 1, 0.5);
    let sources = HashMap::from([(
        SourceId(1),
        SourceInfo {
            buffer: TAKE,
            channels: 1,
            duration: Some(long),
        },
    )]);
    let mut multitrack = Multitrack {
        channels: 2,
        tracks: vec![source_track(10, 1, long)],
        ..Multitrack::default()
    };
    let mut ids = IdSpaces::new(ServerShape::DEFAULT, IdShare::WHOLE);
    let mut playback = MultitrackPlayback::new(Endpoint::default());
    playback.set_effect_defs(HashMap::from([(
        "halve".to_string(),
        EffectDef {
            inputs: 2,
            outputs: 2,
            controls: vec!["in".into(), "out".into(), "by".into()],
            ..Default::default()
        },
    )]));
    let mut sync =
        |s: &mut NrtSession, multitrack: &Multitrack, playback: &mut MultitrackPlayback<_>| {
            let steps = playback
                .sync(multitrack, SR, &sources, 1.0, &mut ids)
                .unwrap();
            run(s, steps);
        };
    sync(&mut s, &multitrack, &mut playback);
    run(&mut s, playback.play(false, View::default()));
    let level = |s: &mut NrtSession| {
        let out = s.run_to_vec((48 * BLOCK) as u64).expect("the render ran");
        out.as_chunks::<2>().0.last().copied().expect("a frame")[0]
    };
    let dry = level(&mut s);
    let centre = 0.5 / 2f32.sqrt();
    assert!(
        (dry - centre).abs() < 0.01,
        "a mono track at the centre: {dry}"
    );

    // a group fed by a bus, and a send to it after the fader
    multitrack.buses = vec![Bus::new(NodeId(50), 2).named("group")];
    let mut group = Track::new(NodeId(60), NodeId(61));
    group.feed = Feed::Bus(NodeId(50));
    multitrack.tracks.push(group);
    multitrack.tracks[0].sends = vec![Send::new(1, NodeId(50))];
    sync(&mut s, &multitrack, &mut playback);
    let sent = level(&mut s);
    assert!(
        (sent - 2.0 * centre).abs() < 0.01,
        "the track and its send: {sent}"
    );

    // a send at half level, then the group's effect
    multitrack.tracks[0].sends[0].level = 0.5;
    multitrack.tracks[1].effects = vec![Effect::new(1, "halve")];
    sync(&mut s, &multitrack, &mut playback);
    let halved = level(&mut s);
    assert!(
        (halved - centre * 1.25).abs() < 0.01,
        "the send at half, halved again in the group: {halved}"
    );

    // **before the fader**: the track's fader shut, the send still heard
    multitrack.tracks[1].effects.clear();
    multitrack.tracks[0].level = 0.0;
    multitrack.tracks[0].sends[0].tap = Tap::PreFader;
    sync(&mut s, &multitrack, &mut playback);
    let pre = level(&mut s);
    assert!((pre - centre * 0.5).abs() < 0.01, "a pre-fader send: {pre}");

    // **its output to the group**: not on the master but through the group
    multitrack.tracks[0].level = 1.0;
    multitrack.tracks[0].sends.clear();
    multitrack.tracks[0].output = Output::Bus(NodeId(50));
    sync(&mut s, &multitrack, &mut playback);
    let through = level(&mut s);
    assert!(
        (through - centre).abs() < 0.01,
        "once, through the group: {through}"
    );
    multitrack.tracks[1].muted = true;
    sync(&mut s, &multitrack, &mut playback);
    assert!(level(&mut s).abs() < 1e-4, "the group muted silences it");
    multitrack.tracks[1].muted = false;

    // **no output**: silent, and with a send heard by the send alone
    multitrack.tracks[0].output = Output::Off;
    sync(&mut s, &multitrack, &mut playback);
    assert!(level(&mut s).abs() < 1e-4, "nowhere to go");
    multitrack.tracks[0].sends = vec![Send {
        level: 0.5,
        ..Send::new(1, NodeId(50))
    }];
    sync(&mut s, &multitrack, &mut playback);
    let sent = level(&mut s);
    assert!((sent - centre * 0.5).abs() < 0.01, "its send alone: {sent}");
    multitrack.tracks[0].sends.clear();
    multitrack.tracks[0].output = Output::Bus(NodeId(50));

    // **a solo keeps its path**: a lone track goes, the group stays
    multitrack.tracks.push(source_track(70, 1, long));
    multitrack.tracks[0].soloed = true;
    sync(&mut s, &multitrack, &mut playback);
    let soloed = level(&mut s);
    assert!(
        (soloed - centre).abs() < 0.01,
        "the soloed track through its group, the other silent: {soloed}"
    );
    multitrack.tracks[0].soloed = false;
    multitrack.tracks[0].muted = true;
    sync(&mut s, &multitrack, &mut playback);
    let lone = level(&mut s);
    assert!((lone - centre).abs() < 0.01, "the lone track alone: {lone}");

    // **the master's fader** is the last stage
    multitrack.master.level = 0.5;
    sync(&mut s, &multitrack, &mut playback);
    let master = level(&mut s);
    assert!(
        (master - centre * 0.5).abs() < 0.01,
        "the master at half: {master}"
    );
}

/// **A pan's curve is heard through a bus as straight to the master**: with
/// the track's output moved to a group, with the curve drawn once it is
/// there, and once it is gone the track is back where the hand left it.
#[test]
fn a_pan_curve_is_heard_through_a_group() {
    use clausters_document::multitrack::{Automation, Bus, Feed, Output};
    use clausters_document::{Opaque, Point};

    let (mut s, long) = routed_session(2, 1, 0.5);
    let sources = HashMap::from([(
        SourceId(1),
        SourceInfo {
            buffer: TAKE,
            channels: 1,
            duration: Some(long),
        },
    )]);
    let mut pan = Automation::new(NodeId(90), Opaque(serde_json::json!({"port": "pan"})));
    pan.points = vec![Point {
        at: Second(0.0),
        value: -1.0,
        data: Opaque::none(),
    }];
    let mut group = Track::new(NodeId(60), NodeId(61));
    group.feed = Feed::Bus(NodeId(50));
    let mut multitrack = Multitrack {
        channels: 2,
        buses: vec![Bus::new(NodeId(50), 2).named("group")],
        tracks: vec![source_track(10, 1, long), group],
        ..Multitrack::default()
    };
    let mut ids = IdSpaces::new(ServerShape::DEFAULT, IdShare::WHOLE);
    let mut playback = MultitrackPlayback::new(Endpoint::default());
    let mut heard = |s: &mut NrtSession, multitrack: &Multitrack, play: bool| {
        let steps = playback
            .sync(multitrack, SR, &sources, 1.0, &mut ids)
            .unwrap();
        run(s, steps);
        if play {
            run(s, playback.play(false, View::default()));
        }
        let out = s.run_to_vec((48 * BLOCK) as u64).expect("the render ran");
        *out.as_chunks::<2>().0.last().expect("a frame")
    };
    let left = |[l, r]: [f32; 2]| l > 0.4 && r.abs() < 0.01;

    multitrack.tracks[0].automation = vec![pan.clone()];
    assert!(left(heard(&mut s, &multitrack, true)), "to the master");
    multitrack.tracks[0].output = Output::Bus(NodeId(50));
    let through = heard(&mut s, &multitrack, false);
    assert!(left(through), "through the group: {through:?}");
    multitrack.tracks[0].automation.clear();
    let [l, r] = heard(&mut s, &multitrack, false);
    assert!((l - r).abs() < 0.01 && l > 0.3, "the centre: {l} {r}");
    multitrack.tracks[0].automation = vec![pan];
    let drawn = heard(&mut s, &multitrack, false);
    assert!(left(drawn), "drawn over the group: {drawn:?}");
}

/// **A stereo track's balance is heard once**, through a bus as straight to
/// the master: its strip is where it is, and what carries it anywhere adds no
/// other.
#[test]
fn a_stereo_track_s_balance_is_heard_once_through_a_group() {
    use clausters_document::multitrack::{Bus, Feed, Output};

    let (mut s, long) = routed_session(2, 2, 0.5);
    let sources = HashMap::from([(
        SourceId(1),
        SourceInfo {
            buffer: TAKE,
            channels: 2,
            duration: Some(long),
        },
    )]);
    let mut group = Track::new(NodeId(60), NodeId(61));
    group.feed = Feed::Bus(NodeId(50));
    let mut multitrack = Multitrack {
        channels: 2,
        buses: vec![Bus::new(NodeId(50), 2)],
        tracks: vec![source_track(10, 2, long), group],
        ..Multitrack::default()
    };
    multitrack.tracks[0].pan = 0.5;
    let mut ids = IdSpaces::new(ServerShape::DEFAULT, IdShare::WHOLE);
    let mut playback = MultitrackPlayback::new(Endpoint::default());
    let [straight, through] =
        [(Output::Master, true), (Output::Bus(NodeId(50)), false)].map(|(output, starts)| {
            multitrack.tracks[0].output = output;
            let steps = playback.sync(&multitrack, SR, &sources, 1.0, &mut ids);
            run(&mut s, steps.unwrap());
            if starts {
                run(&mut s, playback.play(false, View::default()));
            }
            let out = s.run_to_vec((48 * BLOCK) as u64).expect("the render ran");
            *out.as_chunks::<2>().0.last().expect("a frame")
        });
    assert!(straight[0] < 0.9 * straight[1], "to one side: {straight:?}");
    for (straight, through) in straight.iter().zip(through) {
        assert!(
            (straight - through).abs() < 1e-3,
            "{straight} and {through}"
        );
    }
}

/// **A loop of buses is heard around it**, a block late a turn, and once it is
/// broken what is left is what the same routing made anew sounds. One that gave
/// back more than it took is heard again as its send is brought down.
#[test]
fn a_loop_of_buses_is_heard_and_so_is_what_is_left_of_it() {
    use clausters_document::multitrack::{Bus, Feed, Output, Send};

    let (mut s, long) = routed_session(2, 1, 0.1);
    let sources = HashMap::from([(
        SourceId(1),
        SourceInfo {
            buffer: TAKE,
            channels: 1,
            duration: Some(long),
        },
    )]);
    let fed = |id: u64, bus: u64| {
        let mut track = Track::new(NodeId(id), NodeId(id + 1));
        track.channels = 2;
        track.feed = Feed::Bus(NodeId(bus));
        track
    };
    let mut multitrack = Multitrack {
        channels: 2,
        buses: vec![Bus::new(NodeId(50), 2), Bus::new(NodeId(51), 2)],
        tracks: vec![source_track(10, 2, long), fed(20, 50), fed(30, 51)],
        ..Multitrack::default()
    };
    multitrack.tracks[0].output = Output::Bus(NodeId(51));
    multitrack.tracks[2].output = Output::Bus(NodeId(50));
    let mut half = Send::new(1, NodeId(51));
    half.level = 0.5;
    multitrack.tracks[1].sends = vec![half];
    let mut ids = IdSpaces::new(ServerShape::DEFAULT, IdShare::WHOLE);
    let mut playback = MultitrackPlayback::new(Endpoint::default());
    let mut heard = |s: &mut NrtSession, multitrack: &Multitrack, plays: bool| {
        let steps = playback
            .sync(multitrack, SR, &sources, 1.0, &mut ids)
            .unwrap();
        run(s, steps);
        if plays {
            run(s, playback.play(false, View::default()));
        }
        let out = s.run_to_vec((400 * BLOCK) as u64).expect("the render ran");
        out.last().copied().expect("a frame")
    };
    let once = 0.1 / 2f32.sqrt();
    // half of what goes round comes back each turn
    let looped = heard(&mut s, &multitrack, true);
    assert!((looped - 2.0 * once).abs() < 0.005, "{looped} of {once}");
    multitrack.tracks[1].sends[0].level = 4.0;
    let over = heard(&mut s, &multitrack, false);
    assert!(over.is_finite() && over > 100.0, "{over}");
    multitrack.tracks[1].sends[0].level = 0.5;
    let again = heard(&mut s, &multitrack, false);
    assert!((again - 2.0 * once).abs() < 0.005, "{again} of {once}");
    multitrack.tracks[1].sends.clear();
    let left = heard(&mut s, &multitrack, false);
    assert!((left - once).abs() < 0.005, "{left} of {once}");
}

/// **A master of four channels** takes a stereo track on its first two and
/// a mono one on them too, by its pan, and nothing of either past them.
#[test]
fn a_master_of_four_channels_plays_a_stereo_and_a_mono_track() {
    let (mut s, long) = routed_session(4, 1, 0.5);
    let sources = HashMap::from([(
        SourceId(1),
        SourceInfo {
            buffer: TAKE,
            channels: 1,
            duration: Some(long),
        },
    )]);
    let multitrack = Multitrack {
        channels: 4,
        tracks: vec![source_track(10, 2, long), source_track(20, 1, long)],
        ..Multitrack::default()
    };
    // the server's four outputs are not the client's to allocate
    let shape = ServerShape {
        outputs: 4,
        ..ServerShape::DEFAULT
    };
    let mut ids = IdSpaces::new(shape, IdShare::WHOLE);
    let mut playback = MultitrackPlayback::new(Endpoint::default());
    let steps = playback
        .sync(&multitrack, SR, &sources, 1.0, &mut ids)
        .unwrap();
    run(&mut s, steps);
    run(&mut s, playback.play(false, View::default()));
    let out = s.run_to_vec((48 * BLOCK) as u64).expect("the render ran");
    let frame = out.as_chunks::<4>().0.last().copied().expect("a frame");
    // the stereo track pans the mono take into its two sides, -3 dB each;
    // the mono track is panned over the same two
    let both = 2.0 * 0.5 / 2f32.sqrt();
    assert!(
        (frame[0] - both).abs() < 0.01,
        "both on the first: {frame:?}"
    );
    assert!(
        (frame[1] - both).abs() < 0.01,
        "both on the second: {frame:?}"
    );
    assert_eq!(frame[2..], [0.0, 0.0], "past them: {frame:?}");
}

/// **A master wider than the outputs is heard through them** *(2026-12-11)*:
/// a six-channel master with a level on all six is on the two outputs the
/// playback is told it plays through, by the standard table.
#[test]
fn a_master_wider_than_the_outputs_is_folded_down_to_them() {
    use clausters_document::multitrack::Effect;
    use clausters_document::multitrack::nodes::EffectDef;

    let heard = || {
        let (mut s, long) = routed_session(2, 1, 0.5);
        let sources = HashMap::from([(
            SourceId(1),
            SourceInfo {
                buffer: TAKE,
                channels: 1,
                duration: Some(long),
            },
        )]);
        // an effect of the master's writes the six
        // the first bus as the control it is, which is what orders the def
        let first = |k: usize| match k {
            0 => serde_json::json!({"control": 0}),
            _ => serde_json::json!({"ugen": 4 * k}),
        };
        let write = |k: usize| {
            serde_json::json!([
                {"kind": "BinaryOpUGen", "op": "add",
                 "inputs": [{"control": 0}, {"const": k as f32}]},
                {"kind": "In", "inputs": [first(k)]},
                {"kind": "BinaryOpUGen", "op": "max",
                 "inputs": [{"ugen": 4 * k + 1}, {"const": 0.5}]},
                {"kind": "ReplaceOut", "inputs": [first(k), {"ugen": 4 * k + 2}]}
            ])
        };
        let ugens: Vec<_> = (0..6)
            .flat_map(|k| write(k).as_array().unwrap().clone())
            .collect();
        let controls =
            serde_json::json!([{"name": "in", "default": 0.0}, {"name": "out", "default": 0.0}]);
        let full =
            serde_json::json!({"name": "full", "controls": controls, "ugens": ugens}).to_string();
        let args = vec![OscType::String("synth".into()), OscType::String(full)];
        send(&mut s, "/def_send", args);
        s.settle_for(4);
        let mut multitrack = Multitrack {
            channels: 6,
            tracks: vec![source_track(10, 1, long)],
            ..Multitrack::default()
        };
        multitrack.master.effects = vec![Effect::new(1, "full")];
        let shape = ServerShape {
            outputs: 2,
            ..ServerShape::DEFAULT
        };
        let mut ids = IdSpaces::new(shape, IdShare::WHOLE);
        let mut playback = MultitrackPlayback::new(Endpoint::default());
        playback.set_outputs(Some(2));
        let def = EffectDef {
            inputs: 6,
            outputs: 6,
            controls: vec!["in".into(), "out".into()],
            ..Default::default()
        };
        playback.set_effect_defs(HashMap::from([("full".to_string(), def)]));
        let steps = playback
            .sync(&multitrack, SR, &sources, 1.0, &mut ids)
            .unwrap();
        run(&mut s, steps);
        run(&mut s, playback.play(false, View::default()));
        let out = s.run_to_vec((48 * BLOCK) as u64).expect("the render ran");
        out.as_chunks::<2>().0.last().copied().expect("a frame")
    };
    let mut table = [0.0f32; 2];
    clausters_core::dsp::channel_matrix::ChannelMatrix::downmix(6, 2).apply(&[0.5; 6], &mut table);
    assert!(table[0] > 0.6, "the table adds the rest: {table:?}");
    let folded = heard();
    assert!(
        folded.iter().zip(table).all(|(v, t)| (v - t).abs() < 0.01),
        "all six by the standard table: {folded:?} against {table:?}"
    );
}

/// One control bus's value, over the wire.
fn bus_value(s: &mut NrtSession, index: i32) -> f32 {
    send(s, "/bus_get", vec![OscType::Int(index)]);
    let mut buf = vec![0u8; 1 << 16];
    for _ in 0..64 {
        while let Some(len) = s.poll_into(&mut buf) {
            if let Ok(clausters::rosc::OscPacket::Message(m)) =
                clausters::osc::decode_packet(&buf[..len])
                && m.addr == "/bus_get.reply"
                && let Some(OscType::Float(v)) = m.args.last()
            {
                return *v;
            }
        }
        s.settle();
    }
    panic!("the bus never answered")
}

/// **The master's pan, its curve and its meter**: a pan to the right
/// leaves the left side quieter, a curve over its gain is heard in place of
/// its fader, and its meter reads what it plays.
#[test]
fn the_master_s_pan_curve_and_meter_are_heard() {
    use clausters_document::multitrack::Automation;
    use clausters_document::{Opaque, Point};

    let (mut s, long) = routed_session(2, 1, 0.5);
    let sources = HashMap::from([(
        SourceId(1),
        SourceInfo {
            buffer: TAKE,
            channels: 1,
            duration: Some(long),
        },
    )]);
    let mut multitrack = Multitrack {
        channels: 2,
        tracks: vec![source_track(10, 1, long)],
        ..Multitrack::default()
    };
    multitrack.master.pan = 1.0;
    let mut ids = IdSpaces::new(ServerShape::DEFAULT, IdShare::WHOLE);
    let mut playback = MultitrackPlayback::new(Endpoint::default());
    let steps = playback
        .sync(&multitrack, SR, &sources, 1.0, &mut ids)
        .unwrap();
    run(&mut s, steps);
    run(&mut s, playback.play(false, View::default()));
    let out = s.run_to_vec((48 * BLOCK) as u64).expect("the render ran");
    let [left, right] = out.as_chunks::<2>().0.last().copied().expect("a frame");
    assert!(left < 0.05 && right > 0.3, "panned right: {left} {right}");
    let (bus, channels) = playback.master_meter().expect("the master's meter");
    assert_eq!(channels, 2);
    let level = bus_value(&mut s, bus + 1);
    assert!(level > 0.3, "the meter reads the right side: {level}");

    // a curve over its gain, at a quarter
    multitrack.master.pan = 0.0;
    let mut gain = Automation::new(NodeId(90), Opaque(serde_json::json!({"port": "gain"})));
    gain.points = [0.0, 0.01]
        .map(|at| Point {
            at: Second(at),
            value: 0.25,
            data: Opaque::none(),
        })
        .to_vec();
    multitrack.master.automation.push(gain);
    let steps = playback
        .sync(&multitrack, SR, &sources, 1.0, &mut ids)
        .unwrap();
    run(&mut s, steps);
    let out = s.run_to_vec((480 * BLOCK) as u64).expect("the render ran");
    let [left, _] = out.as_chunks::<2>().0.last().copied().expect("a frame");
    let centre = 0.5 / 2f32.sqrt();
    assert!(
        (left - centre * 0.25).abs() < 0.01,
        "the curve's quarter: {left}"
    );

    // a pass begins with the meter empty, however close to the last one
    run(&mut s, playback.pause());
    multitrack.tracks[0].level = 0.01;
    let steps = playback
        .sync(&multitrack, SR, &sources, 1.0, &mut ids)
        .unwrap();
    run(&mut s, steps);
    s.run_to_vec((48 * BLOCK) as u64).expect("the render ran");
    let falling = bus_value(&mut s, bus);
    assert!(falling > 0.01, "the last pass's level: {falling}");
    run(&mut s, playback.play(false, View::default()));
    s.run_to_vec((8 * BLOCK) as u64).expect("the render ran");
    let level = bus_value(&mut s, bus);
    assert!(level < 0.002, "this pass's level: {level}");
}

/// **An effect heavy enough to measure**: `stages` low-pass filters in a
/// row over each of its two channels, read and replaced on its bus.
fn heavy_def(stages: usize) -> String {
    let mut ugens = Vec::new();
    for channel in 0..2 {
        let bus = ugens.len();
        ugens.push(serde_json::json!({"kind": "BinaryOpUGen", "op": "add",
            "inputs": [{"control": 0}, {"const": channel as f64}]}));
        ugens.push(serde_json::json!({"kind": "In", "inputs": [{"ugen": bus}]}));
        for n in 0..stages {
            let last = ugens.len() - 1;
            ugens.push(serde_json::json!({"kind": "LPF",
                "inputs": [{"ugen": last}, {"const": 4000.0 + n as f64}]}));
        }
        let last = ugens.len() - 1;
        let out = ugens.len();
        ugens.push(serde_json::json!({"kind": "BinaryOpUGen", "op": "add",
            "inputs": [{"control": 1}, {"const": channel as f64}]}));
        ugens.push(serde_json::json!({"kind": "ReplaceOut",
            "inputs": [{"ugen": out}, {"ugen": last}]}));
    }
    serde_json::json!({"name": "heavy",
        "controls": [{"name": "in", "default": 0.0}, {"name": "out", "default": 0.0}],
        "ugens": ugens})
    .to_string()
}

/// **The tracks' group run in parallel, ready to measure**: `tracks`
/// tracks, each with an effect of `stages` filters a channel, playing over
/// `workers` (none is sequential) as `dispatch` forks them.
fn tracks_in_parallel(
    tracks: usize,
    stages: usize,
    workers: usize,
    dispatch: Dispatch,
) -> NrtSession {
    use clausters_document::multitrack::Effect;
    use clausters_document::multitrack::nodes::EffectDef;

    let mut s = NrtSession::open(&SessionConfig {
        sample_rate: SR,
        channels: 2,
        workers,
        dispatch,
        ..Default::default()
    })
    .expect("open");
    send(
        &mut s,
        "/def_send",
        vec![
            OscType::String("synth".into()),
            OscType::String(heavy_def(stages)),
        ],
    );
    let take = 16384 * BLOCK;
    send(
        &mut s,
        "/buffer_alloc",
        vec![
            OscType::Int(TAKE),
            OscType::Int(take as i32),
            OscType::Int(1),
        ],
    );
    s.settle_for(4);
    let long = take as f64 / SR;
    let sources = HashMap::from([(
        SourceId(1),
        SourceInfo {
            buffer: TAKE,
            channels: 1,
            duration: Some(long),
        },
    )]);
    let multitrack = Multitrack {
        channels: 2,
        tracks: (0..tracks as u64)
            .map(|n| {
                let mut track = source_track(10 + 10 * n, 2, long);
                if stages > 0 {
                    track.effects = vec![Effect::new(1, "heavy")];
                }
                track
            })
            .collect(),
        ..Multitrack::default()
    };
    let mut ids = IdSpaces::new(ServerShape::DEFAULT, IdShare::WHOLE);
    let mut playback = MultitrackPlayback::new(Endpoint::default());
    playback.set_effect_defs(HashMap::from([(
        "heavy".to_string(),
        EffectDef {
            inputs: 2,
            outputs: 2,
            controls: vec!["in".into(), "out".into()],
            ..Default::default()
        },
    )]));
    let steps = playback
        .sync(&multitrack, SR, &sources, 1.0, &mut ids)
        .unwrap();
    run(&mut s, steps);
    assert!(playback.unplayed().is_empty(), "every effect plays");
    run(&mut s, playback.play(false, View::default()));
    s.settle_for(4);
    s
}

/// **A parallel group of `units` empty groups**, over `workers`: a stage
/// with no work in it, so what a block costs is the fork and the join.
fn empty_stage(units: usize, workers: usize) -> NrtSession {
    let mut s = NrtSession::open(&SessionConfig {
        sample_rate: SR,
        channels: 2,
        workers,
        ..Default::default()
    })
    .expect("open");
    send(
        &mut s,
        "/group_new",
        vec![OscType::Int(100), OscType::Int(0), OscType::Int(0)],
    );
    send(
        &mut s,
        "/group_parallel",
        vec![OscType::Int(100), OscType::Int(1)],
    );
    for n in 0..units as i32 {
        send(
            &mut s,
            "/group_new",
            vec![OscType::Int(101 + n), OscType::Int(1), OscType::Int(100)],
        );
    }
    s.settle_for(4);
    s
}

/// **One measurement**: per callback of `frames`, its wall time (median,
/// 99th percentile, worst), the CPU the whole process spent on it, and how
/// many callbacks took longer than their period.
struct Measured {
    median: std::time::Duration,
    p99: std::time::Duration,
    worst: std::time::Duration,
    cpu: std::time::Duration,
    late: usize,
}

/// **Runs `callbacks` callbacks of `frames`**, back to back when `paced` is
/// false (a render), or each at the start of its period when true (real
/// time: the device asks, the engine answers, and the time left is idle).
fn measure(s: &mut NrtSession, frames: usize, callbacks: usize, paced: bool) -> Measured {
    measure_with(s, frames, callbacks, paced, |_, _| {})
}

/// [`measure`], with `before` called ahead of each callback with its index:
/// what changes the load between callbacks, as a reader's gesture would.
fn measure_with(
    s: &mut NrtSession,
    frames: usize,
    callbacks: usize,
    paced: bool,
    mut before: impl FnMut(usize, &mut NrtSession),
) -> Measured {
    use std::time::{Duration, Instant};

    let period = Duration::from_secs_f64(frames as f64 / SR);
    let mut walls = Vec::with_capacity(callbacks);
    // every thread's added
    let cpu = cpu_time::ProcessTime::now();
    let started = Instant::now();
    for n in 0..callbacks {
        before(n, s);
        if paced {
            let due = started + period * n as u32;
            if let Some(wait) = due.checked_duration_since(Instant::now()) {
                std::thread::sleep(wait);
            }
        }
        let callback = Instant::now();
        s.run_to_vec(frames as u64).expect("the render ran");
        walls.push(callback.elapsed());
    }
    let cpu = cpu.elapsed() / callbacks as u32;
    let late = walls.iter().filter(|wall| **wall > period).count();
    walls.sort();
    Measured {
        median: walls[callbacks / 2],
        p99: walls[callbacks * 99 / 100],
        worst: walls[callbacks - 1],
        cpu,
        late,
    }
}

/// Microseconds, for a measurement's line.
fn us(d: std::time::Duration) -> f64 {
    d.as_secs_f64() * 1e6
}

/// **The tracks' group in parallel, measured**: what a fork and a join
/// cost on a stage with no work, then light and heavy multitracks over no
/// workers and over some, as a render (callbacks back to back, every stage
/// forked) and in real time (each callback at its period, the time between
/// idle, the pool forking by the load and resting after each callback).
/// Each line is per callback: its wall time against the period and the CPU
/// the process spent on it, every thread's added. Run in release with
/// `--ignored --nocapture`.
#[test]
#[ignore = "a measurement; run in release with --ignored --nocapture"]
fn the_tracks_group_in_parallel_measured() {
    for workers in [0, 1, 2, 4] {
        let mut s = empty_stage(8, workers);
        let m = measure(&mut s, BLOCK, 20_000, false);
        eprintln!(
            "an empty stage of 8, {workers} workers: block {:.1} us, cpu {:.1} us",
            us(m.median),
            us(m.cpu),
        );
    }
    for (tracks, stages) in [(8, 0), (8, 8), (64, 0), (64, 32)] {
        for workers in [0, 2, 4] {
            for (frames, paced) in [(1024, false), (256, true), (1024, true)] {
                let dispatch = if paced {
                    Dispatch::Deadline
                } else {
                    Dispatch::Throughput
                };
                let mut s = tracks_in_parallel(tracks, stages, workers, dispatch);
                let callbacks = if paced { 200 } else { 300 };
                let m = measure(&mut s, frames, callbacks, paced);
                let period = frames as f64 / SR * 1e6;
                eprintln!(
                    "{tracks:2} tracks x {stages:2}, {workers} workers, {} {frames:4}: \
                     wall {:.0}/{:.0}/{:.0} us of {period:.0}, cpu {:.0} us ({:.0}%)",
                    if paced { "rt    " } else { "render" },
                    us(m.median),
                    us(m.p99),
                    us(m.worst),
                    us(m.cpu),
                    us(m.cpu) / period * 100.0,
                );
            }
        }
    }
}

/// **`units` heavy units in a parallel group**, each a group holding an
/// effect of `stages` filters a channel over buses of its own, over
/// `workers` as `dispatch` forks them; every unit paused, so the load is
/// whatever [`run_units`] resumes.
fn heavy_units(units: usize, stages: usize, workers: usize, dispatch: Dispatch) -> NrtSession {
    let mut s = NrtSession::open(&SessionConfig {
        sample_rate: SR,
        channels: 2,
        workers,
        dispatch,
        ..Default::default()
    })
    .expect("open");
    send(
        &mut s,
        "/def_send",
        vec![
            OscType::String("synth".into()),
            OscType::String(heavy_def(stages)),
        ],
    );
    send(
        &mut s,
        "/group_new",
        vec![OscType::Int(100), OscType::Int(0), OscType::Int(0)],
    );
    send(
        &mut s,
        "/group_parallel",
        vec![OscType::Int(100), OscType::Int(1)],
    );
    for n in 0..units as i32 {
        send(
            &mut s,
            "/group_new",
            vec![OscType::Int(200 + n), OscType::Int(1), OscType::Int(100)],
        );
        let bus = (16 + 2 * n) as f32;
        send(
            &mut s,
            "/synth_new",
            vec![
                OscType::String("heavy".into()),
                OscType::Int(1000 + n),
                OscType::Int(1),
                OscType::Int(200 + n),
                OscType::String("in".into()),
                OscType::Float(bus),
                OscType::String("out".into()),
                OscType::Float(bus),
            ],
        );
    }
    s.settle_for(4);
    run_units(&mut s, units, 0);
    s
}

/// Resumes the first `running` of `units` units and pauses the rest.
fn run_units(s: &mut NrtSession, units: usize, running: usize) {
    let args = (0..units as i32)
        .flat_map(|n| {
            [
                OscType::Int(200 + n),
                OscType::Int((n < running as i32) as i32),
            ]
        })
        .collect();
    send(s, "/node_run", args);
    s.settle_for(1);
}

/// **A parallel group whose load changes, measured against its deadline**:
/// how the pool's rise, fall and the while it waits before coming down
/// answer a load that changes, at callbacks of 64, 256 and 1024 frames.
/// First what one heavy unit costs on one thread, so the loads are named
/// as shares of a block's period; then, each paced at its period over four
/// workers, forking every stage (as before) and by the load:
///
/// - **jump**: nothing for a second, then 113% of the period at once;
/// - **edge**: a load at the share the pool rises at, held;
/// - **pulse**: 113% for 100 ms and nothing for 100 ms, faster than the
///   pool comes down.
///
/// Each line: callbacks late (longer than their period) out of all, the
/// worst callback, and the CPU as a share of a core. Run in release with
/// `--ignored --nocapture`.
#[test]
#[ignore = "a measurement; run in release with --ignored --nocapture"]
fn a_parallel_group_s_changing_load_measured() {
    const UNITS: usize = 64;
    const STAGES: usize = 32;
    let block = BLOCK as f64 / SR;
    let unit = {
        let mut s = heavy_units(UNITS, STAGES, 0, Dispatch::Throughput);
        run_units(&mut s, UNITS, UNITS);
        let m = measure(&mut s, 1024, 100, false);
        m.median.as_secs_f64() / (1024.0 / BLOCK as f64) / UNITS as f64
    };
    // the units that load one thread to `share` of a block's period
    let units = |share: f64| ((share * block / unit).round() as usize).clamp(1, UNITS);
    let heavy = units(1.13);
    let edge = units(0.5);
    eprintln!(
        "a unit costs {:.1} us a block on one thread: {heavy} units are 113%, {edge} are 50%",
        unit * 1e6
    );
    for frames in [64, 256, 1024] {
        let period = frames as f64 / SR;
        let callbacks = |seconds: f64| (seconds / period).round() as usize;
        for dispatch in [Dispatch::Throughput, Dispatch::Deadline] {
            let name = match dispatch {
                Dispatch::Throughput => "every stage",
                Dispatch::Deadline => "by the load",
            };
            let line = |what: &str, m: &Measured, n: usize| {
                eprintln!(
                    "{frames:4} frames, {name}, {what:5}: late {}/{n}, worst {:.0} us of {:.0}, \
                     cpu {:.0}%",
                    m.late,
                    us(m.worst),
                    period * 1e6,
                    us(m.cpu) / (period * 1e6) * 100.0,
                );
            };
            let mut s = heavy_units(UNITS, STAGES, 4, dispatch);
            let quiet = callbacks(1.0);
            let n = callbacks(2.0);
            let m = measure_with(&mut s, frames, n, true, |k, s| {
                if k == quiet {
                    run_units(s, UNITS, heavy);
                }
            });
            line("jump", &m, n);

            let mut s = heavy_units(UNITS, STAGES, 4, dispatch);
            run_units(&mut s, UNITS, edge);
            let n = callbacks(3.0);
            let m = measure(&mut s, frames, n, true);
            line("edge", &m, n);

            let mut s = heavy_units(UNITS, STAGES, 4, dispatch);
            let half = callbacks(0.1).max(1);
            let n = callbacks(3.0);
            let m = measure_with(&mut s, frames, n, true, |k, s| {
                if k % half == 0 {
                    let on = (k / half).is_multiple_of(2);
                    run_units(s, UNITS, if on { heavy } else { 0 });
                }
            });
            line("pulse", &m, n);
        }
    }
}

/// **A region's matrix is heard through the server's reader**: a polarity
/// inverted is the reader's gain at `-1`.
#[test]
fn a_region_s_matrix_is_heard_through_the_server_s_reader() {
    use clausters_document::multitrack::Matrix;

    let (mut s, long) = routed_session(2, 1, 0.5);
    let sources = HashMap::from([(
        SourceId(1),
        SourceInfo {
            buffer: TAKE,
            channels: 1,
            duration: Some(long),
        },
    )]);
    let mut multitrack = Multitrack {
        channels: 2,
        tracks: vec![source_track(10, 1, long)],
        ..Multitrack::default()
    };
    multitrack.tracks[0].take_lanes[0].regions[0].matrix = Some(Matrix::Gains(vec![vec![-1.0]]));
    let mut ids = IdSpaces::new(ServerShape::DEFAULT, IdShare::WHOLE);
    let mut playback = MultitrackPlayback::new(Endpoint::default());
    let steps = playback
        .sync(&multitrack, SR, &sources, 1.0, &mut ids)
        .unwrap();
    run(&mut s, steps);
    run(&mut s, playback.play(false, View::default()));
    let out = s.run_to_vec((48 * BLOCK) as u64).expect("the render ran");
    let [left, _] = out.as_chunks::<2>().0.last().copied().expect("a frame");
    let centre = 0.5 / 2f32.sqrt();
    assert!((left + centre).abs() < 0.01, "inverted: {left}");
}

/// **A VCA scales its members without moving their faders**: its fader at
/// half halves a member, its curve is heard in its fader's place, a VCA over
/// it multiplies, and its mute silences what it scales.
#[test]
fn a_vca_scales_its_members_and_its_curve_is_heard() {
    use clausters_document::multitrack::{Automation, LinkSet};
    use clausters_document::{Opaque, Point};

    let (mut s, long) = routed_session(2, 1, 0.5);
    let sources = HashMap::from([(
        SourceId(1),
        SourceInfo {
            buffer: TAKE,
            channels: 1,
            duration: Some(long),
        },
    )]);
    let mut vca = Track::new(NodeId(80), NodeId(81));
    vca.level = 0.5;
    let mut multitrack = Multitrack {
        channels: 2,
        tracks: vec![source_track(10, 1, long), vca],
        ..Multitrack::default()
    };
    let mut set = LinkSet::new(NodeId(90), vec![NodeId(10)]);
    set.vca = Some(NodeId(80));
    multitrack.links = vec![set];
    let mut ids = IdSpaces::new(ServerShape::DEFAULT, IdShare::WHOLE);
    let mut playback = MultitrackPlayback::new(Endpoint::default());
    let mut sync =
        |s: &mut NrtSession, multitrack: &Multitrack, playback: &mut MultitrackPlayback<_>| {
            let steps = playback
                .sync(multitrack, SR, &sources, 1.0, &mut ids)
                .unwrap();
            run(s, steps);
        };
    sync(&mut s, &multitrack, &mut playback);
    run(&mut s, playback.play(false, View::default()));
    let level = |s: &mut NrtSession| {
        let out = s.run_to_vec((48 * BLOCK) as u64).expect("the render ran");
        out.as_chunks::<2>().0.last().copied().expect("a frame")[0]
    };
    let centre = 0.5 / 2f32.sqrt();
    let halved = level(&mut s);
    assert!(
        (halved - centre * 0.5).abs() < 0.01,
        "the VCA at half: {halved}"
    );
    assert_eq!(multitrack.tracks[0].level, 1.0, "the member's fader stays");

    // an outer VCA at half over the first
    let mut outer = Track::new(NodeId(82), NodeId(83));
    outer.level = 0.5;
    multitrack.tracks.push(outer);
    let mut nested = LinkSet::new(NodeId(91), vec![NodeId(80)]);
    nested.vca = Some(NodeId(82));
    multitrack.links.push(nested);
    sync(&mut s, &multitrack, &mut playback);
    let quarter = level(&mut s);
    assert!((quarter - centre * 0.25).abs() < 0.01, "nested: {quarter}");

    // the first VCA's curve in its fader's place
    let mut gain = Automation::new(NodeId(95), Opaque(serde_json::json!({"port": "gain"})));
    gain.points = [0.0, 0.01]
        .map(|at| Point {
            at: Second(at),
            value: 0.25,
            data: Opaque::none(),
        })
        .to_vec();
    multitrack.tracks[1].automation.push(gain);
    sync(&mut s, &multitrack, &mut playback);
    let curved = level(&mut s);
    assert!(
        (curved - centre * 0.25 * 0.5).abs() < 0.01,
        "the curve times the outer VCA: {curved}"
    );

    // the VCA muted
    multitrack.tracks[1].muted = true;
    sync(&mut s, &multitrack, &mut playback);
    assert!(
        level(&mut s).abs() < 1e-4,
        "a VCA muted silences its members"
    );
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

/// **What is heard is heard together**: a take through an effect that is
/// late, the same take without it and a note in a box, all struck at one
/// place, come out as one. Bypassed, the effect goes on being counted:
/// nothing moves, and a second pass plays nothing left of the first.
#[test]
fn an_effect_that_is_late_delays_what_plays_beside_it() {
    a_late_chain_is_waited_for(1);
}

/// The same with two in one chain, which keep what they are given on one bus.
#[test]
fn a_chain_of_late_effects_delays_what_plays_beside_it() {
    a_late_chain_is_waited_for(2);
}

/// A chain of `many` effects, each [`LATE`], beside a take and a note.
fn a_late_chain_is_waited_for(many: usize) {
    use clausters_document::multitrack::Effect;
    use clausters_document::multitrack::nodes::EffectDef;
    use clausters_editing::notes_playback::{Placed, Placement};
    let latency = 512 * many;
    let mut s = NrtSession::open(&SessionConfig {
        sample_rate: SR,
        channels: 2,
        ..Default::default()
    })
    .expect("open");
    let voice = r#"{"name": "test.voice",
        "controls": [{"name": "out", "default": 0.0}, {"name": "amp", "default": 0.5}],
        "ugens": [{"kind": "Mul", "inputs": [{"control": 1}, {"const": 1.0}]},
                  {"kind": "Out", "inputs": [{"control": 0}, {"ugen": 0}]}]}"#;
    for def in [LATE, voice] {
        let def = OscType::String(def.into());
        send(
            &mut s,
            "/def_send",
            vec![OscType::String("synth".into()), def],
        );
    }
    s.settle_for(4);
    // a take that is a step, at a tenth of a second
    let (frames, at) = (128 * BLOCK, 4_800);
    let alloc = [0, frames as i32, 1].map(OscType::Int).to_vec();
    send(&mut s, "/buffer_alloc", alloc);
    s.settle_for(4);
    let mut fill = vec![OscType::Int(0)];
    fill.extend([at as i32, (frames - at) as i32].map(OscType::Int));
    fill.push(OscType::Float(0.25));
    send(&mut s, "/buffer_fill", fill);
    s.settle_for(4);

    let long = frames as f64 / SR;
    let mut multitrack = Multitrack {
        channels: 2,
        ..Multitrack::default()
    };
    for (id, source) in [(10, 1), (20, 1), (30, 2)] {
        let mut track = Track::new(NodeId(id), NodeId(id + 1));
        track.channels = 1;
        let mut region = Region::new(
            NodeId(id + 2),
            Second(0.0),
            Second(long),
            Content::window(Window {
                source: SourceRef {
                    source: SourceId(source),
                    lifetime: Lifetime::Session,
                    generation: 0,
                    range: None,
                },
                start: 0.0,
                duration: long,
            }),
        );
        region.fade_in = Some(Fade::of(Second::ZERO));
        region.fade_out = Some(Fade::of(Second::ZERO));
        track.take_lanes[0].place(region);
        multitrack.tracks.push(track);
    }
    let late = (1..=many).map(|id| Effect::new(id as u64, "late"));
    multitrack.tracks[1].effects = late.collect();
    let sources = HashMap::from([(
        SourceId(1),
        SourceInfo {
            buffer: 0,
            channels: 1,
            duration: Some(long),
        },
    )]);
    let mut ids = IdSpaces::new(ServerShape::DEFAULT, IdShare::WHOLE);
    let mut playback = MultitrackPlayback::new(Endpoint::default());
    let late = EffectDef {
        inputs: 1,
        outputs: 1,
        controls: vec!["in".into(), "out".into()],
        ..Default::default()
    };
    playback.set_effect_defs(HashMap::from([("late".to_string(), late)]));
    let steps = playback.sync(&multitrack, SR, &sources, 1.0, &mut ids);
    run(&mut s, steps.unwrap());
    let struck = Placement {
        events: vec![Placed {
            start: at as f64 / SR,
            end: long,
            keys: serde_json::from_str(r#"{"instrument": "test.voice", "amp": 0.25}"#).unwrap(),
            id: "1".into(),
            scope: "32".into(),
            curves: Vec::new(),
        }],
        curves: Vec::new(),
    };
    let steps = playback.notes(struck, &mut ids).unwrap();
    run(&mut s, steps);

    let pass = |s: &mut NrtSession, playback: &mut MultitrackPlayback| {
        let steps = playback.play(false, View::default());
        run(s, steps);
        let mut left = Vec::new();
        for _ in 0..frames / (16 * BLOCK) {
            let out = s.run_to_vec((16 * BLOCK) as u64).expect("the render ran");
            left.extend(out.as_chunks::<2>().0.iter().map(|f| f[0]));
            s.settle_for(1);
        }
        let steps = playback.stop(0);
        run(s, steps);
        left
    };
    // three equal steps and no other, the length of the effect late
    let together = |left: &[f32], what: &str| {
        let level = left[at + latency + 64];
        assert!(level > 0.3, "{what}: {level}");
        for (i, x) in left[..at + 2 * latency].iter().enumerate() {
            let want = if i < at + latency { 0.0 } else { level };
            assert!((x - want).abs() < 0.01, "{what}: {x}, not {want}, at {i}");
        }
        level
    };
    let heard = pass(&mut s, &mut playback);
    let level = together(&heard, "through it");
    let chain = multitrack.tracks[1].effects.iter_mut();
    chain.for_each(|effect| effect.bypass = true);
    let steps = playback.sync(&multitrack, SR, &sources, 1.0, &mut ids);
    run(&mut s, steps.unwrap());
    // long past the fade a bypass is
    s.run_to_vec(SR as u64 / 4).expect("the render ran");
    let heard = pass(&mut s, &mut playback);
    assert!((together(&heard, "bypassed") - level).abs() < 0.01);
}

/// **A chain edited while it sounds keeps what the others are sounding**: a
/// hold, which goes on giving what it was first given, is heard at that level
/// with an effect put before it, after it, moved and taken out, each applied
/// in its place.
#[test]
fn an_effect_put_in_or_out_leaves_the_others_sounding() {
    use clausters_document::multitrack::Effect;
    use clausters_document::multitrack::nodes::EffectDef;
    // what it was given at its first sample, for as long as it lives; and a
    // product and a sum, which do not commute
    let hold = r#"{"name": "hold",
        "controls": [{"name": "in", "default": 0.0}, {"name": "out", "default": 0.0}],
        "ugens": [{"kind": "In", "inputs": [{"control": 0}]},
                  {"kind": "Impulse", "inputs": [{"const": 0.0}]},
                  {"kind": "Latch", "inputs": [{"ugen": 0}, {"ugen": 1}]},
                  {"kind": "ReplaceOut", "inputs": [{"control": 1}, {"ugen": 2}]}]}"#;
    let on_bus = |name: &str, op: &str, by: f32| {
        format!(
            r#"{{"name": "{name}",
            "controls": [{{"name": "in", "default": 0.0}}, {{"name": "out", "default": 0.0}}],
            "ugens": [{{"kind": "In", "inputs": [{{"control": 0}}]}},
                      {{"kind": "{op}", "inputs": [{{"ugen": 0}}, {{"const": {by}}}]}},
                      {{"kind": "ReplaceOut", "inputs": [{{"control": 1}}, {{"ugen": 1}}]}}]}}"#
        )
    };
    let (mut s, long) = routed_session(2, 1, 0.5);
    for def in [
        hold.into(),
        on_bus("half", "Mul", 0.5),
        on_bus("more", "Add", 0.2),
    ] {
        let def = vec![OscType::String("synth".into()), OscType::String(def)];
        send(&mut s, "/def_send", def);
    }
    s.settle_for(4);
    let sources = HashMap::from([(
        SourceId(1),
        SourceInfo {
            buffer: TAKE,
            channels: 1,
            duration: Some(long),
        },
    )]);
    let def = || EffectDef {
        inputs: 1,
        outputs: 1,
        controls: vec!["in".into(), "out".into()],
        ..Default::default()
    };
    let mut ids = IdSpaces::new(ServerShape::DEFAULT, IdShare::WHOLE);
    let mut playback = MultitrackPlayback::new(Endpoint::default());
    let names = ["hold", "half", "more"];
    playback.set_effect_defs(names.map(|name| (name.to_string(), def())).into());
    let mut multitrack = Multitrack {
        channels: 2,
        tracks: vec![source_track(10, 1, long)],
        ..Multitrack::default()
    };
    let mut plays = false;
    let mut heard = |s: &mut NrtSession, chain: &[usize]| {
        let chain = chain.iter().map(|n| Effect::new(*n as u64 + 1, names[*n]));
        multitrack.tracks[0].effects = chain.collect();
        let steps = playback.sync(&multitrack, SR, &sources, 1.0, &mut ids);
        run(s, steps.unwrap());
        if !std::mem::replace(&mut plays, true) {
            run(s, playback.play(false, View::default()));
        }
        // past the fade an effect is heard in with
        let out = s.run_to_vec((96 * BLOCK) as u64).expect("the render ran");
        out.last().copied().expect("a frame") * 2f32.sqrt()
    };
    // it is made over silence, before the take plays: silence is what it holds
    let (hold, half, more) = (0, 1, 2);
    let held = heard(&mut s, &[hold]);
    assert!(held.abs() < 2e-3, "{held}");
    for (chain, want) in [
        (&[hold, more][..], 0.2),
        (&[hold, half, more], 0.2),
        (&[hold, more, half], 0.1),
        (&[half, hold, more], 0.2),
        (&[half, more], 0.45),
        (&[more, half], 0.35),
    ] {
        let level = heard(&mut s, chain);
        assert!(
            (level - want).abs() < 2e-3,
            "{chain:?}: {level}, not {want}"
        );
    }
}

/// **A curve is heard where it is written** beside an effect that is late: a
/// step up in the gain of the track that has it, of a track beside it, of the
/// master, each is heard as much later as the sound is, and no less. Played
/// again from the start it is heard there again.
#[test]
fn a_curve_waits_for_the_sound_an_effect_makes_late() {
    use clausters_document::multitrack::nodes::EffectDef;
    use clausters_document::multitrack::{Automation, Effect};
    use clausters_document::{Opaque, Point};
    const LATENCY: usize = 512;
    let step = |id: u64, at: f64| {
        let port = Opaque(serde_json::json!({"port": "gain"}));
        let mut gain = Automation::new(NodeId(id), port);
        gain.points = [(0.0, 0.0), (at, 0.0), (at + 0.001, 1.0)]
            .map(|(at, value)| Point {
                at: Second(at),
                value,
                data: Opaque::none(),
            })
            .to_vec();
        gain
    };
    let onsets = |late: bool, curved: &str| {
        let (mut s, long) = routed_session(2, 1, 0.5);
        let def = [
            OscType::String("synth".into()),
            OscType::String(LATE.into()),
        ];
        send(&mut s, "/def_send", def.to_vec());
        s.settle_for(4);
        let sources = HashMap::from([(
            SourceId(1),
            SourceInfo {
                buffer: TAKE,
                channels: 1,
                duration: Some(long),
            },
        )]);
        let mut multitrack = Multitrack {
            channels: 2,
            tracks: vec![source_track(10, 1, long), source_track(20, 1, long)],
            ..Multitrack::default()
        };
        if late {
            multitrack.tracks[0].effects = vec![Effect::new(1, "late")];
        }
        let curve = step(90, 0.05);
        match curved {
            "master" => multitrack.master.automation.push(curve),
            "late" => {
                multitrack.tracks[0].automation.push(curve);
                multitrack.tracks[1].muted = true;
            }
            _ => {
                multitrack.tracks[1].automation.push(curve);
                multitrack.tracks[0].muted = true;
            }
        }
        let mut ids = IdSpaces::new(ServerShape::DEFAULT, IdShare::WHOLE);
        let mut playback = MultitrackPlayback::new(Endpoint::default());
        let def = EffectDef {
            inputs: 1,
            outputs: 1,
            controls: vec!["in".into(), "out".into()],
            ..Default::default()
        };
        playback.set_effect_defs(HashMap::from([("late".to_string(), def)]));
        let steps = playback.sync(&multitrack, SR, &sources, 1.0, &mut ids);
        run(&mut s, steps.unwrap());
        [(); 2].map(|()| {
            let steps = playback.play(false, View::default());
            run(&mut s, steps);
            let out = s.run_to_vec((80 * BLOCK) as u64).expect("the render ran");
            let steps = playback.stop(0);
            run(&mut s, steps);
            s.run_to_vec((40 * BLOCK) as u64).expect("the render ran");
            let left = out.as_chunks::<2>().0.iter().map(|f| f[0].abs());
            left.clone().position(|x| x > 0.15).expect("it is heard")
        })
    };
    for curved in ["late", "beside", "master"] {
        let (soon, late) = (onsets(false, curved), onsets(true, curved));
        for (soon, late) in soon.iter().zip(late) {
            let by = late - soon;
            assert!(by.abs_diff(LATENCY) <= BLOCK, "{curved}: {by} samples late");
        }
    }
}

/// **The chain of sections played over the timeline as it is**: three boxes
/// of three levels, a section over each, heard in the chain's order and
/// stopped past its last; with a selection, the selection; turned off, the
/// timeline.
#[test]
fn a_chain_of_sections_is_heard_in_its_order() {
    use clausters_document::multitrack::Span;
    use clausters_document::multitrack::sections::Section;

    const BOX: usize = 100 * BLOCK;
    let secs = |frames: usize| frames as f64 / SR;
    let mut s = NrtSession::open(&SessionConfig {
        sample_rate: SR,
        channels: 2,
        ..Default::default()
    })
    .expect("open");
    let mut multitrack = Multitrack {
        tracks: vec![Track::new(NodeId(10), NodeId(11))],
        ..Multitrack::default()
    };
    let mut sources = HashMap::new();
    for i in 0..3 {
        let index = OscType::Int(i as i32);
        let frames = OscType::Int(BOX as i32);
        send(
            &mut s,
            "/buffer_alloc",
            vec![index.clone(), frames.clone(), OscType::Int(1)],
        );
        s.settle_for(4);
        let level = OscType::Float(0.1 * (i + 1) as f32);
        send(
            &mut s,
            "/buffer_fill",
            vec![index, OscType::Int(0), frames, level],
        );
        s.settle_for(4);
        let mut region = Region::new(
            NodeId(20 + i as u64),
            Second(secs(i * BOX)),
            Second(secs(BOX)),
            Content::window(Window {
                source: SourceRef {
                    source: SourceId(1 + i as u64),
                    lifetime: Lifetime::Session,
                    generation: 0,
                    range: None,
                },
                start: 0.0,
                duration: secs(BOX),
            }),
        );
        region.fade_in = Some(Fade::of(Second(0.0)));
        region.fade_out = Some(Fade::of(Second(0.0)));
        multitrack.tracks[0].take_lanes[0].place(region);
        sources.insert(
            SourceId(1 + i as u64),
            SourceInfo {
                buffer: i as i32,
                channels: 1,
                duration: Some(secs(BOX)),
            },
        );
        let span = Span::new(Second(secs(i * BOX)), Second(secs((i + 1) * BOX)));
        (multitrack.sections).push(Section::new(NodeId(30 + i as u64), span, None));
    }
    multitrack.chain = [32, 30, 32, 31].map(NodeId).to_vec();
    let mut ids = IdSpaces::new(ServerShape::DEFAULT, IdShare::WHOLE);
    let mut playback = MultitrackPlayback::new(Endpoint::default());
    let steps = playback
        .sync(&multitrack, SR, &sources, 1.0, &mut ids)
        .unwrap();
    run(&mut s, steps);
    playback.set_chained(true, None);

    // the level in the middle of each of the first four boxes heard
    let mut heard = |playback: &mut MultitrackPlayback, view: View| {
        let steps = playback.play(false, view);
        run(&mut s, steps);
        let out = s.run_to_vec((5 * BOX) as u64).expect("the render ran");
        let left: Vec<f32> = out.as_chunks::<2>().0.iter().map(|f| f[0]).collect();
        let from = left.iter().position(|x| *x != 0.0).expect("heard") / BLOCK * BLOCK;
        let order: Vec<i32> = (0..4)
            .map(|k| left[from + k * BOX + BOX / 2])
            .map(|level| (level * 14.142).round() as i32)
            .collect();
        let steps = playback.stop(view.cursor);
        run(&mut s, steps);
        s.run_to_vec(BOX as u64).expect("the render ran");
        order
    };
    let cursor = |cursor: usize| View {
        cursor: cursor as u64,
        ..View::default()
    };
    assert_eq!(heard(&mut playback, cursor(2 * BOX)), [3, 1, 3, 2]);
    // from the first step that holds the cursor
    assert_eq!(heard(&mut playback, cursor(0)), [1, 3, 2, 0]);
    // from the chain's start with it in none of them
    assert_eq!(heard(&mut playback, cursor(4 * BOX)), [3, 1, 3, 2]);
    let selected = View {
        selection: Some((BOX as u64, 2 * BOX as u64)),
        cursor: 0,
    };
    assert_eq!(heard(&mut playback, selected), [2, 0, 0, 0]);
    playback.set_chained(false, None);
    assert_eq!(heard(&mut playback, cursor(0)), [1, 2, 3, 0]);
}
