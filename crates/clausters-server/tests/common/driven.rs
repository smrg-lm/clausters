//! A session driven by the test: commands sent, replies read, blocks run when
//! the test says, and what the server says of its tree read beside what the
//! engine runs. Shared by the offline suites that ask whether the two agree.

use clausters::rosc::{OscMessage, OscPacket, OscType};
use clausters::server::nrtsession::{NrtSession, SessionConfig};

pub fn session(configure: impl FnOnce(&mut SessionConfig)) -> NrtSession {
    let mut config = SessionConfig {
        sample_rate: 48_000.0,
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

pub fn word(s: &str) -> OscType {
    OscType::String(s.into())
}

pub fn send(s: &NrtSession, addr: &str, args: Vec<OscType>) {
    assert!(s.send_msg(addr, args).expect("encode"), "ring full");
}

pub fn ints(s: &NrtSession, addr: &str, args: &[i32]) {
    send(s, addr, args.iter().copied().map(OscType::Int).collect());
}

pub fn synth(s: &NrtSession, def: &str, id: i32, target: i32) {
    let mut args = vec![word(def)];
    args.extend([id, 1, target].map(OscType::Int));
    send(s, "/synth_new", args);
}

pub fn replies(s: &NrtSession) -> Vec<OscMessage> {
    let mut buf = vec![0u8; 1 << 16];
    let mut all = Vec::new();
    while let Some(len) = s.poll_into(&mut buf) {
        if let Ok(OscPacket::Message(m)) = clausters::osc::decode_packet(&buf[..len]) {
            all.push(m);
        }
    }
    all
}

pub fn fails(s: &NrtSession) -> Vec<String> {
    replies(s)
        .into_iter()
        .filter(|m| m.addr == "/fail")
        .map(|m| format!("{:?}", m.args))
        .collect()
}

/// What sounds, the commands sent so far applied.
pub fn level(s: &mut NrtSession) -> f32 {
    s.settle_for(4);
    *s.run_to_vec(256).expect("runs").last().unwrap()
}

/// How many synths and groups the engine runs, and how many nodes the tree
/// the server answers has, the root among them.
pub fn counts(s: &mut NrtSession) -> (i32, i32, i32) {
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
pub fn tree_size(args: &[OscType]) -> i32 {
    1 + args[3..]
        .iter()
        .filter(|a| matches!(a, OscType::Int(id) if *id >= 100))
        .count() as i32
}
