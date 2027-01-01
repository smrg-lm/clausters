//! **Event lanes**: notes and messages the transport plays by its position,
//! the way a reader plays a take.
//!
//! Pulled mode (`ClaustersHeadless`), so the serving turn that feeds a lane and
//! the blocks that fire it run on one thread in a fixed order, and every
//! assertion is about an exact sample. A note is a synth writing a constant to
//! bus 0 while it lives, so the output says when it started and when it was
//! released.

#![cfg(all(feature = "synth", feature = "embed"))]

use clausters::embed::ClaustersHeadless;
use clausters::rosc::{OscMessage, OscPacket, OscType, encoder};
use clausters::server::engine::BLOCK_SIZE;

const SR: f64 = 48_000.0;
const CHANNELS: usize = 2;
const GROUP: i32 = 100;
const LANE: i32 = 1;

fn msg(addr: &str, args: Vec<OscType>) -> Vec<u8> {
    encoder::encode(&OscPacket::Message(OscMessage {
        addr: addr.into(),
        args,
    }))
    .unwrap()
}

fn send(server: &mut ClaustersHeadless, addr: &str, args: Vec<OscType>) {
    assert!(server.send(&msg(addr, args)), "{addr} was not taken");
}

/// Channel 0 of `blocks` pulled blocks.
fn pull(server: &mut ClaustersHeadless, blocks: usize) -> Vec<f32> {
    let mut out = vec![0.0f32; blocks * BLOCK_SIZE * CHANNELS];
    server.process_block(&mut out).unwrap();
    out.as_chunks::<CHANNELS>().0.iter().map(|f| f[0]).collect()
}

/// The spans of frames that sound, as `(first, one past the last)`.
fn sounding(frames: &[f32]) -> Vec<(usize, usize)> {
    let mut spans = Vec::new();
    let mut open = None;
    for (i, x) in frames.iter().enumerate() {
        match (open, *x != 0.0) {
            (None, true) => open = Some(i),
            (Some(from), false) => {
                spans.push((from, i));
                open = None;
            }
            _ => {}
        }
    }
    if let Some(from) = open {
        spans.push((from, frames.len()));
    }
    spans
}

/// A server with a `dc` def, a group transport 0 governs, and lane 1 on it.
fn server() -> ClaustersHeadless {
    let mut server = ClaustersHeadless::new(SR, CHANNELS, 0.0).unwrap();
    let dc = r#"{
        "name": "dc",
        "controls": [{"name": "level", "default": 0.5}],
        "ugens": [
            {"kind": "Out", "inputs": [{"const": 0.0}, {"control": 0}]}
        ]
    }"#;
    send(
        &mut server,
        "/def_send",
        vec![
            OscType::String("synth".into()),
            OscType::Blob(dc.as_bytes().to_vec()),
        ],
    );
    send(
        &mut server,
        "/group_new",
        vec![OscType::Int(GROUP), OscType::Int(1), OscType::Int(0)],
    );
    send(
        &mut server,
        "/transport_group",
        vec![OscType::Int(0), OscType::Int(GROUP)],
    );
    send(
        &mut server,
        "/lane_new",
        vec![OscType::Int(0), OscType::Int(LANE), OscType::Int(GROUP)],
    );
    server
}

fn set_lane(server: &mut ClaustersHeadless, notes: &[(u64, u64)]) {
    let notes: Vec<String> = notes
        .iter()
        .map(|(a, b)| format!(r#"[{a}, {b}, "dc", {{"level": 0.5}}, "free"]"#))
        .collect();
    let json = format!(r#"{{"notes": [{}]}}"#, notes.join(", "));
    send(
        server,
        "/lane_set",
        vec![OscType::Int(LANE), OscType::String(json)],
    );
}

fn play(server: &mut ClaustersHeadless) {
    send(server, "/transport_play", vec![OscType::Int(0)]);
}

/// **A note sounds from the sample the position reaches to the sample its
/// length ends on**, mid-block at both ends.
#[test]
fn a_lanes_note_sounds_on_its_exact_samples() {
    let mut server = server();
    set_lane(&mut server, &[(4808, 9608)]);
    play(&mut server);
    let out = pull(&mut server, 200);
    assert_eq!(sounding(&out), vec![(4808, 9608)]);
}

/// **A note made in a group of its own** is in that one and not in the lane's,
/// and sounds as any other.
#[test]
fn a_lanes_note_is_made_in_the_group_it_names() {
    const OWN: i32 = GROUP + 1;
    let mut server = server();
    send(
        &mut server,
        "/group_new",
        vec![OscType::Int(OWN), OscType::Int(1), OscType::Int(0)],
    );
    let notes = format!(
        r#"{{"notes": [[4808, 9608, {{"def": "dc", "group": {OWN}}}, {{"level": 0.5}}, "free"]]}}"#
    );
    send(
        &mut server,
        "/lane_set",
        vec![OscType::Int(LANE), OscType::String(notes)],
    );
    play(&mut server);
    let out = pull(&mut server, 100);
    assert_eq!(sounding(&out), vec![(4808, 100 * BLOCK_SIZE)]);
    assert_eq!(subtree(&mut server, OWN), 1);
    assert_eq!(subtree(&mut server, GROUP), 0);
    pull(&mut server, 100);
    assert_eq!(subtree(&mut server, OWN), 0);
}

/// **A note is in the tree while it sounds**, one released by a free as one
/// released through its gate, and is out of it once it ended: what the server
/// keeps of the tree is what is playing, not what was built.
#[test]
fn a_lanes_note_is_in_the_tree_while_it_sounds() {
    let mut server = server();
    set_lane(&mut server, &[(1000, 9600)]);
    play(&mut server);
    pull(&mut server, 60);
    assert_eq!(subtree(&mut server, GROUP), 1, "it sounds");
    pull(&mut server, 140);
    assert_eq!(subtree(&mut server, GROUP), 0, "it ended");
}

/// **A loop plays the lane again on every pass** with no client in the loop:
/// the feed follows the wrap, and each pass fires on its own sample.
#[test]
fn a_loop_plays_the_lane_on_every_pass() {
    let mut server = server();
    set_lane(&mut server, &[(1000, 2000)]);
    send(
        &mut server,
        "/transport_loop",
        vec![OscType::Int(0), OscType::Long(0), OscType::Long(9600)],
    );
    play(&mut server);
    // Four passes of 9600 samples.
    let out = pull(&mut server, 4 * 9600 / BLOCK_SIZE);
    assert_eq!(
        sounding(&out),
        vec![(1000, 2000), (10600, 11600), (20200, 21200), (29800, 30800)]
    );
}

/// **A locate releases what the lane was sounding**, and the notes ahead of
/// the new position fire where it reaches them.
#[test]
fn a_locate_releases_the_sounding_notes_and_plays_on_from_there() {
    let mut server = server();
    set_lane(&mut server, &[(0, 48_000), (10_000, 12_000)]);
    play(&mut server);
    // 100 blocks in, the first note is sounding.
    let before = pull(&mut server, 100);
    assert_eq!(sounding(&before), vec![(0, 6400)]);
    send(
        &mut server,
        "/transport_locateSample",
        vec![OscType::Int(0), OscType::Long(9000)],
    );
    // The locate lands on the next block: the note is released there, and the
    // second one fires 1000 samples later.
    let after = pull(&mut server, 100);
    assert_eq!(sounding(&after), vec![(1000, 3000)]);
}

/// **A locate onto a note plays it**, however long the transport rolled before:
/// the entry is queued ahead of the locate and waits for it. The note it landed
/// on sounds from the block the locate lands on, whatever passed the position.
#[test]
fn a_locate_back_onto_a_note_plays_that_note() {
    let mut server = server();
    set_lane(&mut server, &[(0, 3200), (20_000, 21_000)]);
    play(&mut server);
    pull(&mut server, 100);
    send(
        &mut server,
        "/transport_locateSample",
        vec![OscType::Int(0), OscType::Long(0)],
    );
    let after = pull(&mut server, 50);
    assert_eq!(sounding(&after), vec![(0, 3200)]);
}

/// **An edit is heard at once, and what sounds keeps its release**: moving a
/// note ahead of the position plays it where it now is, while the note that
/// is sounding ends where it would have.
#[test]
fn an_edit_mid_pass_is_heard_and_a_sounding_note_keeps_its_release() {
    let mut server = server();
    set_lane(&mut server, &[(0, 9600), (20_000, 21_000)]);
    play(&mut server);
    pull(&mut server, 100);
    set_lane(&mut server, &[(0, 9600), (12_800, 13_800)]);
    let out = pull(&mut server, 300);
    // The sounding note ends on 9600 (3200 into this pull), and the moved one
    // plays at 12800, not at 20000.
    assert_eq!(sounding(&out), vec![(0, 3200), (6400, 7400)]);
}

/// **A client's own `/sched_clear` leaves a lane alone**: the release of the
/// note the lane is sounding stays, and the lane goes on playing.
fn amend_lane(server: &mut ClaustersHeadless, json: &str) {
    let args = vec![OscType::Int(LANE), OscType::String(json.into())];
    send(server, "/lane_amend", args);
}

/// **An amendment changes the notes it names and leaves the others**, heard
/// as new data is; one that names a note the lane does not hold changes
/// nothing.
#[test]
fn an_amendment_changes_the_notes_it_names() {
    let mut server = server();
    set_lane(
        &mut server,
        &[(100, 200), (300, 400), (500, 600), (700, 800)],
    );
    // Note 1 later and past note 2, note 3 gone, and one more.
    amend_lane(
        &mut server,
        r#"{"notes": [[620, 680, "dc", {}, "free", null, 1],
                      [900, 950, "dc", {}, "free", null, 9]], "removed": [3]}"#,
    );
    for refused in [
        r#"{"notes": [[0, 50, "dc", {}, "free", null, 5]], "removed": [3]}"#,
        r#"{"notes": [[0, 50, "dc", {}, "free", 3, 5]]}"#,
        r#"{"notes": [[0, 50, "dc", {}, "free"]]}"#,
    ] {
        amend_lane(&mut server, refused);
    }
    play(&mut server);
    let blocks = 1_000usize.div_ceil(BLOCK_SIZE);
    assert_eq!(
        sounding(&pull(&mut server, blocks)),
        [(100, 200), (500, 600), (620, 680), (900, 950)]
    );
}

/// A note an amendment changes while it sounds ends where it was going to,
/// and the one after it is heard as it is now.
#[test]
fn an_amendment_while_it_plays_is_heard_ahead_of_the_position() {
    let mut server = server();
    set_lane(&mut server, &[(0, 640), (1_280, 1_300)]);
    play(&mut server);
    let first = pull(&mut server, 5);
    amend_lane(
        &mut server,
        r#"{"notes": [[0, 5000, "dc", {}, "free", null, 0],
                      [1280, 1400, "dc", {}, "free", null, 1]]}"#,
    );
    let frames = [first, pull(&mut server, 20)].concat();
    assert_eq!(sounding(&frames), [(0, 640), (1_280, 1_400)]);
}

#[test]
fn a_clients_sched_clear_leaves_the_lane_alone() {
    let mut server = server();
    set_lane(&mut server, &[(0, 9600), (12_800, 13_800)]);
    play(&mut server);
    pull(&mut server, 50);
    send(
        &mut server,
        "/sched_clear",
        vec![OscType::String("transport".into()), OscType::Int(0)],
    );
    let out = pull(&mut server, 250);
    assert_eq!(sounding(&out), vec![(0, 6400), (9600, 10600)]);
}

/// **A stopped transport holds the lane with it**, and a play goes on from
/// the position it held.
#[test]
fn a_stop_holds_the_lane_and_a_play_goes_on() {
    let mut server = server();
    set_lane(&mut server, &[(6400, 7400)]);
    play(&mut server);
    pull(&mut server, 50);
    send(&mut server, "/transport_stop", vec![OscType::Int(0)]);
    let stopped = pull(&mut server, 100);
    assert!(sounding(&stopped).is_empty(), "nothing while it is stopped");
    play(&mut server);
    // It stopped at 3200, so the note is 3200 samples into this pull.
    let out = pull(&mut server, 100);
    assert_eq!(sounding(&out), vec![(3200, 4200)]);
}

/// **A lane's message rolls another transport on its exact sample**: a count
/// before a pass is a lane of its own on a transport of its own, whose last
/// entry starts the pass. A stop of the first before it gets there leaves the
/// second where it stood.
#[test]
fn a_lane_s_message_starts_another_transport_on_its_sample() {
    const COUNT: i32 = 300;
    let mut server = server();
    set_lane(&mut server, &[(0, 640)]);
    send(
        &mut server,
        "/group_new",
        vec![OscType::Int(COUNT), OscType::Int(0), OscType::Int(0)],
    );
    send(
        &mut server,
        "/transport_follow",
        vec![OscType::Int(1), OscType::Int(COUNT)],
    );
    send(
        &mut server,
        "/lane_new",
        vec![OscType::Int(1), OscType::Int(COUNT), OscType::Int(COUNT)],
    );
    let json = r#"{"messages": [[3210, "/transport_play", 0]]}"#;
    send(
        &mut server,
        "/lane_set",
        vec![OscType::Int(COUNT), OscType::String(json.into())],
    );
    send(&mut server, "/transport_play", vec![OscType::Int(1)]);
    pull(&mut server, 40);
    send(&mut server, "/transport_stop", vec![OscType::Int(1)]);
    assert!(sounding(&pull(&mut server, 100)).is_empty(), "called off");
    send(
        &mut server,
        "/transport_locateSample",
        vec![OscType::Int(1), OscType::Long(0)],
    );
    send(&mut server, "/transport_play", vec![OscType::Int(1)]);
    let out = pull(&mut server, 100);
    assert_eq!(sounding(&out), vec![(3210, 3850)]);
    // the one it rolled is stopped as any
    send(&mut server, "/transport_stop", vec![OscType::Int(0)]);
    pull(&mut server, 4);
    set_lane(&mut server, &[(6400, 7400)]);
    assert!(sounding(&pull(&mut server, 100)).is_empty());
}

/// **A stop releases what the lane is sounding**, as a DAW's stop sends its
/// note-offs, and the next play does not bring it back: a voice frozen with
/// its note held would sound again, mid-release, wherever the play starts.
/// The notes are made in a group the transport does not govern, so nothing
/// of theirs freezes.
#[test]
fn a_stop_releases_the_sounding_notes_and_a_play_does_not_bring_them_back() {
    let mut server = server();
    send(
        &mut server,
        "/group_new",
        vec![OscType::Int(200), OscType::Int(0), OscType::Int(0)],
    );
    send(
        &mut server,
        "/lane_new",
        vec![OscType::Int(0), OscType::Int(2), OscType::Int(200)],
    );
    let json = r#"{"notes": [[0, 48000, "dc", {"level": 0.5}, "free"]]}"#;
    send(
        &mut server,
        "/lane_set",
        vec![OscType::Int(2), OscType::String(json.into())],
    );
    play(&mut server);
    assert_eq!(sounding(&pull(&mut server, 50)), vec![(0, 3200)]);
    send(&mut server, "/transport_stop", vec![OscType::Int(0)]);
    assert!(
        sounding(&pull(&mut server, 50)).is_empty(),
        "released on the stop"
    );
    play(&mut server);
    assert!(
        sounding(&pull(&mut server, 50)).is_empty(),
        "and not sounding again when the transport rolls on"
    );
}

/// **The end mark is a stop**, and releases what the lane sounds on it.
#[test]
fn the_end_mark_releases_what_the_lane_sounds() {
    let mut server = server();
    send(
        &mut server,
        "/group_new",
        vec![OscType::Int(200), OscType::Int(0), OscType::Int(0)],
    );
    send(
        &mut server,
        "/lane_new",
        vec![OscType::Int(0), OscType::Int(2), OscType::Int(200)],
    );
    let json = r#"{"notes": [[0, 48000, "dc", {"level": 0.5}, "free"]]}"#;
    send(
        &mut server,
        "/lane_set",
        vec![OscType::Int(2), OscType::String(json.into())],
    );
    send(
        &mut server,
        "/transport_end",
        vec![OscType::Int(0), OscType::Long(6400), OscType::Long(0)],
    );
    play(&mut server);
    assert_eq!(sounding(&pull(&mut server, 200)), vec![(0, 6400)]);
}

/// Binds MIDI channel 0 to `dc`, its voices at the tail of the governed group,
/// and a controller 7 to its `level`.
fn bind_midi(server: &mut ClaustersHeadless) {
    send(
        server,
        "/midi_bind",
        vec![
            OscType::Int(0),
            OscType::String("dc".into()),
            OscType::Int(GROUP),
            OscType::Int(1),
        ],
    );
    send(
        server,
        "/midi_map",
        vec![
            OscType::Int(0),
            OscType::String("cc7".into()),
            OscType::String("level".into()),
        ],
    );
}

fn set_midi(server: &mut ClaustersHeadless, midi: &[(u64, [u8; 3])]) {
    let midi: Vec<String> = midi
        .iter()
        .map(|(at, [a, b, c])| format!("[{at}, {a}, {b}, {c}]"))
        .collect();
    let json = format!(r#"{{"midi": [{}]}}"#, midi.join(", "));
    send(
        server,
        "/lane_set",
        vec![OscType::Int(LANE), OscType::String(json)],
    );
}

/// **A lane's MIDI note-on and its note-off sound the channel's instrument**
/// from one sample to the other, as the live input would have.
#[test]
fn a_lanes_midi_note_sounds_its_channels_instrument_on_its_samples() {
    let mut server = server();
    bind_midi(&mut server);
    set_midi(
        &mut server,
        &[(4808, [0x90, 60, 100]), (9608, [0x80, 60, 0])],
    );
    play(&mut server);
    let out = pull(&mut server, 200);
    assert_eq!(sounding(&out), vec![(4808, 9608)]);
}

/// **A locate releases a lane's MIDI note** as it releases a lane's synth.
#[test]
fn a_locate_releases_a_lanes_midi_note() {
    let mut server = server();
    bind_midi(&mut server);
    set_midi(
        &mut server,
        &[(0, [0x90, 60, 100]), (48_000, [0x80, 60, 0])],
    );
    play(&mut server);
    let before = pull(&mut server, 100);
    assert_eq!(sounding(&before), vec![(0, 6400)]);
    send(
        &mut server,
        "/transport_locateSample",
        vec![OscType::Int(0), OscType::Long(9000)],
    );
    assert_eq!(sounding(&pull(&mut server, 100)), Vec::new());
}

/// **A controller on the lane moves the voice it sounds over**, on its
/// sample, through the control the binding maps it to.
#[test]
fn a_lanes_controller_moves_its_sounding_voice() {
    let mut server = server();
    bind_midi(&mut server);
    set_midi(
        &mut server,
        &[
            (1000, [0x90, 60, 100]),
            (6000, [0xB0, 7, 127]),
            (9000, [0x80, 60, 0]),
        ],
    );
    play(&mut server);
    let out = pull(&mut server, 200);
    assert_eq!(out[5999], 0.5);
    assert_eq!(out[6000], 1.0);
    assert_eq!(sounding(&out), vec![(1000, 9000)]);
}

/// **A note on an unbound channel sounds nothing**, and a note-on the lane
/// never turns off is not played.
#[test]
fn an_unbound_channel_and_an_unended_note_sound_nothing() {
    let mut server = server();
    bind_midi(&mut server);
    set_midi(
        &mut server,
        &[
            (1000, [0x91, 60, 100]),
            (2000, [0x81, 60, 0]),
            (3000, [0x90, 62, 100]),
        ],
    );
    play(&mut server);
    assert_eq!(sounding(&pull(&mut server, 100)), Vec::new());
}

/// **A lane's MPE plays per note**: in a zone, a member's bend retunes its own
/// note on its sample, as the live input would. The def writes its `freq` to
/// the output, so the output is the pitch.
#[test]
fn a_lanes_mpe_bend_retunes_its_note_on_its_sample() {
    let mut server = server();
    let pitch = r#"{
        "name": "pitch",
        "controls": [{"name": "freq", "default": 0.0}],
        "ugens": [
            {"kind": "Out", "inputs": [{"const": 0.0}, {"control": 0}]}
        ]
    }"#;
    send(
        &mut server,
        "/def_send",
        vec![
            OscType::String("synth".into()),
            OscType::Blob(pitch.as_bytes().to_vec()),
        ],
    );
    send(
        &mut server,
        "/midi_bindZone",
        vec![
            OscType::Int(0),
            OscType::Int(15),
            OscType::String("pitch".into()),
            OscType::Int(GROUP),
            OscType::Int(1),
        ],
    );
    let up = clausters_midi::mpe::bend_message(1, 12.0, 48.0);
    set_midi(
        &mut server,
        &[(1000, [0x91, 69, 100]), (3000, up), (6000, [0x81, 69, 0])],
    );
    play(&mut server);
    let out = pull(&mut server, 200);
    assert!((out[2999] - 440.0).abs() < 0.01, "{}", out[2999]);
    assert!((out[3000] - 880.0).abs() < 1.0, "{}", out[3000]);
    assert_eq!(sounding(&out), vec![(1000, 6000)]);
}

// ---- a note's curves, through its channel's graph ----

/// **A note in its channel's graph hears both scopes**: the channel's bend
/// and its own add (an octave each: 220 Hz sounds 880), and its own curve
/// drives the control it names (`level`, halving it). The probe writes
/// `freq * level` while it lives, so the output is the combination itself.
#[test]
fn a_note_in_a_graph_hears_its_channels_curves_and_its_own() {
    use clausters_core::events::event_graph::{
        Shape, channel_graph, curve_def, hold_def, local_def, note_graph, pitch_def,
    };

    let mut server = server();
    let probe = r#"{
        "name": "probe",
        "controls": [{"name": "freq", "default": 440.0},
                     {"name": "level", "default": 1.0}],
        "ugens": [
            {"kind": "BinaryOpUGen", "op": "mul", "inputs": [{"control": 0}, {"control": 1}]},
            {"kind": "Out", "inputs": [{"const": 0.0}, {"ugen": 0}]}
        ]
    }"#;
    for def in [
        probe.to_string(),
        curve_def().to_string(),
        local_def().to_string(),
        hold_def().to_string(),
        pitch_def().to_string(),
    ] {
        send(
            &mut server,
            "/def_send",
            vec![
                OscType::String("synth".into()),
                OscType::Blob(def.into_bytes()),
            ],
        );
    }
    let shape = Shape {
        def: "probe".into(),
        controls: vec!["freq".into()],
        own: vec!["bend".into(), "level".into()],
        channel: vec!["bend".into()],
    };
    let note = note_graph(&shape);
    let channel = channel_graph(&["bend".to_string()], std::slice::from_ref(&note));
    for graph in [&note, &channel] {
        send(
            &mut server,
            "/def_send",
            vec![
                OscType::String("graph".into()),
                OscType::Blob(graph.to_string().into_bytes()),
            ],
        );
    }
    // One-sample tables hold their value: the channel's bend, the note's bend
    // and the note's level.
    for (buffer, value) in [(0, 12.0), (1, 12.0), (2, 0.5)] {
        send(
            &mut server,
            "/buffer_alloc",
            vec![OscType::Int(buffer), OscType::Int(1), OscType::Int(1)],
        );
        pull(&mut server, 1);
        send(
            &mut server,
            "/buffer_set",
            vec![OscType::Int(buffer), OscType::Int(0), OscType::Float(value)],
        );
    }
    let name = channel["name"].as_str().unwrap().to_string();
    send(
        &mut server,
        "/graph_new",
        vec![
            OscType::String(name),
            OscType::Int(500),
            OscType::Int(1),
            OscType::Int(0),
            OscType::String("channel/bend/buf".into()),
            OscType::Float(0.0),
        ],
    );
    let json = r#"{"notes": [[4808, 9608, {"graph": 500, "slot": "note.0"},
        {"freq": 220, "bend/buf": 1, "level/buf": 2}, "free"]]}"#;
    send(
        &mut server,
        "/lane_set",
        vec![OscType::Int(LANE), OscType::String(json.into())],
    );
    play(&mut server);
    let out = pull(&mut server, 200);
    assert_eq!(sounding(&out), vec![(4808, 9608)]);
    // The first block reads what the readers wrote in it; every sample after
    // the note's first is the combination.
    let held = &out[4808 + 64..9608];
    assert!(
        held.iter().all(|x| (*x - 440.0).abs() < 1e-2),
        "880 Hz at half level, got {:?}",
        &held[..4]
    );
}

/// **A note in a graph is released through its slot's `gate`**, and its
/// envelope closing ends it: a gated voice started with no `gate` of its own
/// still falls silent a release after its end.
#[test]
fn a_note_in_a_graph_is_released_through_its_gate() {
    use clausters_core::events::event_graph::{
        Shape, channel_graph, curve_def, hold_def, local_def, note_graph, pitch_def,
    };

    let mut server = server();
    // `level * env`, a 10 ms release that frees the voice.
    let gated = r#"{
        "name": "gated",
        "controls": [{"name": "level", "default": 0.5}, {"name": "gate", "default": 1.0}],
        "ugens": [
            {"kind": "EnvGen", "inputs": [
                {"control": 1}, {"const": 1.0}, {"const": 0.0}, {"const": 1.0},
                {"const": 2.0}, {"const": 1.0}, {"const": 2.0}, {"const": 1.0},
                {"const": -1.0},
                {"const": 1.0}, {"const": 0.0}, {"const": 1.0}, {"const": 0.0},
                {"const": 0.0}, {"const": 0.01}, {"const": 1.0}, {"const": 0.0}
            ]},
            {"kind": "BinaryOpUGen", "op": "mul", "inputs": [{"control": 0}, {"ugen": 0}]},
            {"kind": "Out", "inputs": [{"const": 0.0}, {"ugen": 1}]}
        ]
    }"#;
    for def in [
        gated.to_string(),
        curve_def().to_string(),
        local_def().to_string(),
        hold_def().to_string(),
        pitch_def().to_string(),
    ] {
        send(
            &mut server,
            "/def_send",
            vec![
                OscType::String("synth".into()),
                OscType::Blob(def.into_bytes()),
            ],
        );
    }
    let shape = Shape {
        def: "gated".into(),
        controls: vec!["level".into()],
        own: vec!["level".into()],
        channel: Vec::new(),
    };
    let note = note_graph(&shape);
    let channel = channel_graph(&[], std::slice::from_ref(&note));
    for graph in [&note, &channel] {
        send(
            &mut server,
            "/def_send",
            vec![
                OscType::String("graph".into()),
                OscType::Blob(graph.to_string().into_bytes()),
            ],
        );
    }
    send(
        &mut server,
        "/buffer_alloc",
        vec![OscType::Int(0), OscType::Int(1), OscType::Int(1)],
    );
    pull(&mut server, 1);
    send(
        &mut server,
        "/buffer_set",
        vec![OscType::Int(0), OscType::Int(0), OscType::Float(0.25)],
    );
    let name = channel["name"].as_str().unwrap().to_string();
    send(
        &mut server,
        "/graph_new",
        vec![
            OscType::String(name),
            OscType::Int(500),
            OscType::Int(1),
            OscType::Int(0),
        ],
    );
    let json = r#"{"notes": [[4808, 9608, {"graph": 500, "slot": "note.0"},
        {"level": 0.5, "level/buf": 0}, "gate"]]}"#;
    send(
        &mut server,
        "/lane_set",
        vec![OscType::Int(LANE), OscType::String(json.into())],
    );
    play(&mut server);
    let out = pull(&mut server, 300);
    let spans = sounding(&out);
    assert_eq!(spans.len(), 1, "{spans:?}");
    let (from, to) = spans[0];
    assert_eq!(from, 4808);
    assert!(
        (9608..9608 + 480 + 64).contains(&to),
        "released at its end and silent a release later, not held: {to}"
    );
    assert!(
        out[4808 + 64..9608]
            .iter()
            .all(|x| (*x - 0.25).abs() < 1e-3),
        "{:?}",
        &out[4808 + 60..4808 + 70]
    );
}

/// **A stop holds the curves a releasing note reads**: the transport stops
/// and is located back to the start, where the channel's curve is lower, and
/// the note's release falls from where it was rather than stepping down to it.
#[test]
fn a_stop_holds_the_curves_a_releasing_note_reads() {
    use clausters_core::events::event_graph::{
        Shape, channel_graph, curve_def, hold_def, local_def, note_graph, pitch_def,
    };

    let mut server = server();
    // `level * env`, a 0.2 s linear release.
    let gated = r#"{
        "name": "gated",
        "controls": [{"name": "level", "default": 0.5}, {"name": "gate", "default": 1.0}],
        "ugens": [
            {"kind": "EnvGen", "inputs": [
                {"control": 1}, {"const": 1.0}, {"const": 0.0}, {"const": 1.0},
                {"const": 2.0}, {"const": 1.0}, {"const": 2.0}, {"const": 1.0},
                {"const": -1.0},
                {"const": 1.0}, {"const": 0.0}, {"const": 1.0}, {"const": 0.0},
                {"const": 0.0}, {"const": 0.2}, {"const": 1.0}, {"const": 0.0}
            ]},
            {"kind": "BinaryOpUGen", "op": "mul", "inputs": [{"control": 0}, {"ugen": 0}]},
            {"kind": "Out", "inputs": [{"const": 0.0}, {"ugen": 1}]}
        ]
    }"#;
    for def in [
        gated.to_string(),
        curve_def().to_string(),
        local_def().to_string(),
        hold_def().to_string(),
        pitch_def().to_string(),
    ] {
        send(
            &mut server,
            "/def_send",
            vec![
                OscType::String("synth".into()),
                OscType::Blob(def.into_bytes()),
            ],
        );
    }
    let shape = Shape {
        def: "gated".into(),
        controls: Vec::new(),
        own: Vec::new(),
        channel: vec!["level".into()],
    };
    let note = note_graph(&shape);
    let channel = channel_graph(&["level".to_string()], std::slice::from_ref(&note));
    for graph in [&note, &channel] {
        send(
            &mut server,
            "/def_send",
            vec![
                OscType::String("graph".into()),
                OscType::Blob(graph.to_string().into_bytes()),
            ],
        );
    }
    // The channel's level: 0.1 at the start, 0.8 from a tenth of a second on.
    send(
        &mut server,
        "/buffer_alloc",
        vec![OscType::Int(0), OscType::Int(2), OscType::Int(1)],
    );
    pull(&mut server, 1);
    send(
        &mut server,
        "/buffer_set",
        vec![
            OscType::Int(0),
            OscType::Int(0),
            OscType::Float(0.1),
            OscType::Int(1),
            OscType::Float(0.8),
        ],
    );
    // The channel is made where the notes editor makes it: in a group that
    // follows the transport, which a stop does not freeze.
    send(
        &mut server,
        "/group_new",
        vec![OscType::Int(200), OscType::Int(0), OscType::Int(0)],
    );
    send(
        &mut server,
        "/transport_follow",
        vec![OscType::Int(0), OscType::Int(200)],
    );
    let name = channel["name"].as_str().unwrap().to_string();
    send(
        &mut server,
        "/graph_new",
        vec![
            OscType::String(name),
            OscType::Int(500),
            OscType::Int(1),
            OscType::Int(200),
            OscType::String("channel/level/buf".into()),
            OscType::Float(0.0),
            OscType::String("channel/level/step".into()),
            OscType::Float(4800.0),
        ],
    );
    let json = r#"{"notes": [[9600, 96000, {"graph": 500, "slot": "note.0"}, {}, "gate"]]}"#;
    send(
        &mut server,
        "/lane_set",
        vec![OscType::Int(LANE), OscType::String(json.into())],
    );
    play(&mut server);
    let mut out = pull(&mut server, 400);
    assert!(
        (out[out.len() - 1] - 0.8).abs() < 1e-3,
        "the note at the channel's level: {:?}",
        &out[out.len() - 3..]
    );
    send(&mut server, "/transport_stop", vec![OscType::Int(0)]);
    send(
        &mut server,
        "/transport_locateSample",
        vec![OscType::Int(0), OscType::Long(0)],
    );
    out = pull(&mut server, 200);
    let steps = out
        .windows(2)
        .map(|w| (w[1] - w[0]).abs())
        .fold(0.0f32, f32::max);
    assert!(
        steps < 0.01,
        "the release falls from 0.8 without a step (largest {steps})"
    );
    assert!(out.iter().any(|x| *x > 0.5), "and it is the release of 0.8");
}

/// **A loop that ends inside a note releases it at the wrap**, and the next
/// pass plays it again from its start.
#[test]
fn a_loop_ending_inside_a_note_releases_it_at_the_wrap() {
    let mut server = server();
    set_lane(&mut server, &[(4000, 12_000)]);
    send(
        &mut server,
        "/transport_loop",
        vec![OscType::Int(0), OscType::Long(0), OscType::Long(9600)],
    );
    play(&mut server);
    let out = pull(&mut server, 3 * 9600 / BLOCK_SIZE);
    assert_eq!(
        sounding(&out),
        vec![(4000, 9600), (13_600, 19_200), (23_200, 28_800)]
    );
}

/// **A loop that ends where the last note does plays it on every pass.**
#[test]
fn a_loop_ending_at_the_last_notes_end_plays_it_every_pass() {
    let mut server = server();
    set_lane(&mut server, &[(1000, 9600)]);
    send(
        &mut server,
        "/transport_loop",
        vec![OscType::Int(0), OscType::Long(0), OscType::Long(9600)],
    );
    play(&mut server);
    let out = pull(&mut server, 3 * 9600 / BLOCK_SIZE);
    assert_eq!(
        sounding(&out),
        vec![(1000, 9600), (10_600, 19_200), (20_200, 28_800)]
    );
}

/// **A loop's wrap leaves a releasing note its channel's last value**: the
/// channel's curve is low at the loop's start and high at its end, the note
/// held across the end is released on the seam, and its release falls from
/// the high value rather than stepping down to the low one.
#[test]
fn a_wrap_leaves_a_releasing_note_its_channels_last_value() {
    use clausters_core::events::event_graph::{
        Shape, channel_graph, curve_def, hold_def, local_def, note_graph, pitch_def,
    };

    let mut server = server();
    let gated = r#"{
        "name": "gated",
        "controls": [{"name": "level", "default": 0.5}, {"name": "gate", "default": 1.0}],
        "ugens": [
            {"kind": "EnvGen", "inputs": [
                {"control": 1}, {"const": 1.0}, {"const": 0.0}, {"const": 1.0},
                {"const": 2.0}, {"const": 1.0}, {"const": 2.0}, {"const": 1.0},
                {"const": -1.0},
                {"const": 1.0}, {"const": 0.0}, {"const": 1.0}, {"const": 0.0},
                {"const": 0.0}, {"const": 0.2}, {"const": 1.0}, {"const": 0.0}
            ]},
            {"kind": "BinaryOpUGen", "op": "mul", "inputs": [{"control": 0}, {"ugen": 0}]},
            {"kind": "Out", "inputs": [{"const": 0.0}, {"ugen": 1}]}
        ]
    }"#;
    for def in [
        gated.to_string(),
        curve_def().to_string(),
        local_def().to_string(),
        hold_def().to_string(),
        pitch_def().to_string(),
    ] {
        send(
            &mut server,
            "/def_send",
            vec![
                OscType::String("synth".into()),
                OscType::Blob(def.into_bytes()),
            ],
        );
    }
    let shape = Shape {
        def: "gated".into(),
        controls: Vec::new(),
        own: Vec::new(),
        channel: vec!["level".into()],
    };
    let note = note_graph(&shape);
    let channel = channel_graph(&["level".to_string()], std::slice::from_ref(&note));
    for graph in [&note, &channel] {
        send(
            &mut server,
            "/def_send",
            vec![
                OscType::String("graph".into()),
                OscType::Blob(graph.to_string().into_bytes()),
            ],
        );
    }
    // The channel's level: 0.1 until a tenth of a second, 0.8 after.
    send(
        &mut server,
        "/buffer_alloc",
        vec![OscType::Int(0), OscType::Int(2), OscType::Int(1)],
    );
    pull(&mut server, 1);
    send(
        &mut server,
        "/buffer_set",
        vec![
            OscType::Int(0),
            OscType::Int(0),
            OscType::Float(0.1),
            OscType::Int(1),
            OscType::Float(0.8),
        ],
    );
    send(
        &mut server,
        "/group_new",
        vec![OscType::Int(200), OscType::Int(0), OscType::Int(0)],
    );
    send(
        &mut server,
        "/transport_follow",
        vec![OscType::Int(0), OscType::Int(200)],
    );
    let name = channel["name"].as_str().unwrap().to_string();
    send(
        &mut server,
        "/graph_new",
        vec![
            OscType::String(name),
            OscType::Int(500),
            OscType::Int(1),
            OscType::Int(200),
            OscType::String("channel/level/buf".into()),
            OscType::Float(0.0),
            OscType::String("channel/level/step".into()),
            OscType::Float(4800.0),
        ],
    );
    // A note from 9600 past the loop's end at 19200.
    let json = r#"{"notes": [[9600, 30000, {"graph": 500, "slot": "note.0"}, {}, "gate"]]}"#;
    send(
        &mut server,
        "/lane_set",
        vec![OscType::Int(LANE), OscType::String(json.into())],
    );
    send(
        &mut server,
        "/transport_loop",
        vec![OscType::Int(0), OscType::Long(0), OscType::Long(19_200)],
    );
    play(&mut server);
    let out = pull(&mut server, 19_200 / BLOCK_SIZE + 60);
    assert!(
        (out[19_000] - 0.8).abs() < 1e-3,
        "at the channel's level before the seam"
    );
    let steps = out[19_000..]
        .windows(2)
        .map(|w| (w[1] - w[0]).abs())
        .fold(0.0f32, f32::max);
    assert!(
        steps < 0.01,
        "the release falls from 0.8 across the seam without a step (largest {steps})"
    );
}

/// The `probe` def: `freq * level` onto bus 0, so a voice's pitch and level
/// are what the output reads.
fn probe(server: &mut ClaustersHeadless) {
    let probe = r#"{
        "name": "probe",
        "controls": [{"name": "freq", "default": 440.0},
                     {"name": "level", "default": 1.0}],
        "ugens": [
            {"kind": "BinaryOpUGen", "op": "mul", "inputs": [{"control": 0}, {"control": 1}]},
            {"kind": "Out", "inputs": [{"const": 0.0}, {"ugen": 0}]}
        ]
    }"#;
    send(
        server,
        "/def_send",
        vec![
            OscType::String("synth".into()),
            OscType::Blob(probe.as_bytes().to_vec()),
        ],
    );
    send(
        server,
        "/midi_bind",
        vec![
            OscType::Int(0),
            OscType::String("probe".into()),
            OscType::Int(GROUP),
            OscType::Int(1),
        ],
    );
    send(
        server,
        "/midi_map",
        vec![
            OscType::Int(0),
            OscType::String("cc74".into()),
            OscType::String("level".into()),
        ],
    );
}

/// **A lane's MIDI 2.0 packets play as the live input's would**: a note-on
/// at 16-bit velocity sounds the channel's instrument at its key, a per-note
/// pitch bend retunes that note alone (12 of 48 semitones: an octave), the
/// registered per-note controller 74 moves the control CC 74 is mapped to,
/// and the note-off ends it.
#[test]
fn a_lanes_midi2_packets_play_per_note() {
    let mut server = server();
    probe(&mut server);
    let json = r#"{"ump": [
        [4800, 1083196672, 3221225472],
        [9600, 1080050944, 2684354560],
        [14400, 1073759562, 2147483648],
        [19200, 1082148096, 0]
    ]}"#;
    send(
        &mut server,
        "/lane_set",
        vec![OscType::Int(LANE), OscType::String(json.into())],
    );
    play(&mut server);
    let out = pull(&mut server, 400);
    assert_eq!(sounding(&out), vec![(4800, 19200)]);
    assert!((out[7000] - 440.0).abs() < 0.5, "at its key: {}", out[7000]);
    assert!(
        (out[12000] - 880.0).abs() < 0.5,
        "an octave up: {}",
        out[12000]
    );
    assert!(
        (out[16000] - 440.0).abs() < 1.0,
        "at half level: {}",
        out[16000]
    );
}

/// **`/midi_ump` is the live input's MIDI 2.0**: the same packets, now.
#[test]
fn midi_ump_plays_packets_now() {
    let mut server = server();
    probe(&mut server);
    // The binding's voices are made in the group the transport governs.
    play(&mut server);
    let words = |w: &[u32]| {
        w.iter()
            .map(|&w| OscType::Int(w as i32))
            .collect::<Vec<_>>()
    };
    send(&mut server, "/midi_ump", words(&[0x4090_4500, 0xC000_0000]));
    let out = pull(&mut server, 10);
    assert!((out[out.len() - 1] - 440.0).abs() < 0.5);
    send(&mut server, "/midi_ump", words(&[0x4060_4500, 0xA000_0000]));
    let out = pull(&mut server, 10);
    assert!(
        (out[out.len() - 1] - 880.0).abs() < 0.5,
        "{}",
        out[out.len() - 1]
    );
}

/// Binds MIDI channel 0 to a graph whose voice is gated, released in 10 ms,
/// its voices in the governed group.
fn bind_gated_graph(server: &mut ClaustersHeadless) {
    let gated = r#"{
        "name": "gated",
        "controls": [{"name": "level", "default": 0.5}, {"name": "gate", "default": 1.0}],
        "ugens": [
            {"kind": "EnvGen", "inputs": [
                {"control": 1}, {"const": 1.0}, {"const": 0.0}, {"const": 1.0},
                {"const": 2.0}, {"const": 1.0}, {"const": 2.0}, {"const": 1.0},
                {"const": -1.0},
                {"const": 1.0}, {"const": 0.0}, {"const": 1.0}, {"const": 0.0},
                {"const": 0.0}, {"const": 0.01}, {"const": 1.0}, {"const": 0.0}
            ]},
            {"kind": "BinaryOpUGen", "op": "mul", "inputs": [{"control": 0}, {"ugen": 0}]},
            {"kind": "Out", "inputs": [{"const": 0.0}, {"ugen": 1}]}
        ]
    }"#;
    send(
        server,
        "/def_send",
        vec![
            OscType::String("synth".into()),
            OscType::Blob(gated.as_bytes().to_vec()),
        ],
    );
    let voice = r#"{
        "name": "gvoice",
        "members": [{"def": "gated", "voice": true}],
        "surface": {
            "amp": [{"member": 0, "control": "level"}],
            "gate": [{"member": 0, "control": "gate"}]
        }
    }"#;
    send(
        server,
        "/def_send",
        vec![
            OscType::String("graph".into()),
            OscType::Blob(voice.as_bytes().to_vec()),
        ],
    );
    send(
        server,
        "/midi_bind",
        vec![
            OscType::Int(0),
            OscType::String("gvoice".into()),
            OscType::Int(GROUP),
            OscType::Int(1),
            OscType::Int(1),
        ],
    );
}

/// **A MIDI note on a GraphDef voice goes with its voice.** A gate-aware
/// binding releases a graph voice through its `gate` port; the member's
/// envelope then frees it, and the voice -- the slot group around it, which
/// has nothing left to run -- goes too, whether or not the def marked the
/// member `ends`.
#[test]
fn a_midi_graph_voice_released_by_its_gate_leaves_no_slot() {
    let mut server = server();
    bind_gated_graph(&mut server);
    // The voices go into the governed group, which plays while the transport
    // rolls.
    play(&mut server);
    pull(&mut server, 2);
    let nodes_before = subtree(&mut server, GROUP);
    // Three notes, each held and released through the gate.
    for key in [60u32, 64, 67] {
        send(
            &mut server,
            "/midi_ump",
            vec![OscType::Int((0x2090_0064 | (key << 8)) as i32)],
        );
        let held = pull(&mut server, 8);
        assert!(held.iter().any(|x| *x != 0.0), "note {key} sounds");
        send(
            &mut server,
            "/midi_ump",
            vec![OscType::Int((0x2080_0000 | (key << 8)) as i32)],
        );
        // The 10 ms release, and the turns that carry its end back.
        pull(&mut server, 32);
        pull(&mut server, 4);
    }
    pull(&mut server, 4);
    assert_eq!(
        subtree(&mut server, GROUP),
        nodes_before,
        "every voice went with its note"
    );
}

/// **The sustain pedal holds a graph's voices**, which end where the lane or
/// the live input ends them: a note let go under it sounds until the pedal is,
/// one struck again on its key ends the one held, and one let go with the pedal
/// up ends there.
#[test]
fn the_pedal_holds_a_graphs_voices_live_and_from_a_lane() {
    const DOWN: [u8; 3] = [0xb0, 64, 127];
    const UP: [u8; 3] = [0xb0, 64, 0];
    let near = |spans: Vec<(usize, usize)>, from: usize, to: usize| {
        assert_eq!(spans.len(), 1, "{spans:?}");
        let release = SR as usize / 100 + BLOCK_SIZE;
        assert!(
            spans[0].0.abs_diff(from) <= BLOCK_SIZE,
            "{spans:?} from {from}"
        );
        assert!(
            (to..to + release).contains(&spans[0].1),
            "{spans:?} to {to}"
        );
    };
    // from a lane: let go at 9600, and the pedal at 19200
    let mut server = server();
    bind_gated_graph(&mut server);
    let note = [(4800, [0x90, 60, 100]), (9600, [0x80, 60, 0])];
    set_midi(&mut server, &[note[0], (7200, DOWN), note[1], (19200, UP)]);
    play(&mut server);
    near(sounding(&pull(&mut server, 400)), 4800, 19200);
    // the pedal up before the note is: the note's own end
    let mut server = self::server();
    bind_gated_graph(&mut server);
    set_midi(&mut server, &[note[0], (5000, DOWN), (7200, UP), note[1]]);
    play(&mut server);
    near(sounding(&pull(&mut server, 400)), 4800, 9600);

    // live
    let mut server = self::server();
    bind_gated_graph(&mut server);
    play(&mut server);
    pull(&mut server, 2);
    let before = subtree(&mut server, GROUP);
    let say = |server: &mut ClaustersHeadless, [a, b, c]: [u8; 3]| {
        let word = 0x2000_0000 | (u32::from(a) << 16) | (u32::from(b) << 8) | u32::from(c);
        send(server, "/midi_ump", vec![OscType::Int(word as i32)]);
        // the release, and the turns that carry an end back
        pull(server, 32);
        pull(server, 4);
    };
    say(&mut server, DOWN);
    say(&mut server, [0x90, 60, 100]);
    let one = subtree(&mut server, GROUP);
    assert!(one > before);
    say(&mut server, [0x80, 60, 0]);
    assert_eq!(subtree(&mut server, GROUP), one, "held by the pedal");
    say(&mut server, [0x90, 60, 100]);
    assert_eq!(subtree(&mut server, GROUP), one, "struck again, one voice");
    say(&mut server, [0x80, 60, 0]);
    say(&mut server, UP);
    assert_eq!(subtree(&mut server, GROUP), before, "let go with the pedal");
    say(&mut server, [0x90, 60, 100]);
    say(&mut server, [0x80, 60, 0]);
    assert_eq!(subtree(&mut server, GROUP), before, "the pedal is up");
}

/// How many nodes are under `group`, from `/group_queryTree`.
fn subtree(server: &mut ClaustersHeadless, group: i32) -> usize {
    let mut buf = vec![0u8; 64 * 1024];
    while server.poll_into(&mut buf).is_some() {}
    send(server, "/group_queryTree", vec![OscType::Int(group)]);
    pull(server, 1);
    while let Some(len) = server.poll_into(&mut buf) {
        if let Ok(OscPacket::Message(m)) = clausters::osc::decode_packet(&buf[..len])
            && m.addr == "/group_queryTree.reply"
        {
            // flag, group, children, name, then an id, its children and its
            // def's name per node.
            return m.args[4..]
                .iter()
                .filter(|a| matches!(a, OscType::String(_)))
                .count();
        }
    }
    panic!("no /group_queryTree.reply");
}

/// **A lane's line plays as one held voice.** Three notes joined into one
/// line on a def whose level is lagged: a joined note sets the synth the line
/// started -- the level glides into it -- where a new synth would start at its
/// level at once; and the line ends on its last note's end.
#[test]
fn a_lanes_joined_notes_are_one_held_voice() {
    let mut server = server();
    let glide = r#"{
        "name": "glide",
        "controls": [{"name": "level", "default": 0.5}],
        "ugens": [
            {"kind": "Lag", "inputs": [{"control": 0}, {"const": 0.01}]},
            {"kind": "Out", "inputs": [{"const": 0.0}, {"ugen": 0}]}
        ]
    }"#;
    send(
        &mut server,
        "/def_send",
        vec![
            OscType::String("synth".into()),
            OscType::Blob(glide.as_bytes().to_vec()),
        ],
    );
    let json = r#"{"notes": [
        [1000, 4800, "glide", {"level": 0.25}, "free"],
        [4800, 9600, "glide", {"level": 0.5}, "free", 0],
        [9600, 14400, "glide", {"level": 0.75}, "free", 1]
    ]}"#;
    send(
        &mut server,
        "/lane_set",
        vec![OscType::Int(LANE), OscType::String(json.into())],
    );
    play(&mut server);
    let out = pull(&mut server, 300);
    assert_eq!(
        sounding(&out),
        vec![(1000, 14400)],
        "one line, released at its end"
    );
    assert!((out[4000] - 0.25).abs() < 1e-3);
    assert!(
        out[4810] > 0.25 && out[4810] < 0.4,
        "the joined note glides from the held level: {}",
        out[4810]
    );
    assert!((out[9000] - 0.5).abs() < 1e-3);
    assert!((out[14000] - 0.75).abs() < 1e-3);
}

/// **A locate into a line still ends it**: the note the position lands on
/// starts the line's node, and releases it at the line's end.
#[test]
fn a_line_entered_midway_still_ends() {
    let mut server = server();
    let json = r#"{"notes": [
        [1000, 4800, "dc", {"level": 0.25}, "free"],
        [4800, 9600, "dc", {"level": 0.5}, "free", 0],
        [9600, 14400, "dc", {"level": 0.75}, "free", 1]
    ]}"#;
    send(
        &mut server,
        "/lane_set",
        vec![OscType::Int(LANE), OscType::String(json.into())],
    );
    send(
        &mut server,
        "/transport_locateSample",
        vec![OscType::Int(0), OscType::Long(4000)],
    );
    play(&mut server);
    let out = pull(&mut server, 300);
    // From the locate: the second note starts the node at 800 samples in,
    // the third continues it, and the line ends at 14400 - 4000.
    assert_eq!(sounding(&out), vec![(800, 10400)]);
    assert!((out[9000] - 0.75).abs() < 1e-3, "{}", out[9000]);
}

/// **A `pvoice` line sounds the same from a pattern and from a lane**: a
/// pattern gives a `Voices` node its notes as `/node_event`s, each joined
/// note-on joining the one before; a sequence rendered from it is a lane
/// whose notes carry their joins. Both are one held voice gliding across
/// the line, sample for sample.
#[test]
fn a_joined_line_on_a_node_is_the_same_from_a_lane_and_from_events() {
    const VOICES: i32 = 2000;
    let block = BLOCK_SIZE as u64;
    // On block boundaries, where an event sent between blocks lands too.
    let edges = [8 * block, 40 * block, 72 * block, 104 * block];
    let keys = [60, 64, 67];
    let render = |by_lane: bool| {
        let mut server = server();
        let pitch = r#"{
            "name": "pitch",
            "controls": [{"name": "freq", "default": 440.0}],
            "ugens": [
                {"kind": "Mul", "inputs": [{"control": 0}, {"const": 0.001}]},
                {"kind": "Lag", "inputs": [{"ugen": 0}, {"const": 0.01}]},
                {"kind": "Out", "inputs": [{"const": 0.0}, {"ugen": 1}]}
            ]
        }"#;
        send(
            &mut server,
            "/def_send",
            vec![
                OscType::String("synth".into()),
                OscType::Blob(pitch.as_bytes().to_vec()),
            ],
        );
        send(
            &mut server,
            "/voices_new",
            vec![
                OscType::String("pitch".into()),
                OscType::Int(VOICES),
                OscType::Int(0),
                OscType::Int(0),
                OscType::Int(2),
            ],
        );
        if by_lane {
            let notes: Vec<String> = (0..3)
                .map(|i| {
                    let joins = if i == 0 {
                        String::new()
                    } else {
                        format!(", {}", i - 1)
                    };
                    format!(
                        r#"[{}, {}, {{"node": {VOICES}}}, {{"key": {}}}, "gate"{joins}]"#,
                        edges[i],
                        edges[i + 1],
                        keys[i]
                    )
                })
                .collect();
            send(
                &mut server,
                "/lane_set",
                vec![
                    OscType::Int(LANE),
                    OscType::String(format!(r#"{{"notes": [{}]}}"#, notes.join(", "))),
                ],
            );
            play(&mut server);
            return pull(&mut server, 120);
        }
        let mut out = Vec::new();
        let mut at = 0u64;
        for (i, edge) in edges.iter().enumerate() {
            out.extend(pull(&mut server, ((edge - at) / block) as usize));
            at = *edge;
            let event = match i {
                0 => format!(r#"{{"kind": "note_on", "key": {}, "note_id": 1}}"#, keys[0]),
                3 => r#"{"kind": "note_off", "note_id": 3}"#.to_string(),
                _ => format!(
                    r#"{{"kind": "note_on", "key": {}, "note_id": {}, "joins": {i}}}"#,
                    keys[i],
                    i + 1
                ),
            };
            send(
                &mut server,
                "/node_event",
                vec![OscType::Int(VOICES), OscType::String(event)],
            );
        }
        out.extend(pull(&mut server, 120 - (at / block) as usize));
        out
    };
    let (lane, events) = (render(true), render(false));
    assert_eq!(
        sounding(&lane),
        vec![(edges[0] as usize, edges[3] as usize)]
    );
    let glide = edges[1] as usize + 10;
    assert!(
        lane[glide] > lane[glide - 20] && lane[glide] < 0.329,
        "the joined note glides on the held voice: {}",
        lane[glide]
    );
    assert_eq!(lane, events, "a lane's line is the pattern's line");
}

/// **A pedal a lane tells a node holds the lane's notes there**, and nobody
/// else's: let go on its sample, or by the stop that releases the notes, after
/// which a note played is not held.
#[test]
fn a_lanes_pedal_holds_its_own_notes_on_a_node() {
    const VOICES: i32 = 2000;
    let block = BLOCK_SIZE as u64;
    let mut server = server();
    let level = r#"{
        "name": "level",
        "controls": [{"name": "amp", "default": 0.0}, {"name": "gate", "default": 0.0}],
        "ugens": [
            {"kind": "Mul", "inputs": [{"control": 0}, {"control": 1}]},
            {"kind": "Out", "inputs": [{"const": 0.0}, {"ugen": 0}]}
        ]
    }"#;
    send(
        &mut server,
        "/def_send",
        vec![
            OscType::String("synth".into()),
            OscType::Blob(level.as_bytes().to_vec()),
        ],
    );
    send(
        &mut server,
        "/voices_new",
        vec![
            OscType::String("level".into()),
            OscType::Int(VOICES),
            OscType::Int(0),
            OscType::Int(0),
            OscType::Int(4),
        ],
    );
    let pedal = |at: u64, value: f64| {
        let event = serde_json::json!({"kind": "controller", "controller": 64, "value": value});
        serde_json::json!([at, "/node_event", VOICES, event.to_string()])
    };
    let lane = serde_json::json!({
        "notes": [[0, 8 * block, {"node": VOICES}, {"key": 60, "velocity": 0.5}, "gate"],
                  [48 * block, 56 * block, {"node": VOICES}, {"key": 62, "velocity": 0.5}, "gate"]],
        "messages": [pedal(4 * block, 1.0), pedal(24 * block, 0.0), pedal(50 * block, 1.0)],
    });
    send(
        &mut server,
        "/lane_set",
        vec![OscType::Int(LANE), OscType::String(lane.to_string())],
    );
    play(&mut server);
    let heard = pull(&mut server, 72);
    assert_eq!(
        sounding(&heard),
        vec![
            (0, 24 * block as usize),
            (48 * block as usize, 72 * block as usize)
        ],
        "the first to where the pedal is let go, the second under it"
    );
    send(&mut server, "/transport_stop", vec![OscType::Int(0)]);
    pull(&mut server, 4);
    assert!(sounding(&pull(&mut server, 4)).is_empty());
    let note = |server: &mut ClaustersHeadless, event: &str| {
        send(
            server,
            "/node_event",
            vec![OscType::Int(VOICES), OscType::String(event.into())],
        );
        sounding(&pull(server, 4)).len()
    };
    let on = r#"{"kind": "note_on", "key": 64, "note_id": 1}"#;
    assert_eq!(note(&mut server, on), 1);
    let off = r#"{"kind": "note_off", "note_id": 1}"#;
    assert_eq!(note(&mut server, off), 0, "no pedal was left down");
}

/// **A score plays its lanes as the live server does**: on the exact sample,
/// from where a locate in the middle of a block lands, and once per pass of a
/// loop, with a lane of more notes than one block reaches.
#[test]
fn a_score_s_lane_sounds_where_its_transport_stands() {
    use clausters::server::render::{OscScore, RenderConfig, render};

    let dc = r#"{"name": "dc", "controls": [{"name": "level", "default": 0.5}],
        "ugens": [{"kind": "Out", "inputs": [{"const": 0.0}, {"control": 0}]}]}"#;
    let message = |addr: &str, args: Vec<OscType>| OscMessage {
        addr: addr.into(),
        args,
    };
    let int = OscType::Int;
    let at = |frame: u64| frame as f64 / SR;
    let made = |notes: &[(u64, u64)]| {
        let notes: Vec<String> = notes
            .iter()
            .map(|(a, b)| format!(r#"[{a}, {b}, "dc", {{}}, "free"]"#))
            .collect();
        vec![
            message(
                "/def_send",
                vec![
                    OscType::String("synth".into()),
                    OscType::Blob(dc.as_bytes().to_vec()),
                ],
            ),
            message("/group_new", vec![int(GROUP), int(1), int(0)]),
            message("/transport_group", vec![int(0), int(GROUP)]),
            message("/lane_new", vec![int(0), int(LANE), int(GROUP)]),
            message(
                "/lane_set",
                vec![
                    int(LANE),
                    OscType::String(format!(r#"{{"notes": [{}]}}"#, notes.join(", "))),
                ],
            ),
        ]
    };
    let play = || message("/transport_play", vec![int(0)]);
    let spans = |events: Vec<(f64, Vec<OscMessage>)>| {
        let score = OscScore::new(events).unwrap();
        let mut frames = Vec::new();
        let config = RenderConfig {
            sample_rate: SR,
            channels: 1,
            ..RenderConfig::default()
        };
        render(&score, &config, |chunk| {
            frames.extend_from_slice(chunk);
            Ok(())
        })
        .unwrap();
        sounding(&frames)
    };

    let mut start = made(&[(0, 10), (1_003, 1_100), (30_000, 30_050)]);
    start.push(play());
    assert_eq!(
        spans(vec![(0.0, start), (at(40_000), Vec::new())]),
        [(0, 10), (1_003, 1_100), (30_000, 30_050)]
    );

    // Located from 1010 to 30000, both inside one block: the note before the
    // jump sounds, and the one it lands on starts with it.
    let mut start = made(&[(1_005, 1_008), (30_000, 30_050)]);
    start.push(play());
    let locate = message(
        "/transport_locateSample",
        vec![int(0), OscType::Long(30_000)],
    );
    assert_eq!(
        spans(vec![
            (0.0, start),
            (at(1_010), vec![locate]),
            (at(2_000), Vec::new())
        ]),
        [(1_005, 1_008), (1_010, 1_060)]
    );

    let mut start = made(&[(100, 150)]);
    start.push(message(
        "/transport_loop",
        vec![int(0), OscType::Long(0), OscType::Long(500)],
    ));
    start.push(play());
    assert_eq!(
        spans(vec![(0.0, start), (at(1_500), Vec::new())]),
        [(100, 150), (600, 650), (1_100, 1_150)]
    );
}

/// **A chain plays its spans in their order**, on and back and one twice, with
/// their notes on the samples each comes to: a note across the end of a span
/// is released there, one before the start of the next is not played, and the
/// transport stops on the end mark once out of the last.
#[test]
fn a_chain_plays_the_notes_of_its_spans_in_their_order() {
    let mut server = server();
    // one in each span, the first past its end; and one in none of them
    set_lane(
        &mut server,
        &[(4000, 12_000), (12_000, 13_000), (20_000, 21_000)],
    );
    let mut args = vec![OscType::Int(0), OscType::Int(0)];
    for (start, end) in [(19_200, 24_000), (0, 9600), (19_200, 24_000), (0, 4800)] {
        args.extend([OscType::Long(start), OscType::Long(end)]);
    }
    send(&mut server, "/transport_chain", args);
    send(
        &mut server,
        "/transport_end",
        vec![OscType::Int(0), OscType::Long(4800), OscType::Long(0)],
    );
    send(
        &mut server,
        "/transport_locateSample",
        vec![OscType::Int(0), OscType::Long(19_200)],
    );
    play(&mut server);
    let out = pull(&mut server, 40_000 / BLOCK_SIZE);
    assert_eq!(
        sounding(&out),
        vec![
            (800, 1800),
            (4800 + 4000, 4800 + 9600),
            (14_400 + 800, 14_400 + 1800),
            (19_200 + 4000, 19_200 + 4800),
        ]
    );
}

/// **A chain that repeats starts over**, and one shorter than the lanes are
/// fed ahead plays every note of every pass.
#[test]
fn a_chain_that_repeats_starts_over() {
    let mut server = server();
    set_lane(&mut server, &[(200, 300), (5000, 5100)]);
    let mut args = vec![OscType::Int(0), OscType::Int(1)];
    for (start, end) in [(0, 1000), (4800, 5800)] {
        args.extend([OscType::Long(start), OscType::Long(end)]);
    }
    send(&mut server, "/transport_chain", args);
    play(&mut server);
    let out = pull(&mut server, 4000 / BLOCK_SIZE);
    assert_eq!(
        sounding(&out),
        vec![(200, 300), (1200, 1300), (2200, 2300), (3200, 3300)]
    );
}
