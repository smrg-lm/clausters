//! The two rates of a server: the one it was started at, which its engine
//! computes at and everything measured in samples goes by -- a buffer it
//! allocates, a beat placed on the transport --, and the one its device is
//! measured to run at, a little off it, which is said and converts nothing.

use std::sync::Arc;
use std::time::Duration;

use clausters::osc::server::OscServer;
use clausters::rosc::{OscMessage, OscPacket, OscType, encoder};
use clausters::server::engine::{BLOCK_SIZE, Engine, engine_pair_full};
use clausters::server::ipc::{IpcPeer, Role, Segment};

/// What the engine was started at, and what its device takes samples at.
const RATE: f64 = 48_000.0;
const CARD: f64 = 48_002.5;
const PEER: u32 = 1;

struct Rig {
    engine: Engine,
    server: OscServer,
    client: IpcPeer,
}

fn rig() -> Rig {
    let segment = Segment::in_memory();
    let (engine, handle) = engine_pair_full(
        RATE as f32,
        2,
        0,
        Some(Arc::clone(&segment)),
        128,
        1024,
        clausters::dsp::Limits::default(),
    );
    // a minute and a half of callbacks of a card a little fast
    let mut meter = handle.rate_meter();
    for i in 0..90 * RATE as u64 / 1024 {
        let frame = i * 1024;
        meter.observe(frame as f64 / CARD, frame);
    }
    let mut server = OscServer::headless(handle, 0.0);
    server
        .attach_ipc(IpcPeer::new(Arc::clone(&segment), Role::Server))
        .unwrap();
    Rig {
        engine,
        server,
        client: IpcPeer::new(segment, Role::Client),
    }
}

impl Rig {
    /// Sends `addr args` and drives the server until a reply at `expect`.
    fn ask(&mut self, addr: &str, args: Vec<OscType>, expect: &str) -> OscMessage {
        let packet = encoder::encode(&OscPacket::Message(OscMessage {
            addr: addr.into(),
            args,
        }))
        .unwrap();
        assert!(self.client.push(PEER, &packet));
        let mut buf = vec![0u8; 65536];
        for _ in 0..500 {
            self.server.step();
            self.engine.process_block(&mut vec![0.0f32; BLOCK_SIZE * 2]);
            while let Some((_, len)) = self.client.try_pop(&mut buf) {
                if let Ok(OscPacket::Message(msg)) = clausters::osc::decode_packet(&buf[..len])
                    && msg.addr == expect
                {
                    return msg;
                }
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        panic!("no {expect} for {addr}");
    }
}

/// A buffer the server allocates holds samples at the engine's rate, so that
/// is the rate it carries -- the one everything comparing it to the engine
/// (a playback rate, a kernel's partitions) reads.
#[test]
fn an_allocated_buffer_carries_the_rate_the_engine_runs_at() {
    let mut rig = rig();
    rig.ask(
        "/buffer_alloc",
        vec![OscType::Int(0), OscType::Int(100), OscType::Int(1)],
        "/done",
    );
    let reply = rig.ask(
        "/buffer_query",
        vec![OscType::Int(0)],
        "/buffer_query.reply",
    );
    assert_eq!(reply.args[3], OscType::Float(RATE as f32), "{reply:?}");
}

/// A beat on the transport is `beat * rate / tempo` of the engine's samples:
/// at tempo 2, beat 2 is one second, which is `RATE` samples.
#[test]
fn a_beat_on_the_transport_is_placed_at_the_rate_the_engine_runs_at() {
    let mut rig = rig();
    rig.ask(
        "/transport_set",
        vec![OscType::Int(0), OscType::Long(0), OscType::Double(2.0)],
        "/done",
    );
    rig.ask(
        "/transport_locate",
        vec![OscType::Int(0), OscType::Double(2.0)],
        "/done",
    );
    let reply = rig.ask(
        "/transport_query",
        vec![OscType::Int(0)],
        "/transport_query.reply",
    );
    // `positionSample` is the eighth field.
    assert_eq!(reply.args[7], OscType::Long(RATE as i64), "{reply:?}");

    // And back: a sample position reads as the beat it is at that rate.
    rig.ask(
        "/transport_locateSample",
        vec![OscType::Int(0), OscType::Long(RATE as i64 / 2)],
        "/done",
    );
    let reply = rig.ask(
        "/transport_query",
        vec![OscType::Int(0)],
        "/transport_query.reply",
    );
    assert_eq!(reply.args[4], OscType::Double(1.0), "{reply:?}");
}

/// **What is said of the two**: the rate it was started at as it is, and the
/// card's as it is measured. The clock's reply says the first, which is what
/// a client turns its time into samples by.
#[test]
fn the_card_s_rate_is_said_beside_the_engine_s() {
    let mut rig = rig();
    for (ask, reply, nominal) in [
        ("/server_status", "/server_status.reply", 6),
        ("/server_query", "/server_query.reply", 4),
    ] {
        let said = rig.ask(ask, vec![], reply);
        assert_eq!(said.args[nominal], OscType::Double(RATE), "{said:?}");
        let OscType::Double(actual) = said.args[nominal + 1] else {
            panic!("{said:?}");
        };
        assert!((actual - CARD).abs() < 0.1, "{actual}");
    }
    let said = rig.ask("/clock_query", vec![], "/clock_query.reply");
    assert_eq!(said.args[1], OscType::Double(RATE), "{said:?}");
}
