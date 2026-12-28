//! Another engine under a server that goes on: what the server holds is given
//! to the new one, what was in the old one ends, and time does not jump.

#![cfg(feature = "synth")]

use std::sync::{Arc, Mutex};

use clausters::osc::server::{OscServer, ServerInfo};
use clausters::rosc::{OscMessage, OscPacket, OscType, encoder};
use clausters::server::engine::{
    BLOCK_SIZE, DEFAULT_AUDIO_BUSES, DEFAULT_CONTROL_BUSES, Engine, EngineHandle, EngineSpec,
    engine_pair_of,
};

type Replies = Arc<Mutex<Vec<OscMessage>>>;

/// An engine of two outputs at `rate`, after the one behind `was`.
fn engine(rate: f32, workers: usize, was: Option<&EngineHandle>) -> (Engine, EngineHandle) {
    engine_pair_of(EngineSpec {
        sample_rate: rate,
        channels: 2,
        workers,
        ipc: None,
        audio_buses: DEFAULT_AUDIO_BUSES,
        control_buses: DEFAULT_CONTROL_BUSES,
        limits: Default::default(),
        after: was.map(EngineHandle::after),
    })
}

fn info(rate: f32) -> ServerInfo {
    ServerInfo {
        nominal_sample_rate: rate.into(),
        actual_sample_rate: rate.into(),
    }
}

struct Rig {
    server: OscServer,
    engine: Engine,
    replies: Replies,
}

impl Rig {
    /// A server an application holds, with a client that is notified.
    fn new(rate: f32) -> Self {
        let (engine, handle) = engine(rate, 0, None);
        let mut server = OscServer::embedded(info(rate), handle, 0.0);
        let replies = Replies::default();
        let to = Arc::clone(&replies);
        server.set_local_sink(
            1,
            Box::new(move |bytes| {
                if let Ok(OscPacket::Message(m)) = clausters::osc::decode_packet(bytes) {
                    to.lock().unwrap().push(m);
                }
            }),
        );
        let mut rig = Rig {
            server,
            engine,
            replies,
        };
        rig.send("/server_notify", vec![OscType::Int(1)]);
        rig
    }

    fn send(&mut self, addr: &str, args: Vec<OscType>) {
        let message = OscPacket::Message(OscMessage {
            addr: addr.into(),
            args,
        });
        self.server
            .serve_local(&encoder::encode(&message).unwrap(), 1);
    }

    /// `blocks` rendered, and the loudest sample of them.
    fn run(&mut self, blocks: usize) -> f32 {
        let mut out = vec![0.0; BLOCK_SIZE * 2];
        let mut peak = 0.0f32;
        for _ in 0..blocks {
            self.server.step();
            self.engine.process_block(&mut out);
            peak = out.iter().fold(peak, |peak, s| peak.max(s.abs()));
        }
        self.server.step();
        peak
    }

    /// Transport `k` rolls, over a group of its own.
    fn roll(&mut self, k: i32) {
        let args = [1000, 0, 0].map(OscType::Int).to_vec();
        self.send("/group_new", args);
        self.send("/transport_group", [k, 1000].map(OscType::Int).to_vec());
        self.send("/transport_play", vec![OscType::Int(k)]);
    }

    fn change(&mut self, rate: f32, workers: usize) {
        self.server.engine_stopped();
        let (engine, handle) = engine(rate, workers, Some(self.server.handle()));
        self.server.change_engine(info(rate), handle).unwrap();
        self.engine = engine;
    }

    /// What came to `addr` since it was last asked, everything else dropped.
    fn heard(&self, addr: &str) -> Vec<Vec<OscType>> {
        let all = std::mem::take(&mut *self.replies.lock().unwrap());
        (all.into_iter().filter(|m| m.addr == addr))
            .map(|m| m.args)
            .collect()
    }

    fn seconds(&self) -> f64 {
        let handle = self.server.handle();
        handle.current_samples() as f64 / f64::from(handle.sample_rate)
    }
}

fn synth(id: i32, target: i32) -> Vec<OscType> {
    vec![
        OscType::String("default".into()),
        OscType::Int(id),
        OscType::Int(0),
        OscType::Int(target),
    ]
}

#[test]
fn every_node_ends_and_its_id_is_free_again() {
    let mut rig = Rig::new(48_000.0);
    let group = vec![OscType::Int(1000), OscType::Int(0), OscType::Int(0)];
    rig.send("/group_new", group);
    rig.send("/synth_new", synth(1001, 1000));
    assert!(rig.run(20) > 0.0, "it sounds");
    rig.heard("");
    rig.change(48_000.0, 0);
    let ended: Vec<_> = (rig.heard("/node_end").into_iter())
        .map(|args| args[0].clone())
        .collect();
    assert_eq!(ended, [OscType::Int(1001), OscType::Int(1000)]);
    assert!(!rig.server.has_node(1001));
    assert_eq!(rig.run(20), 0.0, "nothing of the old engine sounds");
    // its defs are there, and the ids may be taken again
    rig.send("/synth_new", synth(1001, 0));
    assert!(rig.run(20) > 0.0, "a new node sounds on the new engine");
    assert!(rig.heard("/fail").is_empty());
}

#[test]
fn time_goes_on_at_the_new_rate() {
    let mut rig = Rig::new(48_000.0);
    rig.run(1000);
    let before = rig.seconds();
    rig.heard("");
    rig.change(44_100.0, 2);
    let after = rig.seconds();
    let block = BLOCK_SIZE as f64 / 44_100.0;
    assert!((0.0..block).contains(&(after - before)), "{before} {after}");
    let told = rig.heard("/server_query.reply");
    assert_eq!(told[0][5], OscType::Double(44_100.0), "the client is told");
    rig.run(1);
    assert!((rig.seconds() - after - block).abs() < 1e-9);
}

#[test]
fn a_transport_stands_where_it_stood_with_its_loop() {
    let mut rig = Rig::new(48_000.0);
    let long = |n: i64| OscType::Long(n);
    rig.send(
        "/transport_loop",
        vec![OscType::Int(1), long(4800), long(9600)],
    );
    rig.send("/transport_locateSample", vec![OscType::Int(1), long(5760)]);
    rig.roll(1);
    rig.run(10);
    let stood = (rig.server.handle().reading())
        .transport_reading(1)
        .unwrap()
        .position;
    assert_eq!(stood, 5760 + 640);
    rig.change(96_000.0, 0);
    rig.run(3);
    let now = rig.server.handle().reading().transport_reading(1).unwrap();
    assert_eq!(now.position, stood * 2, "the same place, and it stands");
    assert_eq!(now.clock, 0, "its clock has not run");
    rig.heard("");
    rig.send("/transport_query", vec![OscType::Int(1)]);
    let told = rig.heard("/transport_query.reply").remove(0);
    assert!(
        told.contains(&long(9600)) && told.contains(&long(19_200)),
        "{told:?}"
    );
    // it wraps there
    rig.roll(1);
    rig.run(150);
    let now = rig.server.handle().reading().transport_reading(1).unwrap();
    assert!((9600..19_200).contains(&now.position), "{}", now.position);
}

#[test]
fn the_buffers_are_the_new_engines_too() {
    let mut rig = Rig::new(48_000.0);
    let args = [7, 64, 1].map(OscType::Int).to_vec();
    rig.send("/buffer_alloc", args);
    for _ in 0..100 {
        std::thread::sleep(std::time::Duration::from_millis(5));
        rig.run(1);
        if rig.server.translator().buffers[7].is_some() {
            break;
        }
    }
    let held = |rig: &Rig| {
        rig.server.translator().buffers[7]
            .as_ref()
            .map(Arc::strong_count)
    };
    let before = held(&rig);
    assert!(before >= Some(2), "the server's and the engine's");
    rig.change(48_000.0, 0);
    rig.run(1);
    assert_eq!(
        held(&rig),
        before,
        "the new engine's in the old one's place"
    );
}

#[test]
fn a_midi_binding_plays_on_the_new_engine() {
    let mut rig = Rig::new(48_000.0);
    let bind = vec![OscType::Int(0), OscType::String("default".into())];
    rig.send("/midi_bind", bind);
    rig.run(2);
    rig.change(44_100.0, 0);
    // a note on of channel 0, as a MIDI 1.0 message in one word
    rig.send("/midi_ump", vec![OscType::Int(0x2090_4564)]);
    assert!(rig.run(40) > 0.0, "a note of the binding sounds");
}
