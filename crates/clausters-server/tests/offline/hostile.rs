//! **What a command cannot do is refused, and nothing of it is done.** A
//! list whose last element is wrong leaves the tree and the sound as they
//! were, now and in a timed bundle; and no number on the wire sizes the
//! server's memory by itself.

#![cfg(feature = "synth")]

use crate::driven::{counts, fails, ints, level, replies, send, session, synth, word};
use clausters::rosc::{OscBundle, OscMessage, OscPacket, OscTime, OscType, encoder};
use clausters::server::nrtsession::NrtSession;

const HUGE: i32 = i32::MAX;

fn mix(items: &[Item]) -> Vec<OscType> {
    items
        .iter()
        .map(|item| match item {
            Item::I(i) => OscType::Int(*i),
            Item::F(x) => OscType::Float(*x),
            Item::S(s) => word(s),
        })
        .collect()
}

enum Item {
    I(i32),
    F(f32),
    S(&'static str),
}
use Item::{F, I, S};

/// Group 130 with synths 100 and 101, group 131 sorted by the server, 132
/// named and empty.
fn scene() -> NrtSession {
    let mut s = session(|config| config.control_buses = 64);
    ints(&s, "/group_new", &[130, 0, 0, 131, 1, 0, 132, 1, 0]);
    ints(&s, "/group_sortMode", &[131, 1]);
    send(&s, "/group_name", mix(&[I(132), S("last")]));
    synth(&s, "flat", 100, 130);
    synth(&s, "other", 101, 130);
    assert_eq!(level(&mut s), 0.5);
    assert_eq!(fails(&s), Vec::<String>::new());
    s
}

/// The tree with every value in it, as the server says it.
fn tree(s: &mut NrtSession) -> String {
    s.settle_for(4);
    replies(s);
    ints(s, "/group_queryTree", &[0, 1]);
    ints(s, "/node_query", &[130, 131, 132, 100, 101]);
    ints(s, "/bus_getRange", &[0, 64]);
    s.settle_for(4);
    format!("{:?}", replies(s))
}

fn timed(s: &NrtSession, addr: &str, args: Vec<OscType>) {
    let message = OscMessage {
        addr: addr.into(),
        args,
    };
    let bundle = OscPacket::Bundle(OscBundle {
        timetag: OscTime {
            seconds: 0,
            fractional: 1,
        },
        content: vec![OscPacket::Message(message)],
    });
    assert!(s.send(&encoder::encode(&bundle).expect("encode")));
}

/// Every command that takes a list, its last element wrong.
fn lists() -> Vec<(&'static str, Vec<OscType>)> {
    let row = |addr, items: &[Item]| (addr, mix(items));
    vec![
        row("/node_free", &[I(100), S("x")]),
        row("/group_freeAll", &[I(130), S("x")]),
        row("/group_deepFree", &[I(130), S("x")]),
        row("/node_run", &[I(100), I(0), I(999), I(0)]),
        row("/node_run", &[I(100), I(0), I(101)]),
        row("/node_before", &[I(101), I(100), I(100), S("x")]),
        row("/node_after", &[I(100), I(101), I(100), I(100), I(5)]),
        row(
            "/node_after",
            &[I(100), I(132), I(101), I(131), I(5), F(0.0)],
        ),
        row("/node_order", &[I(0), I(132), I(100), I(101), S("x")]),
        row("/group_head", &[I(132), I(100), I(131), I(101)]),
        row("/group_tail", &[I(132), I(100), I(131), I(101)]),
        row("/group_new", &[I(140), I(0), I(0), I(141), I(9), I(0)]),
        row(
            "/group_new",
            &[I(140), I(0), I(0), S("a"), I(141), I(0), I(0), S("a")],
        ),
        row("/group_name", &[I(130), S("b"), I(131), S("b")]),
        row("/group_name", &[I(130), S("b"), I(999), S("c")]),
        row("/group_parallel", &[I(130), I(1), I(999), I(1)]),
        row("/group_sortMode", &[I(130), I(1), I(131), I(7)]),
        row(
            "/node_setRange",
            &[I(100), I(0), I(1), F(0.5), I(0), I(1), S("x")],
        ),
        row("/node_setRange", &[I(130), I(0), I(1), F(0.5), I(0), I(4)]),
        row(
            "/node_fill",
            &[I(100), I(0), I(1), F(0.5), S("no"), I(1), F(0.5)],
        ),
        row(
            "/node_mapRange",
            &[I(100), I(0), I(3), I(1), S("no"), I(3), I(1)],
        ),
        row("/bus_set", &[I(1), F(0.5), I(2), S("x")]),
        row("/bus_set", &[I(1), F(0.5), I(64), F(0.5)]),
        row("/bus_setRange", &[I(1), I(1), F(0.5), I(2), I(2), F(0.5)]),
        row("/bus_fill", &[I(1), I(2), F(0.5), I(60), I(5), F(0.5)]),
    ]
}

/// **A list is done whole or not at all.**
#[test]
fn a_list_refused_at_its_end_has_done_nothing() {
    let mut s = scene();
    let (before, run) = (tree(&mut s), counts(&mut s));
    for (addr, args) in lists() {
        for at_a_time in [false, true] {
            let said = format!("{addr} {args:?}, timed: {at_a_time}");
            if at_a_time {
                timed(&s, addr, args.clone());
            } else {
                send(&s, addr, args.clone());
            }
            s.settle_for(4);
            assert_eq!(fails(&s).len(), 1, "{said}");
            assert_eq!(level(&mut s), 0.5, "{said}");
            assert_eq!(counts(&mut s), run, "{said}");
            assert_eq!(tree(&mut s), before, "{said}");
        }
    }
}

/// A group's synths take of a range what each of them has.
#[test]
fn a_range_on_a_group_is_each_synths_own() {
    let mut s = scene();
    send(&s, "/node_fill", mix(&[I(130), S("level"), I(9), F(0.5)]));
    assert_eq!(level(&mut s), 0.75, "`other` has no `level`");
    send(&s, "/node_fill", mix(&[I(130), I(1), I(9), F(0.5)]));
    assert_eq!(level(&mut s), 1.0, "and `flat` has one control");
    assert_eq!(fails(&s), Vec::<String>::new());
}

/// **A count is held to what it indexes**: the largest one there is, refused
/// and answered at once.
#[test]
fn the_largest_count_is_refused() {
    let mut s = scene();
    for (addr, args) in [
        ("/node_fill", mix(&[I(100), I(0), I(HUGE), F(1.0)])),
        ("/node_mapRange", mix(&[I(100), I(0), I(0), I(HUGE)])),
        ("/node_mapAudioRange", mix(&[I(100), I(0), I(0), I(HUGE)])),
        ("/bus_getRange", mix(&[I(0), I(HUGE)])),
        ("/bus_getRange", mix(&[I(HUGE), I(HUGE)])),
        ("/bus_get", mix(&[I(64)])),
        ("/bus_fill", mix(&[I(0), I(HUGE), F(1.0)])),
        ("/buffer_alloc", mix(&[I(0), I(HUGE), I(HUGE)])),
    ] {
        send(&s, addr, args.clone());
        // a buffer's job answers from its own thread
        let mut said = Vec::new();
        for _ in 0..200 {
            s.settle_for(4);
            said = fails(&s);
            if !said.is_empty() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(said.len(), 1, "{addr} {args:?}: {said:?}");
    }
    assert_eq!(level(&mut s), 0.5);
}

/// A control can hold any number, and a bus is chosen by one.
#[test]
fn a_bus_past_every_bus_sizes_nothing() {
    let mut s = scene();
    let def = r#"{"name": "chosen",
        "controls": [{"name": "bus", "default": 0.0}],
        "ugens": [{"kind": "DC", "inputs": [{"const": 0.0}]},
                  {"kind": "Out", "inputs": [{"control": 0}, {"ugen": 0}]}]}"#;
    send(&s, "/def_send", vec![word("synth"), word(def)]);
    synth(&s, "chosen", 110, 0);
    for bus in [1e9, 3e38, f32::INFINITY, f32::NAN, -3e38] {
        send(&s, "/node_set", mix(&[I(110), S("bus"), F(bus)]));
        assert_eq!(level(&mut s), 0.5, "{bus}");
    }
    for map in ["/node_map", "/node_mapAudio"] {
        send(&s, map, mix(&[I(110), S("bus"), I(HUGE)]));
        level(&mut s);
    }
    assert_eq!(fails(&s), Vec::<String>::new());
}

/// **A UGen's memory has a most**, and the def that asks for more is refused
/// by the input that did.
#[test]
fn a_ugen_past_its_most_memory_is_refused_by_name() {
    let mut s = scene();
    let ugen = |kind: &str, inputs: &[f32], extra: &str| {
        let inputs: Vec<String> = inputs
            .iter()
            .map(|x| format!(r#"{{"const": {x:?}}}"#))
            .collect();
        format!(
            r#"{{"name": "big", "ugens": [
                {{"kind": "{kind}", "rate": "ar", "inputs": [{}]{extra}}},
                {{"kind": "Out", "inputs": [{{"const": 0.0}}, {{"ugen": 0}}]}}]}}"#,
            inputs.join(",")
        )
    };
    let gendy = [1.0, 1.0, 1.0, 1.0, 440.0, 660.0, 0.5, 0.5, 3e38, 12.0];
    for (def, name) in [
        (ugen("Limiter", &[0.0, 1.0, 3e9], ""), "dur"),
        (ugen("Normalizer", &[0.0, 1.0, 3e38], ""), "dur"),
        (
            ugen("PitchShift", &[0.0, 1e9, 1.0, 0.0, 1.0], ""),
            "window_size",
        ),
        (
            ugen("Pluck", &[0.0, 1.0, 1e9, 0.2, 1.0, 0.5], ""),
            "maxdelaytime",
        ),
        (ugen("RunningSum", &[0.0, 3e38], ""), "numsamp"),
        (ugen("Gendy1", &gendy, ""), "init_cps"),
        (
            ugen("DelayN", &[0.0, 0.1], r#", "max_delay": 1e9"#),
            "max_delay",
        ),
        (
            ugen("DelayN", &[0.0, 0.1], r#", "max_delay": -1.0"#),
            "max_delay",
        ),
        (ugen("LocalIn", &[3e38], ""), "channel index"),
    ] {
        send(&s, "/def_send", vec![word("synth"), word(&def)]);
        s.settle_for(8);
        let said = fails(&s);
        assert!(
            said.len() == 1 && said[0].contains(name),
            "{name}: {said:?}"
        );
    }
    let most = ugen("Limiter", &[0.0, 1.0, 60.0], "");
    send(&s, "/def_send", vec![word("synth"), word(&most)]);
    s.settle_for(8);
    assert_eq!(fails(&s), Vec::<String>::new());
}

/// A transport that is not there is refused in a timed bundle as it is now.
#[test]
fn a_transport_that_is_not_there_is_refused_in_both_forms() {
    let mut s = session(|config| config.limits.transports = 2);
    for addr in ["/transport_play", "/transport_stop"] {
        for id in [2, HUGE, -1] {
            send(&s, addr, vec![OscType::Int(id)]);
            timed(&s, addr, vec![OscType::Int(id)]);
            s.settle_for(4);
            let said = fails(&s);
            assert_eq!(said.len(), 2, "{addr} {id}: {said:?}");
            assert_eq!(said[0], said[1]);
        }
    }
}

/// A slot of the pool with no buffer reads as silence, and one past the pool
/// is refused, as a write to it is.
#[test]
fn a_buffer_past_the_pool_is_refused() {
    let mut s = session(|config| config.limits.max_buffers = 8);
    for (addr, tail) in [("/buffer_get", vec![0]), ("/buffer_getRange", vec![0, 4])] {
        for (index, refused) in [(7, 0), (8, 1), (-1, 1), (HUGE, 1)] {
            let args: Vec<i32> = std::iter::once(index).chain(tail.clone()).collect();
            ints(&s, addr, &args);
            s.settle_for(4);
            assert_eq!(fails(&s).len(), refused, "{addr} {index}");
        }
    }
}

/// **A control unmapped answers what it was left at**, which is what sounds.
#[test]
fn a_control_unmapped_answers_what_the_bus_left() {
    let mut s = session(|_| {});
    synth(&s, "flat", 100, 0);
    send(&s, "/bus_set", mix(&[I(5), F(0.75)]));
    send(&s, "/node_map", mix(&[I(100), S("level"), I(5)]));
    assert_eq!(level(&mut s), 0.75);
    send(&s, "/node_map", mix(&[I(100), S("level"), I(-1)]));
    send(&s, "/bus_set", mix(&[I(5), F(0.0)]));
    assert_eq!(level(&mut s), 0.75);
    replies(&s);
    send(&s, "/synth_get", mix(&[I(100), S("level")]));
    s.settle_for(4);
    let said = replies(&s);
    assert_eq!(said[0].args[2], OscType::Float(0.75), "{said:?}");
    // with no block between, the bus was never read by the synth
    send(&s, "/bus_set", mix(&[I(5), F(0.25)]));
    let both = [I(100), S("level"), I(5), S("level"), I(-1)];
    send(&s, "/node_map", mix(&both));
    assert_eq!(level(&mut s), 0.25);
    send(&s, "/synth_get", mix(&[I(100), S("level")]));
    s.settle_for(4);
    let said = replies(&s);
    assert_eq!(said[0].args[2], OscType::Float(0.25), "{said:?}");
    // nor in one command of a time of its own
    send(&s, "/bus_set", mix(&[I(5), F(0.5)]));
    let inner = OscPacket::Message(OscMessage {
        addr: "/node_map".into(),
        args: mix(&both),
    });
    let blob = OscType::Blob(encoder::encode(&inner).expect("encode"));
    let at = s.frames() as i64 + 10;
    send(&s, "/sched_at", vec![OscType::Long(at), blob]);
    level(&mut s);
    assert_eq!(level(&mut s), 0.5);
}

/// **A stopped transport stands still inside a block**, however many times a
/// scheduled event cuts it.
#[test]
fn a_stopped_transports_position_does_not_move() {
    let mut s = session(|_| {});
    let def = r#"{"name": "position", "ugens": [
        {"kind": "TransportPos", "inputs": [{"const": 0.0}]},
        {"kind": "Out", "inputs": [{"const": 0.0}, {"ugen": 0}]}]}"#;
    send(&s, "/def_send", vec![word("synth"), word(def)]);
    synth(&s, "position", 100, 0);
    ints(&s, "/group_new", &[130, 0, 0]);
    ints(&s, "/transport_group", &[0, 130]);
    send(&s, "/transport_locateSample", mix(&[I(0), I(1000)]));
    let stands = level(&mut s);
    assert_eq!((stands, fails(&s)), (1000.0, Vec::new()));
    let inner = OscPacket::Message(OscMessage {
        addr: "/bus_set".into(),
        args: mix(&[I(5), F(1.0)]),
    });
    let blob = OscType::Blob(encoder::encode(&inner).expect("encode"));
    let now = s.frames() as i64;
    for at in [100, 117, 140, 300] {
        send(&s, "/sched_at", vec![OscType::Long(now + at), blob.clone()]);
    }
    s.settle_for(4);
    let heard = s.run_to_vec(512).expect("runs");
    assert!(heard.iter().all(|x| *x == 1000.0), "{heard:?}");
    // and what it lost to being stopped is counted once
    ints(&s, "/transport_play", &[0]);
    s.settle_for(4);
    assert_eq!(fails(&s), Vec::<String>::new());
    let heard = s.run_to_vec(512).expect("runs");
    let first = heard.iter().position(|x| *x != 1000.0).expect("it rolls");
    for (i, x) in heard.iter().enumerate().skip(first) {
        assert_eq!(*x, 1001.0 + (i - first) as f32, "{i} from {first}");
    }
    assert_eq!(fails(&s), Vec::<String>::new());
}

/// **A UGen at its own defaults gives numbers**: what a client's palette
/// makes when nothing has been set.
#[test]
fn every_ugen_at_its_defaults_is_finite() {
    use clausters::dsp::registry::{Arity, ExecMode, all};
    let mut made = 0;
    for kind in all() {
        let (Arity::Fixed(_), ExecMode::Normal) = (kind.arity, kind.exec) else {
            continue;
        };
        for rate in ["ir", "kr", "ar"] {
            let inputs: Vec<String> = kind
                .inputs
                .iter()
                .map(|input| format!(r#"{{"const": {:?}}}"#, input.default))
                .collect();
            let def = format!(
                r#"{{"name": "alone", "ugens": [
                    {{"kind": "{}", "rate": "{rate}", "inputs": [{}]}},
                    {{"kind": "K2A", "inputs": [{{"ugen": 0}}]}},
                    {{"kind": "Out", "inputs": [{{"const": 0.0}}, {{"ugen": 1}}]}}]}}"#,
                kind.name,
                inputs.join(",")
            );
            let mut s = session(|_| {});
            send(&s, "/def_send", vec![word("synth"), word(&def)]);
            s.settle_for(4);
            if !fails(&s).is_empty() {
                // not at this rate, or not without a chain or a stream
                continue;
            }
            synth(&s, "alone", 100, 0);
            s.settle_for(4);
            let heard = s.run_to_vec(1024).expect("runs");
            assert!(heard.iter().all(|x| x.is_finite()), "{} {rate}", kind.name);
            made += 1;
        }
    }
    assert!(made > 200, "{made} made");
}
