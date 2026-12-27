//! `FaustSynth` in the node tree. Gated behind the `faust`
//! feature: `cargo test --features faust --test faust_synth`.
//!
//! Engine-level tests drive the same command FIFO the network thread uses
//! and listen with signal asserts; the OSC test at the end covers the whole
//! `/def_send faust` -> `/synth_new` -> `/node_set` -> `/node_free` round trip with a manually
//! ticked engine.

#![cfg(feature = "faust")]

#[path = "common/signal.rs"]
mod signal;
#[cfg(feature = "synth")]
#[path = "common/sine.rs"]
mod sine;

use std::sync::Arc;
use std::time::Duration;

#[cfg(feature = "synth")]
use clausters::clausters_core::math::rng::SEED_STRIDE;
use clausters::faust::compiler::{CompilePayload, CompileRequest, CompilerThread};
use clausters::faust::synth::{FaustDef, FaustSynth};
use clausters::node::{AddAction, ROOT_NODE_ID, SynthNode};
use clausters::server::engine::{BLOCK_SIZE, Cmd, Engine, engine_pair};

const SR: f32 = 48_000.0;
const CHANNELS: usize = 2;
const COMPILE_DEADLINE: Duration = Duration::from_secs(10);

/// Sine with named controls, stdlib-free (SR baked to 48 kHz like the
/// engine's).
const SINE_SRC: &str = r#"
wrap(x) = x - floor(x);
freq = hslider("freq", 440.0, 20.0, 20000.0, 0.01);
amp = hslider("amp", 0.2, 0.0, 1.0, 0.001);
phasor = (+(freq/48000.0) : wrap) ~ _;
process = sin(6.283185307179586 * phasor) * amp;
"#;

/// 1-in/1-out gain stage: exercises the input-bus mapping.
const GAIN_SRC: &str = r#"process = _ * hslider("gain", 0.5, 0.0, 1.0, 0.001);"#;

fn compile_def(name: &str, src: &str) -> Arc<FaustDef> {
    let compiler = CompilerThread::spawn(None, clausters::server::meters::Meters::detached());
    compiler
        .submit(CompileRequest {
            name: name.into(),
            payload: CompilePayload::Source(src.into()),
            client: Some(clausters::osc::ClientId::Udp(
                "127.0.0.1:1".parse().unwrap(),
            )),
            cache: None,
        })
        .ok()
        .unwrap();
    let result = compiler
        .recv_result_timeout(COMPILE_DEADLINE)
        .expect("compilation must finish");
    Arc::new(result.outcome.expect("def must compile"))
}

/// Builds the instance on this (network-style) thread, with named controls
/// resolved exactly like `/synth_new` does.
fn add_faust(id: i32, def: &Arc<FaustDef>, controls: &[(&str, f32)]) -> Cmd {
    let mut synth = Box::new(
        FaustSynth::new(Arc::clone(def), SR, &clausters::dsp::buffer::empty_pool())
            .expect("instantiation"),
    );
    for (name, value) in controls {
        let index = def.control_index(name).expect("control must exist");
        synth.set_control(index, *value);
    }
    Cmd::AddSynth {
        id,
        target: ROOT_NODE_ID,
        action: AddAction::Tail,
        synth,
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

fn rms(buf: &[f32]) -> f32 {
    (buf.iter().map(|x| x * x).sum::<f32>() / buf.len() as f32).sqrt()
}

fn estimated_freq(buf: &[f32]) -> f32 {
    signal::zero_crossing_freq(buf, SR)
}

#[test]
fn probed_def_exposes_params_and_reserved_bus_controls() {
    let def = compile_def("fsine", SINE_SRC);
    assert_eq!(def.num_inputs, 0);
    assert_eq!(def.num_outputs, 1);
    let names: Vec<_> = def.params.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names.len(), 2);
    assert!(
        names.contains(&"freq") && names.contains(&"amp"),
        "{names:?}"
    );
    assert_eq!(def.control_index("out"), Some(def.params.len() as u32));
    assert_eq!(def.control_index("in"), Some(def.params.len() as u32 + 1));
    assert_eq!(def.control_index("nope"), None);
    let freq = &def.params[def.control_index("freq").unwrap() as usize];
    assert_eq!(freq.init, 440.0);
    assert_eq!((freq.min, freq.max), (20.0, 20_000.0));
}

/// **A slider's `[unit:...]` and `[scale:log]` are read**, from the label's
/// metadata libfaust declares on the widget's zone; a slider declaring
/// neither has no unit and a linear scale, and one widget's metadata is not
/// the next one's.
#[test]
fn a_slider_reads_its_unit_and_log_scale() {
    let def = compile_def(
        "fmeta",
        r#"import("stdfaust.lib");
freq = hslider("freq[unit:Hz][scale:log]", 440.0, 20.0, 20000.0, 0.01);
amp = hslider("amp", 0.2, 0.0, 1.0, 0.001);
process = os.osc(freq) * amp;"#,
    );
    let param = |name| &def.params[def.control_index(name).unwrap() as usize];
    let freq = param("freq");
    assert_eq!((freq.unit.as_deref(), freq.log), (Some("Hz"), true));
    let amp = param("amp");
    assert_eq!((amp.unit.as_deref(), amp.log), (None, false));
}

#[test]
fn soundfile_reads_a_server_buffer() {
    use clausters::dsp::buffer::{Buffer, empty_pool};

    // `soundfile("0", 1)` binds to server buffer 0. The primitive's outputs
    // are [length, sampleRate, channel0]; we route one of them to bus 0 per
    // def and read it back. A self-incrementing index streams the channel.
    let len_def = compile_def(
        "sflen",
        r#"process = (0, 0) : soundfile("0", 1) : (_, !, !);"#,
    );
    let sr_def = compile_def(
        "sfsr",
        r#"process = (0, 0) : soundfile("0", 1) : (!, _, !);"#,
    );
    let read_def = compile_def(
        "sfread",
        r#"
counter = (+(1) ~ _) - 1;          // 0, 1, 2, ... per sample
process = (0, int(counter)) : soundfile("0", 1) : (!, !, _);
"#,
    );

    // Buffer 0: four known mono samples at the engine's own sample rate.
    let samples = [0.1f32, 0.2, 0.3, 0.4];
    let mut pool = empty_pool();
    pool[0] = Some(Arc::new(Buffer::new(samples.to_vec(), 1, 4, SR as f64)));

    let build = |def: &Arc<FaustDef>| -> Cmd {
        let synth = Box::new(FaustSynth::new(Arc::clone(def), SR, &pool).expect("instantiation"));
        Cmd::AddSynth {
            id: 1000,
            target: ROOT_NODE_ID,
            action: AddAction::Tail,
            synth,
            usage: Default::default(),
        }
    };

    // Length and sample rate come straight from the buffer's shape.
    let (mut engine, mut handle) = engine_pair(SR, CHANNELS);
    handle.send(build(&len_def)).ok().unwrap();
    assert_eq!(
        render_channel(&mut engine, 1, 0)[0],
        4.0,
        "soundfile length"
    );

    let (mut engine, mut handle) = engine_pair(SR, CHANNELS);
    handle.send(build(&sr_def)).ok().unwrap();
    assert_eq!(
        render_channel(&mut engine, 1, 0)[0],
        SR,
        "soundfile sample rate"
    );

    // Streaming the channel reproduces the buffer, then clamps at the last
    // frame (the read index saturates at the part length).
    let (mut engine, mut handle) = engine_pair(SR, CHANNELS);
    handle.send(build(&read_def)).ok().unwrap();
    let out = render_channel(&mut engine, 1, 0);
    for (i, &expected) in samples.iter().enumerate() {
        assert!(
            (out[i] - expected).abs() < 1e-6,
            "frame {i}: {} vs {expected}",
            out[i]
        );
    }
    assert!(
        (out[4] - 0.4).abs() < 1e-6,
        "index past the end clamps to the last frame: {}",
        out[4]
    );
}

#[test]
fn faust_synth_plays_in_the_tree() {
    let def = compile_def("fsine", SINE_SRC);
    let (mut engine, mut handle) = engine_pair(SR, CHANNELS);
    handle.send(add_faust(1000, &def, &[])).ok().unwrap();

    let left = render_channel(&mut engine, 750, 0); // exactly 1 s
    assert!(left.iter().all(|x| x.is_finite()));
    let freq = estimated_freq(&left);
    assert!((freq - 440.0).abs() < 5.0, "estimated freq = {freq}");
    let expected_rms = 0.2 * std::f32::consts::FRAC_1_SQRT_2;
    assert!(
        (rms(&left) - expected_rms).abs() < 0.005,
        "rms = {}, expected ~ {expected_rms}",
        rms(&left)
    );
}

#[test]
fn n_map_drives_a_faust_zone_from_a_control_bus() {
    let def = compile_def("fsine", SINE_SRC);
    let (mut engine, mut handle) = engine_pair(SR, CHANNELS);
    handle.send(add_faust(1000, &def, &[])).ok().unwrap();

    // Map the `freq` zone to control bus 5: `/node_map` unifies UGen and Faust
    // parameters under the same bus mapping.
    let freq = def.control_index("freq").unwrap();
    handle
        .send(Cmd::MapControl {
            id: 1000,
            index: freq,
            bus: 5,
            audio: false,
        })
        .ok()
        .unwrap();
    handle
        .send(Cmd::SetControlBus {
            index: 5,
            value: 660.0,
        })
        .ok()
        .unwrap();

    let left = render_channel(&mut engine, 750, 0);
    let f = estimated_freq(&left);
    assert!((f - 660.0).abs() < 8.0, "estimated freq = {f}");

    // The zone tracks the bus live, with no further /node_set.
    handle
        .send(Cmd::SetControlBus {
            index: 5,
            value: 330.0,
        })
        .ok()
        .unwrap();
    let left = render_channel(&mut engine, 750, 0);
    let f = estimated_freq(&left);
    assert!((f - 330.0).abs() < 8.0, "estimated freq = {f}");
}

#[test]
fn set_control_writes_the_named_zone() {
    let def = compile_def("fsine", SINE_SRC);
    let (mut engine, mut handle) = engine_pair(SR, CHANNELS);
    handle
        .send(add_faust(1000, &def, &[("freq", 660.0)]))
        .ok()
        .unwrap();
    render_channel(&mut engine, 100, 0); // warmup at 660

    handle
        .send(Cmd::SetControl {
            id: 1000,
            index: def.control_index("freq").unwrap(),
            value: 880.0,
        })
        .ok()
        .unwrap();
    let left = render_channel(&mut engine, 750, 0);
    let freq = estimated_freq(&left);
    assert!((freq - 880.0).abs() < 8.0, "estimated freq = {freq}");
}

#[test]
fn out_control_routes_to_another_bus() {
    let def = compile_def("fsine", SINE_SRC);
    let (mut engine, mut handle) = engine_pair(SR, CHANNELS);
    handle
        .send(add_faust(1000, &def, &[("out", 1.0)]))
        .ok()
        .unwrap();

    let left = render_channel(&mut engine, 200, 0);
    assert!(rms(&left) < 1e-9, "bus 0 must stay clean");
    let (mut engine2, mut handle2) = engine_pair(SR, CHANNELS);
    handle2
        .send(add_faust(1000, &def, &[("out", 1.0)]))
        .ok()
        .unwrap();
    let right = render_channel(&mut engine2, 200, 1);
    assert!(rms(&right) > 0.1, "bus 1 must carry the sine");
}

#[test]
fn input_buses_feed_faust_synths() {
    // Sine onto private bus 4, then a Faust gain stage 4 -> 0. Tree order
    // (both at the tail, gain added second) makes the chain causal within
    // the block.
    let sine = compile_def("fsine", SINE_SRC);
    let gain = compile_def("fgain", GAIN_SRC);
    assert_eq!(gain.num_inputs, 1);
    let (mut engine, mut handle) = engine_pair(SR, CHANNELS);
    handle
        .send(add_faust(1000, &sine, &[("out", 4.0)]))
        .ok()
        .unwrap();
    handle
        .send(add_faust(1001, &gain, &[("in", 4.0), ("out", 0.0)]))
        .ok()
        .unwrap();

    let left = render_channel(&mut engine, 750, 0);
    let freq = estimated_freq(&left);
    assert!((freq - 440.0).abs() < 5.0, "estimated freq = {freq}");
    let expected_rms = 0.2 * 0.5 * std::f32::consts::FRAC_1_SQRT_2;
    assert!(
        (rms(&left) - expected_rms).abs() < 0.005,
        "rms = {}, expected ~ {expected_rms}",
        rms(&left)
    );
}

/// **A Faust def whose output is the bus it reads is an insert**: a gain of a
/// half over the bus of a sine leaves the half, and not the sine and a half.
#[test]
fn a_faust_synth_works_on_the_bus_it_reads_in_place() {
    let sine = compile_def("fsine", SINE_SRC);
    let gain = compile_def("fgain", GAIN_SRC);
    let (mut engine, mut handle) = engine_pair(SR, CHANNELS);
    handle.send(add_faust(1000, &sine, &[])).ok().unwrap();
    let insert = add_faust(1001, &gain, &[("in", 0.0), ("out", 0.0)]);
    handle.send(insert).ok().unwrap();
    let left = render_channel(&mut engine, 750, 0);
    let expected_rms = 0.2 * 0.5 * std::f32::consts::FRAC_1_SQRT_2;
    let heard = rms(&left);
    assert!((heard - expected_rms).abs() < 0.005, "{heard}");
}

#[cfg(feature = "synth")]
#[test]
fn ugen_and_faust_synths_mix_on_the_same_bus() {
    use clausters::synthdef::instance::UGenSynth;

    let fdef = compile_def("fsine", SINE_SRC);
    let udef = sine::sine_def();
    let (mut engine, mut handle) = engine_pair(SR, CHANNELS);

    // Same freq and phase, both summing into bus 0: amplitudes add.
    let mut usynth = Box::new(UGenSynth::new(Arc::clone(&udef), SR, SEED_STRIDE));
    usynth.set_control(0, 440.0); // freq
    usynth.set_control(1, 0.2); // amp
    handle
        .send(Cmd::AddSynth {
            id: 1000,
            target: ROOT_NODE_ID,
            action: AddAction::Tail,
            synth: usynth,
            usage: Default::default(),
        })
        .ok()
        .unwrap();
    handle.send(add_faust(1001, &fdef, &[])).ok().unwrap();

    let left = render_channel(&mut engine, 750, 0);
    let expected_rms = 0.4 * std::f32::consts::FRAC_1_SQRT_2;
    assert!(
        (rms(&left) - expected_rms).abs() < 0.01,
        "rms = {}, expected ~ {expected_rms} (the two sines must mix)",
        rms(&left)
    );
}

#[test]
fn freed_faust_synth_drops_on_this_thread_and_factory_survives() {
    let def = compile_def("fsine", SINE_SRC);
    let (mut engine, mut handle) = engine_pair(SR, CHANNELS);
    handle.send(add_faust(1000, &def, &[])).ok().unwrap();
    render_channel(&mut engine, 10, 0);

    // `/def_free` semantics: the table's Arc goes away while the instance is
    // still playing -- its own clone keeps the factory alive.
    drop(def);
    let left = render_channel(&mut engine, 100, 0);
    assert!(rms(&left) > 0.1, "synth must survive its def being freed");

    handle.send(Cmd::FreeNode { id: 1000 }).ok().unwrap();
    let left = render_channel(&mut engine, 100, 0);
    assert!(rms(&left) < 1e-9, "bus must be clean after the free");
    // The instance comes back as garbage and is deleted here, off the audio
    // thread; the factory (held only by the synth at this point) dies with
    // it, instance strictly first.
    assert_eq!(handle.collect_garbage(), 1);
}

// ---- OSC round trip: /def_send faust -> /synth_new -> /node_set -> /node_free ----

mod osc {
    use super::*;
    use std::net::UdpSocket;

    use clausters::osc::server::{OscServer, ServerInfo};
    use clausters::rosc::{OscMessage, OscPacket, OscType, decoder, encoder};

    #[test]
    fn faust_def_lifecycle_over_osc() {
        let (mut engine, engine_handle) = engine_pair(SR, CHANNELS);
        let info = ServerInfo {
            nominal_sample_rate: SR as f64,
            actual_sample_rate: SR as f64,
        };
        let mut server = OscServer::bind(("127.0.0.1", 0), info, engine_handle).unwrap();
        let addr = server.local_addr().unwrap();
        let server_thread = std::thread::spawn(move || server.run());
        let client = UdpSocket::bind(("127.0.0.1", 0)).unwrap();
        client.set_read_timeout(Some(COMPILE_DEADLINE)).unwrap();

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

        send(
            "/def_send",
            vec![
                OscType::String("faust".into()),
                OscType::String("fsine".into()),
                OscType::String(SINE_SRC.into()),
            ],
        );
        let done = recv_until("/done");
        assert_eq!(done.args[1], OscType::String("faust".into()));
        assert_eq!(done.args[2], OscType::String("fsine".into()));

        // /def_query reports the compiled def's parameter surface, which for
        // a FaustDef carries the range its sliders declared. The reserved
        // out/in bus controls are engine plumbing and stay out of it.
        send("/def_query", vec![OscType::String("fsine".into())]);
        let info = recv_until("/def_query.reply");
        assert_eq!(info.args[0], OscType::String("fsine".into()));
        assert_eq!(info.args[1], OscType::String("faust".into()));
        assert_eq!(info.args[2], OscType::Int(2), "freq and amp, not out/in");
        assert_eq!(info.args[3], OscType::String("amp".into()));
        assert_eq!(info.args[4], OscType::Float(0.2), "its init");
        assert_eq!(info.args[5], OscType::String("kr".into()));
        assert_eq!(info.args[6], OscType::Float(0.0), "min");
        assert_eq!(info.args[7], OscType::Float(1.0), "max");
        assert_eq!(info.args[16], OscType::String("freq".into()));
        assert_eq!(info.args[17], OscType::Float(440.0));
        recv_until("/done");

        // Instantiate with a named control, tick the engine, listen.
        send(
            "/synth_new",
            vec![
                OscType::String("fsine".into()),
                OscType::Int(1000),
                OscType::Int(0),
                OscType::Int(0),
                OscType::String("freq".into()),
                OscType::Float(660.0),
            ],
        );
        // /synth_new also crosses the network thread before the engine sees it;
        // poll until the voice settles at its initial pitch.
        let mut freq = 0.0;
        for _ in 0..50 {
            freq = estimated_freq(&render_channel(&mut engine, 150, 0));
            if (freq - 660.0).abs() < 5.0 {
                break;
            }
        }
        assert!((freq - 660.0).abs() < 5.0, "estimated freq = {freq}");

        // /node_set by name through the def mirror.
        send(
            "/node_set",
            vec![
                OscType::Int(1000),
                OscType::String("freq".into()),
                OscType::Float(330.0),
            ],
        );
        // The /node_set command needs the network thread to forward it before
        // the engine tick can apply it; poll until the pitch settles.
        let mut freq = 0.0;
        for _ in 0..50 {
            freq = estimated_freq(&render_channel(&mut engine, 150, 0));
            if (freq - 330.0).abs() < 5.0 {
                break;
            }
        }
        assert!((freq - 330.0).abs() < 5.0, "estimated freq = {freq}");

        send("/node_free", vec![OscType::Int(1000)]);
        let mut silent = false;
        for _ in 0..50 {
            silent = rms(&render_channel(&mut engine, 100, 0)) < 1e-9;
            if silent {
                break;
            }
        }
        assert!(silent, "bus must be clean after /node_free");

        send("/server_quit", vec![]);
        recv_until("/done");
        server_thread.join().unwrap().unwrap();
    }
}

/// **A reset instance sounds as a fresh one does** -- what a `Voices` node
/// asks of a Faust voice it hands to a new note: `instanceClear` brings the
/// recursions back to zero and leaves the controls as they were set.
/// The sine's phasor and a resonance after it: two recursions, which carry
/// on from whatever an instance last played.
fn resonant_src() -> String {
    SINE_SRC.replacen(
        "process = sin(6.283185307179586 * phasor) * amp;",
        "process = sin(6.283185307179586 * phasor) * amp : + ~ *(0.9);",
        1,
    )
}

/// Twenty blocks of `synth` alone, its first output.
fn render_alone(synth: &mut FaustSynth) -> Vec<f32> {
    use clausters::dsp::{Buses, ControlBuses, ProcessCtx};
    let mut out = Vec::new();
    for _ in 0..20 {
        let buses = Buses::new(ControlBuses::new(4), 4);
        let mut ctx = ProcessCtx {
            sample_rate: SR,
            full_sample_rate: SR,
            buses: &buses,
            buffers: &[],
            local_buffers: &[],
            offset: 0,
            frames: BLOCK_SIZE,
            transport: Default::default(),
            server: clausters::dsp::ServerFacts::default(),
        };
        synth.process(&mut ctx);
        out.extend_from_slice(&buses.audio(0)[..]);
    }
    out
}

#[test]
fn a_reset_instance_sounds_as_a_fresh_one() {
    let def = compile_def("reset", &resonant_src());
    let mut synth = FaustSynth::new(Arc::clone(&def), SR, &clausters::dsp::buffer::empty_pool())
        .expect("instantiation");
    synth.set_control(def.control_index("freq").unwrap(), 330.0);
    let render = render_alone;
    let first = render(&mut synth);
    assert!(first.iter().any(|v| *v != 0.0));
    assert_ne!(
        first,
        render(&mut synth),
        "the recursions carry on without a reset"
    );
    synth.reset();
    assert_eq!(
        first,
        render(&mut synth),
        "a reset instance must restart as a fresh one"
    );
}

/// **A synth built from an idle instance sounds as one built from a new
/// one**: the instance a freed synth gave back, retuned and carrying its
/// resonance, starts the next synth at the def's defaults and in silence.
#[test]
fn a_synth_from_an_idle_instance_sounds_as_a_new_one() {
    let pool = clausters::dsp::buffer::empty_pool();
    let def = compile_def("idle", &resonant_src());
    let mut played = FaustSynth::new(Arc::clone(&def), SR, &pool).expect("the probe's");
    played.set_control(def.control_index("freq").unwrap(), 330.0);
    played.set_control(def.control_index("amp").unwrap(), 0.9);
    render_alone(&mut played);
    drop(played);
    // the instance it gave back is the one taken next
    let mut again = FaustSynth::new(Arc::clone(&def), SR, &pool).expect("an idle one");
    let fresh_def = compile_def("idle_fresh", &resonant_src());
    let mut fresh = FaustSynth::new(fresh_def, SR, &pool).expect("a new one");
    assert_eq!(render_alone(&mut again), render_alone(&mut fresh));
}

/// **The network thread does not wait for a compile**: while one holds the
/// libfaust lock, a synth is built from the def's idle instance, given back,
/// and a def is freed; what needs the lock -- the def's idle instance made
/// again, the freed def's instance and factory -- is done as it is let go.
#[test]
fn a_synth_and_a_def_while_a_compile_holds_libfaust_do_not_wait_for_it() {
    use clausters::faust::lock;
    use std::sync::mpsc;
    let def = compile_def("waits", SINE_SRC);
    let freed = compile_def("waits_freed", GAIN_SRC);
    let compiling = clausters::faust::compiler::ffi_lock();
    let (said, heard) = mpsc::channel();
    let network = {
        let def = Arc::clone(&def);
        std::thread::spawn(move || {
            let pool = clausters::dsp::buffer::empty_pool();
            let synth = FaustSynth::new(Arc::clone(&def), SR, &pool).expect("the probe's");
            said.send(def.idle()).unwrap();
            drop(freed);
            said.send(def.idle()).unwrap();
            synth
        })
    };
    let wait = Duration::from_secs(10);
    assert_eq!(heard.recv_timeout(wait), Ok(0), "built from the idle one");
    assert_eq!(heard.recv_timeout(wait), Ok(0), "and a def freed, unwaited");
    let synth = network.join().expect("the network thread");
    assert!(
        lock::waiting() >= 2,
        "the def's idle instance and the freed def wait for the lock"
    );
    drop(compiling);
    assert_eq!(def.idle(), 1, "made again as the compile let go");
    drop(synth);
    assert_eq!(def.idle(), 2, "and the synth's given back");
}

/// **A FaustDef plays as a `Voices` node**: each note a voice, its `amp` the
/// note's velocity, its `gate` open while the note is held. The def has no
/// done action, so a released voice is taken again by the steal order.
#[test]
fn a_faust_def_plays_as_a_voices_node() {
    use clausters::osc::translate::CmdTranslator;
    use clausters::rosc::{OscMessage, OscType};
    let def = compile_def(
        "held",
        r#"process = hslider("amp", 0.1, 0.0, 1.0, 0.001) * button("gate") * (hslider("freq", 440, 20, 20000, 1) > 0);"#,
    );
    let mut t = CmdTranslator::new(SR);
    t.faust_defs.insert("held".into(), def);
    let (mut engine, mut handle) = engine_pair(SR, CHANNELS);
    let mut cmds = Vec::new();
    let mut translate = |addr: &str, args: Vec<OscType>, cmds: &mut Vec<Cmd>| {
        t.translate(
            &OscMessage {
                addr: addr.into(),
                args,
            },
            cmds,
        )
        .unwrap()
    };
    translate(
        "/voices_new",
        vec![
            OscType::String("held".into()),
            OscType::Int(100),
            OscType::Int(1),
            OscType::Int(0),
            OscType::Int(2),
            OscType::String("notes".into()),
            OscType::Float(1.0),
        ],
        &mut cmds,
    );
    let events = serde_json::json!([
        {"kind": "note_on", "key": 60, "note_id": 1, "velocity": 0.25},
        {"kind": "note_on", "key": 64, "note_id": 2, "velocity": 0.5}
    ]);
    translate(
        "/bus_event",
        vec![OscType::Int(1), OscType::String(events.to_string())],
        &mut cmds,
    );
    for cmd in cmds.drain(..) {
        assert!(handle.send(cmd).is_ok());
    }
    let mut out = [0.0; BLOCK_SIZE * CHANNELS];
    engine.process_block(&mut out);
    assert!((out[(BLOCK_SIZE - 1) * CHANNELS] - 0.75).abs() < 1e-6);
    translate(
        "/bus_event",
        vec![
            OscType::Int(1),
            OscType::String(r#"{"kind": "note_off", "note_id": 1}"#.into()),
        ],
        &mut cmds,
    );
    for cmd in cmds.drain(..) {
        assert!(handle.send(cmd).is_ok());
    }
    engine.process_block(&mut out);
    assert!((out[(BLOCK_SIZE - 1) * CHANNELS] - 0.5).abs() < 1e-6);
}

/// **Instances and defs made and freed beside a compile**, as the network
/// thread makes and frees them while the compiler thread compiles. libfaust
/// keeps every factory, and the list of its instances, in one global table;
/// a source compiled again is handed the factory it already made, so a
/// compile of the def that is playing writes the list the playing synths
/// are in. That was the crash in `llvm_dsp::~llvm_dsp`. Each round makes
/// more instances than a def keeps idle, and frees defs the compile made,
/// so the table is written from both threads.
#[test]
fn instances_and_defs_freed_beside_a_compile_do_not_race_it() {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc;
    use std::time::Instant;

    let def = compile_def("stress", SINE_SRC);
    let pool = clausters::dsp::buffer::empty_pool();
    let stop = Arc::new(AtomicBool::new(false));
    let (defs, compiled) = mpsc::channel();
    let compiling = {
        let stop = Arc::clone(&stop);
        std::thread::spawn(move || {
            let mut n = 0u32;
            while !stop.load(Ordering::Relaxed) {
                // mostly the playing def again (a factory is shared by its
                // name and its source), now and then one of its own
                let (name, source) = if !n.is_multiple_of(8) {
                    ("stress".to_string(), SINE_SRC.to_string())
                } else {
                    (
                        format!("stress{n}"),
                        format!("process = _ * {n}.0 * 0.0001;"),
                    )
                };
                let def =
                    clausters::faust::compiler::compile(&name, &CompilePayload::Source(source))
                        .expect("compiles");
                // freed where the network thread frees a def, not here
                if defs.send(def).is_err() {
                    break;
                }
                n += 1;
            }
            n
        })
    };
    let deadline = Instant::now() + Duration::from_secs(3);
    let (mut made, mut held) = (0, Vec::new());
    while Instant::now() < deadline {
        let synths: Vec<FaustSynth> = (0..24)
            .map(|_| FaustSynth::new(Arc::clone(&def), SR, &pool).expect("an instance"))
            .collect();
        made += synths.len();
        drop(synths);
        for def in compiled.try_iter() {
            let def = Arc::new(def);
            let synth = FaustSynth::new(Arc::clone(&def), SR, &pool).expect("an instance");
            held.push((def, synth));
        }
        if held.len() > 16 {
            held.drain(..8);
        }
    }
    stop.store(true, Ordering::Relaxed);
    drop(compiled);
    let compiles = compiling.join().expect("the compiler thread");
    assert!(
        made > 0 && compiles > 0,
        "{made} instances, {compiles} compiles"
    );
}

/// **A FaustDef states what it is in its source**: `declare kind` and
/// `declare tags` are read into its declarations, as a SynthDef's metadata
/// is, so the catalog lists it by them.
#[test]
fn a_faust_def_declares_its_kind_and_tags() {
    use clausters::clausters_core::graphs::plugin_catalog::Kind;
    let def = compile_def(
        "declared",
        r#"declare kind "analyzer";
declare tags "meter, loudness";
process = _ * hslider("gain", 0.5, 0.0, 1.0, 0.001);"#,
    );
    assert_eq!(def.declared.kind, Some(Kind::Analyzer));
    assert_eq!(def.declared.tags, ["meter", "loudness"]);
    let plain = compile_def("plain", GAIN_SRC);
    assert!(plain.declared.is_empty(), "a source that states nothing");
}

/// **A Faust def says how many of its inputs are its sidechain**, and those
/// read the buses its `sidechain` control says and not those past `in`:
/// silent with none, as wide a def to a chain as its other inputs are.
#[test]
fn a_faust_def_s_last_inputs_are_the_sidechain_it_declares() {
    let source = compile_def("fdc", "process = 0.5, 0.25;");
    let def = compile_def("fduck", r#"declare sidechain "1"; process = _, _ : -;"#);
    assert_eq!((def.num_inputs, def.sidechain()), (2, 1));
    let heard = |controls: &[(&str, f32)]| {
        let (mut engine, mut handle) = engine_pair(SR, CHANNELS);
        let feed = add_faust(1000, &source, &[("out", 8.0)]);
        handle.send(feed).ok().unwrap();
        handle.send(add_faust(1001, &def, controls)).ok().unwrap();
        render_channel(&mut engine, 4, 0)[BLOCK_SIZE]
    };
    assert_eq!(heard(&[("in", 8.0)]), 0.5, "nothing feeds it");
    assert_eq!(heard(&[("in", 8.0), ("sidechain", 9.0)]), 0.25);
    let plain = compile_def("fplain", "process = _, _ : -;");
    assert_eq!(plain.control_index("sidechain"), None);
}

/// **A Faust def says its gain reduction by its bargraphs of that name**, one
/// channel each: written to the control buses its `reduction` control says,
/// and nowhere while it says none.
#[test]
fn a_faust_def_writes_its_bargraphs_of_reduction() {
    let def = compile_def(
        "fcomp",
        r#"process = _ : attach(_, -6.0 : hbargraph("reduction[unit:dB]", -24, 0));"#,
    );
    assert_eq!(def.reduction, 1);
    let said = |controls: &[(&str, f32)]| {
        let (mut engine, mut handle) = engine_pair(SR, CHANNELS);
        handle.send(add_faust(1000, &def, controls)).ok().unwrap();
        render_channel(&mut engine, 4, 0);
        handle.control_buses().get(40)
    };
    assert_eq!(said(&[]), 0.0, "no bus to say it on");
    assert_eq!(said(&[("reduction", 40.0)]), -6.0);
    let plain = compile_def("fnone", "process = _;");
    assert_eq!(
        (plain.reduction, plain.control_index("reduction")),
        (0, None)
    );
}
