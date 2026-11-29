//! **The graphs a sequence's notes play in**, when curves shape them.
//!
//! A control acts on a whole channel or on one note, as MIDI 2.0 has it and as
//! a multitrack hangs one automation on a track or on a clip. The two scopes
//! are two graphs, one inside the other:
//!
//! - **A channel** is an instance of [`channel_graph`]: a private control bus
//!   per curve over the channel (a curve of the sequence), each written by a reader
//!   of the curve's table on the transport's position ([`curve_def`]), shared
//!   as the channel is. Its notes are its slots.
//! - **A note** is one of those slots, an instance of [`note_graph`]: the def
//!   the note names, beside the readers of the note's own curves in its own
//!   time ([`local_def`]) on buses of its own, a hold per channel curve it
//!   reads ([`hold_def`]) -- the channel reaches a note from its on to its
//!   off, and after that the note keeps the last value -- and, when either
//!   scope bends it, a node that makes its pitch ([`pitch_def`]). The voice
//!   is marked `ends`, so the slot is freed with it: the readers do not
//!   outlive what they shape.
//!
//! **How the two combine**, one control at a time: a bend is the channel's plus
//! the note's, in semitones, as MIDI 2.0's per-note bend and MPE's master
//! channel add; any other control reads the note's curve when the note has
//! one, else the channel's. A control neither scope names keeps the value the
//! note starts with.
//!
//! A slot's members are fixed by its def, so a channel declares one slot per
//! **shape** of note it holds ([`Shape`]: the def, the controls it is started
//! with, its own curves, the channel's), and the graphs are named by what they
//! hold (`note_name`, `channel_name`) -- the same content is the same def.
//!
//! **Why the core holds it**, though the editing crate alone builds these
//! graphs: the server plays them, and its tests of a lane build the graphs
//! they play from here; the server sits below the editing crate and cannot
//! read it.

use serde_json::{Map, Value, json};

use crate::graphs::mixer::{AT, BUF, CURVE_STEP, OUT_BUS};

/// What every name here begins with.
///
/// **It begins with `tmp_`**, the server's mark of a def it never persists:
/// these are generated from a sequence whenever it plays, and the note and
/// channel graphs are as many as the shapes a session ever had, so a data
/// directory that kept them would grow with every curve added. Whoever sends
/// the graphs gives them back once nothing plays them (`NoteCurves` in the
/// editing crate), under a name scoped to it ([`scoped`]).
pub const PREFIX: &str = "tmp_ev";

/// The control a bend drives: not a control of the voice, but its pitch.
pub const BEND: &str = "bend";

/// The voice's control a bend reaches, through [`pitch_def`].
pub const FREQ: &str = "freq";

/// The voice's control a note is released through, which a note graph always
/// answers: a lane releases a slot by its `gate` port.
pub const GATE: &str = "gate";

/// How long a note curve's reader glides to a new value, in seconds.
///
/// A curve read per block steps once a block, and a lane edited under the play
/// line steps by whatever the edit moved; a voice's control is the user's def
/// and smooths neither, so the reader does -- over about as long as a
/// multitrack strip's controls take.
pub const CURVE_LAG: f32 = 0.01;

/// The name of a note curve's reader.
pub fn curve_name() -> String {
    format!("{PREFIX}.curve")
}

/// **A note curve's reader**: a table read at the transport's position, as a
/// multitrack's automation is (`crate::graphs::mixer::curve_def`), onto the control
/// bus `out` -- **held while the transport is stopped**, and glided over
/// [`CURVE_LAG`].
///
/// A multitrack's readers are frozen with the governed group on a stop. A
/// note's cannot be: its voice goes on sounding its release in the group that
/// follows the transport, and the readers are in its graph beside it. So the
/// hold is here: a stop, and the locate back to the cursor after it, would
/// otherwise move every curve a releasing note reads to the value at the
/// cursor -- a step in its level, a jump in its pitch -- where MIDI holds a
/// channel's last value while nothing plays.
pub fn curve_def() -> Value {
    json!({
        "name": curve_name(),
        "controls": [
            {"name": OUT_BUS, "default": 0.0},
            {"name": BUF, "default": 0.0},
            {"name": AT, "default": 0.0},
            {"name": "step", "default": CURVE_STEP},
        ],
        "ugens": [
            // 0..2: the table at the transport's position, as a multitrack reads it.
            {"kind": "TransportPos", "inputs": [{"control": 2}]},
            {"kind": "Div", "inputs": [{"ugen": 0}, {"control": 3}]},
            {"kind": "BufRd", "inputs": [
                {"control": 1}, {"const": 0.0}, {"ugen": 1}, {"const": 0.0}
            ]},
            // 3..4: passed while the transport rolls, held while it is stopped.
            {"kind": "TransportFade", "rate": "kr", "inputs": []},
            {"kind": "Gate", "rate": "kr", "inputs": [{"ugen": 2}, {"ugen": 3}]},
            // 5..6: glided, onto the bus.
            {"kind": "Lag", "rate": "kr", "inputs": [{"ugen": 4}, {"const": CURVE_LAG}]},
            {"kind": "OutCtl", "inputs": [{"control": 0}, {"ugen": 5}]}
        ]
    })
}

/// The name of the node that makes a note's pitch.
pub fn pitch_name() -> String {
    format!("{PREFIX}.pitch")
}

/// **A note's pitch**, onto the control bus `out`: `base` (the frequency the
/// note is started at) raised by `channel` plus `note` semitones -- the channel's
/// bend and the note's own, each mapped from the bus its reader writes.
pub fn pitch_def() -> Value {
    json!({
        "name": pitch_name(),
        "controls": [
            {"name": OUT_BUS, "default": 0.0},
            {"name": "base", "default": 440.0},
            {"name": "channel", "default": 0.0},
            {"name": "note", "default": 0.0},
        ],
        "ugens": [
            {"kind": "BinaryOpUGen", "op": "add", "rate": "kr",
             "inputs": [{"control": 2}, {"control": 3}]},
            {"kind": "UnaryOpUGen", "op": "midiratio", "rate": "kr",
             "inputs": [{"ugen": 0}]},
            {"kind": "BinaryOpUGen", "op": "mul", "rate": "kr",
             "inputs": [{"control": 1}, {"ugen": 1}]},
            {"kind": "OutCtl", "inputs": [{"control": 0}, {"ugen": 2}]}
        ]
    })
}

/// **What a note's graph is made of**: the def it plays, the controls it is
/// started with (its ports), the controls its own curves drive and the ones
/// the channel's curves drive. [`BEND`] among either is a bend.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Shape {
    pub def: String,
    pub controls: Vec<String>,
    pub own: Vec<String>,
    pub channel: Vec<String>,
}

impl Shape {
    /// Whether either scope bends it, and the note has a frequency to bend.
    pub fn bends(&self) -> bool {
        self.controls.iter().any(|c| c == FREQ)
            && (self.own.iter().any(|c| c == BEND) || self.channel.iter().any(|c| c == BEND))
    }
}

/// The bus a channel's curve over `control` writes.
pub fn channel_bus(control: &str) -> String {
    format!("channel/{control}")
}

/// The bus a note's own curve over `control` writes.
fn note_bus(control: &str) -> String {
    format!("note/{control}")
}

/// The port a note curve's table buffer is handed through: `<control>/buf`,
/// and `<control>/step` beside it.
pub fn curve_port(control: &str, what: &str) -> String {
    format!("{control}/{what}")
}

/// The port of a channel's curve over `control`: `channel/<control>/<what>`.
pub fn channel_port(control: &str, what: &str) -> String {
    format!("channel/{control}/{what}")
}

/// The bus a note keeps a channel's curve over `control` on, held from its
/// release on.
fn held_bus(control: &str) -> String {
    format!("held/{control}")
}

/// The name of a note's own curve's reader.
pub fn local_name() -> String {
    format!("{PREFIX}.local")
}

/// **A note's own curve's reader**: its table read in **the note's own time**,
/// from the sample it started on, onto the control bus `out`.
///
/// A note's curve is its envelope -- it runs from the note's start through its
/// release -- so it follows the note and not the transport: a loop's wrap, a
/// stop or a locate moves the transport and leaves a note that is sounding
/// where it was in its own curve. The table starts where the note does, a
/// sample every `step` frames.
pub fn local_def() -> Value {
    json!({
        "name": local_name(),
        "controls": [
            {"name": OUT_BUS, "default": 0.0},
            {"name": BUF, "default": 0.0},
            {"name": "step", "default": CURVE_STEP},
        ],
        "ugens": [
            // 0..2: frames since the note started, in table samples.
            {"kind": "SampleRate", "rate": "ir", "inputs": []},
            {"kind": "Sweep", "rate": "kr", "inputs": [{"const": 0.0}, {"ugen": 0}]},
            {"kind": "Div", "inputs": [{"ugen": 1}, {"control": 2}]},
            // 3..4: the value there, onto the bus.
            {"kind": "BufRd", "inputs": [
                {"control": 1}, {"const": 0.0}, {"ugen": 2}, {"const": 0.0}
            ]},
            {"kind": "OutCtl", "inputs": [{"control": 0}, {"ugen": 3}]}
        ]
    })
}

/// The name of the node that holds a channel's curve for one note.
pub fn hold_name() -> String {
    format!("{PREFIX}.hold")
}

/// **A channel's curve as one note reads it**: `in` (mapped from the
/// channel's bus) onto `out` while `gate` is open, and held from when it
/// closes -- the note's release.
///
/// A channel's function reaches a note during its span, from its on to its
/// off, and what it does after is not the note's: a loop's wrap or a stop's
/// locate moves the channel's curve, and a note in its release would follow
/// it -- a step in its level, a jump in its pitch. The note's `gate` port
/// closes this with the voice's own gate.
pub fn hold_def() -> Value {
    json!({
        "name": hold_name(),
        "controls": [
            {"name": OUT_BUS, "default": 0.0},
            {"name": "in", "default": 0.0},
            {"name": GATE, "default": 1.0},
        ],
        "ugens": [
            {"kind": "Gate", "rate": "kr", "inputs": [{"control": 1}, {"control": 2}]},
            {"kind": "OutCtl", "inputs": [{"control": 0}, {"ugen": 0}]}
        ]
    })
}

/// A reader of one channel curve's table, onto `bus`.
fn reader(bus: &str) -> Value {
    json!({"def": curve_name(), "controls": {OUT_BUS: bus, "step": CURVE_STEP}})
}

/// The three ports of the channel reader at `member`, named by `port`.
fn reader_ports(surface: &mut Map<String, Value>, member: usize, port: impl Fn(&str) -> String) {
    for control in [BUF, AT, "step"] {
        surface.insert(
            port(control),
            json!([{"member": member, "control": control}]),
        );
    }
}

/// **A note's graph**, as [`Shape`] says: the readers of its own curves in
/// its own time, a hold per channel curve it reads, the pitch node when it is
/// bent, then the voice (`ends`), each of whose controls reads the note's
/// curve, else the channel's as held, else keeps its port's value.
///
/// The voice is listed **last**, after everything that writes what it reads.
/// The group a graph is sorts its members by their buses, control buses
/// included, so the voice runs after its readers whatever the order here --
/// the listing only says it the way it runs.
pub fn note_graph(shape: &Shape) -> Value {
    let mut buses: Vec<Value> = shape
        .channel
        .iter()
        .map(|c| json!({"name": channel_bus(c), "rate": "control", "external": true}))
        .collect();
    let mut members = Vec::new();
    let mut surface = Map::new();
    let mut gates = Vec::new();
    for control in &shape.own {
        buses.push(json!({"name": note_bus(control), "rate": "control"}));
        for what in [BUF, "step"] {
            surface.insert(
                curve_port(control, what),
                json!([{"member": members.len(), "control": what}]),
            );
        }
        members.push(json!({
            "def": local_name(),
            "controls": {OUT_BUS: note_bus(control), "step": CURVE_STEP},
        }));
    }
    let bends = shape.bends();
    let own = |c: &str| shape.own.iter().any(|o| o == c);
    // The channel's curves the note reads -- those it has none of its own
    // for, and a bend, which adds -- each held from the note's release.
    for control in shape
        .channel
        .iter()
        .filter(|c| if *c == BEND { bends } else { !own(c) })
    {
        buses.push(json!({"name": held_bus(control), "rate": "control"}));
        gates.push(json!({"member": members.len(), "control": GATE}));
        members.push(json!({
            "def": hold_name(),
            "controls": {OUT_BUS: held_bus(control)},
            "maps": {"in": channel_bus(control)},
        }));
    }
    let mut maps = Map::new();
    if bends {
        buses.push(json!({"name": "pitch", "rate": "control"}));
        let mut pitch_maps = Map::new();
        if shape.channel.iter().any(|c| c == BEND) {
            pitch_maps.insert("channel".into(), json!(held_bus(BEND)));
        }
        if own(BEND) {
            pitch_maps.insert("note".into(), json!(note_bus(BEND)));
        }
        surface.insert(
            FREQ.into(),
            json!([{"member": members.len(), "control": "base"}]),
        );
        members.push(json!({
            "def": pitch_name(),
            "controls": {OUT_BUS: "pitch"},
            "maps": pitch_maps,
        }));
        maps.insert(FREQ.into(), json!("pitch"));
    }
    for control in shape.channel.iter().filter(|c| *c != BEND && !own(c)) {
        maps.insert(control.clone(), json!(held_bus(control)));
    }
    for control in shape.own.iter().filter(|c| *c != BEND) {
        maps.insert(control.clone(), json!(note_bus(control)));
    }
    let voice = members.len();
    // **The release is a port too.** A note is started with the controls its
    // keys name, and `gate` is seldom one of them -- a def's own default opens
    // it -- yet the lane closes it through the slot's surface, where a port
    // the surface does not have is ignored and the note would hang. It closes
    // the holds with it.
    gates.insert(0, json!({"member": voice, "control": GATE}));
    surface.insert(GATE.into(), Value::Array(gates));
    // **A control a curve drives is not a port.** Setting a mapped control
    // unmaps it, so the value a note starts with -- its `amp`, written by
    // its author -- would take the control back from the curve the moment the
    // slot is made. The curve is what the control is while the note sounds.
    for control in &shape.controls {
        if bends && control == FREQ {
            continue;
        }
        if !maps.contains_key(control) {
            surface.insert(
                control.clone(),
                json!([{"member": voice, "control": control}]),
            );
        }
    }
    members.push(json!({"def": shape.def, "maps": maps, "ends": true}));
    let mut graph = json!({
        "buses": buses,
        "members": members,
        "surface": surface,
    });
    graph["name"] = json!(note_name(&graph));
    graph
}

/// **A channel's graph**: a reader per curve over the channel, onto a bus of
/// its own, and a slot per shape of note -- each a [`note_graph`], handed the
/// channel's buses. The slots are named `note.0`, `note.1`, ... in the order of
/// `notes`.
pub fn channel_graph(controls: &[String], notes: &[Value]) -> Value {
    let buses: Vec<Value> = controls
        .iter()
        .map(|c| json!({"name": channel_bus(c), "rate": "control"}))
        .collect();
    let mut members = Vec::new();
    let mut surface = Map::new();
    for control in controls {
        reader_ports(&mut surface, members.len(), |what| {
            channel_port(control, what)
        });
        members.push(reader(&channel_bus(control)));
    }
    let handed: Map<String, Value> = controls
        .iter()
        .map(|c| (channel_bus(c), json!(channel_bus(c))))
        .collect();
    for (i, note) in notes.iter().enumerate() {
        members.push(json!({
            "def": note["name"],
            "kind": "graph",
            "slot": slot_name(i),
            "controls": handed,
        }));
    }
    let mut graph = json!({
        "buses": buses,
        "members": members,
        "surface": surface,
    });
    graph["name"] = json!(channel_name(&graph));
    graph
}

/// The slot a channel's `i`th shape of note is.
pub fn slot_name(i: usize) -> String {
    format!("note.{i}")
}

/// A note graph's name: what it holds, hashed.
fn note_name(graph: &Value) -> String {
    format!("{PREFIX}.note.{:016x}", fnv(&graph.to_string()))
}

/// A channel graph's name: what it holds, hashed.
fn channel_name(graph: &Value) -> String {
    format!("{PREFIX}.channel.{:016x}", fnv(&graph.to_string()))
}

/// **A note or channel graph's name, scoped to whoever sends it**: the
/// content-hashed name with `scope` after the prefix, so two senders on one
/// server never share a graph one of them may give back while the other still
/// plays it. `scope` is something the server already holds unique for the
/// sender -- the node id of the lane its notes play from. A name that is not
/// one of these is handed back as it is.
pub fn scoped(name: &str, scope: i32) -> String {
    match name
        .strip_prefix(PREFIX)
        .and_then(|rest| rest.strip_prefix('.'))
    {
        Some(rest) => format!("{PREFIX}.{scope}.{rest}"),
        None => name.to_string(),
    }
}

/// FNV-1a over the text: a name that is the same for the same content in every
/// client and every run, which is all a def's name has to be here.
fn fnv(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shape(own: &[&str], channel: &[&str]) -> Shape {
        Shape {
            def: "default".into(),
            controls: vec!["amp".into(), FREQ.into(), "pressure".into()],
            own: own.iter().map(|s| s.to_string()).collect(),
            channel: channel.iter().map(|s| s.to_string()).collect(),
        }
    }

    /// **The voice reads the note's curve, else the channel's as held**, and
    /// comes after everything that writes what it reads; its `gate` closes
    /// the holds with it.
    #[test]
    fn a_note_reads_its_own_curve_before_the_channels() {
        let graph = note_graph(&shape(&["pressure"], &["pressure", "cutoff"]));
        let members = graph["members"].as_array().unwrap();
        let voice = members.last().unwrap();
        assert_eq!(voice["def"], "default");
        assert_eq!(voice["ends"], true);
        assert_eq!(voice["maps"]["pressure"], "note/pressure");
        assert_eq!(voice["maps"]["cutoff"], "held/cutoff");
        assert!(
            graph["surface"]["pressure"].is_null(),
            "a port would unmap the curve"
        );
        assert_eq!(
            members[0]["def"],
            local_name(),
            "its own curve in its own time"
        );
        assert_eq!(members[1]["def"], hold_name(), "the channel's cutoff, held");
        assert_eq!(members[1]["maps"]["in"], "channel/cutoff");
        assert_eq!(
            members.len(),
            3,
            "no hold for a control it has its own curve of"
        );
        assert_eq!(graph["surface"]["pressure/buf"][0]["member"], 0);
        assert_eq!(graph["surface"]["amp"][0]["member"], members.len() - 1);
        let gate: Vec<u64> = graph["surface"][GATE]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["member"].as_u64().unwrap())
            .collect();
        assert_eq!(gate, [2, 1], "the lane releases the voice and the holds");
    }

    /// **A bend is the channel's plus the note's**, made into the voice's
    /// frequency by the pitch node, which the `freq` port starts.
    #[test]
    fn a_bend_in_either_scope_makes_the_pitch() {
        let graph = note_graph(&shape(&[BEND], &[BEND]));
        let members = graph["members"].as_array().unwrap();
        assert_eq!(members[0]["def"], local_name());
        assert_eq!(members[1]["def"], hold_name());
        let pitch = &members[2];
        assert_eq!(pitch["def"], pitch_name());
        assert_eq!(pitch["maps"]["channel"], "held/bend");
        assert_eq!(pitch["maps"]["note"], "note/bend");
        assert_eq!(members[3]["maps"][FREQ], "pitch");
        assert_eq!(graph["surface"][FREQ][0]["member"], 2);
        assert_eq!(graph["surface"][FREQ][0]["control"], "base");
        assert!(!note_graph(&shape(&[], &[]))["surface"][FREQ].is_null());
    }

    /// **A channel reads each of its curves once**, and hands their buses to
    /// every slot; the same content is the same name.
    #[test]
    fn a_channel_shares_its_curves_with_its_slots() {
        let channel = vec![BEND.to_string()];
        let note = note_graph(&shape(
            &[],
            &channel.iter().map(String::as_str).collect::<Vec<_>>(),
        ));
        let graph = channel_graph(&channel, std::slice::from_ref(&note));
        let members = graph["members"].as_array().unwrap();
        assert_eq!(members[0]["controls"][OUT_BUS], "channel/bend");
        assert_eq!(members[1]["slot"], "note.0");
        assert_eq!(members[1]["def"], note["name"]);
        assert_eq!(members[1]["controls"]["channel/bend"], "channel/bend");
        assert!(graph["surface"]["channel/bend/buf"].is_array());
        assert_eq!(graph["name"], channel_graph(&channel, &[note])["name"]);
    }
}
