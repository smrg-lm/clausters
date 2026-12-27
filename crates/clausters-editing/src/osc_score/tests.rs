//! What each way keeps and what it leaves, over sequences and scores written
//! out.

use super::*;
use clausters_core::wire::osc::score;

fn sequence(json: Value) -> EventSequence {
    serde_json::from_value(json).unwrap()
}

/// Each entry as a line: its time in milliseconds and its commands.
fn lines(entries: &[Entry]) -> Vec<String> {
    let word = |arg: &OscType| match arg {
        OscType::Int(n) => n.to_string(),
        OscType::Float(n) => format!("{n:?}"),
        OscType::String(s) => s.clone(),
        other => format!("{other:?}"),
    };
    let command = |m: &OscMessage| {
        let words = m.args.iter().map(word);
        let words: Vec<String> = std::iter::once(m.addr.clone()).chain(words).collect();
        words.join(" ")
    };
    let line = |entry: &Entry| {
        let commands: Vec<String> = entry.messages.iter().map(command).collect();
        format!("{} {}", (entry.time * 1e3).round(), commands.join(" | "))
    };
    entries.iter().map(line).collect()
}

/// The entries as a file holds them, read back.
fn filed(entries: &[Entry]) -> Vec<Entry> {
    let entries = entries.iter().map(|e| (e.time, e.messages.clone()));
    score::read(&score::write(entries)).unwrap()
}

/// **A note is what starts it and what releases it**, through the sequence's
/// tempo; a command is itself, a silence is where the score ends, and a MIDI
/// event is left out.
#[test]
fn a_sequence_is_the_commands_that_play_it() {
    let mut sequence = sequence(json!({"events": [
        {"at": 0.0, "data": {"type": "osc", "addr": "/bus_set", "args": [3, ["f", 1.0]]}},
        {"at": 0.0, "data": {"midinote": 69, "amp": 0.5, "sustain": 1.0}},
        {"at": 1.0, "data": {"instrument": "pluck", "freq": 220.0, "amp": 0.25,
                             "sustain": 1.0, "cutoff": 800, "out": 2}},
        {"at": 1.0, "data": {"type": "midi", "midicmd": "program", "program": 4}},
        {"at": 2.0, "data": {"type": "rest", "sustain": 2.0}},
    ]}));
    sequence.tempo_map = Some(TempoMap::new(2.0));
    assert_eq!(
        lines(&from_sequence(&sequence, 48_000.0)),
        [
            "0 /bus_set 3 1.0",
            "0 /synth_new default 1000 1 0 freq 440.0 amp 0.5",
            "500 /node_set 1000 gate 0.0",
            "500 /synth_new pluck 1001 1 0 freq 220.0 amp 0.25 out 2.0 cutoff 800.0",
            "1000 /node_free 1001",
            "2000 ",
        ]
    );
}

/// **A sequence of notes for the server comes back as it was played**: every
/// note a note, with its def, its controls and its length, and the score it
/// makes again the same one.
#[test]
fn notes_and_commands_come_back() {
    let written = sequence(json!({"events": [
        {"at": 0.0, "data": {"type": "osc", "addr": "/buffer_setn",
                             "args": [1, ["b", [1, 2, 3, 4]], "x", 0.5, ["d", 2.0]]}},
        {"at": 0.0, "data": {"midinote": 60.5, "amp": 0.5, "sustain": 1.0}},
        {"at": 0.5, "data": {"instrument": "pluck", "freq": 220.0, "amp": 0.25,
                             "sustain": 0.25, "cutoff": 800, "target": 7, "add_action": 0}},
        {"at": 1.0, "data": {"instrument": "pad", "has_gate": true, "freq": 330.0,
                             "amp": 0.1, "sustain": 2.0}},
        {"at": 1.5, "data": {"instrument": {"node": 90}, "midinote": 64.25, "amp": 0.5,
                             "channel": 2, "sustain": 0.5, "press": 0.5}},
        {"at": 4.0, "data": {"type": "rest", "dur": 0.0}},
    ]}));
    let score = from_sequence(&written, 48_000.0);
    let read = to_sequence(&filed(&score)).unwrap();
    let kind = |e: &Event| (e.at.0, Type::of(e.keys()), render::destination(e.keys()));
    let of = |def: &str| render::Destination::Def(def.into());
    assert_eq!(
        read.events.iter().map(kind).collect::<Vec<_>>(),
        [
            (0.0, Type::Osc, of("default")),
            (0.0, Type::Note, of("default")),
            (0.5, Type::Note, of("pluck")),
            (1.0, Type::Note, of("pad")),
            (1.5, Type::Note, render::Destination::Node(90)),
            (4.0, Type::Rest, of("default")),
        ]
    );
    assert_eq!(read.events[1].sustain(), 1.0);
    assert_eq!(read.events[2].keys()["cutoff"], 800.0);
    assert_eq!(read.events[2].keys()["target"], 7);
    assert_eq!(lines(&from_sequence(&read, 48_000.0)), lines(&score));
}

/// Each command of `entries` with its time and no node of a note's, sorted:
/// what is said, whatever id each note is given.
fn commands(entries: &[Entry]) -> Vec<String> {
    let mut out = Vec::new();
    for line in lines(entries) {
        let (at, commands) = line.split_once(' ').unwrap();
        for command in commands.split(" | ").filter(|c| !c.is_empty()) {
            let words = command.split(' ').filter(|word| !word.starts_with("10"));
            out.push(format!("{at} {}", words.collect::<Vec<_>>().join(" ")));
        }
    }
    out.sort();
    out
}

/// **A score is any commands**, and what is no note's stays one: a synth
/// nothing releases, one another command names, one whose controls no note
/// would send. What the sequence plays is what the score said, each command
/// at its time.
#[test]
fn what_is_no_note_stays_a_command() {
    let new = |def: &str, id: i32, controls: &[(&str, f32)]| {
        let mut args = vec![OscType::String(def.into())];
        args.extend([id, 0, 1].map(OscType::Int));
        for (name, value) in controls {
            args.push(OscType::String((*name).into()));
            args.push(OscType::Float(*value));
        }
        message("/synth_new", args)
    };
    let free = |id: i32| message("/node_free", vec![OscType::Int(id)]);
    let note = [("freq", 300.0), ("amp", 0.5)];
    let def = vec![OscType::String("synth".into()), OscType::Blob(vec![7; 5])];
    let moved = vec![
        OscType::Int(1000),
        OscType::String("freq".into()),
        OscType::Float(310.0),
    ];
    let keyed = [("freq", 300.0), ("amp", 0.5), ("sustain", 3.0)];
    let entries = [
        (0.0, vec![message("/def_send", def)]),
        (0.0, vec![new("reverb", 50, &[("mix", 0.5)])]),
        (0.5, vec![new("a", 1000, &note), new("b", 1001, &note)]),
        // moved while it sounds
        (0.6, vec![message("/node_set", moved)]),
        (0.7, vec![free(1000), free(1001)]),
        // the same id, again
        (0.8, vec![new("a", 1000, &note)]),
        (0.9, vec![free(1000)]),
        // with no pitch of its own, and with a control an event reads as a key
        (1.0, vec![new("kick", 1002, &[("amp", 0.5)])]),
        (1.1, vec![free(1002)]),
        (1.2, vec![new("a", 1003, &keyed)]),
        (1.3, vec![free(1003)]),
    ];
    let entries = score::read(&score::write(entries)).unwrap();
    let read = to_sequence(&entries).unwrap();
    let notes = read.events.iter();
    let notes = notes.filter(|e| Type::of(e.keys()) == Type::Note);
    let notes = notes.map(|e| ((e.at.0 * 1e3).round(), &e.keys()["instrument"]));
    let notes: Vec<_> = notes.collect();
    assert_eq!(notes, [(500.0, &json!("b")), (800.0, &json!("a"))]);
    assert_eq!(
        commands(&from_sequence(&read, 48_000.0)),
        commands(&entries)
    );
}

/// **A line is one node its notes are set on**, and its curves and the pedal
/// are what a client would send: from the start of a note to its release.
#[test]
fn lines_curves_and_the_pedal_are_commands() {
    let sequence = sequence(json!({
        "events": [
            {"id": 1, "at": 0.0, "data": {"midinote": 60, "amp": 0.5, "sustain": 1.0}},
            {"id": 2, "at": 1.0, "data": {"midinote": 62, "amp": 0.5, "sustain": 1.0, "joins": 1}},
            {"id": 3, "at": 3.0, "data": {"midinote": 64, "amp": 0.5, "sustain": 0.01},
             "automation": [{"id": 4, "target": {"control": "pan"},
                             "points": [{"at": 0.0, "value": -1.0}, {"at": 0.01, "value": 1.0}]}]},
        ],
        "automation": [{"id": 5, "target": {"cc": 64, "channel": 0},
                        "points": [{"at": 0.0, "value": 0.0}, {"at": 2.5, "value": 0.0},
                                   {"at": 2.6, "value": 127.0}, {"at": 3.2, "value": 127.0},
                                   {"at": 3.3, "value": 0.0}]}],
    }));
    let entries = from_sequence(&sequence, 48_000.0);
    let lines = lines(&entries);
    let starts = |i: usize, with: &str| assert!(lines[i].starts_with(with), "{lines:#?}");
    starts(0, "0 /synth_new default 1000");
    starts(1, "1000 /node_set 1000 freq 293.6");
    starts(2, "2000 /node_set 1000 gate 0.0");
    starts(3, "3000 /synth_new default 1002");
    starts(4, "3000 /node_set 1002 pan -1.0");
    let last = lines.last().unwrap();
    assert!(last.ends_with("/node_set 1002 gate 0.0"), "{last}");
    let end = entries.last().unwrap().time;
    assert!(end > 3.2 && end < 3.3, "the pedal holds it: {end}");
    let pans = lines.iter().filter(|line| line.contains("1002 pan"));
    let pans = pans.count();
    assert!((8..=11).contains(&pans), "one a block, to its last: {pans}");
}
