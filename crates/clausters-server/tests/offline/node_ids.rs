//! **An id names one node at a time, and the server knows which.** A node
//! freed is still on its way out of the engine when its id is given again, a
//! node the engine has no room for was never one, and an id in use is refused:
//! in each case what the server says of the tree has to be what runs.
//!
//! Each case sends its commands with no turn between them, which is what puts
//! the old node's end after the new one's birth.

#![cfg(feature = "synth")]

use clausters::rosc::{OscMessage, OscPacket, OscType};
use clausters::server::nrtsession::{NrtSession, SessionConfig};

const SR: f64 = 48_000.0;

fn session(configure: impl FnOnce(&mut SessionConfig)) -> NrtSession {
    let mut config = SessionConfig {
        sample_rate: SR,
        channels: 1,
        ..Default::default()
    };
    configure(&mut config);
    let mut s = NrtSession::open(&config).expect("open");
    for (name, control) in [("flat", "level"), ("other", "shift")] {
        // `other` has a control more, so its indices are not `flat`'s
        let first = if name == "other" {
            r#"{"name": "unused", "default": 0.0},"#
        } else {
            ""
        };
        let index = i32::from(name == "other");
        let def = format!(
            r#"{{"name": "{name}",
                "controls": [{first} {{"name": "{control}", "default": 0.25}}],
                "ugens": [
                    {{"kind": "K2A", "inputs": [{{"control": {index}}}]}},
                    {{"kind": "Out", "inputs": [{{"const": 0.0}}, {{"ugen": 0}}]}}
                ]}}"#
        );
        send(&s, "/def_send", vec![word("synth"), word(&def)]);
    }
    s.settle_for(8);
    assert_eq!(fails(&s), Vec::<String>::new());
    s
}

fn word(s: &str) -> OscType {
    OscType::String(s.into())
}

fn send(s: &NrtSession, addr: &str, args: Vec<OscType>) {
    assert!(s.send_msg(addr, args).expect("encode"), "ring full");
}

fn ints(s: &NrtSession, addr: &str, args: &[i32]) {
    send(s, addr, args.iter().copied().map(OscType::Int).collect());
}

fn synth(s: &NrtSession, def: &str, id: i32, target: i32) {
    let mut args = vec![word(def)];
    args.extend([id, 1, target].map(OscType::Int));
    send(s, "/synth_new", args);
}

fn replies(s: &NrtSession) -> Vec<OscMessage> {
    let mut buf = vec![0u8; 1 << 16];
    let mut all = Vec::new();
    while let Some(len) = s.poll_into(&mut buf) {
        if let Ok(OscPacket::Message(m)) = clausters::osc::decode_packet(&buf[..len]) {
            all.push(m);
        }
    }
    all
}

fn fails(s: &NrtSession) -> Vec<String> {
    replies(s)
        .into_iter()
        .filter(|m| m.addr == "/fail")
        .map(|m| format!("{:?}", m.args))
        .collect()
}

/// What sounds, the commands sent so far applied.
fn level(s: &mut NrtSession) -> f32 {
    s.settle_for(4);
    *s.run_to_vec(256).expect("runs").last().unwrap()
}

/// How many synths and groups the engine runs, and how many nodes the tree
/// the server answers has, the root among them.
fn counts(s: &mut NrtSession) -> (i32, i32, i32) {
    level(s);
    replies(s);
    ints(s, "/server_status", &[]);
    ints(s, "/group_queryTree", &[0]);
    s.settle_for(4);
    let (mut run, mut listed) = ((-1, -1), -1);
    for m in replies(s) {
        let int = |i: usize| match m.args.get(i) {
            Some(OscType::Int(n)) => *n,
            other => panic!("{}: {other:?}", m.addr),
        };
        match m.addr.as_str() {
            "/server_status.reply" => run = (int(1), int(2)),
            "/group_queryTree.reply" => listed = tree_size(&m.args),
            _ => {}
        }
    }
    (run.0, run.1, listed)
}

/// The nodes of a `/group_queryTree.reply` with no detail: `detail, root,
/// children`, then for each node `id, children` and, for a synth (`-1`), its
/// def.
fn tree_size(args: &[OscType]) -> i32 {
    1 + args[3..]
        .iter()
        .filter(|a| matches!(a, OscType::Int(id) if *id >= 100))
        .count() as i32
}

/// **A node freed and made again under its id is the new one**: it is set, it
/// is in the tree, and it is freed.
#[test]
fn an_id_freed_and_given_again_names_the_new_node() {
    let mut s = session(|_| {});
    synth(&s, "flat", 100, 0);
    assert_eq!(level(&mut s), 0.25);
    for round in 0..4 {
        ints(&s, "/node_free", &[100]);
        synth(&s, "other", 100, 0);
        assert_eq!(level(&mut s), 0.25, "round {round}");
        let set = vec![OscType::Int(100), word("shift"), OscType::Float(0.5)];
        send(&s, "/node_set", set);
        assert_eq!(level(&mut s), 0.5, "round {round}");
        assert_eq!(counts(&mut s), (1, 1, 2), "round {round}");
    }
    ints(&s, "/node_free", &[100]);
    assert_eq!(level(&mut s), 0.0);
    assert_eq!(counts(&mut s), (0, 1, 1));
}

/// The same for a group, with what is inside it, and for an id that goes
/// from a synth to a group and back.
#[test]
fn an_id_goes_from_a_synth_to_a_group_and_back() {
    let mut s = session(|_| {});
    ints(&s, "/group_new", &[100, 0, 0]);
    synth(&s, "flat", 101, 100);
    assert_eq!(counts(&mut s), (1, 2, 3));
    ints(&s, "/node_free", &[100]);
    ints(&s, "/group_new", &[100, 0, 0]);
    synth(&s, "flat", 101, 100);
    assert_eq!(counts(&mut s), (1, 2, 3));
    ints(&s, "/node_free", &[100]);
    synth(&s, "flat", 100, 0);
    assert_eq!(counts(&mut s), (1, 1, 2));
    ints(&s, "/node_free", &[100]);
    ints(&s, "/group_new", &[100, 0, 0]);
    assert_eq!(counts(&mut s), (0, 2, 2));
    assert_eq!(fails(&s), Vec::<String>::new());
}

/// **An id in use is refused, and the node that has it is not touched**: a
/// control set by its name is still the live node's.
#[test]
fn an_id_in_use_leaves_the_live_node_as_it_was() {
    let mut s = session(|_| {});
    ints(&s, "/server_notify", &[1]);
    synth(&s, "flat", 100, 0);
    assert_eq!(level(&mut s), 0.25);
    replies(&s);
    synth(&s, "other", 100, 0);
    ints(&s, "/group_new", &[100, 0, 0]);
    assert_eq!(level(&mut s), 0.25);
    assert_eq!(fails(&s).len(), 2);
    let set = vec![OscType::Int(100), word("level"), OscType::Float(0.5)];
    send(&s, "/node_set", set);
    assert_eq!(level(&mut s), 0.5);
    assert_eq!(counts(&mut s), (1, 1, 2));
    ints(&s, "/node_free", &[100]);
    assert_eq!(counts(&mut s), (0, 1, 1), "nobody waits for the id");
}

/// **A node there is no room for is not in the tree**: the table full, or its
/// group.
#[test]
fn a_node_there_is_no_room_for_is_not_in_the_tree() {
    for limit in [8, 32] {
        let mut s = session(|config| {
            config.limits.max_nodes = limit;
            config.limits.max_group_children = 12;
        });
        // the root holds as many as the table: a group is what fills first
        ints(&s, "/group_new", &[130, 0, 0]);
        for id in 100..124 {
            synth(&s, "flat", id, 130);
        }
        let (synths, groups, listed) = counts(&mut s);
        assert!(synths < 24, "{synths} synths of 24 in {limit}");
        assert_eq!(listed, synths + groups, "in {limit}");
        // one that never was is nobody's
        let set = vec![OscType::Int(123), word("level"), OscType::Float(0.5)];
        send(&s, "/node_set", set);
        s.settle_for(4);
        assert_eq!(fails(&s).len(), 1);
    }
}

/// **A node is not moved into a group that is full**: the move is refused,
/// and the node is freed with the group it stayed in.
#[test]
fn a_move_into_a_full_group_is_refused() {
    let mut s = session(|config| config.limits.max_group_children = 4);
    ints(&s, "/group_new", &[130, 0, 0, 131, 0, 0]);
    for id in 100..104 {
        synth(&s, "flat", id, 130);
    }
    synth(&s, "flat", 104, 131);
    assert_eq!(counts(&mut s), (5, 3, 8));
    for (addr, args) in [
        ("/group_tail", [130, 104].as_slice()),
        ("/group_head", &[130, 104]),
        ("/node_before", &[104, 100]),
        ("/node_after", &[104, 100]),
        ("/node_order", &[1, 130, 104]),
    ] {
        ints(&s, addr, args);
        s.settle_for(4);
        assert_eq!(fails(&s).len(), 1, "{addr}");
    }
    // one that is in it moves within it
    ints(&s, "/group_tail", &[130, 100]);
    s.settle_for(4);
    assert_eq!(fails(&s), Vec::<String>::new());
    ints(&s, "/node_free", &[131]);
    assert_eq!(counts(&mut s), (4, 2, 6));
}

/// **A graph's private buses come back however it goes**: freed by its id, or
/// with what holds it, emptied or replaced.
#[test]
fn a_graph_freed_with_its_parent_gives_its_buses_back() {
    let mut s = session(|config| {
        config.audio_buses = 48;
        config.control_buses = 48;
    });
    let graph = r#"{
        "name": "pair",
        "buses": [{"name": "a", "channels": 2}, {"name": "c", "rate": "control"}],
        "members": [{"def": "flat"}]
    }"#;
    send(&s, "/def_send", vec![word("graph"), word(graph)]);
    s.settle_for(8);
    assert_eq!(fails(&s), Vec::<String>::new());
    let free = |s: &NrtSession, way: usize| match way {
        0 => ints(s, "/node_free", &[140]),
        1 => ints(s, "/node_free", &[130]),
        2 => ints(s, "/group_freeAll", &[130]),
        _ => {
            let mut args = vec![word("flat")];
            args.extend([141, 4, 130].map(OscType::Int));
            send(s, "/synth_new", args);
        }
    };
    for way in 0..4 {
        for round in 0..64 {
            ints(&s, "/group_new", &[130, 0, 0]);
            let mut args = vec![word("pair")];
            args.extend([140, 0, 130].map(OscType::Int));
            send(&s, "/graph_new", args);
            s.settle_for(2);
            free(&s, way);
            ints(&s, "/group_freeAll", &[0]);
            s.settle_for(2);
            s.run_to_vec(64).expect("runs");
            s.settle_for(2);
            assert_eq!(fails(&s), Vec::<String>::new(), "way {way}, round {round}");
        }
    }
    assert_eq!(counts(&mut s), (0, 1, 1));
}
