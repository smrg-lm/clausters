//! **A sequence read into a score**: the way back from [`render`](super::score::render).
//!
//! A sequence is what plays -- events in beats, with their curves -- and a
//! score is what is written: exact values, voices on staves, marks. [`read`]
//! makes the second from the first, and **decides only what the events do not
//! say**. An event that carries its notation keys
//! (`clausters_core::events::event::notation`) is written as they say, and a sequence
//! rendered from a score also carries what is no note's in its `notation`
//! section, so that one is read back with nothing to decide: its silences too,
//! as they were written, where they still fill what they were written in
//! (`super::rests`). Everything else
//! is a decision, and each is a rule here:
//!
//! - **When.** An onset is snapped to the grid of the beat it falls in. A
//!   beat's grid is the smallest written value the reading names
//!   (`division`), or -- where the reading admits tuplets and they fit that
//!   beat's onsets clearly better -- the beat in that many parts; where a note
//!   ends weighs in it, and decides it alone only where it is exact. The written
//!   value is the event's `value`, else its `dur` snapped the same way, and no
//!   note outlasts the next one of its voice. The values events state divide
//!   a beat in the parts they ask for. Nothing here finds a meter or an
//!   irregular value in a performance: the meter is given, and a tuplet is
//!   read where it is asked for or where the notes were written on one
//!   exactly ([`Transcription::tuplets_of`]).
//! - **Where.** A staff is what an event says (`staff`), else its channel --
//!   in MIDI 1.0 and 2.0 a channel is a line -- and in an MPE zone, where a
//!   channel is one note's, one staff for the zone. Where the sequence states
//!   its parts, a channel is its part's: a part is on its consecutive staves,
//!   a staff to each channel it is played on, and the last of its channels
//!   splits at middle C onto the staff below where the part has more staves
//!   than channels. A voice is what the events say (`voice`), else found:
//!   notes that start and end together are a chord, and a note that starts
//!   while another still **sounds** goes to the next voice -- one that starts
//!   after it was let go follows it in its own, and cuts its written value
//!   there -- up to as many voices a staff as the part writes.
//! - **With ties.** A part written with ties is one voice of chords on each
//!   of its staves: every note cut where another starts or ends and tied
//!   across the cut, the `voice` its events say aside. It is the same music
//!   as the part written in voices and sounds the same; which one a part is
//!   written in is its `writing`, and changing it changes no event.
//! - **As what.** A pitch is the event's `pitches`, else its number spelled
//!   by the key -- the spelling nearest the tonic on the line of fifths -- or
//!   by the event's `spelling`. The key is the reading's, the section's, or
//!   the signature most of the notes are in.
//! - **How loud.** A `dynamic` an event states is the mark. Where no event of
//!   a staff states one and the sequence was not rendered from a score, the
//!   level is read back: a curve of the staff's channel on the dynamics'
//!   controller, where it is made of steps and straight ramps -- a step a
//!   dynamic, a ramp a hairpin -- and otherwise the levels of the notes, a
//!   dynamic where the level changes: a line at one level is written with
//!   none, and what starts together on a staff has the level of its loudest
//!   note. A level stated as a velocity, and a controller's, is read on the
//!   velocities' scale (`clausters_core::events::event::dynamics`). A level the interpreter gives a note by where it is in the bar or
//!   by its articulations is no dynamic: it is the one it was stressed from. A
//!   curve of any other shape was drawn by hand and is no hairpin: it
//!   stays a curve of the sequence.
//!
//! **The sequence is never changed.** What was played keeps the times and the
//! lengths that arrived; how finely it is read is the [`Transcription`]'s,
//! and reading it again with another one is all changing it takes.
//!
//! What comes back with the sheet is `items`: which item each event became,
//! so what is then done to the page can be found in the sequence.

use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;
use serde_json::{Map, Value};

use clausters_core::events::event::notation::{fifths_of, key_of, spell_in};
use clausters_core::events::event::render::{self, Type};
use clausters_core::math::envshape::{SHAPE_HOLD, SHAPE_LINEAR, SHAPE_STEP};
use clausters_core::math::ratio::Ratio;
use clausters_notation::{
    Control, DynamicsAs, Grid, Interpretation, Item, Marks, Pitch, Sheet, Spanner, Staff, Step,
    Voice, performance,
};

use super::part::{Part, Polyphony, Writing};
use super::rests::{self, Rests};
use super::{CurveKind, EventSequence, MidiSpec};

pub use super::reading::Transcription;

/// A sequence read: the sheet, and which item each event became.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Transcribed {
    /// The score.
    pub sheet: Sheet,
    /// `[event id, item id]` for every note read, in the events' order. A
    /// chord's events name one item, and a note cut in tied parts its first.
    pub items: Vec<(u64, u64)>,
}

impl Transcribed {
    /// **The reading numbered as `page` is**: an item that stands where one of
    /// the page's does, a note where a note and a rest where a rest, is that
    /// item, and any other takes a number the page has not given. What was
    /// selected on the page, and what an engraver has drawn of it, is then
    /// named the same after it is read again.
    pub fn numbered_as(&mut self, page: &Sheet) {
        let placed = |sheet: &Sheet| {
            let mut out = Vec::new();
            for (s, staff) in sheet.staves.iter().enumerate() {
                for (v, voice) in staff.voices.iter().enumerate() {
                    let mut at = Ratio::ZERO;
                    for item in &voice.items {
                        out.push(((s, v, at, item.sounds()), item.id()));
                        at = at + item.dur();
                    }
                }
            }
            out
        };
        let mut there: BTreeMap<_, std::collections::VecDeque<u64>> = BTreeMap::new();
        let mut next = page.next_id.max(1);
        for (place, id) in placed(page) {
            next = next.max(id + 1);
            there.entry(place).or_default().push_back(id);
        }
        let mut renamed: BTreeMap<u64, u64> = BTreeMap::new();
        for (place, id) in placed(&self.sheet) {
            let same = there.get_mut(&place).and_then(|ids| ids.pop_front());
            renamed.insert(
                id,
                same.unwrap_or_else(|| {
                    next += 1;
                    next - 1
                }),
            );
        }
        let to = |id: u64| renamed.get(&id).copied().unwrap_or(id);
        for staff in &mut self.sheet.staves {
            for item in staff.voices.iter_mut().flat_map(|v| v.items.iter_mut()) {
                *item = item.with_id(to(item.id()));
            }
        }
        for spanner in &mut self.sheet.spanners {
            (spanner.from, spanner.to) = (to(spanner.from), to(spanner.to));
        }
        for control in &mut self.sheet.controls {
            control.on = to(control.on);
        }
        for (_, item) in &mut self.items {
            *item = to(*item);
        }
        self.sheet.next_id = next;
    }
}

/// One note of the sequence, as it is being read.
struct Heard {
    event: u64,
    /// Onset and length in whole notes, as played.
    at: f64,
    len: f64,
    /// How long it sounds, in whole notes.
    held: f64,
    midi: i32,
    keys: Map<String, Value>,
    channel: i64,
    staff: usize,
    /// The item of the score it was rendered from, when the sequence says.
    source: Option<u64>,
    start: Ratio,
    end: Ratio,
    /// Where it stops sounding, on its beat's grid.
    until: Ratio,
    /// The values the page wrote it in, tied, where it was more than one.
    tied: Vec<Ratio>,
    /// The key it is in, by its place on the line of fifths.
    fifths: i32,
}

/// Notes written as one item: a note, or a chord.
struct Group {
    start: Ratio,
    end: Ratio,
    /// Where the last of them stops sounding.
    until: Ratio,
    /// Indices into the staff's notes, low to high.
    notes: Vec<usize>,
    voice: Option<usize>,
}

/// How far two levels are apart, as a factor.
fn apart(a: f64, b: f64) -> f64 {
    (a.max(1e-9) / b.max(1e-9)).ln().abs()
}

/// Half a step of a MIDI velocity: two levels this near are one.
const SAME_LEVEL: f64 = 0.5 / 127.0;

/// **What the interpreter gives each item of `sheet` beyond its dynamic**, as
/// a factor on its level: where it is in the bar, and its articulations.
fn stresses(sheet: &Sheet, interp: &Interpretation) -> BTreeMap<u64, f64> {
    let reading = Interpretation {
        dynamics_as: DynamicsAs::Curve,
        ..interp.clone()
    };
    let mut out = BTreeMap::new();
    if let Ok(played) = performance(sheet.clone(), &reading) {
        for note in played.notes {
            out.entry(note.id).or_insert(note.amp / reading.amp);
        }
    }
    out
}

/// **The level a note played at `amp` was written at**, with `stress` the
/// interpreter's own: the one it was stressed from, where that is a level a
/// page writes, and else `amp` as it is, which is a hand's.
fn written_level(interp: &Interpretation, amp: f64, stress: f64) -> f64 {
    let plain = amp / stress;
    let named = |level: f64| {
        std::iter::once(&interp.amp)
            .chain(interp.dynamics.values())
            .any(|known| (known - level).abs() <= SAME_LEVEL)
    };
    if !named(amp) && named(plain) {
        plain
    } else {
        amp
    }
}

/// The name of the dynamic nearest `amp`.
fn dynamic_near(interp: &Interpretation, amp: f64) -> Option<&str> {
    interp
        .dynamics
        .iter()
        .min_by(|a, b| apart(*a.1, amp).total_cmp(&apart(*b.1, amp)))
        .map(|(name, _)| name.as_str())
}

/// **The signature most of the notes are in**: the one whose scale holds the
/// most of what sounds, each note weighed by its length; of two that hold as
/// much, the one with fewer signs.
fn key_found(notes: &[Heard]) -> &'static str {
    let mut weight = [0.0f64; 12];
    for note in notes {
        weight[note.midi.rem_euclid(12) as usize] += note.len.max(1e-3);
    }
    let held = |fifths: i32| -> f64 {
        (-1..=5)
            .map(|k| weight[((fifths + k) * 7).rem_euclid(12) as usize])
            .sum()
    };
    let mut best = 0;
    for fifths in [1, -1, 2, -2, 3, -3, 4, -4, 5, -5, 6, -6, 7, -7] {
        if held(fifths) > held(best) + 1e-9 {
            best = fifths;
        }
    }
    key_of(best)
}

/// A MIDI number spelled in a key, as the core spells it
/// (`clausters_core::events::event::notation::spell_in`).
fn spell(midi: i32, fifths: i32) -> Pitch {
    let (step, alter, octave) = spell_in(midi, fifths);
    Pitch {
        step: [
            Step::C,
            Step::D,
            Step::E,
            Step::F,
            Step::G,
            Step::A,
            Step::B,
        ][step],
        alter,
        octave,
        forced: false,
    }
}

/// The grids of one staff: each beat's step, and how a time is snapped.
struct Grids {
    beat_unit: i64,
    division: i64,
    /// The parts of each beat read as a tuplet, or in values finer than the
    /// division.
    tuplets: BTreeMap<i64, i64>,
}

impl Grids {
    /// The beat `t` (whole notes) falls in.
    fn beat_of(&self, t: f64) -> i64 {
        (t * self.beat_unit as f64 + 1e-9).floor().max(0.0) as i64
    }

    /// The step of beat `beat`.
    fn step(&self, beat: i64) -> Ratio {
        match self.tuplets.get(&beat) {
            Some(parts) => Ratio::new(1, self.beat_unit * parts),
            None => Ratio::new(1, self.division),
        }
    }

    /// `t` at the nearest point of its beat's grid.
    fn snap(&self, t: f64) -> Ratio {
        let beat = self.beat_of(t);
        let step = self.step(beat);
        let from = Ratio::new(beat, self.beat_unit);
        let steps = ((t - from.to_f64()) / step.to_f64()).round() as i64;
        from + step * Ratio::from(steps)
    }

    /// The points at which what lasts from `start` to `end` is cut: the ends
    /// of every beat read as a tuplet, since a tuplet fills its beat.
    fn cuts(&self, start: Ratio, end: Ratio) -> Vec<Ratio> {
        let mut out = vec![start];
        let odd = |parts: &i64| !(*parts as u64).is_power_of_two();
        for (beat, _) in self.tuplets.iter().filter(|(_, parts)| odd(parts)) {
            for edge in [
                Ratio::new(*beat, self.beat_unit),
                Ratio::new(*beat + 1, self.beat_unit),
            ] {
                if edge > start && edge < end {
                    out.push(edge);
                }
            }
        }
        out.push(end);
        out.sort();
        out.dedup();
        out
    }

    /// The silence that fills the tuplet a voice ends inside of, as
    /// [`Self::cuts`] says one: a tuplet is written whole, so what the last
    /// note leaves of its beat is a rest. Nothing where it ends anywhere else,
    /// which a page fills by itself.
    fn rest_of_tuplet(&self, end: Ratio) -> Vec<Ratio> {
        let beat = self.beat_of(end.to_f64());
        let odd = self
            .tuplets
            .get(&beat)
            .is_some_and(|parts| !(*parts as u64).is_power_of_two());
        if odd && end > Ratio::new(beat, self.beat_unit) {
            vec![end, Ratio::new(beat + 1, self.beat_unit)]
        } else {
            Vec::new()
        }
    }
}

/// How much a note's end weighs against an onset where a beat's grid is
/// chosen: an end is played far less exactly than a start.
const END_WEIGHT: f64 = 0.25;

/// The squared distance of every point of a beat -- `(time from the beat's
/// start, weight)` -- to a grid of `step` whole notes.
fn misfit(points: &[(f64, f64)], step: f64) -> f64 {
    points
        .iter()
        .map(|(t, weight)| {
            let off = t - (t / step).round() * step;
            off * off * weight
        })
        .sum()
}

/// **The grids of a staff's beats**: `division` everywhere, and a tuplet in a
/// beat whose onsets -- and, weighing less, the ends that fall in it -- it
/// fits clearly better.
///
/// `stated` are the values the events say they are written as. Where they do,
/// their onsets are exact, so a beat is in as many parts as those values
/// divide it in -- twenty-fourths are six to a quarter -- or a few times as
/// many, where what they are in starts off the beat. **A value says how the
/// beats of its own note are divided**, and nothing of the others': a triplet
/// written in one bar leaves the notes played in another on the division.
fn grids(
    notes: &[&Heard],
    how: &Transcription,
    asked: &BTreeSet<i64>,
    stated: &BTreeSet<Ratio>,
) -> Grids {
    let mut out = Grids {
        beat_unit: how.beat_unit.max(1),
        division: how.division.max(1),
        tuplets: BTreeMap::new(),
    };
    let admitted: BTreeSet<i64> = stated
        .iter()
        .map(|value| odd_part(*value))
        .filter(|parts| *parts > 1)
        .chain(asked.iter().copied())
        .collect();
    let exact: BTreeSet<i64> = stated
        .iter()
        .filter(|value| (**value * Ratio::from(out.division)).denom() > 1)
        .map(|value| (*value * Ratio::from(out.beat_unit)).denom())
        .flat_map(|parts| [parts, parts * 2, parts * 4])
        .collect();
    if admitted.is_empty() && exact.is_empty() {
        return out;
    }
    // each beat's onsets, and the ends that fall in it
    let mut by_beat: BTreeMap<i64, Vec<(f64, f64)>> = BTreeMap::new();
    for note in notes {
        for (t, weight) in [(note.at, 1.0), (note.at + note.len, END_WEIGHT)] {
            let beat = out.beat_of(t);
            let from = beat as f64 / out.beat_unit as f64;
            by_beat.entry(beat).or_default().push((t - from, weight));
        }
    }
    // the beats a note that states its value is in
    let mut told: BTreeSet<i64> = BTreeSet::new();
    for note in notes {
        if let Some(value) = value_of(&note.keys) {
            told.extend(out.beat_of(note.at)..=out.beat_of(note.at + value.to_f64()));
        }
    }
    let plain = 1.0 / out.division as f64;
    for (beat, onsets) in by_beat {
        let told = told.contains(&beat);
        let admitted = if told { &admitted } else { asked };
        let straight = misfit(&onsets, plain);
        let starts: Vec<(f64, f64)> = onsets.iter().copied().filter(|p| p.1 == 1.0).collect();
        let fits = |step: f64| misfit(&starts, step) < 1e-12;
        if let Some(parts) = exact
            .iter()
            .find(|parts| fits(1.0 / (out.beat_unit * **parts) as f64))
            .filter(|_| told && !starts.is_empty() && !fits(plain))
        {
            out.tuplets.insert(beat, *parts);
            continue;
        }
        let on =
            |(t, _): &(f64, f64), parts: f64| Transcription::on(t * out.beat_unit as f64, parts);
        let division = out.division as f64 / out.beat_unit as f64;
        let plainly = starts.iter().all(|start| on(start, division));
        // found and not asked for, a tuplet is only the beats' it was written in
        if how.tuplets.is_none() && !told {
            // a beat whose notes start on plain values is one by where they end
            let points = if plainly { &onsets } else { &starts };
            if points.iter().all(|point| on(point, division)) {
                continue;
            }
            let whole = |parts: &&i64| points.iter().all(|point| on(point, **parts as f64));
            if let Some(parts) = asked.iter().find(whole) {
                out.tuplets.insert(beat, *parts);
                continue;
            }
            let written =
                |start| on(start, division) || asked.iter().any(|parts| on(start, *parts as f64));
            if plainly || !starts.iter().all(written) {
                continue;
            }
        }
        let best = admitted
            .iter()
            .map(|parts| {
                let step = 1.0 / (out.beat_unit * parts) as f64;
                (*parts, misfit(&onsets, step))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1));
        // clearly better: half the misfit, of a misfit worth naming -- and of
        // the onsets by themselves, where no value says it: an end is let go
        // of too loosely to make a tuplet of notes that start on plain values,
        // unless it is on the tuplet exactly
        let starts_better = |parts: i64| {
            let step = 1.0 / (out.beat_unit * parts) as f64;
            misfit(&starts, step) < misfit(&starts, plain) * 0.5
                || onsets.iter().all(|point| on(point, parts as f64))
        };
        if let Some((parts, fit)) = best
            && straight > 1e-9
            && fit < straight * 0.5
            && (told || starts_better(parts))
        {
            out.tuplets.insert(beat, parts);
        }
    }
    out
}

/// The odd part of a written value's denominator: what it is a tuplet of,
/// or 1.
fn odd_part(value: Ratio) -> i64 {
    let mut odd = value.denom();
    while odd % 2 == 0 {
        odd /= 2;
    }
    odd
}

/// An event's `value`, where it states a positive one.
fn value_of(keys: &Map<String, Value>) -> Option<Ratio> {
    let value = keys.get("value")?.as_array()?;
    let (numer, denom) = (value.first()?.as_i64()?, value.get(1)?.as_i64()?);
    (numer > 0 && denom > 0).then(|| Ratio::new(numer, denom))
}

/// What the sequence's `notation` section says, each part where it reads.
#[derive(Default)]
struct Section {
    grid: Option<Grid>,
    key: Option<String>,
    staves: Vec<Value>,
    spanners: Vec<Value>,
    controls: Vec<Value>,
    marks: Vec<Value>,
    /// event id -> the values of the tied chain it was written in.
    ties: BTreeMap<u64, Vec<Ratio>>,
    /// event id -> the item of the score it was rendered from.
    items: BTreeMap<u64, u64>,
    /// The silences, as the page wrote them.
    rests: Rests,
    rest: Map<String, Value>,
}

impl Section {
    fn of(sequence: &EventSequence) -> Section {
        let Some(map) = sequence.notation.as_ref().and_then(Value::as_object) else {
            return Section::default();
        };
        let list = |key: &str| {
            map.get(key)
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default()
        };
        Section {
            grid: map
                .get("grid")
                .and_then(|grid| serde_json::from_value(grid.clone()).ok()),
            key: map.get("key").and_then(Value::as_str).map(str::to_owned),
            staves: list("staves"),
            spanners: list("spanners"),
            controls: list("controls"),
            marks: list("marks"),
            ties: list("ties")
                .iter()
                .filter_map(|pair| {
                    let values = serde_json::from_value(pair.get(1)?.clone()).ok()?;
                    Some((pair.get(0)?.as_u64()?, values))
                })
                .collect(),
            items: list("items")
                .iter()
                .filter_map(|pair| Some((pair.get(0)?.as_u64()?, pair.get(1)?.as_u64()?)))
                .collect(),
            rests: Rests::said(map),
            rest: map.clone(),
        }
    }

    /// Whether the sequence was rendered from a score.
    fn rendered(&self) -> bool {
        !self.items.is_empty()
    }
}

/// **Read `sequence` into a score** as `how` says, hearing levels as `interp`
/// names them (see the module).
///
/// # Errors
/// When the meter is not one, or the sequence's own notes cannot be written.
pub fn read(
    sequence: &EventSequence,
    how: &Transcription,
    interp: &Interpretation,
) -> Result<Transcribed, String> {
    let section = Section::of(sequence);
    let beat_unit = how.beat_unit.max(1);
    let mpe = matches!(sequence.midi, Some(MidiSpec::Mpe { .. }));

    // The notes, in whole notes.
    let mut notes: Vec<Heard> = sequence
        .events
        .iter()
        .filter_map(|event| {
            let keys = event.keys().clone();
            if Type::of(&keys) != Type::Note {
                return None;
            }
            let midi = render::pitch_of(&keys)
                .midinote(&render::scale_of(&keys))
                .round() as i32;
            let len = super::reading::written_length(&keys);
            Some(Heard {
                event: event.id,
                at: event.at.0 / beat_unit as f64,
                len: len.max(0.0) / beat_unit as f64,
                held: render::sustain_of(&keys).max(0.0) / beat_unit as f64,
                midi,
                channel: keys.get("channel").and_then(Value::as_f64).unwrap_or(0.0) as i64,
                staff: 0,
                source: section.items.get(&event.id).copied(),
                start: Ratio::ZERO,
                end: Ratio::ZERO,
                until: Ratio::ZERO,
                fifths: 0,
                tied: section.ties.get(&event.id).cloned().unwrap_or_default(),
                keys,
            })
        })
        .collect();

    // Where: the staff each is on -- by its part, where the sequence states
    // its parts.
    let channels = sequence.note_channels();
    let layout = (!sequence.parts.is_empty()).then(|| Layout::of(&sequence.parts, &channels));
    for note in &mut notes {
        let stated = note.keys.get("staff").and_then(Value::as_f64);
        note.staff = match (stated, &layout) {
            (Some(staff), _) => staff as usize,
            (None, Some(layout)) => layout.staff_of(note.channel, note.midi),
            (None, None) if mpe => 0,
            (None, None) => channels
                .iter()
                .position(|c| *c == note.channel)
                .unwrap_or(0),
        };
    }
    let staff_count = notes
        .iter()
        .map(|note| note.staff + 1)
        .max()
        .unwrap_or(1)
        .max(section.staves.len())
        .max(layout.as_ref().map_or(0, |layout| layout.staves))
        .max(1);

    let key = how
        .key
        .clone()
        .or_else(|| section.key.clone())
        .unwrap_or_else(|| key_found(&notes).to_string());
    let grid = match (&how.meter, section.grid.clone()) {
        (Some(meter), _) => {
            let (count, unit) = meter
                .split_once('/')
                .and_then(|(n, d)| Some((n.trim().parse().ok()?, d.trim().parse().ok()?)))
                .filter(|(count, unit): &(i64, i64)| *count > 0 && *unit > 0)
                .ok_or_else(|| format!("{meter:?} is not a meter: it is written as \"3/4\""))?;
            Grid::uniform(count, unit)
        }
        (None, Some(grid)) => grid,
        (None, None) => Grid::uniform(4, 4),
    };

    let mut next_id = 0u64;
    let mut mint = || {
        next_id += 1;
        next_id
    };
    let mut items_of: BTreeMap<u64, u64> = BTreeMap::new();
    // (staff, start, item id) of every note item, for what is hung on one.
    let mut placed: Vec<(usize, usize, Ratio, u64)> = Vec::new();
    let asked: BTreeSet<i64> = how.tuplets_of(sequence).into_iter().collect();
    let mut staves = Vec::new();
    for staff in 0..staff_count {
        let on: Vec<usize> = (0..notes.len())
            .filter(|i| notes[*i].staff == staff)
            .collect();
        // When: each onset and each end on its beat's grid.
        let stated: BTreeSet<Ratio> = on
            .iter()
            .filter_map(|i| value_of(&notes[*i].keys))
            .collect();
        let (grids, register) = {
            let heard: Vec<&Heard> = on.iter().map(|i| &notes[*i]).collect();
            (grids(&heard, how, &asked, &stated), clef_for(&heard))
        };
        for i in &on {
            let note = &mut notes[*i];
            note.start = grids.snap(note.at);
            note.end = match value_of(&note.keys) {
                Some(value) => note.start + value,
                None => grids.snap(note.at + note.len),
            };
            if note.end <= note.start {
                note.end = note.start + grids.step(grids.beat_of(note.start.to_f64()));
            }
            // where it stops sounding: no later than it is written to
            note.until = grids.snap(note.at + note.held).min(note.end);
            let measure = grid.position(note.start).0;
            let changed = grid.keys.iter().filter(|(from, _)| *from <= measure);
            let changed = changed.max_by_key(|(from, _)| *from);
            note.fifths = fifths_of(changed.map_or(&key, |(_, key)| key));
        }
        // How the staff's part writes its polyphony: in one voice of
        // chords, each note cut and tied where another starts or ends, or in
        // voices.
        let writing = layout.as_ref().and_then(|layout| layout.writing_of(staff));
        let written = if writing.is_some_and(|w| w.polyphony == Polyphony::Ties) {
            vec![tied_voice(
                &on,
                &notes,
                &grids,
                &mut mint,
                &mut items_of,
                &mut placed,
                &section.rests,
                staff,
            )]
        } else {
            // Chords: what was one item of a score, else what starts and ends
            // together in one voice.
            let mut groups: Vec<Group> = Vec::new();
            let mut order = on.clone();
            order.sort_by(|a, b| {
                let (a, b) = (&notes[*a], &notes[*b]);
                a.start.cmp(&b.start).then(b.midi.cmp(&a.midi))
            });
            for i in order {
                let note = &notes[i];
                let voice = note
                    .keys
                    .get("voice")
                    .and_then(Value::as_f64)
                    .map(|v| v as usize);
                let joins = groups.iter_mut().rev().find(|group| {
                    let first = &notes[group.notes[0]];
                    group.start == note.start
                        && group.voice == voice
                        && match (first.source, note.source) {
                            (Some(a), Some(b)) => a == b,
                            _ => group.end == note.end,
                        }
                });
                match joins {
                    Some(group) => {
                        group.until = group.until.max(note.until);
                        group.notes.push(i);
                    }
                    None => groups.push(Group {
                        start: note.start,
                        end: note.end,
                        until: note.until,
                        notes: vec![i],
                        voice,
                    }),
                }
            }
            for group in &mut groups {
                group.notes.sort_by_key(|i| notes[*i].midi);
            }
            // Voices: the one a group states, else the first that is free.
            let most = writing
                .map_or(how.voices, |w| usize::from(w.voices_per_staff))
                .max(1);
            let stated_voices = groups
                .iter()
                .filter_map(|g| g.voice)
                .max()
                .map_or(0, |v| v + 1);
            let mut voices: Vec<Vec<Group>> = (0..stated_voices).map(|_| Vec::new()).collect();
            for group in groups {
                // A voice is free once its last note has stopped **sounding**: a
                // note written long and let go early -- an event's `dur` is the
                // time to the next of a line, not what it holds -- leaves its
                // voice to the next one, and its value is cut where that starts.
                let free =
                    |voice: &Vec<Group>| voice.last().is_none_or(|last| last.until <= group.start);
                let at = match group.voice {
                    Some(voice) => voice,
                    None => match voices.iter().position(free) {
                        Some(voice) => voice,
                        None if voices.len() < most.max(stated_voices) => {
                            voices.push(Vec::new());
                            voices.len() - 1
                        }
                        // no voice is free: the one that ends soonest gives way
                        None => voices
                            .iter()
                            .enumerate()
                            .min_by_key(|(_, voice)| voice.last().map(|last| last.until))
                            .map_or(0, |(at, _)| at),
                    },
                };
                if voices.len() <= at {
                    voices.resize_with(at + 1, Vec::new);
                }
                match voices[at].last_mut() {
                    // two that start together in one voice are one chord
                    Some(last) if last.start == group.start => {
                        last.until = last.until.max(group.until);
                        last.notes.extend(group.notes);
                        // a chord's notes low to high, however they met
                        last.notes.sort_by_key(|i| notes[*i].midi);
                    }
                    Some(last) => {
                        // no note outlasts the next one of its voice
                        last.end = last.end.min(group.start);
                        voices[at].push(group);
                    }
                    None => voices[at].push(group),
                }
            }
            // a voice that is silent from end to end is the section's to say
            let end = (voices.iter().flatten())
                .map(|group| group.end)
                .fold(Ratio::ZERO, Ratio::max);
            let silent = section.rests.voices(staff, end).max(1);
            if voices.len() < silent {
                voices.resize_with(silent, Vec::new);
            }

            // The items: each voice back to back, a gap a rest, everything cut
            // where a tuplet's beat ends.
            let mut written = Vec::new();
            for (v, voice) in voices.iter().enumerate() {
                let mut items = Vec::new();
                let mut cursor = Ratio::ZERO;
                for group in voice {
                    if group.start > cursor {
                        let cuts = section
                            .rests
                            .cuts((staff, v, cursor), Some(group.start))
                            .unwrap_or_else(|| grids.cuts(cursor, group.start));
                        push_rests(&mut items, &cuts, &mut mint);
                    }
                    let first = &notes[group.notes[0]];
                    let pitches: Vec<Pitch> =
                        group.notes.iter().map(|i| pitch_of(&notes[*i])).collect();
                    let cuts = tied_at(group, &notes)
                        .or_else(|| whole_at(group, &notes))
                        .unwrap_or_else(|| grids.cuts(group.start, group.end));
                    let parts = cuts.len() - 1;
                    for (k, pair) in cuts.windows(2).enumerate() {
                        let id = mint();
                        if k == 0 {
                            for i in &group.notes {
                                items_of.insert(notes[*i].event, id);
                            }
                            placed.push((staff, v, group.start, id));
                        }
                        let dur = pair[1] - pair[0];
                        let last = k + 1 == parts;
                        items.push(Item::Note {
                            id,
                            pitches: pitches.clone(),
                            dur,
                            tie: !last
                                || first.keys.get("tie").and_then(Value::as_bool) == Some(true),
                            marks: if k == 0 {
                                marks_of(group, &notes, &grids, parts == 1)
                            } else {
                                Marks::default()
                            },
                        });
                    }
                    cursor = group.end.max(cursor);
                }
                let after = section
                    .rests
                    .cuts((staff, v, cursor), None)
                    .unwrap_or_else(|| grids.rest_of_tuplet(cursor));
                push_rests(&mut items, &after, &mut mint);
                written.push(Voice { items });
            }

            written
        };

        // The staff: the section's own where it says one, its voices these.
        let mut out: Staff = section
            .staves
            .get(staff)
            .and_then(|said| {
                let mut said = said.clone();
                said.as_object_mut()?.remove("voices");
                serde_json::from_value(said).ok()
            })
            .unwrap_or_default();
        if section.staves.get(staff).is_none() {
            out.clef = how.clef.clone().unwrap_or(register);
        }
        out.voices = written;
        staves.push(out);
    }

    // What a staff is called and how it transposes: its part's, where the
    // sequence states its parts.
    let mut first = 0;
    for part in &sequence.parts {
        for (i, staff) in staves.iter_mut().skip(first).take(part.staves).enumerate() {
            if i == 0 {
                staff.label.clone_from(&part.name);
                staff.abbr.clone_from(&part.abbr);
            }
            staff.transpose = part.transpose;
        }
        first += part.staves;
    }

    let mut sheet = Sheet {
        grid,
        key,
        staves,
        ..Sheet::default()
    };
    for (field, value) in &section.rest {
        match field.as_str() {
            "header" => {
                if let Ok(header) = serde_json::from_value(value.clone()) {
                    sheet.header = header;
                }
            }
            "page" => sheet.page = serde_json::from_value(value.clone()).ok(),
            // the last ones may have no event in them
            "measures" => {
                let count = value.as_u64().and_then(|n| usize::try_from(n).ok());
                clausters_notation::fill_measures(&mut sheet, count.unwrap_or(0), &mut mint);
            }
            "groups" => {
                if let Ok(groups) = serde_json::from_value(value.clone()) {
                    sheet.groups = groups;
                }
            }
            _ => {}
        }
    }

    // What has two ends, what is written at a point and what a note carries
    // that no key says: the section's, by the event each names.
    let rests_at: BTreeMap<rests::Place, u64> = rests::of(&sheet)
        .into_iter()
        .map(|(id, at, _)| (at, id))
        .collect();
    let item = |value: Option<&Value>| {
        let value = value?;
        match rests::place_named(value) {
            Some(at) => rests_at.get(&at),
            None => items_of.get(&value.as_u64()?),
        }
    };
    for spanner in &section.spanners {
        if let (Some(kind), Some(from), Some(to)) = (
            spanner.get("kind").and_then(Value::as_str),
            item(spanner.get("from")),
            item(spanner.get("to")),
        ) {
            sheet.spanners.push(Spanner {
                kind: kind.to_string(),
                from: *from,
                to: *to,
                join: spanner.get("join").and_then(Value::as_bool),
                ratio: spanner
                    .get("ratio")
                    .and_then(|ratio| serde_json::from_value(ratio.clone()).ok()),
            });
        }
    }
    for control in &section.controls {
        let Some(on) = item(control.get("on")) else {
            continue;
        };
        let mut control = control.clone();
        control["on"] = serde_json::json!(on);
        if let Ok(read) = serde_json::from_value::<Control>(control) {
            sheet.controls.push(read);
        }
    }
    for pair in &section.marks {
        let (Some(id), Some(Ok(more))) = (
            item(pair.get(0)),
            pair.get(1)
                .map(|marks| serde_json::from_value::<Marks>(marks.clone())),
        ) else {
            continue;
        };
        with_marks(&mut sheet, *id, |marks| carry(marks, &more));
    }

    if how.dynamics && !section.rendered() {
        levels_read(
            sequence, &notes, &placed, &items_of, interp, beat_unit, &mut sheet,
        );
    }
    sheet.next_id = next_id;
    clausters_notation::settle(&mut sheet);
    let items = sequence
        .events
        .iter()
        .filter_map(|event| Some((event.id, *items_of.get(&event.id)?)))
        .collect();
    Ok(Transcribed { sheet, items })
}

/// **Where a sequence's stated parts put its notes**: each part on its
/// consecutive staves, each played on its channels, or on an MPE zone, or --
/// for a part that names neither -- on the channels no other part claims, one
/// a staff, in order. A channel no part plays reads as a staff of its own,
/// after the parts'.
struct Layout {
    /// Each staff's part's writing, for the parts' staves.
    writing: Vec<Writing>,
    /// A channel's part: its first staff, the channel's rank among the
    /// part's, and whether its notes are split by register onto the staff
    /// below -- the last channel of a part with more staves than channels.
    channels: BTreeMap<i64, (usize, usize, usize, bool)>,
    /// The zone's part, its first staff and how many it has.
    zone: Option<(usize, usize)>,
    /// The channels no part plays, each a staff after the parts'.
    loose: Vec<i64>,
    /// The parts' staves: a loose channel's is there where a note is on it.
    staves: usize,
}

impl Layout {
    fn of(parts: &[Part], heard: &[i64]) -> Self {
        let claimed: BTreeSet<i64> = parts.iter().flat_map(|p| p.channels.clone()).collect();
        let has_zone = parts.iter().any(|p| p.zone.is_some());
        let mut free = heard.iter().filter(|c| !claimed.contains(c)).copied();
        let mut out = Self {
            writing: Vec::new(),
            channels: BTreeMap::new(),
            zone: None,
            loose: Vec::new(),
            staves: 0,
        };
        let mut first = 0;
        for part in parts {
            let staves = part.staves.max(1);
            let played: Vec<i64> = if !part.channels.is_empty() {
                part.channels.clone()
            } else if part.zone.is_some() {
                if out.zone.is_none() {
                    out.zone = Some((first, staves));
                }
                Vec::new()
            } else if has_zone {
                // what no part names is the zone's
                Vec::new()
            } else {
                free.by_ref().take(staves).collect()
            };
            for (rank, channel) in played.iter().enumerate() {
                let split = played.len() < staves && rank + 1 == played.len();
                out.channels.entry(*channel).or_insert((
                    first,
                    rank.min(staves - 1),
                    staves,
                    split,
                ));
            }
            out.writing
                .extend(std::iter::repeat_n(part.writing, staves));
            first += staves;
        }
        if !has_zone {
            out.loose = free.collect();
        }
        out.staves = first;
        out
    }

    /// The staff a note on `channel` sounding `midi` is written on. A part
    /// with more staves than channels splits its last channel's notes at
    /// middle C, the lower onto the staff below.
    fn staff_of(&self, channel: i64, midi: i32) -> usize {
        let low = usize::from(midi < 60);
        if let Some(&(first, rank, staves, split)) = self.channels.get(&channel) {
            let rank = if split { rank + low } else { rank };
            return first + rank.min(staves - 1);
        }
        if let Some((first, staves)) = self.zone {
            return first + low.min(staves - 1);
        }
        let parts = self.writing.len();
        self.loose
            .iter()
            .position(|c| *c == channel)
            .map_or(0, |at| parts + at)
    }

    /// How the part of `staff` writes its polyphony, for a part's staff.
    fn writing_of(&self, staff: usize) -> Option<Writing> {
        self.writing.get(staff).copied()
    }
}

/// **One staff written in one voice of chords**: every note cut where
/// another starts or ends, and tied across the cut -- the polyphony of a part
/// written with ties. A note lasts as it is written, but not past the next
/// note of its pitch; a pitch that ends where the same pitch starts again is
/// attacked again, so the tie across that cut names the pitches it holds.
#[allow(clippy::too_many_arguments)]
fn tied_voice(
    on: &[usize],
    notes: &[Heard],
    grids: &Grids,
    mint: &mut impl FnMut() -> u64,
    items_of: &mut BTreeMap<u64, u64>,
    placed: &mut Vec<(usize, usize, Ratio, u64)>,
    said: &Rests,
    staff: usize,
) -> Voice {
    // (note, start, end), a note cut where the next of its pitch starts
    let mut extent: Vec<(usize, Ratio, Ratio)> = on
        .iter()
        .map(|i| (*i, notes[*i].start, notes[*i].end))
        .collect();
    extent.sort_by(|a, b| a.1.cmp(&b.1).then(notes[a.0].midi.cmp(&notes[b.0].midi)));
    for a in 0..extent.len() {
        let (i, start, end) = extent[a];
        let next = extent
            .iter()
            .filter(|(j, s, _)| *j != i && notes[*j].midi == notes[i].midi && *s > start)
            .map(|(_, s, _)| *s)
            .min();
        if let Some(next) = next
            && next < end
        {
            extent[a].2 = next;
        }
    }
    let points: Vec<Ratio> = extent
        .iter()
        .flat_map(|(_, s, e)| [*s, *e])
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let sounding = |a: Ratio| -> Vec<(usize, Ratio, Ratio)> {
        let mut here: Vec<_> = extent
            .iter()
            .filter(|(_, s, e)| *s <= a && *e > a)
            .copied()
            .collect();
        here.sort_by_key(|(i, ..)| notes[*i].midi);
        here
    };
    let mut items = Vec::new();
    let rests = |items: &mut Vec<Item>, mint: &mut dyn FnMut() -> u64, from: Ratio, to: Ratio| {
        let cuts = said
            .cuts((staff, 0, from), Some(to))
            .unwrap_or_else(|| grids.cuts(from, to));
        push_rests(items, &cuts, mint);
    };
    if let Some(first) = points.first()
        && *first > Ratio::ZERO
    {
        rests(&mut items, mint, Ratio::ZERO, *first);
    }
    for (w, pair) in points.windows(2).enumerate() {
        let (a, b) = (pair[0], pair[1]);
        let here = sounding(a);
        if here.is_empty() {
            rests(&mut items, mint, a, b);
            continue;
        }
        let pitches: Vec<Pitch> = here.iter().map(|(i, ..)| pitch_of(&notes[*i])).collect();
        let starting: Vec<usize> = here
            .iter()
            .filter(|(_, s, _)| *s == a)
            .map(|(i, ..)| *i)
            .collect();
        // what sounds on into the next cut, and whether the next cut also
        // attacks a pitch this one has, which the tie must then not hold
        let held: Vec<Pitch> = here
            .iter()
            .zip(&pitches)
            .filter(|((_, _, e), _)| *e > b)
            .map(|(_, p)| *p)
            .collect();
        let next: Vec<Pitch> = points
            .get(w + 2)
            .map(|_| sounding(b))
            .unwrap_or_default()
            .iter()
            .map(|(i, ..)| pitch_of(&notes[*i]))
            .collect();
        let shared = pitches
            .iter()
            .filter(|p| next.iter().any(|q| q.same_note(p)))
            .count();
        let tied = if held.len() < shared {
            held.clone()
        } else {
            Vec::new()
        };
        let cuts = grids.cuts(a, b);
        let parts = cuts.len() - 1;
        let whole = parts == 1
            && starting
                .iter()
                .all(|i| extent.iter().any(|(j, _, e)| j == i && *e == b));
        let marks = if starting.is_empty() {
            Marks::default()
        } else {
            let group = Group {
                start: a,
                end: b,
                until: b,
                notes: starting.clone(),
                voice: Some(0),
            };
            marks_of(&group, notes, grids, whole)
        };
        for (k, cut) in cuts.windows(2).enumerate() {
            let id = mint();
            if k == 0 && !starting.is_empty() {
                for i in &starting {
                    items_of.insert(notes[*i].event, id);
                }
                placed.push((staff, 0, a, id));
            }
            let last = k + 1 == parts;
            let mut carried = if k == 0 {
                marks.clone()
            } else {
                Marks::default()
            };
            if last {
                carried.tied.clone_from(&tied);
            }
            items.push(Item::Note {
                id,
                pitches: pitches.clone(),
                dur: cut[1] - cut[0],
                tie: !last || !held.is_empty(),
                marks: carried,
            });
        }
    }
    let end = points.last().copied().unwrap_or(Ratio::ZERO);
    let after = said
        .cuts((staff, 0, end), None)
        .unwrap_or_else(|| grids.rest_of_tuplet(end));
    push_rests(&mut items, &after, mint);
    Voice { items }
}

/// A silence cut at `cuts`, a rest between each two of them.
fn push_rests(items: &mut Vec<Item>, cuts: &[Ratio], mint: &mut dyn FnMut() -> u64) {
    items.extend(cuts.windows(2).map(|pair| Item::Rest {
        id: mint(),
        dur: pair[1] - pair[0],
    }));
}

/// The written pitch of one note: the one its event states, else its number
/// spelled -- by the event's `spelling`, else by the key it is in.
fn pitch_of(note: &Heard) -> Pitch {
    let stated = note
        .keys
        .get("pitches")
        .and_then(Value::as_array)
        .and_then(|list| list.first())
        .and_then(|pitch| serde_json::from_value::<Pitch>(pitch.clone()).ok());
    if let Some(pitch) = stated {
        return pitch;
    }
    let mut pitch = match note.keys.get("spelling").and_then(Value::as_str) {
        Some("flat") => Pitch::from_midi(note.midi, true),
        Some("sharp") => Pitch::from_midi(note.midi, false),
        _ => spell(note.midi, note.fifths),
    };
    pitch.forced = note.keys.get("accidental").and_then(Value::as_str) == Some("written");
    pitch
}

/// The marks of one item: what its events' notation keys say, the first to
/// say each, and -- where the item is one written value -- how long it is
/// held when that is not its value and no articulation says so.
fn marks_of(group: &Group, notes: &[Heard], grids: &Grids, whole: bool) -> Marks {
    let said = |key: &str| {
        group
            .notes
            .iter()
            .find_map(|i| notes[*i].keys.get(key).filter(|value| !value.is_null()))
    };
    let word = |key: &str| said(key).and_then(Value::as_str).map(str::to_owned);
    let mut marks = Marks {
        articulations: said("articulations")
            .and_then(Value::as_array)
            .map(|list| {
                list.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default(),
        dynamic: word("dynamic"),
        ornament: word("ornament"),
        grace: word("grace"),
        stem: word("stem"),
        breath: word("breath"),
        ..Marks::default()
    };
    let stated = group
        .notes
        .iter()
        .map(|i| &notes[*i])
        .find(|note| note.keys.get("sustain").and_then(Value::as_f64).is_some());
    if let Some(note) = stated
        && whole
        && marks.articulations.is_empty()
    {
        let held = render::sustain_of(&note.keys) / grids.beat_unit as f64;
        // on the grid of the beat it is written in, which a note played a hair
        // early is not in
        let step = grids.step(grids.beat_of(group.start.to_f64()));
        let steps = (held / step.to_f64()).round().max(1.0) as i64;
        let sounding = step * Ratio::from(steps);
        if sounding != group.end - group.start {
            marks.sounding = Some(sounding);
        }
    }
    marks
}

/// **Where a page tied `group`**: the edges of the values its notes were
/// written in, as long as they all say the same ones and last what those add
/// up to. A note given another length since is written as any other is.
fn tied_at(group: &Group, notes: &[Heard]) -> Option<Vec<Ratio>> {
    let tied = &notes[group.notes[0]].tied;
    if tied.is_empty() || group.notes.iter().any(|i| notes[*i].tied != *tied) {
        return None;
    }
    let mut edges = vec![group.start];
    for value in tied {
        edges.push(edges[edges.len() - 1] + *value);
    }
    let rising = edges.windows(2).all(|pair| pair[1] > pair[0]);
    (rising && edges.last() == Some(&group.end)).then_some(edges)
}

/// **The edges of `group` where it is as long as its notes say** they are
/// written: a value stated is one item, whatever beats it is over.
fn whole_at(group: &Group, notes: &[Heard]) -> Option<Vec<Ratio>> {
    let len = group.end - group.start;
    group
        .notes
        .iter()
        .all(|i| value_of(&notes[*i].keys) == Some(len))
        .then(|| vec![group.start, group.end])
}

/// What `more` says that no notation key does, put on `marks`.
fn carry(marks: &mut Marks, more: &Marks) {
    let kept = marks.clone();
    *marks = more.clone();
    marks.articulations = kept.articulations;
    marks.dynamic = kept.dynamic;
    marks.ornament = kept.ornament;
    marks.grace = kept.grace;
    marks.stem = kept.stem;
    marks.breath = kept.breath;
    marks.sounding = kept.sounding;
}

/// Changes the marks of the item `id`.
fn with_marks(sheet: &mut Sheet, id: u64, change: impl FnOnce(&mut Marks)) {
    for voice in sheet.voices_mut() {
        for item in &mut voice.items {
            if let Item::Note { id: at, marks, .. } = item
                && *at == id
            {
                change(marks);
                return;
            }
        }
    }
}

/// The clef a staff's notes sit in: the bass clef for a register under
/// middle C.
fn clef_for(notes: &[&Heard]) -> String {
    let mean =
        notes.iter().map(|note| f64::from(note.midi)).sum::<f64>() / notes.len().max(1) as f64;
    if notes.is_empty() || mean >= 57.0 {
        "G2".into()
    } else {
        "F4".into()
    }
}

/// **The levels read back as dynamics and hairpins** (see the module), on
/// each staff none of whose events states a dynamic.
fn levels_read(
    sequence: &EventSequence,
    notes: &[Heard],
    placed: &[(usize, usize, Ratio, u64)],
    items_of: &BTreeMap<u64, u64>,
    interp: &Interpretation,
    beat_unit: i64,
    sheet: &mut Sheet,
) {
    let staves: BTreeSet<usize> = placed.iter().map(|(staff, ..)| *staff).collect();
    let stresses = stresses(sheet, interp);
    let scale = interp.velocities();
    // a note that states a velocity says its level on that scale, and any
    // other the amplitude it is played at
    let level_of = |note: &Heard| {
        let level = render::level_of(&note.keys);
        level
            .velocity
            .map_or_else(|| level.amp(), |velocity| scale.amp_of(velocity))
    };
    for staff in staves {
        let on: Vec<&Heard> = notes.iter().filter(|note| note.staff == staff).collect();
        if on.iter().any(|note| note.keys.contains_key("dynamic")) {
            continue;
        }
        let channels: BTreeSet<i64> = on.iter().map(|note| note.channel).collect();
        let lane = sequence.automation.iter().find(|curve| {
            CurveKind::of(&curve.target.0) == CurveKind::Cc(interp.dynamics_cc)
                && curve
                    .target
                    .0
                    .get("channel")
                    .and_then(Value::as_f64)
                    .is_none_or(|channel| channels.contains(&(channel as i64)))
        });
        // the staff's items in the order they start, its first voice's first
        let mut line: Vec<(Ratio, u64)> = placed
            .iter()
            .filter(|(s, ..)| *s == staff)
            .map(|(_, voice, start, id)| (*voice, *start, *id))
            .fold(
                BTreeMap::new(),
                |mut first: BTreeMap<Ratio, (usize, u64)>, (voice, start, id)| {
                    let held = first.entry(start).or_insert((voice, id));
                    if voice < held.0 {
                        *held = (voice, id);
                    }
                    first
                },
            )
            .into_iter()
            .map(|(start, (_, id))| (start, id))
            .collect();
        line.sort();
        match lane {
            Some(lane) => {
                let shape = |point: &crate::Point<crate::Beat>| {
                    point
                        .data
                        .0
                        .get("shape")
                        .and_then(Value::as_i64)
                        .map_or(SHAPE_LINEAR, |shape| shape as i32)
                };
                // a curve drawn by hand is no hairpin
                let made = lane
                    .points
                    .iter()
                    .all(|p| [SHAPE_LINEAR, SHAPE_HOLD, SHAPE_STEP].contains(&shape(p)))
                    && lane.points.len() <= 2 * line.len() + 2;
                if !made {
                    continue;
                }
                let whole = |beats: f64| beats / beat_unit as f64;
                let at_or_after = |t: f64| {
                    line.iter()
                        .find(|(start, _)| start.to_f64() >= t - 1e-6)
                        .map(|(_, id)| *id)
                };
                let at_or_before = |t: f64| {
                    line.iter()
                        .rev()
                        .find(|(start, _)| start.to_f64() <= t + 1e-6)
                        .map(|(_, id)| *id)
                };
                let mut written: Option<String> = None;
                for (i, point) in lane.points.iter().enumerate() {
                    let name = dynamic_near(interp, scale.amp_of(point.value)).map(str::to_owned);
                    if let (Some(name), Some(id)) = (name, at_or_after(whole(point.at.0)))
                        && written.as_deref() != Some(name.as_str())
                    {
                        with_marks(sheet, id, |marks| marks.dynamic = Some(name.clone()));
                        written = Some(name);
                    }
                    let Some(next) = lane.points.get(i + 1) else {
                        continue;
                    };
                    let ramps =
                        shape(point) == SHAPE_LINEAR && (next.value - point.value).abs() > 1e-6;
                    if let (true, Some(from), Some(to)) = (
                        ramps,
                        at_or_after(whole(point.at.0)),
                        at_or_before(whole(next.at.0)),
                    ) && from != to
                    {
                        sheet.spanners.push(Spanner {
                            kind: if next.value > point.value {
                                "crescendo".into()
                            } else {
                                "diminuendo".into()
                            },
                            from,
                            to,
                            join: None,
                            ratio: None,
                        });
                    }
                }
            }
            None => {
                // the levels the notes state: a dynamic where the level
                // changes, and stays changed -- so a line at one level is
                // written with none, as an unmarked page is
                let stress_of = |note: &Heard| {
                    items_of
                        .get(&note.event)
                        .and_then(|id| stresses.get(id))
                        .copied()
                        .filter(|stress| *stress > 0.0)
                        .unwrap_or(1.0)
                };
                // one level over notes the interpreter stresses differently
                // is a level somebody played, with no stress in it
                let mut heard: BTreeMap<u64, f64> = BTreeMap::new();
                let mut played: BTreeSet<u64> = BTreeSet::new();
                for note in &on {
                    let amp = level_of(note).to_bits();
                    let stress = stress_of(note);
                    if (*heard.entry(amp).or_insert(stress) - stress).abs() > 1e-9 {
                        played.insert(amp);
                    }
                }
                let level = |note: &Heard| {
                    let amp = level_of(note);
                    if played.contains(&amp.to_bits()) {
                        return amp;
                    }
                    written_level(interp, amp, stress_of(note))
                };
                // what starts together has one level, its loudest note's: a
                // dynamic is the whole staff's, whatever key came down first
                let starts: BTreeMap<u64, Ratio> = placed
                    .iter()
                    .filter(|(s, ..)| *s == staff)
                    .map(|(_, _, start, id)| (*id, *start))
                    .collect();
                let first: BTreeMap<Ratio, u64> = line.iter().copied().collect();
                let mut together: BTreeMap<Ratio, (f64, u64)> = BTreeMap::new();
                for note in &on {
                    let Some(id) = items_of.get(&note.event) else {
                        continue;
                    };
                    let start = starts.get(id).copied().unwrap_or(note.start);
                    let id = first.get(&start).copied().unwrap_or(*id);
                    let held = together.entry(start).or_insert((0.0, id));
                    held.0 = held.0.max(level(note));
                }
                let named: BTreeSet<&str> = together
                    .values()
                    .filter_map(|(amp, _)| dynamic_near(interp, *amp))
                    .collect();
                if named.len() < 2 {
                    continue;
                }
                let mut current: Option<(String, f64)> = None;
                for (amp, id) in together.into_values() {
                    let Some(name) = dynamic_near(interp, amp) else {
                        continue;
                    };
                    let changed = match &current {
                        None => true,
                        Some((held, level)) => {
                            let to = interp.dynamics.get(name).copied().unwrap_or(amp);
                            held != name && apart(amp, to) < apart(amp, *level) * 0.67
                        }
                    };
                    if changed {
                        let level = interp.dynamics.get(name).copied().unwrap_or(amp);
                        current = Some((name.to_string(), level));
                        let name = name.to_string();
                        with_marks(sheet, id, |marks| marks.dynamic = Some(name));
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::events::score::render;
    use clausters_notation::sheet_to_mei;

    fn sequence(events: Value) -> EventSequence {
        serde_json::from_value(json!({ "events": events })).expect("a sequence")
    }

    fn read_plain(seq: &EventSequence, how: Value) -> Transcribed {
        let how: Transcription = serde_json::from_value(how).expect("a transcription");
        read(seq, &how, &Interpretation::default()).expect("reads")
    }

    /// The items of one voice, as `(midis, value)` -- no midis for a rest.
    fn line(sheet: &Sheet, staff: usize, voice: usize) -> Vec<(Vec<i32>, (i64, i64))> {
        sheet.staves[staff].voices[voice]
            .items
            .iter()
            .map(|item| {
                (
                    item.pitches().iter().map(Pitch::midi).collect(),
                    (item.dur().numer(), item.dur().denom()),
                )
            })
            .collect()
    }

    #[test]
    fn what_was_played_is_snapped_on_the_page_and_stays_as_it_was() {
        // a line played a little off the beat, a chord, a silence
        let seq = sequence(json!([
            {"at": 0.03, "data": {"midinote": 60, "dur": 0.93}},
            {"at": 1.01, "data": {"midinote": 64, "dur": 0.48}},
            {"at": 2.0, "data": {"midinote": 67, "dur": 2.02}},
            {"at": 2.02, "data": {"midinote": 72, "dur": 1.97}},
        ]));
        let before = seq.clone();
        let got = read_plain(&seq, json!({}));
        assert_eq!(
            line(&got.sheet, 0, 0),
            vec![
                (vec![60], (1, 4)),
                (vec![64], (1, 8)),
                (vec![], (1, 8)),
                (vec![67, 72], (1, 2)),
            ]
        );
        assert_eq!(seq, before, "reading changes nothing");
        // a chord's events are one item
        assert_eq!(got.items.len(), 4);
        assert_eq!(got.items[2].1, got.items[3].1);
        assert!(sheet_to_mei(&got.sheet).is_ok());
        // a coarser reading of the same notes
        let coarse = read_plain(&seq, json!({"division": 4}));
        assert_eq!(line(&coarse.sheet, 0, 0)[1], (vec![64], (1, 4)));
    }

    #[test]
    fn a_note_under_another_is_a_second_voice_and_a_channel_a_staff() {
        let seq = sequence(json!([
            {"at": 0.0, "data": {"midinote": 72, "dur": 1.0}},
            {"at": 0.0, "data": {"midinote": 60, "dur": 4.0}},
            {"at": 1.0, "data": {"midinote": 74, "dur": 1.0}},
            {"at": 0.0, "data": {"midinote": 40, "dur": 4.0, "channel": 1}},
        ]));
        let got = read_plain(&seq, json!({}));
        assert_eq!(got.sheet.staves.len(), 2);
        assert_eq!(got.sheet.staves[0].voices.len(), 2);
        assert_eq!(
            line(&got.sheet, 0, 0),
            vec![(vec![72], (1, 4)), (vec![74], (1, 4))]
        );
        assert_eq!(line(&got.sheet, 0, 1), vec![(vec![60], (1, 1))]);
        assert_eq!(got.sheet.staves[0].clef, "G2");
        assert_eq!(got.sheet.staves[1].clef, "F4");
        assert!(sheet_to_mei(&got.sheet).is_ok());
        // one voice asked for: the held note gives way to the next
        let one = read_plain(&seq, json!({"voices": 1}));
        assert_eq!(one.sheet.staves[0].voices.len(), 1);
        // and in an MPE zone a channel is a note's, not a line
        let mut zone = seq.clone();
        zone.midi = Some(MidiSpec::Mpe {
            upper: false,
            members: 15,
        });
        assert_eq!(read_plain(&zone, json!({})).sheet.staves.len(), 1);
    }

    #[test]
    fn a_note_let_go_before_the_next_is_in_its_voice_and_cut_there() {
        // each written a beat long, as an event that states no length is,
        // held four tenths of one and half a beat from the next: one line
        let seq = sequence(json!([
            {"at": 0.0, "data": {"midinote": 60, "dur": 1.0, "sustain": 0.4}},
            {"at": 0.5, "data": {"midinote": 64, "dur": 1.0, "sustain": 0.4}},
            {"at": 1.0, "data": {"midinote": 67, "dur": 1.0, "sustain": 0.4}},
            {"at": 1.5, "data": {"midinote": 72, "dur": 1.0, "sustain": 0.4}},
        ]));
        let got = read_plain(&seq, json!({}));
        assert_eq!(got.sheet.staves[0].voices.len(), 1);
        assert_eq!(
            line(&got.sheet, 0, 0),
            vec![
                (vec![60], (1, 8)),
                (vec![64], (1, 8)),
                (vec![67], (1, 8)),
                (vec![72], (1, 4)),
            ]
        );
    }

    #[test]
    fn a_number_is_spelled_by_the_key_found() {
        // D major: its F and C are sharps, and a B flat is the flat sixth
        let seq = sequence(json!([
            {"at": 0.0, "data": {"midinote": 62, "dur": 1.0}},
            {"at": 1.0, "data": {"midinote": 66, "dur": 1.0}},
            {"at": 2.0, "data": {"midinote": 69, "dur": 1.0}},
            {"at": 3.0, "data": {"midinote": 73, "dur": 1.0}},
            {"at": 4.0, "data": {"midinote": 74, "dur": 1.0}},
            {"at": 5.0, "data": {"midinote": 67, "dur": 1.0}},
            {"at": 6.0, "data": {"midinote": 64, "dur": 1.0}},
            {"at": 7.0, "data": {"midinote": 70, "dur": 0.5}},
            {"at": 7.5, "data": {"midinote": 68, "dur": 0.5, "spelling": "flat"}},
        ]));
        let got = read_plain(&seq, json!({}));
        assert_eq!(got.sheet.key, "D");
        let spelled: Vec<(Step, i32)> = got.sheet.staves[0].voices[0]
            .items
            .iter()
            .flat_map(|item| item.pitches().iter().map(|p| (p.step, p.alter)))
            .collect();
        assert_eq!(spelled[1], (Step::F, 1));
        assert_eq!(spelled[3], (Step::C, 1));
        assert_eq!(spelled[7], (Step::B, -1));
        assert_eq!(spelled[8], (Step::A, -1), "the event's own spelling");
        // the key given spells it otherwise
        let flat = read_plain(&seq, json!({"key": "Bb"}));
        assert_eq!(
            flat.sheet.staves[0].voices[0].items[1].pitches()[0].step,
            Step::G
        );
    }

    #[test]
    fn a_triplet_is_read_where_it_is_asked_for_or_written() {
        let third = 1.0 / 3.0;
        let seq = sequence(json!([
            {"at": 0.0, "data": {"midinote": 60, "dur": third}},
            {"at": third, "data": {"midinote": 62, "dur": third}},
            {"at": 2.0 * third, "data": {"midinote": 64, "dur": third}},
            {"at": 1.0, "data": {"midinote": 65, "dur": 1.0}},
        ]));
        let straight = read_plain(&seq, json!({"tuplets": []}));
        assert!(
            line(&straight.sheet, 0, 0)
                .iter()
                .all(|(_, (_, d))| *d != 12),
            "none is read where the reading states none"
        );
        let got = read_plain(&seq, json!({"tuplets": [3]}));
        assert_eq!(
            line(&got.sheet, 0, 0),
            vec![
                (vec![60], (1, 12)),
                (vec![62], (1, 12)),
                (vec![64], (1, 12)),
                (vec![65], (1, 4)),
            ]
        );
        assert!(sheet_to_mei(&got.sheet).unwrap().contains("<tuplet"));
        // written on a grid, they are read with nothing asked, whatever was
        // played beside them; and a beat a hand played is never one
        let mut mixed = seq.clone();
        for (at, midi) in [(2.04, 60), (2.35, 62), (2.69, 64)] {
            let keys = json!({"midinote": midi, "dur": 0.3});
            mixed.events.push(super::super::Event::new(at, keys));
        }
        let mixed = EventSequence::new(mixed.events);
        let page = line(&read_plain(&mixed, json!({})).sheet, 0, 0);
        assert_eq!(page[..4], line(&got.sheet, 0, 0)[..]);
        assert!(page[4..].iter().all(|(_, (_, d))| d % 3 != 0), "{page:?}");
        // a whole line in triplets, over a barline: a group to each beat
        let swung: Vec<Value> = (0..8)
            .flat_map(|beat| {
                let at = f64::from(beat);
                [
                    json!({"at": at, "data": {"midinote": 60, "dur": 2.0 * third}}),
                    json!({"at": at + 2.0 * third, "data": {"midinote": 62, "dur": third}}),
                ]
            })
            .collect();
        let got = read_plain(&sequence(Value::Array(swung)), json!({"tuplets": [3]}));
        let mei = sheet_to_mei(&got.sheet).expect("a page of triplets");
        assert_eq!(mei.matches("<tuplet").count(), 8, "{mei}");
    }

    /// **The end of a note makes no tuplet by itself**: a note alone on its beat
    /// that is let go of at a third of it is a plain value.
    #[test]
    fn a_note_alone_on_its_beat_is_no_tuplet() {
        let seq = sequence(json!([
            {"at": 1.0, "data": {"midinote": 60, "dur": 0.34}},
            {"at": 3.01, "data": {"midinote": 62, "dur": 0.32}},
        ]));
        let got = read_plain(&seq, json!({"division": 8, "tuplets": [3]}));
        let page = line(&got.sheet, 0, 0);
        assert!(page.iter().all(|(_, (_, d))| d % 3 != 0), "{page:?}");
    }

    /// **A note played early is held as its fellows are**: how long it sounds
    /// is measured on the grid of the beat it is written in.
    #[test]
    fn the_first_note_of_a_triplet_played_early_sounds_as_the_others() {
        let third = 1.0 / 3.0;
        let seq = sequence(json!([
            {"at": 0.0, "data": {"midinote": 60, "dur": 0.5, "sustain": 0.5}},
            {"at": 0.99, "data": {"midinote": 62, "dur": third, "sustain": 0.32}},
            {"at": 1.0 + third, "data": {"midinote": 64, "dur": third, "sustain": 0.32}},
            {"at": 1.0 + 2.0 * third, "data": {"midinote": 65, "dur": third, "sustain": 0.32}},
        ]));
        let got = read_plain(&seq, json!({"tuplets": [3]}));
        let held: Vec<_> = got.sheet.staves[0].voices[0]
            .items
            .iter()
            .filter(|item| item.dur() == Ratio::new(1, 12))
            .filter_map(|item| Some(item.marks()?.sounding))
            .collect();
        assert_eq!(held, [None, None, None], "each its whole value");
    }

    /// **A tuplet the last note leaves open is filled with a rest**, in voices
    /// and in one voice of ties: a page writes a tuplet whole or not at all.
    #[test]
    fn a_sequence_that_ends_inside_a_tuplet_makes_a_page() {
        let third = 1.0 / 3.0;
        for writing in ["voices", "ties"] {
            for count in 1..=7 {
                let events: Vec<Value> = (0..count)
                    .map(|i| {
                        json!({"at": f64::from(i) * third,
                            "data": {"midinote": 60 + i, "dur": third}})
                    })
                    .collect();
                let mut seq = sequence(Value::Array(events));
                if writing == "ties" {
                    seq.parts = serde_json::from_value(json!([
                        {"staves": 1, "writing": {"polyphony": "ties"}}
                    ]))
                    .expect("a part");
                }
                let got = read_plain(&seq, json!({"tuplets": [3]}));
                let page = sheet_to_mei(&got.sheet);
                assert!(page.is_ok(), "{count} in {writing}: {page:?}");
                let items = line(&got.sheet, 0, 0);
                let notes = items.iter().filter(|(midis, _)| !midis.is_empty());
                assert_eq!(notes.count(), count as usize, "{items:?}");
                let lasts: f64 = items.iter().map(|(_, (n, d))| *n as f64 / *d as f64).sum();
                let beats = lasts * 4.0;
                assert!((beats - beats.round()).abs() < 1e-9, "{items:?}");
            }
        }
    }

    #[test]
    fn levels_are_read_back_as_dynamics_and_a_made_curve_as_a_hairpin() {
        let notes = json!([
            {"at": 0.0, "data": {"midinote": 60, "dur": 1.0, "amp": 0.05}},
            {"at": 1.0, "data": {"midinote": 62, "dur": 1.0, "amp": 0.052}},
            {"at": 2.0, "data": {"midinote": 64, "dur": 1.0, "amp": 0.17}},
            {"at": 3.0, "data": {"midinote": 65, "dur": 1.0, "amp": 0.17}},
        ]);
        let seq = sequence(notes.clone());
        let got = read_plain(&seq, json!({}));
        let said: Vec<Option<String>> = got.sheet.staves[0].voices[0]
            .items
            .iter()
            .map(|item| item.marks().and_then(|m| m.dynamic.clone()))
            .collect();
        assert_eq!(said, [Some("p".into()), None, Some("f".into()), None]);
        assert!(
            read_plain(&seq, json!({"dynamics": false})).sheet.staves[0].voices[0]
                .items
                .iter()
                .all(|item| item.marks().is_none_or(|m| m.dynamic.is_none()))
        );

        // a curve of steps and a straight ramp: a dynamic, a hairpin, a dynamic
        let mut seq: EventSequence = serde_json::from_value(json!({
            "events": notes,
            "automation": [{"id": 0, "target": {"cc": 11, "channel": 0}, "points": [
                {"at": 0.0, "value": 49.0},
                {"at": 2.0, "value": 96.0, "data": {"shape": SHAPE_HOLD}},
            ]}],
        }))
        .unwrap();
        let got = read_plain(&seq, json!({}));
        let first = got.sheet.staves[0].voices[0].items[0].id();
        let third = got.sheet.staves[0].voices[0].items[2].id();
        assert_eq!(
            got.sheet.spanners,
            vec![Spanner {
                kind: "crescendo".into(),
                from: first,
                to: third,
                join: None,
                ratio: None,
            }]
        );
        assert_eq!(
            got.sheet.staves[0].voices[0].items[2]
                .marks()
                .unwrap()
                .dynamic
                .as_deref(),
            Some("f")
        );
        // drawn by hand, it is no hairpin
        seq.automation[0].points[0].data = crate::Opaque(json!({"shape": 5, "curve": 3.0}));
        assert!(read_plain(&seq, json!({})).sheet.spanners.is_empty());
    }

    /// **A chord has the dynamic of its loudest note**, whichever key came
    /// down first, and so do two voices that start together: one mark, the
    /// staff's.
    #[test]
    fn what_starts_together_has_the_dynamic_of_its_loudest_note() {
        let note = |at: f64, key: i32, dur: f64, velocity: i32| json!({"at": at, "data": {"midinote": key, "dur": dur, "velocity": velocity}});
        let quiet = note(0.0, 60, 1.0, 50);
        let said = |events: Vec<Value>| -> Vec<Option<String>> {
            let got = read_plain(&sequence(Value::Array(events)), json!({}));
            (got.sheet.staves[0].voices.iter())
                .flat_map(|voice| &voice.items)
                .filter_map(|item| item.marks().map(|m| m.dynamic.clone()))
                .collect()
        };
        let chord = [note(1.0, 48, 1.0, 50), note(1.0, 72, 1.0, 110)];
        let low = said(vec![quiet.clone(), chord[0].clone(), chord[1].clone()]);
        let high = said(vec![quiet.clone(), chord[1].clone(), chord[0].clone()]);
        assert_eq!(low, high);
        assert!(low[1].is_some() && low[0] != low[1], "{low:?}");
        // a long bass under two notes of a melody, struck with the first
        let voices = said(vec![
            quiet,
            note(1.0, 48, 2.0, 50),
            note(1.0, 72, 1.0, 110),
            note(2.0, 74, 1.0, 110),
        ]);
        let marks: Vec<_> = voices.iter().flatten().collect();
        assert_eq!(
            marks.len(),
            2,
            "one at the start, one as it changes: {voices:?}"
        );
    }

    /// **A line played at one level is written with no dynamic**, whatever
    /// the level: one the interpreter's stress of a downbeat would give is
    /// not a dynamic of the note there.
    #[test]
    fn a_line_at_one_level_has_no_dynamic() {
        let mut levels: Vec<Option<f64>> = (1..=127).map(|v| Some(f64::from(v) / 127.0)).collect();
        // the level of an event that says none
        levels.push(None);
        for amp in levels {
            let notes: Vec<Value> = [(0.0, 1.0), (2.0, 2.0), (4.0, 1.0), (5.0, 1.0)]
                .iter()
                .map(|(at, dur)| {
                    let mut data = json!({"midinote": 60, "dur": dur});
                    if let Some(amp) = amp {
                        data["amp"] = json!(amp);
                    }
                    json!({"at": at, "data": data})
                })
                .collect();
            let got = read_plain(&sequence(Value::Array(notes)), json!({}));
            let said = got.sheet.staves[0].voices[0]
                .items
                .iter()
                .find_map(|item| item.marks().and_then(|m| m.dynamic.clone()));
            assert_eq!(said, None, "at {amp:?}");
        }
    }

    #[test]
    fn a_score_rendered_is_read_back_as_it_was_written() {
        let mei_in = clausters_notation::voice_to_sheet(&[], "3/4", "F4", "Eb");
        let mut score = mei_in;
        let pitch = |step, alter, octave| Pitch {
            step,
            alter,
            octave,
            forced: false,
        };
        let note = |id, p: Pitch, dur: (i64, i64), marks: Marks| Item::Note {
            id,
            pitches: vec![p],
            dur: Ratio::new(dur.0, dur.1),
            tie: false,
            marks,
        };
        score.staves[0].voices = vec![Voice {
            items: vec![
                note(
                    1,
                    pitch(Step::F, -1, 3),
                    (1, 4),
                    Marks {
                        dynamic: Some("p".into()),
                        fingering: Some("3".into()),
                        ..Marks::default()
                    },
                ),
                Item::Rest {
                    id: 2,
                    dur: Ratio::new(1, 8),
                },
                note(
                    3,
                    pitch(Step::E, 1, 3),
                    (1, 8),
                    Marks {
                        articulations: vec!["stacc".into()],
                        ..Marks::default()
                    },
                ),
                Item::Note {
                    id: 4,
                    pitches: vec![pitch(Step::C, 0, 3), pitch(Step::G, 0, 3)],
                    dur: Ratio::new(1, 4),
                    tie: false,
                    marks: Marks::default(),
                },
                note(5, pitch(Step::B, -1, 2), (3, 4), Marks::default()),
            ],
        }];
        score.spanners = vec![Spanner {
            kind: "slur".into(),
            from: 3,
            to: 5,
            join: None,
            ratio: None,
        }];
        score.controls = vec![Control {
            kind: "tempo".into(),
            on: 1,
            text: "Lento".into(),
            bpm: Some(60.0),
        }];
        score.header.title = "Back".into();
        let rendered = render(&score, &Interpretation::default()).unwrap();
        let got = read_plain(&rendered, json!({}));
        // the same page: its notes as written, its marks, what has two ends
        assert_eq!(
            sheet_to_mei(&got.sheet).unwrap(),
            sheet_to_mei(&{
                let mut again = score.clone();
                again.assign_ids();
                again
            })
            .unwrap()
        );
        assert_eq!(got.sheet.staves[0].clef, "F4");
        assert_eq!(got.sheet.header.title, "Back");
        let first = &got.sheet.staves[0].voices[0].items[0];
        assert_eq!(
            first.pitches()[0],
            pitch(Step::F, -1, 3),
            "an F flat stays one"
        );
        assert_eq!(first.marks().unwrap().fingering.as_deref(), Some("3"));
        assert_eq!(got.sheet.controls.len(), 1);
        assert_eq!(got.sheet.controls[0].bpm, Some(60.0));
    }

    #[test]
    fn a_staff_is_named_and_transposed_by_its_part() {
        let mut seq = sequence(json!([
            {"at": 0.0, "data": {"midinote": 72, "dur": 1.0, "channel": 0}},
            {"at": 0.0, "data": {"midinote": 48, "dur": 1.0, "channel": 1}},
            {"at": 0.0, "data": {"midinote": 62, "dur": 1.0, "channel": 2}},
        ]));
        seq.parts = vec![
            crate::events::Part {
                name: "Piano".into(),
                abbr: "Pno.".into(),
                staves: 2,
                ..crate::events::Part::default()
            },
            crate::events::Part {
                name: "Clarinet in B flat".into(),
                transpose: -2,
                ..crate::events::Part::default()
            },
        ];
        let sheet = read_plain(&seq, json!({})).sheet;
        let named: Vec<(&str, &str, i32)> = sheet
            .staves
            .iter()
            .map(|s| (s.label.as_str(), s.abbr.as_str(), s.transpose))
            .collect();
        assert_eq!(
            named,
            vec![
                ("Piano", "Pno.", 0),
                ("", "", 0),
                ("Clarinet in B flat", "", -2)
            ]
        );
    }

    fn part(value: Value) -> crate::events::Part {
        serde_json::from_value(value).expect("a part")
    }

    /// The notes of a sequence as `(at, midinote, dur, sustain)`, in order.
    fn heard(seq: &EventSequence) -> Vec<(f64, i64, f64, f64)> {
        let mut out: Vec<(f64, i64, f64, f64)> = seq
            .events
            .iter()
            .map(|event| {
                let keys = event.keys();
                let number = |key: &str| keys.get(key).and_then(Value::as_f64).unwrap_or(0.0);
                (
                    event.at.0,
                    number("midinote") as i64,
                    number("dur"),
                    number("sustain"),
                )
            })
            .collect();
        out.sort_by(|a, b| a.partial_cmp(b).unwrap());
        out
    }

    #[test]
    fn a_part_reads_its_channels_onto_its_staves() {
        let mut seq = sequence(json!([
            {"at": 0.0, "data": {"midinote": 72, "dur": 1.0, "channel": 3}},
            {"at": 0.0, "data": {"midinote": 48, "dur": 1.0, "channel": 3}},
            {"at": 0.0, "data": {"midinote": 79, "dur": 1.0, "channel": 0}},
            {"at": 0.0, "data": {"midinote": 60, "dur": 1.0, "channel": 5}},
        ]));
        seq.parts = vec![
            part(json!({"name": "Flute", "channels": [0]})),
            part(json!({"name": "Piano", "staves": 2, "channels": [3]})),
        ];
        let sheet = read_plain(&seq, json!({})).sheet;
        let staves: Vec<Vec<i32>> = sheet
            .staves
            .iter()
            .map(|staff| {
                staff.voices[0]
                    .items
                    .iter()
                    .flat_map(|item| item.pitches().iter().map(Pitch::midi))
                    .collect()
            })
            .collect();
        // the flute's staff, the piano's two split at middle C, and a channel
        // no part plays on a staff of its own
        assert_eq!(staves, vec![vec![79], vec![72], vec![48], vec![60]]);
        assert_eq!(sheet.staves[1].label, "Piano");
    }

    #[test]
    fn a_part_writes_as_many_voices_a_staff_as_it_says() {
        let mut seq = sequence(json!([
            {"at": 0.0, "data": {"midinote": 60, "dur": 4.0}},
            {"at": 0.0, "data": {"midinote": 72, "dur": 1.0}},
            {"at": 1.0, "data": {"midinote": 74, "dur": 1.0}},
        ]));
        assert_eq!(read_plain(&seq, json!({})).sheet.staves[0].voices.len(), 2);
        seq.parts = vec![part(
            json!({"writing": {"polyphony": "voices", "voices_per_staff": 1}}),
        )];
        assert_eq!(read_plain(&seq, json!({})).sheet.staves[0].voices.len(), 1);
    }

    /// **A part written with ties is one voice of chords**: each note cut
    /// where another starts or ends and tied across, a pitch repeated under
    /// a held one attacked again -- and it sounds as the same part written in
    /// voices, reads back as itself, and changes nothing of the events.
    #[test]
    fn a_part_written_with_ties_is_one_voice_of_chords() {
        // C held a whole note, E twice under it, then G
        let mut seq = sequence(json!([
            {"at": 0.0, "data": {"midinote": 60, "dur": 4.0}},
            {"at": 0.0, "data": {"midinote": 64, "dur": 1.0}},
            {"at": 1.0, "data": {"midinote": 64, "dur": 1.0}},
            {"at": 2.0, "data": {"midinote": 67, "dur": 2.0}},
        ]));
        let events = seq.events.clone();
        let voices = read_plain(&seq, json!({}));
        seq.edit(crate::events::EventsIntent::SetParts {
            parts: vec![part(
                json!({"writing": {"polyphony": "ties", "voices_per_staff": 1}}),
            )],
        })
        .unwrap();
        assert_eq!(seq.events, events, "the writing changes no event");
        let ties = read_plain(&seq, json!({}));
        assert_eq!(ties.sheet.staves[0].voices.len(), 1);
        assert_eq!(
            line(&ties.sheet, 0, 0),
            vec![
                (vec![60, 64], (1, 4)),
                (vec![60, 64], (1, 4)),
                (vec![60, 67], (1, 2)),
            ]
        );
        let tie_of = |item: &Item| match item {
            Item::Note { tie, marks, .. } => (*tie, marks.tied.iter().map(Pitch::midi).collect()),
            Item::Rest { .. } => (false, Vec::new()),
        };
        let items = &ties.sheet.staves[0].voices[0].items;
        let said: Vec<(bool, Vec<i32>)> = items.iter().map(tie_of).collect();
        assert_eq!(
            said,
            vec![(true, vec![60]), (true, Vec::new()), (false, Vec::new())],
            "the repeated E is attacked again"
        );
        assert!(sheet_to_mei(&ties.sheet).is_ok());

        // the two writings sound the same
        let interp = Interpretation::default();
        let as_voices = render(&voices.sheet, &interp).unwrap();
        let as_ties = render(&ties.sheet, &interp).unwrap();
        assert_eq!(heard(&as_voices), heard(&as_ties));

        // what the page renders reads back as the page
        let mut again = as_ties.clone();
        again.parts.clone_from(&seq.parts);
        let back = read_plain(&again, json!({}));
        assert_eq!(
            sheet_to_mei(&back.sheet).unwrap(),
            sheet_to_mei(&ties.sheet).unwrap()
        );

        // and back to voices: the same events, read as before
        seq.edit(crate::events::EventsIntent::SetParts { parts: Vec::new() })
            .unwrap();
        assert_eq!(seq.events, events);
        assert_eq!(read_plain(&seq, json!({})).sheet, voices.sheet);
    }

    /// **What a page renders reads back as that page**, for any sequence
    /// written as notation: a sequence read into a page, rendered and read
    /// again gives the same page, written in voices or with ties. The
    /// sequences are made by a seeded generator, so a failure names its seed.
    #[test]
    fn a_page_rendered_reads_back_as_itself() {
        let mut state: u64 = 0x2545_f491_4f6c_dd1d;
        let mut next = |below: u64| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state % below
        };
        for seed in 0..200 {
            let count = 2 + next(10);
            let events: Vec<Value> = (0..count)
                .map(|_| {
                    json!({
                        "at": next(32) as f64 / 4.0,
                        "data": {
                            "midinote": 48 + next(36),
                            "dur": (1 + next(8)) as f64 / 4.0,
                            "channel": next(2),
                        }
                    })
                })
                .collect();
            for polyphony in ["voices", "ties"] {
                let mut seq = sequence(Value::Array(events.clone()));
                seq.parts = vec![part(json!({
                    "staves": 2,
                    "writing": {"polyphony": polyphony, "voices_per_staff": 2},
                }))];
                let page = read_plain(&seq, json!({})).sheet;
                let mut rendered = render(&page, &Interpretation::default())
                    .unwrap_or_else(|why| panic!("seed {seed}, {polyphony}: {why}"));
                rendered.parts.clone_from(&seq.parts);
                let back = read_plain(&rendered, json!({})).sheet;
                assert_eq!(
                    sheet_to_mei(&back).unwrap(),
                    sheet_to_mei(&page).unwrap(),
                    "seed {seed}, {polyphony}: {events:?}"
                );
            }
        }
    }

    /// **A page made from events has its beams**, by the groups of its
    /// measures, and one that had a hand's keeps them in the sequence: a beam
    /// broken, a note left loose. What the groups give is not said there, so a
    /// note moved in a roll is beamed where it lands.
    #[test]
    fn a_page_has_the_beams_its_groups_give_and_keeps_a_hands() {
        use clausters_notation::{Op, apply};
        let beams = |sheet: &Sheet| -> Vec<(usize, usize)> {
            let at = |id| sheet.locate(id).unwrap().2;
            let mut out: Vec<_> = (sheet.spanners.iter())
                .filter(|s| s.kind == "beam")
                .map(|s| (at(s.from), at(s.to)))
                .collect();
            out.sort_unstable();
            out
        };
        let events: Vec<Value> = (0..8)
            .map(|k| {
                json!({"id": k + 1, "at": k as f64 * 0.5, "data": {
                "midinote": 60 + k, "dur": 0.5, "sustain": 0.5}})
            })
            .collect();
        let page = read_plain(&sequence(json!(events)), json!({})).sheet;
        assert_eq!(beams(&page), [(0, 1), (2, 3), (4, 5), (6, 7)]);

        let id = |k: usize| page.staves[0].voices[0].items[k].id();
        let how = |ids: &[usize], how: &str| Op::Beam {
            ids: ids.iter().map(|&k| id(k)).collect(),
            how: how.into(),
        };
        let mut hand = page.clone();
        for op in [how(&[1, 2], "join"), how(&[4], "none")] {
            hand = apply(hand, &op).unwrap();
        }
        assert_eq!(beams(&hand), [(1, 2), (6, 7)]);
        let interp = clausters_notation::default_interpretation();
        let rendered = super::super::score::render(&hand, &interp).unwrap();
        let said = rendered.notation.as_ref().unwrap()["spanners"]
            .as_array()
            .unwrap();
        assert_eq!(said.iter().filter(|s| s["kind"] == "beam").count(), 1);
        let back = read_plain(&rendered, json!({})).sheet;
        assert_eq!(beams(&back), beams(&hand));
        assert!(back.spanners.iter().all(|s| s.kind == "beam"));
    }

    /// **The empty measures of a page come back**, after its music and with no
    /// music at all, and a page that has the notes to fill them gains none.
    #[test]
    fn a_page_keeps_its_empty_measures() {
        let heard = json!([{"at": 0.0, "data": {"midinote": 60, "dur": 1.0}}]);
        for events in [json!([]), heard] {
            let page = read_plain(&sequence(events), json!({})).sheet;
            let page = clausters_notation::insert_measures(page, 2, 3).expect("inserts");
            let mut seq = render(&page, &Interpretation::default()).expect("renders");
            let count = |seq: &EventSequence| {
                let back = read_plain(seq, json!({})).sheet;
                clausters_notation::measure_count(&back)
            };
            assert_eq!(count(&seq), 4);
            let late = json!({"at": 14.0, "data": {"midinote": 60, "dur": 1.0}});
            seq.events
                .push(serde_json::from_value(late).expect("an event"));
            assert_eq!(count(&seq), 4);
        }
    }

    /// **Every note of a tuplet comes back where it was and as long**,
    /// whatever divides it, wherever it starts and though it ends on rests,
    /// which no event says; and the page it comes back as is written.
    #[test]
    fn a_tuplet_that_ends_on_rests_keeps_its_notes() {
        let of = |n, d| Ratio::new(n, d);
        // what comes before it, its parts and what each lasts
        let shapes = [
            (Ratio::ZERO, 6, of(1, 24)),
            (Ratio::ZERO, 5, of(1, 20)),
            (Ratio::ZERO, 7, of(1, 28)),
            (Ratio::ZERO, 3, of(1, 6)),
            (Ratio::ZERO, 5, of(1, 10)),
            (Ratio::ZERO, 3, of(1, 24)),
            (of(1, 8), 3, of(1, 12)),
            (of(7, 8), 3, of(1, 12)),
            (Ratio::ZERO, 4, of(3, 32)),
        ];
        for (before, count, each) in shapes {
            for sounding in 1..=count {
                let mut items = Vec::new();
                let note = |id, dur| Item::Note {
                    id,
                    pitches: vec![Pitch::from_midi(60, false)],
                    dur,
                    tie: false,
                    marks: Marks::default(),
                };
                if before.is_positive() {
                    items.push(note(90, before));
                }
                items.extend((1..=count).map(|k| match k <= sounding {
                    true => note(k, each),
                    false => Item::Rest { id: k, dur: each },
                }));
                items.push(note(91, of(1, 4)));
                let mut page = Sheet::default();
                page.staves[0].voices = vec![Voice { items }];
                let seq = render(&page, &Interpretation::default()).expect("renders");
                let back = read_plain(&seq, json!({})).sheet;
                let notes = |sheet: &Sheet| -> Vec<(Ratio, Ratio)> {
                    let mut at = Ratio::ZERO;
                    let mut out = Vec::new();
                    for item in &sheet.staves[0].voices[0].items {
                        if item.sounds() {
                            out.push((at, item.dur()));
                        }
                        at = at + item.dur();
                    }
                    out
                };
                let what = format!("{sounding} of {count}, each {each}, from {before}");
                assert_eq!(notes(&back), notes(&page), "{what}");
                sheet_to_mei(&back).unwrap_or_else(|why| panic!("{what}: {why}"));
            }
        }
    }

    /// **A score with a repeat comes back written out as it is played**: what
    /// follows the repeat in the meter and the key it was in, a second pass
    /// with its ties, its slurs and its words, and a sharp nobody spelled by
    /// the key where it is.
    #[test]
    fn a_score_with_a_repeat_comes_back_written_out() {
        use clausters_notation::{Control, Meter};
        let note = |id: u64, midi: i32, dur: Ratio, tie: bool| Item::Note {
            id,
            pitches: vec![Pitch::from_midi(midi, true)],
            dur,
            tie,
            marks: Marks::default(),
        };
        let of = Ratio::new;
        let mut page = Sheet {
            key: "G".into(),
            ..Sheet::default()
        };
        page.staves[0].voices = vec![Voice {
            items: vec![
                note(1, 67, of(1, 1), true),
                note(2, 67, of(1, 2), false),
                note(3, 69, of(1, 2), false),
                note(4, 65, of(3, 4), false),
                note(5, 70, of(3, 4), false),
            ],
        }];
        page.grid.meters.push(Meter {
            measure: 2,
            count: 3,
            unit: 4,
        });
        page.grid.keys.push((2, "F".into()));
        page.grid.barlines = vec![(1, "rptend".into())];
        page.spanners = vec![Spanner {
            kind: "slur".into(),
            from: 1,
            to: 3,
            join: None,
            ratio: None,
        }];
        page.controls = vec![Control {
            kind: "dir".into(),
            on: 3,
            text: "dolce".into(),
            bpm: None,
        }];
        let mut seq = render(&page, &Interpretation::default()).expect("renders");
        assert_eq!(
            super::super::counted::bars(&seq),
            [0.0, 4.0, 1.0, 16.0, 3.0, 5.0]
        );
        assert_eq!(seq.key_at(15.0).as_deref(), Some("G"));
        assert_eq!(seq.key_at(16.0).as_deref(), Some("F"));
        // one note its number alone says: a flat where the key has flats
        if let Value::Object(keys) = &mut seq.events.last_mut().unwrap().data.0 {
            keys.remove("pitches");
            keys.remove("spelling");
        }
        let back = read_plain(&seq, json!({})).sheet;
        let written: Vec<(i32, Ratio, bool)> = back.staves[0].voices[0]
            .items
            .iter()
            .map(|item| match item {
                Item::Note { dur, tie, .. } => (item.pitches()[0].midi(), *dur, *tie),
                Item::Rest { dur, .. } => (0, *dur, false),
            })
            .collect();
        let pass = [
            (67, of(1, 1), true),
            (67, of(1, 2), false),
            (69, of(1, 2), false),
        ];
        let after = [(65, of(3, 4), false), (70, of(3, 4), false)];
        assert_eq!(written, [&pass[..], &pass[..], &after[..]].concat());
        assert_eq!(back.grid, clausters_notation::written_out(&page).sheet.grid);
        assert_eq!(back.spanners.len(), 2, "a slur in each pass");
        assert_eq!(back.controls.len(), 2, "the words in each pass");
        let last = back.staves[0].voices[0].items.last().unwrap();
        assert_eq!(last.pitches()[0].alter, -1, "B flat, not A sharp");
    }

    #[test]
    fn a_sequence_is_read_as_its_stored_reading_says() {
        let mut seq = sequence(json!([
            {"at": 0.0, "data": {"midinote": 60, "dur": 1.0}},
            {"at": 3.0, "data": {"midinote": 62, "dur": 1.0}},
        ]));
        assert_eq!(Transcription::of(&seq), Transcription::default());
        seq.edit(crate::events::EventsIntent::SetReading {
            reading: Some(json!({"meter": "3/4"})),
        })
        .unwrap();
        let how = Transcription::of(&seq);
        assert_eq!(how.meter.as_deref(), Some("3/4"));
        assert_eq!(how.division, 16, "what it leaves out keeps its default");
        let sheet = read(&seq, &how, &Interpretation::default()).unwrap().sheet;
        assert_eq!(sheet.grid, Grid::uniform(3, 4));
        // an opener's options go over it, one by one
        let given = Transcription::over(&seq, &json!({"division": 8})).unwrap();
        assert_eq!((given.meter.as_deref(), given.division), (Some("3/4"), 8));
        assert_eq!(Transcription::over(&seq, &json!({})).unwrap(), how);
        assert_eq!(Transcription::over(&seq, &Value::Null).unwrap(), how);
        assert!(Transcription::over(&seq, &json!([])).is_err());
        // and a reading the options refuse is not stored
        assert!(
            seq.edit(crate::events::EventsIntent::SetReading {
                reading: Some(json!({"division": "sixteen"})),
            })
            .unwrap_err()
            .contains("reading")
        );
    }
}
