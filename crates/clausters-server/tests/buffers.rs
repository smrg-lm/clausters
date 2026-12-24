//! The buffer pool, the NRT thread (alloc / WAV read / write /
//! zero / free, in submission order) and the `PlayBuf`/`BufRd` UGens, plus
//! the `/buffer_*` OSC round trip with a manually ticked engine.

#![cfg(feature = "synth")]

use std::sync::Arc;
use std::time::Duration;

use clausters::clausters_core::math::rng::SEED_STRIDE;
use clausters::dsp::buffer::Buffer;
use clausters::node::{AddAction, ROOT_NODE_ID};
use clausters::rosc::OscType;
use clausters::server::engine::{BLOCK_SIZE, Cmd, Engine, engine_pair};
use clausters::server::nrt::{NrtAction, NrtJob, NrtRequest, NrtThread, encode_wav_frames};
use clausters::synthdef::SynthDefSpec;
use clausters::synthdef::instance::UGenSynth;
use serde_json::json;

const SR: f32 = 48_000.0;
const CHANNELS: usize = 2;
const NRT_DEADLINE: Duration = Duration::from_secs(10);

/// A throwaway path in the test temp dir.
fn tmp_wav(name: &str) -> String {
    tmp_path(name, "wav")
}

/// Same, with an arbitrary extension (used to force the non-WAV read path).
fn tmp_path(name: &str, ext: &str) -> String {
    let path = std::env::temp_dir().join(format!("clausters_{name}_{}.{ext}", std::process::id()));
    path.to_str().unwrap().to_string()
}

fn run_nrt(job: NrtJob) -> Result<NrtAction, String> {
    let nrt = NrtThread::spawn(None, clausters::server::meters::Meters::detached());
    nrt.submit(NrtRequest {
        cmd: "/b_test",
        index: 0,
        client: clausters::osc::ClientId::Udp("127.0.0.1:1".parse().unwrap()),
        chained: false,
        job,
        queued: clausters::server::meters::stamp(),
    })
    .ok()
    .unwrap();
    nrt.recv_result_timeout(NRT_DEADLINE)
        .expect("NRT job must finish")
        .outcome
}

fn installed(action: Result<NrtAction, String>) -> Arc<Buffer> {
    match action.expect("job must succeed") {
        NrtAction::Install(buffer) => buffer,
        _ => panic!("expected an installed buffer"),
    }
}

/// A write that lands **in the buffer the engine is reading**: it installs
/// nothing, because there is nothing to install -- the samples went into the
/// cells the pool already holds. What it does report is the **span** it
/// covered, which is what the summary kept beside a shared buffer follows.
/// Hands back the mirror's buffer, which is that very allocation, so a test
/// asserts over what the audio thread now sees.
fn wrote_in_place(
    action: Result<NrtAction, String>,
    mirror: &clausters::dsp::buffer::BufferPool,
) -> Arc<Buffer> {
    match action.expect("job must succeed") {
        NrtAction::Wrote { .. } => {}
        other => panic!("a span write installs nothing, got {other:?}"),
    }
    mirror[0].clone().expect("the buffer is still there")
}

/// `PlayBuf(bufnum, chan, rate, loop)` to the given output bus.
fn playbuf_spec(bufnum: f32, chan: f32, rate: f32, looping: f32, out_bus: f32) -> UGenSynth {
    spec_synth(json!({
        "name": "player",
        "ugens": [
            {"kind": "PlayBuf", "inputs": [
                {"const": bufnum}, {"const": chan}, {"const": rate}, {"const": looping},
                {"const": 0.0}, {"const": 0.0}, {"const": 0.0}
            ]},
            {"kind": "Out", "inputs": [{"const": out_bus}, {"ugen": 0}]}
        ]
    }))
}

/// The whole `PlayBuf` signature, for the tests that exercise the cue point
/// and the done action.
#[allow(clippy::too_many_arguments)]
fn playbuf_full(
    bufnum: f32,
    rate: f32,
    looping: f32,
    trigger: f32,
    start_pos: f32,
    done_action: f32,
    out_bus: f32,
) -> UGenSynth {
    spec_synth(json!({
        "name": "player",
        "ugens": [
            {"kind": "PlayBuf", "inputs": [
                {"const": bufnum}, {"const": 0.0}, {"const": rate},
                {"const": looping}, {"const": trigger}, {"const": start_pos},
                {"const": done_action}
            ]},
            {"kind": "Out", "inputs": [{"const": out_bus}, {"ugen": 0}]}
        ]
    }))
}

fn spec_synth(spec: serde_json::Value) -> UGenSynth {
    let spec: SynthDefSpec = serde_json::from_value(spec).unwrap();
    UGenSynth::new(
        Arc::new(clausters::synthdef::compile(spec).unwrap()),
        SR,
        SEED_STRIDE,
    )
}

fn add_synth(id: i32, synth: UGenSynth) -> Cmd {
    Cmd::AddSynth {
        id,
        target: ROOT_NODE_ID,
        action: AddAction::Tail,
        synth: Box::new(synth),
        usage: Default::default(),
    }
}

/// Renders `blocks` blocks and returns the chosen interleaved channel.
fn render_channel(engine: &mut Engine, blocks: usize, channel: usize) -> Vec<f32> {
    let mut out = vec![0.0f32; BLOCK_SIZE * CHANNELS];
    let mut buf = Vec::with_capacity(blocks * BLOCK_SIZE);
    for _ in 0..blocks {
        engine.process_block(&mut out);
        buf.extend(out.iter().skip(channel).step_by(CHANNELS).copied());
    }
    buf
}

/// A mono buffer whose samples are a recognizable ramp `i / 1000`.
fn ramp_buffer(frames: usize) -> Arc<Buffer> {
    let data: Vec<f32> = (0..frames).map(|i| i as f32 / 1000.0).collect();
    Arc::new(Buffer::new(data, 1, frames, SR as f64))
}

// ---- engine + UGens ----

/// Played once, a buffer stops on its last frame and holds it, as scsynth's
/// `PlayBuf` does: what follows the end is the done action's business.
#[test]
fn playbuf_plays_a_buffer_once_then_holds_its_last_frame() {
    let frames = 100;
    let (mut engine, mut handle) = engine_pair(SR, CHANNELS);
    handle
        .send(Cmd::SetBuffer {
            index: 0,
            buffer: Some(ramp_buffer(frames)),
        })
        .ok()
        .unwrap();
    handle
        .send(add_synth(1000, playbuf_spec(0.0, 0.0, 1.0, 0.0, 0.0)))
        .ok()
        .unwrap();

    let left = render_channel(&mut engine, 4, 0); // 256 samples > 100 frames
    for (i, s) in left.iter().enumerate() {
        let expected = i.min(frames - 1) as f32 / 1000.0;
        assert_eq!(*s, expected, "sample {i}: rate-1 playback must be exact");
    }
}

#[test]
fn playbuf_loops_exactly() {
    let frames = 24;
    let (mut engine, mut handle) = engine_pair(SR, CHANNELS);
    handle
        .send(Cmd::SetBuffer {
            index: 3,
            buffer: Some(ramp_buffer(frames)),
        })
        .ok()
        .unwrap();
    handle
        .send(add_synth(1000, playbuf_spec(3.0, 0.0, 1.0, 1.0, 0.0)))
        .ok()
        .unwrap();

    let left = render_channel(&mut engine, 8, 0);
    for (i, s) in left.iter().enumerate() {
        assert_eq!(*s, (i % frames) as f32 / 1000.0, "sample {i}");
    }
}

#[test]
fn playbuf_reads_each_channel_of_an_interleaved_buffer() {
    // Stereo buffer: left = 0.25, right = -0.5 everywhere.
    let frames = 200;
    let data: Vec<f32> = (0..frames).flat_map(|_| [0.25, -0.5]).collect();
    let buffer = Arc::new(Buffer::new(data, 2, frames, SR as f64));

    let (mut engine, mut handle) = engine_pair(SR, CHANNELS);
    handle
        .send(Cmd::SetBuffer {
            index: 0,
            buffer: Some(buffer),
        })
        .ok()
        .unwrap();
    handle
        .send(add_synth(1000, playbuf_spec(0.0, 0.0, 1.0, 0.0, 0.0)))
        .ok()
        .unwrap();
    handle
        .send(add_synth(1001, playbuf_spec(0.0, 1.0, 1.0, 0.0, 1.0)))
        .ok()
        .unwrap();

    let mut out = vec![0.0f32; BLOCK_SIZE * CHANNELS];
    engine.process_block(&mut out);
    assert!(out.chunks(2).all(|f| f == [0.25, -0.5]), "{:?}", &out[..4]);
}

#[test]
fn playbuf_with_no_buffer_is_silent() {
    let (mut engine, mut handle) = engine_pair(SR, CHANNELS);
    handle
        .send(add_synth(1000, playbuf_spec(7.0, 0.0, 1.0, 1.0, 0.0)))
        .ok()
        .unwrap();
    let left = render_channel(&mut engine, 4, 0);
    assert!(left.iter().all(|s| *s == 0.0));
}

/// The full `PlayBuf` signature: `start_pos` is where a pass begins, so a
/// player can be cued to a frame without the client sending a phase.
#[test]
fn playbuf_starts_at_its_start_pos() {
    let frames = 100;
    let (mut engine, mut handle) = engine_pair(SR, CHANNELS);
    handle
        .send(Cmd::SetBuffer {
            index: 0,
            buffer: Some(ramp_buffer(frames)),
        })
        .ok()
        .unwrap();
    handle
        .send(add_synth(
            1000,
            playbuf_full(0.0, 1.0, 0.0, 0.0, 40.0, 0.0, 0.0),
        ))
        .ok()
        .unwrap();

    let left = render_channel(&mut engine, 2, 0);
    for (i, s) in left.iter().enumerate() {
        let frame = (40 + i).min(frames - 1);
        let expected = frame as f32 / 1000.0;
        assert_eq!(*s, expected, "sample {i}: the pass began at frame 40");
    }
}

/// A rising `trigger` re-cues a player **mid-pass**, which is what makes one
/// node a re-usable voice instead of a one-use one.
#[test]
fn a_rising_trigger_recues_playbuf_to_its_start_pos() {
    let frames = 1000;
    let (mut engine, mut handle) = engine_pair(SR, CHANNELS);
    handle
        .send(Cmd::SetBuffer {
            index: 0,
            buffer: Some(ramp_buffer(frames)),
        })
        .ok()
        .unwrap();
    // The trigger is a control, so it can be raised between blocks; start_pos
    // is 10, and the pass is nowhere near the end when the trigger arrives.
    handle
        .send(add_synth(
            1000,
            spec_synth(json!({
                "name": "cued",
                "controls": [{"name": "trig", "default": 0.0}],
                "ugens": [
                    {"kind": "PlayBuf", "inputs": [
                        {"const": 0.0}, {"const": 0.0}, {"const": 1.0},
                        {"const": 0.0}, {"control": 0}, {"const": 10.0},
                        {"const": 0.0}
                    ]},
                    {"kind": "Out", "inputs": [{"const": 0.0}, {"ugen": 0}]}
                ]
            })),
        ))
        .ok()
        .unwrap();

    let first = render_channel(&mut engine, 1, 0);
    assert_eq!(first[0], 0.010, "the pass began at start_pos");
    assert_eq!(first[BLOCK_SIZE - 1], (10 + BLOCK_SIZE - 1) as f32 / 1000.0);

    handle
        .send(Cmd::SetControl {
            id: 1000,
            index: 0,
            value: 1.0,
        })
        .ok()
        .unwrap();
    let second = render_channel(&mut engine, 1, 0);
    assert_eq!(
        second[0], 0.010,
        "the rising trigger cued the player back to frame 10"
    );
}

/// A non-looping player that reaches the end fires its done action, so a
/// one-shot leaves the tree by itself -- and a **looping** one never does.
#[test]
fn a_one_shot_player_frees_itself_and_a_looping_one_does_not() {
    let frames = 32; // half a block: the pass ends inside the first block
    let (mut engine, mut handle) = engine_pair(SR, CHANNELS);
    handle
        .send(Cmd::SetBuffer {
            index: 0,
            buffer: Some(ramp_buffer(frames)),
        })
        .ok()
        .unwrap();
    handle
        .send(add_synth(
            60,
            playbuf_full(0.0, 1.0, 0.0, 0.0, 0.0, 2.0, 0.0),
        ))
        .ok()
        .unwrap();
    handle
        .send(add_synth(
            61,
            playbuf_full(0.0, 1.0, 1.0, 0.0, 0.0, 2.0, 1.0),
        ))
        .ok()
        .unwrap();

    // One block finishes the one-shot; the next observes the published count.
    render_channel(&mut engine, 2, 0);
    assert_eq!(
        handle
            .counters()
            .synths
            .load(std::sync::atomic::Ordering::Relaxed),
        1,
        "the one-shot freed itself; the looping player never finishes"
    );

    // And it kept playing: the looper is still filling its bus after the
    // one-shot is gone.
    let looped = render_channel(&mut engine, 1, 1);
    for (i, s) in looped.iter().enumerate() {
        // Three blocks have gone by; 192 is a whole number of passes over 32.
        assert_eq!(*s, (i % frames) as f32 / 1000.0, "sample {i} of the loop");
    }
}

#[test]
fn bufrd_interpolates_wraps_and_clamps() {
    let frames = 8;
    let bufrd = |phase: f32, looping: f32, out_bus: f32| {
        spec_synth(json!({
            "name": "rd",
            "ugens": [
                {"kind": "BufRd", "inputs": [
                    {"const": 0.0}, {"const": 0.0}, {"const": phase}, {"const": looping}
                ]},
                {"kind": "Out", "inputs": [{"const": out_bus}, {"ugen": 0}]}
            ]
        }))
    };
    let (mut engine, mut handle) = engine_pair(SR, CHANNELS);
    handle
        .send(Cmd::SetBuffer {
            index: 0,
            buffer: Some(ramp_buffer(frames)), // data[i] = i/1000
        })
        .ok()
        .unwrap();
    // Linear interpolation between frames 5 and 6.
    handle
        .send(add_synth(1000, bufrd(5.25, 0.0, 0.0)))
        .ok()
        .unwrap();
    // Out-of-range phase: wraps when looping (9.0 -> 1.0)...
    handle
        .send(add_synth(1001, bufrd(9.0, 1.0, 1.0)))
        .ok()
        .unwrap();
    let mut out = vec![0.0f32; BLOCK_SIZE * CHANNELS];
    engine.process_block(&mut out);
    assert_eq!(out[0], 5.25 / 1000.0);
    assert_eq!(out[1], 1.0 / 1000.0);

    // ...and clamps to the last frame when not looping.
    let (mut engine2, mut handle2) = engine_pair(SR, CHANNELS);
    handle2
        .send(Cmd::SetBuffer {
            index: 0,
            buffer: Some(ramp_buffer(frames)),
        })
        .ok()
        .unwrap();
    handle2
        .send(add_synth(1000, bufrd(100.0, 0.0, 0.0)))
        .ok()
        .unwrap();
    let mut out = vec![0.0f32; BLOCK_SIZE * CHANNELS];
    engine2.process_block(&mut out);
    assert_eq!(out[0], 7.0 / 1000.0);
}

#[test]
fn kr_buf_rate_scale_still_reports_the_hardware_ratio() {
    // The twin of `rates.rs::kr_samplerate_still_reports_the_engine_rate`, for
    // the other quantity that is a hardware fact rather than a time base: a
    // control-rate BufRateScale must report file_sr / engine_sr, not
    // file_sr / (engine_sr / BLOCK_SIZE). Getting this wrong is silent -- the
    // ratio comes back as the block size and a PlayBuf driven by it races
    // through its buffer in a few milliseconds.
    let (mut engine, mut handle) = engine_pair(SR, CHANNELS);
    handle
        .send(Cmd::SetBuffer {
            index: 0,
            buffer: Some(Arc::new(Buffer::new(vec![0.0; 100], 1, 100, 24_000.0))),
        })
        .ok()
        .unwrap();
    handle
        .send(add_synth(
            1000,
            spec_synth(json!({
                "name": "scale_kr",
                "ugens": [
                    {"kind": "BufRateScale", "rate": "kr", "inputs": [{"const": 0.0}]},
                    {"kind": "Out", "inputs": [{"const": 0.0}, {"ugen": 0}]}
                ]
            })),
        ))
        .ok()
        .unwrap();
    let mut out = vec![0.0f32; BLOCK_SIZE * CHANNELS];
    engine.process_block(&mut out);
    assert_eq!(
        out[0], 0.5,
        "BufRateScale.kr = 24000/48000, not the block size"
    );
}

#[test]
fn buf_info_ugens_report_shape_and_rate_scale() {
    // A 24 kHz, 100-frame mono buffer played on a 48 kHz server: BufRateScale
    // must report 0.5 (file_sr / server_sr) so PlayBuf can correct the pitch.
    let (mut engine, mut handle) = engine_pair(SR, CHANNELS);
    let data: Vec<f32> = vec![0.0; 100];
    handle
        .send(Cmd::SetBuffer {
            index: 0,
            buffer: Some(Arc::new(Buffer::new(data, 1, 100, 24_000.0))),
        })
        .ok()
        .unwrap();

    let info = |kind: &str, out_bus: f32| {
        spec_synth(json!({
            "name": "info",
            "ugens": [
                {"kind": kind, "inputs": [{"const": 0.0}]},
                {"kind": "Out", "inputs": [{"const": out_bus}, {"ugen": 0}]}
            ]
        }))
    };
    for (i, kind) in ["BufRateScale", "BufSampleRate", "BufFrames", "BufDur"]
        .iter()
        .enumerate()
    {
        // Out bus 0 -> left channel, 1 -> right; reuse two channels twice.
        handle
            .send(add_synth(1000 + i as i32, info(kind, (i % 2) as f32)))
            .ok()
            .unwrap();
        if i % 2 == 1 {
            let mut out = vec![0.0f32; BLOCK_SIZE * CHANNELS];
            engine.process_block(&mut out);
            // i-1 went to bus 0, i to bus 1.
            let prev = out[0];
            let cur = out[1];
            match i {
                1 => {
                    assert_eq!(prev, 0.5, "BufRateScale = 24000/48000");
                    assert_eq!(cur, 24_000.0, "BufSampleRate");
                }
                3 => {
                    assert_eq!(prev, 100.0, "BufFrames");
                    assert_eq!(cur, 100.0 / 24_000.0, "BufDur = frames/file_sr");
                }
                _ => unreachable!(),
            }
            // Clear the nodes before the next pair so the buses are clean.
            handle
                .send(Cmd::FreeNode {
                    id: 1000 + i as i32 - 1,
                })
                .ok()
                .unwrap();
            handle
                .send(Cmd::FreeNode {
                    id: 1000 + i as i32,
                })
                .ok()
                .unwrap();
            render_channel(&mut engine, 1, 0);
        }
    }

    // BufChannels on a stereo buffer.
    handle
        .send(Cmd::SetBuffer {
            index: 1,
            buffer: Some(Arc::new(Buffer::new(vec![0.0; 8], 2, 4, 48_000.0))),
        })
        .ok()
        .unwrap();
    handle
        .send(add_synth(
            2000,
            spec_synth(json!({
                "name": "ch",
                "ugens": [
                    {"kind": "BufChannels", "inputs": [{"const": 1.0}]},
                    {"kind": "Out", "inputs": [{"const": 0.0}, {"ugen": 0}]}
                ]
            })),
        ))
        .ok()
        .unwrap();
    let mut out = vec![0.0f32; BLOCK_SIZE * CHANNELS];
    engine.process_block(&mut out);
    assert_eq!(out[0], 2.0, "BufChannels");
}

#[test]
fn replaced_buffer_leaves_through_the_garbage_fifo() {
    let (mut engine, mut handle) = engine_pair(SR, CHANNELS);
    handle
        .send(Cmd::SetBuffer {
            index: 0,
            buffer: Some(ramp_buffer(10)),
        })
        .ok()
        .unwrap();
    render_channel(&mut engine, 1, 0);
    assert_eq!(
        handle.collect_garbage(),
        0,
        "first install replaces nothing"
    );

    handle
        .send(Cmd::SetBuffer {
            index: 0,
            buffer: Some(ramp_buffer(20)),
        })
        .ok()
        .unwrap();
    handle
        .send(Cmd::SetBuffer {
            index: 0,
            buffer: None,
        })
        .ok()
        .unwrap();
    render_channel(&mut engine, 1, 0);
    assert_eq!(handle.collect_garbage(), 2, "replace + free ship both out");
}

// ---- The write half: /buffer_set and /buffer_setRange ----

/// Bulk samples ride as one little-endian f32 blob (docs/schemas.md).
fn blob(values: &[f32]) -> OscType {
    OscType::Blob(values.iter().flat_map(|v| v.to_le_bytes()).collect())
}

/// The parse takes a mirror pool; these tests build a one-slot one.
fn mirror_of(buffer: Arc<Buffer>) -> clausters::dsp::buffer::BufferPool {
    vec![Some(buffer)]
}

fn parse_set(
    addr: &str,
    args: Vec<OscType>,
    mirror: &clausters::dsp::buffer::BufferPool,
) -> Result<NrtJob, String> {
    clausters::osc::translate::parse_buffer_msg(addr, &args, mirror, SR as f64).map(|(_, job)| job)
}

/// The refusal a malformed or out-of-bounds write parses into. (`NrtJob` is
/// not `Debug`, so the `Ok` side cannot be unwrapped away.)
fn set_error(
    addr: &str,
    args: Vec<OscType>,
    mirror: &clausters::dsp::buffer::BufferPool,
) -> String {
    match parse_set(addr, args, mirror) {
        Err(e) => e,
        Ok(_) => panic!("{addr} should have been refused"),
    }
}

/// An optional argument of the wrong type is refused, not read as its
/// default: a channel count sent as a string is a mistake the client should
/// hear about, and a buffer of one channel is not what it asked for.
#[test]
fn a_wrong_optional_argument_is_refused_by_its_number() {
    let empty: clausters::dsp::buffer::BufferPool = vec![None];
    let err = set_error(
        "/buffer_alloc",
        vec![
            OscType::Int(0),
            OscType::Int(64),
            OscType::String("2".into()),
        ],
        &empty,
    );
    assert_eq!(err, "expected an integer as argument 3, got a string");
}

#[test]
fn set_writes_runs_in_place_keeping_the_shape() {
    let mirror = mirror_of(Arc::new(Buffer::zeroed(8, 2, 44_100.0)));
    let job = parse_set(
        "/buffer_setRange",
        vec![
            OscType::Int(0),
            OscType::Int(4),
            blob(&[1.0, 2.0, 3.0]),
            // A second run in the same message, to prove they pack.
            OscType::Int(12),
            blob(&[9.0]),
        ],
        &mirror,
    )
    .expect("a well-formed setRange parses");

    let written = wrote_in_place(run_nrt(job), &mirror);
    assert_eq!(
        (written.frames(), written.channels()),
        (8, 2),
        "a write keeps the buffer's shape"
    );
    assert_eq!(
        written.sample_rate(),
        44_100.0,
        "and its sample rate: a write is not a re-allocation"
    );
    let mut expected = [0.0f32; 16];
    expected[4..7].copy_from_slice(&[1.0, 2.0, 3.0]);
    expected[12] = 9.0;
    assert_eq!(written.to_vec(), expected);
}

#[test]
fn set_writes_single_samples_by_flat_index() {
    let mirror = mirror_of(Arc::new(Buffer::zeroed(4, 2, SR as f64)));
    let job = parse_set(
        "/buffer_set",
        vec![
            OscType::Int(0),
            OscType::Int(1),
            OscType::Float(0.25),
            OscType::Int(6),
            OscType::Float(-0.5),
        ],
        &mirror,
    )
    .expect("a well-formed set parses");

    let written = wrote_in_place(run_nrt(job), &mirror);
    let mut expected = [0.0f32; 8];
    expected[1] = 0.25;
    expected[6] = -0.5;
    assert_eq!(
        written.to_vec(),
        &expected[..],
        "indices are flat across channels, as the reads are"
    );
}

/// **One channel of an interleaved buffer**, which no flat run can name: the
/// positions are frames of that channel, the samples land `channels` apart, and
/// the other channel is untouched.
#[test]
fn set_range_channel_writes_one_channel_and_leaves_the_other_alone() {
    let mirror = mirror_of(Arc::new(Buffer::new(
        vec![-1.0; 8], // both channels held, so an overwrite is visible
        2,
        4,
        SR as f64,
    )));
    let job = parse_set(
        "/buffer_setRangeChannel",
        vec![
            OscType::Int(0),
            OscType::Int(1), // the right channel
            OscType::Int(1), // from its second frame
            blob(&[1.0, 2.0, 3.0]),
        ],
        &mirror,
    )
    .expect("a well-formed setRangeChannel parses");

    // The span it reports is in **frames**, and a channel write is strided:
    // frames 1..4 of one channel are flat indices 3, 5 and 7, and what a
    // summary over the take has to refresh is the frames they fall in.
    let action = run_nrt(job);
    assert!(
        matches!(
            action,
            Ok(NrtAction::Wrote {
                start: 1,
                frames: 3
            })
        ),
        "a strided write reports the frames it covered, got {action:?}"
    );
    let written = mirror[0].clone().expect("the buffer is still there");
    assert_eq!(
        (written.frames(), written.channels()),
        (4, 2),
        "a channel write keeps the buffer's shape like every other write"
    );
    assert_eq!(
        written.to_vec(),
        &[-1.0, -1.0, -1.0, 1.0, -1.0, 2.0, -1.0, 3.0][..],
        "frames 1..4 of channel 1, strided; channel 0 as it was"
    );
}

/// The single-sample form of the same addressing.
#[test]
fn set_channel_writes_single_frames_of_one_channel() {
    let mirror = mirror_of(Arc::new(Buffer::zeroed(4, 2, SR as f64)));
    let job = parse_set(
        "/buffer_setChannel",
        vec![
            OscType::Int(0),
            OscType::Int(0),
            OscType::Int(0),
            OscType::Float(0.25),
            OscType::Int(3),
            OscType::Float(-0.5),
        ],
        &mirror,
    )
    .expect("a well-formed setChannel parses");

    let written = wrote_in_place(run_nrt(job), &mirror);
    let mut expected = [0.0f32; 8];
    expected[0] = 0.25; // frame 0, channel 0
    expected[6] = -0.5; // frame 3, channel 0
    assert_eq!(written.to_vec(), expected);
}

/// A channel the buffer does not have is a mistake worth hearing about -- the
/// same posture as a channel a *file* does not have on the reading side.
#[test]
fn a_channel_write_names_a_channel_the_buffer_has() {
    let mirror = mirror_of(Arc::new(Buffer::zeroed(4, 2, SR as f64)));
    let err = set_error(
        "/buffer_setRangeChannel",
        vec![
            OscType::Int(0),
            OscType::Int(2),
            OscType::Int(0),
            blob(&[1.0]),
        ],
        &mirror,
    );
    assert!(err.contains("no channel 2"), "unexpected message: {err}");

    // And the bound is the channel's own frames, reported in frames: a run of
    // three from frame 2 of a four-frame buffer is past its end even though
    // the flat index it starts at is well inside the samples.
    let err = set_error(
        "/buffer_setRangeChannel",
        vec![
            OscType::Int(0),
            OscType::Int(1),
            OscType::Int(2),
            blob(&[1.0, 2.0, 3.0]),
        ],
        &mirror,
    );
    assert!(
        err.contains("frame range 2..5") && err.contains("4 frames"),
        "the refusal speaks the unit the caller wrote in: {err}"
    );
}

#[test]
fn a_write_past_the_end_fails_rather_than_being_clamped() {
    let mirror = mirror_of(Arc::new(Buffer::zeroed(4, 1, SR as f64)));
    // The read side clamps; the write side must not, or the caller believes it
    // stored samples the server dropped.
    let err = set_error(
        "/buffer_setRange",
        vec![OscType::Int(0), OscType::Int(2), blob(&[1.0; 4])],
        &mirror,
    );
    assert!(err.contains("past the end"), "unexpected message: {err}");

    let err = set_error(
        "/buffer_set",
        vec![OscType::Int(0), OscType::Int(4), OscType::Float(1.0)],
        &mirror,
    );
    assert!(err.contains("past the end"), "unexpected message: {err}");
}

#[test]
fn a_malformed_write_is_refused_before_it_reaches_the_queue() {
    let mirror = mirror_of(Arc::new(Buffer::zeroed(8, 1, SR as f64)));
    // A blob that is not a whole number of f32s: a partial sample would be
    // worse than a refusal.
    let err = set_error(
        "/buffer_setRange",
        vec![
            OscType::Int(0),
            OscType::Int(0),
            OscType::Blob(vec![0, 1, 2]),
        ],
        &mirror,
    );
    assert!(err.contains("multiple of 4"), "unexpected message: {err}");

    // Float arguments are the single-sample form's shape, not this one's.
    set_error(
        "/buffer_setRange",
        vec![OscType::Int(0), OscType::Int(0), OscType::Float(1.0)],
        &mirror,
    );

    // An odd tail on the pair form.
    set_error(
        "/buffer_set",
        vec![OscType::Int(0), OscType::Int(1)],
        &mirror,
    );

    // No values at all.
    // A write with nothing to write is a mistake, not a no-op.
    set_error("/buffer_set", vec![OscType::Int(0)], &mirror);

    // A negative index.
    // Sample indices are non-negative.
    set_error(
        "/buffer_set",
        vec![OscType::Int(0), OscType::Int(-1), OscType::Float(1.0)],
        &mirror,
    );
}

#[test]
fn a_write_needs_an_allocated_buffer() {
    let empty: clausters::dsp::buffer::BufferPool = vec![None];
    let err = set_error(
        "/buffer_set",
        vec![OscType::Int(0), OscType::Int(0), OscType::Float(1.0)],
        &empty,
    );
    assert!(err.contains("no buffer allocated"), "unexpected: {err}");
}

// ---- NRT thread: WAV round trips ----

#[test]
fn nrt_allocates_zeroed_buffers() {
    let buffer = installed(run_nrt(NrtJob::Alloc {
        frames: 64,
        channels: 2,
        sample_rate: 44_100.0,
    }));
    assert_eq!((buffer.frames(), buffer.channels()), (64, 2));
    assert_eq!(buffer.sample_rate(), 44_100.0);
    assert!(buffer.to_vec().iter().all(|s| *s == 0.0));
}

#[test]
fn wav_write_then_alloc_read_round_trips_float_exactly() {
    let path = tmp_wav("roundtrip");
    let frames = 300;
    let data: Vec<f32> = (0..frames * 2).map(|i| (i as f32).sin() * 0.5).collect();
    let original = Arc::new(Buffer::new(data, 2, frames, 22_050.0));

    let outcome = run_nrt(NrtJob::Write {
        container: clausters::dsp::pcm::Container::Wav,
        path: path.clone(),
        sample_format: "float".into(),
        buf_start: 0,
        num_frames: -1,
        buffer: Arc::clone(&original),
    });
    assert!(matches!(outcome, Ok(NrtAction::None)), "{outcome:?}");

    let read = installed(run_nrt(NrtJob::AllocRead {
        path: path.clone(),
        file_start: 0,
        num_frames: 0,
        channels: Vec::new(),
    }));
    assert_eq!(read.frames(), frames);
    assert_eq!(read.channels(), 2);
    assert_eq!(read.sample_rate(), 22_050.0);
    assert_eq!(
        read.to_vec(),
        original.to_vec(),
        "float WAV must be lossless"
    );
    std::fs::remove_file(&path).ok();
}

#[test]
fn a_page_encodes_the_int_bytes_a_native_write_writes() {
    // 0.1 scales to 3276.8 at 16 bits and to 838860.8125 at 24: a rounding
    // and a truncating quantizer part there. 1.0 is one past the largest.
    let data = vec![0.1f32, -0.1, 1.0, -1.0, 0.25, 0.0];
    for (format, pinned) in [
        ("int16", vec![3277i32, -3277, 32767, -32768, 8192, 0]),
        (
            "int24",
            vec![838861, -838861, 8388607, -8388608, 2097152, 0],
        ),
    ] {
        let path = tmp_wav(&format!("quantize-{format}"));
        run_nrt(NrtJob::Write {
            container: clausters::dsp::pcm::Container::Wav,
            path: path.clone(),
            sample_format: format.into(),
            buf_start: 0,
            num_frames: -1,
            buffer: Arc::new(Buffer::new(data.clone(), 1, data.len(), 48_000.0)),
        })
        .unwrap();
        let file = std::fs::read(&path).unwrap();
        std::fs::remove_file(&path).ok();

        let page = encode_wav_frames(&data, format).unwrap();
        assert!(file.ends_with(&page), "{format}: the page's bytes differ");
        let width = page.len() / data.len();
        let read: Vec<i32> = page
            .chunks(width)
            .map(|b| {
                let mut w = [0u8; 4];
                w[4 - width..].copy_from_slice(b);
                i32::from_le_bytes(w) >> (8 * (4 - width))
            })
            .collect();
        assert_eq!(read, pinned, "{format}");
    }
}

#[test]
fn alloc_read_slices_the_file() {
    let path = tmp_wav("slice");
    let data: Vec<f32> = (0..100).map(|i| i as f32 / 1000.0).collect();
    run_nrt(NrtJob::Write {
        container: clausters::dsp::pcm::Container::Wav,
        path: path.clone(),
        sample_format: "float".into(),
        buf_start: 0,
        num_frames: -1,
        buffer: Arc::new(Buffer::new(data, 1, 100, 48_000.0)),
    })
    .unwrap();

    let read = installed(run_nrt(NrtJob::AllocRead {
        path: path.clone(),
        file_start: 10,
        num_frames: 5,
        channels: Vec::new(),
    }));
    assert_eq!(read.frames(), 5);
    let expected: Vec<f32> = (10..15).map(|i| i as f32 / 1000.0).collect();
    assert_eq!(read.to_vec(), expected);
    std::fs::remove_file(&path).ok();
}

#[test]
fn read_overlays_a_file_keeping_the_buffer_shape() {
    let path = tmp_wav("overlay");
    let data: Vec<f32> = vec![0.5; 10];
    run_nrt(NrtJob::Write {
        container: clausters::dsp::pcm::Container::Wav,
        path: path.clone(),
        sample_format: "float".into(),
        buf_start: 0,
        num_frames: -1,
        buffer: Arc::new(Buffer::new(data, 1, 10, 48_000.0)),
    })
    .unwrap();

    let read = installed(run_nrt(NrtJob::Read {
        path: path.clone(),
        file_start: 0,
        num_frames: -1,
        buf_start: 5,
        current: Arc::new(Buffer::zeroed(20, 1, 48_000.0)),
        channels: Vec::new(),
    }));
    assert_eq!(read.frames(), 20, "/buffer_read keeps the buffer's shape");
    for (i, s) in read.to_vec().iter().enumerate() {
        let expected = if (5..15).contains(&i) { 0.5 } else { 0.0 };
        assert_eq!(*s, expected, "frame {i}");
    }
    std::fs::remove_file(&path).ok();
}

#[test]
fn read_rejects_channel_mismatch_and_missing_files() {
    let path = tmp_wav("mismatch");
    run_nrt(NrtJob::Write {
        container: clausters::dsp::pcm::Container::Wav,
        path: path.clone(),
        sample_format: "float".into(),
        buf_start: 0,
        num_frames: -1,
        buffer: Arc::new(Buffer::zeroed(10, 2, 48_000.0)),
    })
    .unwrap();
    let err = run_nrt(NrtJob::Read {
        path: path.clone(),
        file_start: 0,
        num_frames: -1,
        buf_start: 0,
        current: Arc::new(Buffer::zeroed(10, 1, 48_000.0)),
        channels: Vec::new(),
    })
    .unwrap_err();
    assert!(err.contains("channel count mismatch"), "{err}");
    std::fs::remove_file(&path).ok();

    let err = run_nrt(NrtJob::AllocRead {
        path: "/nonexistent/clausters.wav".into(),
        file_start: 0,
        num_frames: 0,
        channels: Vec::new(),
    })
    .unwrap_err();
    assert!(err.contains("/nonexistent/clausters.wav"), "{err}");
}

#[test]
fn int16_write_quantizes_to_the_expected_grid() {
    let path = tmp_wav("int16");
    let original = Arc::new(Buffer::new(vec![0.5, -1.0, 1.0, 0.0], 1, 4, 48_000.0));
    run_nrt(NrtJob::Write {
        container: clausters::dsp::pcm::Container::Wav,
        path: path.clone(),
        sample_format: "int16".into(),
        buf_start: 0,
        num_frames: -1,
        buffer: original,
    })
    .unwrap();
    let read = installed(run_nrt(NrtJob::AllocRead {
        path: path.clone(),
        file_start: 0,
        num_frames: 0,
        channels: Vec::new(),
    }));
    // Written and read by one scale: only 1.0, one past the largest integer,
    // is not itself.
    let expected = [0.5, -1.0, 32767.0 / 32768.0, 0.0];
    assert_eq!(read.to_vec(), expected);
    std::fs::remove_file(&path).ok();
}

/// A `DiskOut` writes a channel per input into one file, each on its own and
/// all of one length.
#[test]
fn a_disk_out_of_two_signals_writes_one_stereo_file() {
    let path = tmp_path("diskio-stereo", "wav");
    let (mut engine, mut handle) = engine_pair(SR, CHANNELS);
    let recorder = spec_synth(json!({
        "name": "rec",
        "ugens": [
            {"kind": "DiskOut", "inputs": [{"const": 0.25}, {"const": -0.5}],
             "path": path, "format": "float"}
        ]
    }));
    handle.send(add_synth(1000, recorder)).ok().unwrap();
    render_channel(&mut engine, 10, 0);
    handle.send(Cmd::FreeNode { id: 1000 }).ok().unwrap();
    let deadline = std::time::Instant::now() + NRT_DEADLINE;
    while handle.collect_garbage() == 0 {
        render_channel(&mut engine, 1, 0);
        assert!(std::time::Instant::now() < deadline, "recorder never freed");
    }
    let read = installed(run_nrt(NrtJob::AllocRead {
        path: path.clone(),
        file_start: 0,
        num_frames: 0,
        channels: Vec::new(),
    }));
    assert_eq!(read.channels(), 2);
    assert!(read.frames() >= 10 * BLOCK_SIZE, "{}", read.frames());
    assert!(
        read.to_vec()
            .as_chunks::<2>()
            .0
            .iter()
            .all(|f| *f == [0.25, -0.5])
    );
    std::fs::remove_file(&path).ok();
}

#[test]
fn diskout_records_then_diskin_streams_it_back() {
    // End-to-end streaming I/O: play a buffer into DiskOut (a float WAV on
    // disk), then stream that file back through DiskIn and check the samples.
    // The signal `(i+1)/1000` starts non-zero, so DiskIn output is
    // distinguishable from underrun silence.
    let path = tmp_path("diskio", "wav");
    let frames = 300;
    let signal: Vec<f32> = (0..frames).map(|i| (i + 1) as f32 / 1000.0).collect();

    let (mut engine, mut handle) = engine_pair(SR, CHANNELS);
    handle
        .send(Cmd::SetBuffer {
            index: 0,
            buffer: Some(Arc::new(Buffer::new(signal.clone(), 1, frames, SR as f64))),
        })
        .ok()
        .unwrap();

    // PlayBuf (rate 1, no loop) -> DiskOut(float). No Out: the synth is silent
    // on the buses, it only records.
    let recorder = spec_synth(json!({
        "name": "rec",
        "ugens": [
            {"kind": "PlayBuf", "inputs": [
                {"const": 0.0}, {"const": 0.0}, {"const": 1.0}, {"const": 0.0},
                {"const": 0.0}, {"const": 0.0}, {"const": 0.0}
            ]},
            {"kind": "DiskOut", "inputs": [{"ugen": 0}], "path": path, "format": "float"}
        ]
    }));
    handle.send(add_synth(1000, recorder)).ok().unwrap();
    // Render enough blocks to push the whole buffer through the ring.
    let blocks = frames.div_ceil(BLOCK_SIZE) + 2;
    render_channel(&mut engine, blocks, 0);

    // Free the recorder; dropping its synth (on garbage collection) joins the
    // writer thread, which drains the ring and finalizes the WAV header.
    handle.send(Cmd::FreeNode { id: 1000 }).ok().unwrap();
    let deadline = std::time::Instant::now() + NRT_DEADLINE;
    while handle.collect_garbage() == 0 {
        render_channel(&mut engine, 1, 0);
        assert!(std::time::Instant::now() < deadline, "recorder never freed");
    }

    // Sanity: the file holds the signal (read it straight back).
    let read = installed(run_nrt(NrtJob::AllocRead {
        path: path.clone(),
        file_start: 0,
        num_frames: frames as i64,
        channels: Vec::new(),
    }));
    assert_eq!(read.frames(), frames);
    assert_eq!(read.to_vec(), signal, "DiskOut must write the signal");

    // Now stream the same file back through DiskIn -> Out(bus 0) and look for
    // the signal in the left channel. The disk thread fills the ring
    // asynchronously, so poll (with a tiny yield) until data arrives.
    let player = spec_synth(json!({
        "name": "play",
        "ugens": [
            {"kind": "DiskIn", "inputs": [{"const": 0.0}], "path": path},
            {"kind": "Out", "inputs": [{"const": 0.0}, {"ugen": 0}]}
        ]
    }));
    handle.send(add_synth(2000, player)).ok().unwrap();

    let mut collected: Vec<f32> = Vec::new();
    let deadline = std::time::Instant::now() + NRT_DEADLINE;
    let found = loop {
        collected.extend(render_channel(&mut engine, 1, 0));
        // The stream emits the file in order; find where signal[0] (0.001) is
        // followed by signal[1], signal[2], ... to confirm ordered streaming.
        if let Some(p) = collected
            .windows(8)
            .position(|w| (0..8).all(|k| (w[k] - signal[k]).abs() < 1e-9))
        {
            break Some(p);
        }
        if std::time::Instant::now() >= deadline {
            break None;
        }
        std::thread::sleep(Duration::from_millis(1));
    };
    let start = found.expect("DiskIn never produced the streamed signal");
    // Verify a longer ordered run from that point.
    for (k, expected) in signal.iter().enumerate().take(64) {
        assert_eq!(
            collected[start + k],
            *expected,
            "DiskIn frame {k} must stream in order"
        );
    }

    handle.send(Cmd::FreeNode { id: 2000 }).ok().unwrap();
    render_channel(&mut engine, 2, 0);
    while handle.collect_garbage() > 0 {}

    // **From a start frame**: the same file from frame 100 streams signal[100]
    // first, and nothing before it ever reaches the ring.
    let from = 100;
    let positioned = spec_synth(json!({
        "name": "from",
        "ugens": [
            {"kind": "DiskIn", "inputs": [{"const": 0.0}], "path": path, "start": from},
            {"kind": "Out", "inputs": [{"const": 0.0}, {"ugen": 0}]}
        ]
    }));
    handle.send(add_synth(3000, positioned)).ok().unwrap();
    let mut collected: Vec<f32> = Vec::new();
    let deadline = std::time::Instant::now() + NRT_DEADLINE;
    let first = loop {
        collected.extend(render_channel(&mut engine, 1, 0));
        if let Some(p) = collected.iter().position(|v| *v != 0.0) {
            break p;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "DiskIn from a start never produced anything"
        );
        std::thread::sleep(Duration::from_millis(1));
    };
    while collected.len() < first + 64 {
        collected.extend(render_channel(&mut engine, 1, 0));
    }
    for k in 0..64 {
        assert_eq!(
            collected[first + k],
            signal[from + k],
            "frame {k} after the start is the file's frame {}",
            from + k
        );
    }

    handle.send(Cmd::FreeNode { id: 3000 }).ok().unwrap();
    render_channel(&mut engine, 2, 0);
    while handle.collect_garbage() > 0 {}
    std::fs::remove_file(&path).ok();
}

#[test]
fn non_wav_extensions_decode_through_symphonia() {
    // Lossless float PCM written to a `.dat` file: `read_audio` routes it
    // through symphonia (not hound), which detects the container by content,
    // not the extension. Exercises the decode + interleave + slice path that
    // every compressed format (FLAC, OGG, MP3, ...) shares.
    let path = tmp_path("symphonia", "dat");
    let frames = 200;
    let data: Vec<f32> = (0..frames * 2)
        .map(|i| (i as f32 * 0.013).sin() * 0.5)
        .collect();
    let original = Arc::new(Buffer::new(data, 2, frames, 44_100.0));
    run_nrt(NrtJob::Write {
        container: clausters::dsp::pcm::Container::Wav,
        path: path.clone(),
        sample_format: "float".into(),
        buf_start: 0,
        num_frames: -1,
        buffer: Arc::clone(&original),
    })
    .unwrap();

    let read = installed(run_nrt(NrtJob::AllocRead {
        path: path.clone(),
        file_start: 0,
        num_frames: 0,
        channels: Vec::new(),
    }));
    assert_eq!((read.frames(), read.channels()), (frames, 2));
    assert_eq!(read.sample_rate(), 44_100.0);
    assert_eq!(
        read.to_vec(),
        original.to_vec(),
        "float PCM via symphonia must be lossless"
    );

    // The slice window (file_start / num_frames) applies on this path too.
    let sliced = installed(run_nrt(NrtJob::AllocRead {
        path: path.clone(),
        file_start: 10,
        num_frames: 5,
        channels: Vec::new(),
    }));
    assert_eq!(sliced.frames(), 5);
    assert_eq!(sliced.to_vec(), original.to_vec()[10 * 2..15 * 2].to_vec());
    std::fs::remove_file(&path).ok();
}

// ---- OSC round trip: /buffer_* against a live server, engine ticked manually ----

mod osc {
    use super::*;
    use std::net::UdpSocket;

    use clausters::osc::server::{OscServer, ServerInfo};
    use clausters::rosc::{OscMessage, OscPacket, OscType, decoder, encoder};

    #[test]
    fn buffer_lifecycle_over_osc() {
        let (mut engine, engine_handle) = engine_pair(SR, CHANNELS);
        let info = ServerInfo {
            nominal_sample_rate: SR as f64,
            actual_sample_rate: SR as f64,
        };
        let mut server = OscServer::bind(("127.0.0.1", 0), info, engine_handle).unwrap();
        let addr = server.local_addr().unwrap();
        let server_thread = std::thread::spawn(move || server.run());
        let client = UdpSocket::bind(("127.0.0.1", 0)).unwrap();
        client.set_read_timeout(Some(NRT_DEADLINE)).unwrap();

        let send = |addr_str: &str, args: Vec<OscType>| {
            let packet = OscPacket::Message(OscMessage {
                addr: addr_str.into(),
                args,
            });
            client
                .send_to(&encoder::encode(&packet).unwrap(), addr)
                .unwrap();
        };
        let recv_until = |want: &str| -> OscMessage {
            let mut buf = [0u8; 65536];
            for _ in 0..100 {
                let (len, _) = client.recv_from(&mut buf).expect("reply timed out");
                if let (_, OscPacket::Message(msg)) = decoder::decode_udp(&buf[..len]).unwrap()
                    && msg.addr == want
                {
                    return msg;
                }
            }
            panic!("never received {want}");
        };

        // A 50-frame mono WAV with a known ramp.
        let path = tmp_wav("osc");
        let data: Vec<f32> = (0..50).map(|i| i as f32 / 1000.0).collect();
        run_nrt(NrtJob::Write {
            container: clausters::dsp::pcm::Container::Wav,
            path: path.clone(),
            sample_format: "float".into(),
            buf_start: 0,
            num_frames: -1,
            buffer: Arc::new(Buffer::new(data.clone(), 1, 50, SR as f64)),
        })
        .unwrap();

        // /buffer_allocRead -> /done /buffer_allocRead 0, then /buffer_query -> /buffer_query.reply.
        send(
            "/buffer_allocRead",
            vec![OscType::Int(0), OscType::String(path.clone())],
        );
        let done = recv_until("/done");
        assert_eq!(done.args[0], OscType::String("/buffer_allocRead".into()));
        assert_eq!(done.args[1], OscType::Int(0));

        send("/buffer_query", vec![OscType::Int(0)]);
        let infos = recv_until("/buffer_query.reply");
        assert_eq!(
            infos.args,
            vec![
                OscType::Int(0),
                OscType::Int(50),
                OscType::Int(1),
                OscType::Float(SR),
            ]
        );

        // With no argument, /buffer_query lists the allocated buffers in the
        // same four-arg shape -- how a patcher discovers buffers it never
        // allocated itself (the pool outlives any one client).
        send("/buffer_query", vec![]);
        let listed = recv_until("/buffer_query.reply");
        assert_eq!(
            listed.args,
            vec![
                OscType::Int(0),
                OscType::Int(50),
                OscType::Int(1),
                OscType::Float(SR),
            ],
            "only the allocated slot is listed"
        );

        // Play it through a /def_send synth'd PlayBuf def, looping; the engine is
        // ticked from here, so the output is deterministic.
        let def = json!({
            "name": "player",
            "ugens": [
                {"kind": "PlayBuf", "inputs": [
                    {"const": 0.0}, {"const": 0.0}, {"const": 1.0}, {"const": 1.0},
                    {"const": 0.0}, {"const": 0.0}, {"const": 0.0}
                ]},
                {"kind": "Out", "inputs": [{"const": 0.0}, {"ugen": 0}]}
            ]
        })
        .to_string();
        send(
            "/def_send",
            vec![
                OscType::String("synth".into()),
                OscType::Blob(def.into_bytes()),
            ],
        );
        recv_until("/done");
        send(
            "/synth_new",
            vec![
                OscType::String("player".into()),
                OscType::Int(1000),
                OscType::Int(0),
                OscType::Int(0),
            ],
        );
        // The /synth_new and the buffer install race our ticking: poll until the
        // loop comes through.
        let mut ok = false;
        for _ in 0..100 {
            let left = render_channel(&mut engine, 2, 0);
            ok = left.iter().enumerate().all(|(i, s)| *s == data[i % 50]);
            if ok && left[1] != 0.0 {
                break;
            }
        }
        assert!(ok, "looped playback must reproduce the file exactly");

        // /buffer_zero keeps the shape but silences the playback.
        send("/buffer_zero", vec![OscType::Int(0)]);
        let done = recv_until("/done");
        assert_eq!(done.args[0], OscType::String("/buffer_zero".into()));
        let mut silent = false;
        for _ in 0..100 {
            silent = render_channel(&mut engine, 2, 0).iter().all(|s| *s == 0.0);
            if silent {
                break;
            }
        }
        assert!(silent, "zeroed buffer must play silence");
        send("/buffer_query", vec![OscType::Int(0)]);
        let infos = recv_until("/buffer_query.reply");
        assert_eq!(
            infos.args[1],
            OscType::Int(50),
            "shape survives /buffer_zero"
        );

        // /buffer_free empties the slot: /buffer_query answers an absent record, which
        // is `frames = -1` (the shape of a buffer that is not there, told in
        // the record rather than as a /fail).
        send("/node_free", vec![OscType::Int(1000)]);
        send("/buffer_free", vec![OscType::Int(0)]);
        let done = recv_until("/done");
        assert_eq!(done.args[0], OscType::String("/buffer_free".into()));
        send("/buffer_query", vec![OscType::Int(0)]);
        let infos = recv_until("/buffer_query.reply");
        assert_eq!(infos.args[1], OscType::Int(-1), "absent buffer");
        // ...and the freed slot drops out of the listing form entirely.
        send("/buffer_query", vec![]);
        assert!(
            recv_until("/buffer_query.reply").args.is_empty(),
            "a freed buffer is not listed"
        );

        // Errors come back as /fail: unallocated read, bad index.
        send(
            "/buffer_read",
            vec![OscType::Int(0), OscType::String(path.clone())],
        );
        let fail = recv_until("/fail");
        assert_eq!(fail.args[0], OscType::String("/buffer_read".into()));
        send("/buffer_alloc", vec![OscType::Int(-1), OscType::Int(10)]);
        recv_until("/fail");

        // Keep ticking so freed nodes/buffers drain, then shut down.
        render_channel(&mut engine, 2, 0);
        send("/server_quit", vec![]);
        recv_until("/done");
        server_thread.join().unwrap().unwrap();
        std::fs::remove_file(&path).ok();
    }

    /// A batch of writes to one buffer, submitted before any of them completes.
    /// Each job's parse snapshots the buffer from the network-side mirror, and
    /// the mirror is behind until results are drained -- so without the queue
    /// chaining them every chunk would rebuild the *pre-batch* contents and the
    /// last one installed would erase the rest. This is the shape a client's
    /// chunked `set_samples` sends, so it is the regression that matters most.
    #[test]
    fn a_batch_of_writes_does_not_erase_itself() {
        // The engine is never ticked here: this is about what the queue
        // installs, which the mirror answers for.
        let (_engine, engine_handle) = engine_pair(SR, CHANNELS);
        let info = ServerInfo {
            nominal_sample_rate: SR as f64,
            actual_sample_rate: SR as f64,
        };
        let mut server = OscServer::bind(("127.0.0.1", 0), info, engine_handle).unwrap();
        let addr = server.local_addr().unwrap();
        let server_thread = std::thread::spawn(move || server.run());
        let client = UdpSocket::bind(("127.0.0.1", 0)).unwrap();
        client.set_read_timeout(Some(NRT_DEADLINE)).unwrap();

        let send = |addr_str: &str, args: Vec<OscType>| {
            let packet = OscPacket::Message(OscMessage {
                addr: addr_str.into(),
                args,
            });
            client
                .send_to(&encoder::encode(&packet).unwrap(), addr)
                .unwrap();
        };
        let recv_until = |want: &str| -> OscMessage {
            let mut buf = [0u8; 65536];
            for _ in 0..200 {
                let (len, _) = client.recv_from(&mut buf).expect("reply timed out");
                if let (_, OscPacket::Message(msg)) = decoder::decode_udp(&buf[..len]).unwrap()
                    && msg.addr == want
                {
                    return msg;
                }
            }
            panic!("never received {want}");
        };

        send("/buffer_alloc", vec![OscType::Int(1), OscType::Int(9)]);
        recv_until("/done");

        // Three writes fired back to back, no barrier between them, each on a
        // different third of the buffer.
        for (i, run) in [[1.0f32, 2.0, 3.0], [4.0, 5.0, 6.0], [7.0, 8.0, 9.0]]
            .iter()
            .enumerate()
        {
            send(
                "/buffer_setRange",
                vec![OscType::Int(1), OscType::Int(i as i32 * 3), blob(run)],
            );
        }
        // One barrier for the batch, the way a chunked client write closes.
        send("/server_sync", vec![OscType::Int(1)]);
        recv_until("/server_sync.reply");

        send(
            "/buffer_getRange",
            vec![OscType::Int(1), OscType::Int(0), OscType::Int(9)],
        );
        let read = recv_until("/buffer_getRange.reply");
        assert_eq!(
            read.args[2],
            blob(&[1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0]),
            "every chunk of the batch survived"
        );

        send("/server_quit", vec![]);
        recv_until("/done");
        server_thread.join().unwrap().unwrap();
    }

    /// The read -> edit -> write cycle an editor view needs. What a
    /// client writes with `/buffer_set`/`/buffer_setRange` is exactly what
    /// `/buffer_getRange` reads back, and the engine plays the edited samples.
    #[test]
    fn written_samples_read_back_and_sound() {
        let (mut engine, engine_handle) = engine_pair(SR, CHANNELS);
        let info = ServerInfo {
            nominal_sample_rate: SR as f64,
            actual_sample_rate: SR as f64,
        };
        let mut server = OscServer::bind(("127.0.0.1", 0), info, engine_handle).unwrap();
        let addr = server.local_addr().unwrap();
        let server_thread = std::thread::spawn(move || server.run());
        let client = UdpSocket::bind(("127.0.0.1", 0)).unwrap();
        client.set_read_timeout(Some(NRT_DEADLINE)).unwrap();

        let send = |addr_str: &str, args: Vec<OscType>| {
            let packet = OscPacket::Message(OscMessage {
                addr: addr_str.into(),
                args,
            });
            client
                .send_to(&encoder::encode(&packet).unwrap(), addr)
                .unwrap();
        };
        let recv_until = |want: &str| -> OscMessage {
            let mut buf = [0u8; 65536];
            for _ in 0..100 {
                let (len, _) = client.recv_from(&mut buf).expect("reply timed out");
                if let (_, OscPacket::Message(msg)) = decoder::decode_udp(&buf[..len]).unwrap()
                    && msg.addr == want
                {
                    return msg;
                }
            }
            panic!("never received {want}");
        };

        // A write reads the shape from the mirror, so the alloc has to have
        // completed: the /done is that barrier.
        send("/buffer_alloc", vec![OscType::Int(2), OscType::Int(8)]);
        assert_eq!(
            recv_until("/done").args[0],
            OscType::String("/buffer_alloc".into())
        );

        // Two runs in one message, plus two single samples.
        send(
            "/buffer_setRange",
            vec![
                OscType::Int(2),
                OscType::Int(0),
                blob(&[0.1, 0.2, 0.3]),
                OscType::Int(6),
                blob(&[0.7, 0.8]),
            ],
        );
        assert_eq!(
            recv_until("/done").args[0],
            OscType::String("/buffer_setRange".into())
        );
        send(
            "/buffer_set",
            vec![
                OscType::Int(2),
                OscType::Int(4),
                OscType::Float(0.5),
                OscType::Int(5),
                OscType::Float(0.6),
            ],
        );
        assert_eq!(
            recv_until("/done").args[0],
            OscType::String("/buffer_set".into())
        );

        // The read half sees every write, and the untouched slot stayed zero.
        send(
            "/buffer_getRange",
            vec![OscType::Int(2), OscType::Int(0), OscType::Int(8)],
        );
        let read = recv_until("/buffer_getRange.reply");
        // The reply carries each range as one little-endian f32 blob.
        let values = match &read.args[2] {
            OscType::Blob(bytes) => bytes
                .as_chunks::<4>()
                .0
                .iter()
                .map(|b| f32::from_le_bytes(*b))
                .collect::<Vec<f32>>(),
            other => panic!("expected a blob, got {other:?}"),
        };
        assert_eq!(
            values,
            vec![0.1, 0.2, 0.3, 0.0, 0.5, 0.6, 0.7, 0.8],
            "what was written is what is read back"
        );

        // A write past the end is refused rather than clamped, and refusing it
        // leaves the buffer as it was.
        send(
            "/buffer_setRange",
            vec![OscType::Int(2), OscType::Int(7), blob(&[1.0; 4])],
        );
        assert_eq!(
            recv_until("/fail").args[0],
            OscType::String("/buffer_setRange".into())
        );
        send(
            "/buffer_getRange",
            vec![OscType::Int(2), OscType::Int(7), OscType::Int(1)],
        );
        assert_eq!(
            recv_until("/buffer_getRange.reply").args[2],
            blob(&[0.8]),
            "a refused write changes nothing"
        );

        // And the engine plays the edited buffer: the write reached the audio
        // side, not only the network-side mirror.
        let def = serde_json::to_string(&json!({
            "name": "player",
            "ugens": [
                {"kind": "PlayBuf", "inputs": [
                    {"const": 2.0}, {"const": 0.0}, {"const": 1.0}, {"const": 1.0},
                    {"const": 0.0}, {"const": 0.0}, {"const": 0.0}
                ]},
                {"kind": "Out", "inputs": [{"const": 0.0}, {"ugen": 0}]}
            ]
        }))
        .unwrap();
        send(
            "/def_send",
            vec![
                OscType::String("synth".into()),
                OscType::Blob(def.into_bytes()),
            ],
        );
        recv_until("/done");
        send(
            "/synth_new",
            vec![
                OscType::String("player".into()),
                OscType::Int(1000),
                OscType::Int(0),
                OscType::Int(0),
            ],
        );
        let expected = [0.1f32, 0.2, 0.3, 0.0, 0.5, 0.6, 0.7, 0.8];
        let mut heard = false;
        for _ in 0..100 {
            let left = render_channel(&mut engine, 2, 0);
            heard = left.iter().enumerate().all(|(i, s)| *s == expected[i % 8]);
            if heard && left[1] != 0.0 {
                break;
            }
        }
        assert!(heard, "the engine must play the written samples");

        send("/node_free", vec![OscType::Int(1000)]);
        render_channel(&mut engine, 2, 0);
        send("/server_quit", vec![]);
        recv_until("/done");
        server_thread.join().unwrap().unwrap();
    }

    /// A job that finishes in a millisecond is reported in a millisecond: the
    /// NRT thread wakes the command loop instead of letting the reply wait for
    /// the loop's next idle tick. Before the wake every async command -- an
    /// alloc, a read, a def compile, any `wait=True` -- cost the whole 100 ms
    /// interval whenever no other traffic happened to drain the pipes.
    #[test]
    fn a_finished_job_is_reported_without_waiting_for_the_idle_tick() {
        let (_engine, engine_handle) = engine_pair(SR, CHANNELS);
        let info = ServerInfo {
            nominal_sample_rate: SR as f64,
            actual_sample_rate: SR as f64,
        };
        let mut server = OscServer::bind(("127.0.0.1", 0), info, engine_handle).unwrap();
        let addr = server.local_addr().unwrap();
        let server_thread = std::thread::spawn(move || server.run());
        let client = UdpSocket::bind(("127.0.0.1", 0)).unwrap();
        client.set_read_timeout(Some(NRT_DEADLINE)).unwrap();

        let send = |addr_str: &str, args: Vec<OscType>| {
            let packet = OscPacket::Message(OscMessage {
                addr: addr_str.into(),
                args,
            });
            client
                .send_to(&encoder::encode(&packet).unwrap(), addr)
                .unwrap();
        };
        let recv_until = |want: &str| -> OscMessage {
            let mut buf = [0u8; 65536];
            for _ in 0..100 {
                let (len, _) = client.recv_from(&mut buf).expect("reply timed out");
                if let (_, OscPacket::Message(msg)) = decoder::decode_udp(&buf[..len]).unwrap()
                    && msg.addr == want
                {
                    return msg;
                }
            }
            panic!("never received {want}");
        };

        // Nothing else is talking to this server, which is the case the tick
        // used to hide behind: a small alloc, timed end to end.
        let start = std::time::Instant::now();
        send(
            "/buffer_alloc",
            vec![OscType::Int(0), OscType::Int(64), OscType::Int(1)],
        );
        let done = recv_until("/done");
        let elapsed = start.elapsed();
        assert_eq!(done.args[0], OscType::String("/buffer_alloc".into()));
        assert!(
            elapsed < std::time::Duration::from_millis(50),
            "the reply waited for the idle tick: {elapsed:?}"
        );

        send("/server_quit", vec![]);
        recv_until("/done");
        server_thread.join().unwrap().unwrap();
    }
}

/// **The milestone's own acceptance**: one synth records into a buffer while
/// another plays it, and what comes out is what went in -- one buffer, two
/// nodes, no copy between them.
#[test]
fn a_synth_records_into_a_buffer_while_another_plays_it() {
    let (mut engine, mut handle) = engine_pair(SR, CHANNELS);
    // 128 frames, mono: two blocks of samples, so the recording fills while
    // the reader is still inside the first pass.
    let buffer = Arc::new(Buffer::zeroed(BLOCK_SIZE * 2, 1, SR as f64));
    handle
        .send(Cmd::SetBuffer {
            index: 3,
            buffer: Some(Arc::clone(&buffer)),
        })
        .ok()
        .unwrap();

    // The recorder is added **first**, so it runs first in the block and the
    // player reads, in the same block, the frames it has just written. That
    // ordering is the node tree's own (depth-first, earlier nodes first) and is
    // the whole reason a shared buffer is worth having: no copy passes between
    // them, only the buffer.
    handle
        .send(add_synth(
            10,
            spec_synth(json!({
                "name": "recorder",
                "ugens": [
                    {"kind": "Line", "inputs": [
                        {"const": 1.0}, {"const": 1.0}, {"const": 100.0}, {"const": 0.0}
                    ]},
                    {"kind": "RecordBuf", "inputs": [
                        {"const": 3.0},   // bufnum
                        {"const": 0.0},   // chan
                        {"ugen": 0},      // in: a constant 1
                        {"const": 0.0},   // offset
                        {"const": 1.0},   // rec_level
                        {"const": 0.0},   // pre_level: overwrite
                        {"const": 1.0},   // run
                        {"const": 0.0},   // loop
                        {"const": 0.0},   // trigger
                        {"const": 0.0}    // done_action
                    ]}
                ]
            })),
        ))
        .ok()
        .unwrap();
    handle
        .send(add_synth(11, playbuf_spec(3.0, 0.0, 1.0, 0.0, 1.0)))
        .ok()
        .unwrap();

    let heard = render_channel(&mut engine, 3, 1);
    assert!(
        buffer
            .to_vec()
            .iter()
            .take(BLOCK_SIZE * 2)
            .all(|s| *s == 1.0),
        "the recorder filled the buffer it was given"
    );
    // Every frame the player read had been written that same block, so the
    // whole two passes are the recorded signal and not a single zero.
    assert!(
        heard[..BLOCK_SIZE * 2].iter().all(|s| *s == 1.0),
        "the player read samples the recorder wrote into the same buffer: {:?}",
        &heard[..4]
    );
}

/// **A recording says how far it has got.** The writers publish a frontier
/// once per block, and that number is the whole of what lets another process
/// draw a take as it fills -- the samples are already in memory it can map, and
/// what it cannot know is where the samples now ends.
#[test]
fn a_recorder_publishes_how_far_it_has_written() {
    use std::sync::atomic::{AtomicU64, Ordering};

    /// The directory row's stand-in: the server puts the segment behind this,
    /// and what the audio thread does either way is one relaxed max-store.
    struct Recorded(AtomicU64);

    impl clausters::dsp::buffer::Frontier for Recorded {
        fn raise(&self, frame: u64) {
            self.0.fetch_max(frame, Ordering::Relaxed);
        }
    }

    let (mut engine, mut handle) = engine_pair(SR, CHANNELS);
    let frontier = Arc::new(Recorded(AtomicU64::new(0)));
    let buffer = Arc::new(
        Buffer::zeroed(BLOCK_SIZE * 8, 1, SR as f64).with_frontier(Arc::clone(&frontier) as _),
    );
    handle
        .send(Cmd::SetBuffer {
            index: 4,
            buffer: Some(Arc::clone(&buffer)),
        })
        .ok()
        .unwrap();
    handle
        .send(add_synth(
            20,
            spec_synth(json!({
                "name": "recorder",
                "ugens": [
                    {"kind": "RecordBuf", "inputs": [
                        {"const": 4.0}, {"const": 0.0}, {"const": 0.5}, {"const": 0.0},
                        {"const": 1.0}, {"const": 0.0}, {"const": 1.0}, {"const": 0.0},
                        {"const": 0.0}, {"const": 0.0}
                    ]}
                ]
            })),
        ))
        .ok()
        .unwrap();

    // Nothing has been recorded before the first block runs.
    assert_eq!(frontier.0.load(Ordering::Relaxed), 0);
    render_channel(&mut engine, 1, 0);
    let after_one = frontier.0.load(Ordering::Relaxed);
    assert_eq!(
        after_one, BLOCK_SIZE as u64,
        "one block of recording is one block of samples"
    );
    render_channel(&mut engine, 3, 0);
    assert_eq!(
        frontier.0.load(Ordering::Relaxed),
        BLOCK_SIZE as u64 * 4,
        "and it keeps up with the recording"
    );
}

/// `RecordBuf`'s `pre_level` is what makes it a looper rather than a tape head:
/// a second pass over the same span **adds** to what is there.
#[test]
fn recording_twice_over_a_span_overdubs_it() {
    let recorder = |pre: f32, trigger: f32| {
        json!({
            "name": "overdub",
            "ugens": [
                {"kind": "RecordBuf", "inputs": [
                    {"const": 0.0}, {"const": 0.0}, {"const": 0.25},
                    {"const": 0.0}, {"const": 1.0}, {"const": pre},
                    {"const": 1.0}, {"const": 1.0}, {"const": trigger},
                    {"const": 0.0}
                ]}
            ]
        })
    };
    let (mut engine, mut handle) = engine_pair(SR, CHANNELS);
    let buffer = Arc::new(Buffer::zeroed(BLOCK_SIZE, 1, SR as f64));
    handle
        .send(Cmd::SetBuffer {
            index: 0,
            buffer: Some(Arc::clone(&buffer)),
        })
        .ok()
        .unwrap();
    handle
        .send(add_synth(20, spec_synth(recorder(1.0, 0.0))))
        .ok()
        .unwrap();

    // Two blocks over a one-block buffer, looping: every frame is written
    // twice, the second time onto the first.
    render_channel(&mut engine, 2, 0);
    let held = buffer.to_vec();
    assert!(
        held.iter().all(|s| (*s - 0.5).abs() < 1e-6),
        "two passes of 0.25 added: {:?}",
        &held[..4]
    );
}

/// A non-looping recorder **stops at the end** and reports its done action, so
/// a one-shot capture frees its own node.
#[test]
fn a_recording_that_fills_the_buffer_stops_and_is_done() {
    let (mut engine, mut handle) = engine_pair(SR, CHANNELS);
    let buffer = Arc::new(Buffer::zeroed(BLOCK_SIZE / 2, 1, SR as f64));
    handle
        .send(Cmd::SetBuffer {
            index: 0,
            buffer: Some(Arc::clone(&buffer)),
        })
        .ok()
        .unwrap();
    handle
        .send(add_synth(
            30,
            spec_synth(json!({
                "name": "oneshot",
                "ugens": [
                    {"kind": "RecordBuf", "inputs": [
                        {"const": 0.0}, {"const": 0.0}, {"const": 1.0},
                        {"const": 0.0}, {"const": 1.0}, {"const": 0.0},
                        {"const": 1.0}, {"const": 0.0}, {"const": 0.0},
                        {"const": 2.0}
                    ]}
                ]
            })),
        ))
        .ok()
        .unwrap();

    // One block is twice the buffer: it fills, stops, and the done action (2 =
    // free this synth) takes the node with it.
    render_channel(&mut engine, 2, 0);
    let held = buffer.to_vec();
    assert!(
        held.iter().all(|s| *s == 1.0),
        "every frame was written exactly once"
    );
    handle.send(Cmd::FreeNode { id: 30 }).ok().unwrap();
    render_channel(&mut engine, 1, 0);
    assert!(
        held.iter().all(|s| *s == 1.0),
        "and nothing wrote past the end afterwards"
    );
}

/// `BufWr` writes where its phase says and passes the signal through, which is
/// what lets a chain go on using what it just recorded.
#[test]
fn bufwr_writes_at_its_phase_and_passes_the_signal_on() {
    let (mut engine, mut handle) = engine_pair(SR, CHANNELS);
    let buffer = Arc::new(Buffer::zeroed(8, 1, SR as f64));
    handle
        .send(Cmd::SetBuffer {
            index: 0,
            buffer: Some(Arc::clone(&buffer)),
        })
        .ok()
        .unwrap();
    handle
        .send(add_synth(
            40,
            spec_synth(json!({
                "name": "writer",
                "ugens": [
                    {"kind": "BufWr", "inputs": [
                        {"const": 0.0},  // bufnum
                        {"const": 0.0},  // chan
                        {"const": 3.0},  // phase: frame 3, held
                        {"const": 0.0},  // loop
                        {"const": 0.75}  // in
                    ]},
                    {"kind": "Out", "inputs": [{"const": 0.0}, {"ugen": 0}]}
                ]
            })),
        ))
        .ok()
        .unwrap();

    let out = render_channel(&mut engine, 1, 0);
    let held = buffer.to_vec();
    assert_eq!(held[3], 0.75, "the frame the phase named");
    assert!(
        held.iter().enumerate().all(|(i, s)| i == 3 || *s == 0.0),
        "and no other: {held:?}"
    );
    assert!(
        out.iter().all(|s| (*s - 0.75).abs() < 1e-6),
        "the signal came out too"
    );
}

/// **A delay over a pool buffer**, the other half of the buffer delays: the same
/// circular-line arithmetic the private family uses, over samples somebody else
/// can also read.
#[test]
fn a_buffer_delay_places_an_impulse_on_an_exact_frame() {
    let frames = 16usize;
    let (mut engine, mut handle) = engine_pair(SR, CHANNELS);
    let buffer = Arc::new(Buffer::zeroed(1024, 1, SR as f64));
    handle
        .send(Cmd::SetBuffer {
            index: 0,
            buffer: Some(Arc::clone(&buffer)),
        })
        .ok()
        .unwrap();
    handle
        .send(add_synth(
            50,
            spec_synth(json!({
                "name": "bufdelay",
                "ugens": [
                    // Frequency 0: one impulse, then silence.
                    {"kind": "Impulse", "inputs": [{"const": 0.0}]},
                    {"kind": "BufDelayN", "inputs": [
                        {"const": 0.0},                      // bufnum
                        {"const": 0.0},                      // chan
                        {"ugen": 0},                         // signal
                        {"const": frames as f32 / SR}        // delaytime
                    ]},
                    {"kind": "Out", "inputs": [{"const": 0.0}, {"ugen": 1}]}
                ]
            })),
        ))
        .ok()
        .unwrap();

    let y = render_channel(&mut engine, 1, 0);
    let hit = y.iter().position(|v| *v != 0.0);
    assert_eq!(hit, Some(frames), "the impulse landed at {hit:?}");
    assert!((y[frames] - 1.0).abs() < 1e-6, "amplitude {}", y[frames]);
    // And the line is **in the buffer**, which is the whole difference from the
    // private family: what the delay is holding can be read, saved or played by
    // anything else.
    let held = buffer.to_vec();
    assert!(
        held.iter().any(|s| (*s - 1.0).abs() < 1e-6),
        "the impulse is in the buffer the line lives in"
    );
}

/// A `Buf*` delay with nowhere to write plays silence rather than guessing --
/// the same answer every other buffer UGen gives a missing buffer.
#[test]
fn a_buffer_delay_without_a_buffer_is_silent() {
    let (mut engine, mut handle) = engine_pair(SR, CHANNELS);
    handle
        .send(add_synth(
            60,
            spec_synth(json!({
                "name": "nowhere",
                "ugens": [
                    {"kind": "Impulse", "inputs": [{"const": 0.0}]},
                    {"kind": "BufDelayN", "inputs": [
                        {"const": 41.0}, {"const": 0.0}, {"ugen": 0}, {"const": 0.001}
                    ]},
                    {"kind": "Out", "inputs": [{"const": 0.0}, {"ugen": 1}]}
                ]
            })),
        ))
        .ok()
        .unwrap();
    let y = render_channel(&mut engine, 2, 0);
    assert!(y.iter().all(|s| *s == 0.0), "silence, not garbage");
}

/// `BufCombN` over a pool line decays the way the private one does: the
/// feedback path is the same code, and only the storage differs.
#[test]
fn a_buffer_comb_repeats_and_decays() {
    let frames = 32usize;
    let (mut engine, mut handle) = engine_pair(SR, CHANNELS);
    let buffer = Arc::new(Buffer::zeroed(1024, 1, SR as f64));
    handle
        .send(Cmd::SetBuffer {
            index: 0,
            buffer: Some(Arc::clone(&buffer)),
        })
        .ok()
        .unwrap();
    handle
        .send(add_synth(
            70,
            spec_synth(json!({
                "name": "bufcomb",
                "ugens": [
                    {"kind": "Impulse", "inputs": [{"const": 0.0}]},
                    {"kind": "BufCombN", "inputs": [
                        {"const": 0.0}, {"const": 0.0}, {"ugen": 0},
                        {"const": frames as f32 / SR},
                        {"const": 1.0}
                    ]},
                    {"kind": "Out", "inputs": [{"const": 0.0}, {"ugen": 1}]}
                ]
            })),
        ))
        .ok()
        .unwrap();

    // Two blocks: the second repeat lands past the first block's 64 frames.
    let y = render_channel(&mut engine, 2, 0);
    let (first, second) = (y[frames], y[frames * 2]);
    assert!(first > 0.9, "the first repeat is the impulse: {first}");
    assert!(
        second > 0.0 && second < first,
        "and the second is quieter: {second} vs {first}"
    );
}

/// **A write no longer erases what a recorder put there while it was queued.**
///
/// This is the defect the in-place write closes, and it only became reachable
/// when buffers became writable: a `RecordBuf` or a `BufWr` writes the
/// pool buffer from the audio thread, and a command that laid its samples into
/// a *copy* and installed it whole discarded everything recorded since the copy
/// was taken. Nothing warned; the samples were simply gone.
#[test]
fn a_write_leaves_what_a_recorder_wrote_while_it_was_queued() {
    let buffer = Arc::new(Buffer::zeroed(8, 1, SR as f64));
    let mirror = mirror_of(buffer.clone());
    // Parsed now: the job takes its view of the buffer here, which is exactly
    // where the old copy was snapshotted from.
    let job = parse_set(
        "/buffer_setRange",
        vec![OscType::Int(0), OscType::Int(0), blob(&[1.0, 2.0])],
        &mirror,
    )
    .expect("a well-formed setRange parses");

    // ...and the engine records into the far end of the same buffer while the
    // job sits in the queue, which is what a looper does every block.
    buffer.set_at(7, 0.75);

    let written = wrote_in_place(run_nrt(job), &mirror);
    assert_eq!(
        written.to_vec(),
        &[1.0, 2.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.75][..],
        "the command wrote its span and the recording survived it"
    );
}

#[test]
fn reading_from_bytes_matches_reading_from_the_path() {
    // The door a caller with no filesystem uses (a page reading through its
    // own APIs). It must be the *same* answer as the path door, sample for
    // sample: two decoders would make one file two takes across the two
    // clients, which is a divergence nothing on either side would name.
    for (label, ext, fmt) in [
        ("bytes-wav", "wav", "float"),
        ("bytes-wav16", "wav", "int16"),
        // No `wav` extension: probed by content, through symphonia.
        ("bytes-dat", "dat", "float"),
    ] {
        let path = tmp_path(label, ext);
        let frames = 300;
        let data: Vec<f32> = (0..frames * 2)
            .map(|i| (i as f32 * 0.017).sin() * 0.5)
            .collect();
        run_nrt(NrtJob::Write {
            container: clausters::dsp::pcm::Container::Wav,
            path: path.clone(),
            sample_format: fmt.into(),
            buf_start: 0,
            num_frames: -1,
            buffer: Arc::new(Buffer::new(data, 2, frames, 44_100.0)),
        })
        .unwrap();

        let from_path = clausters::server::nrt::read_audio(&path, 0, 0).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        let from_bytes = clausters::server::nrt::read_audio_bytes(bytes, ext, &path, 0, 0).unwrap();

        assert_eq!(
            (from_bytes.frames(), from_bytes.channels()),
            (from_path.frames(), from_path.channels()),
            "{label}: shape"
        );
        assert_eq!(
            from_bytes.sample_rate(),
            from_path.sample_rate(),
            "{label}: sample rate"
        );
        assert_eq!(from_bytes.to_vec(), from_path.to_vec(), "{label}: samples");
        std::fs::remove_file(&path).ok();
    }
}

#[test]
fn reading_a_span_from_bytes_matches_the_path_door() {
    // The slice arguments travel too: same start, same count, same samples.
    let path = tmp_path("bytes-span", "wav");
    let frames = 500;
    let data: Vec<f32> = (0..frames).map(|i| i as f32 / 1000.0).collect();
    run_nrt(NrtJob::Write {
        container: clausters::dsp::pcm::Container::Wav,
        path: path.clone(),
        sample_format: "float".into(),
        buf_start: 0,
        num_frames: -1,
        buffer: Arc::new(Buffer::new(data, 1, frames, 48_000.0)),
    })
    .unwrap();

    let from_path = clausters::server::nrt::read_audio(&path, 100, 64).unwrap();
    let bytes = std::fs::read(&path).unwrap();
    let from_bytes =
        clausters::server::nrt::read_audio_bytes(bytes, "wav", &path, 100, 64).unwrap();
    assert_eq!(from_bytes.frames(), 64);
    assert_eq!(from_bytes.to_vec(), from_path.to_vec());
    std::fs::remove_file(&path).ok();
}
