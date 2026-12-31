//! A sequence of events: what a notes editor edits, and what a timeline becomes
//! once it is rendered.
//!
//! # What an event is here
//!
//! An event is its **keys** -- a note's `midinote`, `sustain` and `amp`, a MIDI
//! message's `midicmd`, an OSC message's `addr` -- and what those keys mean is
//! `clausters_core::events::event`'s: the pitch and level families, their coherence,
//! the `type` that says what the event is and how it renders for a
//! destination. This module holds events and places them; it reads their keys
//! only through the core, when an edit writes one key of a family
//! ([`EventsIntent::Set`]) and when it measures how long a note sounds.
//!
//! # Why an event has an id
//!
//! A sequence is edited event by event -- a note moved, one key of it changed,
//! one removed -- and an edit that names its event by position hands the next
//! note the data of the one removed before it. So an event has an identity of
//! its own, minted here the first time the sequence holds it and kept across
//! every edit, the way a multitrack's region keeps its own. An event that
//! arrives with none ([`EventsIntent::SetEvents`] from a caller that only has a
//! list) takes the id of the unchanged event it matches, else a new one, so a
//! resend is still not an edit. Events and curves share one counter, and an id
//! that comes from outside is taken in rather than trusted: [`ids`] says how.
//!
//! # What else it holds
//!
//! - **Beats.** An event's `at` is in beats, the sequence's own logical axis,
//!   and the **tempo map** that turns them into seconds travels with it as data
//!   -- what a `.mid` carries, and what keeps a rendered timeline's time from
//!   being lost.
//! - **Its automation**: a CC, bend or pressure curve over the whole sequence,
//!   each a [`multitrack::Automation`](crate::multitrack::Automation) whose
//!   points are on the sequence's beats -- a channel's function, as MIDI's are,
//!   on the one channel its target names (`channel`) or on every one.
//! - **A note's own automation**: curves hung on one event, their points in
//!   beats from the note's start, as a region's automation is measured from the
//!   region's -- which is where MPE's per-note bend and pressure live. Unlike
//!   a region's, a note's curve may run past its end: a note's end is its
//!   release, not its silence.
//!
//! A sequence is also a source a document can hold
//! ([`Location::Events`](crate::file::Location::Events)), so a multitrack's
//! region can be a window onto one.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use clausters_core::events::event::render;
use clausters_core::timing::tempomap::TempoMap;

use crate::NodeId;
use crate::Opaque;
use crate::Point;
use crate::history::{Applied, Editable};
use crate::multitrack::{Automation, Extra};
use crate::timebase::Beat;

/// The domain name an event sequence is registered under.
pub const EVENTS: &str = "events";

/// One event: its identity, where it sits, and its keys.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Event {
    /// Its identity in the sequence. `0` is "not yet held": the sequence mints
    /// one when the event arrives.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub id: u64,
    /// Where it sits, in the sequence's beats.
    pub at: Beat,
    /// Its keys, as the event spells them.
    #[serde(default, skip_serializing_if = "Opaque::is_empty")]
    pub data: Opaque,
    /// Curves over this event alone, their points in beats from its start.
    /// Read under `expression` too, its name before it was the multitrack's.
    #[serde(default, skip_serializing_if = "Vec::is_empty", alias = "expression")]
    pub automation: Vec<Automation<Beat>>,
}

fn is_zero(n: &u64) -> bool {
    *n == 0
}

impl Event {
    /// An event at `at` with these keys and no identity yet.
    pub fn new(at: f64, data: Value) -> Self {
        Self {
            id: 0,
            at: Beat(at),
            data: Opaque(data),
            automation: Vec::new(),
        }
    }

    /// The event's keys, or an empty map when its data is not one.
    pub fn keys(&self) -> &Map<String, Value> {
        static NONE: std::sync::LazyLock<Map<String, Value>> = std::sync::LazyLock::new(Map::new);
        self.data.0.as_object().unwrap_or(&NONE)
    }

    /// How long it sounds, in beats (the core's reading of its keys).
    pub fn sustain(&self) -> f64 {
        render::sustain_of(self.keys())
    }

    /// Whether two events say the same thing in the same place, identity aside.
    fn same(&self, other: &Self) -> bool {
        self.at == other.at && self.data == other.data && self.automation == other.automation
    }
}

/// A sequence of events in beats, with the tempo map that times them and the
/// curves beside them.
///
/// **It states the format it is written in** ([`EventSequence::format`]): the
/// object it writes says `format`, the name of one ([`Format::name`]), and no
/// edit changes it but a conversion.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(from = "Written")]
pub struct EventSequence {
    /// The events, in the order of their `at` (stable among equals).
    pub events: Vec<Event>,
    /// **Whether it is written as a page**, what its `format` says when it is
    /// `"notation"`. A performance may hold notation keys -- what an edit on a
    /// page over it wrote -- and is a performance still.
    pub page: bool,
    /// The beat-to-second map, when the sequence states one; without it a beat
    /// is whatever the player's clock makes it.
    pub tempo_map: Option<TempoMap>,
    /// Curves over the whole sequence -- CC, bend, pressure -- on its beats.
    pub automation: Vec<Automation<Beat>>,
    /// **Which MIDI specification it is written for**, or none: a sequence
    /// for the server, where every curve is legal. See [`MidiSpec`].
    pub midi: Option<MidiSpec>,
    /// **Its parts**: what is written on which staves and played on which
    /// channels (see [`Part`]). None stated, it reads as one part per staff
    /// ([`EventSequence::parts_read`]).
    pub parts: Vec<Part>,
    /// **The instants it names**, on its beats: a MIDI file's markers, the
    /// roll's ruler's. Edited whole ([`EventsIntent::Markers`]).
    pub markers: Vec<crate::marker::Marker<Beat>>,
    /// **What a score says that is not any note's**, when the sequence was
    /// rendered from one: the meter and its changes, the key, the clefs, the
    /// barlines and breaks, the page and its text, the rests -- and what has
    /// two ends, a slur or a hairpin, which names them by event id. An event says what
    /// its own note is on a page with the notation keys
    /// (`clausters_core::events::event::notation`); this is the rest, kept with the
    /// sequence so a score rendered into one loses nothing on the way.
    ///
    /// It is held as it was written and not read here: the score's model is
    /// the notation layer's (`clausters_notation`, a feature this crate
    /// does not ask for), and nothing a sequence does -- playing, editing an
    /// event, drawing a roll -- depends on it. Its `reading` is how the
    /// sequence is read into a page ([`EventSequence::reading`]), so every
    /// view that opens it as one reads it alike.
    pub notation: Option<Value>,
    /// The last id minted. Kept, so an id is never handed out twice, not even
    /// to an event that comes back after its first holder was removed.
    pub next_id: u64,
    /// Fields a newer writer wrote. See [`Extra`].
    pub extra: Extra,
}

impl EventSequence {
    /// **Whether it says what `other` does**: everything but the ids minted
    /// ([`EventSequence::next_id`]), which an undo does not take back and no
    /// reader of the sequence sees.
    pub fn says_as(&self, other: &EventSequence) -> bool {
        let EventSequence {
            events,
            page,
            tempo_map,
            automation,
            midi,
            parts,
            markers,
            notation,
            next_id: _,
            extra,
        } = self;
        *events == other.events
            && *page == other.page
            && *tempo_map == other.tempo_map
            && *automation == other.automation
            && *midi == other.midi
            && *parts == other.parts
            && *markers == other.markers
            && *notation == other.notation
            && *extra == other.extra
    }
}

impl Serialize for EventSequence {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        /// What a sequence writes, borrowed: its fields and its format's name.
        #[derive(Serialize)]
        struct Said<'a> {
            events: &'a [Event],
            format: &'static str,
            #[serde(skip_serializing_if = "Option::is_none")]
            tempo_map: &'a Option<TempoMap>,
            #[serde(skip_serializing_if = "<[_]>::is_empty")]
            automation: &'a [Automation<Beat>],
            #[serde(skip_serializing_if = "Option::is_none")]
            midi: &'a Option<MidiSpec>,
            #[serde(skip_serializing_if = "<[_]>::is_empty")]
            parts: &'a [Part],
            #[serde(skip_serializing_if = "<[_]>::is_empty")]
            markers: &'a [crate::marker::Marker<Beat>],
            #[serde(skip_serializing_if = "Option::is_none")]
            notation: &'a Option<Value>,
            #[serde(skip_serializing_if = "is_zero")]
            next_id: u64,
            #[serde(flatten)]
            extra: &'a Extra,
        }
        Said {
            events: &self.events,
            format: self.format().name(),
            tempo_map: &self.tempo_map,
            automation: &self.automation,
            midi: &self.midi,
            parts: &self.parts,
            markers: &self.markers,
            notation: &self.notation,
            next_id: self.next_id,
            extra: &self.extra,
        }
        .serialize(serializer)
    }
}

/// What a sequence is read from: the object it writes, or a bare list of
/// events, which is how a timeline's events were written before a sequence
/// had anything beside them.
#[derive(Deserialize)]
#[serde(untagged)]
enum Written {
    List(Vec<Event>),
    Whole {
        #[serde(default)]
        events: Vec<Event>,
        /// The name of the format it states. The spec of a MIDI one is
        /// `midi`'s, so what is read here is whether it is a page.
        #[serde(default)]
        format: Option<String>,
        #[serde(default)]
        tempo_map: Option<TempoMap>,
        /// Read under `lanes` too, its name before it was the multitrack's.
        #[serde(default, alias = "lanes")]
        automation: Vec<Automation<Beat>>,
        #[serde(default)]
        midi: Option<MidiSpec>,
        #[serde(default)]
        parts: Vec<Part>,
        #[serde(default)]
        markers: Vec<crate::marker::Marker<Beat>>,
        #[serde(default)]
        notation: Option<Value>,
        #[serde(default)]
        next_id: u64,
        #[serde(flatten, default)]
        extra: Extra,
    },
}

impl From<Written> for EventSequence {
    fn from(written: Written) -> Self {
        let mut sequence = match written {
            Written::List(events) => return Self::new(events),
            Written::Whole {
                events,
                format,
                tempo_map,
                automation,
                midi,
                parts,
                markers,
                notation,
                next_id,
                extra,
            } => Self {
                page: match format {
                    Some(name) => name == Format::Notation.name(),
                    None => reads_as_a_page(&events, notation.as_ref()),
                },
                events,
                tempo_map,
                automation,
                midi,
                parts,
                markers,
                notation,
                next_id,
                extra,
            },
        };
        sequence.hold();
        sequence
    }
}

/// **Whether a sequence that states no format is a page**: its notes say their
/// written values (`value`), or its `notation` section its grid. It decides
/// nothing of a sequence that states one.
fn reads_as_a_page(events: &[Event], notation: Option<&Value>) -> bool {
    notation.is_some_and(|section| section.get("grid").is_some())
        || events
            .iter()
            .any(|event| event.keys().contains_key("value"))
}

/// An edit to a sequence, naming its event by id.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "intent", rename_all = "lowercase")]
pub enum EventsIntent {
    /// What the sequence's events are now, whole. An event with an id keeps
    /// it; one without takes the id of an unchanged event it matches, else a
    /// new one. The tempo map and the automation are left as they are.
    SetEvents {
        /// The events, in any order.
        events: Vec<Event>,
    },
    /// **Some events written, whole, and some gone**: every one it does not
    /// name is as it was, so an edit of a few notes of many says those few. An
    /// event with an id the sequence holds is that one, and stays where it
    /// stands among the others of its beat unless its beat is another; one
    /// with none is new, and the answer says the first.
    WriteEvents {
        /// The events as they are now.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        events: Vec<Event>,
        /// The events the sequence holds no more, by id.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        without: Vec<u64>,
    },
    /// One event more. Its id is minted when it has none, and the answer says
    /// which.
    Add {
        /// The event.
        event: Event,
    },
    /// One event fewer.
    Remove {
        /// Which.
        id: u64,
    },
    /// An event to another beat.
    Move {
        /// Which.
        id: u64,
        /// Where it goes.
        at: Beat,
    },
    /// One key of an event, written with its family's coherence: a moved
    /// `midinote` moves the `freq`, the `degree` and the written `pitches` the
    /// event holds, and written `pitches` move what it sounds.
    Set {
        /// Which event.
        id: u64,
        /// The key.
        key: String,
        /// Its value.
        value: Value,
    },
    /// An event's keys, whole.
    Keys {
        /// Which event.
        id: u64,
        /// What its keys are now.
        data: Opaque,
    },
    /// The tempo map, or none.
    Tempo {
        /// The map.
        #[serde(default)]
        tempo_map: Option<TempoMap>,
    },
    /// A curve over the whole sequence (a CC, a bend, a pressure, a control),
    /// whole: it replaces the sequence's curve of its id, or is one curve
    /// more -- its id minted when it has none, and the answer says which.
    Automation {
        /// The curve, its points on the sequence's beats.
        automation: Automation<Beat>,
    },
    /// One of the sequence's curves fewer.
    RemoveAutomation {
        /// Which.
        curve: NodeId,
    },
    /// A curve over one event, whole: it replaces that event's curve of its
    /// id, or is one more -- its id minted when it has none.
    EventAutomation {
        /// Which event.
        id: u64,
        /// The curve, its points in beats from the event's start.
        automation: Automation<Beat>,
    },
    /// One of an event's curves fewer.
    RemoveEventAutomation {
        /// Which event.
        id: u64,
        /// Which of its curves.
        curve: NodeId,
    },
    /// **The markers, whole**: each a beat, its name (none for no name) and
    /// its colour (none for the one its place gives it), in any order. They
    /// are numbered in the order of their beats.
    Markers {
        /// The markers.
        markers: Vec<crate::marker::Said<Beat>>,
    },
    /// The MIDI specification the sequence is written for, or none. Refused
    /// when a curve it holds has no spelling in that spec. MIDI has no join,
    /// so a sequence it leaves in a MIDI format holds its joins as MIDI does
    /// (`articulation::said_in_midi`).
    Midi {
        /// The spec.
        #[serde(default)]
        midi: Option<MidiSpec>,
    },
    /// A curve of the sequence given to the notes it reaches: each note takes
    /// the stretch of the curve its span covers as a curve of its own, and
    /// the sequence's goes. See `scopes`.
    AutomationToEvents {
        /// Which curve.
        curve: NodeId,
    },
    /// The notes' curves over `target` gathered into one curve of the
    /// sequence -- of the notes on `channel`, or of every note -- the answer
    /// saying which. Refused where two notes that sound at once have
    /// different curves.
    EventsToAutomation {
        /// What the curves drive, as a note's curve names it.
        target: Opaque,
        /// The notes' channel, or none for every note.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        channel: Option<i64>,
    },
    /// The sequence's parts, whole: none for the ones it reads as derived.
    /// Refused where two parts claim a channel, or a part is written on no
    /// staff or with more than two voices a staff.
    SetParts {
        /// The parts, top to bottom.
        #[serde(default)]
        parts: Vec<Part>,
    },
    /// How the sequence is read into a page (`notation.reading`), or none
    /// for the default reading.
    SetReading {
        /// The reading, as its options are written.
        #[serde(default)]
        reading: Option<Value>,
    },
    /// **The meters**, each from the measure it starts on (`notation.grid`):
    /// what a roll's bars and a page's measures are counted by. None for a
    /// sequence counted in no stated meter. Refused on a page, whose notes
    /// are written in its bars. See `counted`.
    SetMeters {
        /// The meters.
        #[serde(default)]
        meters: Vec<counted::Meter>,
    },
    /// **The selected notes joined**: in each line, each into the next
    /// without a new attack (`joins`), and the slurs of the lines written as
    /// notation written again from them. MIDI has no join: in a MIDI format
    /// notes of one pitch are made one note, and notes of different pitches
    /// refused. See `articulation`.
    Join {
        /// The notes.
        ids: Vec<u64>,
    },
    /// **The notes cut in two at a beat**: each of `ids` that sounds across
    /// `at` becomes two, the second a new event with the first's keys, its
    /// curves cut at the point and its joins out of the note going out of the
    /// second half; a note written as notation is cut on its written length
    /// and both halves' values written again. Refused when `at` falls inside
    /// none of them. See `split`.
    Split {
        /// The notes.
        ids: Vec<u64>,
        /// Where they are cut, in the sequence's beats.
        at: Beat,
    },
    /// **The joins among the selected notes taken away** -- for one note
    /// alone, the join into it and the one out of it -- and the slurs of the
    /// lines written as notation written again.
    Unjoin {
        /// The notes.
        ids: Vec<u64>,
    },
    /// **The performance derived from what is written**: each note's held
    /// length, level and joins, and the curves of its lines, written again
    /// from the page the sequence reads as, played as `interpretation` says
    /// (the default when none). What is written stays. Needs the `notation`
    /// feature, and is refused without it. See `realize`.
    Realize {
        /// How a page is played, as its fields are written.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        interpretation: Option<Value>,
    },
    /// **The sequence written as the page it reads as**: read with `reading`
    /// over its own (`Transcription::over`), every part written as `writing`
    /// where one is given, and the page rendered back into it -- its notes
    /// where they are written, each with its staff, voice and written value,
    /// and its `notation` section the page's. What plays each note, the tempo
    /// map, the parts and the curves the page does not write are kept. Needs
    /// the `notation` feature, and is refused without it. See `conversion`.
    ToNotation {
        /// The reading's options, over the sequence's own.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reading: Option<Value>,
        /// How every part writes its polyphony.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        writing: Option<Writing>,
        /// How a page is played, as its fields are written.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        interpretation: Option<Value>,
    },
    /// **What an edit changed, as it is now**: what every edit comes to, and
    /// what puts it back. See [`amend`].
    Amend(Box<Amendment>),
    /// The sequence, whole.
    Restore {
        /// All of it.
        sequence: Box<EventSequence>,
    },
}

impl EventSequence {
    /// A sequence over these events, each given an id. A bare list states no
    /// format, so it is a page where its notes say their written values.
    pub fn new(events: Vec<Event>) -> Self {
        let mut sequence = Self {
            page: reads_as_a_page(&events, None),
            events,
            ..Self::default()
        };
        sequence.hold();
        sequence
    }

    /// **Takes in a whole sequence**: every id unique and none zero, the
    /// counter past them all (see `ids`), and the events in beat order. What
    /// every sequence read from outside passes through (a file, a client's
    /// JSON, a MIDI file) and what a sequence built here ends with.
    fn hold(&mut self) -> Vec<Renumbered> {
        let renumbered = self.repair(None);
        self.sort();
        renumbered
    }

    fn sort(&mut self) {
        self.events.sort_by(|a, b| a.at.0.total_cmp(&b.at.0));
    }

    /// The event with this id.
    pub fn get(&self, id: u64) -> Option<&Event> {
        self.events.iter().find(|e| e.id == id)
    }

    fn index(&self, id: u64) -> Option<usize> {
        self.events.iter().position(|e| e.id == id)
    }

    /// Where the last event stops sounding, in beats; 0 for none.
    pub fn duration(&self) -> f64 {
        self.events
            .iter()
            .map(|e| e.at.0 + e.sustain().max(0.0))
            .fold(0.0, f64::max)
    }

    /// The sequence as the MIDI a file holds, at `ppq` ticks per beat: every
    /// event's messages at their ticks (`render::midi`, on channel 0 unless an
    /// event says otherwise), its automation as its channels' messages and
    /// its notes' as theirs -- as its [`MidiSpec`] says them (see
    /// `midi`), MIDI 1.0 when it names none -- and the tempo as Set Tempo
    /// marks, a beat a second where it states none. An OSC event has no MIDI spelling and is left out, as is a curve
    /// the spec cannot say. A tempo ramp is written as the step at its
    /// breakpoint -- a file's tempo only steps.
    pub fn to_midi(&self, ppq: u16) -> Midi {
        self.midi_within(ppq, &Default::default(), false)
    }

    /// **The sequence as the MIDI that goes over a file's** `events`:
    /// [`to_midi`](Self::to_midi) in the bend ranges the file sets, so what
    /// was read from it is said with the messages it has, whoever wrote it --
    /// and, in an MPE zone, with each note on the channel the file has it on
    /// while no other note holds it, since a channel's curves are its
    /// notes'.
    pub fn to_midi_over(&self, ppq: u16, events: &[(u32, Vec<u8>)]) -> Midi {
        self.midi_within(ppq, &midi::bend_ranges(events), true)
    }

    /// **The tempo it plays at**: its map's, or a beat a second where it states
    /// none.
    #[must_use]
    pub fn tempo_played(&self) -> std::borrow::Cow<'_, TempoMap> {
        self.tempo_map.as_ref().map_or_else(
            || std::borrow::Cow::Owned(TempoMap::new(1.0)),
            std::borrow::Cow::Borrowed,
        )
    }

    /// The sequence with its levels as a MIDI file says them: a page's as
    /// velocities ([`Self::levels_struck`]), any other as it stands.
    fn said_struck(&self) -> std::borrow::Cow<'_, Self> {
        if !self.page {
            return std::borrow::Cow::Borrowed(self);
        }
        let mut copy = self.clone();
        copy.levels_struck();
        std::borrow::Cow::Owned(copy)
    }

    fn midi_within(
        &self,
        ppq: u16,
        ranges: &std::collections::HashMap<u8, f64>,
        placed: bool,
    ) -> Midi {
        let tick = |beat: f64| (beat * f64::from(ppq)).round().max(0.0) as u32;
        let events: Vec<(u32, Vec<u8>)> = midi::write(&self.said_struck(), ranges, placed)
            .into_iter()
            .map(|(at, bytes)| (tick(at), bytes))
            .collect();
        let tempo = (self.tempo_played().breakpoints().iter())
            .map(|b| (tick(b.beats), (1e6 / b.tempo).round() as u32))
            .collect();
        (events, tempo)
    }

    /// The sequence a MIDI file holds, at `ppq` ticks per beat: its notes
    /// paired into events (`render::from_midi_messages`), its streams as
    /// curves -- a channel's as the sequence's automation, poly pressure and
    /// an MPE zone's member channels as the notes' (see `midi`) -- its other
    /// messages as events, the spec it is written for (MPE when it declares a
    /// zone, else MIDI 1.0), and its tempo marks as the tempo map -- or the
    /// format's own
    /// 120 quarter notes a minute when it states none.
    ///
    /// # Errors
    /// A tempo mark the tempo map refuses.
    pub fn from_midi(
        ppq: u16,
        events: &[(u32, Vec<u8>)],
        tempo: &[(u32, u32)],
    ) -> Result<Self, String> {
        let beat = |tick: u32| f64::from(tick) / f64::from(ppq.max(1));
        let messages: Vec<(f64, Vec<u8>)> =
            events.iter().map(|(t, b)| (beat(*t), b.clone())).collect();
        let points: Vec<clausters_core::timing::tempomap::Breakpoint> = if tempo.is_empty() {
            vec![(0, 500_000)]
        } else {
            tempo.to_vec()
        }
        .iter()
        .map(
            |&(t, micros)| clausters_core::timing::tempomap::Breakpoint {
                beats: beat(t),
                tempo: 1e6 / f64::from(micros.max(1)),
                curve: clausters_core::timing::tempomap::Curve::Step,
            },
        )
        .collect();
        let tempo_map =
            TempoMap::from_breakpoints(&points).map_err(|e| format!("the file's tempo: {e:?}"))?;
        let (events, automation, spec) = midi::read(&messages);
        let mut sequence = Self {
            events,
            automation,
            midi: Some(spec),
            tempo_map: Some(tempo_map),
            ..Self::default()
        };
        sequence.hold();
        Ok(sequence)
    }

    /// **Its markers as a script reads them**: each its beat, its name and
    /// its colour, in the order of their beats. It is what
    /// [`EventsIntent::Markers`] takes.
    pub fn markers_said(&self) -> Vec<crate::marker::Said<Beat>> {
        let mut said: Vec<_> = self.markers.iter().map(crate::marker::Said::of).collect();
        said.sort_by(|a, b| a.0.0.total_cmp(&b.0.0));
        said
    }

    /// **Its markers as a MIDI file's**, at `ppq` ticks per beat: each a
    /// marker message's tick and text, its name or nothing, in the order of
    /// their beats.
    pub fn midi_markers(&self, ppq: u16) -> Vec<(u32, String)> {
        let tick = |beat: Beat| (beat.0.max(0.0) * f64::from(ppq.max(1))).round() as u32;
        let mut marks: Vec<(u32, String)> = self
            .markers
            .iter()
            .map(|m| (tick(m.at), m.name.clone().unwrap_or_default()))
            .collect();
        marks.sort_by_key(|(tick, _)| *tick);
        marks
    }

    /// **The markers a MIDI file holds**, at `ppq` ticks per beat, as its
    /// own: each marker message's text its name (none where it is empty),
    /// numbered from one.
    pub fn read_midi_markers(&mut self, ppq: u16, marks: &[(u32, String)]) {
        let beat = |tick: u32| Beat(f64::from(tick) / f64::from(ppq.max(1)));
        self.markers = marks
            .iter()
            .enumerate()
            .map(|(i, (tick, text))| {
                let mut marker = crate::marker::Marker::new(NodeId(i as u64 + 1), beat(*tick));
                marker.name = Some(text.clone()).filter(|t| !t.is_empty());
                marker
            })
            .collect();
    }

    /// **The sequence as the packets a MIDI 2.0 clip of it holds**, at `ppq`
    /// ticks per beat: its notes at 16-bit velocity, its automation as 32-bit
    /// channel messages and its notes' as per-note messages (see
    /// `midi`), its tempo as Set Tempo messages and its meters as Set Time
    /// Signature ones -- each packet its UMP words, at its tick.
    pub fn to_ump(&self, ppq: u16) -> Vec<(u32, Vec<u32>)> {
        let tick = |beat: f64| (beat * f64::from(ppq)).round().max(0.0) as u32;
        let mut packets: Vec<(u32, Vec<u32>)> = (self.tempo_played().breakpoints().iter())
            .map(|b| {
                let micros = (1e6 / b.tempo).round() as u32;
                (tick(b.beats), midi::set_tempo(micros))
            })
            .collect();
        packets.extend(
            (self.midi_meters(ppq).into_iter())
                .filter_map(|(at, count, unit)| Some((at, midi::set_meter(count, unit)?))),
        );
        packets.extend(self.midi_key().map(|fifths| (0, midi::set_key(fifths))));
        packets.extend(
            midi::write_ump(&self.said_struck())
                .into_iter()
                .map(|(at, words)| (tick(at), words)),
        );
        // Stable: a tempo at a tick goes before what plays on it.
        packets.sort_by_key(|(t, _)| *t);
        packets
    }

    /// **The sequence a MIDI 2.0 clip holds**, at `ppq` ticks per beat: its
    /// notes, its channels' messages as its automation and its per-note
    /// messages as the notes' (see `midi`), its Set Tempo messages as the tempo
    /// map -- 120 quarter notes a minute when it has none --, its Set Time
    /// Signature ones as its meters, and MIDI 2.0 as its spec.
    ///
    /// # Errors
    /// A tempo the tempo map refuses.
    pub fn from_ump(ppq: u16, packets: &[(u32, Vec<u32>)]) -> Result<Self, String> {
        let beat = |tick: u32| f64::from(tick) / f64::from(ppq.max(1));
        let mut tempo: Vec<clausters_core::timing::tempomap::Breakpoint> = packets
            .iter()
            .filter_map(|(t, words)| {
                let micros = midi::tempo_of(words)?;
                Some(clausters_core::timing::tempomap::Breakpoint {
                    beats: beat(*t),
                    tempo: 1e6 / f64::from(micros.max(1)),
                    curve: clausters_core::timing::tempomap::Curve::Step,
                })
            })
            .collect();
        if tempo.is_empty() {
            tempo.push(clausters_core::timing::tempomap::Breakpoint {
                beats: 0.0,
                tempo: 2.0,
                curve: clausters_core::timing::tempomap::Curve::Step,
            });
        }
        let tempo_map =
            TempoMap::from_breakpoints(&tempo).map_err(|e| format!("the clip's tempo: {e:?}"))?;
        let in_beats: Vec<(f64, Vec<u32>)> = packets
            .iter()
            .map(|(t, words)| (beat(*t), words.clone()))
            .collect();
        let (events, automation) = midi::read_ump(&in_beats);
        let mut sequence = Self {
            events,
            automation,
            midi: Some(MidiSpec::Midi2),
            tempo_map: Some(tempo_map),
            ..Self::default()
        };
        let meters: Vec<(u32, u32, u32)> = (packets.iter())
            .filter_map(|(at, words)| {
                let (count, unit) = midi::meter_of(words)?;
                Some((*at, count, unit))
            })
            .collect();
        sequence.read_midi_meters(ppq, &meters);
        sequence.read_midi_key(packets.iter().find_map(|(_, words)| midi::key_of(words)));
        sequence.hold();
        Ok(sequence)
    }

    /// **How the sequence is read into a page**, as its options are written
    /// (`notation.reading`), or `None` for the default reading.
    pub fn reading(&self) -> Option<&Value> {
        self.notation
            .as_ref()
            .and_then(|n| n.get("reading"))
            .filter(|r| !r.is_null())
    }

    /// Writes the reading into the `notation` section, or takes it out --
    /// and the section with it, when nothing else is in it.
    fn set_reading(&mut self, reading: Option<Value>) -> Result<(), String> {
        let reading = reading.filter(|r| !r.is_null());
        if let Some(reading) = &reading {
            if !reading.is_object() {
                return Err("a reading is written as an object of its options".into());
            }
            serde_json::from_value::<reading::Transcription>(reading.clone())
                .map_err(|e| format!("the reading could not be read: {e}"))?;
        }
        let mut section = match self.notation.take() {
            Some(Value::Object(map)) => map,
            Some(other) => {
                // a section this crate cannot read is kept as it was
                self.notation = Some(other);
                return Err("the sequence's notation section is not an object".into());
            }
            None => Map::new(),
        };
        match reading {
            Some(reading) => {
                section.insert("reading".into(), reading);
            }
            None => {
                section.remove("reading");
            }
        }
        self.notation = (!section.is_empty()).then_some(Value::Object(section));
        Ok(())
    }

    /// The sequence with its performance derived from what is written, played
    /// as `interpretation` says.
    #[cfg(feature = "notation")]
    fn realized(&self, interpretation: Option<Value>) -> Result<Self, String> {
        let interp = match interpretation.filter(|i| !i.is_null()) {
            Some(given) => serde_json::from_value(given)
                .map_err(|e| format!("the interpretation could not be read: {e}"))?,
            None => clausters_notation::default_interpretation(),
        };
        realize::realize(self, &interp)
    }

    /// Without the notation layer there is no page to derive it from.
    #[cfg(not(feature = "notation"))]
    fn realized(&self, _interpretation: Option<Value>) -> Result<Self, String> {
        Err(
            "deriving a performance from what is written needs the notation layer, \
             which this build leaves out"
                .into(),
        )
    }

    /// **The sequence written as the page it reads as** ([`EventsIntent::ToNotation`]).
    ///
    /// # Errors
    /// When an option does not read, or the page cannot be read or rendered;
    /// always, in a build without the notation layer.
    #[cfg(feature = "notation")]
    pub fn notated(
        &self,
        reading: Option<Value>,
        writing: Option<Writing>,
        interpretation: Option<Value>,
    ) -> Result<Self, String> {
        let how = reading::Transcription::over(self, &reading.unwrap_or(Value::Null))?;
        let interp = match interpretation.filter(|i| !i.is_null()) {
            Some(given) => serde_json::from_value(given)
                .map_err(|e| format!("the interpretation could not be read: {e}"))?,
            None => clausters_notation::default_interpretation(),
        };
        conversion::to_notation(self, &how, writing, &interp)
    }

    /// Without the notation layer there is no page to write it as.
    ///
    /// # Errors
    /// Always.
    #[cfg(not(feature = "notation"))]
    pub fn notated(
        &self,
        _reading: Option<Value>,
        _writing: Option<Writing>,
        _interpretation: Option<Value>,
    ) -> Result<Self, String> {
        Err("writing a sequence as notation needs the notation layer, \
             which this build leaves out"
            .into())
    }

    /// **An edit of the page the sequence is shown as, written back to it**:
    /// `was` that page ([`Self::notated`]) and `is` the same after the edit
    /// (`writeback::page_back`).
    ///
    /// # Errors
    /// Always in a build without the notation layer, which shows no page.
    #[cfg(feature = "notation")]
    pub fn page_edited(&self, was: &Self, is: &Self) -> Result<Self, String> {
        let interp = clausters_notation::default_interpretation();
        Ok(writeback::page_back(self, was, is, &interp))
    }

    /// Without the notation layer there is no page to edit.
    ///
    /// # Errors
    /// Always.
    #[cfg(not(feature = "notation"))]
    pub fn page_edited(&self, _was: &Self, _is: &Self) -> Result<Self, String> {
        Err("editing a page needs the notation layer, which this build leaves out".into())
    }

    /// The edit that makes any sequence this one.
    pub fn state(&self) -> EventsIntent {
        EventsIntent::Restore {
            sequence: Box::new(self.clone()),
        }
    }

    /// The events `incoming` states, each with an id: its own, the id of an
    /// unchanged event it matches, or a new one.
    fn identify(&mut self, incoming: Vec<Event>) -> Vec<Event> {
        let mut taken = vec![false; self.events.len()];
        for event in &incoming {
            if let Some(i) = self.index(event.id).filter(|_| event.id != 0) {
                taken[i] = true;
            }
        }
        let mut out = Vec::with_capacity(incoming.len());
        for mut event in incoming {
            if event.id == 0 {
                let matched = self
                    .events
                    .iter()
                    .enumerate()
                    .find(|(i, held)| !taken[*i] && held.same(&event))
                    .map(|(i, held)| (i, held.id));
                event.id = match matched {
                    Some((i, id)) => {
                        taken[i] = true;
                        id
                    }
                    None => self.mint(),
                };
            }
            out.push(event);
        }
        out
    }

    /// Applies one edit, and says what changed. Also what [`Editable::apply`]
    /// answers through. One that is refused leaves the sequence as it was.
    ///
    /// **An edit costs what it names**: one of some events is carried out on
    /// those and read back from them, and one of a section on the sections.
    /// Only one that may reach any note (a join, a conversion) is told from a
    /// copy of the sequence as it was.
    ///
    /// **What an edit brings in is taken in** (see `ids`): a whole list of
    /// events or a whole sequence is reconciled against what held each id
    /// before it, one event or one curve is checked alone, and what was
    /// renumbered is in the answer.
    ///
    /// # Errors
    /// Why the sequence refuses it.
    pub fn edit(&mut self, intent: EventsIntent) -> Result<Change, String> {
        let counted = self.next_id;
        let intent = match self.edit_narrowly(intent)? {
            Narrowly::Done(change) => return Ok(change),
            Narrowly::Not(intent) => intent,
        };
        self.next_id = counted;
        let before = self.clone();
        match self.carry_out(intent) {
            Ok((added, renumbered)) => {
                let (forward, backward) = amend::between(&before, self);
                Ok(Change {
                    applied: !forward.changes_nothing(),
                    added,
                    renumbered,
                    forward,
                    backward,
                })
            }
            Err(why) => {
                *self = before;
                Err(why)
            }
        }
    }

    /// **An edit carried out on what it names**, or the edit back where that is
    /// not known before it is made, the sequence as it was.
    fn edit_narrowly(&mut self, intent: EventsIntent) -> Result<Narrowly, String> {
        match intent {
            // one event, where it stands
            EventsIntent::Set { id, .. }
            | EventsIntent::Keys { id, .. }
            | EventsIntent::EventAutomation { id, .. }
            | EventsIntent::RemoveEventAutomation { id, .. } => {
                let index = self.index(id).ok_or_else(|| no_event(id))?;
                let was = self.events[index].clone();
                match self.carry_out(intent) {
                    Ok((added, renumbered)) => {
                        let is = &self.events[index];
                        let (forward, backward) = if *is == was {
                            Default::default()
                        } else {
                            let is = is.clone();
                            (
                                Amendment::of_event(index, is),
                                Amendment::of_event(index, was),
                            )
                        };
                        Ok(Narrowly::done(forward, backward, added, renumbered))
                    }
                    Err(why) => {
                        self.events[index] = was;
                        Err(why)
                    }
                }
            }
            // what is beside the events
            EventsIntent::Tempo { .. }
            | EventsIntent::Automation { .. }
            | EventsIntent::RemoveAutomation { .. }
            | EventsIntent::Markers { .. }
            | EventsIntent::SetParts { .. }
            | EventsIntent::SetMeters { .. }
            | EventsIntent::SetReading { .. } => {
                let mut before = self.beside_events();
                let carried = self.carry_out(intent);
                if let (Ok((added, renumbered)), Some((forward, backward))) =
                    (&carried, self.moved_beside(&before))
                {
                    let renumbered = renumbered.clone();
                    return Ok(Narrowly::done(forward, backward, *added, renumbered));
                }
                let events = std::mem::take(&mut self.events);
                match carried {
                    Err(why) => {
                        *self = before;
                        self.events = events;
                        Err(why)
                    }
                    Ok((added, renumbered)) => {
                        before.events.clone_from(&events);
                        self.events = events;
                        Ok(Narrowly::Done(Change {
                            applied: true,
                            added,
                            renumbered,
                            forward: self.state(),
                            backward: before.state(),
                        }))
                    }
                }
            }
            EventsIntent::Add { mut event } => {
                self.take_in_event(&mut event);
                let added = Some(event.id);
                let amendment = self.placing(vec![event], &[]);
                let backward = self.amended(amendment.clone());
                Ok(Narrowly::done(amendment, backward, added, Vec::new()))
            }
            EventsIntent::Remove { id } => {
                self.index(id).ok_or_else(|| no_event(id))?;
                let amendment = self.placing(Vec::new(), &[id]);
                Ok(self.amend_and_join(amendment, None, EventsIntent::Remove { id }))
            }
            EventsIntent::Move { id, at } => {
                let event = self.get(id).ok_or_else(|| no_event(id))?;
                let amendment = self.placing(
                    vec![Event {
                        at,
                        ..event.clone()
                    }],
                    &[],
                );
                Ok(self.amend_and_join(amendment, None, EventsIntent::Move { id, at }))
            }
            EventsIntent::WriteEvents { events, without } => {
                let Some((written, added)) = self.take_in_events(&events) else {
                    return Ok(Narrowly::Not(EventsIntent::WriteEvents { events, without }));
                };
                let amendment = self.placing(written, &without);
                let intent = EventsIntent::WriteEvents { events, without };
                Ok(self.amend_and_join(amendment, added, intent))
            }
            EventsIntent::Amend(amendment) => {
                let backward = self.amended((*amendment).clone());
                // ids it did not find here are another's to have repeated
                let brought = !backward.events.gone.is_empty()
                    || !backward.automation.gone.is_empty()
                    || backward
                        .events
                        .standing
                        .iter()
                        .any(|s| !s.is.automation.is_empty())
                    || amendment
                        .events
                        .standing
                        .iter()
                        .any(|s| !s.is.automation.is_empty());
                let sorted = self.events.is_sorted_by(|a, b| a.at.0 <= b.at.0);
                if !sorted || (brought && !self.ids_are_one_each()) {
                    self.amended(backward);
                    return Ok(Narrowly::Not(EventsIntent::Amend(amendment)));
                }
                Ok(Narrowly::done(*amendment, backward, None, Vec::new()))
            }
            whole => Ok(Narrowly::Not(whole)),
        }
    }

    /// **`amendment` applied, where no join is left saying what is no longer
    /// so** ([`articulation::prune`]) and it takes away no end of a slur
    /// ([`articulation::keep_over`]), which may reach any note: `intent` back,
    /// and the sequence as it was, where one is.
    fn amend_and_join(
        &mut self,
        amendment: Amendment,
        added: Option<u64>,
        intent: EventsIntent,
    ) -> Narrowly {
        let gone: Vec<u64> = amendment.events.gone.clone();
        if articulation::ends_on(self, &gone) {
            return Narrowly::Not(intent);
        }
        let backward = self.amended(amendment.clone());
        if articulation::is_stale(self) {
            self.amended(backward);
            return Narrowly::Not(intent);
        }
        Narrowly::done(amendment, backward, added, Vec::new())
    }

    /// **`events` with the ids they are held by**, and the first minted;
    /// `None` where more than that has to be reconciled: an id said twice or
    /// held by a curve, a held event whose curves are others, or many new ones.
    fn take_in_events(&mut self, events: &[Event]) -> Option<(Vec<Event>, Option<u64>)> {
        const FEW: usize = 8;
        let mut said = std::collections::HashSet::new();
        if !events.iter().all(|e| e.id == 0 || said.insert(e.id)) {
            return None;
        }
        let held: std::collections::HashMap<u64, &Event> = self
            .events
            .iter()
            .filter(|e| said.contains(&e.id))
            .map(|e| (e.id, e))
            .collect();
        let (mut written, mut new) = (Vec::with_capacity(events.len()), Vec::new());
        for event in events {
            match held.get(&event.id) {
                Some(was) => {
                    let mut ids: Vec<u64> = event.automation.iter().map(|c| c.id.0).collect();
                    ids.sort_unstable();
                    ids.dedup();
                    let known = |id: &u64| was.automation.iter().any(|c| c.id.0 == *id);
                    if ids.len() != event.automation.len() || !ids.iter().all(known) {
                        return None;
                    }
                }
                None => new.push(written.len()),
            }
            written.push(event.clone());
        }
        if new.len() > FEW || new.iter().any(|i| self.holder_of(written[*i].id).is_some()) {
            return None;
        }
        for i in &new {
            self.take_in_event(&mut written[*i]);
        }
        let added = new.first().map(|i| written[*i].id);
        Some((written, added))
    }

    /// Carries `intent` out on the whole sequence: what it added, and what it
    /// renumbered of what it brought in. Refused, it may leave the sequence
    /// part of the way.
    fn carry_out(
        &mut self,
        intent: EventsIntent,
    ) -> Result<(Option<u64>, Vec<Renumbered>), String> {
        let mut added = None;
        let mut renumbered = Vec::new();
        match intent {
            EventsIntent::SetEvents { events } => {
                let prior = self.holders();
                let lines = articulation::lines(self);
                // past every id the list states, so what is minted for it
                // is no id it already says
                let stated = events
                    .iter()
                    .flat_map(|e| std::iter::once(e.id).chain(e.automation.iter().map(|a| a.id.0)))
                    .max()
                    .unwrap_or(0);
                self.next_id = self.next_id.max(stated);
                self.events = self.identify(events);
                renumbered = self.repair(Some(&prior));
                self.sort();
                articulation::keep_over(self, &lines);
                articulation::prune(self);
            }
            EventsIntent::WriteEvents { events, without } => {
                let prior = self.holders();
                let lines = articulation::lines(self);
                let stated = events
                    .iter()
                    .flat_map(|e| std::iter::once(e.id).chain(e.automation.iter().map(|a| a.id.0)))
                    .max()
                    .unwrap_or(0);
                self.next_id = self.next_id.max(stated);
                let without: std::collections::HashSet<u64> = without.into_iter().collect();
                self.events.retain(|e| !without.contains(&e.id));
                let mut index: std::collections::HashMap<u64, usize> = self
                    .events
                    .iter()
                    .enumerate()
                    .map(|(i, e)| (e.id, i))
                    .collect();
                let mut arriving = Vec::new();
                let mut leaving = std::collections::HashSet::new();
                for mut event in events {
                    // an id said again is another event's
                    match index.remove(&event.id) {
                        Some(i) if self.events[i].at == event.at => self.events[i] = event,
                        Some(i) => {
                            leaving.insert(i);
                            arriving.push(event);
                        }
                        None => {
                            if event.id == 0 {
                                event.id = self.mint();
                                added = added.or(Some(event.id));
                            }
                            arriving.push(event);
                        }
                    }
                }
                let mut i = 0;
                self.events.retain(|_| {
                    i += 1;
                    !leaving.contains(&(i - 1))
                });
                self.events.extend(arriving);
                renumbered = self.repair(Some(&prior));
                self.sort();
                articulation::keep_over(self, &lines);
                articulation::prune(self);
            }
            EventsIntent::Add { mut event } => {
                self.take_in_event(&mut event);
                added = Some(event.id);
                // After every event at the same beat, so an add at a shared
                // onset keeps the order it was made in.
                let at = self.events.partition_point(|e| e.at.0 <= event.at.0);
                self.events.insert(at, event);
            }
            EventsIntent::Remove { id } => {
                let i = self.index(id).ok_or_else(|| no_event(id))?;
                let lines = articulation::lines(self);
                self.events.remove(i);
                articulation::keep_over(self, &lines);
                articulation::prune(self);
            }
            EventsIntent::Move { id, at } => {
                let i = self.index(id).ok_or_else(|| no_event(id))?;
                if self.events[i].at != at {
                    let mut event = self.events.remove(i);
                    event.at = at;
                    let at = self.events.partition_point(|e| e.at.0 <= event.at.0);
                    self.events.insert(at, event);
                }
                articulation::prune(self);
            }
            EventsIntent::Set { id, key, value } => {
                let i = self.index(id).ok_or_else(|| no_event(id))?;
                let mut keys = self.events[i].keys().clone();
                self.set_key_at(&mut keys, self.events[i].at.0, &key, value);
                self.events[i].data = Opaque(Value::Object(keys));
            }
            EventsIntent::Keys { id, data } => {
                let i = self.index(id).ok_or_else(|| no_event(id))?;
                self.events[i].data = data;
            }
            EventsIntent::Tempo { tempo_map } => self.tempo_map = tempo_map,
            EventsIntent::Midi { midi } => {
                if let Some(spec) = midi
                    && let Some(why) = self.unsayable(spec)
                {
                    return Err(why);
                }
                let was = self.format();
                self.midi = midi;
                // a sequence that is now written in MIDI says its lengths
                // and its joins as MIDI does
                if matches!(self.format(), Format::Midi(_)) {
                    if !matches!(was, Format::Midi(_)) {
                        self.lengths_in_midi();
                    }
                    articulation::said_in_midi(self);
                }
            }
            EventsIntent::Automation { mut automation } => {
                if let Some(why) = (self.midi).and_then(|s| s.refuses_channel(&automation.target.0))
                {
                    return Err(why);
                }
                automation.id = self.take_in_curve(automation.id, Holder::Curve)?;
                added = Some(automation.id.0);
                // **A channel group is edited as one**: the same lane on the
                // group's other channels takes the points this one was given.
                for other in self
                    .automation
                    .iter_mut()
                    .filter(|a| a.id != automation.id && same_group(a, &automation))
                {
                    other.points = automation.points.clone();
                }
                match self.automation.iter_mut().find(|a| a.id == automation.id) {
                    Some(held) => *held = automation,
                    None => self.automation.push(automation),
                }
            }
            EventsIntent::RemoveAutomation { curve } => {
                let i = self
                    .automation
                    .iter()
                    .position(|a| a.id == curve)
                    .ok_or_else(|| format!("the sequence holds no curve {}", curve.0))?;
                let removed = self.automation.remove(i);
                // and a group's lane goes with the group
                self.automation.retain(|a| !same_group(a, &removed));
            }
            EventsIntent::EventAutomation { id, mut automation } => {
                let i = self.index(id).ok_or_else(|| no_event(id))?;
                if let Some(why) = (self.midi).and_then(|s| s.refuses_note(&automation.target.0)) {
                    return Err(why);
                }
                automation.id = self.take_in_curve(automation.id, Holder::NoteCurve(id))?;
                added = Some(automation.id.0);
                let curves = &mut self.events[i].automation;
                match curves.iter_mut().find(|a| a.id == automation.id) {
                    Some(held) => *held = automation,
                    None => curves.push(automation),
                }
            }
            EventsIntent::RemoveEventAutomation { id, curve } => {
                let i = self.index(id).ok_or_else(|| no_event(id))?;
                let curves = &mut self.events[i].automation;
                let j = curves
                    .iter()
                    .position(|a| a.id == curve)
                    .ok_or_else(|| format!("event {id} holds no curve {}", curve.0))?;
                curves.remove(j);
            }
            EventsIntent::Markers { mut markers } => {
                if markers
                    .iter()
                    .any(|said| !said.0.0.is_finite() || said.0.0 < 0.0)
                {
                    return Err("a marker is on a beat of the sequence, from 0 on".into());
                }
                markers.sort_by(|a, b| a.0.0.total_cmp(&b.0.0));
                self.markers = markers
                    .into_iter()
                    .enumerate()
                    .map(|(i, said)| said.marker(NodeId(i as u64 + 1)))
                    .collect();
            }
            EventsIntent::SetParts { parts } => {
                if let Some(why) = part::refusal(&parts) {
                    return Err(why);
                }
                self.parts = parts;
            }
            EventsIntent::SetReading { reading } => self.set_reading(reading)?,
            EventsIntent::SetMeters { meters } => self.set_meters(meters)?,
            EventsIntent::Join { ids } => {
                articulation::join(self, &ids)?;
            }
            EventsIntent::Unjoin { ids } => {
                articulation::unjoin(self, &ids)?;
            }
            EventsIntent::Split { ids, at } => {
                let made = split::split(self, &ids, at.0)?;
                added = made.first().copied();
            }
            // A sequence derived here is numbered here, and what is checked
            // is only that it says each id once; the counter keeps climbing
            // past what this one handed out.
            EventsIntent::Realize { interpretation } => {
                let next_id = self.next_id;
                let markers = self.markers.clone();
                *self = self.realized(interpretation)?;
                // the instants it names are on its beats, which a reading
                // of its notes leaves where they were
                self.markers = markers;
                self.next_id = self.next_id.max(next_id);
                renumbered = self.repair(None);
            }
            EventsIntent::ToNotation {
                reading,
                writing,
                interpretation,
            } => {
                let next_id = self.next_id;
                let markers = self.markers.clone();
                *self = self.notated(reading, writing, interpretation)?;
                self.markers = markers;
                self.next_id = self.next_id.max(next_id);
                renumbered = self.repair(None);
            }
            EventsIntent::AutomationToEvents { curve } => {
                self.automation_to_events(curve)?;
            }
            EventsIntent::EventsToAutomation { target, channel } => {
                added = Some(self.events_to_automation(&target.0, channel)?);
            }
            EventsIntent::Amend(amendment) => {
                self.amended(*amendment);
                renumbered = self.repair(None);
                self.sort();
            }
            EventsIntent::Restore { sequence } => {
                // Everything as it was but the counter, which only climbs: an
                // id a later edit could still name is never handed out again.
                // It replaces everything, so what is checked is only that it
                // says each id once: a sequence a history restores is one it
                // held and comes back as it was, and one a caller hands over
                // whole is repaired.
                let next_id = self.next_id.max(sequence.next_id);
                *self = *sequence;
                self.next_id = next_id;
                renumbered = self.repair(None);
                self.sort();
            }
        }
        Ok((added, renumbered))
    }
}

/// What came of an edit tried on what it names.
enum Narrowly {
    /// It is made.
    Done(Change),
    /// It is not, and the sequence is as it was but for its counter.
    Not(EventsIntent),
}

impl Narrowly {
    fn done(
        forward: Amendment,
        backward: Amendment,
        added: Option<u64>,
        renumbered: Vec<Renumbered>,
    ) -> Self {
        Self::Done(Change {
            applied: !forward.is_empty(),
            added,
            renumbered,
            forward: EventsIntent::amend(forward),
            backward: EventsIntent::amend(backward),
        })
    }
}

/// A sequence as a MIDI file holds it: the messages at their ticks, and the
/// tempo marks as `(tick, microseconds per quarter note)`.
pub type Midi = (Vec<(u32, Vec<u8>)>, Vec<(u32, u32)>);

/// **Which MIDI specification a sequence is written for**: what its curves
/// can say, per note and per channel, and so what a file of it and a MIDI
/// destination hear.
///
/// A control acts on a channel or on one note, and the three specs differ in
/// the second: **MIDI 1.0** has one per-note message, poly pressure; **MPE**
/// spends a member channel on each note so its channel's bend, pressure and
/// CC 74 (timbre) are the note's; **MIDI 2.0** says per-note pitch bend, poly
/// pressure and per-note controllers natively. Per channel all three say a
/// CC, the bend, channel pressure and timbre (CC 74) -- and none says a bare
/// `control`, which is a def's name and has no MIDI spelling. A sequence with
/// no spec is one for the server, where any curve is legal. (MIDI 1.0 and 2.0
/// are protocols and MPE a specification over them, so the name is the word
/// that covers the three.)
///
/// Written `"1.0"`, `"2.0"`, or `{"mpe": {"upper": false, "members": 15}}` --
/// the zone: lower (master channel 1) or upper (16), and its member count.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MidiSpec {
    /// MIDI 1.0: one channel's messages, poly pressure the only per-note one.
    #[serde(rename = "1.0")]
    Midi1,
    /// MPE, over MIDI 1.0: a zone whose member channels are one note each.
    #[serde(rename = "mpe")]
    Mpe {
        /// The upper zone (master channel 16) rather than the lower (1).
        #[serde(default)]
        upper: bool,
        /// How many member channels the zone has.
        #[serde(default = "fifteen")]
        members: u8,
    },
    /// MIDI 2.0: per-note messages of its own.
    #[serde(rename = "2.0")]
    Midi2,
}

fn fifteen() -> u8 {
    15
}

/// What a curve's target drives, as MIDI can name it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CurveKind {
    /// A controller by number (`{"cc": n}`).
    Cc(u8),
    /// The pitch bend (`{"bend": ...}`).
    Bend,
    /// Pressure: channel pressure over a channel, poly pressure over a note.
    Pressure,
    /// MPE's third dimension, CC 74 (`{"timbre": ...}`).
    Timbre,
    /// A def's control and nothing MIDI names (`{"control": name}` alone).
    Control,
}

impl CurveKind {
    /// What `target` drives. A `cc` is named first, since a curve over one
    /// that also names the control it reaches is still that CC to MIDI.
    pub fn of(target: &Value) -> Self {
        let has = |key: &str| target.get(key).is_some();
        if let Some(cc) = target.get("cc").and_then(Value::as_f64) {
            CurveKind::Cc(cc.clamp(0.0, 127.0) as u8)
        } else if has("bend") {
            CurveKind::Bend
        } else if has("pressure") {
            CurveKind::Pressure
        } else if has("timbre") {
            CurveKind::Timbre
        } else {
            CurveKind::Control
        }
    }
}

impl Automation<Beat> {
    /// **Whether a stream over `target` is this curve's**: the same function of
    /// the same channel, however its number is written. A curve that names no
    /// channel is every channel's. What drives a control is the same curve only
    /// with the same target.
    pub fn is_over(&self, target: &Value) -> bool {
        let kind = CurveKind::of(target);
        let channel = |target: &Value| target.get("channel").and_then(Value::as_f64);
        let held = channel(&self.target.0);
        CurveKind::of(&self.target.0) == kind
            && (held.is_none() || held == channel(target))
            && (kind != CurveKind::Control || self.target.0 == *target)
    }

    /// The points a stream's messages said, without the one that says where it
    /// rested before the first of them.
    pub fn said(&self) -> impl Iterator<Item = &Point<Beat>> {
        let rest = midi::resting(CurveKind::of(&self.target.0));
        self.points
            .iter()
            .filter(move |p| !midi::is_unsaid(p, rest))
    }

    /// The curve, with a point where its stream rests before the first message
    /// when that comes later than its start and MIDI says where that is.
    #[must_use]
    pub fn from_rest(mut self) -> Self {
        self.points = midi::rested(&self.target.0, self.points);
        self
    }
}

impl MidiSpec {
    /// **Whether a curve over a channel with this target can be said.** Under
    /// MPE a note's bend, pressure and timbre are said on the note's own
    /// channel, so what is left to a channel is the master channel's
    /// controllers.
    pub fn says_channel(&self, target: &Value) -> bool {
        match (self, CurveKind::of(target)) {
            (_, CurveKind::Control) => false,
            (MidiSpec::Mpe { .. }, kind) => matches!(kind, CurveKind::Cc(_)),
            _ => true,
        }
    }

    /// Whether a curve over one note with this target can be said.
    pub fn says_note(&self, target: &Value) -> bool {
        match (self, CurveKind::of(target)) {
            (_, CurveKind::Control) => false,
            (MidiSpec::Midi1, kind) => kind == CurveKind::Pressure,
            (MidiSpec::Mpe { .. }, kind) => !matches!(kind, CurveKind::Cc(_)),
            (MidiSpec::Midi2, _) => true,
        }
    }

    /// How the spec is named to a reader: `MIDI 1.0`, `MPE`, `MIDI 2.0`.
    pub fn label(&self) -> &'static str {
        match self {
            MidiSpec::Midi1 => "MIDI 1.0",
            MidiSpec::Mpe { .. } => "MPE",
            MidiSpec::Midi2 => "MIDI 2.0",
        }
    }

    /// Why a curve over a channel with this target cannot be said, where it
    /// cannot.
    #[must_use]
    pub fn refuses_channel(&self, target: &Value) -> Option<String> {
        (!self.says_channel(target)).then(|| self.refusal("a curve of the sequence", target))
    }

    /// Why a curve over one note with this target cannot be said, where it
    /// cannot.
    #[must_use]
    pub fn refuses_note(&self, target: &Value) -> Option<String> {
        (!self.says_note(target)).then(|| self.refusal("a note's curve", target))
    }

    /// Why `what` over `target` cannot be said in this spec.
    fn refusal(&self, what: &str, target: &Value) -> String {
        let kind = match CurveKind::of(target) {
            CurveKind::Cc(n) => format!("CC {n}"),
            CurveKind::Bend => "bend".into(),
            CurveKind::Pressure => "pressure".into(),
            CurveKind::Timbre => "timbre".into(),
            CurveKind::Control => "a control with no MIDI spelling".into(),
        };
        format!("{what} over {kind} has no {} spelling", self.label())
    }
}

impl EventSequence {
    /// Why `spec` cannot say the sequence: the first curve it holds that has
    /// no spelling there.
    #[must_use]
    pub fn unsayable(&self, spec: MidiSpec) -> Option<String> {
        let mut channels = self.automation.iter();
        let mut notes = self.events.iter().flat_map(|e| &e.automation);
        channels
            .find_map(|c| spec.refuses_channel(&c.target.0))
            .or_else(|| notes.find_map(|c| spec.refuses_note(&c.target.0)))
    }
}

/// Whether two curves are one **channel group**'s: each names the same
/// `group` in its target, and they aim at the same thing but for the channel
/// -- the lanes a render writes for a staff of several voices.
fn same_group(a: &Automation<Beat>, b: &Automation<Beat>) -> bool {
    let (Some(x), Some(y)) = (a.target.0.as_object(), b.target.0.as_object()) else {
        return false;
    };
    let Some(group) = x.get("group").filter(|g| !g.is_null()) else {
        return false;
    };
    if y.get("group") != Some(group) {
        return false;
    }
    let but_channel = |m: &serde_json::Map<String, Value>| {
        m.iter()
            .filter(|(k, _)| k.as_str() != "channel")
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect::<std::collections::BTreeMap<_, _>>()
    };
    but_channel(x) == but_channel(y)
}

fn no_event(id: u64) -> String {
    format!("the sequence holds no event {id}")
}

/// What an edit did.
#[derive(Debug, Clone, PartialEq)]
pub struct Change {
    /// Whether the sequence changed.
    pub applied: bool,
    /// The id an [`EventsIntent::Add`] gave its event, or a
    /// [`EventsIntent::Automation`] or [`EventsIntent::EventAutomation`] its curve.
    pub added: Option<u64>,
    /// The ids of what the edit brought in that named something else, and
    /// the ones they were given (see `ids`).
    pub renumbered: Vec<Renumbered>,
    /// **The edit as it landed**: what it changed, as it is now, with the ids
    /// it minted. It is what is recorded, so a redo does what was done and
    /// brings back the same events.
    pub forward: EventsIntent,
    /// The edit that puts the sequence back as it was.
    pub backward: EventsIntent,
}

/// A sequence's edit as a history carries it.
pub fn payload(intent: &EventsIntent) -> Opaque {
    Opaque(serde_json::to_value(intent).unwrap_or(Value::Null))
}

/// Why a payload that does not read is refused.
pub(crate) const UNREAD: &str = "not an edit written in this sequence's vocabulary";

impl Editable for EventSequence {
    fn apply(&mut self, payload: &Opaque) -> Applied {
        let Ok(intent) = serde_json::from_value::<EventsIntent>(payload.0.clone()) else {
            return Applied::refused(crate::events::payload(&self.state()), UNREAD);
        };
        match self.edit(intent) {
            Ok(change) => Applied {
                effective: crate::events::payload(&change.forward),
                applied: change.applied,
                reason: ids::describe(&change.renumbered),
                stale: false,
            },
            Err(reason) => Applied::refused(crate::events::payload(&self.state()), reason),
        }
    }

    /// What puts back what `payload` is about to change, read by making the
    /// edit on a copy: whoever applies it too asks [`EventSequence::edit`],
    /// which answers both.
    fn current(&self, payload: &Opaque) -> Option<Opaque> {
        let edited = serde_json::from_value::<EventsIntent>(payload.0.clone())
            .map_err(|e| e.to_string())
            .and_then(|intent| self.clone().edit(intent));
        Some(match edited {
            Ok(change) => crate::events::payload(&change.backward),
            Err(_) => crate::events::payload(&self.state()),
        })
    }

    fn coalesce_key(&self, payload: &Opaque) -> Option<String> {
        coalesce_key(payload)
    }
}

/// What makes two edits to a sequence *the same thing done the same way*: the
/// same verb on the same event -- a note dragged across the grid is one undo
/// when the caller says the hand did not stop. A whole-list edit names no
/// event, so any two coalesce, as they always have.
pub fn coalesce_key(payload: &Opaque) -> Option<String> {
    let intent = serde_json::from_value::<EventsIntent>(payload.0.clone()).ok()?;
    Some(match intent {
        EventsIntent::Move { id, .. } => format!("{EVENTS}:move:{id}"),
        EventsIntent::Set { id, key, .. } => format!("{EVENTS}:set:{id}:{key}"),
        EventsIntent::Keys { id, .. } => format!("{EVENTS}:keys:{id}"),
        EventsIntent::Tempo { .. } => format!("{EVENTS}:tempo"),
        EventsIntent::Automation { automation } => {
            format!("{EVENTS}:automation:{}", automation.id.0)
        }
        EventsIntent::EventAutomation { id, automation } => {
            format!("{EVENTS}:event:{id}:automation:{}", automation.id.0)
        }
        EventsIntent::SetEvents { .. } | EventsIntent::Restore { .. } => EVENTS.to_string(),
        EventsIntent::Amend(amendment) => format!("{EVENTS}:amend:{}", amend::touched(&amendment)),
        EventsIntent::WriteEvents { .. }
        | EventsIntent::Add { .. }
        | EventsIntent::Remove { .. }
        | EventsIntent::RemoveAutomation { .. }
        | EventsIntent::RemoveEventAutomation { .. }
        | EventsIntent::Markers { .. }
        | EventsIntent::Midi { .. }
        | EventsIntent::SetParts { .. }
        | EventsIntent::SetReading { .. }
        | EventsIntent::SetMeters { .. }
        | EventsIntent::Join { .. }
        | EventsIntent::Unjoin { .. }
        | EventsIntent::Split { .. }
        | EventsIntent::Realize { .. }
        | EventsIntent::ToNotation { .. }
        | EventsIntent::AutomationToEvents { .. }
        | EventsIntent::EventsToAutomation { .. } => return None,
    })
}

/// **One verb of a sequence, as JSON** -- the door a client's handle speaks
/// through, the same over the C ABI and wasm. `request` is `{"verb": ...}`:
///
/// - `"state"`: the sequence, whole.
/// - `"len"`: `{"len": n}`.
/// - `"duration"`: `{"duration": beats}`, where the last event stops sounding.
/// - `"markers"`: `{"markers": [[beat, name, color]]}`, the markers in the
///   order of their beats, `name` null for one with none and `color` null
///   for one its place on the ruler colours.
/// - `"meters"`: `{"meters": [{"measure", "count", "unit"}]}`, the meters it
///   is counted by, none where it states none.
/// - `"midi"` with `ppq`: `{"events": [[tick, [bytes]]], "tempo": [[tick,
///   micros]], "markers": [[tick, text]], "meters": [[tick, count, unit]],
///   "key": sharps}` -- what a file writer takes ([`EventSequence::to_midi`],
///   [`EventSequence::midi_markers`], [`EventSequence::midi_meters`],
///   [`EventSequence::midi_key`]).
/// - `"loadmidi"` with `ppq`, `events`, `tempo`, `markers`, `meters` and `key`
///   as a reader gives them: the sequence becomes the one the file holds
///   ([`EventSequence::from_midi`], [`EventSequence::read_midi_markers`],
///   [`EventSequence::read_midi_meters`], [`EventSequence::read_midi_key`]),
///   answering `{"len": n}`.
/// - `"ump"` with `ppq`: `{"events": [[tick, [words]]]}` -- the packets a
///   MIDI 2.0 clip writer takes ([`EventSequence::to_ump`]).
/// - `"loadump"` with `ppq` and `events` as a clip reader gives them: the
///   sequence becomes the one the clip holds ([`EventSequence::from_ump`]),
///   answering `{"len": n}`.
/// - `"event"` with `id`: the event, or `null`.
/// - `"ids"`: `{"ids": [id]}`, the events' ids in beat order -- of those at
///   exactly `at`, when it is given, or of those in the half-open window
///   `[from, to)`, either end left open when it is not.
/// - `"rows"` with `keys`: `{"rows": [[value]]}`, the sequence as plain data
///   -- a row per event, each the values of `keys` in their order
///   ([`rows::rows`]); with `"line": true`, as one line played back to back
///   ([`rows::line`]).
/// - `"loadrows"` with `keys` and `rows`: the sequence becomes the one those
///   rows say ([`rows::from_rows`]), answering `{"len": n}`.
/// - `"separate"` with `by` (`"voice"`, `"staff"` or `"channel"`):
///   `{"parts": [sequence]}`, a sequence for each ([`rows::separate`]).
/// - `"pitchline"`: `{"runs": [{"notes": [id], "points": [[beat, midinote]]}]}`,
///   the pitch each line sounds over time, a run from each attack
///   ([`sounding::pitch_runs`]).
/// - `"parts"`: `{"parts": [part], "stated": bool}`, the parts as they are
///   read ([`EventSequence::parts_read`]) and whether the sequence states
///   them or they are derived.
/// - `"automation"`: `{"automation": [curve]}`, the sequence's curves -- or,
///   with `id`, that event's, and `null` when it holds no such event.
/// - `"notated"` with `reading`, `writing` and `interpretation`, each
///   optional: `{"sequence"}`, the sequence written as the page it reads as
///   ([`EventSequence::notated`]), changing nothing -- what a conversion
///   into a copy takes -- or `{"error"}`.
/// - `"format"`: `{"format": name}`, what the sequence is written as
///   ([`EventSequence::format`], [`Format::name`]).
/// - `"asmidi"` with `midi`, a spec as the sequence writes one (`"1.0"`,
///   `"2.0"`, `{"mpe": {...}}`): `{"sequence"}`, a copy of the sequence as its
///   performance written for that spec ([`EventSequence::as_midi`]), changing
///   nothing -- or `{"error"}`.
/// - `"asevents"`: `{"sequence"}`, a copy of the sequence as its performance
///   for the server ([`EventSequence::as_events`]), changing nothing.
/// - `"apply"` with `intent`: the edit applied, answering `{"applied",
///   "forward", "current"}` -- `forward` the edit as it landed, with the ids it
///   minted, which a redo applies, and `current` the one that puts it back
///   ([`Change`]) -- plus `"id"` for an add, or `{"error"}` when refused. With
///   `"inverse": false` it leaves both out, for a caller that records nothing.
///
/// A request that does not read answers `{"error": ...}`.
///
/// [`mutates`] says which requests change the sequence, for a door that has to
/// keep a sizing pass from changing anything.
pub fn call_json(sequence: &mut EventSequence, request: &str) -> String {
    let Ok(request) = serde_json::from_str::<Value>(request) else {
        return json!({"error": "the request is not JSON"}).to_string();
    };
    let answer = match request.get("verb").and_then(Value::as_str) {
        Some("state") => serde_json::to_value(&*sequence).unwrap_or(Value::Null),
        Some("len") => json!({"len": sequence.events.len()}),
        Some("duration") => json!({"duration": sequence.duration()}),
        Some("markers") => json!({"markers": sequence.markers_said()}),
        Some("meters") => json!({"meters": sequence.meters()}),
        Some("midi") => {
            let ppq = request.get("ppq").and_then(Value::as_u64).unwrap_or(480) as u16;
            let (events, tempo) = sequence.to_midi(ppq);
            json!({
                "events": events.iter().map(|(t, b)| json!([t, b])).collect::<Vec<_>>(),
                "tempo": tempo,
                "markers": sequence.midi_markers(ppq),
                "meters": sequence.midi_meters(ppq),
                "key": sequence.midi_key(),
            })
        }
        Some("loadmidi") => {
            let ppq = request.get("ppq").and_then(Value::as_u64).unwrap_or(480) as u16;
            let pairs = |key: &str| -> Vec<Value> {
                request
                    .get(key)
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default()
            };
            let events: Vec<(u32, Vec<u8>)> = pairs("events")
                .iter()
                .filter_map(|e| {
                    let tick = e.get(0)?.as_u64()? as u32;
                    let bytes = e
                        .get(1)?
                        .as_array()?
                        .iter()
                        .filter_map(Value::as_u64)
                        .map(|b| b as u8)
                        .collect();
                    Some((tick, bytes))
                })
                .collect();
            let tempo: Vec<(u32, u32)> = pairs("tempo")
                .iter()
                .filter_map(|m| Some((m.get(0)?.as_u64()? as u32, m.get(1)?.as_u64()? as u32)))
                .collect();
            let marks: Vec<(u32, String)> = pairs("markers")
                .iter()
                .filter_map(|m| Some((m.get(0)?.as_u64()? as u32, m.get(1)?.as_str()?.into())))
                .collect();
            let meters: Vec<(u32, u32, u32)> = pairs("meters")
                .iter()
                .filter_map(|m| {
                    let number = |i: usize| m.get(i)?.as_u64().map(|n| n as u32);
                    Some((number(0)?, number(1)?, number(2)?))
                })
                .collect();
            match EventSequence::from_midi(ppq, &events, &tempo) {
                Ok(mut read) => {
                    read.read_midi_markers(ppq, &marks);
                    read.read_midi_meters(ppq, &meters);
                    let key = request.get("key").and_then(Value::as_i64);
                    read.read_midi_key(key.and_then(|n| i32::try_from(n).ok()));
                    *sequence = read;
                    json!({"len": sequence.events.len()})
                }
                Err(error) => json!({ "error": error }),
            }
        }
        Some("ump") => {
            let ppq = request.get("ppq").and_then(Value::as_u64).unwrap_or(480) as u16;
            let packets = sequence.to_ump(ppq);
            json!({"events": packets.iter().map(|(t, w)| json!([t, w])).collect::<Vec<_>>()})
        }
        Some("loadump") => {
            let ppq = request.get("ppq").and_then(Value::as_u64).unwrap_or(480) as u16;
            let packets: Vec<(u32, Vec<u32>)> = request
                .get("events")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|e| {
                    let tick = e.get(0)?.as_u64()? as u32;
                    let words = e
                        .get(1)?
                        .as_array()?
                        .iter()
                        .filter_map(Value::as_u64)
                        .map(|w| w as u32)
                        .collect();
                    Some((tick, words))
                })
                .collect();
            match EventSequence::from_ump(ppq, &packets) {
                Ok(read) => {
                    *sequence = read;
                    json!({"len": sequence.events.len()})
                }
                Err(error) => json!({ "error": error }),
            }
        }
        Some("event") => {
            let id = request.get("id").and_then(Value::as_u64).unwrap_or(0);
            serde_json::to_value(sequence.get(id)).unwrap_or(Value::Null)
        }
        Some("ids") => {
            let bound = |key: &str| request.get(key).and_then(Value::as_f64);
            let ids: Vec<u64> = match bound("at") {
                Some(at) => sequence
                    .events
                    .iter()
                    .filter(|e| e.at.0 == at)
                    .map(|e| e.id)
                    .collect(),
                None => {
                    let (from, to) = (bound("from"), bound("to"));
                    sequence
                        .events
                        .iter()
                        .filter(|e| from.is_none_or(|f| e.at.0 >= f))
                        .filter(|e| to.is_none_or(|t| e.at.0 < t))
                        .map(|e| e.id)
                        .collect()
                }
            };
            json!({ "ids": ids })
        }
        Some("rows") => {
            let keys = words(&request, "keys");
            let line = request.get("line").and_then(Value::as_bool) == Some(true);
            let read = if line {
                rows::line(sequence, &keys)
            } else {
                rows::rows(sequence, &keys)
            };
            json!({ "rows": read })
        }
        Some("loadrows") => {
            let keys = words(&request, "keys");
            let written = request
                .get("rows")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            match rows::from_rows(&keys, &written) {
                Ok(read) => {
                    *sequence = read;
                    json!({"len": sequence.events.len()})
                }
                Err(error) => json!({ "error": error }),
            }
        }
        Some("separate") => {
            let by = request.get("by").and_then(Value::as_str).unwrap_or("voice");
            match rows::By::parse(by) {
                Some(by) => json!({ "parts": rows::separate(sequence, by) }),
                None => json!({"error": format!(
                    "a sequence is separated by \"voice\", \"staff\" or \"channel\", not by {by:?}"
                )}),
            }
        }
        Some("pitchline") => json!({
            "runs": sounding::pitch_runs(sequence)
                .into_iter()
                .map(|run| json!({"notes": run.notes, "points": run.points}))
                .collect::<Vec<_>>(),
        }),
        Some("parts") => json!({
            "parts": sequence.parts_read(),
            "stated": !sequence.parts.is_empty(),
        }),
        Some("notated") => {
            let field = |key: &str| request.get(key).cloned().filter(|v| !v.is_null());
            let writing = match field("writing").map(serde_json::from_value::<Writing>) {
                Some(Ok(writing)) => Some(writing),
                Some(Err(why)) => {
                    return json!({"error": format!("the writing could not be read: {why}")})
                        .to_string();
                }
                None => None,
            };
            match sequence.notated(field("reading"), writing, field("interpretation")) {
                Ok(notated) => json!({ "sequence": notated }),
                Err(error) => json!({ "error": error }),
            }
        }
        Some("format") => json!({"format": sequence.format().name()}),
        Some("asevents") => json!({ "sequence": sequence.as_events() }),
        Some("asmidi") => {
            match serde_json::from_value::<MidiSpec>(
                request.get("midi").cloned().unwrap_or(Value::Null),
            ) {
                Ok(spec) => match sequence.as_midi(spec) {
                    Ok(copy) => json!({ "sequence": copy }),
                    Err(error) => json!({ "error": error }),
                },
                Err(why) => json!({"error": format!("not a MIDI spec: {why}")}),
            }
        }
        Some("automation") => match request.get("id").and_then(Value::as_u64) {
            Some(id) => sequence
                .get(id)
                .map_or(Value::Null, |e| json!({ "automation": e.automation })),
            None => json!({ "automation": sequence.automation }),
        },
        Some("apply") => {
            let intent = request.get("intent").cloned().unwrap_or(Value::Null);
            let inverse = request
                .get("inverse")
                .and_then(Value::as_bool)
                .unwrap_or(true);
            match serde_json::from_value::<EventsIntent>(intent) {
                Ok(intent) => match sequence.edit(intent) {
                    Ok(change) => {
                        let mut answer = json!({ "applied": change.applied });
                        if inverse {
                            answer["forward"] = payload(&change.forward).0;
                            answer["current"] = payload(&change.backward).0;
                        }
                        if let Some(id) = change.added {
                            answer["id"] = json!(id);
                        }
                        answer
                    }
                    Err(error) => json!({ "error": error }),
                },
                Err(error) => json!({"error": format!("not an edit of a sequence: {error}")}),
            }
        }
        other => json!({"error": format!("no sequence verb {other:?}")}),
    };
    answer.to_string()
}

/// The list of words a request holds under `key`.
fn words(request: &Value, key: &str) -> Vec<String> {
    request
        .get(key)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect()
}

/// Whether `request` is a verb that changes the sequence (`apply`,
/// `loadmidi`, `loadump`, `loadrows`). Every other verb reads.
pub fn mutates(request: &str) -> bool {
    serde_json::from_str::<Value>(request)
        .ok()
        .and_then(|r| r.get("verb").and_then(Value::as_str).map(str::to_owned))
        .is_some_and(|verb| matches!(verb.as_str(), "apply" | "loadmidi" | "loadump" | "loadrows"))
}

/// **A note's channel**: its `channel` key, `0` where it names none. What
/// every reading of an event's channel reads it with.
#[must_use]
pub fn channel_of(keys: &Map<String, Value>) -> i64 {
    keys.get("channel").and_then(Value::as_f64).unwrap_or(0.0) as i64
}

pub mod amend;
pub use amend::Amendment;
pub mod articulation;
pub mod counted;
pub mod format;
pub use format::Format;
pub mod ids;
pub use ids::{Holder, Renumbered};
mod midi;
pub use midi::{Spoken, spoken};
pub mod part;
pub use part::{Part, Polyphony, Writing, Zone};
#[cfg(feature = "notation")]
pub mod conversion;
pub mod reading;
#[cfg(feature = "notation")]
pub mod realize;
mod rests;
pub mod rows;
mod scopes;
#[cfg(feature = "notation")]
pub mod score;
pub mod sounding;
pub mod split;
#[cfg(feature = "notation")]
pub mod transcription;
#[cfg(feature = "notation")]
pub mod writeback;

#[cfg(test)]
mod tests;
