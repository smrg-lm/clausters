//! **Notes sent out of a MIDI port**: what a roll, a track or one box of notes
//! plays when it names an output instead of an instrument.
//!
//! An output is a node, the engine's `midi_out:<port>`
//! ([`clausters_core::wire::midi::out_def`]), and there is one for each port a
//! playback uses ([`Outputs`]). The notes are its notes ([`crate::notes_playback::data`]), on
//! the channel each says, and what shapes a channel goes to it as the messages
//! a file of the sequence would hold ([`messages`]). No strip reaches it: a
//! port carries notes and no sound.
//!
//! The ports are the application's: a medium without them
//! ([`Medium::midi_outputs`]), a server's or a render's, makes none, and the
//! notes that name one are not heard.

use std::collections::{BTreeMap, BTreeSet};

use clausters_core::events::event::render::{self, Arg, Type};
use clausters_core::events::event_lane::EventLaneMessage;
use clausters_core::wire::midi::{Message, out_def};
use clausters_document::events::{CurveKind, Spoken, spoken};
use serde_json::{Map, Value, json};

use crate::apply::Medium;
use crate::instance::{Op, Ports};
use crate::note_curves::curve_channel;
use crate::notes_playback::{Placed, Placement};
use crate::pedal::is_pedal;
use crate::recorder::Player;

/// The key an `instrument` names its port by.
const OUTPUT: &str = "midi_output";

/// **`keys` sent out of `port`**: a note that names no instrument of its own,
/// and a MIDI message.
pub fn send_to(keys: &mut Map<String, Value>, port: &str) {
    let goes = match Type::of(keys) {
        Type::Note => render::plays_default(keys),
        Type::Midi => true,
        Type::Osc | Type::Rest => false,
    };
    if goes {
        keys.insert("instrument".into(), json!({ OUTPUT: port }));
    }
}

/// The port an event of `keys` goes out of, if it does.
fn port_of(keys: &Map<String, Value>) -> Option<&str> {
    keys.get("instrument")?.get(OUTPUT)?.as_str()
}

/// Whether an event of `keys` goes out of a port ([`send_to`]).
pub(crate) fn goes_out(keys: &Map<String, Value>) -> bool {
    port_of(keys).is_some()
}

/// The port `event` goes out of, if it does.
pub(crate) fn output_of(event: &Placed) -> Option<&str> {
    port_of(&event.keys)
}

/// **What sends the notes that come in out of `port`**, from event bus
/// `notes`.
#[must_use]
pub fn player(port: &str, notes: i32) -> Player {
    Player {
        def: out_def(port),
        one_node: true,
        channels: 0,
        controls: BTreeMap::new(),
        notes,
    }
}

/// The handle of port `port`'s node.
fn handle(port: &str) -> String {
    format!("midi-out/{port}")
}

/// **The nodes a playback's outputs are**, by their ports.
#[derive(Clone, Debug, Default)]
pub struct Outputs(BTreeSet<String>);

impl Outputs {
    /// **A node at the tail of `parent` for each port `placement` goes out
    /// of, and for no other**; none in a `medium` with no outputs.
    pub fn ops<M: Medium>(&mut self, medium: &M, placement: &Placement, parent: &str) -> Vec<Op> {
        let ports: BTreeSet<String> = match medium.midi_outputs() {
            true => (placement.events.iter())
                .filter_map(output_of)
                .map(str::to_string)
                .collect(),
            false => BTreeSet::new(),
        };
        let gone = self.0.difference(&ports).map(|port| freed(port));
        let made = ports.difference(&self.0).map(|port| Op::Synth {
            handle: handle(port),
            def: out_def(port),
            target: parent.into(),
            ports: Ports::new(),
        });
        let ops = gone.chain(made).collect();
        self.0 = ports;
        ops
    }

    /// Every one of them freed.
    pub fn teardown(&mut self) -> Vec<Op> {
        let ports = std::mem::take(&mut self.0);
        ports.iter().map(|port| freed(port)).collect()
    }
}

fn freed(port: &str) -> Op {
    Op::Free {
        handle: handle(port),
        forget: Vec::new(),
    }
}

/// **`placement` with each event on its port's node**: one whose port has none
/// is left out.
pub(crate) fn routed<M: Medium>(medium: &M, mut placement: Placement) -> Placement {
    placement.events.retain_mut(|event| {
        let Some(port) = output_of(event).map(str::to_string) else {
            return true;
        };
        let node = medium.node(&handle(&port));
        if let Some(node) = node {
            render::drop_own_controls(&mut event.keys);
            let on = json!({"node": node, OUTPUT: port});
            event.keys.insert("instrument".into(), on);
        }
        node.is_some()
    });
    placement
}

/// The node `event` is on, when it is an output's.
fn node_of(event: &Placed) -> Option<i32> {
    output_of(event)?;
    let node = event.keys["instrument"].get("node")?.as_i64()?;
    i32::try_from(node).ok()
}

/// What an output's node is told at sample `position`.
fn told(node: i32, position: u64, events: Vec<Value>) -> EventLaneMessage {
    EventLaneMessage {
        position,
        addr: "/node_event".into(),
        args: vec![Arg::Int(node), Arg::Str(Value::from(events).to_string())],
    }
}

/// **A MIDI message as the event it is** (`/node_event`'s): `None` for one that
/// is no channel's.
fn event_of(bytes: &[u8]) -> Option<Value> {
    let unit = |v: u8| f64::from(v) / 127.0;
    let note = |kind: &str, channel: u8, key: u8, velocity: u8| {
        json!({
            "kind": kind, "channel": channel, "key": key, "velocity": unit(velocity),
        })
    };
    Some(match Message::parse(bytes)?.played() {
        Message::NoteOn {
            channel,
            key,
            velocity,
        } => note("note_on", channel, key, velocity),
        Message::NoteOff {
            channel,
            key,
            velocity,
        } => note("note_off", channel, key, velocity),
        Message::PolyPressure {
            channel,
            key,
            pressure,
        } => json!({
            "kind": "expression", "expression": "pressure",
            "channel": channel, "key": key, "value": unit(pressure),
        }),
        Message::Control {
            channel,
            controller,
            value,
        } => json!({
            "kind": "controller", "channel": channel, "controller": controller,
            "value": unit(value),
        }),
        Message::Program { channel, program } => json!({
            "kind": "program", "channel": channel, "program": program,
        }),
        Message::Pressure { channel, pressure } => json!({
            "kind": "pressure", "channel": channel, "value": unit(pressure),
        }),
        Message::Bend { channel, value } => json!({
            "kind": "bend", "channel": channel,
            "value": ((f64::from(value) - 8192.0) / 8191.0).max(-1.0),
        }),
    })
}

/// What `event`, a MIDI message on an output's node, tells it at `position`:
/// `None` when it is on none.
pub(crate) fn message(event: &Placed, position: u64) -> Option<EventLaneMessage> {
    let node = node_of(event)?;
    let messages = render::midi(&event.keys, 0).unwrap_or_default();
    let events: Vec<Value> = messages.iter().filter_map(|m| event_of(&m.bytes)).collect();
    Some(told(node, position, events))
}

/// **The curves over what goes out of a port, as the messages that say them**,
/// at `rate` samples a second: a sequence's to its channel, and a note's own
/// pressure to its key, which is what of a note alone a channel can carry. The
/// pedal goes with every other node's ([`crate::pedal::messages`]).
///
/// A channel's are said where they move, and as each note starts as they stand
/// there, since a lane plays from wherever it is located: the node sends what
/// changed of what it is told.
pub fn messages(placement: &Placement, rate: f64) -> Vec<EventLaneMessage> {
    let sample = |secs: f64| (secs.max(0.0) * rate).round() as u64;
    let mut out = Vec::new();
    // Of each node's channel in each sequence, where its notes start.
    let mut on: BTreeMap<(i32, &str, u8), BTreeSet<u64>> = BTreeMap::new();
    for event in &placement.events {
        let (Some(node), Some(note)) = (node_of(event), render::node_note_of(&event.keys)) else {
            continue;
        };
        let channel = note.channel as u8;
        let starts = on.entry((node, event.scope.as_str(), channel)).or_default();
        starts.insert(sample(event.start));
        let own = (event.curves.iter())
            .filter(|curve| CurveKind::of(&curve.target) == CurveKind::Pressure);
        for curve in own {
            let key = Some(note.key as u8);
            let Spoken { said, .. } = spoken(&curve.target, &curve.points, channel, key);
            out.extend(said.into_iter().filter_map(|(at, bytes)| {
                let at = event.start + at;
                (at <= event.end)
                    .then(|| Some(told(node, sample(at), vec![event_of(&bytes)?])))
                    .flatten()
            }));
        }
    }
    for ((node, scope, channel), starts) in on {
        let over = |target: &Value| {
            curve_channel(target).is_none_or(|c| c == i64::from(channel)) && !is_pedal(target)
        };
        let curves = placement.curves.iter();
        for curve in curves.filter(|curve| curve.scope == scope && over(&curve.target)) {
            let Spoken { range, said } = spoken(&curve.target, &curve.points, channel, None);
            let say = |at: u64, bytes: &[u8]| {
                let all = range.iter().map(Vec::as_slice).chain([bytes]);
                told(node, at, all.filter_map(event_of).collect())
            };
            let said: Vec<(u64, Vec<u8>)> = said
                .into_iter()
                .map(|(at, bytes)| (sample(at), bytes))
                .collect();
            for start in &starts {
                let next = said.partition_point(|(at, _)| at <= start);
                if let Some((at, bytes)) = next.checked_sub(1).map(|i| &said[i])
                    && at < start
                {
                    out.push(say(*start, bytes));
                }
            }
            out.extend(said.iter().map(|(at, bytes)| say(*at, bytes)));
        }
    }
    out
}

#[cfg(test)]
mod tests;
