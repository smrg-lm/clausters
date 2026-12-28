//! **The format a sequence is written in**, and the conversions between
//! formats, each a copy.
//!
//! A sequence is edited as a file of one format: MIDI 1.0, MPE, MIDI 2.0,
//! notation, or a sequence for the server, which is what a pattern renders.
//! Each holds what the others do not -- a page's written values and voices, a
//! performance's joins, a note's own curves in the specs that say them -- so a
//! view never switches a sequence from one to another: the sequence states its
//! format ([`EventSequence::format`]), and going to another is a conversion
//! into a new sequence, the one it was made from left as it was
//! ([`EventSequence::as_midi`], [`EventSequence::as_events`], and
//! [`EventSequence::notated`] for the page).
//!
//! **A note has two lengths, and a format says which it holds.** `dur` is what
//! is written, the time from its attack to the next, and `sustain` is what
//! sounds, in beats. A page is written with the first and derives the second;
//! a sequence for the server holds both; MIDI holds the second alone, from the
//! note on to the note off. A conversion keeps every length the format it goes
//! to can hold, and an edit writes the lengths of the format it is made in.

use clausters_core::events::event::dynamics::Scale;
use clausters_core::events::event::render::{self, Type};
use serde_json::{Map, Value};

use super::{EventSequence, MidiSpec};

/// **What a sequence is written as.**
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    /// A page: its notes say their written values, staves and voices, and
    /// what they sound is derived from them.
    Notation,
    /// A performance written for one MIDI spec.
    Midi(MidiSpec),
    /// A sequence of events for the server: what a pattern renders, each note
    /// with its written length and what it sounds, no MIDI spec stated and
    /// every curve legal.
    Events,
}

impl Format {
    /// **The format's name**, as both clients spell it: `"notation"`,
    /// `"1.0"`, `"mpe"`, `"2.0"` or `"events"`.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Format::Notation => "notation",
            Format::Midi(MidiSpec::Midi1) => "1.0",
            Format::Midi(MidiSpec::Mpe { .. }) => "mpe",
            Format::Midi(MidiSpec::Midi2) => "2.0",
            Format::Events => "events",
        }
    }
}

/// The keys that state what a note sounds, one of which a note keeps when its
/// written pitches are left out.
const SOUNDING_PITCH: &[&str] = &["midinote", "freq", "degree", "note"];

/// The keys that say how long a note is written.
const WRITTEN_LENGTH: [&str; 2] = ["dur", "value"];

/// The keys a note's `sustain` is derived from where it states none.
const DERIVING_LENGTH: [&str; 3] = ["dur", "legato", "stretch"];

/// **A note's level said as the velocity it is struck at** on `scale`, beside
/// the amplitude it is played at. One that states a velocity keeps it.
pub(super) fn struck(keys: &mut Map<String, Value>, scale: &Scale) {
    if keys.contains_key("velocity") {
        return;
    }
    let velocity = scale.velocity_of(render::level_of(keys).amp());
    keys.insert("velocity".into(), velocity.round().clamp(1.0, 127.0).into());
}

impl EventSequence {
    /// **The format the sequence states**: notation when it is written as a
    /// page, else the MIDI spec it is written for, else [`Format::Events`].
    /// What its events hold does not decide it.
    #[must_use]
    pub fn format(&self) -> Format {
        if self.page {
            return Format::Notation;
        }
        self.midi.map_or(Format::Events, Format::Midi)
    }

    /// **A copy of the sequence as its performance, written for `spec`**:
    /// every notation key of its events (`clausters_core::events::event::notation`)
    /// and its `notation` section left out, and what sounds kept -- a note
    /// that sounded its written pitch states it as a `midinote`, and its
    /// length is its `sustain` alone, stated where its `dur` said it. MIDI has no
    /// join, so a join into the same pitch is one note and every other join
    /// is an attack (`super::articulation::said_in_midi`). A page's level is
    /// the velocity of the dynamic it is at
    /// (`clausters_core::events::event::dynamics`). This sequence is not
    /// changed.
    ///
    /// # Errors
    /// When a curve the sequence holds has no spelling in `spec`, as
    /// [`super::EventsIntent::Midi`] refuses one.
    pub fn as_midi(&self, spec: MidiSpec) -> Result<Self, String> {
        let mut copy = self.performed();
        if self.page {
            copy.levels_struck();
        }
        copy.lengths_in_midi();
        super::articulation::said_in_midi(&mut copy);
        if let Some(why) = copy.unsayable(spec) {
            return Err(why);
        }
        copy.midi = Some(spec);
        Ok(copy)
    }

    /// **A copy of the sequence as its performance for the server**: a page's
    /// notation left out as [`EventSequence::as_midi`] leaves it, no MIDI spec
    /// stated, and both lengths of each note kept -- the written one as its
    /// `dur`, which a note from MIDI does not have -- with its joins and its
    /// curves. This sequence is not changed.
    #[must_use]
    pub fn as_events(&self) -> Self {
        let mut copy = self.performed();
        copy.midi = None;
        copy
    }

    /// **The sequence as a MIDI file of `spec` says it**: its performance
    /// ([`EventSequence::as_midi`]) without the curves the spec has no word
    /// for, where a conversion refuses them. What goes is
    /// [`EventSequence::left_out_in_midi`].
    #[must_use]
    pub fn said_in_midi(&self, spec: MidiSpec) -> Self {
        let mut said = self.clone();
        said.automation.retain(|c| spec.says_channel(&c.target.0));
        for event in &mut said.events {
            event.automation.retain(|c| spec.says_note(&c.target.0));
        }
        // with no curve left that it refuses, it is said
        said.as_midi(spec).unwrap_or(said)
    }

    /// **What a MIDI file of `spec` leaves out of the sequence**, a clause
    /// each: its notation, the defs its notes play, the joins between
    /// pitches, the curves the spec has no word for, the ramps of its tempo.
    #[must_use]
    pub fn left_out_in_midi(&self, spec: MidiSpec) -> Vec<String> {
        let mut out = Vec::new();
        let notation = clausters_core::events::event::notation::names();
        let written = |event: &super::Event| {
            (event.keys().keys()).any(|key| notation.contains(&key.as_str()))
        };
        if self.page || self.events.iter().any(written) {
            out.push("its notation".to_string());
        }
        out.extend(self.defs_said());
        let mut held = self.clone();
        #[cfg(feature = "notation")]
        super::articulation::held_on(&mut held);
        held.events.retain(|e| e.keys().contains_key("joins"));
        if !held.events.is_empty() {
            out.push("the joins between its notes".to_string());
        }
        let channels = self
            .automation
            .iter()
            .map(|c| spec.says_channel(&c.target.0));
        let notes = (self.events.iter())
            .flat_map(|e| &e.automation)
            .map(|c| spec.says_note(&c.target.0));
        match channels.chain(notes).filter(|said| !said).count() {
            0 => {}
            1 => out.push(format!("a curve {} has no word for", spec.label())),
            n => out.push(format!("{n} curves {} has no word for", spec.label())),
        }
        let ramps = |b: &clausters_core::timing::tempomap::Breakpoint| !b.curve.is_step();
        if self.tempo_played().breakpoints().iter().any(ramps) {
            out.push("the ramps of its tempo, written as steps".to_string());
        }
        out
    }

    /// The defs its notes play and the keys given to them, where a note names
    /// any: what no file but the sequence's own says.
    pub(super) fn defs_said(&self) -> Option<String> {
        let notation = clausters_core::events::event::notation::names();
        let of_a_def = |(key, value): (&String, &Value)| match key.as_str() {
            "instrument" => value.as_str().is_some_and(|def| def != "default"),
            "amp" | "freq" | "pan" | "channel" | "release_velocity" => false,
            key => {
                !render::RESERVED.contains(&key)
                    && !notation.contains(&key)
                    && !SOUNDING_PITCH.contains(&key)
            }
        };
        (self.events.iter())
            .any(|event| event.keys().iter().any(of_a_def))
            .then(|| "the defs its notes play and the keys they give them".to_string())
    }

    /// **`beats` written as what a note sounds**, in the sequence's format: its
    /// `sustain`, and in MIDI no other length, so one written beside it goes.
    pub fn sound_for(&self, keys: &mut Map<String, Value>, beats: f64) {
        render::set_key(keys, "sustain", beats.into());
        if matches!(self.format(), Format::Midi(_)) {
            for key in WRITTEN_LENGTH {
                keys.remove(key);
            }
        }
    }

    /// **Each note's level as MIDI says it**, for a page: the velocity of the
    /// dynamic it is at, where the note states none.
    pub(super) fn levels_struck(&mut self) {
        let scale = Scale::default();
        for event in &mut self.events {
            if Type::of(event.keys()) == Type::Note
                && let Value::Object(keys) = &mut event.data.0
            {
                struck(keys, &scale);
            }
        }
    }

    /// **The velocity a note of this sequence is struck at**, as a view shows
    /// it: what the note states, else its level's -- on a page the velocity of
    /// the dynamic it is at, and on any other `amp * 127`.
    #[must_use]
    pub fn velocity_of(&self, keys: &Map<String, Value>) -> f64 {
        let level = render::level_of(keys);
        if self.page && level.velocity.is_none() {
            return Scale::default()
                .velocity_of(level.amp())
                .round()
                .clamp(1.0, 127.0);
        }
        level.velocity()
    }

    /// **Each note's length as MIDI says it**: what it sounds, stated, and the
    /// `dur` it was derived from left out.
    pub(super) fn lengths_in_midi(&mut self) {
        for event in &mut self.events {
            if Type::of(event.keys()) != Type::Note {
                continue;
            }
            let sounds = render::sustain_of(event.keys()).max(0.0);
            if let Value::Object(keys) = &mut event.data.0 {
                render::set_key(keys, "sustain", sounds.into());
                for key in DERIVING_LENGTH {
                    keys.remove(key);
                }
            }
        }
    }

    /// A copy with every notation key and the `notation` section left out, but
    /// for the meters it is counted by and its key, a note that sounded its written pitch
    /// stating it as a `midinote`.
    fn performed(&self) -> Self {
        let notation = clausters_core::events::event::notation::names();
        let mut copy = self.clone();
        copy.page = false;
        for event in &mut copy.events {
            let Value::Object(keys) = &mut event.data.0 else {
                continue;
            };
            if !SOUNDING_PITCH.iter().any(|key| keys.contains_key(*key))
                && let Some(midinote) = keys
                    .get("pitches")
                    .and_then(clausters_core::events::event::notation::written_midinote)
            {
                keys.insert("midinote".into(), midinote.into());
            }
            keys.retain(|key, _| !notation.contains(&key.as_str()));
        }
        copy.notation = None;
        let said = |path: &str| self.notation.as_ref()?.pointer(path).cloned();
        if let Some(unit) = said("/reading/beat_unit") {
            copy.notation = Some(serde_json::json!({"reading": {"beat_unit": unit}}));
        }
        if let Some(key) = self.key_said() {
            copy.state_key(key);
        }
        let meters = self.meters();
        if !meters.is_empty() {
            let irregular = said("/grid/irregular").and_then(|v| v.as_array().cloned());
            copy.count_by(meters, irregular.unwrap_or_default());
        }
        copy
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::events::Event;
    use serde_json::json;

    fn written() -> EventSequence {
        EventSequence {
            events: vec![
                Event::new(
                    0.0,
                    json!({"dur": 1.0, "amp": 0.2, "value": [1, 4], "staff": 0, "voice": 0,
                           "pitches": [{"step": "e", "alter": 0, "octave": 4}]}),
                ),
                Event::new(1.0, json!({"dur": 1.0, "midinote": 67, "value": [1, 4]})),
            ],
            page: true,
            notation: Some(json!({"grid": {"meters": []}})),
            ..EventSequence::default()
        }
    }

    /// **The format is what the sequence states**: a page, a spec, or none.
    #[test]
    fn a_sequence_says_its_format() {
        let page = written();
        assert_eq!(page.format(), Format::Notation);
        let mut performance = EventSequence::default();
        assert_eq!(performance.format().name(), "events");
        performance.midi = Some(MidiSpec::Midi2);
        assert_eq!(performance.format().name(), "2.0");
    }

    /// **What a sequence holds does not change the format it states**, and one
    /// that states none, as one written before it was stated, is a page where
    /// its notes say their written values.
    #[test]
    fn a_stated_format_stands_whatever_the_notes_hold() {
        let notes = json!([{"at": 0.0, "data": {"midinote": 60, "value": [1, 4]}}]);
        let read = |said: Value| serde_json::from_value::<EventSequence>(said).unwrap();
        assert_eq!(read(notes.clone()).format(), Format::Notation);
        assert_eq!(read(json!({"events": notes})).format(), Format::Notation);
        for (format, midi) in [("events", Value::Null), ("1.0", json!("1.0"))] {
            let sequence = read(json!({"events": notes, "format": format, "midi": midi}));
            assert_eq!(sequence.format().name(), format);
            let again = read(serde_json::to_value(&sequence).unwrap());
            assert_eq!(again, sequence);
        }
    }

    /// **Each format holds its lengths, and a conversion keeps them**: a
    /// pattern's quarter with a legato of a half is a quarter in every format
    /// that writes lengths, and in MIDI the half beat it sounds.
    #[test]
    fn a_conversion_keeps_the_lengths_its_format_holds() {
        let pattern = EventSequence::new(vec![Event::new(
            0.0,
            json!({"midinote": 60, "dur": 1.0, "legato": 0.5}),
        )]);
        assert_eq!(pattern.format(), Format::Events);
        let midi = pattern.as_midi(MidiSpec::Midi1).unwrap();
        assert_eq!(
            midi.events[0].keys(),
            json!({"midinote": 60, "sustain": 0.5}).as_object().unwrap()
        );
        // stating a spec in place says the same
        let mut stated = pattern.clone();
        stated
            .edit(crate::events::EventsIntent::Midi {
                midi: Some(MidiSpec::Midi1),
            })
            .unwrap();
        assert_eq!(stated.events, midi.events);
        // a page's performance keeps both, and is no page
        let events = written().as_events();
        assert_eq!(events.format(), Format::Events);
        assert_eq!(events.notation, None);
        assert_eq!(events.events[0].keys()["dur"], json!(1.0));
        assert!(!events.events[0].keys().contains_key("value"));
        assert_eq!(events.events[0].keys()["midinote"], json!(64.0));
    }

    /// **A page as MIDI is a copy that sounds what the page sounded**: no
    /// notation key and no section, a written pitch stated as the note it
    /// sounds, and the page itself unchanged.
    #[test]
    fn a_page_as_midi_is_its_performance_and_the_page_stays() {
        let page = written();
        let midi = page.as_midi(MidiSpec::Midi1).unwrap();
        assert_eq!(midi.format(), Format::Midi(MidiSpec::Midi1));
        let first = midi.events[0].keys();
        assert_eq!(first.get("midinote"), Some(&json!(64.0)));
        assert_eq!(first.get("amp"), Some(&json!(0.2)));
        // struck between an `f` and an `ff`, as 0.2 is
        assert_eq!(first.get("velocity"), Some(&json!(103.0)));
        // the file says the same, from the page and from its performance
        let struck = |sequence: &EventSequence| sequence.to_midi(480).0[0].1[2];
        assert_eq!((struck(&page), struck(&midi)), (103, 103));
        for key in ["value", "staff", "voice", "pitches"] {
            assert!(!first.contains_key(key), "{key} was kept");
        }
        assert_eq!(midi.events[1].keys().get("midinote"), Some(&json!(67)));
        assert_eq!(page.format(), Format::Notation, "the page is not changed");
    }

    /// **MIDI has no join**: in the copy a join into the same pitch is one
    /// note and a join between different notes an attack.
    #[test]
    fn a_copy_as_midi_holds_no_join() {
        let played: EventSequence = serde_json::from_value(json!({"events": [
            {"id": 1, "at": 0.0, "data": {"midinote": 60, "sustain": 1.0}},
            {"id": 2, "at": 1.0, "data": {"midinote": 64, "sustain": 1.0, "joins": 1}},
            {"id": 3, "at": 2.0, "data": {"midinote": 64, "sustain": 1.0, "joins": 2}}
        ]}))
        .unwrap();
        let midi = played.as_midi(MidiSpec::Midi1).unwrap();
        let ids: Vec<u64> = midi.events.iter().map(|e| e.id).collect();
        assert_eq!(ids, vec![1, 2]);
        assert!(midi.events.iter().all(|e| !e.keys().contains_key("joins")));
        assert_eq!(played.events.len(), 3, "the sequence is not changed");
    }

    /// **A spec that cannot say a curve the sequence holds is refused**, as
    /// writing the sequence for it is.
    #[test]
    fn a_spec_that_cannot_say_a_curve_is_refused() {
        let mut sequence = written();
        sequence.events[0].automation = vec![
            serde_json::from_value(json!({"id": 9, "target": {"bend": true}, "points": []}))
                .unwrap(),
        ];
        assert!(sequence.as_midi(MidiSpec::Midi1).is_err());
        assert!(sequence.as_midi(MidiSpec::Midi2).is_ok());
    }
}
