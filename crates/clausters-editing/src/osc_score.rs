//! **A sequence of events as an OSC score, and an OSC score as a sequence.**
//!
//! The two hold different things. A sequence says what is played: its notes
//! with their pitches, their written lengths and their curves, in beats. An
//! OSC score is the instructions an offline render runs, any command among
//! them, at seconds from its start. So each way is a conversion into a copy,
//! and each leaves out what the other has no place for.
//!
//! **To a score** ([`from_sequence`]), a note is the messages that play it --
//! `/synth_new` and its release, or a `/node_event` pair for a note of a node
//! -- as a played event sends them (`clausters_core::events::event::render`),
//! its curves the values a client would set (`crate::event_curves`), and an
//! OSC event its message. What stays behind is what only the sequence says:
//! the beats and the tempo, the keys a pitch or a length was written with,
//! the page, the markers and the meters. A MIDI event has no command, and is
//! left out.
//!
//! **To a sequence** ([`to_sequence`]), a beat is a second. A synth or a
//! node's note that is started and released is a note -- **when that note
//! plays as the very messages it was read from**, which is asked of the
//! render and not of a list of rules -- and every other command is an OSC
//! event with its message. So what the sequence plays is what the score said,
//! and a note the score goes on to talk to (its controls set while it sounds,
//! a synth put beside it) stays commands, since a sequence's note has no node
//! id for them to name.

use std::collections::{BTreeMap, HashMap, HashSet};

use clausters_core::events::event::render::{self, Arg, Type};
use clausters_core::timing::tempomap::TempoMap;
use clausters_core::wire::osc::score::Event as Entry;
use clausters_core::wire::osc::{OscMessage, OscType, message};
use clausters_document::EventSequence;
use clausters_document::events::Event;
use serde_json::{Map, Value, json};

use crate::event_curves::{self, Channel, Curve, Note, Request};
use crate::notes_playback::{PlacedCurve, Placement, placed};
use crate::pedal;

/// The first node id a note is given.
const FIRST_NODE: i32 = 1000;

/// The rate the pedal's instants are counted at: microseconds.
const PEDAL_RATE: f64 = 1e6;

/// The order of what happens at one instant: what ends, what starts, what is
/// set on what started, and the end of a note of no length.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Turn {
    Ends,
    Starts,
    Sets,
    Closes,
}

/// A rendered message, its address first, as the wire's.
fn wired(args: Vec<Arg>) -> Option<OscMessage> {
    let mut args = args.into_iter();
    let Some(Arg::Str(addr)) = args.next() else {
        return None;
    };
    Some(message(addr, args.map(OscType::from).collect()))
}

/// **`sequence` as an OSC score**, its entries in the order of their times,
/// from beat 0 at second 0: what is left out is in this module's head. Its
/// curves are sampled for a server running at `sample_rate`. The score ends
/// with the last of these, or with the silence after it, on an entry with no
/// message, so what a release rings for past that is the caller's to add.
#[must_use]
pub fn from_sequence(sequence: &EventSequence, sample_rate: f64) -> Vec<Entry> {
    let placement = placed(sequence);
    let ends = pedal::ends(&placement);
    let mut out: Vec<(f64, Turn, Vec<OscMessage>)> = Vec::new();

    // No note takes an id a command of the sequence names.
    let messages: Vec<Option<(String, Vec<Arg>)>> = placement
        .events
        .iter()
        .map(|event| match Type::of(&event.keys) {
            Type::Osc => render::osc_message(&event.keys),
            _ => None,
        })
        .collect();
    let named: HashSet<i32> = messages
        .iter()
        .flatten()
        .flat_map(|(_, args)| args)
        .filter_map(|arg| match arg {
            Arg::Int(n) => Some(*n),
            _ => None,
        })
        .collect();
    let mut free = (FIRST_NODE..).filter(|id| !named.contains(id));

    // A voice's line: the event each joins, and which are joined.
    let mut by_id: HashMap<&str, usize> = HashMap::new();
    let mut joins: HashMap<usize, usize> = HashMap::new();
    for (i, event) in placement.events.iter().enumerate() {
        let joined = event.keys.get("joins").and_then(Value::as_i64);
        if let Some(to) = joined.and_then(|id| by_id.get(id.to_string().as_str())) {
            joins.insert(i, *to);
        }
        if Type::of(&event.keys) == Type::Note && !event.id.is_empty() {
            by_id.insert(&event.id, i);
        }
    }
    let held: HashSet<usize> = joins.values().copied().collect();

    let mut nodes: HashMap<usize, i32> = HashMap::new();
    let mut notes: Vec<Note> = Vec::new();
    for (i, event) in placement.events.iter().enumerate() {
        let (start, end) = (event.start.max(0.0), ends[i].max(event.start.max(0.0)));
        match Type::of(&event.keys) {
            Type::Note => {
                let id = free.next().unwrap_or(-1);
                let mut keys = event.keys.clone();
                for key in ["held", "continues"] {
                    keys.remove(key);
                }
                if held.contains(&i) {
                    keys.insert("held".into(), true.into());
                }
                let continued = joins.get(&i).and_then(|to| nodes.get(to)).copied();
                if let Some(node) = continued {
                    keys.insert("continues".into(), node.into());
                }
                let of_a_node = render::node_note_of(&keys).is_some();
                let Some(played) =
                    render::node_note(&keys, id).or_else(|| render::synth(&keys, id))
                else {
                    continue;
                };
                // a line of synths is one node, and one of a node's notes a
                // note each
                let node = continued.filter(|_| !of_a_node).unwrap_or(id);
                nodes.insert(i, node);
                if !of_a_node {
                    notes.push(Note {
                        node,
                        start,
                        off: Some(end),
                        rate: 1.0,
                        channel: keys.get("channel").and_then(Value::as_i64).unwrap_or(0),
                        instrument: Some(match render::destination(&keys) {
                            render::Destination::Def(def) => def,
                            render::Destination::Node(_) => continue,
                        }),
                        freq: Some(render::pitch_of(&keys).freq(&render::scale_of(&keys))),
                        curves: event.curves.iter().map(curve).collect(),
                        ..Note::default()
                    });
                }
                out.extend(wired(played.start).map(|m| (start, Turn::Starts, vec![m])));
                let turn = if end > start {
                    Turn::Ends
                } else {
                    Turn::Closes
                };
                out.extend(wired(played.release).map(|m| (end, turn, vec![m])));
            }
            Type::Osc => {
                if let Some((addr, args)) = &messages[i] {
                    let args = args.iter().cloned().map(OscType::from).collect();
                    out.push((start, Turn::Starts, vec![message(addr.clone(), args)]));
                }
            }
            Type::Midi | Type::Rest => {}
        }
    }
    for said in pedal::messages(&placement, PEDAL_RATE) {
        let args = said.args.into_iter().map(OscType::from).collect();
        let at = said.position as f64 / PEDAL_RATE;
        out.push((at, Turn::Sets, vec![message(said.addr, args)]));
    }
    out.extend(
        curves(&placement, &notes, sample_rate)
            .into_iter()
            .map(|(at, sets)| (at, Turn::Sets, sets)),
    );
    out.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    let last = out.last().map_or(0.0, |(at, ..)| *at);
    let silences = placement.events.iter();
    let silences = silences.filter(|event| Type::of(&event.keys) == Type::Rest);
    let end = silences.map(|event| event.end).fold(0.0, f64::max);
    let mut entries: Vec<Entry> = out
        .into_iter()
        .map(|(time, _, messages)| Entry { time, messages })
        .collect();
    if end > last {
        entries.push(Entry {
            time: end,
            messages: Vec::new(),
        });
    }
    entries
}

/// A placed curve as [`event_curves`] reads one, its points in seconds.
fn curve(placed: &PlacedCurve) -> Curve {
    Curve {
        target: placed.target.clone(),
        points: points(placed),
    }
}

fn points(placed: &PlacedCurve) -> Vec<clausters_document::Point> {
    let point =
        |p: &clausters_document::Point<clausters_document::Second>| clausters_document::Point {
            at: p.at.get(),
            value: p.value,
            data: p.data.clone(),
        };
    placed.points.iter().map(point).collect()
}

/// **What the curves over `notes` set, and when**, as a client that plays them
/// would send it: read from one note's start to the next, or a second on, so
/// each stretch asks only for the notes that sound in it.
fn curves(placement: &Placement, notes: &[Note], sample_rate: f64) -> Vec<(f64, Vec<OscMessage>)> {
    if placement.curves.is_empty() && notes.iter().all(|note| note.curves.is_empty()) {
        return Vec::new();
    }
    let end = notes.iter().filter_map(|n| n.off).fold(0.0, f64::max);
    let mut cuts: Vec<f64> = (0..=end.ceil() as u64).map(|s| s as f64).collect();
    cuts.extend(notes.iter().map(|note| note.start));
    cuts.sort_by(f64::total_cmp);
    cuts.dedup();
    let mut states: BTreeMap<i64, f64> = BTreeMap::new();
    let mut out = Vec::new();
    let mut said = |answer: &Value| {
        for bundle in answer["bundles"].as_array().into_iter().flatten() {
            let sets = bundle[1].as_array().into_iter().flatten();
            let sets = sets.filter_map(|set| {
                Some(message(
                    "/node_set",
                    vec![
                        OscType::Int(set[0].as_i64()? as i32),
                        OscType::String(set[1].as_str()?.into()),
                        OscType::Float(set[2].as_f64()? as f32),
                    ],
                ))
            });
            out.push((bundle[0].as_f64().unwrap_or(0.0), sets.collect()));
        }
    };
    for (k, &from) in cuts.iter().enumerate() {
        let channels: Vec<Channel> = (0..)
            .zip(&placement.curves)
            .map(|(id, placed)| Channel {
                id,
                start: 0.0,
                at: from,
                rate: 1.0,
                target: placed.target.clone(),
                points: points(placed),
                state: states.get(&id).copied(),
            })
            .collect();
        let asked = |first: bool, to: f64| Request {
            sample_rate,
            from,
            to,
            start: first,
            notes: notes
                .iter()
                .filter(|note| {
                    if first {
                        note.start == from
                    } else {
                        note.start <= from && note.off.is_none_or(|off| off > from)
                    }
                })
                .map(|note| Note {
                    at: from - note.start,
                    ..note.clone()
                })
                .collect(),
            channels: channels.clone(),
        };
        said(&event_curves::window(&asked(true, from)));
        let Some(&to) = cuts.get(k + 1) else {
            continue;
        };
        let answer = event_curves::window(&asked(false, to));
        said(&answer);
        states = serde_json::from_value::<Vec<(i64, f64)>>(answer["states"].clone())
            .unwrap_or_default()
            .into_iter()
            .collect();
    }
    out
}

/// What a command starts that another ends, and what names it.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Started {
    /// A synth, by its node's id.
    Synth(i32),
    /// A note of a node, by the node's and its own.
    NodeNote(i32, i64),
}

/// A synth or a node's note the score started and what it says of it after.
struct Open {
    /// The command that started it.
    start: usize,
    /// The one that released it.
    release: Option<usize>,
    /// Whether another command named it.
    spoken_to: bool,
}

/// **`entries` as a sequence for the server**, a beat a second: what is a note
/// and what stays a command is in this module's head. Where the score ends on
/// an entry with no message past everything else, the sequence ends there too,
/// on a rest.
///
/// # Errors
/// A command with an argument of a type an event cannot hold, which none of
/// the server's takes.
pub fn to_sequence(entries: &[Entry]) -> Result<EventSequence, String> {
    let commands: Vec<(f64, &OscMessage)> = entries
        .iter()
        .flat_map(|entry| entry.messages.iter().map(|m| (entry.time, m)))
        .collect();
    let mut open: HashMap<Started, Open> = HashMap::new();
    let mut over: Vec<Open> = Vec::new();
    for (i, (_, command)) in commands.iter().enumerate() {
        if let Some(what) = started(command) {
            let begun = Open {
                start: i,
                release: None,
                spoken_to: false,
            };
            // whatever it is put beside or inside is named by it
            speak(&mut open, command, Some(what));
            over.extend(open.insert(what, begun));
        } else if let Some(note) = released(command)
            .and_then(|what| open.get_mut(&what))
            .filter(|note| note.release.is_none())
        {
            note.release = Some(i);
        } else {
            speak(&mut open, command, None);
        }
    }
    over.extend(open.into_values());

    let mut notes: HashMap<usize, Map<String, Value>> = HashMap::new();
    let mut ends: HashSet<usize> = HashSet::new();
    for note in over.iter().filter(|note| !note.spoken_to) {
        let Some(release) = note.release else {
            continue;
        };
        let ((from, start), (to, end)) = (commands[note.start], commands[release]);
        if let Some(mut keys) = note_of(start, end) {
            keys.insert("sustain".into(), (to - from).into());
            notes.insert(note.start, keys);
            ends.insert(release);
        }
    }

    let mut events = Vec::with_capacity(commands.len());
    for (i, (at, command)) in commands.iter().enumerate() {
        if ends.contains(&i) {
            continue;
        }
        let data = match notes.remove(&i) {
            Some(keys) => Value::Object(keys),
            None => {
                let args = command.args.iter().map(|arg| {
                    Arg::of(arg)
                        .map(|arg| arg.written())
                        .ok_or_else(|| format!("{}: no event holds {arg:?}", command.addr))
                });
                json!({
                    "type": "osc",
                    "addr": command.addr,
                    "args": args.collect::<Result<Vec<_>, _>>()?,
                })
            }
        };
        events.push(Event::new(*at, data));
    }
    let last = commands.last().map_or(0.0, |(at, _)| *at);
    let end = entries.last().map_or(0.0, |entry| entry.time);
    if end > last {
        events.push(Event::new(end, json!({"type": "rest", "dur": 0.0})));
    }
    let mut sequence = EventSequence::new(events);
    sequence.tempo_map = Some(TempoMap::new(1.0));
    Ok(sequence)
}

/// Marks what of `open` a command that is not its start nor its release
/// names: any integer that is its node's id.
fn speak(open: &mut HashMap<Started, Open>, command: &OscMessage, starts: Option<Started>) {
    for arg in &command.args {
        let OscType::Int(id) = arg else {
            continue;
        };
        let what = Started::Synth(*id);
        if starts != Some(what)
            && let Some(note) = open.get_mut(&what)
        {
            note.spoken_to = true;
        }
    }
    // An event of one of a node's notes is not its start nor its end.
    if let Some((node, events)) = node_events(command) {
        for id in events.iter().filter_map(|event| event["note_id"].as_i64()) {
            let what = Started::NodeNote(node, id);
            if starts != Some(what)
                && let Some(note) = open.get_mut(&what)
            {
                note.spoken_to = true;
            }
        }
        for id in events.iter().filter_map(|event| event["joins"].as_i64()) {
            if let Some(note) = open.get_mut(&Started::NodeNote(node, id)) {
                note.spoken_to = true;
            }
        }
    }
}

/// A `/node_event`'s node and its events.
fn node_events(command: &OscMessage) -> Option<(i32, Vec<Value>)> {
    let ("/node_event", [OscType::Int(node), OscType::String(text)]) =
        (command.addr.as_str(), command.args.as_slice())
    else {
        return None;
    };
    match serde_json::from_str(text).ok()? {
        Value::Array(events) => Some((*node, events)),
        event => Some((*node, vec![event])),
    }
}

/// What `command` starts, when it is one thing with an id of its own.
fn started(command: &OscMessage) -> Option<Started> {
    if let ("/synth_new", [OscType::String(_), OscType::Int(id), ..]) =
        (command.addr.as_str(), command.args.as_slice())
    {
        return (*id > 0).then_some(Started::Synth(*id));
    }
    let (node, events) = node_events(command)?;
    let on = events.first().filter(|event| event["kind"] == "note_on")?;
    let id = on["note_id"].as_i64().filter(|id| *id >= 0)?;
    events
        .iter()
        .all(|event| event["note_id"].as_i64() == Some(id))
        .then_some(Started::NodeNote(node, id))
}

/// What `command` releases, when it does that and nothing else.
fn released(command: &OscMessage) -> Option<Started> {
    match (command.addr.as_str(), command.args.as_slice()) {
        ("/node_free", [OscType::Int(id)]) => Some(Started::Synth(*id)),
        ("/node_set", [OscType::Int(id), OscType::String(gate), value])
            if gate == "gate" && noted_number(value) == Some(0.0) =>
        {
            Some(Started::Synth(*id))
        }
        _ => {
            let (node, events) = node_events(command)?;
            let [off] = events.as_slice() else {
                return None;
            };
            let id = off["note_id"].as_i64()?;
            (off["kind"] == "note_off").then_some(Started::NodeNote(node, id))
        }
    }
}

/// A number as a note's message carries one: 32 bits, whole or not. One of 64
/// is no note's, and its message is kept as it is.
fn noted_number(arg: &OscType) -> Option<f64> {
    match arg {
        OscType::Int(n) => Some(f64::from(*n)),
        OscType::Float(n) => Some(f64::from(*n)),
        _ => None,
    }
}

/// **The note `start` and `release` play**, its length aside, or `None` where
/// no note's render is those two messages.
fn note_of(start: &OscMessage, release: &OscMessage) -> Option<Map<String, Value>> {
    let (keys, id) = match started(start)? {
        Started::Synth(id) => (synth_keys(start, release)?, id),
        Started::NodeNote(node, id) => (node_keys(node, start)?, i32::try_from(id).ok()?),
    };
    let played = render::node_note(&keys, id).or_else(|| render::synth(&keys, id))?;
    let same = |said: Vec<Arg>, asked: &OscMessage| {
        wired(said).is_some_and(|said| meaning(&said) == meaning(asked))
    };
    (same(played.start, start) && same(played.release, release)).then_some(keys)
}

/// The keys of a note that is a synth.
fn synth_keys(start: &OscMessage, release: &OscMessage) -> Option<Map<String, Value>> {
    let [OscType::String(def), _, tail @ ..] = start.args.as_slice() else {
        return None;
    };
    let place = |i: usize, or: i32| match tail.get(i) {
        None => Some(or),
        Some(OscType::Int(n)) => Some(*n),
        Some(_) => None,
    };
    let (action, target) = (place(0, 0)?, place(1, 0)?);
    let mut keys = Map::new();
    keys.insert("type".into(), "note".into());
    keys.insert("instrument".into(), def.as_str().into());
    keys.insert("add_action".into(), action.into());
    keys.insert("target".into(), target.into());
    for pair in tail.get(2..).unwrap_or_default().chunks(2) {
        let [OscType::String(name), value] = pair else {
            return None;
        };
        // A control named as a key of an event is that key, and said twice it
        // is one: neither renders back to this message.
        if keys
            .insert(name.clone(), noted_number(value)?.into())
            .is_some()
        {
            return None;
        }
    }
    if release.addr == "/node_set" && def != "default" {
        keys.insert("has_gate".into(), true.into());
    }
    if action == 1 {
        keys.remove("add_action");
    }
    if target == 0 {
        keys.remove("target");
    }
    Some(keys)
}

/// The keys of a note of node `node`.
fn node_keys(node: i32, start: &OscMessage) -> Option<Map<String, Value>> {
    let (_, events) = node_events(start)?;
    let (on, others) = events.split_first()?;
    let mut keys = Map::new();
    keys.insert("type".into(), "note".into());
    keys.insert("instrument".into(), json!({ "node": node }));
    let mut midinote = on["key"].as_f64()?;
    for event in others {
        match event["kind"].as_str()? {
            "expression" if event["expression"] == "tuning" => {
                midinote += event["value"].as_f64()?
            }
            "control" => {
                let name = event["control"].as_str()?.to_string();
                keys.insert(name, event["value"].clone());
            }
            _ => return None,
        }
    }
    keys.insert("midinote".into(), midinote.into());
    keys.insert("amp".into(), on["velocity"].clone());
    if let Some(channel) = on["channel"].as_i64().filter(|c| *c != 0) {
        keys.insert("channel".into(), channel.into());
    }
    Some(keys)
}

/// **What a command says, for two spellings of it to compare equal**: an
/// integer the number it is, a control's place among the others left aside,
/// and a node's events with their numbers as finely as a float32 has them.
fn meaning(command: &OscMessage) -> (String, Vec<String>) {
    let said = |arg: &OscType| match noted_number(arg) {
        Some(n) => format!("{:e}", n as f32),
        None => format!("{arg:?}"),
    };
    if let Some((node, events)) = node_events(command) {
        let mut out = vec![node.to_string()];
        for event in &events {
            let fields = event.as_object().into_iter().flatten();
            let mut fields: Vec<String> = fields
                .map(|(name, value)| match value.as_f64() {
                    Some(n) => format!("{name}={:.4}", n),
                    None => format!("{name}={value}"),
                })
                .collect();
            fields.sort();
            out.push(fields.join(" "));
        }
        out[1..].sort();
        return (command.addr.clone(), out);
    }
    let head = if command.addr == "/synth_new" { 4 } else { 1 };
    let mut out: Vec<String> = command.args.iter().map(said).collect();
    if command.addr == "/synth_new" {
        // the action and the target it takes when it says none
        while out.len() < head {
            out.push(said(&OscType::Int(0)));
        }
    }
    let mut controls: Vec<String> = out
        .split_off(head.min(out.len()))
        .chunks(2)
        .map(|pair| pair.join("="))
        .collect();
    controls.sort();
    out.extend(controls);
    (command.addr.clone(), out)
}

#[cfg(test)]
mod tests;
