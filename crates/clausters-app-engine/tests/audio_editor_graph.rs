//! **The audio editor's node system, heard rather than inspected.**
//!
//! `clausters_core::graphs::audio_editor` says what the editor is as nodes, and
//! `clausters_editing::audio_playback` what steps make them; these carry the
//! steps out on an offline server and measure what came out: the take is
//! heard, past its end the output is exactly zero, and neither a play nor a
//! stop is a step -- the transport's ramp and the output's declick see to
//! that -- while the meter reads the level and falls on a pause.

#![cfg(feature = "synth")]

use clausters::rosc::OscType;
use clausters::server::nrtsession::{NrtSession, SessionConfig};
use clausters_core::wire::ids::{IdShare, IdSpaces, ServerShape};
use clausters_document::multitrack::Effect;
use clausters_document::multitrack::nodes::{EffectDef, fit_chain, planned_chain};
use clausters_editing::apply::{Endpoint, Step};
use clausters_editing::audio_playback::AudioEditorPlayback;
use clausters_editing::pass::Pass;

const SR: f64 = 48_000.0;
const BLOCK: usize = 64;

fn session() -> NrtSession {
    NrtSession::open(&SessionConfig {
        sample_rate: SR,
        channels: 2,
        ..Default::default()
    })
    .expect("open")
}

fn send(s: &mut NrtSession, addr: &str, args: Vec<OscType>) {
    assert!(s.send_msg(addr, args).expect("encode"), "ring full");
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
                panic!("the editor's graph renders and moves nothing")
            }
        }
    }
    s.settle_for(4);
}

/// Every `/fail` that has arrived, as text.
fn fails(s: &mut NrtSession) -> Vec<String> {
    let mut out = Vec::new();
    let mut buf = vec![0u8; 1 << 16];
    s.settle_for(4);
    while let Some(len) = s.poll_into(&mut buf) {
        if let Ok(clausters::rosc::OscPacket::Message(m)) =
            clausters::osc::decode_packet(&buf[..len])
            && m.addr == "/fail"
        {
            out.push(format!("{:?}", m.args));
        }
    }
    out
}

/// A mono take of `frames` frames holding a constant: what the chain did to it
/// is arithmetic rather than a spectrum, and a hard edge anywhere is a step of
/// the whole level.
fn take(s: &mut NrtSession, frames: usize, value: f32) {
    send(
        s,
        "/buffer_alloc",
        vec![
            OscType::Int(0),
            OscType::Int(frames as i32),
            OscType::Int(1),
        ],
    );
    s.settle_for(4);
    send(
        s,
        "/buffer_fill",
        vec![
            OscType::Int(0),
            OscType::Int(0),
            OscType::Int(frames as i32),
            OscType::Float(value),
        ],
    );
    s.settle_for(4);
}

/// Renders `blocks` blocks and answers the left and right channels.
fn render(s: &mut NrtSession, blocks: usize) -> (Vec<f32>, Vec<f32>) {
    let out = s
        .run_to_vec((blocks * BLOCK) as u64)
        .expect("the render ran");
    out.as_chunks::<2>().0.iter().map(|f| (f[0], f[1])).unzip()
}

/// The largest step between two consecutive samples: a click is a step of
/// the whole level, a ramp of five milliseconds a step of a two-hundredth.
fn largest_step(signal: &[f32]) -> f32 {
    signal
        .windows(2)
        .map(|w| (w[1] - w[0]).abs())
        .fold(0.0, f32::max)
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

/// **A take wider than the device is heard whole**, folded down to its outputs,
/// and metered channel by channel.
#[test]
fn eight_channel_meters_read_each_channels_amplitude() {
    let mut s = session();
    let frames = 512;
    send(
        &mut s,
        "/buffer_alloc",
        vec![OscType::Int(0), OscType::Int(frames), OscType::Int(8)],
    );
    s.settle_for(4);
    let expected = [0.125_f32, 0.25, 0.375, 0.5, 0.625, 0.75, 0.875, 1.0];
    let bytes = (0..frames)
        .flat_map(|_| expected)
        .flat_map(f32::to_le_bytes)
        .collect();
    send(
        &mut s,
        "/buffer_setRange",
        vec![OscType::Int(0), OscType::Int(0), OscType::Blob(bytes)],
    );
    s.settle_for(4);
    let mut ids = IdSpaces::new(ServerShape::DEFAULT, IdShare::WHOLE);
    let mut playback = AudioEditorPlayback::new(Endpoint::default());
    run(
        &mut s,
        playback
            .sync(1, 0, 8, frames as u64, SR, SR, &mut ids)
            .unwrap(),
    );
    run(
        &mut s,
        playback.play(
            1,
            0,
            Pass::Loop {
                from: 0,
                to: frames as u64,
            },
        ),
    );
    let (left, right) = render(&mut s, 100);
    let side = |from: usize| -> f32 { expected.iter().skip(from).step_by(2).sum() };
    assert!((left.last().unwrap() - side(0)).abs() < 1e-4);
    assert!((right.last().unwrap() - side(1)).abs() < 1e-4);
    assert!(fails(&mut s).is_empty());
    let (bus, channels) = playback.meters().unwrap();
    assert_eq!(channels, 8);
    for (channel, expected) in expected.iter().enumerate() {
        let level = bus_value(&mut s, bus + channel as i32);
        assert!(
            (level - expected).abs() < 1e-4,
            "channel {channel}: expected {expected}, got {level}"
        );
    }
}

/// **A pass is heard on both sides, ramps in, ends where the take does, and
/// is silent after**: a mono take plays on the left and the right, the play
/// rises over the ramp rather than stepping, the end mark's ramp brings the
/// level to zero on the take's last frame, and past it the output is exactly
/// zero -- not the take's last sample held.
#[test]
fn a_pass_is_declicked_and_ends_where_the_take_does() {
    let mut s = session();
    let frames = 40 * BLOCK;
    take(&mut s, frames, 0.5);
    let mut ids = IdSpaces::new(ServerShape::DEFAULT, IdShare::WHOLE);
    let mut playback = AudioEditorPlayback::new(Endpoint::default());
    let steps = playback
        .sync(1, 0, 1, frames as u64, SR, SR, &mut ids)
        .unwrap();
    run(&mut s, steps);
    let steps = playback.play(
        1,
        0,
        Pass::Until {
            end: Some(frames as u64),
            back: 0,
        },
    );
    run(&mut s, steps);
    assert_eq!(fails(&mut s), Vec::<String>::new());

    let (left, right) = render(&mut s, 60);
    let heard = left
        .iter()
        .position(|x| *x > 0.0)
        .expect("the take is heard");
    assert!(
        left[heard + 300] > 0.49 && right[heard + 300] > 0.49,
        "on both sides, at unity: {} {}",
        left[heard + 300],
        right[heard + 300]
    );
    assert!(
        largest_step(&left) < 0.01 && largest_step(&right) < 0.01,
        "neither the play nor the end is a step: {}",
        largest_step(&left)
    );
    let over = heard + frames;
    assert!(
        left[over..].iter().chain(&right[over..]).all(|x| *x == 0.0),
        "and past the take's end the output is exactly zero"
    );
}

/// **A stop mid-pass is a ramp, and the meter falls**: the output goes to zero
/// with no step, the meter reads the take's level while it plays and falls
/// once it is paused, and closing frees what the editor made.
#[test]
fn a_stop_is_declicked_and_the_meter_falls() {
    let mut s = session();
    let frames = 400 * BLOCK;
    take(&mut s, frames, 0.5);
    let mut ids = IdSpaces::new(ServerShape::DEFAULT, IdShare::WHOLE);
    let mut playback = AudioEditorPlayback::new(Endpoint::default());
    let steps = playback
        .sync(1, 0, 1, frames as u64, SR, SR, &mut ids)
        .unwrap();
    run(&mut s, steps);
    let steps = playback.play(
        1,
        0,
        Pass::Loop {
            from: 0,
            to: frames as u64,
        },
    );
    run(&mut s, steps);
    let (playing, _) = render(&mut s, 40);
    assert!(playing.iter().any(|x| *x > 0.49), "the take plays");
    let (bus, channels) = playback.meters().expect("a meter");
    assert_eq!(
        channels, 1,
        "the mono signal defines the visible meter width"
    );
    let level = bus_value(&mut s, bus);
    assert!(level > 0.4, "the meter reads the take: {level}");

    let steps = playback.pause();
    run(&mut s, steps);
    let (stopping, _) = render(&mut s, 40);
    assert!(
        largest_step(
            &playing[playing.len() - 1..]
                .iter()
                .chain(&stopping)
                .copied()
                .collect::<Vec<_>>()
        ) < 0.01,
        "the stop is a ramp, not a step"
    );
    assert!(
        stopping[stopping.len() - BLOCK..].iter().all(|x| *x == 0.0),
        "and then silence"
    );
    // The meter falls at its own ballistics (20 dB a second), since the
    // output is not frozen: two seconds are 40 dB.
    let (_, _) = render(&mut s, 1_600);
    let fallen = bus_value(&mut s, bus);
    assert!(
        fallen < 0.02 * level,
        "the meter falls on a pause: {fallen}"
    );

    // A pass begins with it empty, however close to the last one: what it
    // shows of a quiet take is the quiet take's level.
    let pass = || Pass::Loop {
        from: 0,
        to: frames as u64,
    };
    let steps = playback.play(1, 0, pass());
    run(&mut s, steps);
    render(&mut s, 40);
    let steps = playback.pause();
    run(&mut s, steps);
    render(&mut s, 40);
    assert!(bus_value(&mut s, bus) > 0.3, "still falling");
    take(&mut s, frames, 0.01);
    let steps = playback.play(1, 0, pass());
    run(&mut s, steps);
    render(&mut s, 8);
    let level = bus_value(&mut s, bus);
    assert!((level - 0.01).abs() < 1e-3, "the last pass's: {level}");

    let steps = playback.close(&mut ids).unwrap();
    run(&mut s, steps);
    assert_eq!(fails(&mut s), Vec::<String>::new());
    assert_eq!(playback.node_count(), 0);
}

/// **An effect in hand is heard on the take as it plays**, inserted before
/// the editor's bus: a mono effect on a stereo take is on each channel, its
/// value moves with nothing made again, a bypass is the take as it is, and
/// with the list gone the take plays on alone; closing frees what was made.
#[test]
fn effects_are_heard_on_the_take_as_it_plays() {
    let halve = r#"{"name": "halve",
        "controls": [{"name": "in", "default": 0.0}, {"name": "out", "default": 0.0},
                     {"name": "by", "default": 0.5}],
        "ugens": [{"kind": "In", "inputs": [{"control": 0}]},
                  {"kind": "Mul", "inputs": [{"ugen": 0}, {"control": 2}]},
                  {"kind": "ReplaceOut", "inputs": [{"control": 1}, {"ugen": 1}]}]}"#;
    let defs = std::collections::HashMap::from([(
        "halve".to_string(),
        EffectDef {
            inputs: 1,
            outputs: 1,
            controls: vec!["in".into(), "out".into(), "by".into()],
            ..Default::default()
        },
    )]);
    let mut s = session();
    send(
        &mut s,
        "/def_send",
        vec![
            OscType::String("synth".into()),
            OscType::String(halve.into()),
        ],
    );
    let frames = 4_000 * BLOCK as i32;
    send(
        &mut s,
        "/buffer_alloc",
        vec![OscType::Int(0), OscType::Int(frames), OscType::Int(2)],
    );
    s.settle_for(4);
    send(
        &mut s,
        "/buffer_fill",
        vec![
            OscType::Int(0),
            OscType::Int(0),
            OscType::Int(2 * frames),
            OscType::Float(0.8),
        ],
    );
    s.settle_for(4);
    let mut ids = IdSpaces::new(ServerShape::DEFAULT, IdShare::WHOLE);
    let mut playback = AudioEditorPlayback::new(Endpoint::default());
    run(
        &mut s,
        playback
            .sync(1, 0, 2, frames as u64, SR, SR, &mut ids)
            .unwrap(),
    );
    let bare = playback.node_count();
    run(
        &mut s,
        playback.play(
            1,
            0,
            Pass::Loop {
                from: 0,
                to: frames as u64,
            },
        ),
    );
    let mut hear = |s: &mut NrtSession, playback: &mut AudioEditorPlayback, list: &[Effect]| {
        let mut chain = planned_chain(list, 2);
        let mut graphs = Vec::new();
        assert!(fit_chain(&mut chain, &defs, &mut graphs).is_empty());
        let steps = playback
            .set_chain(1, &chain, &graphs, None, &mut ids)
            .unwrap();
        run(s, steps);
        assert_eq!(fails(s), Vec::<String>::new());
        let (left, right) = render(s, 200);
        let (l, r) = (*left.last().unwrap(), *right.last().unwrap());
        assert!((l - r).abs() < 1e-6, "{l} {r}");
        left
    };
    let mut list = vec![Effect::new(1, "halve")];
    let near = |heard: Vec<f32>, b: f32| {
        let a = heard.last().unwrap();
        assert!((a - b).abs() < 1e-3, "{a} against {b}");
    };
    near(hear(&mut s, &mut playback, &[]), 0.8);
    assert_eq!(playback.node_count(), bare, "an empty list makes nothing");
    near(hear(&mut s, &mut playback, &list), 0.4);
    let made = playback.effect_nodes();
    assert!(playback.effect_readings().is_empty(), "no view reads it");
    list[0].values.insert("by".into(), 0.25);
    near(hear(&mut s, &mut playback, &list), 0.2);
    assert_eq!(playback.effect_nodes(), made, "a value makes nothing again");
    list[0].bypass = true;
    near(hear(&mut s, &mut playback, &list), 0.8);
    list[0].bypass = false;
    near(hear(&mut s, &mut playback, &list), 0.2);
    near(hear(&mut s, &mut playback, &[]), 0.8);
    assert_eq!(playback.node_count(), bare, "and nothing is left");
    assert!(playback.effect_readings().is_empty());
    near(hear(&mut s, &mut playback, &list), 0.2);
    // a bypass turns over some milliseconds, never at once
    list[0].bypass = true;
    let left = hear(&mut s, &mut playback, &list);
    let step = left
        .windows(2)
        .map(|w| (w[1] - w[0]).abs())
        .fold(0.0, f32::max);
    assert!(step < 0.01, "a jump of {step}");
    // and one made bypassed is never heard
    near(hear(&mut s, &mut playback, &[]), 0.8);
    let left = hear(&mut s, &mut playback, &list);
    let lowest = left.iter().copied().fold(1.0, f32::min);
    assert!((lowest - 0.8).abs() < 1e-3, "heard at {lowest}");
    let steps = playback.close(&mut ids).unwrap();
    run(&mut s, steps);
    assert_eq!(fails(&mut s), Vec::<String>::new());
    assert_eq!(playback.node_count(), 0);
}

/// **A chain over some of a take's channels is heard on those alone**, and
/// each channel still goes out where it did; with every channel in it again,
/// both are.
#[test]
fn effects_over_chosen_channels_leave_the_others_as_they_are() {
    let defs = std::collections::HashMap::from([(
        "halve".to_string(),
        EffectDef {
            inputs: 1,
            outputs: 1,
            controls: vec!["in".into(), "out".into(), "by".into()],
            ..Default::default()
        },
    )]);
    let mut s = session();
    let halve = r#"{"name": "halve", "controls": [{"name": "in", "default": 0},
        {"name": "out", "default": 0}, {"name": "by", "default": 0.5}],
        "ugens": [{"kind": "In", "inputs": [{"control": 0}]},
                  {"kind": "Mul", "inputs": [{"ugen": 0}, {"control": 2}]},
                  {"kind": "ReplaceOut", "inputs": [{"control": 1}, {"ugen": 1}]}]}"#;
    let family = OscType::String("synth".into());
    let def = vec![family, OscType::String(halve.into())];
    send(&mut s, "/def_send", def);
    let frames = 2_000 * BLOCK as i32;
    let shape = vec![OscType::Int(0), OscType::Int(frames), OscType::Int(2)];
    send(&mut s, "/buffer_alloc", shape);
    s.settle_for(4);
    // the left at 0.8 and the right at 0.4, interleaved
    let samples: Vec<f32> = (0..frames).flat_map(|_| [0.8, 0.4]).collect();
    for (i, run) in samples.chunks(8_192).enumerate() {
        let blob = clausters_core::wire::osc::sample_blob(run);
        let args = vec![
            OscType::Int(0),
            OscType::Int((i * 8_192) as i32),
            OscType::Blob(blob),
        ];
        send(&mut s, "/buffer_setRange", args);
        s.settle_for(2);
    }
    let mut ids = IdSpaces::new(ServerShape::DEFAULT, IdShare::WHOLE);
    let mut playback = AudioEditorPlayback::new(Endpoint::default());
    let made = playback.sync(1, 0, 2, frames as u64, SR, SR, &mut ids);
    run(&mut s, made.unwrap());
    let to = frames as u64;
    run(&mut s, playback.play(1, 0, Pass::Loop { from: 0, to }));
    let mut hear = |s: &mut NrtSession, on: Option<&[u32]>, list: &[Effect]| {
        let mut chain = planned_chain(list, on.map_or(2, <[u32]>::len));
        let mut graphs = Vec::new();
        assert!(fit_chain(&mut chain, &defs, &mut graphs).is_empty());
        let steps = playback.set_chain(1, &chain, &graphs, on, &mut ids);
        run(s, steps.unwrap());
        assert_eq!(fails(s), Vec::<String>::new());
        let (left, right) = render(s, 200);
        (*left.last().unwrap(), *right.last().unwrap())
    };
    let near = |(l, r): (f32, f32), (a, b): (f32, f32)| {
        assert!(
            (l - a).abs() < 1e-3 && (r - b).abs() < 1e-3,
            "{l} {r} against {a} {b}"
        );
    };
    let list = [Effect::new(1, "halve")];
    near(hear(&mut s, None, &[]), (0.8, 0.4));
    near(hear(&mut s, Some(&[1]), &list), (0.8, 0.2));
    near(hear(&mut s, Some(&[0]), &list), (0.4, 0.4));
    near(hear(&mut s, None, &list), (0.4, 0.2));
    near(hear(&mut s, Some(&[1]), &[]), (0.8, 0.4));
}
