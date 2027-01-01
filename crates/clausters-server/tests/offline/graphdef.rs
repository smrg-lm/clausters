//! GraphDef -- a persistent node-graph "program" instantiated as a wired
//! group with private buses and a named parameter surface. Translator-level:
//! a GraphDef expands into existing primitives (group + member synths +
//! `/node_map`), so we assert on the mirrored node tree and the resolved surface.

#![cfg(feature = "synth")]

use clausters::dsp::NUM_AUDIO_BUSES;
use clausters::node::AddAction;
use clausters::osc::graphdef::graph_audio_reserved;
use clausters::osc::translate::CmdTranslator;
use clausters::rosc::{OscMessage, OscType};
use clausters::server::engine::Cmd;

const SR: f32 = 48_000.0;

fn msg(addr: &str, args: Vec<OscType>) -> OscMessage {
    OscMessage {
        addr: addr.into(),
        args,
    }
}

fn run(t: &mut CmdTranslator, addr: &str, args: Vec<OscType>) -> Vec<Cmd> {
    let mut cmds = Vec::new();
    t.translate(&msg(addr, args), &mut cmds).unwrap();
    cmds
}

/// A source UGen def: writes its `level` (DC) to the audio bus named by `out`.
const GSRC: &str = r#"{
    "name": "gsrc",
    "controls": [{"name": "out", "default": 0.0}, {"name": "level", "default": 1.0}],
    "ugens": [{"kind": "Out", "inputs": [{"control": 0}, {"control": 1}]}]
}"#;

/// A sink UGen def: copies the audio bus `in` to the bus `out`.
const GSINK: &str = r#"{
    "name": "gsink",
    "controls": [{"name": "in", "default": 0.0}, {"name": "out", "default": 0.0}],
    "ugens": [
        {"kind": "In", "inputs": [{"control": 0}]},
        {"kind": "Out", "inputs": [{"control": 1}, {"ugen": 0}]}
    ]
}"#;

/// A two-member chain wired through one private audio bus "mix"; the surface
/// port "gain" maps to the source's `level`, defaulting to 0.5.
const CHAIN: &str = r#"{
    "name": "chain",
    "buses": [{"name": "mix", "rate": "audio"}],
    "members": [
        {"def": "gsrc", "controls": {"out": "mix"}},
        {"def": "gsink", "controls": {"in": "mix", "out": "OUT"}}
    ],
    "surface": {"gain": [{"member": 0, "control": "level"}]},
    "defaults": {"gain": 0.5}
}"#;

fn load_defs(t: &mut CmdTranslator) {
    t.d_recv(&[OscType::String(GSRC.into())]).unwrap();
    t.d_recv(&[OscType::String(GSINK.into())]).unwrap();
    t.d_graph(&[OscType::String(CHAIN.into())]).unwrap();
}

fn members(t: &CmdTranslator, group: i32) -> Vec<i32> {
    let nodes = &t.graph_instances.get(&group).unwrap().shared_nodes;
    (0..nodes.len()).map(|i| nodes[&i]).collect()
}

fn control(t: &CmdTranslator, id: i32, index: usize) -> f32 {
    t.mirror.synth_info(id).unwrap().1[index]
}

#[test]
fn graph_new_wires_members_to_private_buses() {
    let mut t = CmdTranslator::new(SR);
    load_defs(&mut t);
    run(
        &mut t,
        "/graph_new",
        vec![
            OscType::String("chain".into()),
            OscType::Int(500),
            OscType::Int(0),
            OscType::Int(0),
        ],
    );

    let m = members(&t, 500);
    assert_eq!(m.len(), 2);
    let (src, sink) = (m[0], m[1]);

    // The source writes to a private audio bus (top reserved range), and the
    // sink reads the *same* bus and writes to hardware bus 0 ("OUT").
    let mix = control(&t, src, 0); // gsrc.out
    assert!(
        mix as usize >= NUM_AUDIO_BUSES - graph_audio_reserved(NUM_AUDIO_BUSES),
        "mix bus {mix} is private"
    );
    assert_eq!(control(&t, sink, 0), mix); // gsink.in == mix
    assert_eq!(control(&t, sink, 1), 0.0); // gsink.out == OUT (bus 0)

    // The auto-sorted instance group orders the writer before the reader.
    assert_eq!(t.mirror.children(500).unwrap(), &[src, sink]);
}

#[test]
fn surface_default_reaches_the_mapped_member_control() {
    let mut t = CmdTranslator::new(SR);
    load_defs(&mut t);
    run(
        &mut t,
        "/graph_new",
        vec![
            OscType::String("chain".into()),
            OscType::Int(500),
            OscType::Int(0),
            OscType::Int(0),
        ],
    );
    // gsrc.level (index 1) defaults to 1.0 in the def, but the surface
    // default `gain=0.5` was applied through the port mapping.
    let src = members(&t, 500)[0];
    assert_eq!(control(&t, src, 1), 0.5);
}

#[test]
fn n_set_on_the_instance_resolves_against_the_surface() {
    let mut t = CmdTranslator::new(SR);
    load_defs(&mut t);
    run(
        &mut t,
        "/graph_new",
        vec![
            OscType::String("chain".into()),
            OscType::Int(500),
            OscType::Int(0),
            OscType::Int(0),
        ],
    );
    let src = members(&t, 500)[0];

    let cmds = run(
        &mut t,
        "/node_set",
        vec![
            OscType::Int(500),
            OscType::String("gain".into()),
            OscType::Float(0.8),
        ],
    );
    // The port "gain" routed to gsrc.level (index 1), never the member id.
    assert_eq!(control(&t, src, 1), 0.8);
    assert!(cmds.iter().any(|c| matches!(
        c,
        Cmd::SetControl { id, index, value } if *id == src && *index == 1 && *value == 0.8
    )));
}

#[test]
fn n_set_unknown_port_is_ignored() {
    let mut t = CmdTranslator::new(SR);
    load_defs(&mut t);
    run(
        &mut t,
        "/graph_new",
        vec![
            OscType::String("chain".into()),
            OscType::Int(500),
            OscType::Int(0),
            OscType::Int(0),
        ],
    );
    let cmds = run(
        &mut t,
        "/node_set",
        vec![
            OscType::Int(500),
            OscType::String("nonesuch".into()),
            OscType::Float(1.0),
        ],
    );
    assert!(cmds.is_empty());
}

#[test]
fn instantiation_port_override_beats_the_default() {
    let mut t = CmdTranslator::new(SR);
    load_defs(&mut t);
    run(
        &mut t,
        "/graph_new",
        vec![
            OscType::String("chain".into()),
            OscType::Int(500),
            OscType::Int(0),
            OscType::Int(0),
            OscType::String("gain".into()),
            OscType::Float(0.25),
        ],
    );
    let src = members(&t, 500)[0];
    assert_eq!(control(&t, src, 1), 0.25);
}

#[test]
fn free_reclaims_private_buses() {
    let mut t = CmdTranslator::new(SR);
    load_defs(&mut t);
    run(
        &mut t,
        "/graph_new",
        vec![
            OscType::String("chain".into()),
            OscType::Int(500),
            OscType::Int(0),
            OscType::Int(0),
        ],
    );
    run(&mut t, "/node_free", vec![OscType::Int(500)]);
    assert!(!t.graph_instances.contains_key(&500));

    // Every reclaimed bus is allocatable again: cycling instances far past
    // the reserved range's width (32 audio buses) never exhausts the pool.
    for i in 0..100 {
        let id = 501 + i;
        run(
            &mut t,
            "/graph_new",
            vec![
                OscType::String("chain".into()),
                OscType::Int(id),
                OscType::Int(0),
                OscType::Int(0),
            ],
        );
        assert!(t.graph_instances.contains_key(&id), "instance {id} built");
        run(&mut t, "/node_free", vec![OscType::Int(id)]);
        assert!(!t.graph_instances.contains_key(&id));
    }
}

#[test]
fn unknown_member_def_fails_atomically() {
    let mut t = CmdTranslator::new(SR);
    t.d_recv(&[OscType::String(GSRC.into())]).unwrap();
    // A graph referencing a missing member def.
    let bad = r#"{"name":"bad","members":[{"def":"missing"}]}"#;
    t.d_graph(&[OscType::String(bad.into())]).unwrap();

    let mut cmds = Vec::new();
    let res = t.translate(
        &msg(
            "/graph_new",
            vec![
                OscType::String("bad".into()),
                OscType::Int(600),
                OscType::Int(0),
                OscType::Int(0),
            ],
        ),
        &mut cmds,
    );
    assert!(res.is_err());
    // No partial instance, no group, no leaked commands.
    assert!(!t.graph_instances.contains_key(&600));
    assert!(t.mirror.get(600).is_none());
    assert!(cmds.is_empty());
}

#[test]
fn d_graph_rejects_bad_surface_and_bus_refs() {
    let mut t = CmdTranslator::new(SR);
    // Surface points at a member index that does not exist.
    let bad_surface = r#"{"name":"x","members":[],"surface":{"p":[{"member":3,"control":"y"}]}}"#;
    assert!(t.d_graph(&[OscType::String(bad_surface.into())]).is_err());
    // A member references an undeclared internal bus.
    let bad_bus = r#"{"name":"y","members":[{"def":"d","controls":{"out":"ghost"}}]}"#;
    assert!(t.d_graph(&[OscType::String(bad_bus.into())]).is_err());
}

// ---- per-voice partition (/graph_newVoice) ----

/// A per-voice oscillator: writes `Sine(freq) * level` to the bus `out`.
const VTONE: &str = r#"{
    "name": "vtone",
    "controls": [{"name": "out", "default": 0.0}, {"name": "freq", "default": 440.0}, {"name": "level", "default": 0.2}],
    "ugens": [
        {"kind": "Sine", "inputs": [{"control": 1}]},
        {"kind": "Mul", "inputs": [{"ugen": 0}, {"control": 2}]},
        {"kind": "Out", "inputs": [{"control": 0}, {"ugen": 1}]}
    ]
}"#;

/// A shared mixer: reads the bus `in`, scales by `gain`, writes to hardware 0.
const VGAIN: &str = r#"{
    "name": "vgain",
    "controls": [{"name": "in", "default": 0.0}, {"name": "gain", "default": 0.4}],
    "ugens": [
        {"kind": "In", "inputs": [{"control": 0}]},
        {"kind": "Mul", "inputs": [{"ugen": 0}, {"control": 1}]},
        {"kind": "Out", "inputs": [{"const": 0.0}, {"ugen": 0}]}
    ]
}"#;

/// A polyphonic instrument: a shared mixer (member 0) + a per-voice oscillator
/// (member 1, `voice: true`). `gain` is a shared port; `freq`/`amp` are voice
/// ports (so they apply per `/graph_newVoice`).
const POLY: &str = r#"{
    "name": "poly",
    "buses": [{"name": "mix", "rate": "audio"}],
    "members": [
        {"def": "vgain", "controls": {"in": "mix"}},
        {"def": "vtone", "controls": {"out": "mix"}, "voice": true}
    ],
    "surface": {
        "gain": [{"member": 0, "control": "gain"}],
        "freq": [{"member": 1, "control": "freq"}],
        "amp":  [{"member": 1, "control": "level"}]
    },
    "defaults": {"gain": 0.4, "amp": 0.2}
}"#;

fn load_poly(t: &mut CmdTranslator) {
    t.d_recv(&[OscType::String(VTONE.into())]).unwrap();
    t.d_recv(&[OscType::String(VGAIN.into())]).unwrap();
    t.d_graph(&[OscType::String(POLY.into())]).unwrap();
}

/// The single tone node a voice is: a slot of one member has no group.
fn voice_tone(t: &CmdTranslator, voice: i32) -> i32 {
    assert!(t.mirror.children(voice).is_none(), "the voice is its node");
    voice
}

/// **A slot of one member is that member**, where the group of several would
/// be: the instance's child, answering the slot's ports and giving its id back
/// when it is freed. One whose def acts on the nodes around it when it ends
/// keeps a group, so what it reaches is the slot and not the instance.
#[test]
fn a_slot_of_one_member_has_no_group_around_it() {
    let mut t = CmdTranslator::new(SR);
    load_poly(&mut t);
    let ends = VTONE.replace("vtone", "vends").replace(
        r#"{"kind": "Sine", "inputs": [{"control": 1}]},"#,
        r#"{"kind": "Line", "inputs": [{"const": 1.0}, {"const": 0.0}, {"const": 0.1}, {"const": DONE}]},"#,
    );
    let inner = r#"{"name": "pair", "buses": [{"name": "mix", "rate": "audio", "external": true}],
        "members": [{"def": "vtone", "controls": {"out": "mix"}}],
        "surface": {"freq": [{"member": 0, "control": "freq"}]}}"#;
    t.d_graph(&[OscType::String(inner.into())]).unwrap();
    let held = r#"{"name": "held", "buses": [{"name": "mix", "rate": "audio"}],
        "members": [{"def": "", "open": true, "slot": "fx", "controls": {"out": "mix"}},
                    {"def": "pair", "kind": "graph", "slot": "graphs", "controls": {"mix": "mix"}}]}"#;
    t.d_graph(&[OscType::String(held.into())]).unwrap();
    let mut cmds = Vec::new();
    t.new_graph("held", 700, AddAction::Tail, 0, &[], &mut cmds)
        .unwrap();
    for (id, done, grouped) in [(710, "2.0", false), (711, "14.0", true)] {
        let def = ends.replace("DONE", done);
        t.d_recv(&[OscType::String(def)]).unwrap();
        t.add_slot(700, "fx", id, Some("vends"), &[], &mut cmds)
            .unwrap();
        assert_eq!(t.mirror.children(id).is_some(), grouped, "done {done}");
        assert_eq!(t.mirror.parent(id), Some(700));
    }
    // a slot that is one graph is the graph: no group around it, its ports
    // its own, and freeing it forgets both
    t.add_slot(
        700,
        "graphs",
        720,
        None,
        &[("freq".into(), 330.0)],
        &mut cmds,
    )
    .unwrap();
    let tone = t.mirror.children(720).unwrap()[0];
    assert!(t.mirror.children(tone).is_none(), "the graph's own member");
    assert_eq!(t.graph_port_value(720, "freq"), Some(330.0));
    assert!(t.graph_instances.contains_key(&720) && t.graph_voices.contains_key(&720));
    t.free_node(720, &mut cmds);
    assert!(!t.is_graph(720));
    assert!(!t.graph_instances[&700].voices.contains(&720));
}

/// **A graph is given its external buses by whoever makes it**: named among
/// the ports, the bus is the caller's, so the instance takes none for it and
/// gives none back, and one past the buses there are refuses the graph.
#[test]
fn a_graph_made_is_given_its_external_bus() {
    let mut t = CmdTranslator::new(SR);
    load_poly(&mut t);
    let pair = r#"{"name": "pair",
        "buses": [{"name": "mix", "rate": "audio", "channels": 2, "external": true},
                  {"name": "own", "rate": "audio"}],
        "members": [{"def": "vtone", "controls": {"out": "mix:1"}}],
        "surface": {"freq": [{"member": 0, "control": "freq"}]}}"#;
    t.d_graph(&[OscType::String(pair.into())]).unwrap();
    let mut cmds = Vec::new();
    let ports = [("mix".to_string(), 40.0), ("freq".to_string(), 330.0)];
    t.new_graph("pair", 700, AddAction::Tail, 0, &ports, &mut cmds)
        .unwrap();
    let inst = &t.graph_instances[&700];
    let (tone, taken) = (inst.shared_nodes[&0], inst.audio_buses.len());
    assert_eq!((control(&t, tone, 0), control(&t, tone, 1)), (41.0, 330.0));
    assert_eq!(taken, 1, "its own bus and not the one given");
    // given none, it takes one as any other
    t.new_graph("pair", 701, AddAction::Tail, 0, &[], &mut cmds)
        .unwrap();
    assert_eq!(t.graph_instances[&701].audio_buses.len(), 2);
    for past in [-1.0, NUM_AUDIO_BUSES as f32 - 1.0, f32::NAN] {
        let ports = [("mix".to_string(), past)];
        let refused = t.new_graph("pair", 702, AddAction::Tail, 0, &ports, &mut cmds);
        assert!(refused.unwrap_err().contains("bus 'mix'"), "{past}");
        assert!(t.mirror.get(702).is_none());
    }
}

/// **A slot is sorted once its ports are set**, and not as each is: a copy of
/// what an effect is given, the effect and what blends the two are a cycle on
/// one bus, which keeps the order they were declared in, and a sort of them
/// with the copy's bus not given yet would leave the copy last.
#[test]
fn a_slot_is_sorted_with_its_ports_set() {
    let mut t = CmdTranslator::new(SR);
    for def in [
        r#"{"name": "keep",
            "controls": [{"name": "io", "default": 0.0}, {"name": "dry", "default": 0.0}],
            "ugens": [{"kind": "In", "inputs": [{"control": 0}]},
                      {"kind": "Out", "inputs": [{"control": 1}, {"ugen": 0}]}]}"#,
        r#"{"name": "work", "controls": [{"name": "io", "default": 0.0}],
            "ugens": [{"kind": "In", "inputs": [{"control": 0}]},
                      {"kind": "ReplaceOut", "inputs": [{"control": 0}, {"ugen": 0}]}]}"#,
        r#"{"name": "blend",
            "controls": [{"name": "io", "default": 0.0}, {"name": "dry", "default": 0.0}],
            "ugens": [{"kind": "In", "inputs": [{"control": 0}]},
                      {"kind": "In", "inputs": [{"control": 1}]},
                      {"kind": "Add", "inputs": [{"ugen": 0}, {"ugen": 1}]},
                      {"kind": "ReplaceOut", "inputs": [{"control": 0}, {"ugen": 2}]}]}"#,
    ] {
        t.define_synth(serde_json::from_str(def).unwrap()).unwrap();
    }
    let chain = r#"{"name": "chain", "buses": [{"name": "mix", "rate": "audio"}],
        "members": [{"def": "keep", "slot": "fx", "controls": {"io": "mix"}},
                    {"def": "work", "slot": "fx", "controls": {"io": "mix"}},
                    {"def": "blend", "slot": "fx", "controls": {"io": "mix"}}],
        "surface": {"fx/dry": [{"member": 0, "control": "dry"},
                               {"member": 2, "control": "dry"}]}}"#;
    t.d_graph(&[OscType::String(chain.into())]).unwrap();
    let mut cmds = Vec::new();
    t.new_graph("chain", 700, AddAction::Tail, 0, &[], &mut cmds)
        .unwrap();
    let ports = [("fx/dry".to_string(), 40.0)];
    t.add_slot(700, "fx", 701, None, &ports, &mut cmds).unwrap();
    let order: Vec<_> = (t.mirror.children(701).unwrap().iter())
        .map(|id| t.mirror.synth_info(*id).unwrap().0.to_string())
        .collect();
    assert_eq!(order, ["keep", "work", "blend"]);
}

#[test]
fn graph_new_only_instantiates_shared_members() {
    let mut t = CmdTranslator::new(SR);
    load_poly(&mut t);
    run(
        &mut t,
        "/graph_new",
        vec![
            OscType::String("poly".into()),
            OscType::Int(700),
            OscType::Int(0),
            OscType::Int(0),
        ],
    );

    let inst = t.graph_instances.get(&700).unwrap();
    // Only the shared mixer (member 0); the per-voice osc is absent until /graph_newVoice.
    assert_eq!(inst.shared_nodes.len(), 1);
    assert!(inst.shared_nodes.contains_key(&0));
    assert!(inst.voices.is_empty());
    // The shared port resolved; the voice ports did not (no voice yet).
    assert!(inst.surface.contains_key("gain"));
    assert!(!inst.surface.contains_key("freq"));
}

#[test]
fn graph_voice_spawns_a_wired_voice_with_its_surface() {
    let mut t = CmdTranslator::new(SR);
    load_poly(&mut t);
    run(
        &mut t,
        "/graph_new",
        vec![
            OscType::String("poly".into()),
            OscType::Int(700),
            OscType::Int(0),
            OscType::Int(0),
        ],
    );
    let mix = control(&t, t.graph_instances.get(&700).unwrap().shared_nodes[&0], 0); // vgain.in

    run(
        &mut t,
        "/graph_newVoice",
        vec![
            OscType::Int(700),
            OscType::Int(710),
            OscType::String("freq".into()),
            OscType::Float(330.0),
        ],
    );

    assert!(t.graph_voices.contains_key(&710));
    assert_eq!(t.graph_voices.get(&710).unwrap().instance, 700);
    assert!(t.graph_instances.get(&700).unwrap().voices.contains(&710));

    let tone = voice_tone(&t, 710);
    assert_eq!(control(&t, tone, 0), mix); // vtone.out wired to the shared mix bus
    assert_eq!(control(&t, tone, 1), 330.0); // freq port override
    assert_eq!(control(&t, tone, 2), 0.2); // amp port default -> level
}

#[test]
fn n_set_on_a_voice_resolves_against_its_surface() {
    let mut t = CmdTranslator::new(SR);
    load_poly(&mut t);
    run(
        &mut t,
        "/graph_new",
        vec![
            OscType::String("poly".into()),
            OscType::Int(700),
            OscType::Int(0),
            OscType::Int(0),
        ],
    );
    run(
        &mut t,
        "/graph_newVoice",
        vec![OscType::Int(700), OscType::Int(710)],
    );
    let tone = voice_tone(&t, 710);

    run(
        &mut t,
        "/node_set",
        vec![
            OscType::Int(710),
            OscType::String("freq".into()),
            OscType::Float(550.0),
        ],
    );
    assert_eq!(control(&t, tone, 1), 550.0);
}

#[test]
fn graph_voice_needs_voice_members_and_a_live_instance() {
    let mut t = CmdTranslator::new(SR);
    load_defs(&mut t); // the voice-less "chain"
    load_poly(&mut t);
    run(
        &mut t,
        "/graph_new",
        vec![
            OscType::String("chain".into()),
            OscType::Int(500),
            OscType::Int(0),
            OscType::Int(0),
        ],
    );

    let mut cmds = Vec::new();
    // "chain" has no voice members.
    assert!(
        t.translate(
            &msg("/graph_newVoice", vec![OscType::Int(500), OscType::Int(-1)]),
            &mut cmds
        )
        .is_err()
    );
    // unknown instance.
    assert!(
        t.translate(
            &msg("/graph_newVoice", vec![OscType::Int(999), OscType::Int(-1)]),
            &mut cmds
        )
        .is_err()
    );
}

#[test]
fn freeing_a_voice_and_the_instance_cleans_up() {
    let mut t = CmdTranslator::new(SR);
    load_poly(&mut t);
    run(
        &mut t,
        "/graph_new",
        vec![
            OscType::String("poly".into()),
            OscType::Int(700),
            OscType::Int(0),
            OscType::Int(0),
        ],
    );
    run(
        &mut t,
        "/graph_newVoice",
        vec![OscType::Int(700), OscType::Int(710)],
    );
    run(
        &mut t,
        "/graph_newVoice",
        vec![OscType::Int(700), OscType::Int(711)],
    );

    // Free one voice: it leaves graph_voices and the instance's set.
    run(&mut t, "/node_free", vec![OscType::Int(710)]);
    assert!(!t.graph_voices.contains_key(&710));
    assert!(!t.graph_instances.get(&700).unwrap().voices.contains(&710));

    // Free the instance: it takes the remaining voice with it.
    run(&mut t, "/node_free", vec![OscType::Int(700)]);
    assert!(!t.graph_instances.contains_key(&700));
    assert!(!t.graph_voices.contains_key(&711));
}

#[test]
fn d_graph_rejects_a_port_mixing_shared_and_voice_members() {
    let mut t = CmdTranslator::new(SR);
    let bad = r#"{"name":"mix","members":[{"def":"a"},{"def":"b","voice":true}],
                  "surface":{"p":[{"member":0,"control":"x"},{"member":1,"control":"y"}]}}"#;
    assert!(t.d_graph(&[OscType::String(bad.into())]).is_err());
}

// ---- MIDI binding a GraphDef ----

#[test]
fn midi_bind_to_a_graphdef_plays_voices() {
    use clausters::midi::ChannelVoiceMessage::{NoteOff, NoteOn};
    use clausters::midi::convert;

    let mut t = CmdTranslator::new(SR);
    load_poly(&mut t);

    // Binding spawns the shared instance.
    run(
        &mut t,
        "/midi_bind",
        vec![OscType::Int(0), OscType::String("poly".into())],
    );
    assert_eq!(t.graph_instances.len(), 1);
    let instance = *t.graph_instances.keys().next().unwrap();

    // A note spawns a voice into that instance; freq follows the note.
    let mut cmds = Vec::new();
    t.translate_midi(
        NoteOn {
            channel: 0,
            note: 69,
            velocity: 100,
        },
        &mut cmds,
    )
    .unwrap();
    assert_eq!(t.graph_voices.len(), 1);
    let voice = *t.graph_voices.keys().next().unwrap();
    assert_eq!(t.graph_voices.get(&voice).unwrap().instance, instance);
    let tone = voice_tone(&t, voice);
    assert!((control(&t, tone, 1) - convert::midi2freq(69.0)).abs() < 1e-3); // A4 = 440

    // Note off frees the voice.
    cmds.clear();
    t.translate_midi(
        NoteOff {
            channel: 0,
            note: 69,
            velocity: 0,
        },
        &mut cmds,
    )
    .unwrap();
    assert!(t.graph_voices.is_empty());

    // Unbind frees the shared instance.
    cmds.clear();
    t.translate(&msg("/midi_unbind", vec![OscType::Int(0)]), &mut cmds)
        .unwrap();
    assert!(t.graph_instances.is_empty());
}

/// `/def_query` reports a GraphDef's **ports** -- the named surface, which
/// is what a level-1 patch wires -- each with its default and the inner targets
/// it drives, scaling included. Built at the translator, where the def tables
/// live; the server handler is a thin dispatch over this.
#[test]
fn def_info_reports_graph_ports_with_their_targets() {
    let mut t = CmdTranslator::new(SR);
    load_defs(&mut t);

    let infos = t.def_info(Some(&["chain".to_string()]));
    assert_eq!(infos.len(), 1);
    let a = &infos[0];
    assert_eq!(a[0], OscType::String("chain".into()));
    assert_eq!(a[1], OscType::String("graph".into()));
    assert_eq!(a[2], OscType::Int(1), "one surface port");
    // the port's control record (its name, default and rate first), then
    // numTargets and (member, control, mul, add).
    assert_eq!(a[3], OscType::String("gain".into()));
    assert_eq!(a[4], OscType::Float(0.5), "the def's declared default");
    assert_eq!(a[5], OscType::String("kr".into()));
    assert_eq!(a[16], OscType::Int(1), "one target");
    assert_eq!(a[17], OscType::Int(0), "member 0 (gsrc)");
    assert_eq!(a[18], OscType::String("level".into()));
    assert_eq!(a[19], OscType::Float(1.0), "identity mul");
    assert_eq!(a[20], OscType::Float(0.0), "identity add");
}

/// The listing form spans all three families at once: the member UGen defs and
/// the GraphDef built over them come back from one query, each tagged.
#[test]
fn def_info_lists_every_family_together() {
    let mut t = CmdTranslator::new(SR);
    load_defs(&mut t);

    let by_name: std::collections::HashMap<String, String> = t
        .def_info(None)
        .iter()
        .map(|a| match (&a[0], &a[1]) {
            (OscType::String(n), OscType::String(f)) => (n.clone(), f.clone()),
            other => panic!("expected (name, family), got {other:?}"),
        })
        .collect();

    assert_eq!(by_name.get("gsrc").map(String::as_str), Some("synth"));
    assert_eq!(by_name.get("gsink").map(String::as_str), Some("synth"));
    assert_eq!(by_name.get("chain").map(String::as_str), Some("graph"));
}

// --- Nesting and slots: a member may be another graph, and a member there is
// a changing number of has a name.

/// A graph over one source, with its output bus **provided by whoever
/// instantiates it** and its `level` re-exported as `gain`. This is the shape
/// every nested graph of a multitrack has: it does not decide where it goes.
const VOICE_CHAIN: &str = r#"{
    "name": "sub",
    "buses": [{"name": "out", "rate": "audio", "external": true}],
    "members": [{"def": "gsrc", "controls": {"out": "out"}}],
    "surface": {"gain": [{"member": 0, "control": "level"}]},
    "defaults": {"gain": 0.25}
}"#;

/// A graph whose members are: a shared sink reading a private bus, and a
/// **slot** named `parts` whose members are nested `sub` graphs writing into
/// that same bus. A track holding clips is exactly this shape.
const HOST: &str = r#"{
    "name": "host",
    "buses": [{"name": "mix", "rate": "audio"}],
    "members": [
        {"def": "gsink", "controls": {"in": "mix", "out": "OUT"}},
        {"def": "sub", "kind": "graph", "slot": "parts", "controls": {"out": "mix"}}
    ],
    "surface": {"part/gain": [{"member": 1, "port": "gain", "mul": 2.0}]},
    "defaults": {"part/gain": 0.5}
}"#;

/// A graph with a nested graph among its **shared** members, so nesting is
/// exercised without a slot in the way.
const FIXED: &str = r#"{
    "name": "fixed",
    "buses": [{"name": "mix", "rate": "audio"}],
    "members": [
        {"def": "gsink", "controls": {"in": "mix", "out": "OUT"}},
        {"def": "sub", "kind": "graph", "controls": {"out": "mix"}}
    ],
    "surface": {"inner/gain": [{"member": 1, "port": "gain"}]}
}"#;

fn load_nested(t: &mut CmdTranslator) {
    t.d_recv(&[OscType::String(GSRC.into())]).unwrap();
    t.d_recv(&[OscType::String(GSINK.into())]).unwrap();
    t.d_graph(&[OscType::String(VOICE_CHAIN.into())]).unwrap();
    t.d_graph(&[OscType::String(HOST.into())]).unwrap();
    t.d_graph(&[OscType::String(FIXED.into())]).unwrap();
}

/// **A member may be another graph, and its output is the parent's bus.** The
/// child does not invent where it goes: the parent names one of its own buses
/// and hands it over, which is what makes one `sub` usable everywhere.
#[test]
fn a_nested_graph_writes_to_the_bus_its_parent_named() {
    let mut t = CmdTranslator::new(SR);
    load_nested(&mut t);
    run(
        &mut t,
        "/graph_new",
        vec![
            OscType::String("fixed".into()),
            OscType::Int(600),
            OscType::Int(0),
            OscType::Int(0),
        ],
    );
    let inst = t.graph_instances.get(&600).unwrap();
    let sink = inst.shared_nodes[&0];
    let child = inst.children[&1];
    let mix = control(&t, sink, 0); // gsink.in

    let inner = t.graph_instances.get(&child).unwrap().shared_nodes[&0];
    assert_eq!(
        control(&t, inner, 0),
        mix,
        "the child writes into the parent's bus"
    );
    // The child is a subgroup of the instance, and the sort put the writer
    // before the reader that reads it.
    assert_eq!(t.mirror.children(600).unwrap(), &[child, sink]);
}

/// **The groups a graph makes have names**: a nested graph its def's, and
/// which one it is where several are of one def, and what a slot is given the
/// slot's and its id, until a client calls it something else.
#[test]
fn the_groups_a_graph_makes_are_named() {
    let mut t = CmdTranslator::new(SR);
    load_nested(&mut t);
    let pair = FIXED
        .replace("\"fixed\"", "\"pair\"")
        .replace("gsink", "sub")
        .replace(
            "\"in\": \"mix\", \"out\": \"OUT\"}",
            "\"out\": \"OUT\"}, \"kind\": \"graph\"",
        );
    t.d_graph(&[OscType::String(pair)]).unwrap();
    for (name, id) in [("fixed", 600), ("pair", 700), ("host", 800)] {
        let made = [name.into(), OscType::Int(id), 0.into(), 0.into()];
        run(&mut t, "/graph_new", made.to_vec());
    }
    let slot = [OscType::Int(800), "parts".into(), OscType::Int(801)];
    run(&mut t, "/graph_addSlot", slot.to_vec());
    let children = |t: &CmdTranslator, id: i32| t.graph_instances[&id].children.clone();
    let path = |t: &CmdTranslator, id: i32| t.mirror.path_of(id).unwrap();
    assert_eq!(path(&t, children(&t, 600)[&1]), "/600/sub");
    let two = children(&t, 700);
    assert_eq!(path(&t, two[&0]), "/700/sub:0");
    assert_eq!(path(&t, two[&1]), "/700/sub:1");
    assert_eq!(path(&t, 801), "/800/parts:801");
    let renamed = [OscType::Int(801), "intro".into()];
    run(&mut t, "/group_name", renamed.to_vec());
    assert_eq!(path(&t, 801), "/800/intro");
}

/// **A re-exported port is one `/node_set`, and the two scalings compose.** The
/// nesting is of authoring: what a port resolves to is the control of a node,
/// however many levels down it was written.
#[test]
fn a_port_re_exported_from_a_child_reaches_its_control() {
    let mut t = CmdTranslator::new(SR);
    load_nested(&mut t);
    run(
        &mut t,
        "/graph_new",
        vec![
            OscType::String("fixed".into()),
            OscType::Int(600),
            OscType::Int(0),
            OscType::Int(0),
        ],
    );
    let child = t.graph_instances.get(&600).unwrap().children[&1];
    let inner = t.graph_instances.get(&child).unwrap().shared_nodes[&0];
    // The child's own default reached it when the child was built.
    assert_eq!(control(&t, inner, 1), 0.25);

    run(
        &mut t,
        "/node_set",
        vec![
            OscType::Int(600),
            OscType::String("inner/gain".into()),
            OscType::Float(0.75),
        ],
    );
    assert_eq!(control(&t, inner, 1), 0.75, "through the parent's port");
}

/// **A slot is a member there is a changing number of**, and each one is built
/// against the instance's own buses. Two clips on a track are two of these.
#[test]
fn a_slot_can_be_added_more_than_once_and_each_is_wired() {
    let mut t = CmdTranslator::new(SR);
    load_nested(&mut t);
    run(
        &mut t,
        "/graph_new",
        vec![
            OscType::String("host".into()),
            OscType::Int(700),
            OscType::Int(0),
            OscType::Int(0),
        ],
    );
    let sink = t.graph_instances.get(&700).unwrap().shared_nodes[&0];
    let mix = control(&t, sink, 0);

    for id in [710, 711] {
        run(
            &mut t,
            "/graph_addSlot",
            vec![
                OscType::Int(700),
                OscType::String("parts".into()),
                OscType::Int(id),
            ],
        );
    }
    assert_eq!(t.graph_instances.get(&700).unwrap().voices.len(), 2);
    for id in [710, 711] {
        let slot = t.graph_voices.get(&id).unwrap();
        assert_eq!(slot.slot, "parts");
        let child = slot.children[&1];
        let inner = t.graph_instances.get(&child).unwrap().shared_nodes[&0];
        assert_eq!(
            control(&t, inner, 0),
            mix,
            "wired to the instance's own bus"
        );
        // The slot default 0.5 through `mul: 2.0`.
        assert_eq!(control(&t, inner, 1), 1.0);
    }
}

/// **Freeing a slot frees what was nested inside it**, bookkeeping included:
/// the private buses a nested graph took are the thing nobody would notice
/// leaking.
#[test]
fn freeing_a_slot_reclaims_what_was_nested_in_it() {
    let mut t = CmdTranslator::new(SR);
    load_nested(&mut t);
    run(
        &mut t,
        "/graph_new",
        vec![
            OscType::String("host".into()),
            OscType::Int(700),
            OscType::Int(0),
            OscType::Int(0),
        ],
    );
    run(
        &mut t,
        "/graph_addSlot",
        vec![
            OscType::Int(700),
            OscType::String("parts".into()),
            OscType::Int(710),
        ],
    );
    let child = t.graph_voices.get(&710).unwrap().children[&1];
    assert!(t.graph_instances.contains_key(&child));

    run(&mut t, "/node_free", vec![OscType::Int(710)]);
    assert!(!t.graph_voices.contains_key(&710));
    assert!(
        !t.graph_instances.contains_key(&child),
        "the graph nested in the slot went with it"
    );
    assert!(t.graph_instances.get(&700).unwrap().voices.is_empty());

    // And freeing the whole instance takes its remaining bookkeeping.
    run(&mut t, "/node_free", vec![OscType::Int(700)]);
    assert!(!t.graph_instances.contains_key(&700));
}

/// Two `host` instances, each with a `parts` slot in it: two tracks of one def,
/// and a clip on the first.
fn two_hosts(t: &mut CmdTranslator) {
    for id in [700, 800] {
        run(
            t,
            "/graph_new",
            vec![
                OscType::String("host".into()),
                OscType::Int(id),
                OscType::Int(0),
                OscType::Int(0),
            ],
        );
    }
    run(
        t,
        "/graph_addSlot",
        vec![
            OscType::Int(700),
            OscType::String("parts".into()),
            OscType::Int(710),
        ],
    );
}

/// **A moved slot writes the bus of the instance it moved into**, and is the
/// same nodes it was: the nested graph inside it is re-wired rather than made
/// again, and a port set on it before the move still holds after.
#[test]
fn a_moved_slot_is_wired_to_its_new_instance_and_keeps_its_nodes() {
    let mut t = CmdTranslator::new(SR);
    load_nested(&mut t);
    two_hosts(&mut t);
    let mix_of = |t: &CmdTranslator, id: i32| {
        let sink = t.graph_instances.get(&id).unwrap().shared_nodes[&0];
        control(t, sink, 0)
    };
    let (first, second) = (mix_of(&t, 700), mix_of(&t, 800));
    assert_ne!(first, second, "two instances, two private buses");

    let child = t.graph_voices.get(&710).unwrap().children[&1];
    let inner = t.graph_instances.get(&child).unwrap().shared_nodes[&0];
    assert_eq!(control(&t, inner, 0), first);
    run(
        &mut t,
        "/node_set",
        vec![
            OscType::Int(710),
            OscType::String("part/gain".into()),
            OscType::Float(0.3),
        ],
    );

    let cmds = run(
        &mut t,
        "/graph_moveSlot",
        vec![OscType::Int(710), OscType::Int(800)],
    );
    assert!(
        !cmds
            .iter()
            .any(|c| matches!(c, Cmd::AddSynth { .. } | Cmd::AddGroup { .. })),
        "nothing is made again"
    );
    assert_eq!(t.mirror.parent(710), Some(800));
    assert_eq!(t.graph_voices.get(&710).unwrap().children[&1], child);
    assert_eq!(
        control(&t, inner, 0),
        second,
        "it writes the new instance's bus"
    );
    assert_eq!(
        t.graph_instances.get(&child).unwrap().bus_index["out"],
        second as usize,
        "and the nested graph knows the bus it was handed"
    );
    assert_eq!(
        control(&t, inner, 1),
        0.6,
        "the port set before the move holds"
    );
    assert!(t.graph_instances.get(&700).unwrap().voices.is_empty());
    assert!(t.graph_instances.get(&800).unwrap().voices.contains(&710));

    // Freeing the old instance no longer reaches it; freeing the new one does.
    run(&mut t, "/node_free", vec![OscType::Int(700)]);
    assert!(t.graph_voices.contains_key(&710));
    run(&mut t, "/node_free", vec![OscType::Int(800)]);
    assert!(!t.graph_voices.contains_key(&710));
    assert!(!t.graph_instances.contains_key(&child));
}

/// **A move names a slot and an instance that can hold it**, and anything
/// else is refused with the reason.
#[test]
fn a_slot_moves_only_where_it_can_be_held() {
    let mut t = CmdTranslator::new(SR);
    load_nested(&mut t);
    load_defs(&mut t);
    two_hosts(&mut t);
    run(
        &mut t,
        "/graph_new",
        vec![
            OscType::String("chain".into()),
            OscType::Int(900),
            OscType::Int(0),
            OscType::Int(0),
        ],
    );
    let refused = |t: &mut CmdTranslator, slot: i32, to: i32| {
        let mut cmds = Vec::new();
        t.translate(
            &msg(
                "/graph_moveSlot",
                vec![OscType::Int(slot), OscType::Int(to)],
            ),
            &mut cmds,
        )
        .expect_err("refused")
    };
    assert!(refused(&mut t, 700, 800).contains("not a slot"));
    assert!(refused(&mut t, 710, 900).contains("no 'parts' slot"));
    let child = t.graph_voices.get(&710).unwrap().children[&1];
    assert!(refused(&mut t, 710, child).contains("inside it"));
    assert_eq!(t.mirror.parent(710), Some(700), "and nothing moved");
}

/// **A graph that contains itself is refused rather than recursed.** Depth is
/// what says so, because a cycle is not otherwise expressible: a member names a
/// def, and a def may name itself.
#[test]
fn a_graph_nested_in_itself_is_refused() {
    let mut t = CmdTranslator::new(SR);
    load_nested(&mut t);
    t.d_graph(&[OscType::String(
        r#"{
            "name": "loop",
            "buses": [{"name": "mix", "rate": "audio"}],
            "members": [{"def": "loop", "kind": "graph", "controls": {"mix": "mix"}}]
        }"#
        .into(),
    )])
    .unwrap();
    let mut cmds = Vec::new();
    let err = t
        .translate(
            &msg(
                "/graph_new",
                vec![
                    OscType::String("loop".into()),
                    OscType::Int(800),
                    OscType::Int(0),
                    OscType::Int(0),
                ],
            ),
            &mut cmds,
        )
        .unwrap_err();
    assert!(err.contains("deep"), "it says why: {err}");
    assert!(
        t.graph_instances.is_empty(),
        "and nothing was left half-built"
    );
}

/// **A surface target says the wrong thing at load, not at instantiation.** A
/// control on a graph member, or a port on a def member, would resolve to
/// nothing and say nothing about why.
#[test]
fn a_target_that_names_the_wrong_kind_is_refused_at_load() {
    let mut t = CmdTranslator::new(SR);
    load_nested(&mut t);
    let err = t
        .d_graph(&[OscType::String(
            r#"{
                "name": "wrong",
                "buses": [{"name": "mix", "rate": "audio"}],
                "members": [{"def": "sub", "kind": "graph", "controls": {"out": "mix"}}],
                "surface": {"gain": [{"member": 0, "control": "level"}]}
            }"#
            .into(),
        )])
        .unwrap_err();
    assert!(err.contains("port"), "it says what to name instead: {err}");
}

/// **A member marked `ends` takes its graph along** -- the slot around it when
/// the graph is all that fills one, the graph's own group otherwise -- and a
/// graph already freed with it asks for nothing.
#[test]
fn a_member_that_ends_frees_its_graph_and_the_slot_around_it() {
    let mut t = CmdTranslator::new(SR);
    t.d_recv(&[OscType::String(GSRC.into())]).unwrap();
    t.d_recv(&[OscType::String(GSINK.into())]).unwrap();
    let note = r#"{
        "name": "note",
        "buses": [{"name": "own", "rate": "control"},
                  {"name": "out", "rate": "audio", "external": true}],
        "members": [
            {"def": "gsrc", "controls": {"out": "out"}, "ends": true},
            {"def": "gsink", "controls": {"in": "out", "out": "OUT"}}
        ]
    }"#;
    let channel = r#"{
        "name": "channel",
        "buses": [{"name": "mix", "rate": "audio"}],
        "members": [
            {"def": "note", "kind": "graph", "slot": "note", "controls": {"out": "mix"}}
        ]
    }"#;
    t.d_graph(&[OscType::String(note.into())]).unwrap();
    t.d_graph(&[OscType::String(channel.into())]).unwrap();
    run(
        &mut t,
        "/graph_new",
        vec![
            OscType::String("channel".into()),
            OscType::Int(800),
            OscType::Int(0),
            OscType::Int(0),
        ],
    );
    run(
        &mut t,
        "/graph_addSlot",
        vec![
            OscType::Int(800),
            OscType::String("note".into()),
            OscType::Int(810),
        ],
    );
    let graph = t.graph_voices[&810].children[&0];
    let voice = t.graph_instances[&graph].shared_nodes[&0];
    let other = t.graph_instances[&graph].shared_nodes[&1];
    assert_eq!(t.member_ended(other), None, "an unmarked member ends alone");
    assert_eq!(
        t.member_ended(voice),
        Some(810),
        "the slot, not only its graph"
    );
    assert_eq!(t.member_ended(voice), None, "asked once");

    // A graph that is no slot's frees its own group; one already freed, nothing.
    run(
        &mut t,
        "/graph_new",
        vec![
            OscType::String("note".into()),
            OscType::Int(900),
            OscType::Int(0),
            OscType::Int(0),
        ],
    );
    let voice = t.graph_instances[&900].shared_nodes[&0];
    assert_eq!(t.member_ended(voice), Some(900));
    run(
        &mut t,
        "/graph_new",
        vec![
            OscType::String("note".into()),
            OscType::Int(901),
            OscType::Int(0),
            OscType::Int(0),
        ],
    );
    let voice = t.graph_instances[&901].shared_nodes[&0];
    run(&mut t, "/node_free", vec![OscType::Int(901)]);
    assert_eq!(t.member_ended(voice), None);
}

/// **A slot that never ran is forgotten whole**: a lane builds one ahead of
/// the position and forgets it when new data comes first. Its graph's state
/// goes, its private buses come back, and its voice's `ends` with it -- else
/// the next group to take the id would be freed in its place.
#[test]
fn a_slot_that_never_ran_is_forgotten_with_its_graph() {
    let mut t = CmdTranslator::new(SR);
    t.d_recv(&[OscType::String(GSRC.into())]).unwrap();
    let note = r#"{
        "name": "note",
        "buses": [{"name": "own", "rate": "control"}],
        "members": [{"def": "gsrc", "controls": {"out": "OUT"}, "ends": true}]
    }"#;
    let channel = r#"{
        "name": "channel",
        "members": [{"def": "note", "kind": "graph", "slot": "note"}]
    }"#;
    t.d_graph(&[OscType::String(note.into())]).unwrap();
    t.d_graph(&[OscType::String(channel.into())]).unwrap();
    run(
        &mut t,
        "/graph_new",
        vec![
            OscType::String("channel".into()),
            OscType::Int(800),
            OscType::Int(0),
            OscType::Int(0),
        ],
    );
    let instances = t.graph_instances.len();
    let cmds = run(
        &mut t,
        "/graph_addSlot",
        vec![
            OscType::Int(800),
            OscType::String("note".into()),
            OscType::Int(-1),
        ],
    );
    let made: Vec<i32> = cmds
        .iter()
        .filter_map(|cmd| match cmd {
            Cmd::AddSynth { id, .. } | Cmd::AddGroup { id, .. } => Some(*id),
            _ => None,
        })
        .collect();
    let voice = made
        .iter()
        .copied()
        .find(|id| !t.graph_voices.contains_key(id) && !t.graph_instances.contains_key(id))
        .unwrap();
    t.forget_unrun(&cmds);
    assert!(t.graph_voices.is_empty(), "the slot is gone");
    assert_eq!(t.graph_instances.len(), instances, "and its note graph");
    assert!(t.graph_instances[&800].voices.is_empty());
    assert_eq!(t.member_ended(voice), None, "and its voice's ends");
}

/// **A graph orders its members by their control buses too**: a slot added
/// at the head of its instance runs after the shared member that writes the
/// control bus it reads -- a note after its channel's curve -- and inside a
/// graph a member that writes a control bus runs before the one mapped to it,
/// whichever the def lists first.
#[test]
fn a_graph_orders_its_members_by_their_control_buses() {
    let mut t = CmdTranslator::new(SR);
    let writer = r#"{
        "name": "ctlw",
        "controls": [{"name": "out", "default": 0.0}, {"name": "level", "default": 0.5}],
        "ugens": [{"kind": "OutCtl", "inputs": [{"control": 0}, {"control": 1}]}]
    }"#;
    t.d_recv(&[OscType::String(writer.into())]).unwrap();
    // The voice listed before the curve that shapes it.
    let note = r#"{
        "name": "note",
        "buses": [{"name": "lane", "rate": "control", "external": true},
                  {"name": "own", "rate": "control"}],
        "members": [
            {"def": "default", "maps": {"amp": "own", "freq": "lane"}},
            {"def": "ctlw", "controls": {"out": "own"}}
        ]
    }"#;
    let channel = r#"{
        "name": "channel",
        "buses": [{"name": "lane", "rate": "control"}],
        "members": [
            {"def": "ctlw", "controls": {"out": "lane"}},
            {"def": "note", "kind": "graph", "slot": "note", "controls": {"lane": "lane"}}
        ]
    }"#;
    t.d_graph(&[OscType::String(note.into())]).unwrap();
    t.d_graph(&[OscType::String(channel.into())]).unwrap();
    run(
        &mut t,
        "/graph_new",
        vec![
            OscType::String("channel".into()),
            OscType::Int(800),
            OscType::Int(0),
            OscType::Int(0),
        ],
    );
    run(
        &mut t,
        "/graph_addSlot",
        vec![
            OscType::Int(800),
            OscType::String("note".into()),
            OscType::Int(810),
        ],
    );
    let curve = t.graph_instances[&800].shared_nodes[&0];
    assert_eq!(
        t.mirror.children(800).unwrap(),
        vec![curve, 810],
        "the channel's curve before the note that reads it"
    );
    let graph = *t.graph_voices[&810].children.values().next().unwrap();
    let (voice, own) = (
        t.graph_instances[&graph].shared_nodes[&0],
        t.graph_instances[&graph].shared_nodes[&1],
    );
    assert_eq!(
        t.mirror.children(graph).unwrap(),
        vec![own, voice],
        "the note's own curve before its voice"
    );
}

/// A host with an **open** slot: its member is wired on the host's bus, and
/// which def it holds is named when the slot is added.
const RACK: &str = r#"{
    "name": "rack",
    "buses": [{"name": "mix", "rate": "audio"}],
    "members": [
        {"def": "gsink", "controls": {"in": "mix", "out": "OUT"}},
        {"def": "", "open": true, "slot": "fx", "controls": {"in": "mix", "out": "mix"}}
    ]
}"#;

/// **An open slot holds the def it is told**, wired as the slot says, and
/// answers that def's controls as its own ports.
#[test]
fn an_open_slot_holds_the_def_it_is_given() {
    let mut t = CmdTranslator::new(SR);
    load_nested(&mut t);
    t.d_graph(&[OscType::String(CHAIN.into())]).unwrap();
    t.d_graph(&[OscType::String(RACK.into())]).unwrap();
    run(
        &mut t,
        "/graph_new",
        vec![
            OscType::String("rack".into()),
            OscType::Int(900),
            OscType::Int(0),
            OscType::Int(0),
        ],
    );
    let sink = t.graph_instances.get(&900).unwrap().shared_nodes[&0];
    let mix = control(&t, sink, 0);
    run(
        &mut t,
        "/graph_addSlot",
        vec![
            OscType::Int(900),
            OscType::String("fx".into()),
            OscType::Int(910),
            OscType::String("gsink".into()),
        ],
    );
    let node = t.graph_voices.get(&910).unwrap().nodes[&1];
    assert_eq!(control(&t, node, 0), mix, "its `in` on the host's bus");
    assert_eq!(control(&t, node, 1), mix, "and its `out`");
    // A control of the def it holds is a port of the slot.
    run(
        &mut t,
        "/node_set",
        vec![
            OscType::Int(910),
            OscType::String("out".into()),
            OscType::Float(3.0),
        ],
    );
    assert_eq!(control(&t, node, 1), 3.0);

    // A GraphDef fills it as a nested graph, its ports the slot's.
    run(
        &mut t,
        "/graph_addSlot",
        vec![
            OscType::Int(900),
            OscType::String("fx".into()),
            OscType::Int(911),
            OscType::String("chain".into()),
            OscType::String("gain".into()),
            OscType::Float(0.25),
        ],
    );
    let child = t.graph_voices.get(&911).unwrap().children[&1];
    let source = t.graph_instances.get(&child).unwrap().shared_nodes[&0];
    assert_eq!(control(&t, source, 1), 0.25, "the graph's own port");
}

/// An open slot is told its def, and only an open slot is.
#[test]
fn an_open_slot_needs_its_def_and_a_closed_one_refuses_one() {
    let mut t = CmdTranslator::new(SR);
    load_nested(&mut t);
    t.d_graph(&[OscType::String(RACK.into())]).unwrap();
    run(
        &mut t,
        "/graph_new",
        vec![
            OscType::String("rack".into()),
            OscType::Int(900),
            OscType::Int(0),
            OscType::Int(0),
        ],
    );
    let mut cmds = Vec::new();
    let open = msg(
        "/graph_addSlot",
        vec![
            OscType::Int(900),
            OscType::String("fx".into()),
            OscType::Int(910),
        ],
    );
    assert!(t.translate(&open, &mut cmds).is_err());
    run(
        &mut t,
        "/graph_new",
        vec![
            OscType::String("host".into()),
            OscType::Int(700),
            OscType::Int(0),
            OscType::Int(0),
        ],
    );
    let closed = msg(
        "/graph_addSlot",
        vec![
            OscType::Int(700),
            OscType::String("parts".into()),
            OscType::Int(710),
            OscType::String("gsink".into()),
        ],
    );
    assert!(t.translate(&closed, &mut cmds).is_err());
    // Two open members in one slot are refused at load.
    let two = RACK.replace(
        r#"{"def": "gsink", "controls": {"in": "mix", "out": "OUT"}}"#,
        r#"{"def": "", "open": true, "slot": "fx"}"#,
    );
    assert!(t.d_graph(&[OscType::String(two)]).is_err());
}

/// **A def is read as a plugin is**: a sink (`in` and `out`) is an effect, a
/// source (`out` alone) an instrument, a graph handed `in` and `out` an
/// effect, and what an author states wins over the ports.
#[test]
fn a_def_is_read_into_the_catalog_by_its_ports_and_its_word() {
    use clausters_core::graphs::plugin_catalog::Kind;
    let mut t = CmdTranslator::new(SR);
    load_defs(&mut t);
    let tagged = r#"{
        "name": "verb",
        "controls": [{"name": "in", "default": 0.0}, {"name": "out", "default": 0.0}],
        "ugens": [
            {"kind": "In", "inputs": [{"control": 0}]},
            {"kind": "ReplaceOut", "inputs": [{"control": 1}, {"ugen": 0}]}
        ],
        "metadata": {"tags": ["Reverb"]}
    }"#;
    t.d_recv(&[OscType::String(tagged.into())]).unwrap();
    let pass = r#"{
        "name": "pass",
        "buses": [
            {"name": "in", "rate": "audio", "channels": 2, "external": true},
            {"name": "out", "rate": "audio", "channels": 2, "external": true}
        ],
        "members": [{"def": "gsink", "controls": {"in": "in", "out": "out"}}],
        "metadata": {"kind": "analyzer"}
    }"#;
    t.d_graph(&[OscType::String(pass.into())]).unwrap();

    let sink = t.def_entry("gsink").unwrap();
    assert_eq!(
        (sink.inputs, sink.outputs, sink.kind()),
        (1, 1, Kind::Effect)
    );
    let source = t.def_entry("gsrc").unwrap();
    assert_eq!(
        (source.inputs, source.outputs, source.kind()),
        (0, 1, Kind::Instrument)
    );
    let verb = t.def_entry("verb").unwrap();
    assert_eq!(verb.kind(), Kind::Effect);
    assert_eq!(verb.tags(), vec!["reverb".to_string()]);
    let pass = t.def_entry("pass").unwrap();
    assert_eq!(
        (pass.family.as_str(), pass.inputs, pass.outputs),
        ("graph", 2, 2)
    );
    assert_eq!(pass.kind(), Kind::Analyzer, "its author's word wins");

    // The query's tail says the same.
    let info = t.def_info(Some(&["verb".into()]));
    let tail = &info[0][info[0].len() - 8..];
    assert_eq!(
        tail,
        &[
            OscType::Int(1),
            OscType::Int(1),
            OscType::String("effect".into()),
            OscType::Int(1),
            OscType::String("reverb".into()),
            OscType::String(String::new()),
            OscType::Int(0),
            OscType::Int(0),
        ]
    );
}

/// **A def says its gain reduction on the control buses its `reduction`
/// names**: a SynthDef's `OutCtl`s there and a graph's port on them, a bus for
/// each offset its targets add; writing a level on another control says none.
#[test]
fn a_def_says_how_many_channels_of_reduction_it_writes() {
    let mut t = CmdTranslator::new(SR);
    let comp = |name: &str, control: &str| {
        format!(
            r#"{{
        "name": "{name}",
        "controls": [{{"name": "in", "default": 0.0}}, {{"name": "out", "default": 0.0}},
                     {{"name": "{control}", "default": 0.0}}],
        "ugens": [
            {{"kind": "In", "inputs": [{{"control": 0}}]}},
            {{"kind": "ReplaceOut", "inputs": [{{"control": 1}}, {{"ugen": 0}}]}},
            {{"kind": "OutCtl", "inputs": [{{"control": 2}}, {{"const": -6.0}}]}}
        ]
    }}"#
        )
    };
    let comps = [comp("comp", "reduction"), comp("level", "meter")];
    for def in comps {
        t.d_recv(&[OscType::String(def)]).unwrap();
    }
    let both =
        clausters_core::graphs::mixer::fitted_graph("comp", &["reduction".into()], (2, 1), None)
            .unwrap();
    let name = both["name"].as_str().unwrap().to_string();
    t.d_graph(&[OscType::String(both.to_string())]).unwrap();
    for (name, channels) in [("comp", 1), (name.as_str(), 2), ("level", 0)] {
        assert_eq!(t.def_entry(name).unwrap().reduction, channels, "{name}");
        let info = t.def_info(Some(&[name.into()]));
        let read = clausters_core::wire::replies::def_info(&info[0]).unwrap();
        assert_eq!(read.reduction, channels as i32, "{name}");
    }
}

/// **A def's second input of audio is told apart from its first**: by the
/// control named `sidechain`, a SynthDef's `In`s on it and a graph's port of
/// that name, with a channel for each offset its targets add; the `inputs` a
/// chain fits it by are the others.
#[test]
fn a_def_says_which_of_its_inputs_is_its_sidechain() {
    let mut t = CmdTranslator::new(SR);
    let duck = r#"{
        "name": "duck",
        "controls": [{"name": "in", "default": 0.0}, {"name": "out", "default": 0.0},
                     {"name": "sidechain", "default": 0.0}],
        "ugens": [
            {"kind": "In", "inputs": [{"control": 0}]},
            {"kind": "In", "inputs": [{"control": 2}]},
            {"kind": "Mul", "inputs": [{"ugen": 0}, {"ugen": 1}]},
            {"kind": "ReplaceOut", "inputs": [{"control": 1}, {"ugen": 2}]}
        ]
    }"#;
    t.d_recv(&[OscType::String(duck.into())]).unwrap();
    let both = r#"{
        "name": "both",
        "buses": [
            {"name": "in", "rate": "audio", "channels": 2, "external": true},
            {"name": "out", "rate": "audio", "channels": 2, "external": true}
        ],
        "members": [{"def": "duck", "controls": {"in": "in:0", "out": "out:0"}},
                    {"def": "duck", "controls": {"in": "in:1", "out": "out:1"}}],
        "surface": {"sidechain": [{"member": 0, "control": "sidechain"},
                                  {"member": 1, "control": "sidechain", "add": 1}]}
    }"#;
    t.d_graph(&[OscType::String(both.into())]).unwrap();
    for (name, inputs, channels) in [("duck", 1, 1), ("both", 2, 2)] {
        let entry = t.def_entry(name).unwrap();
        let side = entry.sidechain.clone().expect("it has one");
        assert_eq!((entry.inputs, side.channels), (inputs, channels), "{name}");
        let info = t.def_info(Some(&[name.into()]));
        let read = clausters_core::wire::replies::def_info(&info[0]).unwrap();
        assert_eq!(read.sidechain, Some(side));
    }
}

/// **A GraphDef that declares itself parallel is made parallel**: its
/// group runs its children in stages, as `/group_parallel` would make it,
/// since the group an instance is made in has an id its caller never sees.
#[test]
fn a_graph_declared_parallel_runs_its_children_in_stages() {
    let mut t = CmdTranslator::new(SR);
    load_defs(&mut t);
    let parallel = CHAIN.replace(
        "\"name\": \"chain\"",
        "\"name\": \"pchain\", \"parallel\": true",
    );
    t.d_graph(&[OscType::String(parallel)]).unwrap();
    let made = run(
        &mut t,
        "/graph_new",
        vec![
            OscType::String("pchain".into()),
            OscType::Int(2000),
            OscType::Int(0),
            OscType::Int(0),
        ],
    );
    assert!(made.iter().any(|cmd| matches!(
        cmd,
        Cmd::SetGroupParallel {
            id: 2000,
            parallel: true
        }
    )));
    assert!(t.mirror.is_parallel_group(2000));
    run(
        &mut t,
        "/graph_new",
        vec![
            OscType::String("chain".into()),
            OscType::Int(2100),
            OscType::Int(0),
            OscType::Int(0),
        ],
    );
    assert!(
        !t.mirror.is_parallel_group(2100),
        "a graph that does not say"
    );
}

/// **A control says what it is of an equalizer's band**, and the query tells
/// it; one that does not read as a band is refused with the def.
#[test]
fn a_control_s_band_is_told_with_its_def() {
    let mut t = CmdTranslator::new(SR);
    let eq = |band: &str| {
        let def = r#"{
        "name": "eq1",
        "controls": [{"name": "in", "default": 0.0}, {"name": "out", "default": 0.0},
                     {"name": "f", "default": 500.0, "band": "BAND"}],
        "ugens": [
            {"kind": "In", "inputs": [{"control": 0}]},
            {"kind": "LPF", "inputs": [{"ugen": 0}, {"control": 2}]},
            {"kind": "ReplaceOut", "inputs": [{"control": 1}, {"ugen": 1}]}
        ]
    }"#;
        vec![OscType::String(def.replace("BAND", band))]
    };
    let why = t.d_recv(&eq("top pitch")).unwrap_err();
    assert!(why.contains("pitch"), "{why}");
    t.d_recv(&eq("top freq low_pass")).unwrap();
    let info = t.def_info(Some(&["eq1".into()]));
    let read = clausters_core::wire::replies::def_info(&info[0]).unwrap();
    let bands: Vec<Option<&str>> = read.controls.iter().map(|c| c.band.as_deref()).collect();
    assert_eq!(bands, [None, None, Some("top freq low_pass")]);
    assert_eq!((read.inputs, read.outputs), (1, 1), "and the tail after it");
}
