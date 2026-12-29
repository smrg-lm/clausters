//! **A roll over an event sequence**: what it draws, and what a hand's gesture
//! on it means -- note by note, by id.
//!
//! A roll is a plane of events: time on X, a **domain** on Y. What the domain is
//! -- which key of an event the Y axis reads and writes, on what scale, over
//! what window -- is data ([`YDomain`]), so a roll over MIDI notes and one over
//! frequencies are the same projection and the same intake with a different
//! domain. What a moved note *means* is then one key written with its family's
//! coherence (`clausters_core::events::event::render::set_key`): a note dragged a
//! semitone up in a roll of `midinote`s also moves the `freq` and the `degree`
//! it was written with.
//!
//! # By id, not by order
//!
//! Every note on the wire carries the id its event has in the
//! [`EventSequence`], so an edit is matched to the note it names: removing one
//! note leaves every other note its own data, which the whole-list reading
//! before this ([`crate::events`], matched by order) did not. A note the hand
//! made arrives with id 0 and becomes a new event.
//!
//! # The wire
//!
//! - `notes`: flat quintuples `start dur y velocity channel`, in the view's
//!   units -- an [`Axis`]: the sequence's beats through its tempo map to
//!   seconds, and seconds to the samples the roll counts -- as the roll has
//!   always drawn them, `y` in the domain's key.
//! - `note_ids`: the id of each, in the same order.
//! - A `notes` report comes back as sextuples, `id start dur y velocity channel`,
//!   every note as the hand left it.
//! - `osc`: the OSC markers, `time label` pairs, and its report the same --
//!   matched by label, since a marker is the message it sends.
//! - `curves`: the sequence's automation (CC, bend, pressure, a control, each on
//!   one channel or on every one), flat
//!   `name label min max height` quintuples, a row each under the plane;
//!   `layers`: each note's own curves, flat `name note label min max pitch`
//!   sextuples (`pitch` for a bend, drawn in the plane over its range);
//!   `points`: every curve's break-points, flat `name at value shape curve`,
//!   `at` in view units -- a note's curve measured from the note's start, and
//!   free to run past its off into the release. A curve's name is its id. A
//!   `points` report comes back in the same shape, every curve's points as the
//!   hand left them.
//! - `midi`: the MIDI spec the sequence is written for, as a reader names it
//!   (`MIDI 1.0`, `MPE`, `MIDI 2.0`), or `Seq` for one written for no
//!   spec, in either mode -- the roll shows it beside its ruler.
//! - In the roll's **notation mode** ([`Mode::Notation`]) a note is drawn as
//!   long as it is written (its `dur`), and four lists ride beside `notes`:
//!   `held`, how long each sounds, in view units; `voices`, flat `staff
//!   voice` pairs; `dimmed`, `1` for a note of a voice other than the one
//!   edited, which a press does not take; `labels`, the dynamic each
//!   states, or `""`; `spelled`, how each is written as a reader says it
//!   (its written value, its spelling and its marks); and `marks`, the marks
//!   a page writes on each by name (its articulations, then its breath);
//!   and `tints`, each note's voice, staff or part as the editing says
//!   ([`ColorBy`]). Only the notes of the staves shown are drawn.
//! - In events mode with one channel or one part edited ([`Editing::channel`],
//!   [`Editing::part`]), `dimmed`
//!   rides beside `notes` too: `1` for a note of another channel, drawn
//!   veiled and not taken.
//! - `joins`: which note goes on into which, flat `from into` pairs of
//!   indices into `notes` -- a note's `joins`, which tells the roll its owner
//!   speaks the joins of a line.
//! - `lines`: the pitch a line sounds over time where it says more than its
//!   boxes (a run of joined notes, a note a bend moves), a list of flat `at
//!   value` runs drawn over the boxes ([`Projection::lines`]).
//! - A `split` report is `at id...`: the cursor, in view units, and the
//!   selected notes, which the document cuts there (`EventsIntent::Split`) --
//!   their keys and curves on both halves, as a region is split.
//! - `bars`: where the sequence's bars fall, flat `beat length number`
//!   triples in beats ([`bars`]), each a run of bars of one length from its
//!   beat until the next run; empty where the sequence states no meter, and
//!   the ruler then counts bars of its own, which the plane bars as well.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use clausters_core::events::event::amp_of_velocity;
use clausters_core::events::event::render::{self, Type};
use clausters_core::timing::tempomap::TempoMap;
use clausters_document::events::{
    CurveKind, Event, EventSequence, EventsIntent, Format, amend, channel_of,
};
use clausters_document::multitrack::Automation;
use clausters_document::timebase::Axis as TimeAxis;
use clausters_document::{Beat, Opaque};

use crate::events::{PAIR, label_of};
use crate::intake::{Intake, groups, number, text};

/// What the `notes` widget reports per note, with its id first.
pub const SEXTUPLE: usize = 6;

/// How a domain maps its values onto the axis.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Scale {
    /// Equal steps: semitones, a control's value.
    #[default]
    Linear,
    /// Equal ratios: frequency in Hz.
    Log,
    /// Named rows with no order between them: a drum map.
    Categorical,
}

/// **What the Y axis of a roll is**: the key it reads and writes, the scale it
/// is drawn on, the ruler that labels it, the window it shows, and the height
/// of one step.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct YDomain {
    /// The event key the axis is -- `midinote`, `freq`, any numeric key.
    pub key: String,
    /// How values are laid out.
    #[serde(default)]
    pub scale: Scale,
    /// What labels the axis: `keyboard`, `hz`, `names`, or a caller's word.
    #[serde(default)]
    pub ruler: String,
    /// The lowest value shown.
    pub min: f64,
    /// The highest.
    pub max: f64,
    /// One step: a semitone, a row. What a drag snaps to vertically.
    #[serde(default = "one")]
    pub quantum: f64,
}

fn one() -> f64 {
    1.0
}

impl Default for YDomain {
    fn default() -> Self {
        Self::midi()
    }
}

impl YDomain {
    /// MIDI notes in semitone rows, labelled by a keyboard: the roll's first
    /// domain, and every roll's until it says otherwise.
    pub fn midi() -> Self {
        Self {
            key: "midinote".into(),
            scale: Scale::Linear,
            ruler: "keyboard".into(),
            min: 0.0,
            max: 127.0,
            quantum: 1.0,
        }
    }

    /// Frequency in Hz on a log scale: the same pitch in another coordinate.
    pub fn hz(min: f64, max: f64) -> Self {
        Self {
            key: "freq".into(),
            scale: Scale::Log,
            ruler: "hz".into(),
            min,
            max,
            quantum: 0.0,
        }
    }

    /// Where an event sits on this axis, or `None` for one this roll does not
    /// draw as a note -- a rest, a raw message, an event without the key.
    pub fn value(&self, keys: &Map<String, Value>) -> Option<f64> {
        if Type::of(keys) != Type::Note {
            return None;
        }
        let pitch = || (render::pitch_of(keys), render::scale_of(keys));
        match self.key.as_str() {
            // The pitch family is read through its own resolution, so a note
            // written by degree or in Hz draws where it sounds.
            "midinote" => {
                let (p, s) = pitch();
                Some(p.midinote(&s))
            }
            "freq" => {
                let (p, s) = pitch();
                Some(p.freq(&s))
            }
            key => keys.get(key).and_then(Value::as_f64),
        }
    }
}

/// **Where a beat is on the roll's axis**: through the tempo map to seconds,
/// and seconds times the rate the roll counts in. A tempo that changes along
/// the sequence is what makes this a map and not a factor.
#[derive(Debug, Clone, PartialEq)]
pub struct Axis {
    /// The beat-to-second map.
    pub map: TempoMap,
    /// View units a second: the sample rate the roll's axis reads.
    pub rate: f64,
}

impl Axis {
    /// The axis a sequence is drawn on: its own tempo map (one beat a second
    /// when it states none) at `rate` units a second.
    pub fn of(sequence: &EventSequence, rate: f64) -> Self {
        Self {
            map: sequence
                .tempo_map
                .clone()
                .unwrap_or_else(|| TempoMap::new(1.0)),
            rate: if rate > 0.0 { rate } else { 1.0 },
        }
    }

    /// A constant axis of `units` a beat -- one beat a second, `units` a
    /// second.
    pub fn constant(units: f64) -> Self {
        Self {
            map: TempoMap::new(1.0),
            rate: if units > 0.0 { units } else { 1.0 },
        }
    }

    /// A beat, on the axis.
    pub fn units(&self, beat: f64) -> f64 {
        self.map.secs_at(beat) * self.rate
    }

    /// A place on the axis, as a beat -- settled on the line it was meant
    /// for when it is a grid line read back through seconds
    /// ([`TempoMap::beat_on_sample`]), so a quantized note is written into the
    /// sequence on its beat exactly.
    pub fn beat(&self, units: f64) -> f64 {
        self.map.beat_on_sample(units, self.rate)
    }
}

/// What a roll over a sequence draws.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Projection {
    /// Flat `start dur y velocity channel` quintuples, in view units.
    pub notes: Vec<f64>,
    /// The id of each note, in the same order.
    pub note_ids: Vec<u64>,
    /// The OSC markers: `time label` pairs.
    pub osc: Vec<Value>,
    /// The sequence's automation: `name label min max height` quintuples.
    pub curves: Vec<Value>,
    /// The notes' curves: `name note label min max pitch` sextuples.
    pub layers: Vec<Value>,
    /// Every curve's points: `name at value shape curve` quintuples.
    pub points: Vec<Value>,
    /// The MIDI spec the sequence is written for, as a reader names it
    /// (`MIDI 1.0`, `MPE`, `MIDI 2.0`), or `Seq` for one written for none.
    pub midi: String,
    /// Where its bars fall: `beat length number` triples ([`bars`]).
    pub bars: Vec<f64>,
    /// Which note goes on into which: `from into` pairs of indices into
    /// `notes`.
    pub joins: Vec<usize>,
    /// **The pitch each line sounds over time** where it says more than its
    /// boxes do -- a run of joined notes, or a note a bend moves: flat `at
    /// value` pairs per run, `at` in view units and `value` on the Y axis
    /// (`pitch_lines`).
    pub lines: Vec<Vec<f64>>,
    /// In notation mode, how long each note sounds, in view units.
    pub held: Vec<f64>,
    /// In notation mode, each note's `staff voice`.
    pub voices: Vec<usize>,
    /// `1` for a note the roll does not take ([`Editing::takes`]): in
    /// notation mode one of a voice other than the one edited, in events mode
    /// one of a channel other than the one edited; empty in events mode with
    /// every channel edited.
    pub dimmed: Vec<u8>,
    /// In notation mode, the dynamic each note states, or `""`.
    pub labels: Vec<String>,
    /// In notation mode, how each note is written, as a reader says it: its
    /// written value, its spelling and its marks (`1/8  F#4  stacc`).
    pub spelled: Vec<String>,
    /// In notation mode, **each note's tint**: its voice, its staff or its
    /// part as [`Editing::color_by`] says, counted from 0 -- the first
    /// untinted.
    pub tints: Vec<usize>,
    /// In notation mode, **the marks a page writes on each note**, by name:
    /// its articulations (MEI's), then its breath (`breath`, `caesura`),
    /// space-separated -- what the roll draws over the box ([`marks_of`]).
    pub marks: Vec<String>,
    /// In notation mode, **the section's slurs** whose ends the roll draws:
    /// flat `from to joined` triples, `from` and `to` indices into `notes`
    /// and `joined` `1` for a slur that joins its notes, `0` for one that
    /// attacks them.
    pub slurs: Vec<usize>,
}

/// How far apart two numbers of a roll are drawn alike: a thousandth of a
/// sample, and of a semitone.
const ALIKE: f64 = 1e-3;

/// Whether two rolls draw these numbers alike.
fn alike(a: &[f64], b: &[f64]) -> bool {
    a.len() == b.len()
        && a.iter()
            .zip(b)
            .all(|(a, b)| a == b || (a - b).abs() < ALIKE)
}

impl Projection {
    /// **The lists of a roll that has `self` drawn and is to draw `now`**, by
    /// their names: the ones that differ, and no other.
    ///
    /// Most say something of each note, by its place in the notes. With the
    /// notes others or in another order, every one of those is stated again,
    /// and where a hand left them so (`reordered`) though the notes themselves
    /// are the roll's. The notes and their ids go together: one is read by the
    /// other.
    #[must_use]
    pub fn moved(&self, now: &Projection, reordered: bool) -> Vec<&'static str> {
        let others = self.note_ids != now.note_ids;
        let notes = others || !alike(&self.notes, &now.notes);
        let renamed = others || reordered;
        // a list by the notes' places, and whether either has any of it
        let by_place = [
            (
                "joins",
                self.joins == now.joins,
                self.joins.len() + now.joins.len(),
            ),
            (
                "held",
                alike(&self.held, &now.held),
                self.held.len() + now.held.len(),
            ),
            (
                "voices",
                self.voices == now.voices,
                self.voices.len() + now.voices.len(),
            ),
            (
                "dimmed",
                self.dimmed == now.dimmed,
                self.dimmed.len() + now.dimmed.len(),
            ),
            (
                "labels",
                self.labels == now.labels,
                self.labels.len() + now.labels.len(),
            ),
            (
                "spelled",
                self.spelled == now.spelled,
                self.spelled.len() + now.spelled.len(),
            ),
            (
                "tints",
                self.tints == now.tints,
                self.tints.len() + now.tints.len(),
            ),
            (
                "slurs",
                self.slurs == now.slurs,
                self.slurs.len() + now.slurs.len(),
            ),
            (
                "marks",
                self.marks == now.marks,
                self.marks.len() + now.marks.len(),
            ),
        ];
        let by_place = by_place
            .into_iter()
            .filter(|(_, same, any)| !same || (renamed && *any > 0))
            .map(|(name, ..)| name);
        let lines = self.lines.len() == now.lines.len()
            && self.lines.iter().zip(&now.lines).all(|(a, b)| alike(a, b));
        let others = [
            ("note_ids", !notes),
            ("notes", !notes),
            ("osc", self.osc == now.osc),
            ("curves", self.curves == now.curves),
            ("layers", self.layers == now.layers),
            ("points", self.points == now.points),
            ("midi", self.midi == now.midi),
            ("bars", self.bars == now.bars),
            ("lines", lines),
        ];
        let others = others.into_iter().filter(|(_, same)| !same);
        others.map(|(name, _)| name).chain(by_place).collect()
    }

    /// **The notes as a roll reports them** (a `notes` report's sextuples),
    /// which is what it draws from then on. Whether they are others than it
    /// had, or in another order.
    pub fn drawn_by_hand(&mut self, report: &[Value]) -> bool {
        let was = std::mem::take(&mut self.note_ids);
        self.notes.clear();
        for sextuple in groups(report, SEXTUPLE) {
            self.note_ids.push(number(&sextuple[0]).max(0.0) as u64);
            self.notes.extend(sextuple[1..].iter().map(number));
        }
        was != self.note_ids
    }
}

/// **How a roll edits**: the options of whoever edits, which are the
/// window's and never the sequence's -- the sequence holds none of them, and
/// changing one writes nothing.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Editing {
    /// **One note at a time in a line**: a gesture never leaves two notes of
    /// one line overlapping, and shortens or removes what it covers
    /// ([`monophonic`]). Off, notes overlap as the hand leaves them.
    pub monophonic: bool,
    /// The roll's mode: the events, or the page they are written as.
    pub mode: Mode,
    /// What the roll shows in notation mode: the whole system, a part or a
    /// staff.
    pub scope: Scope,
    /// The voice edited in notation mode, `[staff, voice]`: what a note
    /// drawn is written in, and the one voice a press takes.
    pub voice: [usize; 2],
    /// **The channel edited in events mode**, counted from 0, or every channel
    /// (`None`, the default): what a note drawn or pasted and a channel's
    /// curve added land on, and the one channel a press, a selection and the
    /// velocity lane take ([`Editing::takes`]). Under MPE a member channel
    /// is one note's, so the roll edits the zone whole and chooses none.
    pub channel: Option<u8>,
    /// **The part of the sequence edited**, `[from, to]` in beats, or all of it
    /// (`None`, the default): the window a multitrack's box has over the
    /// sequence, for a roll opened from the box. A note is of the part it
    /// begins in, as it is played by the box it begins in
    /// ([`Editing::reaches`]).
    pub part: Option<[f64; 2]>,
    /// **What a note's tint tells apart in notation mode**: its voice, its
    /// staff or its part.
    pub color_by: ColorBy,
}

/// What a note's tint tells apart, in notation mode.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ColorBy {
    /// The voices of a staff: the first untinted, each other its own.
    #[default]
    Voice,
    /// The staves.
    Staff,
    /// The parts.
    Part,
}

/// **The roll's two modes** (`crates/clausters-document/PLAN.md`, "The
/// notation mode"): the window's choice, over every sequence but one written
/// for MIDI, which has no notation. Going from one to the other changes nothing
/// in the sequence; another format is a conversion into a new sequence
/// (`clausters_document::events::format`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    /// The events as MIDI says them: notes on and off, velocities, channels,
    /// curves, and joins in a sequence for the server (MIDI has none,
    /// `clausters_document::events::articulation`). Nothing of how a page
    /// writes them.
    #[default]
    Events,
    /// A view of the notation: staves and voices, written values, and a
    /// performance derived from what is written.
    Notation,
}

impl Mode {
    /// **The mode a roll over `sequence` opens in**: notation when it is
    /// written as a page, the events for every other.
    #[must_use]
    pub fn of(sequence: &EventSequence) -> Mode {
        if sequence.format() == clausters_document::events::Format::Notation {
            Mode::Notation
        } else {
            Mode::Events
        }
    }
}

/// Why nothing of a page is edited over MIDI, and what gives it.
pub const MIDI_HAS_NO_PAGE: &str =
    "the roll edits MIDI, which has no notation: convert a copy to a sequence";

/// Why nothing of a page is edited out of the notation mode.
pub const MODE_IS_OFF: &str = "turn the notation mode on to edit the page";

/// What a roll says it edits where that is no MIDI.
pub const SEQUENCE: &str = "Seq";

/// What a roll in notation mode shows.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase", tag = "show", content = "index")]
pub enum Scope {
    /// Every staff: the system.
    #[default]
    System,
    /// The staves of one part, by its index.
    Part(usize),
    /// One staff, by its index.
    Staff(usize),
}

impl Editing {
    /// **Whether the roll takes `event`, a note it draws**: one of the part
    /// edited ([`Self::reaches`]), and in notation mode of the voice edited, in
    /// events mode of the channel edited, or of any with none chosen. A note it
    /// does not take is drawn veiled and no gesture reaches it.
    #[must_use]
    pub fn takes(&self, event: &Event) -> bool {
        let keys = event.keys();
        let chosen = match self.mode {
            Mode::Notation => staff_voice(keys) == self.voice,
            Mode::Events => self
                .channel
                // a channel past MIDI's sixteen is read as the last
                .is_none_or(|channel| channel_of(keys).clamp(0, 15) as u8 == channel),
        };
        chosen && self.reaches(event.at.0)
    }

    /// Whether a note that begins at beat `at` is of the part edited: its
    /// first beat is in it and its last is not.
    #[must_use]
    pub fn reaches(&self, at: f64) -> bool {
        // a window is counted in seconds, and comes back a hair off its beat
        const SAME: f64 = 1e-6;
        self.part
            .is_none_or(|[from, to]| at >= from - SAME && at < to - SAME)
    }

    /// **Whether the roll draws and takes a note with these keys**: every
    /// note in events mode; in notation mode, one on a staff the scope shows.
    #[must_use]
    pub fn shows(&self, sequence: &EventSequence, keys: &Map<String, Value>) -> bool {
        if self.mode == Mode::Events {
            return true;
        }
        let staff = staff_voice(keys)[0];
        match self.scope {
            Scope::System => true,
            Scope::Staff(shown) => staff == shown,
            Scope::Part(part) => {
                let parts = sequence.parts_read();
                let first: usize = parts.iter().take(part).map(|p| p.staves.max(1)).sum();
                let staves = parts.get(part).map_or(0, |p| p.staves.max(1));
                (first..first + staves).contains(&staff)
            }
        }
    }
}

/// **The roll's editing tools**: what a plain press on its grid does, by
/// the verb that chooses it and the name the roll's `tool` prop says it
/// with -- the pointer (a click selects, a drag moves or resizes, a drag
/// over empty grid sweeps, a double click there makes a note), the pencil
/// (a press makes a note), the eraser, the scissors (a note cut where it is
/// clicked) and the stretch (the selection scaled in time). The window's,
/// like the snap switch; every tool keeps the modifiers' gestures.
pub const TOOLS: &[(&str, &str)] = &[
    ("tool_select", "select"),
    ("tool_draw", "draw"),
    ("tool_erase", "erase"),
    ("tool_split", "split"),
    ("tool_stretch", "stretch"),
];

/// The tool a verb of [`TOOLS`] chooses, by its name.
#[must_use]
pub fn tool_of_verb(verb: &str) -> Option<&'static str> {
    TOOLS
        .iter()
        .find(|(v, _)| *v == verb)
        .map(|(_, name)| *name)
}

/// The tool named `name`, as [`TOOLS`] spells it, if it is one.
#[must_use]
pub fn tool_named(name: &str) -> Option<&'static str> {
    TOOLS
        .iter()
        .find(|(_, n)| *n == name)
        .map(|(_, name)| *name)
}

/// **The choice of the channel a roll edits in events mode**
/// ([`Editing::channel`]): every channel, or one of the sixteen, as MIDI
/// counts them from 1. The window's, like the voice it edits.
pub const CHANNEL_VERBS: &[&str] = &[
    "channel_all",
    "channel_1",
    "channel_2",
    "channel_3",
    "channel_4",
    "channel_5",
    "channel_6",
    "channel_7",
    "channel_8",
    "channel_9",
    "channel_10",
    "channel_11",
    "channel_12",
    "channel_13",
    "channel_14",
    "channel_15",
    "channel_16",
];

/// **The channel a verb of [`CHANNEL_VERBS`] chooses**, counted from 0, or
/// `Some(None)` for every channel; `None` for a verb that is none of them.
#[must_use]
pub fn channel_chosen(verb: &str) -> Option<Option<u8>> {
    if verb == "channel_all" {
        return Some(None);
    }
    let n: u8 = verb.strip_prefix("channel_")?.parse().ok()?;
    (1..=16).contains(&n).then_some(Some(n - 1))
}

/// **Why a roll in `mode` over `sequence` chooses no channel**, if it does
/// not: a page is edited by its voice, and under MPE a member channel is one
/// note's, so the roll edits the zone whole.
#[must_use]
pub fn channel_refused(sequence: &EventSequence, mode: Mode) -> Option<&'static str> {
    if mode == Mode::Notation {
        return Some("a page is edited a voice at a time: choose the voice");
    }
    if matches!(
        sequence.midi,
        Some(clausters_document::events::MidiSpec::Mpe { .. })
    ) {
        return Some("under MPE a channel is one note's: the roll edits the zone whole");
    }
    None
}

/// The `[staff, voice]` a note says it is written in, `[0, 0]` where it says
/// neither.
#[must_use]
pub fn staff_voice(keys: &Map<String, Value>) -> [usize; 2] {
    let read = |key: &str| {
        keys.get(key)
            .and_then(Value::as_f64)
            .unwrap_or(0.0)
            .max(0.0) as usize
    };
    [read("staff"), read("voice")]
}

/// How tall a sequence curve's row under the plane is drawn.
pub const CURVE_H: f64 = 40.0;

/// **The lanes a roll can show, one at a time**: the notes' velocities, then
/// each of the sequence's curves -- `(name, label)`, a curve's name its id.
/// With one `channel` edited, its curves and those of every channel.
#[must_use]
pub fn lanes(sequence: &EventSequence, channel: Option<u8>) -> Vec<(String, String)> {
    let taken = |curve: &&Automation<Beat>| {
        let on = curve.target.0.get("channel").and_then(Value::as_f64);
        channel.is_none_or(|edited| on.is_none_or(|on| on == f64::from(edited)))
    };
    std::iter::once(("velocity".to_string(), "velocity".to_string()))
        .chain(
            sequence
                .automation
                .iter()
                .filter(taken)
                .map(|curve| (curve.id.0.to_string(), curve_look(curve).0)),
        )
        .collect()
}

/// **What a curve is drawn over**: its label, its value range
/// ([`crate::points::range`]), and whether it is a bend (drawn in the plane
/// when it is a note's). The target says what it moves -- `{"cc": n}`,
/// `{"bend": ...}`, `{"pressure": ...}`, `{"timbre": ...}`, `{"control":
/// name}` -- and a name on the curve wins over the label it gives. A sequence
/// curve's `channel` (the notes' own count, from 0) is the channel it acts on,
/// said after either, and none is every channel.
fn curve_look<T: TimeAxis>(curve: &Automation<T>) -> (String, f64, f64, bool) {
    let target = curve.target.0.as_object();
    let has = |key: &str| target.is_some_and(|t| t.contains_key(key));
    let read = |key: &str| target.and_then(|t| t.get(key)).and_then(Value::as_f64);
    let (label, pitch) = if let Some(cc) = read("cc") {
        (format!("CC {cc}"), false)
    } else if has("bend") {
        ("bend".to_string(), true)
    } else if has("pressure") {
        ("pressure".to_string(), false)
    } else if has("timbre") {
        ("timbre".to_string(), false)
    } else {
        let name = target
            .and_then(|t| t.get("control"))
            .and_then(Value::as_str)
            .unwrap_or("curve");
        (name.to_string(), false)
    };
    // The range is the parameter's, read by the one rule every curve's view
    // reads it by.
    let (min, max) = crate::points::range(&curve.target.0);
    // A curve's channel is part of what it is on, as in MIDI, and shown the
    // way MIDI shows a channel: counted from 1.
    let label = curve.name.clone().unwrap_or(label);
    let label = match read("channel") {
        Some(channel) => format!("{label} ch {}", channel + 1.0),
        None => label,
    };
    (label, min, max, pitch)
}

/// A point as the wire carries it, `at` already in view units.
fn point_values<T: TimeAxis>(
    name: &str,
    at: f64,
    point: &clausters_document::Point<T>,
) -> [Value; 5] {
    let [at, value, shape, curve] = crate::points::quad(at, point);
    [
        json!(name),
        json!(at),
        json!(value),
        json!(shape),
        json!(curve),
    ]
}

/// **A note as the roll draws it**, `start dur y velocity channel`: at `y`, as
/// long as `length` beats.
fn row_of(sequence: &EventSequence, event: &Event, y: f64, length: f64, axis: &Axis) -> [f64; 5] {
    let keys = event.keys();
    let start = axis.units(event.at.0);
    [
        start,
        axis.units(event.at.0 + length) - start,
        y,
        sequence.velocity_of(keys),
        keys.get("channel").and_then(Value::as_f64).unwrap_or(0.0),
    ]
}

/// **What a roll draws of a sequence**: every event the domain places, as a
/// note, and every raw message as a marker.
pub fn project(
    sequence: &EventSequence,
    domain: &YDomain,
    axis: &Axis,
    editing: &Editing,
) -> Projection {
    let notation = editing.mode == Mode::Notation;
    // the staves of each part, for a tint by part
    let mut first = 0;
    let part_of: Vec<std::ops::Range<usize>> = if notation {
        sequence
            .parts_read()
            .iter()
            .map(|part| {
                let staves = first..first + part.staves.max(1);
                first = staves.end;
                staves
            })
            .collect()
    } else {
        Vec::new()
    };
    // each note that goes on from another, and which
    let mut goes_on: Vec<(usize, u64)> = Vec::new();
    let mut out = Projection {
        // what the roll edits: the MIDI the notes are written for, or a
        // sequence, which says more than any
        midi: match sequence.format() {
            Format::Midi(spec) => spec.label().to_string(),
            Format::Notation | Format::Events => SEQUENCE.to_string(),
        },
        bars: bars(sequence),
        ..Projection::default()
    };
    for event in &sequence.events {
        let keys = event.keys();
        if let Some(label) = label_of(&event.data.0) {
            out.osc.push(json!(axis.units(event.at.0)));
            out.osc.push(json!(label));
            continue;
        }
        let Some(y) = domain.value(keys) else {
            continue;
        };
        if !editing.shows(sequence, keys) {
            continue;
        }
        let sounding = render::sustain_of(keys).max(0.0);
        // in notation mode a note is as long as it is written, with what it
        // sounds inside it
        let length = if notation {
            keys.get("dur")
                .and_then(Value::as_f64)
                .unwrap_or(sounding)
                .max(0.0)
        } else {
            sounding
        };
        let row = row_of(sequence, event, y, length, axis);
        let start = row[0];
        if notation {
            out.held
                .push(axis.units(event.at.0 + sounding.min(length)) - start);
            let [staff, voice] = staff_voice(keys);
            out.voices.extend([staff, voice]);
            out.labels.push(
                keys.get("dynamic")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string(),
            );
            out.spelled.push(spelled(keys));
            out.marks.push(marks_of(keys));
            out.tints.push(match editing.color_by {
                ColorBy::Voice => voice,
                ColorBy::Staff => staff,
                ColorBy::Part => part_of
                    .iter()
                    .position(|staves| staves.contains(&staff))
                    .unwrap_or(0),
            });
        }
        if notation || editing.channel.is_some() || editing.part.is_some() {
            out.dimmed.push(u8::from(!editing.takes(event)));
        }
        if let Some(from) = keys.get("joins").and_then(Value::as_u64) {
            goes_on.push((out.note_ids.len(), from));
        }
        out.notes.extend(row);
        out.note_ids.push(event.id);
        for curve in &event.automation {
            let name = curve.id.0.to_string();
            let (label, min, max, pitch) = curve_look(curve);
            out.layers.extend([
                json!(name),
                json!(event.id),
                json!(label),
                json!(min),
                json!(max),
                json!(pitch),
            ]);
            for point in &curve.points {
                let at = axis.units(event.at.0 + point.at.0) - start;
                out.points.extend(point_values(&name, at, point));
            }
        }
    }
    // what goes on into what, by where each is drawn
    let spanners = if notation {
        clausters_document::events::articulation::slurs(sequence)
    } else {
        Vec::new()
    };
    if !goes_on.is_empty() || !spanners.is_empty() {
        let at: HashMap<u64, usize> = out
            .note_ids
            .iter()
            .enumerate()
            .map(|(i, id)| (*id, i))
            .collect();
        for (into, from) in goes_on {
            if let Some(from) = at.get(&from) {
                out.joins.extend([*from, into]);
            }
        }
        for (from, to, joined) in spanners {
            if let (Some(from), Some(to)) = (at.get(&from), at.get(&to)) {
                out.slurs.extend([*from, *to, usize::from(joined)]);
            }
        }
    }
    out.lines = pitch_lines(sequence, domain, axis, &out.note_ids);
    for curve in &sequence.automation {
        let name = curve.id.0.to_string();
        let (label, min, max, _) = curve_look(curve);
        out.curves.extend([
            json!(name),
            json!(label),
            json!(min),
            json!(max),
            json!(CURVE_H),
        ]);
        for point in &curve.points {
            out.points
                .extend(point_values(&name, axis.units(point.at.0), point));
        }
    }
    out
}

pub use clausters_document::events::counted::bars;

/// Whether two values on the axis are the same, as a roll that holds them as
/// `f32` hands them back.
fn same(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-4 * a.abs().max(1.0)
}

/// **What a gesture on a roll means**, in the sequence's vocabulary: one edit
/// that names the events it changed by id, under the gesture's label, however
/// many the report says beside them.
///
/// `tag` is the strip the hand touched (`notes` or `osc`), `values` its report,
/// `axis` where the roll drew the beats, `editing` how the roll edits. The
/// strip the hand did not touch is carried through untouched.
///
/// `cut` with the ids of the selected notes takes them away, and `paste` with
/// a position and the clipboard's document writes its notes there
/// ([`copies`]).
///
/// `join` and `unjoin` with the ids of the selected notes are the roll's own
/// two verbs over a line (`Join`, `Unjoin`).
pub fn intake(
    sequence: &EventSequence,
    tag: &str,
    values: &[Value],
    axis: &Axis,
    domain: &YDomain,
    editing: &Editing,
) -> Intake {
    if tag == "points" {
        return curves(sequence, values, axis);
    }
    if matches!(tag, "join" | "unjoin") {
        let ids: Vec<u64> = values.iter().map(|v| number(v).max(0.0) as u64).collect();
        if ids.is_empty() {
            return Intake::refused("nothing is selected");
        }
        let (intent, label) = if tag == "join" {
            (EventsIntent::Join { ids }, "join")
        } else {
            (EventsIntent::Unjoin { ids }, "unjoin")
        };
        return Intake::edit(serde_json::to_value(&intent).unwrap_or(Value::Null), label);
    }
    if tag == "split" {
        // the cut, on the view's axis, and the notes it is asked of
        let Some((at, ids)) = values.split_first() else {
            return Intake::refused("nothing is selected");
        };
        let ids: Vec<u64> = ids.iter().map(|v| number(v).max(0.0) as u64).collect();
        if ids.is_empty() {
            return Intake::refused("nothing is selected");
        }
        let at = Beat(axis.beat(number(at).max(0.0)));
        let intent = EventsIntent::Split { ids, at };
        return Intake::edit(
            serde_json::to_value(&intent).unwrap_or(Value::Null),
            "split",
        );
    }
    if tag == "cut" {
        let ids = copies::ids(values);
        if ids.is_empty() {
            return Intake::refused("nothing is selected");
        }
        let intent = EventsIntent::WriteEvents {
            events: Vec::new(),
            without: ids,
        };
        return Intake::edit(serde_json::to_value(&intent).unwrap_or(Value::Null), "cut");
    }
    if tag == "paste" {
        return copies::paste(sequence, values, axis, domain, editing);
    }
    if TRANSPOSITIONS.contains(&tag) {
        return transpose(sequence, tag, values, domain, editing);
    }
    if lanes::CURVE_VERBS.contains(&tag) {
        return lanes::intake(sequence, tag, values, editing);
    }
    if editing.mode == Mode::Notation {
        return notation_intake(sequence, tag, values, axis, domain, editing);
    }
    if notation::ARTICULATIONS.contains(&tag) {
        return Intake::refused(match sequence.format() {
            Format::Midi(_) => MIDI_HAS_NO_PAGE,
            Format::Notation | Format::Events => MODE_IS_OFF,
        });
    }
    let intent = match tag {
        "notes" => notes(sequence, values, axis, domain, editing),
        "osc" => match markers(sequence, values, axis) {
            Some(intent) => intent,
            None => {
                return Intake::refused(
                    "a marker is the message it sends, and a roll cannot say which: \
                     add it to the timeline with its address, then drag it here",
                );
            }
        },
        _ => return Intake::nothing(),
    };
    let label = if tag == "notes" {
        named(sequence, &intent)
    } else {
        "edit the markers"
    };
    Intake::edit(serde_json::to_value(&intent).unwrap_or(Value::Null), label)
}

/// **What an undo menu calls `intent` over `sequence`**, an edit of its notes:
/// notes more, notes fewer, or what the first note it changes has of new.
pub(crate) fn named(sequence: &EventSequence, intent: &EventsIntent) -> &'static str {
    const ANY: &str = "edit the notes";
    let (events, fewer) = match intent {
        EventsIntent::WriteEvents { events, without } => (events, without.len()),
        EventsIntent::SetEvents { events } => {
            let now: HashSet<u64> = events.iter().map(|event| event.id).collect();
            let gone = |event: &&Event| !now.contains(&event.id);
            (events, sequence.events.iter().filter(gone).count())
        }
        _ => return ANY,
    };
    let held: HashMap<u64, &Event> = sequence.events.iter().map(|e| (e.id, e)).collect();
    let more = events.iter().filter(|e| !held.contains_key(&e.id)).count();
    match (more, fewer) {
        (0, 0) => {}
        (1, 0) => return "add a note",
        (_, 0) => return "add notes",
        (0, 1) => return "delete a note",
        (0, _) => return "delete notes",
        _ => return ANY,
    }
    let Some((now, was)) = events
        .iter()
        .filter_map(|event| Some((event, *held.get(&event.id)?)))
        .find(|(now, was)| now != was)
    else {
        return ANY;
    };
    let differs = |keys: &[&str]| {
        keys.iter()
            .any(|k| now.data.0.get(*k) != was.data.0.get(*k))
    };
    if now.at != was.at || differs(&["midinote", "freq", "pitches"]) {
        "move the notes"
    } else if differs(&["velocity", "amp"]) {
        "set the notes' velocity"
    } else if differs(&["sustain", "value"]) {
        "resize the notes"
    } else {
        ANY
    }
}

/// **The edit that leaves the sequence with the events `after`**, naming the
/// ones that are others: what is made of a whole list and changes some.
fn written(sequence: &EventSequence, after: Vec<Event>) -> EventsIntent {
    let held: HashMap<u64, &Event> = sequence.events.iter().map(|e| (e.id, e)).collect();
    let kept: HashSet<u64> = after.iter().map(|e| e.id).collect();
    EventsIntent::WriteEvents {
        events: after
            .into_iter()
            .filter(|e| held.get(&e.id) != Some(&e))
            .collect(),
        without: held
            .keys()
            .copied()
            .filter(|id| !kept.contains(id))
            .collect(),
    }
}

/// **How a note is written, as a reader says it**: its written value as a
/// fraction of a whole note, its pitches spelled (a letter, its sign, its
/// octave) and its marks, each where it has one.
/// **The marks a page writes on a note, by name**: its articulations, in
/// the order it states them, then its breath -- space-separated, empty for
/// none.
#[must_use]
pub fn marks_of(keys: &Map<String, Value>) -> String {
    let mut names: Vec<&str> = keys
        .get("articulations")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    if let Some(breath) = keys.get("breath").and_then(Value::as_str) {
        names.push(breath);
    }
    names.join(" ")
}

fn spelled(keys: &Map<String, Value>) -> String {
    let mut parts = Vec::new();
    if let Some([n, d]) = keys
        .get("value")
        .and_then(Value::as_array)
        .and_then(|v| Some([v.first()?.as_i64()?, v.get(1)?.as_i64()?]))
    {
        parts.push(format!("{n}/{d}"));
    }
    let pitches: Vec<String> = keys
        .get("pitches")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|p| {
            let step = p.get("step")?.as_str()?.to_uppercase();
            let alter = p.get("alter").and_then(Value::as_f64).unwrap_or(0.0) as i64;
            let sign = match alter {
                2 => "##",
                1 => "#",
                -1 => "b",
                -2 => "bb",
                _ => "",
            };
            Some(format!("{step}{sign}{}", p.get("octave")?.as_i64()?))
        })
        .collect();
    if !pitches.is_empty() {
        parts.push(pitches.join(" "));
    }
    let marks: Vec<&str> = keys
        .get("articulations")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    if !marks.is_empty() {
        parts.push(marks.join(" "));
    }
    parts.join("  ")
}

/// **The roll's selections by data**: every note the roll takes that shares
/// a pitch, a channel, a voice or a staff with one of the selected notes.
pub const SELECTIONS: &[&str] = &[
    "select_pitch",
    "select_channel",
    "select_voice",
    "select_staff",
];

/// **The notes a selection by data marks** (see [`SELECTIONS`]): of every
/// note the roll takes -- drawn, and in notation mode of the voice edited --
/// those that share with a note of `ids` its pitch (as a MIDI number), its
/// channel, its staff and voice, or its staff, by `tag`. Empty for a tag
/// that is none of them or no note of `ids`.
#[must_use]
pub fn select_like(
    sequence: &EventSequence,
    tag: &str,
    ids: &[u64],
    domain: &YDomain,
    editing: &Editing,
) -> Vec<u64> {
    let what = |keys: &Map<String, Value>| -> Option<Vec<i64>> {
        let [staff, voice] = staff_voice(keys);
        Some(match tag {
            "select_pitch" => {
                vec![
                    render::pitch_of(keys)
                        .midinote(&render::scale_of(keys))
                        .round() as i64,
                ]
            }
            "select_channel" => {
                vec![keys.get("channel").and_then(Value::as_f64).unwrap_or(0.0) as i64]
            }
            "select_voice" => vec![staff as i64, voice as i64],
            "select_staff" => vec![staff as i64],
            _ => return None,
        })
    };
    let taken = |event: &Event| {
        let keys = event.keys();
        domain.value(keys).is_some()
            && label_of(&event.data.0).is_none()
            && editing.shows(sequence, keys)
            && editing.takes(event)
    };
    let wanted: Vec<Vec<i64>> = ids
        .iter()
        .filter_map(|id| sequence.get(*id))
        .filter(|event| taken(event))
        .filter_map(|event| what(event.keys()))
        .collect();
    if wanted.is_empty() {
        return Vec::new();
    }
    sequence
        .events
        .iter()
        .filter(|event| taken(event))
        .filter(|event| what(event.keys()).is_some_and(|w| wanted.contains(&w)))
        .map(|event| event.id)
        .collect()
}

/// **The roll's transpositions**, over the selected notes or, with none
/// selected, every note the roll would take: up or down a semitone in MIDI
/// mode and a step of the key in notation mode, and an octave in both.
pub const TRANSPOSITIONS: &[&str] = &["step_up", "step_down", "octave_up", "octave_down"];

/// **A transposition** (see [`TRANSPOSITIONS`]): `values` are the ids of the
/// notes, none for every note drawn -- in notation mode, of the voice
/// edited. A semitone or an octave moves what a note sounds, and its written
/// `pitches` follow by its family's coherence; a step of the key moves what
/// it is written as, to the next letter with the sign the key writes on it
/// (`clausters_core::events::event::notation::stepped_in`), and what it sounds
/// follows. One edit.
fn transpose(
    sequence: &EventSequence,
    tag: &str,
    values: &[Value],
    domain: &YDomain,
    editing: &Editing,
) -> Intake {
    use clausters_core::events::event::notation::{stepped_in, written_in};

    let ids: HashSet<u64> = values.iter().map(|v| number(v).max(0.0) as u64).collect();
    let sign = if tag.ends_with("_up") { 1 } else { -1 };
    let octave = tag.starts_with("octave");
    let written = editing.mode == Mode::Notation;
    let events: Vec<Event> = sequence
        .events
        .iter()
        .filter_map(|event| {
            let mut keys = event.keys().clone();
            let taken = if ids.is_empty() {
                domain.value(&keys).is_some()
                    && label_of(&event.data.0).is_none()
                    && editing.shows(sequence, &keys)
                    && editing.takes(event)
            } else {
                ids.contains(&event.id) && Type::of(&keys) == Type::Note
            };
            if !taken {
                return None;
            }
            let midi = render::pitch_of(&keys).midinote(&render::scale_of(&keys));
            // the key where the note is
            let fifths = sequence.fifths_at(event.at.0);
            if octave || !written {
                let by = if octave { 12.0 } else { 1.0 };
                let to = json!(midi.round() + sign as f64 * by);
                sequence.set_key_at(&mut keys, event.at.0, "midinote", to);
            } else {
                let pitches = (keys.get("pitches").cloned())
                    .unwrap_or_else(|| json!([written_in(midi.round() as i32, fifths)]));
                render::set_key(&mut keys, "pitches", stepped_in(&pitches, sign, fifths));
            }
            Some(Event {
                data: Opaque(Value::Object(keys)),
                ..event.clone()
            })
        })
        .collect();
    if events.is_empty() {
        return Intake::refused("there is no note to transpose");
    }
    let intent = EventsIntent::WriteEvents {
        events,
        without: Vec::new(),
    };
    Intake::edit(
        serde_json::to_value(&intent).unwrap_or(Value::Null),
        tag.replace('_', " "),
    )
}

/// Why a build with no notation layer edits no page.
#[cfg(not(feature = "notation"))]
const NO_NOTATION: &str =
    "the roll's notation mode needs the notation layer, which this build leaves out";

/// **A gesture of the roll in notation mode**, read by the rules of notation
/// (`notation`), or refused where the build has no notation layer.
fn notation_intake(
    sequence: &EventSequence,
    tag: &str,
    values: &[Value],
    axis: &Axis,
    domain: &YDomain,
    editing: &Editing,
) -> Intake {
    #[cfg(feature = "notation")]
    {
        notation::intake(sequence, tag, values, axis, domain, editing)
    }
    #[cfg(not(feature = "notation"))]
    {
        let _ = (sequence, tag, values, axis, domain, editing);
        Intake::refused(NO_NOTATION)
    }
}

/// [`notation_intake`], of notes of a page pasted on this one.
fn notation_paste(sequence: &EventSequence, events: Vec<Event>, editing: &Editing) -> Intake {
    #[cfg(feature = "notation")]
    {
        notation::paste(sequence, events, editing)
    }
    #[cfg(not(feature = "notation"))]
    {
        let _ = (sequence, events, editing);
        Intake::refused(NO_NOTATION)
    }
}

/// **What a `notes` gesture changed**: each reported note that is not as the
/// roll draws it, written onto the event its id names -- only the keys the roll
/// changed, each with its family's coherence -- a note with no id as a new
/// event, and a note that is no longer reported removed. A note the hand left
/// as it was drawn is not named, so it keeps the beat and the keys it has and
/// not the ones its place on the axis reads back as.
///
/// **An edit in events mode drops the notation keys it contradicts**: a new
/// length drops the written `value`, a new velocity the `dynamic`, a new
/// channel the `staff` and `voice`, so the page reads the performance there
/// and keeps the rest as written.
///
/// **A level is written in the key the note states it by**: a velocity where it
/// has one or the sequence is MIDI, else its amplitude.
fn notes(
    sequence: &EventSequence,
    values: &[Value],
    axis: &Axis,
    domain: &YDomain,
    editing: &Editing,
) -> EventsIntent {
    let mut drawn: HashMap<u64, &Event> = sequence
        .events
        .iter()
        .filter(|event| {
            label_of(&event.data.0).is_none()
                && domain.value(event.keys()).is_some()
                && editing.shows(sequence, event.keys())
        })
        .map(|event| (event.id, event))
        .collect();
    let in_midi = matches!(sequence.format(), Format::Midi(_));
    // a note made is said as the ones beside it: among notes of a pattern,
    // which state an amplitude and no velocity, it states one too
    let mut levels = (sequence.events.iter())
        .map(Event::keys)
        .filter(|keys| Type::of(keys) == Type::Note)
        .map(|keys| keys.contains_key("velocity"))
        .peekable();
    let in_amplitudes = !in_midi && levels.peek().is_some() && !levels.any(|struck| struck);
    let mut out: Vec<Event> = Vec::new();
    // a note the report says twice is that one and another like it
    let mut said: HashMap<u64, &Event> = HashMap::new();
    for sextuple in groups(values, SEXTUPLE) {
        let id = number(&sextuple[0]).max(0.0) as u64;
        let first = drawn.remove(&id);
        let held = first.or_else(|| said.get(&id).copied());
        let was = held.map(|e| {
            let y = domain.value(e.keys()).unwrap_or(0.0);
            row_of(sequence, e, y, e.sustain().max(0.0), axis)
        });
        let stays = |i: usize| was.is_some_and(|row| reported_as(&sextuple[i + 1], row[i]));
        if let Some(event) = first {
            said.insert(id, event);
            if (0..5).all(stays) {
                continue;
            }
        }
        let start = number(&sextuple[1]);
        let at = match held {
            Some(event) if stays(0) => event.at.0,
            _ => axis.beat(start),
        };
        let length = axis.beat(start + number(&sextuple[2])) - at;
        let y = number(&sextuple[3]);
        let velocity = number(&sextuple[4]).round();
        // a note made lands on the channel edited
        let channel = match (held, editing.channel) {
            (None, Some(edited)) => f64::from(edited),
            _ => number(&sextuple[5]).round(),
        };
        let event = match held {
            Some(was) => {
                let mut keys = was.keys().clone();
                if domain.value(&keys).is_none_or(|v| !same(v, y)) {
                    sequence.set_key_at(&mut keys, at, &domain.key, json!(y));
                }
                if !same(render::sustain_of(&keys), length) {
                    // what it sounds, and not what is written: a `dur` is a
                    // pattern's or a page's to state, and MIDI holds none
                    sequence.sound_for(&mut keys, length);
                }
                if sequence.velocity_of(&keys) != velocity {
                    if in_midi || keys.contains_key("velocity") {
                        // The velocity joins the keys the event holds, so the
                        // level family keeps the amplitude in step with it.
                        keys.entry("velocity").or_insert(json!(velocity));
                        render::set_key(&mut keys, "velocity", json!(velocity));
                    } else {
                        // a note that states an amplitude goes on stating one:
                        // a page reads the two on scales of their own, and one
                        // made louder would be read as softer
                        keys.entry("amp").or_insert(json!(0.0));
                        render::set_key(&mut keys, "amp", json!(amp_of_velocity(velocity)));
                    }
                    keys.remove("dynamic");
                }
                let held_channel = keys.get("channel").and_then(Value::as_f64).unwrap_or(0.0);
                if held_channel != channel {
                    if channel == 0.0 {
                        keys.remove("channel");
                    } else {
                        keys.insert("channel".into(), json!(channel));
                    }
                    keys.remove("staff");
                    keys.remove("voice");
                }
                let mut event = Event {
                    at: Beat(at),
                    data: Opaque(Value::Object(keys)),
                    ..was.clone()
                };
                if first.is_none() {
                    event.id = 0;
                }
                event
            }
            None => {
                let mut keys = Map::new();
                keys.insert(domain.key.clone(), json!(y));
                // nobody wrote a length: it holds what it sounds
                keys.insert("sustain".into(), json!(length));
                if !in_amplitudes {
                    keys.insert("velocity".into(), json!(velocity));
                }
                // a velocity is whole, so one that copies a note is as loud as
                // the note and not as the velocity it is shown at
                let copied = (sequence.events.iter())
                    .map(Event::keys)
                    .filter(|_| in_amplitudes)
                    .find(|keys| {
                        Type::of(keys) == Type::Note && sequence.velocity_of(keys) == velocity
                    })
                    .map(|keys| render::level_of(keys).amp());
                let amp = copied.unwrap_or_else(|| amp_of_velocity(velocity));
                keys.insert("amp".into(), json!(amp));
                if channel != 0.0 {
                    keys.insert("channel".into(), json!(channel));
                }
                Event::new(at, Value::Object(keys))
            }
        };
        out.push(event);
    }
    let mut without: Vec<u64> = drawn.into_keys().collect();
    without.sort_unstable();
    if !editing.monophonic {
        return EventsIntent::WriteEvents {
            events: out,
            without,
        };
    }
    // the line is read whole, and what the edit covers of it is the edit's too
    let mut changed: HashMap<u64, Event> = HashMap::new();
    let mut made = Vec::new();
    for event in out {
        if event.id == 0 {
            made.push(event);
        } else {
            changed.insert(event.id, event);
        }
    }
    let gone: HashSet<u64> = without.iter().copied().collect();
    let mut after: Vec<Event> = sequence
        .events
        .iter()
        .filter(|event| !gone.contains(&event.id))
        .map(|event| changed.remove(&event.id).unwrap_or_else(|| event.clone()))
        .chain(made)
        .collect();
    monophonic(sequence, &mut after, false, editing);
    written(sequence, after)
}

/// Whether `reported` is the value `drawn` as a roll hands it back, which may
/// carry it as an `f32`.
fn reported_as(reported: &Value, drawn: f64) -> bool {
    let reported = number(reported);
    reported == drawn || reported == f64::from(drawn as f32)
}

/// **The pitch lines a roll draws over its boxes**: the document's runs
/// ([`clausters_document::events::sounding::pitch_runs`]) of the notes drawn,
/// those that join two notes or bend, as flat `at value` pairs -- `at` in view
/// units, `value` on the domain's axis, hertz on a roll in hertz. A domain
/// that is not a pitch draws none.
fn pitch_lines(
    sequence: &EventSequence,
    domain: &YDomain,
    axis: &Axis,
    drawn: &[u64],
) -> Vec<Vec<f64>> {
    let value = |midi: f64| match domain.key.as_str() {
        "midinote" => Some(midi),
        "freq" => Some(clausters_core::analysis::scale::midi_to_hz(midi)),
        _ => None,
    };
    // a run is one note at one pitch where nothing joins and nothing bends
    let bends = |curve: &Automation<Beat>| {
        CurveKind::of(&curve.target.0) == CurveKind::Bend && !curve.points.is_empty()
    };
    let says_more = sequence.automation.iter().any(bends)
        || sequence
            .events
            .iter()
            .any(|event| event.keys().contains_key("joins") || event.automation.iter().any(bends));
    if value(0.0).is_none() || !says_more {
        return Vec::new();
    }
    let ids: HashSet<u64> = drawn.iter().copied().collect();
    let written: HashMap<u64, f64> = (sequence.events.iter())
        .filter(|event| ids.contains(&event.id))
        .filter_map(|event| Some((event.id, domain.value(event.keys())?)))
        .collect();
    clausters_document::events::sounding::pitch_runs(sequence)
        .into_iter()
        .filter(|run| run.notes.iter().all(|id| ids.contains(id)))
        // **a note held off its own pitch says more than its box**, as one
        // that moves does
        .filter(|run| {
            let own = run.notes.first().and_then(|id| written.get(id));
            run.notes.len() > 1
                || own.is_none_or(|own| {
                    let off = |midi: f64| value(midi).is_some_and(|v| !same(v, *own));
                    run.points.iter().any(|point| off(point[1]))
                })
        })
        .map(|run| {
            run.points
                .iter()
                .flat_map(|&[beat, midi]| [axis.units(beat), value(midi).unwrap_or(midi)])
                .collect()
        })
        .collect()
}

/// **One note at a time in each line**, after a gesture: every note the
/// gesture changed or made wins over the notes of its line it covers. One it
/// starts inside is shortened to end where it starts; one that starts inside
/// it is shortened from its start, its onset moved to where it ends and its
/// end kept, and removed where it is covered whole. A note's line is its staff
/// and voice, else its channel (`clausters_document::events::articulation`).
/// A length that reaches the next note joins nothing: it is a length.
///
/// `written` measures and shortens a note by its written length (`dur`, with
/// its `value`), as the roll in notation mode draws it; else by how long it
/// sounds (`sustain`).
///
/// A note out of the part `editing` is of is left as it is.
pub fn monophonic(
    sequence: &EventSequence,
    events: &mut Vec<Event>,
    written: bool,
    editing: &Editing,
) {
    use clausters_document::events::articulation::line_of;

    let length = |event: &Event| {
        let keys = event.keys();
        let sounding = render::sustain_of(keys).max(0.0);
        if written {
            keys.get("dur")
                .and_then(Value::as_f64)
                .unwrap_or(sounding)
                .max(0.0)
        } else {
            sounding
        }
    };
    let beat_unit = clausters_document::events::reading::Transcription::of(sequence).beat_unit;
    let shorten = |keys: &mut Map<String, Value>, to: f64| {
        if written {
            notation::write_length(keys, to, notation::value_of(to, beat_unit));
        } else {
            sequence.sound_for(keys, to);
        }
    };
    let held: HashMap<u64, &Event> = sequence.events.iter().map(|e| (e.id, e)).collect();
    let edited: Vec<bool> = events
        .iter()
        .map(|event| match held.get(&event.id) {
            Some(was) => was.at != event.at || was.data != event.data,
            None => true,
        })
        .collect();
    let lines: Vec<_> = events.iter().map(|event| line_of(event.keys())).collect();
    let notes: Vec<bool> = events
        .iter()
        .map(|event| Type::of(event.keys()) == Type::Note)
        .collect();
    let mut gone = vec![false; events.len()];
    for e in (0..events.len()).filter(|e| edited[*e] && notes[*e]) {
        let (s, end) = (events[e].at.0, events[e].at.0 + length(&events[e]));
        for o in 0..events.len() {
            if o == e || edited[o] || gone[o] || !notes[o] || lines[o] != lines[e] {
                continue;
            }
            if !editing.reaches(events[o].at.0) {
                continue;
            }
            let (os, oe) = (events[o].at.0, events[o].at.0 + length(&events[o]));
            let mut keys = events[o].keys().clone();
            if os < s && oe > s {
                // it was sounding where the edited one starts: it ends there
                shorten(&mut keys, s - os);
            } else if os >= s && os < end {
                if oe <= end {
                    gone[o] = true;
                    continue;
                }
                // it starts inside the edited one: it starts where that ends
                if !written && let Some(dur) = keys.get("dur").and_then(Value::as_f64) {
                    // starting later it is written shorter, as no value it stated
                    keys.insert("dur".into(), json!((dur - (end - os)).max(oe - end)));
                    keys.remove("value");
                }
                shorten(&mut keys, oe - end);
                events[o].at = Beat(end);
            } else {
                continue;
            }
            events[o].data = Opaque(Value::Object(keys));
        }
    }
    let mut k = 0;
    events.retain(|_| {
        k += 1;
        !gone[k - 1]
    });
}

/// **A `points` gesture**: each curve the report names, with its points as
/// the hand left them -- back to beats (a note's from its start) -- and the
/// shape of each segment kept in the point's data. The one curve that changed
/// is its own edit (`automation` or `eventautomation`, which coalesces per curve); if a
/// gesture changed more than one, the edit names them all.
fn curves(sequence: &EventSequence, values: &[Value], axis: &Axis) -> Intake {
    let mut reported: Map<String, Value> = Map::new();
    for p in groups(values, 5) {
        let name = text(&p[0]);
        let entry = reported.entry(name).or_insert_with(|| json!([]));
        if let Some(list) = entry.as_array_mut() {
            list.push(json!([
                number(&p[1]),
                number(&p[2]),
                number(&p[3]),
                number(&p[4])
            ]));
        }
    }
    let points_of =
        |name: &str, beat_at: &dyn Fn(f64) -> f64| -> Vec<clausters_document::Point<Beat>> {
            reported
                .get(name)
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|p| {
                    let p = p.as_array()?;
                    let f = |i: usize| p.get(i).and_then(Value::as_f64).unwrap_or(0.0);
                    Some(crate::points::point(Beat(beat_at(f(0))), f(1), f(2), f(3)))
                })
                .collect()
        };
    let mut after = sequence.clone();
    let mut intents = Vec::new();
    for curve in &mut after.automation {
        let points = points_of(&curve.id.0.to_string(), &|units| axis.beat(units));
        if !crate::points::same(&curve.points, &points) {
            curve.points = points;
            intents.push(EventsIntent::Automation {
                automation: curve.clone(),
            });
        }
    }
    for event in &mut after.events {
        let from = axis.units(event.at.0);
        let start = event.at.0;
        for curve in &mut event.automation {
            let points = points_of(&curve.id.0.to_string(), &|units| {
                axis.beat(from + units) - start
            });
            if !crate::points::same(&curve.points, &points) {
                curve.points = points;
                intents.push(EventsIntent::EventAutomation {
                    id: event.id,
                    automation: curve.clone(),
                });
            }
        }
    }
    let intent = match intents.len() {
        0 => return Intake::nothing(),
        1 => intents.remove(0),
        _ => amend::between(sequence, &after).0,
    };
    Intake::edit(
        serde_json::to_value(&intent).unwrap_or(Value::Null),
        "draw a curve",
    )
}

/// What an `osc` gesture changed -- the markers it moved and the ones it took
/// away -- or `None` when the gesture added one that has
/// no message to send. A marker is matched by its label, then by order among
/// the ones that share it.
fn markers(sequence: &EventSequence, values: &[Value], axis: &Axis) -> Option<EventsIntent> {
    let held: Vec<&Event> = sequence
        .events
        .iter()
        .filter(|e| label_of(&e.data.0).is_some())
        .collect();
    let mut taken = vec![false; held.len()];
    let mut events = Vec::new();
    for pair in groups(values, PAIR) {
        let (time, label) = (number(&pair[0]), text(&pair[1]));
        let i = held
            .iter()
            .enumerate()
            .position(|(i, e)| !taken[i] && label_of(&e.data.0).as_deref() == Some(&label))?;
        taken[i] = true;
        if !reported_as(&pair[0], axis.units(held[i].at.0)) {
            events.push(Event {
                at: Beat(axis.beat(time)),
                ..held[i].clone()
            });
        }
    }
    let gone = held.iter().zip(&taken).filter(|(_, taken)| !**taken);
    let without = gone.map(|(event, _)| event.id).collect();
    Some(EventsIntent::WriteEvents { events, without })
}

pub mod copies;
pub mod lanes;
pub mod notation;

#[cfg(test)]
mod tests;
