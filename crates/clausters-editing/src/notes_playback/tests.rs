use clausters_core::wire::ids::{IdShare, ServerShape};
use clausters_document::events::Event;
use serde_json::json;

use super::*;

const SR: f64 = 100.0;

fn ids() -> IdSpaces {
    IdSpaces::new(
        ServerShape {
            max_nodes: 1024,
            audio_buses: 1024,
            outputs: 2,
            inputs: 0,
            control_buses: 16384,
            buffers: 1024,
            transports: 8,
            event_buses: 64,
        },
        IdShare::WHOLE,
    )
}

/// Two notes and a marker, two beats a second.
fn sequence() -> EventSequence {
    let mut seq = EventSequence::new(vec![
        Event::new(
            0.0,
            json!({"midinote": 69, "sustain": 1.0, "instrument": "default", "amp": 0.2}),
        ),
        Event::new(
            2.0,
            json!({"midinote": 64, "sustain": 1.0, "instrument": "default"}),
        ),
        Event::new(
            1.0,
            json!({"type": "osc", "addr": "/cue", "args": [1, "a"]}),
        ),
    ]);
    seq.tempo_map = Some(TempoMap::new(2.0));
    seq
}

fn addrs(steps: &[Step]) -> Vec<String> {
    steps
        .iter()
        .filter_map(|step| match step {
            Step::Send(m) => Some(m.addr.clone()),
            _ => None,
        })
        .collect()
}

/// The data of the `/lane_set` among `steps`.
fn lane_data(steps: &[Step]) -> Option<Value> {
    given(steps, "/lane_set")
}

/// The JSON of the `command` among `steps`.
fn given(steps: &[Step], command: &str) -> Option<Value> {
    steps.iter().find_map(|step| match step {
        Step::Send(m) if m.addr == command => match &m.args[1] {
            OscType::String(json) => serde_json::from_str(json).ok(),
            _ => None,
        },
        _ => None,
    })
}

/// **A sequence is placed through its own tempo map, and its lane data is
/// the core's rendering of each event** -- a note in samples, the def, the
/// pitch as `freq`, the level as `amp`, and how it is released; an OSC event
/// as its message.
#[test]
fn a_sequence_becomes_lane_data_in_samples() {
    let data = json!(data(&placed(&sequence()), SR, &[], &|_| None));
    // Two beats a second at 100 samples a second: beat 2 is sample 100.
    let notes = data["notes"].as_array().unwrap();
    assert_eq!(notes.len(), 2);
    assert_eq!(notes[0][0], json!(0));
    assert_eq!(notes[0][1], json!(50));
    assert_eq!(notes[0][2], json!("default"));
    assert!((notes[0][3]["freq"].as_f64().unwrap() - 440.0).abs() < 1e-3);
    assert!((notes[0][3]["amp"].as_f64().unwrap() - 0.2).abs() < 1e-6);
    assert_eq!(notes[0][4], json!("gate"), "the default def is gated");
    assert_eq!(
        (notes[1][0].clone(), notes[1][1].clone()),
        (json!(100), json!(150))
    );
    // Beat 1 is sample 50: the marker is a message the server runs.
    assert_eq!(data["messages"], json!([[50, "/cue", 1, "a"]]));
    assert!(data.get("midi").is_none());
}

/// **A MIDI event is the message the core spells it as**, at its sample, for
/// the server to play through the channel's binding.
#[test]
fn a_midi_event_becomes_a_lane_midi_message() {
    let mut seq = EventSequence::new(vec![
        Event::new(
            1.0,
            json!({"type": "midi", "midicmd": "note_on", "midinote": 60, "velocity": 100}),
        ),
        Event::new(
            2.0,
            json!({"type": "midi", "midicmd": "cc", "cc": 7, "value": 64, "channel": 2}),
        ),
    ]);
    seq.tempo_map = Some(TempoMap::new(2.0));
    let data = json!(data(&placed(&seq), SR, &[], &|_| None));
    assert_eq!(
        data["midi"],
        json!([[50, 0x90, 60, 100], [100, 0xB2, 7, 64]])
    );
    assert!(data.get("notes").is_none());
}

/// **A play makes the lane once, gives it the sequence, and hands the rest to
/// the transport**: any end it was left with cleared, a locate and a roll --
/// no clock and no stamped bundle.
#[test]
fn a_play_is_the_lanes_data_and_the_transports_verbs() {
    let mut playback = NotesPlayback::new();
    let mut ids = ids();
    let steps = playback.play(&sequence(), 1.0, SR, &mut ids).unwrap();
    let sent = addrs(&steps);
    let lane_new = steps
        .iter()
        .find_map(|s| match s {
            Step::Send(m) if m.addr == "/lane_new" => Some(m.args.clone()),
            _ => None,
        })
        .expect("a lane");
    let group = playback.applier.node(GOVERNED).unwrap();
    let follows = playback.applier.node(EDITOR).unwrap();
    assert_eq!(
        lane_new,
        vec![
            OscType::Int(playback.transport().expect("a play takes one")),
            OscType::Int(group),
            OscType::Int(follows)
        ],
        "on its transport, named by the governed group, playing into the one \
         that follows -- which a stop does not freeze"
    );
    assert!(lane_data(&steps).is_some());
    for addr in [
        "/transport_end",
        "/transport_locateSample",
        "/transport_play",
    ] {
        assert!(sent.contains(&addr.to_string()), "{addr} in {sent:?}");
    }
    assert!(!sent.contains(&"/sched_atTransport".to_string()));
    assert!(playback.rolling());

    // A second play makes nothing again.
    let again = addrs(&playback.play(&sequence(), 0.0, SR, &mut ids).unwrap());
    assert!(!again.contains(&"/lane_new".to_string()));
}

/// **An edit gives the lane what changed**, by the notes' ids, the whole of it
/// when it holds nothing, and nothing before a play.
#[test]
fn an_update_gives_the_lane_what_changed() {
    let mut playback = NotesPlayback::new();
    let mut ids = ids();
    assert!(
        playback
            .update(&sequence(), SR, &mut ids)
            .unwrap()
            .is_empty(),
        "no lane yet"
    );
    playback.play(&sequence(), 0.0, SR, &mut ids).unwrap();
    let mut edited = sequence();
    edited.events.pop();
    let steps = playback.update(&edited, SR, &mut ids).unwrap();
    assert!(lane_data(&steps).is_none());
    assert_eq!(given(&steps, "/lane_amend"), Some(json!({"removed": [1]})));
    let again = playback.update(&edited, SR, &mut ids).unwrap();
    assert!(again.is_empty(), "the lane holds it already: {again:?}");
    assert!(
        !addrs(&steps).contains(&"/transport_end".to_string()),
        "an open pass has no end to follow"
    );
}

/// **A pass is open by default**, as a multitrack's is; at the contents it
/// ends where the last note does, and an end marker is a beat -- each going
/// back to the position cursor. Stopped, nothing is marked: the next play
/// reads the end and the cursor a cue moved.
#[test]
fn a_pass_ends_where_it_is_asked_to() {
    let end_mark = |steps: &[Step]| {
        steps.iter().find_map(|step| match step {
            Step::Send(m) if m.addr == "/transport_end" => Some(m.args[1..].to_vec()),
            _ => None,
        })
    };
    let mut playback = NotesPlayback::new();
    playback.play(&sequence(), 0.0, SR, &mut ids()).unwrap();
    assert_eq!(playback.end(), End::Open);
    // Two beats a second at 100 samples a second: the last note, at beat 2
    // for one beat, ends on sample 150.
    let contents = playback.set_end(End::Contents, &sequence(), SR);
    assert_eq!(
        end_mark(&contents),
        Some(vec![OscType::Long(150), OscType::Long(0)])
    );
    playback.set_rolling(false);
    let cued = playback.cue(&sequence(), 1.0, SR);
    assert_eq!(addrs(&cued), ["/transport_locateSample"]);
    assert!(
        playback.set_end(End::At(2.0), &sequence(), SR).is_empty(),
        "stopped: the next play reads it"
    );
    let played = playback.play(&sequence(), 1.0, SR, &mut ids()).unwrap();
    assert_eq!(
        end_mark(&played),
        Some(vec![OscType::Long(100), OscType::Long(50)]),
        "the marker, back to the cursor"
    );
    assert_eq!(
        end_mark(&playback.set_end(End::Open, &sequence(), SR)),
        Some(vec![]),
        "open clears it"
    );
}

/// **Contents that last longer than their notes end where they do**: a
/// page's pass ends at its last barline, with notes and with none.
#[test]
fn a_pass_over_a_page_ends_with_its_page() {
    let end_mark = |steps: &[Step]| {
        // what the pass was before is cleared first
        steps.iter().rev().find_map(|step| match step {
            Step::Send(m) if m.addr == "/transport_end" => Some(m.args[1..].to_vec()),
            _ => None,
        })
    };
    let silent = EventSequence::default();
    for (sequence, beats) in [(sequence(), 4.0), (silent, 2.0)] {
        let secs = map(&sequence).secs_at(beats);
        let mut playback = NotesPlayback::new().ending(End::Contents);
        playback.set_length(Some(beats));
        let steps = playback.play(&sequence, 0.0, SR, &mut ids()).unwrap();
        assert_eq!(
            end_mark(&steps),
            Some(vec![OscType::Long((secs * SR) as i64), OscType::Long(0)])
        );
    }
}

/// **A stop goes back, and a close frees the lane and the groups.**
#[test]
fn a_stop_goes_back_and_a_close_frees_the_lane() {
    let mut playback = NotesPlayback::new();
    let mut ids = ids();
    playback.play(&sequence(), 0.0, SR, &mut ids).unwrap();
    assert_eq!(
        addrs(&playback.stop(&sequence(), 2.0, SR)),
        ["/transport_stop", "/transport_locateSample"],
        "an open pass: nothing to mark"
    );
    let closed = addrs(&playback.close(&mut ids).unwrap());
    assert!(closed.contains(&"/lane_free".to_string()));
    assert!(closed.contains(&"/node_free".to_string()));
    assert!(playback.close(&mut ids).unwrap().is_empty(), "once");
}

/// **Each playback takes a transport of its own**, above the one addressed by
/// number, so two sequences play together; a close gives it
/// back, and with none left the refusal says what to do.
#[test]
fn each_playback_takes_a_transport_and_a_close_gives_it_back() {
    use clausters_core::wire::ids::{FIXED_TRANSPORTS, Space};

    let mut ids = ids();
    let mut a = NotesPlayback::new();
    let mut b = NotesPlayback::new();
    assert_eq!(a.transport(), None, "none before it plays");
    a.play(&sequence(), 0.0, SR, &mut ids).unwrap();
    b.play(&sequence(), 0.0, SR, &mut ids).unwrap();
    let (ta, tb) = (a.transport().unwrap(), b.transport().unwrap());
    assert_eq!(ta, FIXED_TRANSPORTS as i32);
    assert_ne!(ta, tb);
    let on = |steps: &[Step], transport: i32| {
        steps.iter().all(|step| match step {
            Step::Send(m) if m.addr.starts_with("/transport_") || m.addr == "/lane_new" => {
                m.args.first() == Some(&OscType::Int(transport))
            }
            _ => true,
        })
    };
    assert!(on(&a.stop(&sequence(), 0.0, SR), ta));
    assert!(on(&b.stop(&sequence(), 0.0, SR), tb));

    a.close(&mut ids).unwrap();
    assert_eq!(a.transport(), None);
    assert_eq!(ids.in_use(Space::Transports), 1);
    let mut c = NotesPlayback::new();
    assert_ne!(
        c.alloc_transport(&mut ids),
        Ok(tb),
        "never one that is held"
    );

    // Eight transports, one of them fixed: seven to take, and two are held.
    let mut held: Vec<NotesPlayback> = (0..5).map(|_| NotesPlayback::new()).collect();
    for playback in &mut held {
        playback.alloc_transport(&mut ids).unwrap();
    }
    let mut over = NotesPlayback::new();
    let refused: Value = serde_json::from_str(&call_json(
        &mut over,
        &sequence(),
        r#"{"verb": "open"}"#,
        &mut ids,
    ))
    .unwrap();
    assert!(
        refused["error"]
            .as_str()
            .is_some_and(|e| e.contains("--transports")),
        "{refused}"
    );
    let played: Value = serde_json::from_str(&call_json(
        &mut over,
        &sequence(),
        r#"{"verb": "play", "from": 0, "rate": 100}"#,
        &mut ids,
    ))
    .unwrap();
    assert!(played["error"].is_string(), "and so is a play: {played}");

    // One handed in is the caller's: it is not taken and not given back.
    let mut fixed = NotesPlayback::on(1);
    assert_eq!(fixed.alloc_transport(&mut ids), Ok(1));
    fixed.close(&mut ids).unwrap();
    assert_eq!(fixed.transport(), Some(1));
}

/// **A cue locates a stopped transport on the beat's sample** and leaves a
/// rolling one alone.
#[test]
fn a_cue_locates_a_stopped_transport_and_leaves_a_rolling_one() {
    let mut playback = NotesPlayback::new();
    assert!(
        playback.cue(&sequence(), 3.0, SR).is_empty(),
        "nothing of it is on the server before it has a transport"
    );
    playback.alloc_transport(&mut ids()).unwrap();
    let cued = playback.cue(&sequence(), 3.0, SR);
    assert_eq!(addrs(&cued), ["/transport_locateSample"]);
    // Two beats a second at 100 samples a second: beat 3 is sample 150.
    let Step::Send(locate) = &cued[0] else {
        panic!("a send");
    };
    assert!(matches!(locate.args.last(), Some(OscType::Long(150))));
    playback.play(&sequence(), 0.0, SR, &mut ids()).unwrap();
    assert!(playback.cue(&sequence(), 1.0, SR).is_empty());
}

/// The door answers steps, and names the verbs it has.
#[test]
fn the_door_answers_steps() {
    let mut playback = NotesPlayback::new();
    let mut ids = ids();
    let answer: Value = serde_json::from_str(&call_json(
        &mut playback,
        &sequence(),
        r#"{"verb": "play", "from": 0, "rate": 100}"#,
        &mut ids,
    ))
    .unwrap();
    assert!(answer["steps"].as_array().is_some_and(|s| !s.is_empty()));
    let refused: Value = serde_json::from_str(&call_json(
        &mut playback,
        &sequence(),
        r#"{"verb": "replan"}"#,
        &mut ids,
    ))
    .unwrap();
    assert!(
        refused["error"].is_string(),
        "replanning is the transport's now"
    );
}

/// **The space bar's pass over a range**: from its start to its end, going
/// back to the cursor; and the loop switch loops the range -- or, with none,
/// every note.
#[test]
fn a_pass_over_a_range_ends_there_and_the_loop_switch_loops_it() {
    // The last of each: the first play also clears whatever end it found.
    let args_of = |steps: &[Step], addr: &str| {
        steps.iter().rev().find_map(|step| match step {
            Step::Send(m) if m.addr == addr => Some(m.args[1..].to_vec()),
            _ => None,
        })
    };
    let mut playback = NotesPlayback::new();
    // Two beats a second at 100 samples a second.
    let steps = playback
        .play_pass(&sequence(), 1.0, Some((2.0, 3.0)), false, SR, &mut ids())
        .unwrap();
    assert_eq!(
        args_of(&steps, "/transport_end"),
        Some(vec![OscType::Long(150), OscType::Long(50)]),
        "ends at the range's end, back to the cursor"
    );
    assert_eq!(
        args_of(&steps, "/transport_locateSample"),
        Some(vec![OscType::Long(100)]),
        "starts at the range's start"
    );
    let looped = playback
        .play_pass(&sequence(), 0.0, Some((2.0, 3.0)), true, SR, &mut ids())
        .unwrap();
    assert_eq!(
        args_of(&looped, "/transport_loop"),
        Some(vec![OscType::Long(100), OscType::Long(150)])
    );
    let whole = playback
        .play_pass(&sequence(), 0.0, None, true, SR, &mut ids())
        .unwrap();
    assert_eq!(
        args_of(&whole, "/transport_loop"),
        Some(vec![OscType::Long(0), OscType::Long(150)]),
        "every note: the last one ends on beat 3"
    );
}

/// **The loop switch changes the pass in progress**: switched on it loops the
/// range from where the transport stands, with nothing located or restarted;
/// switched off it ends at the range's end and goes back to the cursor; and
/// stopped it asks nothing, since the next play reads the switch.
#[test]
fn the_loop_switch_changes_the_pass_in_progress() {
    let args_of = |steps: &[Step], addr: &str| {
        steps.iter().rev().find_map(|step| match step {
            Step::Send(m) if m.addr == addr => Some(m.args[1..].to_vec()),
            _ => None,
        })
    };
    let mut playback = NotesPlayback::new();
    assert!(
        playback
            .set_loop(&sequence(), Some((2.0, 3.0)), true, SR)
            .is_empty(),
        "nothing playing"
    );
    playback
        .play_pass(&sequence(), 1.0, Some((2.0, 3.0)), false, SR, &mut ids())
        .unwrap();
    let on = playback.set_loop(&sequence(), Some((2.0, 3.0)), true, SR);
    assert_eq!(
        args_of(&on, "/transport_loop"),
        Some(vec![OscType::Long(100), OscType::Long(150)])
    );
    assert_eq!(
        args_of(&on, "/transport_end"),
        Some(vec![]),
        "no end in a loop"
    );
    assert!(
        args_of(&on, "/transport_locateSample").is_none(),
        "nothing located"
    );
    assert!(
        args_of(&on, "/transport_play").is_none(),
        "nothing restarted"
    );
    let off = playback.set_loop(&sequence(), Some((2.0, 3.0)), false, SR);
    assert_eq!(args_of(&off, "/transport_loop"), Some(vec![]));
    assert_eq!(
        args_of(&off, "/transport_end"),
        Some(vec![OscType::Long(150), OscType::Long(50)])
    );
    playback.set_rolling(false);
    assert!(playback.set_loop(&sequence(), None, true, SR).is_empty());
}

/// **A pass lasts as long as the pedal holds its last note**, and the lane is
/// given that note's end.
#[test]
fn a_pass_ends_where_the_pedal_lets_go() {
    let mut seq = sequence();
    let curve = json!({"id": 9, "target": {"cc": 64, "channel": 0}, "points": [
        {"at": 0.0, "value": 0.0, "data": {"shape": 8}},
        {"at": 2.5, "value": 127.0, "data": {"shape": 8}},
        {"at": 6.0, "value": 0.0, "data": {"shape": 8}},
    ]});
    seq.automation.push(serde_json::from_value(curve).unwrap());
    let mut playback = NotesPlayback::new().ending(End::Contents);
    let steps = playback.play(&seq, 0.0, SR, &mut ids()).unwrap();
    // Two beats a second at 100 samples a second: beat 6 is sample 300.
    assert_eq!(lane_data(&steps).unwrap()["notes"][1][1], json!(300));
    let end = steps.iter().rev().find_map(|step| match step {
        Step::Send(m) if m.addr == "/transport_end" => m.args.get(1).cloned(),
        _ => None,
    });
    assert_eq!(end, Some(OscType::Long(300)), "{:?}", addrs(&steps));
}

/// **A tempo changed keeps the position cursor on its beat**: a stopped
/// transport goes where the beat is now, once; a paused one stays, and the
/// stop after it goes to the new place.
#[test]
fn a_cursor_stands_on_its_beat_when_the_tempo_changes() {
    let mut playback = NotesPlayback::new();
    playback.alloc_transport(&mut ids()).unwrap();
    playback.cue(&sequence(), 3.0, SR);
    assert!(playback.stands(&sequence(), 3.0, SR).is_empty());
    let mut faster = sequence();
    faster.tempo_map = Some(TempoMap::new(4.0));
    let stood = playback.stands(&faster, 3.0, SR);
    assert_eq!(addrs(&stood), ["/transport_locateSample"]);
    let Step::Send(locate) = &stood[0] else {
        panic!("a send");
    };
    assert!(matches!(locate.args.last(), Some(OscType::Long(75))));
    assert!(playback.stands(&faster, 3.0, SR).is_empty(), "said once");
    playback.play(&faster, 3.0, SR, &mut ids()).unwrap();
    playback.pause();
    assert!(playback.stands(&sequence(), 3.0, SR).is_empty(), "paused");
}
