//! Auto-sorted groups -- bus-connection analysis, `/group_sortMode`,
//! `/group_queryTree`, `/group_dumpGraph`. Real UDP round-trips against a manually
//! ticked engine (no audio device), like `tests/osc.rs`.

#![cfg(feature = "synth")]

use std::net::UdpSocket;
use std::thread::JoinHandle;
use std::time::Duration;

use clausters::osc::server::OscServer;
use clausters::rosc::{OscMessage, OscPacket, OscType, decoder, encoder};
use clausters::server::engine::{BLOCK_SIZE, Engine, engine_pair};
use serde_json::json;

const SR: f32 = 48_000.0;
const CHANNELS: usize = 2;

struct Server {
    addr: std::net::SocketAddr,
    thread: JoinHandle<std::io::Result<()>>,
    client: UdpSocket,
    engine: Engine,
}

impl Server {
    fn spawn() -> Self {
        let (engine, handle) = engine_pair(SR, CHANNELS);
        let mut server = OscServer::bind(("127.0.0.1", 0), handle).unwrap();
        let addr = server.local_addr().unwrap();
        let thread = std::thread::spawn(move || server.run());
        let client = UdpSocket::bind(("127.0.0.1", 0)).unwrap();
        client
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        Self {
            addr,
            thread,
            client,
            engine,
        }
    }

    fn send(&self, addr: &str, args: Vec<OscType>) {
        let packet = OscPacket::Message(OscMessage {
            addr: addr.into(),
            args,
        });
        self.client
            .send_to(&encoder::encode(&packet).unwrap(), self.addr)
            .unwrap();
    }

    fn recv(&self) -> OscMessage {
        let mut buf = [0u8; 65536];
        let (len, _) = self.client.recv_from(&mut buf).expect("reply timed out");
        match decoder::decode_udp(&buf[..len]).unwrap().1 {
            OscPacket::Message(msg) => msg,
            OscPacket::Bundle(_) => panic!("expected a message"),
        }
    }

    fn recv_until(&self, addr: &str) -> OscMessage {
        for _ in 0..100 {
            let msg = self.recv();
            if msg.addr == addr {
                return msg;
            }
        }
        panic!("never received {addr}");
    }

    fn d_recv(&self, def: &serde_json::Value) {
        self.send(
            "/def_send",
            vec![
                OscType::String("synth".into()),
                OscType::Blob(def.to_string().into_bytes()),
            ],
        );
        assert_eq!(
            self.recv_until("/done").args[0],
            OscType::String("/def_send".into())
        );
    }

    /// Top-level child IDs of a flat group (synth children only).
    fn order_of(&self, group: i32) -> Vec<i32> {
        self.send("/group_queryTree", vec![OscType::Int(group)]);
        let reply = self.recv_until("/group_queryTree.reply");
        let mut order = Vec::new();
        // args: flag, groupID, numChildren, groupName, then per synth:
        // id, -1, defname.
        let mut i = 4;
        while i < reply.args.len() {
            let OscType::Int(id) = reply.args[i] else {
                break;
            };
            order.push(id);
            i += 3;
        }
        order
    }

    /// Polls until the group's order matches (the server thread is async).
    fn wait_for_order(&self, group: i32, expected: &[i32]) {
        for _ in 0..100 {
            if self.order_of(group) == expected {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!(
            "group {group} order never became {expected:?}, last seen {:?}",
            self.order_of(group)
        );
    }

    /// Ticks the engine and returns channel 0.
    fn render(&mut self, blocks: usize) -> Vec<f32> {
        let mut out = vec![0.0f32; BLOCK_SIZE * CHANNELS];
        let mut buf = Vec::with_capacity(blocks * BLOCK_SIZE);
        for _ in 0..blocks {
            self.engine.process_block(&mut out);
            buf.extend(out.iter().step_by(CHANNELS).copied());
        }
        buf
    }

    fn quit(mut self) {
        self.send("/server_quit", vec![]);
        self.recv_until("/done");
        // Drain whatever the commands left behind so the engine half drops.
        self.render(2);
        self.thread.join().unwrap().unwrap();
    }
}

fn rms(buf: &[f32]) -> f32 {
    (buf.iter().map(|x| x * x).sum::<f32>() / buf.len() as f32).sqrt()
}

/// Sine(330)*0.2 summed into bus 16.
fn src_def() -> serde_json::Value {
    json!({
        "name": "src",
        "ugens": [
            {"kind": "Sine", "inputs": [{"const": 330.0}]},
            {"kind": "Mul", "inputs": [{"ugen": 0}, {"const": 0.2}]},
            {"kind": "Out", "inputs": [{"const": 16.0}, {"ugen": 1}]}
        ]
    })
}

/// Reads bus 16, halves it, replaces the bus contents (a classic insert fx).
fn fx_def() -> serde_json::Value {
    json!({
        "name": "fx",
        "ugens": [
            {"kind": "In", "inputs": [{"const": 16.0}]},
            {"kind": "Mul", "inputs": [{"ugen": 0}, {"const": 0.5}]},
            {"kind": "ReplaceOut", "inputs": [{"const": 16.0}, {"ugen": 1}]}
        ]
    })
}

/// Reads bus 16 into hardware out 0.
fn master_def() -> serde_json::Value {
    json!({
        "name": "master",
        "ugens": [
            {"kind": "In", "inputs": [{"const": 16.0}]},
            {"kind": "Out", "inputs": [{"const": 0.0}, {"ugen": 0}]}
        ]
    })
}

#[test]
fn auto_group_reorders_a_reversed_chain() {
    let mut server = Server::spawn();
    server.d_recv(&src_def());
    server.d_recv(&fx_def());
    server.d_recv(&master_def());

    server.send(
        "/group_new",
        vec![OscType::Int(100), OscType::Int(0), OscType::Int(0)],
    );
    server.send("/group_sortMode", vec![OscType::Int(100), OscType::Int(1)]);
    // Deliberately reversed: master, then fx, then source -- each /synth_new
    // triggers a re-sort, so the final order must be src -> fx -> master.
    for (name, id) in [("master", 1001), ("fx", 1002), ("src", 1003)] {
        server.send(
            "/synth_new",
            vec![
                OscType::String(name.into()),
                OscType::Int(id),
                OscType::Int(1),
                OscType::Int(100),
            ],
        );
    }
    server.wait_for_order(100, &[1003, 1002, 1001]);

    let out = server.render(50);
    // 0.2 * 0.5 sine: the chain is alive end to end in the same block.
    let expected = 0.1 * std::f32::consts::FRAC_1_SQRT_2;
    assert!(
        (rms(&out[BLOCK_SIZE..]) - expected).abs() < 0.005,
        "rms = {}, expected ~ {expected}",
        rms(&out[BLOCK_SIZE..])
    );
    server.quit();
}

#[test]
fn n_mapa_adds_a_read_edge_and_resorts() {
    // `src` writes bus 16; `default` reads no bus statically, so an auto group
    // leaves the two in insertion order. Mapping default's freq to bus 16 with
    // /node_mapAudio makes it read that bus -- a writer-before-reader edge that must
    // re-sort src ahead of it (a bus map feeding the bus analysis).
    let server = Server::spawn();
    server.d_recv(&src_def());
    server.send(
        "/group_new",
        vec![OscType::Int(100), OscType::Int(0), OscType::Int(0)],
    );
    server.send("/group_sortMode", vec![OscType::Int(100), OscType::Int(1)]);
    // Reader first, writer second: nothing connects them yet.
    server.send(
        "/synth_new",
        vec![
            OscType::String("default".into()),
            OscType::Int(1001),
            OscType::Int(1),
            OscType::Int(100),
        ],
    );
    server.send(
        "/synth_new",
        vec![
            OscType::String("src".into()),
            OscType::Int(1002),
            OscType::Int(1),
            OscType::Int(100),
        ],
    );
    server.wait_for_order(100, &[1001, 1002]);

    // /node_mapAudio freq -> bus 16: now 1001 reads what 1002 writes.
    server.send(
        "/node_mapAudio",
        vec![OscType::Int(1001), OscType::Int(0), OscType::Int(16)],
    );
    server.wait_for_order(100, &[1002, 1001]);

    // Unmapping drops the read edge. The sort is stable, so the now
    // unconstrained pair keeps its current order rather than snapping back --
    // re-sorting must not deadlock or shuffle it.
    server.send(
        "/node_mapAudio",
        vec![OscType::Int(1001), OscType::Int(0), OscType::Int(-1)],
    );
    server.wait_for_order(100, &[1002, 1001]);
    server.quit();
}

/// A def writing its `level` to the **control** bus its `out` names.
fn ctl_writer_def() -> serde_json::Value {
    json!({
        "name": "ctlw",
        "controls": [{"name": "out", "default": 5.0}, {"name": "level", "default": 0.5}],
        "ugens": [{"kind": "OutCtl", "inputs": [{"control": 0}, {"control": 1}]}]
    })
}

/// A def reading the **control** bus its `in` names onto audio bus 0.
fn ctl_reader_def() -> serde_json::Value {
    json!({
        "name": "ctlr",
        "controls": [{"name": "in", "default": 5.0}],
        "ugens": [
            {"kind": "InCtl", "inputs": [{"control": 0}]},
            {"kind": "Out", "inputs": [{"const": 0.0}, {"ugen": 0}]}
        ]
    })
}

/// **A control map is a read edge too**: a node whose control is mapped to a
/// control bus runs after the node that writes that bus, as one reading an
/// audio bus does -- else it reads the value of the block before.
#[test]
fn n_map_adds_a_control_read_edge_and_resorts() {
    let server = Server::spawn();
    server.d_recv(&ctl_writer_def());
    server.send(
        "/group_new",
        vec![OscType::Int(100), OscType::Int(0), OscType::Int(0)],
    );
    server.send("/group_sortMode", vec![OscType::Int(100), OscType::Int(1)]);
    // Reader first, writer second: nothing connects them yet.
    for (def, id) in [("default", 1001), ("ctlw", 1002)] {
        server.send(
            "/synth_new",
            vec![
                OscType::String(def.into()),
                OscType::Int(id),
                OscType::Int(1),
                OscType::Int(100),
            ],
        );
    }
    server.wait_for_order(100, &[1001, 1002]);
    // default's amp -> control bus 5, which 1002 writes.
    server.send(
        "/node_map",
        vec![
            OscType::Int(1001),
            OscType::String("amp".into()),
            OscType::Int(5),
        ],
    );
    server.wait_for_order(100, &[1002, 1001]);
    server.quit();
}

/// **`InCtl` reads a control bus and `OutCtl` writes one**, and an auto group
/// orders the two by it: a reader added before its writer runs after it.
#[test]
fn a_control_bus_orders_its_writer_before_its_reader() {
    let server = Server::spawn();
    server.d_recv(&ctl_writer_def());
    server.d_recv(&ctl_reader_def());
    server.send(
        "/group_new",
        vec![OscType::Int(100), OscType::Int(0), OscType::Int(0)],
    );
    server.send("/group_sortMode", vec![OscType::Int(100), OscType::Int(1)]);
    for (def, id) in [("ctlr", 1001), ("ctlw", 1002)] {
        server.send(
            "/synth_new",
            vec![
                OscType::String(def.into()),
                OscType::Int(id),
                OscType::Int(1),
                OscType::Int(100),
            ],
        );
    }
    server.wait_for_order(100, &[1002, 1001]);
    server.quit();
}

#[test]
fn manual_group_keeps_the_reversed_chain_silent() {
    let mut server = Server::spawn();
    server.d_recv(&src_def());
    server.d_recv(&fx_def());
    server.d_recv(&master_def());
    server.send(
        "/group_new",
        vec![OscType::Int(100), OscType::Int(0), OscType::Int(0)],
    );
    for (name, id) in [("master", 1001), ("fx", 1002), ("src", 1003)] {
        server.send(
            "/synth_new",
            vec![
                OscType::String(name.into()),
                OscType::Int(id),
                OscType::Int(1),
                OscType::Int(100),
            ],
        );
    }
    server.wait_for_order(100, &[1001, 1002, 1003]);
    let out = server.render(50);
    assert!(
        out.iter().all(|s| *s == 0.0),
        "buses are cleared per block: the reversed manual chain must be silent"
    );
    server.quit();
}

#[test]
fn g_sort_mode_sorts_existing_children_and_can_be_disabled() {
    let mut server = Server::spawn();
    server.d_recv(&src_def());
    server.d_recv(&master_def());
    server.send(
        "/group_new",
        vec![OscType::Int(100), OscType::Int(0), OscType::Int(0)],
    );
    for (name, id) in [("master", 1001), ("src", 1002)] {
        server.send(
            "/synth_new",
            vec![
                OscType::String(name.into()),
                OscType::Int(id),
                OscType::Int(1),
                OscType::Int(100),
            ],
        );
    }
    server.wait_for_order(100, &[1001, 1002]);
    assert!(server.render(20).iter().all(|s| *s == 0.0));

    // Enabling sorts what is already there...
    server.send("/group_sortMode", vec![OscType::Int(100), OscType::Int(1)]);
    server.wait_for_order(100, &[1002, 1001]);
    let out = server.render(50);
    assert!(
        rms(&out[BLOCK_SIZE..]) > 0.1,
        "sorted chain must be audible"
    );

    // ...and disabling re-enables manual moves.
    server.send("/group_sortMode", vec![OscType::Int(100), OscType::Int(0)]);
    server.send("/node_before", vec![OscType::Int(1001), OscType::Int(1002)]);
    server.wait_for_order(100, &[1001, 1002]);
    server.quit();
}

/// **A node changes places with a sibling in an auto group where the buses
/// leave their order open**, and is refused, with nothing moved, where they
/// do not.
#[test]
fn a_move_inside_an_auto_group_is_the_client_s_where_the_buses_say_nothing() {
    let server = Server::spawn();
    server.d_recv(&src_def());
    server.d_recv(&master_def());
    server.send(
        "/group_new",
        vec![OscType::Int(100), OscType::Int(0), OscType::Int(0)],
    );
    server.send("/group_sortMode", vec![OscType::Int(100), OscType::Int(1)]);
    for (def, id) in [("master", 1003), ("src", 1001), ("src", 1002)] {
        server.send(
            "/synth_new",
            vec![
                OscType::String(def.into()),
                OscType::Int(id),
                OscType::Int(1),
                OscType::Int(100),
            ],
        );
    }
    server.wait_for_order(100, &[1001, 1002, 1003]);
    server.send("/node_before", vec![OscType::Int(1002), OscType::Int(1001)]);
    server.wait_for_order(100, &[1002, 1001, 1003]);
    server.send("/node_after", vec![OscType::Int(1002), OscType::Int(1001)]);
    server.wait_for_order(100, &[1001, 1002, 1003]);
    for (addr, args) in [
        ("/node_before", [1003, 1001]),
        ("/node_after", [1001, 1003]),
        ("/group_head", [100, 1002]),
    ] {
        server.send(addr, args.map(OscType::Int).to_vec());
        let reply = server.recv_until("/fail");
        assert_eq!(reply.args[0], OscType::String(addr.into()));
    }
    server.wait_for_order(100, &[1001, 1002, 1003]);
    server.quit();
}

/// A move is refused by its **destination** only, whichever command spells
/// it: taking a node out of an auto group is not ordering inside it, and
/// `/node_after` allows it as `/group_tail` does.
#[test]
fn a_node_leaves_an_auto_group_by_any_move() {
    let server = Server::spawn();
    for (id, target) in [(100, 0), (200, 0)] {
        server.send(
            "/group_new",
            vec![OscType::Int(id), OscType::Int(1), OscType::Int(target)],
        );
    }
    server.send("/group_sortMode", vec![OscType::Int(100), OscType::Int(1)]);
    for (id, group) in [(1001, 100), (1002, 100), (1003, 100), (2001, 200)] {
        server.send(
            "/synth_new",
            vec![
                OscType::String("default".into()),
                OscType::Int(id),
                OscType::Int(1),
                OscType::Int(group),
            ],
        );
    }
    server.send("/node_after", vec![OscType::Int(1001), OscType::Int(2001)]);
    server.wait_for_order(200, &[2001, 1001]);
    server.send("/group_tail", vec![OscType::Int(200), OscType::Int(1002)]);
    server.wait_for_order(200, &[2001, 1001, 1002]);
    // Into the auto group is still refused, by either spelling.
    for (addr, args) in [("/node_before", [2001, 1003]), ("/group_head", [100, 2001])] {
        server.send(addr, args.map(OscType::Int).to_vec());
        assert_eq!(
            server.recv_until("/fail").args[0],
            OscType::String(addr.into())
        );
    }
    server.quit();
}

#[test]
fn g_sort_mode_rejects_missing_or_non_groups() {
    let server = Server::spawn();
    server.send("/group_sortMode", vec![OscType::Int(999), OscType::Int(1)]);
    assert_eq!(
        server.recv_until("/fail").args[0],
        OscType::String("/group_sortMode".into())
    );
    server.send(
        "/synth_new",
        vec![
            OscType::String("default".into()),
            OscType::Int(1001),
            OscType::Int(1),
            OscType::Int(0),
        ],
    );
    server.send("/group_sortMode", vec![OscType::Int(1001), OscType::Int(1)]);
    assert_eq!(
        server.recv_until("/fail").args[0],
        OscType::String("/group_sortMode".into())
    );
    server.quit();
}

#[test]
fn query_tree_reports_structure_and_controls() {
    let server = Server::spawn();
    server.send(
        "/group_new",
        vec![OscType::Int(100), OscType::Int(0), OscType::Int(0)],
    );
    server.send(
        "/synth_new",
        vec![
            OscType::String("default".into()),
            OscType::Int(1001),
            OscType::Int(1),
            OscType::Int(100),
            OscType::String("freq".into()),
            OscType::Float(220.0),
        ],
    );
    // Poll until the mirror has it, then check the full flag-1 layout.
    server.wait_for_order(100, &[1001]);
    server.send("/group_queryTree", vec![OscType::Int(100), OscType::Int(1)]);
    let reply = server.recv_until("/group_queryTree.reply");
    let expected: Vec<OscType> = vec![
        OscType::Int(1),            // flag
        OscType::Int(100),          // queried group
        OscType::Int(1),            // its child count
        OscType::String("".into()), // the group is unnamed
        OscType::Int(1001),         // the synth
        OscType::Int(-1),           // synth marker
        OscType::String("default".into()),
        OscType::Int(7), // control count
        OscType::String("freq".into()),
        OscType::Float(220.0), // /synth_new override, mirrored
        OscType::String("amp".into()),
        OscType::Float(0.2), // default
        OscType::String("gate".into()),
        OscType::Float(1.0), // default
        OscType::String("pan".into()),
        OscType::Float(0.0), // default
        OscType::String("press".into()),
        OscType::Float(0.0), // default
        OscType::String("slide".into()),
        OscType::Float(0.5), // default
        OscType::String("out".into()),
        OscType::Float(0.0), // default
    ];
    assert_eq!(reply.args, expected);
    server.quit();
}

#[test]
fn query_tree_detail_two_carries_a_full_node_info_per_entry() {
    // Detail 2 appends what `/node_query.reply` carries beyond the controls -- the maps
    // and the inferred bus lists -- so a client can build one record per node
    // out of the tree alone, with no follow-up `/node_query`.
    let server = Server::spawn();
    server.send(
        "/group_new",
        vec![OscType::Int(100), OscType::Int(0), OscType::Int(0)],
    );
    server.send(
        "/synth_new",
        vec![
            OscType::String("default".into()),
            OscType::Int(1001),
            OscType::Int(1),
            OscType::Int(100),
        ],
    );
    server.wait_for_order(100, &[1001]);
    server.send("/bus_set", vec![OscType::Int(3), OscType::Float(440.0)]);
    server.send(
        "/node_map",
        vec![
            OscType::Int(1001),
            OscType::String("freq".into()),
            OscType::Int(3),
        ],
    );

    // The same node, both ways: the tree entry must end exactly as /node_query.reply's
    // synth body does.
    server.send("/node_query", vec![OscType::Int(1001)]);
    let info = server.recv_until("/node_query.reply").args;
    server.send("/group_queryTree", vec![OscType::Int(100), OscType::Int(2)]);
    let tree = server.recv_until("/group_queryTree.reply").args;

    assert_eq!(tree[0], OscType::Int(2), "the detail level is echoed");
    // At detail 2 the queried group's own two modes follow its name, before
    // the first child: manual and sequential here, which is a group's default.
    assert_eq!(&tree[4..6], &[OscType::Int(0), OscType::Int(0)]);
    // /node_query.reply: id, parent, prev, next, isGroup, defName, then the payload.
    // The tree entry: id, -1 (synth marker), defName, then the same payload.
    assert_eq!(tree[6], OscType::Int(1001));
    assert_eq!(tree[7], OscType::Int(-1));
    assert_eq!(tree[8], OscType::String("default".into()));
    assert_eq!(&tree[9..], &info[6..], "same payload as /node_query.reply");
    // And that payload really carries the map, as (control, bus, audio) after
    // the three controls: freq is control 0, mapped to control bus 3.
    let maps = &info[info.len() - 5..info.len() - 2];
    assert_eq!(
        maps,
        &[OscType::Int(0), OscType::Int(3), OscType::Int(0)],
        "the /node_map binding is in the record: {info:?}"
    );
    server.quit();
}

#[test]
fn n_query_reports_an_absent_node_rather_than_failing() {
    // A node the server does not hold is a state, not a protocol error: the
    // record says so with isGroup = -1, so a batch of ids survives a dead one.
    let server = Server::spawn();
    server.send("/node_query", vec![OscType::Int(4242)]);
    let info = server.recv_until("/node_query.reply").args;
    assert_eq!(
        info,
        vec![
            OscType::Int(4242),
            OscType::Int(-1),
            OscType::Int(-1),
            OscType::Int(-1),
            OscType::Int(-1),
        ]
    );
    server.quit();
}

#[test]
fn dynamic_bus_indexes_are_reported_and_act_as_barriers() {
    let server = Server::spawn();
    // The In bus index comes from a signal: not statically analyzable.
    server.d_recv(&json!({
        "name": "dynread",
        "ugens": [
            {"kind": "Sine", "inputs": [{"const": 1.0}]},
            {"kind": "In", "inputs": [{"ugen": 0}]},
            {"kind": "Out", "inputs": [{"const": 0.0}, {"ugen": 1}]}
        ]
    }));
    server.d_recv(&src_def());
    server.d_recv(&master_def());
    server.send(
        "/group_new",
        vec![OscType::Int(100), OscType::Int(0), OscType::Int(0)],
    );
    server.send("/group_sortMode", vec![OscType::Int(100), OscType::Int(1)]);
    // master, then the barrier, then src: src->master would normally re-sort,
    // but nothing may cross the dynamic node, so the order must hold.
    for (name, id) in [("master", 1001), ("dynread", 1002), ("src", 1003)] {
        server.send(
            "/synth_new",
            vec![
                OscType::String(name.into()),
                OscType::Int(id),
                OscType::Int(1),
                OscType::Int(100),
            ],
        );
    }
    server.wait_for_order(100, &[1001, 1002, 1003]);

    server.send("/group_dumpGraph", vec![OscType::Int(100)]);
    let reply = server.recv_until("/group_dumpGraph.reply");
    let OscType::String(dump) = &reply.args[1] else {
        panic!("expected a string dump");
    };
    assert!(
        dump.contains("dynamic"),
        "dump must flag the barrier:\n{dump}"
    );
    assert!(dump.contains("group 100 (auto)"), "dump header:\n{dump}");
    server.quit();
}

/// **A bus index that is arithmetic over controls is static.** A def with one
/// `out` control writes its second channel on `out + 1`; that is a function
/// of the node's controls alone, so the node is sorted like any other -- its
/// reader goes after it, and follows it when `out` is set -- and is no
/// barrier.
#[test]
fn a_bus_index_worked_out_from_a_control_is_static() {
    let server = Server::spawn();
    for add in [
        json!({"kind": "Add", "inputs": [{"control": 0}, {"const": 1.0}]}),
        json!({"kind": "BinaryOpUGen", "op": "add",
               "inputs": [{"control": 0}, {"const": 1.0}]}),
    ] {
        let name = format!("pair.{}", add["kind"].as_str().unwrap());
        server.d_recv(&json!({
            "name": name,
            "controls": [{"name": "out", "default": 16.0}],
            "ugens": [
                {"kind": "Sine", "inputs": [{"const": 330.0}]},
                {"kind": "Out", "inputs": [{"control": 0}, {"ugen": 0}]},
                add,
                {"kind": "Out", "inputs": [{"ugen": 2}, {"ugen": 0}]}
            ]
        }));
        // Reads the pair's **second** channel at its default, bus 17.
        server.d_recv(&json!({
            "name": "second",
            "controls": [{"name": "in", "default": 17.0}],
            "ugens": [
                {"kind": "In", "inputs": [{"control": 0}]},
                {"kind": "Out", "inputs": [{"const": 0.0}, {"ugen": 0}]}
            ]
        }));
        server.send(
            "/group_new",
            vec![OscType::Int(100), OscType::Int(0), OscType::Int(0)],
        );
        server.send("/group_sortMode", vec![OscType::Int(100), OscType::Int(1)]);
        // Reader first, writer second: the edge has to move the writer up.
        for (def, id) in [("second", 1001), (name.as_str(), 1002)] {
            server.send(
                "/synth_new",
                vec![
                    OscType::String(def.into()),
                    OscType::Int(id),
                    OscType::Int(1),
                    OscType::Int(100),
                ],
            );
        }
        server.wait_for_order(100, &[1002, 1001]);
        server.send("/group_dumpGraph", vec![OscType::Int(100)]);
        let reply = server.recv_until("/group_dumpGraph.reply");
        let OscType::String(dump) = &reply.args[1] else {
            panic!("expected a string dump");
        };
        assert!(!dump.contains("dynamic"), "{name} is no barrier:\n{dump}");
        server.send("/node_free", vec![OscType::Int(100)]);
    }
    server.quit();
}

#[test]
fn feedback_cycles_keep_insertion_order() {
    let server = Server::spawn();
    // Two cross-coupled nodes: a reads 16 writes 17, b reads 17 writes 16.
    for (name, read, write) in [("xa", 16.0, 17.0), ("xb", 17.0, 16.0)] {
        server.d_recv(&json!({
            "name": name,
            "ugens": [
                {"kind": "In", "inputs": [{"const": read}]},
                {"kind": "Out", "inputs": [{"const": write}, {"ugen": 0}]}
            ]
        }));
    }
    server.d_recv(&src_def());
    server.send(
        "/group_new",
        vec![OscType::Int(100), OscType::Int(0), OscType::Int(0)],
    );
    server.send("/group_sortMode", vec![OscType::Int(100), OscType::Int(1)]);
    for (name, id) in [("xa", 1001), ("xb", 1002), ("src", 1003)] {
        server.send(
            "/synth_new",
            vec![
                OscType::String(name.into()),
                OscType::Int(id),
                OscType::Int(1),
                OscType::Int(100),
            ],
        );
    }
    // The source feeds the loop, so it sorts first; the cycle pair keeps
    // its insertion order (one block of feedback delay, by design).
    server.wait_for_order(100, &[1003, 1001, 1002]);

    // **a node of the cycle freed, what is left is sorted again**: the reader
    // of 17 was before its writer, which only the cycle allowed
    server.d_recv(&json!({
        "name": "xc",
        "ugens": [
            {"kind": "In", "inputs": [{"const": 17.0}]},
            {"kind": "Out", "inputs": [{"const": 18.0}, {"ugen": 0}]}
        ]
    }));
    server.d_recv(&json!({
        "name": "xd",
        "ugens": [
            {"kind": "In", "inputs": [{"const": 18.0}]},
            {"kind": "Out", "inputs": [{"const": 16.0}, {"ugen": 0}]}
        ]
    }));
    for id in [1001, 1002] {
        server.send("/node_free", vec![OscType::Int(id)]);
    }
    server.wait_for_order(100, &[1003]);
    for (name, id) in [("xc", 1004), ("xd", 1005), ("xa", 1006)] {
        server.send(
            "/synth_new",
            vec![
                OscType::String(name.into()),
                OscType::Int(id),
                OscType::Int(1),
                OscType::Int(100),
            ],
        );
    }
    server.wait_for_order(100, &[1003, 1004, 1005, 1006]);
    server.send("/node_free", vec![OscType::Int(1005)]);
    server.wait_for_order(100, &[1003, 1006, 1004]);
    server.quit();
}

#[test]
fn n_set_on_a_bus_control_resorts() {
    let mut server = Server::spawn();
    server.d_recv(&json!({
        "name": "srcvar",
        "controls": [{"name": "bus", "default": 20.0}],
        "ugens": [
            {"kind": "Sine", "inputs": [{"const": 330.0}]},
            {"kind": "Mul", "inputs": [{"ugen": 0}, {"const": 0.2}]},
            {"kind": "Out", "inputs": [{"control": 0}, {"ugen": 1}]}
        ]
    }));
    server.d_recv(&master_def());
    server.send(
        "/group_new",
        vec![OscType::Int(100), OscType::Int(0), OscType::Int(0)],
    );
    server.send("/group_sortMode", vec![OscType::Int(100), OscType::Int(1)]);
    for (name, id) in [("master", 1001), ("srcvar", 1002)] {
        server.send(
            "/synth_new",
            vec![
                OscType::String(name.into()),
                OscType::Int(id),
                OscType::Int(1),
                OscType::Int(100),
            ],
        );
    }
    // Writing bus 20, nobody listens: no dependency, insertion order holds.
    server.wait_for_order(100, &[1001, 1002]);
    assert!(server.render(20).iter().all(|s| *s == 0.0));

    // Retargeting the source onto the master's bus re-analyzes and re-sorts.
    server.send(
        "/node_set",
        vec![
            OscType::Int(1002),
            OscType::String("bus".into()),
            OscType::Float(16.0),
        ],
    );
    server.wait_for_order(100, &[1002, 1001]);
    let out = server.render(50);
    assert!(
        rms(&out[BLOCK_SIZE..]) > 0.1,
        "re-sorted chain must be audible"
    );
    server.quit();
}

/// The renderer shares the translator, so scores get auto-sorting too.
#[test]
fn nrt_scores_support_g_sort_mode() {
    use clausters::server::render::{OscScore, RenderConfig, render_to_vec};

    let msg = |addr: &str, args: Vec<OscType>| OscMessage {
        addr: addr.into(),
        args,
    };
    let events = vec![
        (
            0.0,
            vec![
                msg(
                    "/def_send",
                    vec![
                        OscType::String("synth".into()),
                        OscType::Blob(src_def().to_string().into_bytes()),
                    ],
                ),
                msg(
                    "/def_send",
                    vec![
                        OscType::String("synth".into()),
                        OscType::Blob(master_def().to_string().into_bytes()),
                    ],
                ),
                msg(
                    "/group_new",
                    vec![OscType::Int(100), OscType::Int(0), OscType::Int(0)],
                ),
                msg("/group_sortMode", vec![OscType::Int(100), OscType::Int(1)]),
                // Reversed on purpose, again.
                msg(
                    "/synth_new",
                    vec![
                        OscType::String("master".into()),
                        OscType::Int(1001),
                        OscType::Int(1),
                        OscType::Int(100),
                    ],
                ),
                msg(
                    "/synth_new",
                    vec![
                        OscType::String("src".into()),
                        OscType::Int(1002),
                        OscType::Int(1),
                        OscType::Int(100),
                    ],
                ),
            ],
        ),
        (0.1, vec![msg("/node_free", vec![OscType::Int(1001)])]),
    ];
    let score = OscScore::new(events).unwrap();
    let cfg = RenderConfig {
        sample_rate: SR as f64,
        channels: 1,
        ..RenderConfig::default()
    };
    let (out, _) = render_to_vec(&score, &cfg).expect("render must succeed");
    let expected = 0.2 * std::f32::consts::FRAC_1_SQRT_2;
    assert!(
        (rms(&out[BLOCK_SIZE..]) - expected).abs() < 0.005,
        "auto-sorted score must be audible offline: rms = {}",
        rms(&out[BLOCK_SIZE..])
    );
}

/// Faust synths expose their bus usage through the reserved out/in controls.
#[cfg(feature = "faust")]
#[test]
fn faust_synths_sort_by_their_reserved_buses() {
    let mut server = Server::spawn();
    server.d_recv(&master_def());
    server.send(
        "/def_send",
        vec![
            OscType::String("faust".into()),
            OscType::String("fsrc".into()),
            OscType::String("import(\"stdfaust.lib\"); process = os.osc(330) * 0.2;".into()),
        ],
    );
    assert_eq!(
        server.recv_until("/done").args[0],
        OscType::String("/def_send".into())
    );
    server.send(
        "/group_new",
        vec![OscType::Int(100), OscType::Int(0), OscType::Int(0)],
    );
    server.send("/group_sortMode", vec![OscType::Int(100), OscType::Int(1)]);
    // master first, then the Faust source writing bus 16: must sort first.
    server.send(
        "/synth_new",
        vec![
            OscType::String("master".into()),
            OscType::Int(1001),
            OscType::Int(1),
            OscType::Int(100),
        ],
    );
    server.send(
        "/synth_new",
        vec![
            OscType::String("fsrc".into()),
            OscType::Int(1002),
            OscType::Int(1),
            OscType::Int(100),
            OscType::String("out".into()),
            OscType::Float(16.0),
        ],
    );
    server.wait_for_order(100, &[1002, 1001]);
    let out = server.render(50);
    assert!(
        rms(&out[BLOCK_SIZE..]) > 0.1,
        "faust source must reach the master"
    );
    server.quit();
}

#[test]
fn n_query_reports_node_detail() {
    // `/node_query` -> `/node_query.reply`: per-node detail (parent, siblings, def, inferred
    // bus usage) and the group head/tail, beyond what `/group_queryTree` carries.
    let server = Server::spawn();
    server.d_recv(&src_def());
    server.d_recv(&fx_def());
    let group = 100;
    server.send(
        "/group_new",
        vec![OscType::Int(group), OscType::Int(1), OscType::Int(0)],
    );
    for (name, id) in [("src", 1000), ("fx", 1001)] {
        server.send(
            "/synth_new",
            vec![
                OscType::String(name.into()),
                OscType::Int(id),
                OscType::Int(1), // TAIL
                OscType::Int(group),
            ],
        );
    }

    server.send("/node_query", vec![OscType::Int(1001)]);
    let info = server.recv_until("/node_query.reply").args;
    assert_eq!(info[0], OscType::Int(1001)); // id
    assert_eq!(info[1], OscType::Int(group)); // parent
    assert_eq!(info[2], OscType::Int(1000)); // prev sibling (src)
    assert_eq!(info[3], OscType::Int(-1)); // next sibling
    assert_eq!(info[4], OscType::Int(0)); // not a group
    assert_eq!(info[5], OscType::String("fx".into())); // def name
    // fx reads bus 16 and writes it back; those are the last two args.
    assert_eq!(info[info.len() - 2], OscType::String("16".into())); // reads
    assert_eq!(info[info.len() - 1], OscType::String("16".into())); // writes

    server.send("/node_query", vec![OscType::Int(group)]);
    let g = server.recv_until("/node_query.reply").args;
    assert_eq!(g[4], OscType::Int(1)); // is a group
    assert_eq!(g[5], OscType::Int(1000)); // head
    assert_eq!(g[6], OscType::Int(1001)); // tail

    server.quit();
}

#[test]
fn a_named_group_is_reported_and_resolved_by_path() {
    // The name is a label on top of the id, so it must come back in every
    // report the server makes about the node -- and be resolvable to the id,
    // which is what the client actually commands with.
    let server = Server::spawn();
    server.send(
        "/group_new",
        vec![OscType::Int(100), OscType::Int(0), OscType::Int(0)],
    );
    server.send(
        "/group_new",
        vec![OscType::Int(101), OscType::Int(1), OscType::Int(100)],
    );
    server.send(
        "/group_name",
        vec![
            OscType::Int(100),
            OscType::String("mixer".into()),
            OscType::Int(101),
            OscType::String("drums".into()),
        ],
    );

    // Resolved by path -> the id.
    server.send("/group_query", vec![OscType::String("/mixer/drums".into())]);
    let reply = server.recv_until("/group_query.reply");
    assert_eq!(reply.args[0], OscType::String("/mixer/drums".into()));
    assert_eq!(reply.args[1], OscType::Int(101));

    // A path nothing answers to is a state, not a failure.
    server.send("/group_query", vec![OscType::String("/mixer/bass".into())]);
    assert_eq!(
        server.recv_until("/group_query.reply").args[1],
        OscType::Int(-1)
    );

    // `/node_query.reply`: the name is appended after the scsynth fields.
    server.send("/node_query", vec![OscType::Int(100)]);
    let info = server.recv_until("/node_query.reply").args;
    assert_eq!(info[4], OscType::Int(1)); // is a group
    assert_eq!(info[7], OscType::String("mixer".into()));

    // `/group_queryTree.reply`: every node is id, childCount, name.
    server.send("/group_queryTree", vec![OscType::Int(100), OscType::Int(0)]);
    let tree = server.recv_until("/group_queryTree.reply").args;
    assert_eq!(tree[1], OscType::Int(100));
    assert_eq!(tree[3], OscType::String("mixer".into()));
    assert_eq!(tree[4], OscType::Int(101));
    assert_eq!(tree[6], OscType::String("drums".into()));

    // `/group_dumpGraph`: the label shows next to the id.
    server.send("/group_dumpGraph", vec![OscType::Int(100)]);
    let dump = server.recv_until("/group_dumpGraph.reply").args;
    let OscType::String(text) = &dump[1] else {
        panic!("expected a string dump");
    };
    assert!(text.contains("group 100 \"mixer\""), "{text}");
    assert!(text.contains("101 group \"drums\""), "{text}");

    server.quit();
}

#[test]
fn a_rejected_group_name_fails_and_changes_nothing() {
    let server = Server::spawn();
    server.send(
        "/group_new",
        vec![OscType::Int(100), OscType::Int(0), OscType::Int(0)],
    );
    server.send(
        "/group_new",
        vec![OscType::Int(101), OscType::Int(0), OscType::Int(0)],
    );
    server.send(
        "/group_name",
        vec![OscType::Int(100), OscType::String("mixer".into())],
    );
    // Taken by a sibling.
    server.send(
        "/group_name",
        vec![OscType::Int(101), OscType::String("mixer".into())],
    );
    assert_eq!(
        server.recv_until("/fail").args[0],
        OscType::String("/group_name".into())
    );
    // All digits: it would speak for another node's id.
    server.send(
        "/group_name",
        vec![OscType::Int(101), OscType::String("100".into())],
    );
    assert_eq!(
        server.recv_until("/fail").args[0],
        OscType::String("/group_name".into())
    );
    // The path still resolves to the group that got there first.
    server.send("/group_query", vec![OscType::String("/mixer".into())]);
    assert_eq!(
        server.recv_until("/group_query.reply").args[1],
        OscType::Int(100)
    );
    server.quit();
}
