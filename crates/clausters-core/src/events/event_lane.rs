//! An event lane's data: what `/lane_set` carries, and what `/lane_amend`
//! changes of it.
//!
//! A lane holds what one transport plays as data -- notes, server commands
//! and MIDI messages -- every position in samples of that transport. A client
//! writes it from a sequence placed on the transport's axis and the server
//! reads it, so the shape is one type here and both sides go through it: a
//! field that moves on one side moves on the other.
//!
//! On the wire it is JSON, each entry an array so a long lane stays compact:
//!
//! ```text
//! {"notes":    [[start, end, voice, {"control": value, ...}, "gate"|"free", joins, id], ...],
//!  "messages": [[position, "/address", args...], ...],
//!  "midi":     [[position, byte, byte, ...], ...],
//!  "ump":      [[position, word, word, ...], ...]}
//! ```
//!
//! Every list may be absent, and an empty one is not written. A note's
//! destination (`voice` above, its place on the wire) is a def's name, played
//! as a synth in the lane's group; `{"def": name, "group": id}`, as a synth in
//! that group, which is how the notes of two instruments are told apart for the
//! server to run them side by side; `{"graph": id, "slot": name}`, one more of a slot of a running
//! graph instance, its controls the slot's ports -- a graph is how a note
//! carries more than its def: the curves that shape it, read beside it; or
//! `{"node": id}`, a note of a node that reads notes (a plugin's or a
//! `Voices` node), never a new one. `id` names the note in its lane, and is its
//! index in the list when it is not written. `joins`, when written, is the id
//! of the note this one continues: a legato line, which the destination plays
//! as one held voice.
//!
//! An amendment ([`EventLaneAmend`]) is the notes that changed and no others,
//! each with its id -- one the lane holds is replaced, another is added --
//! and the ids of those removed:
//!
//! ```text
//! {"notes":   [[start, end, voice, {...}, "gate"|"free", joins, id], ...],
//!  "removed": [id, ...]}
//! ```
//!
//! [`EventLaneData::amend`] writes one, from the data a lane was given last
//! and what it is to hold now.

use std::collections::hash_map::DefaultHasher;
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};

use serde::ser::{Serialize, SerializeMap, SerializeSeq, Serializer};
use serde_json::{Value, json};

use crate::events::event::render::Arg;

/// How a lane's note is released.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Release {
    /// `/node_set <id> gate 0`: the def's envelope releases it.
    Gate,
    /// `/node_free <id>`.
    Free,
}

/// Where a lane's note is played.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum EventLaneDestination {
    /// A note of a node that reads notes -- a plugin's or a `Voices` node --
    /// never a new node.
    Node(i32),
    /// A synth of this def (`/synth_new`), its controls the def's.
    Def(String),
    /// A synth of `def` in `group`, and not in the lane's own.
    In { def: String, group: i32 },
    /// One more of `slot` in the graph instance `graph` (`/graph_addSlot`),
    /// its controls the slot's ports.
    Slot { graph: i32, slot: String },
}

/// A note: played at `destination` with `controls`, started at `start` and
/// released at `end`.
#[derive(Debug, Clone, PartialEq)]
pub struct EventLaneNote {
    /// What names it in its lane.
    pub id: u32,
    pub start: u64,
    pub end: u64,
    pub destination: EventLaneDestination,
    /// The controls it starts with, by name.
    pub controls: Vec<(String, f64)>,
    pub release: Release,
    /// The note of the lane, by its id, that this one continues: the line goes
    /// on rather than starting again.
    pub joins: Option<u32>,
}

impl EventLaneNote {
    /// Whether a lane takes it: of a note on a node, `key`, `velocity`,
    /// `channel` and `tuning` are the note's and have their ranges, and any
    /// other control is one of the node's, set for this note.
    ///
    /// # Errors
    /// What it is refused for.
    pub fn check(&self) -> Result<(), String> {
        if !matches!(self.destination, EventLaneDestination::Node(_)) {
            return Ok(());
        }
        for (name, value) in &self.controls {
            let taken = match name.as_str() {
                "key" => value.fract() == 0.0 && (0.0..=127.0).contains(value),
                "channel" => value.fract() == 0.0 && (0.0..=15.0).contains(value),
                "velocity" => (0.0..=1.0).contains(value),
                _ if !value.is_finite() => {
                    return Err("a node's note controls are numbers".into());
                }
                _ => true,
            };
            if !taken {
                return Err(format!("invalid note {name}"));
            }
        }
        Ok(())
    }

    /// Whether it plays as `other` does, whatever they are named and join.
    fn plays_as(&self, other: &Self) -> bool {
        self.start == other.start
            && self.end == other.end
            && self.release == other.release
            && self.destination == other.destination
            && self.controls == other.controls
    }

    /// What two notes that [`Self::plays_as`] one another share.
    fn content(&self) -> u64 {
        let mut hasher = DefaultHasher::new();
        (self.start, self.end, &self.destination).hash(&mut hasher);
        for (name, value) in &self.controls {
            // 0.0 and -0.0 are equal and are not the same bits.
            (name, (value + 0.0).to_bits()).hash(&mut hasher);
        }
        hasher.finish()
    }
}

/// A command the server takes in a timed bundle, run at `position` as written.
#[derive(Debug, Clone, PartialEq)]
pub struct EventLaneMessage {
    pub position: u64,
    pub addr: String,
    pub args: Vec<Arg>,
}

/// A MIDI message, played at `position` as though it had reached the server's
/// MIDI input then.
#[derive(Debug, Clone, PartialEq)]
pub struct EventLaneMidi {
    pub position: u64,
    pub bytes: Vec<u8>,
}

/// A MIDI 2.0 packet -- a Universal MIDI Packet's words -- played at
/// `position` as though it had reached the server's MIDI input then.
#[derive(Debug, Clone, PartialEq)]
pub struct EventLaneUmp {
    pub position: u64,
    pub words: Vec<u32>,
}

/// A lane's data whole.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct EventLaneData {
    pub notes: Vec<EventLaneNote>,
    pub messages: Vec<EventLaneMessage>,
    pub midi: Vec<EventLaneMidi>,
    pub ump: Vec<EventLaneUmp>,
}

/// **What changes of a lane's notes** (`/lane_amend`): the ones replaced or
/// added, by their ids, and the ones removed.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct EventLaneAmend {
    pub notes: Vec<EventLaneNote>,
    pub removed: Vec<u32>,
}

impl EventLaneAmend {
    /// Whether it changes nothing.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.notes.is_empty() && self.removed.is_empty()
    }

    /// The amendment as `/lane_amend` carries it.
    #[must_use]
    pub fn to_text(&self) -> String {
        serde_json::to_string(self).unwrap_or_else(|_| "{}".into())
    }

    /// Reads the amendment `/lane_amend` carries.
    ///
    /// # Errors
    /// Text that is not JSON, a note with no id, or one named twice.
    pub fn from_json(json: &[u8]) -> Result<Self, String> {
        let value: Value =
            serde_json::from_slice(json).map_err(|e| format!("invalid JSON: {e}"))?;
        let list = |key: &str| match value.get(key) {
            None | Some(Value::Null) => Ok(&[][..]),
            Some(Value::Array(list)) => Ok(list.as_slice()),
            Some(_) => Err(format!("{key} is a list")),
        };
        let mut amend = Self::default();
        let mut named = HashSet::new();
        for id in list("removed")? {
            let id = note_id(id)?;
            if !named.insert(id) {
                return Err(format!("note {id} is named twice"));
            }
            amend.removed.push(id);
        }
        for note in list("notes")? {
            let note = read_note(note, None)?;
            if !named.insert(note.id) {
                return Err(format!("note {} is named twice", note.id));
            }
            amend.notes.push(note);
        }
        Ok(amend)
    }
}

impl Serialize for EventLaneAmend {
    fn serialize<S: Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        let mut out = to.serialize_map(None)?;
        if !self.notes.is_empty() {
            out.serialize_entry("notes", &Notes(&self.notes, true))?;
        }
        if !self.removed.is_empty() {
            out.serialize_entry("removed", &self.removed)?;
        }
        out.end()
    }
}

impl EventLaneData {
    /// **What a lane that holds `held` is amended by to hold this**, its notes
    /// named here as the lane will name them: a note `held` has too keeps its
    /// id, one that changed takes the id of the one it replaces, and one more
    /// takes a new id. `None` when the lane is set whole instead: another list
    /// than the notes changed, or so many notes did that saying which is no
    /// shorter.
    pub fn amend(&mut self, held: &Self) -> Option<EventLaneAmend> {
        if self.messages != held.messages || self.midi != held.midi || self.ump != held.ump {
            return None;
        }
        // What the two lists start and end with alike is most of them.
        let (new, old) = (&self.notes, &held.notes);
        let shorter = new.len().min(old.len());
        let head = (0..shorter)
            .take_while(|&i| new[i].plays_as(&old[i]))
            .count();
        let tail = (0..shorter - head)
            .take_while(|&i| new[new.len() - 1 - i].plays_as(&old[old.len() - 1 - i]))
            .count();
        // Which note of `held` each one is.
        let mut of: Vec<Option<usize>> = vec![None; new.len()];
        for (i, of) in of.iter_mut().enumerate() {
            if i < head {
                *of = Some(i);
            } else if i >= new.len() - tail {
                *of = Some(old.len() - (new.len() - i));
            }
        }
        let mut left: HashMap<u64, Vec<usize>> = HashMap::new();
        for i in (head..old.len() - tail).rev() {
            left.entry(old[i].content()).or_default().push(i);
        }
        for i in head..new.len() - tail {
            if let Some(alike) = left.get_mut(&new[i].content())
                && let Some(k) = alike.iter().rposition(|&j| new[i].plays_as(&old[j]))
            {
                of[i] = Some(alike.remove(k));
            }
        }
        // The rest changed: each takes the place of one that is gone.
        let mut gone: Vec<usize> = left.into_values().flatten().collect();
        gone.sort_unstable_by(|a, b| b.cmp(a));
        for of in &mut of[head..new.len() - tail] {
            if of.is_none() {
                *of = gone.pop();
            }
        }
        let mut next = old.iter().map(|n| n.id).max().map_or(0, |id| id + 1);
        let ids: Vec<u32> = of
            .iter()
            .map(|of| match of {
                Some(j) => old[*j].id,
                None => {
                    next += 1;
                    next - 1
                }
            })
            .collect();
        let at: HashMap<u32, usize> = new.iter().enumerate().map(|(i, n)| (n.id, i)).collect();
        let joins: Vec<Option<usize>> = new
            .iter()
            .map(|n| n.joins.and_then(|j| at.get(&j).copied()))
            .collect();
        // Notes that start together are played in the order of their ids, and
        // one that joins another has to come after it.
        let turned = joins.iter().enumerate().any(|(i, joined)| {
            joined.is_some_and(|j| new[j].start == new[i].start && ids[j] > ids[i])
        });
        let changed: Vec<usize> = (0..new.len())
            .filter(|&i| {
                of[i].is_none_or(|j| {
                    joins[i].map(|k| ids[k]) != old[j].joins || !new[i].plays_as(&old[j])
                })
            })
            .collect();
        if turned || (changed.len() + gone.len()) * 2 > new.len().max(8) {
            return None;
        }
        for (i, note) in self.notes.iter_mut().enumerate() {
            note.id = ids[i];
            note.joins = joins[i].map(|j| ids[j]);
        }
        Some(EventLaneAmend {
            notes: changed.iter().map(|&i| self.notes[i].clone()).collect(),
            removed: gone.iter().map(|&j| old[j].id).collect(),
        })
    }

    /// The data as `/lane_set` carries it: JSON, written straight to the text,
    /// since a long sequence's is made again on every edit of it.
    #[must_use]
    pub fn to_text(&self) -> String {
        serde_json::to_string(self).unwrap_or_else(|_| "{}".into())
    }

    /// Reads the data `/lane_set` carries.
    ///
    /// # Errors
    /// Text that is not JSON, or an entry that is not the shape above.
    pub fn from_json(json: &[u8]) -> Result<Self, String> {
        let value: Value =
            serde_json::from_slice(json).map_err(|e| format!("invalid JSON: {e}"))?;
        let list = |key: &str| {
            value
                .get(key)
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
        };
        let mut data = Self::default();
        for note in list("notes") {
            let index = u32::try_from(data.notes.len()).ok();
            data.notes.push(read_note(note, index)?);
        }
        let mut ids = HashSet::with_capacity(data.notes.len());
        for note in &data.notes {
            if !ids.insert(note.id) {
                return Err(format!("note {} is named twice", note.id));
            }
        }
        if let Some(bad) = data
            .notes
            .iter()
            .filter_map(|n| n.joins)
            .find(|j| !ids.contains(j))
        {
            return Err(format!(
                "a note joins note {bad}, which the lane does not hold"
            ));
        }
        for message in list("messages") {
            let fields = message.as_array().ok_or("a message is an array")?;
            let [position, addr, args @ ..] = fields.as_slice() else {
                return Err("a message is [position, address, args...]".into());
            };
            let addr = addr.as_str().ok_or("a message's address is a string")?;
            let args = args
                .iter()
                .map(|a| Arg::read(a).unwrap_or_else(|| Arg::Str(a.to_string())))
                .collect();
            data.messages.push(EventLaneMessage {
                position: sample(position, "a message's position")?,
                addr: addr.to_string(),
                args,
            });
        }
        for midi in list("midi") {
            let fields = midi.as_array().ok_or("a MIDI message is an array")?;
            let [position, bytes @ ..] = fields.as_slice() else {
                return Err("a MIDI message is [position, bytes...]".into());
            };
            let bytes = bytes
                .iter()
                .map(|b| {
                    b.as_u64()
                        .and_then(|b| u8::try_from(b).ok())
                        .ok_or_else(|| "a MIDI byte is 0-255".to_string())
                })
                .collect::<Result<Vec<u8>, String>>()?;
            data.midi.push(EventLaneMidi {
                position: sample(position, "a MIDI message's position")?,
                bytes,
            });
        }
        for packet in list("ump") {
            let fields = packet.as_array().ok_or("a MIDI 2.0 packet is an array")?;
            let [position, words @ ..] = fields.as_slice() else {
                return Err("a MIDI 2.0 packet is [position, words...]".into());
            };
            let words = words
                .iter()
                .map(|w| {
                    w.as_u64()
                        .and_then(|w| u32::try_from(w).ok())
                        .ok_or_else(|| "a packet's word is 32 bits".to_string())
                })
                .collect::<Result<Vec<u32>, String>>()?;
            data.ump.push(EventLaneUmp {
                position: sample(position, "a MIDI 2.0 packet's position")?,
                words,
            });
        }
        Ok(data)
    }
}

impl Serialize for EventLaneData {
    fn serialize<S: Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        let mut out = to.serialize_map(None)?;
        if !self.notes.is_empty() {
            out.serialize_entry("notes", &Notes(&self.notes, false))?;
        }
        if !self.messages.is_empty() {
            out.serialize_entry("messages", &self.messages)?;
        }
        if !self.midi.is_empty() {
            out.serialize_entry("midi", &self.midi)?;
        }
        if !self.ump.is_empty() {
            out.serialize_entry("ump", &self.ump)?;
        }
        out.end()
    }
}

/// A list of notes, each with its id written: always (`true`), or where it is
/// not its index.
struct Notes<'a>(&'a [EventLaneNote], bool);

impl Serialize for Notes<'_> {
    fn serialize<S: Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        to.collect_seq(self.0.iter().enumerate().map(|(i, note)| NoteEntry {
            note,
            named: self.1 || note.id as usize != i,
        }))
    }
}

/// A note as it is written, with its id when it is `named`.
struct NoteEntry<'a> {
    note: &'a EventLaneNote,
    named: bool,
}

impl Serialize for NoteEntry<'_> {
    fn serialize<S: Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        let mut out = to.serialize_seq(None)?;
        out.serialize_element(&self.note.start)?;
        out.serialize_element(&self.note.end)?;
        match &self.note.destination {
            EventLaneDestination::Node(node) => out.serialize_element(&json!({"node": node})),
            EventLaneDestination::Def(def) => out.serialize_element(def),
            EventLaneDestination::In { def, group } => {
                out.serialize_element(&json!({"def": def, "group": group}))
            }
            EventLaneDestination::Slot { graph, slot } => {
                out.serialize_element(&json!({"graph": graph, "slot": slot}))
            }
        }?;
        out.serialize_element(&Controls(&self.note.controls))?;
        out.serialize_element(match self.note.release {
            Release::Gate => "gate",
            Release::Free => "free",
        })?;
        if self.note.joins.is_some() || self.named {
            out.serialize_element(&self.note.joins)?;
        }
        if self.named {
            out.serialize_element(&self.note.id)?;
        }
        out.end()
    }
}

/// A note's controls, as the object they are written as.
struct Controls<'a>(&'a [(String, f64)]);

impl Serialize for Controls<'_> {
    fn serialize<S: Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        to.collect_map(self.0.iter().map(|(name, value)| (name, value)))
    }
}

impl Serialize for EventLaneMessage {
    fn serialize<S: Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        let mut out = to.serialize_seq(Some(2 + self.args.len()))?;
        out.serialize_element(&self.position)?;
        out.serialize_element(&self.addr)?;
        for arg in &self.args {
            out.serialize_element(&arg.written())?;
        }
        out.end()
    }
}

/// `[position, value, ...]`.
fn placed_list<S: Serializer>(
    to: S,
    position: u64,
    values: &[impl Serialize],
) -> Result<S::Ok, S::Error> {
    let mut out = to.serialize_seq(Some(1 + values.len()))?;
    out.serialize_element(&position)?;
    for value in values {
        out.serialize_element(value)?;
    }
    out.end()
}

impl Serialize for EventLaneMidi {
    fn serialize<S: Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        placed_list(to, self.position, &self.bytes)
    }
}

impl Serialize for EventLaneUmp {
    fn serialize<S: Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        placed_list(to, self.position, &self.words)
    }
}

/// A note's id.
fn note_id(v: &Value) -> Result<u32, String> {
    v.as_u64()
        .and_then(|id| u32::try_from(id).ok())
        .filter(|id| *id < u32::MAX)
        .ok_or_else(|| "a note's id is a whole number".into())
}

/// Reads a note, one with no id named by its `index`.
fn read_note(note: &Value, index: Option<u32>) -> Result<EventLaneNote, String> {
    let fields = note.as_array().ok_or("a note is an array")?;
    let [start, end, voice, controls, tail @ ..] = fields.as_slice() else {
        return Err("a note is [start, end, voice, controls, release]".into());
    };
    let destination = match voice {
        Value::String(def) => EventLaneDestination::Def(def.clone()),
        Value::Object(node) if node.contains_key("node") => EventLaneDestination::Node(
            node.get("node")
                .and_then(Value::as_i64)
                .and_then(|n| i32::try_from(n).ok())
                .filter(|n| *n > 0)
                .ok_or("a note on a node needs a positive node id")?,
        ),
        Value::Object(to) if to.contains_key("def") => EventLaneDestination::In {
            def: (to["def"].as_str())
                .ok_or("a note's def is a name")?
                .to_string(),
            group: (to.get("group").and_then(Value::as_i64))
                .and_then(|g| i32::try_from(g).ok())
                .ok_or("a note's group is a node id")?,
        },
        Value::Object(slot) => EventLaneDestination::Slot {
            graph: slot
                .get("graph")
                .and_then(Value::as_i64)
                .and_then(|g| i32::try_from(g).ok())
                .ok_or("a note's graph is a node id")?,
            slot: slot
                .get("slot")
                .and_then(Value::as_str)
                .ok_or("a note's slot is a name")?
                .to_string(),
        },
        _ => {
            return Err("a note is played by a def's name, a graph's slot or a node".into());
        }
    };
    if matches!(destination, EventLaneDestination::Node(_))
        && controls
            .as_object()
            .ok_or("a node's note controls must be an object")?
            .values()
            .any(|v| v.as_f64().is_none())
    {
        return Err("a node's note controls are numbers".into());
    }
    let controls = controls
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(name, value)| value.as_f64().map(|v| (name.clone(), v)))
        .collect();
    let release = match tail.first().and_then(Value::as_str) {
        None | Some("gate") => Release::Gate,
        Some("free") => Release::Free,
        Some(other) => {
            return Err(format!("a note is released by gate or free, not {other}"));
        }
    };
    let id = match (tail.get(2), index) {
        (Some(id), _) => note_id(id)?,
        (None, Some(index)) => index,
        (None, None) => return Err("an amended note is named by its id, its seventh field".into()),
    };
    let joins = match tail.get(1) {
        None | Some(Value::Null) => None,
        Some(value) => Some(
            note_id(value)
                .ok()
                .filter(|j| *j != id)
                .ok_or("a note joins another by its id")?,
        ),
    };
    let note = EventLaneNote {
        id,
        start: sample(start, "start")?,
        end: sample(end, "end")?,
        destination,
        controls,
        release,
        joins,
    };
    note.check()?;
    Ok(note)
}

/// A position: a finite number >= 0, rounded to a sample.
fn sample(v: &Value, what: &str) -> Result<u64, String> {
    v.as_f64()
        .filter(|n| n.is_finite() && *n >= 0.0)
        .map(|n| n.round() as u64)
        .ok_or_else(|| format!("{what} must be a sample >= 0"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lane_reads_back_what_it_writes() {
        let data = EventLaneData {
            notes: vec![
                EventLaneNote {
                    id: 0,
                    start: 10,
                    end: 20,
                    destination: EventLaneDestination::Def("default".into()),
                    controls: vec![("amp".into(), 0.25), ("freq".into(), 440.0)],
                    release: Release::Free,
                    joins: None,
                },
                EventLaneNote {
                    id: 1,
                    start: 12,
                    end: 30,
                    destination: EventLaneDestination::Slot {
                        graph: 1000,
                        slot: "note.0".into(),
                    },
                    controls: vec![("freq".into(), 330.0)],
                    release: Release::Gate,
                    joins: Some(0),
                },
            ],
            messages: vec![EventLaneMessage {
                position: 5,
                addr: "/node_set".into(),
                args: vec![Arg::Int(3), Arg::Str("gate".into()), Arg::Float(1.0)],
            }],
            midi: vec![EventLaneMidi {
                position: 7,
                bytes: vec![0x90, 60, 100],
            }],
            ump: vec![EventLaneUmp {
                position: 9,
                words: vec![0x4090_3C00, 0xFFFF_0000],
            }],
        };
        let text = data.to_text();
        assert_eq!(EventLaneData::from_json(text.as_bytes()), Ok(data));
    }

    #[test]
    fn an_empty_list_is_not_written_and_an_absent_one_is_empty() {
        assert_eq!(EventLaneData::default().to_text(), "{}");
        assert_eq!(
            EventLaneData::from_json(b"{}"),
            Ok(EventLaneData::default())
        );
    }

    /// A lane of `n` notes, one after the other.
    fn line(n: u32) -> EventLaneData {
        let notes = (0..n).map(|i| EventLaneNote {
            id: i,
            start: u64::from(i) * 100,
            end: u64::from(i) * 100 + 80,
            destination: EventLaneDestination::Def("default".into()),
            controls: vec![("freq".into(), 200.0 + f64::from(i))],
            release: Release::Gate,
            joins: None,
        });
        EventLaneData {
            notes: notes.collect(),
            ..EventLaneData::default()
        }
    }

    /// `held` once `amend` is taken, its notes in the order they play in.
    fn amended(held: &EventLaneData, amend: &EventLaneAmend) -> Vec<EventLaneNote> {
        let amend = EventLaneAmend::from_json(amend.to_text().as_bytes()).unwrap();
        let mut notes = held.notes.clone();
        notes
            .retain(|n| !amend.removed.contains(&n.id) && amend.notes.iter().all(|a| a.id != n.id));
        notes.extend(amend.notes);
        notes.sort_by_key(|n| (n.start, n.id));
        notes
    }

    /// The notes of `data` in the order they play in.
    fn played(data: &EventLaneData) -> Vec<EventLaneNote> {
        let mut notes = data.notes.clone();
        notes.sort_by_key(|n| (n.start, n.id));
        notes
    }

    /// **An amendment is the notes that changed**, and with it a lane holds
    /// what it would if it were set whole.
    #[test]
    fn an_amendment_is_the_notes_that_changed() {
        let held = line(100);
        let mut same = held.clone();
        assert!(same.amend(&held).unwrap().is_empty());

        let mut longer = held.clone();
        longer.notes[40].end += 5;
        let amend = longer.amend(&held).unwrap();
        assert_eq!((amend.notes.len(), amend.removed.len()), (1, 0));
        assert_eq!(amend.notes[0].id, 40);
        assert_eq!(amended(&held, &amend), played(&longer));

        // Dragged past others, one gone, one more, one joining another.
        let mut moved = longer.clone();
        let mut note = moved.notes.remove(10);
        note.start = 7_010;
        moved.notes.insert(69, note);
        moved.notes.remove(80);
        moved.notes.push(EventLaneNote {
            start: 12_000,
            end: 12_010,
            ..moved.notes[0].clone()
        });
        for (i, note) in moved.notes.iter_mut().enumerate() {
            note.id = i as u32;
        }
        moved.notes[90].joins = Some(89);
        let amend = moved.amend(&longer).unwrap();
        assert!(amend.notes.len() <= 3, "{amend:?}");
        assert_eq!(amended(&longer, &amend), played(&moved));

        // And back.
        let mut back = held.clone();
        let amend = back.amend(&moved).unwrap();
        assert_eq!(amended(&moved, &amend), played(&back));
    }

    #[test]
    fn a_lane_that_changed_otherwise_is_set_whole() {
        let held = line(100);
        let mut other = held.clone();
        other.messages.push(EventLaneMessage {
            position: 0,
            addr: "/mark".into(),
            args: vec![],
        });
        assert_eq!(other.amend(&held), None);
        let mut all = held.clone();
        for note in &mut all.notes {
            note.start += 1;
        }
        let asked = all.clone();
        assert_eq!(all.amend(&held), None);
        assert_eq!(all, asked, "and it is left as it was");
        // A note that starts with the one it joins comes after it.
        let mut turned = held.clone();
        turned.notes[3].start = 400;
        turned.notes[4].start = 400;
        turned.notes[3].joins = Some(4);
        assert_eq!(turned.amend(&held), None);
    }

    #[test]
    fn an_amendment_with_no_id_or_the_same_twice_is_refused() {
        for bad in [
            r#"{"notes": [[0, 1, "x", {}, "free"]]}"#,
            r#"{"notes": [[0, 1, "x", {}, "free", null, 2]], "removed": [2]}"#,
            r#"{"removed": [2, 2]}"#,
            r#"{"removed": [-1]}"#,
            r#"{"removed": 1}"#,
        ] {
            assert!(EventLaneAmend::from_json(bad.as_bytes()).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_byte_out_of_range_is_refused() {
        assert!(EventLaneData::from_json(br#"{"midi": [[0, 300]]}"#).is_err());
        assert!(EventLaneData::from_json(br#"{"midi": [[-1, 144, 60, 1]]}"#).is_err());
    }
}

#[cfg(test)]
mod node_tests {
    use super::*;
    #[test]
    fn a_note_on_a_node_and_a_join_round_trip() {
        let json = br#"{"notes":[[10,20,{"node":42},{"key":60,"velocity":0.5},"free"],
                                 [20,30,{"node":42},{"key":62,"velocity":0.5},"free",0]]}"#;
        let data = EventLaneData::from_json(json).unwrap();
        assert_eq!(data.notes[0].destination, EventLaneDestination::Node(42));
        assert_eq!(data.notes[1].joins, Some(0));
        assert_eq!(
            EventLaneData::from_json(data.to_text().as_bytes()).unwrap(),
            data
        );
    }

    #[test]
    fn a_join_outside_the_lane_or_onto_itself_is_refused() {
        assert!(EventLaneData::from_json(br#"{"notes":[[0,1,"x",{},"free",3]]}"#).is_err());
        assert!(EventLaneData::from_json(br#"{"notes":[[0,1,"x",{},"free",0]]}"#).is_err());
    }
}
