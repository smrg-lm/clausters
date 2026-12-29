//! Rendering an event for the destination it plays on.
//!
//! One event, several destinations: a synth on the server (a `/synth_new` and
//! its release), a MIDI port (the messages its `type` names), or another
//! application over OSC. What an event *is* is its `type` key --
//! `note` (the default), `rest`, `midi` (with `midicmd`) or `osc` -- and each
//! render reads the keys that type owns.
//!
//! Here the event is its map of keys, as the document stores it and as a
//! client hands it across as JSON, written with the reference client's spelling
//! (`add_action`, `has_gate`). A client whose idiom spells a key otherwise
//! translates it at its door.

use crate::wire::osc::OscType;
use serde_json::{Map, Value};

use crate::wire::midi::Message;

use super::{Level, split_degree};
use super::{LevelKey, MAJOR, Pitch, PitchKey, Spelling, delta, sustain, velocity_of_amp};

/// The keys that drive timing, structure, pitch, level, notation and the other
/// destinations, and are never sent to a synth as controls. Every other number
/// an event holds is.
pub const RESERVED: &[&str] = &[
    "type",
    "instrument",
    "dur",
    "legato",
    "stretch",
    "sustain",
    "delta",
    "add_action",
    "target",
    "group",
    "server",
    "has_gate",
    "midinote",
    "degree",
    "alter",
    "octave",
    "root",
    "scale",
    "node",
    // How a voice holds one node across its notes ([`synth`]), and which note
    // a stored one continues.
    "held",
    "continues",
    "joins",
    // The id a note on a node was given ([`node_note`]).
    "note_id",
    "velocity",
    "db",
    // What the note says on a page ([`super::notation::KEYS`]).
    "pitches",
    "value",
    "staff",
    "voice",
    "articulations",
    "dynamic",
    "ornament",
    "grace",
    "stem",
    "breath",
    "spelling",
    "accidental",
    "tie",
    // What a MIDI or an OSC event is.
    "channel",
    "midicmd",
    "cc",
    "program",
    "bytes",
    "addr",
    "args",
    // The curves a played event carries.
    "automation",
];

/// What an event is, from its `type` key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Type {
    /// A sounding note: a synth, or a note-on and its note-off. The default.
    Note,
    /// Silence that still takes its `delta`.
    Rest,
    /// A MIDI message, which `midicmd` names.
    Midi,
    /// A raw OSC message, `addr` and `args`.
    Osc,
}

impl Type {
    /// The type an event's keys name; an unknown or absent `type` is a note.
    #[must_use]
    pub fn of(keys: &Map<String, Value>) -> Self {
        match keys.get("type").and_then(Value::as_str) {
            Some("rest") => Self::Rest,
            Some("midi") => Self::Midi,
            Some("osc") => Self::Osc,
            _ => Self::Note,
        }
    }
}

fn number(keys: &Map<String, Value>, key: &str) -> Option<f64> {
    keys.get(key).and_then(Value::as_f64)
}

fn number_or(keys: &Map<String, Value>, key: &str, default: f64) -> f64 {
    number(keys, key).unwrap_or(default)
}

/// The scale an event's degree indexes: its `scale` key, else the major.
#[must_use]
pub fn scale_of(keys: &Map<String, Value>) -> Vec<f32> {
    match keys.get("scale").and_then(Value::as_array) {
        Some(steps) => steps
            .iter()
            .filter_map(Value::as_f64)
            .map(|v| v as f32)
            .collect(),
        None => MAJOR.to_vec(),
    }
}

/// The pitch keys an event's map holds.
#[must_use]
pub fn pitch_of(keys: &Map<String, Value>) -> Pitch {
    let mut pitch = Pitch {
        freq: number(keys, "freq"),
        midinote: number(keys, "midinote"),
        degree: number(keys, "degree"),
        alter: number(keys, "alter"),
        octave: number(keys, "octave"),
        root: number(keys, "root"),
    };
    // A degree written in SuperCollider's fraction reads as the two keys.
    if let Some(degree) = pitch.degree {
        let (whole, written) = split_degree(degree);
        if written != 0.0 {
            pitch.degree = Some(whole);
            pitch.alter = Some(pitch.alter.unwrap_or(0.0) + written);
        }
    }
    // An event that states no sounding pitch sounds the one it is written
    // with: `pitches`, the notation key, whose first pitch is the note.
    if pitch.freq.is_none() && pitch.midinote.is_none() && pitch.degree.is_none() {
        pitch.midinote = keys
            .get("pitches")
            .and_then(super::notation::written_midinote);
    }
    pitch
}

/// The level keys an event's map holds.
#[must_use]
pub fn level_of(keys: &Map<String, Value>) -> Level {
    Level {
        amp: number(keys, "amp"),
        velocity: number(keys, "velocity"),
        db: number(keys, "db"),
    }
}

/// The `spelling` an event states.
#[must_use]
pub fn spelling_of(keys: &Map<String, Value>) -> Spelling {
    Spelling::from_key(keys.get("spelling").and_then(Value::as_str))
}

/// Writes `key` into an event's map with its family's coherence: the pitch and
/// level keys the event holds are rewritten to agree, and any other key is
/// written as it is. What an editor calls when a hand moves one key of a note.
///
/// The written pitch is in the pitch family too. Moving what a note sounds
/// moves what it is written as -- `pitches` is spelled again by `spelling`,
/// or keeps its letters when the move is by octaves -- and writing `pitches`
/// on an event that states a sounding pitch moves its `midinote` there.
pub fn set_key(keys: &mut Map<String, Value>, key: &str, value: Value) {
    let flats = spelling_of(keys) == Spelling::Flat;
    let moved = |written: &Value, semitones| super::notation::transposed(written, semitones, flats);
    set_spelled(keys, key, value, &moved);
}

/// **[`set_key`] where a key signature of `fifths` is in force**: a written
/// pitch it moves is spelled as that key writes it
/// ([`super::notation::transposed_in`]), unless the event states a `spelling`.
pub fn set_key_in(keys: &mut Map<String, Value>, key: &str, value: Value, fifths: i32) {
    if keys.contains_key("spelling") {
        return set_key(keys, key, value);
    }
    let moved =
        |written: &Value, semitones| super::notation::transposed_in(written, semitones, fifths);
    set_spelled(keys, key, value, &moved);
}

fn set_spelled(
    keys: &mut Map<String, Value>,
    key: &str,
    value: Value,
    moved: &dyn Fn(&Value, i32) -> Value,
) {
    if key == "pitches" {
        let sounds = ["freq", "midinote", "degree"]
            .iter()
            .any(|k| keys.contains_key(*k));
        let written = super::notation::written_midinote(&value);
        keys.insert(key.into(), value);
        if sounds && let Some(midinote) = written {
            sound(keys, PitchKey::Midinote, "midinote", midinote.into());
        }
        return;
    }
    let Some(pitch_key) = PitchKey::from_name(key) else {
        if let (Some(level_key), Some(v)) = (LevelKey::from_name(key), value.as_f64()) {
            let mut level = level_of(keys);
            level.set(level_key, v);
            write(
                keys,
                [
                    ("amp", level.amp),
                    ("velocity", level.velocity),
                    ("db", level.db),
                ],
            );
        }
        keys.insert(key.into(), value);
        return;
    };
    let Some(written) = keys.get("pitches").cloned() else {
        sound(keys, pitch_key, key, value);
        return;
    };
    let before = pitch_of(keys).midinote(&scale_of(keys));
    sound(keys, pitch_key, key, value);
    let after = pitch_of(keys).midinote(&scale_of(keys));
    let semitones = (after.round() - before.round()) as i32;
    if semitones != 0 {
        keys.insert("pitches".into(), moved(&written, semitones));
    }
}

/// A sounding pitch key written, and the rest of the family it holds made to
/// agree.
fn sound(keys: &mut Map<String, Value>, pitch_key: PitchKey, key: &str, value: Value) {
    let v = value.as_f64();
    if pitch_key == PitchKey::Scale {
        // The scale is a list: written first, so the degree reads through it.
        keys.insert(key.into(), value.clone());
    } else if v.is_none() {
        keys.insert(key.into(), value);
        return;
    }
    let scale = scale_of(keys);
    let mut pitch = pitch_of(keys);
    pitch.set(pitch_key, v.unwrap_or(0.0), &scale, spelling_of(keys));
    write(
        keys,
        [
            ("freq", pitch.freq),
            ("midinote", pitch.midinote),
            ("degree", pitch.degree),
            ("alter", pitch.alter),
            ("octave", pitch.octave),
            ("root", pitch.root),
        ],
    );
    // The key written keeps the value it was handed (`64` stays `64`), unless
    // it was a fractional degree, which the two keys now spell.
    let split = pitch_key == PitchKey::Degree && v.is_some_and(|d| split_degree(d).1 != 0.0);
    if pitch_key != PitchKey::Scale && !split {
        keys.insert(key.into(), value);
    }
}

fn write<const N: usize>(keys: &mut Map<String, Value>, named: [(&str, Option<f64>); N]) {
    for (name, held) in named {
        if let Some(v) = held {
            keys.insert(name.into(), v.into());
        }
    }
}

/// Beats until the next event.
#[must_use]
pub fn delta_of(keys: &Map<String, Value>) -> f64 {
    delta(
        number_or(keys, "dur", 1.0),
        number_or(keys, "stretch", 1.0),
        number(keys, "delta"),
    )
}

/// Beats the event sounds.
#[must_use]
pub fn sustain_of(keys: &Map<String, Value>) -> f64 {
    sustain(
        number_or(keys, "dur", 1.0),
        number_or(keys, "legato", 0.8),
        number_or(keys, "stretch", 1.0),
        number(keys, "sustain"),
    )
}

/// One argument of an OSC message, typed as the wire carries it.
#[derive(Debug, Clone, PartialEq)]
pub enum Arg {
    Str(String),
    Int(i32),
    Float(f32),
    Long(i64),
    Double(f64),
    Blob(Vec<u8>),
}

impl Arg {
    /// The argument as a door carries it: `[tag, value]`, the tag the wire's
    /// (`"s"`, `"i"`, `"f"`, `"h"`, `"d"` or `"b"`, a blob's value its bytes),
    /// so a float with an integral value stays a float.
    #[must_use]
    pub fn tagged(&self) -> Value {
        match self {
            Self::Str(s) => serde_json::json!(["s", s]),
            Self::Int(i) => serde_json::json!(["i", i]),
            Self::Float(f) => serde_json::json!(["f", f64::from(*f)]),
            Self::Long(h) => serde_json::json!(["h", h]),
            Self::Double(d) => serde_json::json!(["d", d]),
            Self::Blob(b) => serde_json::json!(["b", b]),
        }
    }

    /// **The argument as an event's `args` and a lane's message write it**:
    /// the plain value where that says its type -- an integer an int32, a
    /// number with a fraction a float, a text -- and [`Self::tagged`] where it
    /// would not.
    #[must_use]
    pub fn written(&self) -> Value {
        match self {
            Self::Str(s) => Value::from(s.as_str()),
            Self::Int(i) => Value::from(*i),
            Self::Float(f) if f.is_finite() && f.fract() != 0.0 => Value::from(f64::from(*f)),
            _ => self.tagged(),
        }
    }

    /// Reads one [`Self::written`], or [`Self::tagged`]: a number past what an
    /// int32 counts is an int64, and a boolean the 1 or 0 the wire carries.
    /// `None` for what no argument is.
    #[must_use]
    pub fn read(value: &Value) -> Option<Self> {
        let int = |n: i64| i32::try_from(n).map_or(Self::Long(n), Self::Int);
        match value {
            Value::Number(n) => match n.as_i64() {
                Some(n) => Some(int(n)),
                None => n.as_f64().map(|n| Self::Float(n as f32)),
            },
            Value::String(s) => Some(Self::Str(s.clone())),
            Value::Bool(b) => Some(Self::Int(i32::from(*b))),
            Value::Array(pair) => {
                let [Value::String(tag), value] = pair.as_slice() else {
                    return None;
                };
                match tag.as_str() {
                    "s" => value.as_str().map(|s| Self::Str(s.into())),
                    "i" => value.as_f64().map(|n| Self::Int(n as i32)),
                    "f" => value.as_f64().map(|n| Self::Float(n as f32)),
                    "h" => value
                        .as_i64()
                        .or_else(|| value.as_f64().map(|n| n as i64))
                        .map(Self::Long),
                    "d" => value.as_f64().map(Self::Double),
                    "b" => serde_json::from_value(value.clone()).ok().map(Self::Blob),
                    _ => None,
                }
            }
            _ => None,
        }
    }

    /// The argument `arg` is, or `None` for a type no command takes.
    #[must_use]
    pub fn of(arg: &OscType) -> Option<Self> {
        Some(match arg {
            OscType::String(s) => Self::Str(s.clone()),
            OscType::Int(i) => Self::Int(*i),
            OscType::Float(f) => Self::Float(*f),
            OscType::Long(h) => Self::Long(*h),
            OscType::Double(d) => Self::Double(*d),
            OscType::Blob(b) => Self::Blob(b.clone()),
            OscType::Bool(b) => Self::Int(i32::from(*b)),
            _ => return None,
        })
    }
}

impl From<Arg> for OscType {
    fn from(arg: Arg) -> Self {
        match arg {
            Arg::Str(s) => Self::String(s),
            Arg::Int(i) => Self::Int(i),
            Arg::Float(f) => Self::Float(f),
            Arg::Long(h) => Self::Long(h),
            Arg::Double(d) => Self::Double(d),
            Arg::Blob(b) => Self::Blob(b),
        }
    }
}

/// **An OSC event as its message**: its `addr` and its `args`
/// ([`Arg::read`]), one that is no argument left out. `None` for an event
/// that names no address.
#[must_use]
pub fn osc_message(keys: &Map<String, Value>) -> Option<(String, Vec<Arg>)> {
    let addr = keys.get("addr").and_then(Value::as_str)?;
    let args = keys.get("args").and_then(Value::as_array);
    let args = args.into_iter().flatten().filter_map(Arg::read).collect();
    Some((addr.to_string(), args))
}

/// A note rendered for a synth: the message that starts it, the one that ends
/// it, and when the second is due after the first, in beats.
#[derive(Debug, Clone, PartialEq)]
pub struct Synth {
    /// `/synth_new instrument node add_action target freq f amp a ...`.
    pub start: Vec<Arg>,
    /// `/node_set node gate 0` when the note releases by its gate, else
    /// `/node_free node`; empty when the note is `held`, so nothing releases
    /// it -- the next note of its voice continues it.
    pub release: Vec<Arg>,
    /// Beats from the start to the release.
    pub sustain: f64,
}

impl Synth {
    /// The render as a door carries it: `{"start": [..], "release": [..],
    /// "sustain": beats}`, each message a list of tagged arguments with the
    /// address first.
    #[must_use]
    pub fn to_json(&self) -> Value {
        let tagged = |args: &[Arg]| Value::from(args.iter().map(Arg::tagged).collect::<Vec<_>>());
        serde_json::json!({
            "start": tagged(&self.start),
            "release": tagged(&self.release),
            "sustain": self.sustain,
        })
    }
}

/// Whether an event releases by closing its gate: it says so (`has_gate`), or
/// it plays the built-in `"default"` instrument, whose envelope frees itself
/// on release. Everything else is freed.
#[must_use]
pub fn releases_by_gate(keys: &Map<String, Value>) -> bool {
    let gated = match keys.get("has_gate") {
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64().is_some_and(|v| v != 0.0),
        _ => false,
    };
    gated || instrument(keys) == "default"
}

fn instrument(keys: &Map<String, Value>) -> &str {
    keys.get("instrument")
        .and_then(Value::as_str)
        .unwrap_or("default")
}

/// **Whether an event names no instrument of its own**: none, or `"default"`,
/// which is what none is read as and what a client writes in every event.
#[must_use]
pub fn plays_default(keys: &Map<String, Value>) -> bool {
    keys.get("instrument")
        .is_none_or(|named| named.is_null() || named == "default")
}

/// Where an event's note plays, from its `instrument` key.
#[derive(Debug, Clone, PartialEq)]
pub enum Destination {
    /// A synth of this def per note -- a name, or nothing (`"default"`).
    Def(String),
    /// A note of this node, a plugin's or a `Voices` node: `{"node": id}`.
    Node(i32),
}

/// The destination an event's `instrument` names.
#[must_use]
pub fn destination(keys: &Map<String, Value>) -> Destination {
    match keys
        .get("instrument")
        .and_then(Value::as_object)
        .and_then(|o| o.get("node"))
        .and_then(Value::as_i64)
        .and_then(|n| i32::try_from(n).ok())
    {
        Some(node) => Destination::Node(node),
        None => Destination::Def(instrument(keys).to_owned()),
    }
}

/// **A note as a node reads it**: the key and the tuning its pitch is, its
/// velocity (its amplitude, as the level keys say), its channel, and the
/// controls it sets on its voice -- every other number the event holds and
/// does not reserve, by name.
#[derive(Debug, Clone, PartialEq)]
pub struct NodeNote {
    pub node: i32,
    /// The nearest key, 0-127.
    pub key: i16,
    /// The rest of the pitch, in semitones from the key.
    pub tuning: f64,
    pub velocity: f64,
    pub channel: i16,
    pub controls: Vec<(String, f64)>,
}

/// Whether key `k` of a note is a control of the def it plays, by a name of
/// the def's own: a number that is not the note's pitch, level, bus or time.
fn own_control(k: &str, v: &Value) -> bool {
    !RESERVED.contains(&k) && !matches!(k, "freq" | "amp" | "out") && v.is_number()
}

/// **`keys` with none of the def's own controls**: what a note given to a
/// hosted plugin says. A plugin's controls are the instance's and never one
/// note's, so a note that carried one would be refused.
pub fn drop_own_controls(keys: &mut Map<String, Value>) {
    keys.retain(|k, v| !own_control(k, v));
}

/// The [`NodeNote`] of a note event whose destination is a node; `None`
/// for anything else.
#[must_use]
pub fn node_note_of(keys: &Map<String, Value>) -> Option<NodeNote> {
    if Type::of(keys) != Type::Note {
        return None;
    }
    let Destination::Node(node) = destination(keys) else {
        return None;
    };
    let midinote = pitch_of(keys).midinote(&scale_of(keys));
    let key = midinote.round().clamp(0.0, 127.0);
    let mut controls: Vec<(String, f64)> = keys
        .iter()
        .filter(|(k, v)| own_control(k, v))
        .filter_map(|(k, v)| v.as_f64().map(|n| (k.clone(), n)))
        .collect();
    controls.sort_by(|a, b| a.0.cmp(&b.0));
    Some(NodeNote {
        node,
        key: key as i16,
        tuning: midinote - key,
        velocity: level_of(keys).amp().clamp(0.0, 1.0),
        channel: number(keys, "channel").map_or(0, |c| c.clamp(0.0, 15.0) as i16),
        controls,
    })
}

/// **A note event as the events of a note on a node**: `/node_event node
/// json` with its note-on (identified as `note_id`), its tuning when the
/// pitch is between keys, and a `control` for each control it sets; and, at
/// its sustain, `/node_event node json` with its note-off. A note that
/// `continues` another (a voice's, as in [`synth`]) joins it --
/// the note-on carries `joins` -- and a `held` one has no note-off. `None`
/// for anything that is not a note on a node.
#[must_use]
pub fn node_note(keys: &Map<String, Value>, note_id: i32) -> Option<Synth> {
    let note = node_note_of(keys)?;
    let mut on = serde_json::json!({
        "kind": "note_on",
        "channel": note.channel,
        "key": note.key,
        "note_id": note_id,
        "velocity": note.velocity,
    });
    if let Some(joins) = number(keys, "continues") {
        on["joins"] = Value::from(joins as i64);
    }
    let mut events = vec![on];
    if note.tuning.abs() > 1e-9 {
        events.push(serde_json::json!({
            "kind": "expression", "expression": "tuning",
            "note_id": note_id, "value": note.tuning,
        }));
    }
    for (name, value) in &note.controls {
        events.push(serde_json::json!({
            "kind": "control", "control": name, "note_id": note_id, "value": value,
        }));
    }
    let message = |events: Value| {
        vec![
            Arg::Str("/node_event".into()),
            Arg::Int(note.node),
            Arg::Str(events.to_string()),
        ]
    };
    let held = matches!(keys.get("held"), Some(Value::Bool(true)));
    let release = if held {
        Vec::new()
    } else {
        message(serde_json::json!({"kind": "note_off", "note_id": note_id}))
    };
    Some(Synth {
        start: message(Value::Array(events)),
        release,
        sustain: sustain_of(keys),
    })
}

/// A note event as the messages that start and end its synth, on node `node`;
/// `None` for anything that is not a note, and for a note on a node
/// ([`node_note`]). The controls are `freq` and `amp`
/// (the ones a synth takes by convention), `out` when stated, then every other
/// number the event holds and does not reserve ([`RESERVED`]), by name.
///
/// **A voice holds one node across its notes** -- sclang's `Pmono` -- by two
/// keys. A note that `continues` a node sets that node's controls
/// (`/node_set continues ...`) instead of starting a synth, so the sound goes
/// on and only what changed moves; and a `held` note does not release, since
/// the next note of its voice continues it. The note that ends the voice is
/// neither held nor, if it continues, anything but a set followed by the
/// release of that node.
#[must_use]
pub fn synth(keys: &Map<String, Value>, node: i32) -> Option<Synth> {
    if Type::of(keys) != Type::Note || matches!(destination(keys), Destination::Node(_)) {
        return None;
    }
    let scale = scale_of(keys);
    let continued = number(keys, "continues").map(|n| n as i32);
    let node = continued.unwrap_or(node);
    let mut start = match continued {
        Some(_) => vec![Arg::Str("/node_set".into()), Arg::Int(node)],
        None => vec![
            Arg::Str("/synth_new".into()),
            Arg::Str(instrument(keys).into()),
            Arg::Int(node),
            Arg::Int(number_or(keys, "add_action", 1.0) as i32),
            Arg::Int(number_or(keys, "target", 0.0) as i32),
        ],
    };
    start.extend([
        Arg::Str("freq".into()),
        Arg::Float(pitch_of(keys).freq(&scale) as f32),
        Arg::Str("amp".into()),
        Arg::Float(level_of(keys).amp() as f32),
    ]);
    if let Some(out) = number(keys, "out") {
        start.push(Arg::Str("out".into()));
        start.push(Arg::Float(out as f32));
    }
    // By name, so the order is the same whichever map the keys came in.
    let mut controls: Vec<(&String, f64)> = keys
        .iter()
        .filter(|(k, v)| own_control(k, v))
        .filter_map(|(k, v)| v.as_f64().map(|n| (k, n)))
        .collect();
    controls.sort_by(|a, b| a.0.cmp(b.0));
    for (name, value) in controls {
        start.push(Arg::Str(name.clone()));
        start.push(Arg::Float(value as f32));
    }
    let held = matches!(keys.get("held"), Some(Value::Bool(true)));
    let release = if held {
        Vec::new()
    } else if releases_by_gate(keys) {
        vec![
            Arg::Str("/node_set".into()),
            Arg::Int(node),
            Arg::Str("gate".into()),
            Arg::Float(0.0),
        ]
    } else {
        vec![Arg::Str("/node_free".into()), Arg::Int(node)]
    };
    Some(Synth {
        start,
        release,
        sustain: sustain_of(keys),
    })
}

/// A MIDI message an event renders to, `at` beats after the event.
#[derive(Debug, Clone, PartialEq)]
pub struct MidiMessage {
    pub at: f64,
    pub bytes: Vec<u8>,
}

fn data7(value: f64) -> u8 {
    value.round().clamp(0.0, 127.0) as u8
}

/// The velocity a MIDI message of this event carries: an explicit `velocity`
/// as it is (0..127, a note-on at 0 being the note-off it is on the wire), else
/// its amplitude's.
fn raw_velocity(keys: &Map<String, Value>) -> u8 {
    match number(keys, "velocity") {
        Some(v) => data7(v),
        None => velocity_of_amp(level_of(keys).amp()) as u8,
    }
}

fn note_number(keys: &Map<String, Value>) -> u8 {
    data7(pitch_of(keys).midinote(&scale_of(keys)))
}

/// An event as the MIDI messages it plays: a note as its note-on and, `sustain`
/// beats later, its note-off; a `midi` event as the one message its `midicmd`
/// names (`note_on`, `note_off`, `cc`, `program`, `bend`, `aftertouch`,
/// `polytouch`, or `raw` with its `bytes`); a rest as nothing. `channel` is the
/// destination's own, used when the event states none. An OSC event is refused:
/// it has no MIDI spelling.
///
/// # Errors
/// An OSC event, or a `midicmd` this does not know.
pub fn midi(keys: &Map<String, Value>, channel: u8) -> Result<Vec<MidiMessage>, String> {
    let ch = number(keys, "channel").map_or(channel, |c| c as u8) & 0x0F;
    let now = |bytes: Vec<u8>| Ok(vec![MidiMessage { at: 0.0, bytes }]);
    match Type::of(keys) {
        Type::Rest => Ok(Vec::new()),
        Type::Osc => Err("an osc event has no MIDI spelling: play it on an OSC destination".into()),
        Type::Note => {
            let note = note_number(keys);
            // A note-on at velocity 0 would be its own note-off.
            let velocity = level_of(keys).velocity() as u8;
            Ok(vec![
                MidiMessage {
                    at: 0.0,
                    bytes: vec![0x90 | ch, note, velocity],
                },
                MidiMessage {
                    at: sustain_of(keys),
                    bytes: vec![0x80 | ch, note, 0],
                },
            ])
        }
        Type::Midi => {
            let value = number_or(keys, "value", 0.0);
            match keys.get("midicmd").and_then(Value::as_str).unwrap_or("") {
                "note_on" => now(vec![0x90 | ch, note_number(keys), raw_velocity(keys)]),
                "note_off" => now(vec![0x80 | ch, note_number(keys), raw_velocity(keys)]),
                "cc" => now(vec![
                    0xB0 | ch,
                    data7(number_or(keys, "cc", 0.0)),
                    data7(value),
                ]),
                "program" => now(vec![0xC0 | ch, data7(number_or(keys, "program", 0.0))]),
                "aftertouch" => now(vec![0xD0 | ch, data7(value)]),
                "polytouch" => now(vec![0xA0 | ch, note_number(keys), data7(value)]),
                "bend" => {
                    let wide = (value.round() + 8192.0).clamp(0.0, 16383.0) as u16;
                    now(vec![0xE0 | ch, (wide & 0x7F) as u8, (wide >> 7) as u8])
                }
                "raw" => now(keys
                    .get("bytes")
                    .and_then(Value::as_array)
                    .map(|b| {
                        b.iter()
                            .filter_map(Value::as_f64)
                            .map(|v| v as u8)
                            .collect()
                    })
                    .unwrap_or_default()),
                other => Err(format!(
                    "no midicmd {other:?}: it is one of note_on, note_off, cc, program, bend, aftertouch, polytouch or raw"
                )),
            }
        }
    }
}

/// A MIDI message's bytes as the `midi` event that plays them back: the
/// channel-voice messages by name (`note_on`, `note_off`, `cc`, `program`,
/// `bend`, `aftertouch`, `polytouch`), and anything else -- a system message,
/// a running-status fragment -- as `raw` with its bytes. [`midi`] renders the
/// event back to the same bytes.
#[must_use]
pub fn from_midi(bytes: &[u8]) -> Map<String, Value> {
    let mut keys = Map::new();
    keys.insert("type".into(), "midi".into());
    let raw = |mut keys: Map<String, Value>| {
        keys.insert("midicmd".into(), "raw".into());
        keys.insert(
            "bytes".into(),
            Value::from(bytes.iter().map(|&b| u64::from(b)).collect::<Vec<_>>()),
        );
        keys
    };
    // The whole of `bytes` is one message, or they are kept as they are.
    let whole = bytes
        .first()
        .and_then(|&status| crate::wire::midi::data_len(status))
        .is_some_and(|len| bytes.len() == 1 + len);
    let Some(message) = whole.then(|| Message::parse(bytes)).flatten() else {
        return raw(keys);
    };
    let f = f64::from;
    let (cmd, fields): (&str, Vec<(&str, f64)>) = match message {
        Message::NoteOn { key, velocity, .. } => (
            "note_on",
            vec![("midinote", f(key)), ("velocity", f(velocity))],
        ),
        Message::NoteOff { key, velocity, .. } => (
            "note_off",
            vec![("midinote", f(key)), ("velocity", f(velocity))],
        ),
        Message::Control {
            controller, value, ..
        } => ("cc", vec![("cc", f(controller)), ("value", f(value))]),
        Message::Program { program, .. } => ("program", vec![("program", f(program))]),
        Message::Pressure { pressure, .. } => ("aftertouch", vec![("value", f(pressure))]),
        Message::PolyPressure { key, pressure, .. } => (
            "polytouch",
            vec![("midinote", f(key)), ("value", f(pressure))],
        ),
        // A bend is written about its centre.
        Message::Bend { value, .. } => ("bend", vec![("value", f64::from(value) - 8192.0)]),
    };
    keys.insert("midicmd".into(), cmd.into());
    keys.insert("channel".into(), f(message.channel()).into());
    for (name, value) in fields {
        keys.insert(name.into(), value.into());
    }
    keys
}

/// MIDI messages in beats as the events they play: a note-on and the note-off
/// that closes it (the earliest one open on that channel and key) become one
/// note -- `midinote`, `velocity`, `sustain`, and `channel` when it is not 0;
/// every other message becomes the `midi` event [`from_midi`] reads. A note
/// still open when the messages end sounds to the last of them, and a note-off
/// with nothing open is dropped. The answer is in the order of the events'
/// beats, a note placed at its note-on.
#[must_use]
pub fn from_midi_messages(messages: &[(f64, Vec<u8>)]) -> Vec<(f64, Map<String, Value>)> {
    let end = messages.iter().map(|(at, _)| *at).fold(0.0, f64::max);
    // (index in `out`, beat) of each open note, per (channel, key), oldest first.
    let mut open: std::collections::HashMap<(u8, u8), std::collections::VecDeque<(usize, f64)>> =
        std::collections::HashMap::new();
    let mut out: Vec<(f64, Map<String, Value>)> = Vec::new();
    // MIDI says how long a note sounds and nothing of how it is written, so it
    // holds no `dur`: a page writes it from what sounds.
    let close = |out: &mut Vec<(f64, Map<String, Value>)>, index: usize, from: f64, to: f64| {
        let length: Value = (to - from).max(0.0).into();
        out[index].1.insert("sustain".into(), length);
    };
    for (at, bytes) in messages {
        let note = if bytes.len() == 3 {
            Message::parse(bytes).map(Message::played)
        } else {
            None
        };
        if let Some(Message::NoteOn {
            channel,
            key,
            velocity,
        }) = note
        {
            let mut keys = Map::new();
            keys.insert("midinote".into(), f64::from(key).into());
            keys.insert("velocity".into(), f64::from(velocity).into());
            if channel != 0 {
                keys.insert("channel".into(), f64::from(channel).into());
            }
            out.push((*at, keys));
            open.entry((channel, key))
                .or_default()
                .push_back((out.len() - 1, *at));
        } else if let Some(Message::NoteOff { channel, key, .. }) = note {
            if let Some((index, from)) = open.get_mut(&(channel, key)).and_then(|q| q.pop_front()) {
                close(&mut out, index, from, *at);
            }
        } else {
            out.push((*at, from_midi(bytes)));
        }
    }
    for queue in open.into_values() {
        for (index, from) in queue {
            close(&mut out, index, from, end);
        }
    }
    // Stable: events at one beat keep the order their messages came in.
    out.sort_by(|a, b| a.0.total_cmp(&b.0));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn keys(value: Value) -> Map<String, Value> {
        value.as_object().cloned().unwrap()
    }

    #[test]
    fn a_note_renders_its_synth_and_release() {
        let e = keys(
            json!({"instrument": "sine", "degree": 0, "amp": 0.3, "cutoff": 800,
                            "dur": 1.0, "legato": 0.5, "tie": true, "velocity": 90}),
        );
        let s = synth(&e, 1000).unwrap();
        assert_eq!(s.start[0], Arg::Str("/synth_new".into()));
        assert_eq!(s.start[2], Arg::Int(1000));
        assert_eq!(
            s.start[5..],
            [
                Arg::Str("freq".into()),
                Arg::Float(261.625_58),
                Arg::Str("amp".into()),
                Arg::Float(0.3),
                Arg::Str("cutoff".into()),
                Arg::Float(800.0),
            ]
        );
        assert_eq!(
            s.release,
            vec![Arg::Str("/node_free".into()), Arg::Int(1000)]
        );
        assert_eq!(s.sustain, 0.5);
        let gated = synth(&keys(json!({"instrument": "default"})), 1).unwrap();
        assert_eq!(gated.release[0], Arg::Str("/node_set".into()));
        assert!(synth(&keys(json!({"type": "rest"})), 1).is_none());
    }

    #[test]
    fn a_voice_holds_one_node_across_its_notes() {
        // the first note starts the synth and holds it: nothing releases it
        let first = synth(
            &keys(json!({"instrument": "lead", "midinote": 60, "held": true})),
            7,
        )
        .unwrap();
        assert_eq!(first.start[0], Arg::Str("/synth_new".into()));
        assert!(first.release.is_empty());
        // the next sets the same node's controls, and still holds it
        let next = synth(
            &keys(json!({"instrument": "lead", "midinote": 62, "continues": 7, "held": true, "cutoff": 900})),
            99,
        )
        .unwrap();
        assert_eq!(
            next.start[..3],
            [
                Arg::Str("/node_set".into()),
                Arg::Int(7),
                Arg::Str("freq".into())
            ]
        );
        assert!(next.start.contains(&Arg::Str("cutoff".into())));
        assert!(next.release.is_empty());
        // the last one sets it and releases it, by the instrument's own gesture
        let last = synth(
            &keys(json!({"instrument": "lead", "midinote": 64, "continues": 7})),
            99,
        )
        .unwrap();
        assert_eq!(last.start[1], Arg::Int(7));
        assert_eq!(
            last.release,
            vec![Arg::Str("/node_free".into()), Arg::Int(7)]
        );
        // and neither key reaches the synth as a control
        assert!(!next.start.contains(&Arg::Str("held".into())));
        assert!(!next.start.contains(&Arg::Str("continues".into())));
    }

    #[test]
    fn an_event_sounds_the_pitch_it_is_written_with_and_the_page_stays_off_the_synth() {
        // an A, written: no sounding pitch stated, so that is what it sounds;
        // where it is written and what value it has are the page's alone
        let written = keys(json!({
            "instrument": "sine", "amp": 0.3,
            "pitches": [{"step": "a", "alter": 0, "octave": 4}],
            "value": [1, 12], "staff": 1, "voice": 1, "cutoff": 800,
        }));
        let s = synth(&written, 1000).unwrap();
        assert_eq!(
            s.start[5..],
            [
                Arg::Str("freq".into()),
                Arg::Float(440.0),
                Arg::Str("amp".into()),
                Arg::Float(0.3),
                Arg::Str("cutoff".into()),
                Arg::Float(800.0),
            ]
        );
        // a sounding pitch stated beside it is the one that sounds: an A
        // written, played a quarter-tone flat
        let both = keys(json!({
            "instrument": "sine", "midinote": 68.5,
            "pitches": [{"step": "a", "octave": 4}],
        }));
        assert_eq!(pitch_of(&both).midinote, Some(68.5));
    }

    #[test]
    fn midi_bytes_round_trip_through_an_event() {
        for bytes in [
            vec![0x91, 60, 100],
            vec![0x91, 60, 0],
            vec![0x82, 64, 10],
            vec![0xB0, 7, 99],
            vec![0xC3, 12],
            vec![0xD0, 55],
            vec![0xA5, 60, 33],
            vec![0xE0, 0x00, 0x40],
            vec![0xE1, 0x7F, 0x7F],
            vec![0xF0, 0x7E, 0x7F, 0xF7],
        ] {
            let event = from_midi(&bytes);
            let back = midi(&event, 0).unwrap();
            assert_eq!(back.len(), 1);
            assert_eq!(back[0].bytes, bytes, "{event:?}");
        }
        assert_eq!(from_midi(&[0xE0, 0x00, 0x40])["value"], 0.0);
    }

    #[test]
    fn a_note_on_a_midi_destination_is_its_on_and_off() {
        let e = keys(json!({"midinote": 64, "amp": 0.5, "dur": 2.0, "legato": 0.5}));
        let msgs = midi(&e, 3).unwrap();
        assert_eq!(msgs[0].bytes, vec![0x93, 64, 64]);
        assert_eq!(
            msgs[1],
            MidiMessage {
                at: 1.0,
                bytes: vec![0x83, 64, 0]
            }
        );
        let on_channel = keys(json!({"midinote": 64, "channel": 9}));
        assert_eq!(midi(&on_channel, 3).unwrap()[0].bytes[0], 0x99);
        assert!(midi(&keys(json!({"type": "osc", "addr": "/x"})), 0).is_err());
        assert!(midi(&keys(json!({"type": "rest"})), 0).unwrap().is_empty());
    }

    #[test]
    fn midi_messages_pair_into_notes() {
        let msgs = vec![
            (0.0, vec![0x90, 60, 100]),
            (0.5, vec![0x91, 64, 90]),
            (1.0, vec![0x90, 60, 0]),
            (1.0, vec![0xB0, 7, 99]),
            (2.0, vec![0x80, 62, 0]),
        ];
        let events = from_midi_messages(&msgs);
        assert_eq!(events.len(), 3, "a stray note-off is dropped");
        assert_eq!(events[0].0, 0.0);
        assert_eq!(events[0].1["midinote"], 60.0);
        assert_eq!(events[0].1["sustain"], 1.0);
        assert_eq!(events[1].1["channel"], 1.0);
        assert_eq!(
            events[1].1["sustain"], 1.5,
            "open at the end: to the last message"
        );
        assert_eq!(events[2].1["midicmd"], "cc");
        // And back: each note renders to the on and off it came from.
        let note = &events[0].1;
        let back = midi(note, 0).unwrap();
        assert_eq!(back[0].bytes, vec![0x90, 60, 100]);
        assert_eq!(
            back[1],
            MidiMessage {
                at: 1.0,
                bytes: vec![0x80, 60, 0]
            }
        );
    }

    #[test]
    fn set_key_keeps_a_map_coherent() {
        let mut e = keys(json!({"freq": 440.0, "midinote": 69, "amp": 0.1}));
        set_key(&mut e, "midinote", json!(72));
        assert!((e["freq"].as_f64().unwrap() - 523.251_130_601_197_3).abs() < 1e-9);
        set_key(&mut e, "velocity", json!(127));
        assert_eq!(e["amp"], 1.0);
        set_key(&mut e, "label", json!("x"));
        assert_eq!(e["label"], "x");
        assert_eq!(e["midinote"], json!(72), "the key written keeps its value");

        let mut by_degree = keys(json!({"degree": 2, "midinote": 64}));
        set_key(&mut by_degree, "scale", json!([0, 2, 3, 5, 7, 8, 10]));
        assert_eq!(by_degree["midinote"], 63.0, "a new scale moves the note");
    }

    #[test]
    fn the_written_pitch_moves_with_the_sounding_one() {
        let c4 = json!([{"step": "c", "alter": 0, "octave": 4}]);
        let mut e = keys(json!({"midinote": 60, "pitches": c4}));
        set_key(&mut e, "midinote", json!(61));
        assert_eq!(
            e["pitches"],
            json!([{"step": "c", "alter": 1, "octave": 4}])
        );
        // spelled by the event's spelling, and from a frequency too
        e.insert("spelling".into(), json!("flat"));
        set_key(&mut e, "freq", json!(311.127));
        assert_eq!(
            e["pitches"],
            json!([{"step": "e", "alter": -1, "octave": 4}])
        );
        // by octaves a note keeps its letter and its forced sign
        let forced = json!([{"step": "d", "alter": -1, "octave": 4, "forced": true}]);
        let mut e = keys(json!({"midinote": 61, "pitches": forced}));
        set_key(&mut e, "midinote", json!(73));
        assert_eq!(
            e["pitches"],
            json!([{"step": "d", "alter": -1, "octave": 5, "forced": true}])
        );
        // a move under a semitone writes nothing new
        set_key(&mut e, "midinote", json!(73.2));
        assert_eq!(e["pitches"][0]["octave"], 5);
        // a note that sounds its written pitch is moved by a sounding key
        let mut e = keys(json!({"pitches": c4}));
        set_key(&mut e, "midinote", json!(64));
        assert_eq!(
            e["pitches"],
            json!([{"step": "e", "alter": 0, "octave": 4}])
        );
    }

    #[test]
    fn writing_the_pitch_moves_what_it_sounds() {
        let mut e = keys(json!({"midinote": 60, "freq": 261.63}));
        set_key(&mut e, "pitches", json!([{"step": "a", "octave": 4}]));
        assert_eq!(e["midinote"], 69.0);
        assert!((e["freq"].as_f64().unwrap() - 440.0).abs() < 1e-9);
        // one that sounds its written pitch gains no sounding key
        let mut e = keys(json!({"dur": 1}));
        set_key(&mut e, "pitches", json!([{"step": "a", "octave": 4}]));
        assert!(!e.contains_key("midinote"));
    }

    #[test]
    fn a_note_on_a_node_is_its_events_there() {
        let k = keys(
            json!({"instrument": {"node": 1001}, "midinote": 60.5, "amp": 0.25,
                            "cutoff": 900, "channel": 2}),
        );
        let note = node_note(&k, 7).unwrap();
        assert!(synth(&k, 5).is_none(), "a note on a node makes no synth");
        assert_eq!(
            note.start[..2],
            [Arg::Str("/node_event".into()), Arg::Int(1001)]
        );
        let Arg::Str(events) = &note.start[2] else {
            panic!()
        };
        let events: Value = serde_json::from_str(events).unwrap();
        assert_eq!(events[0]["kind"], "note_on");
        assert_eq!(events[0]["key"], 61, "the nearest key");
        assert_eq!(events[0]["channel"], 2);
        assert_eq!(events[0]["velocity"], 0.25);
        assert_eq!(events[1]["expression"], "tuning");
        assert!((events[1]["value"].as_f64().unwrap() + 0.5).abs() < 1e-9);
        assert_eq!(events[2]["control"], "cutoff");
        let Arg::Str(off) = &note.release[2] else {
            panic!()
        };
        assert_eq!(
            serde_json::from_str::<Value>(off).unwrap()["kind"],
            "note_off"
        );
        // A voice's: a held note has no note-off, the next one joins it.
        let held = node_note(
            &keys(json!({"instrument": {"node": 1001}, "held": true})),
            8,
        )
        .unwrap();
        assert!(held.release.is_empty());
        let next = node_note(
            &keys(json!({"instrument": {"node": 1001}, "continues": 8})),
            9,
        )
        .unwrap();
        let Arg::Str(events) = &next.start[2] else {
            panic!()
        };
        assert_eq!(
            serde_json::from_str::<Value>(events).unwrap()[0]["joins"],
            8
        );
    }
}
