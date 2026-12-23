//! **The notes editor's panel**: the inspector of the selected notes and the
//! list of the sequence's events, beside the roll (`crate::panels`).
//!
//! Both show what the sequence holds and follow the roll's selection both
//! ways: the roll tells what the hand marked (`marked`), the inspector shows
//! those notes and the list selects their rows, and a row chosen in the list
//! marks its note on the roll. A value set in the inspector is written on
//! every selected note **as the roll would write it**: the notes are reported
//! to the roll's own reading (`clausters_editing::notes::intake`) with that
//! value changed, so each mode keeps its rules -- a written value on the
//! reading's grid in notation mode, the page's keys dropped where MIDI mode
//! contradicts them -- and the edit is one entry of the sequence's history.
//!
//! What the inspector shows of the selection is one value a field when the
//! notes agree, and when they do not how far all of them are moved, or none
//! with the switch *Relative* off ([`crate::fields`]): a parameter the window declares, which the
//! field names ([`crate::parameters`]), so a drag of it is one entry. A note's
//! time and length are beats and their fields seconds, as every time's is,
//! written as the roll's ruler counts: what the notes share is asked in beats,
//! and what is typed lands on one.
//!
//! The panel's widgets are named here ([`names`]) and numbered by the caller
//! with the dialog's, so a window composed without them has no panel.

use serde_json::{Map, Value, json};

use clausters_core::analysis::scale::note_name;
use clausters_core::timing::counting;
use clausters_document::EventSequence;
use clausters_editing::conversation::Correction;
use clausters_editing::events::label_of;
use clausters_editing::notes::{self as roll, Axis, Editing, Mode, YDomain};

use crate::fields::{self, Field, Own, Reading};

/// How wide the panel's column is.
pub const WIDTH: f64 = 360.0;

/// What the panel is called: the selected notes inspected, and the events
/// of the sequence listed.
pub const TITLE: &str = "Inspector";

/// The prefix the inspector's fields are named under.
pub const INSPECT: &str = "inspect";

/// The switch that says whether the fields move the notes together.
pub const RELATIVE: &str = "inspect:relative";

/// The name of the list of events.
pub const LIST: &str = "events:list";

/// The inspector's fields ([`crate::fields`]).
const FIELDS: [Field; 5] = [
    Field {
        name: "at",
        label: "Time",
        min: 0.0,
        max: 1.0e6,
        step: 0.25,
        time: true,
    },
    Field {
        name: "length",
        label: "Length",
        min: 0.0,
        max: 1.0e4,
        step: 0.25,
        time: true,
    },
    Field {
        name: "pitch",
        label: "Pitch",
        min: 0.0,
        max: 127.0,
        step: 1.0,
        time: false,
    },
    Field {
        name: "velocity",
        label: "Velocity",
        min: 1.0,
        max: 127.0,
        step: 1.0,
        time: false,
    },
    Field {
        name: "channel",
        label: "Channel",
        min: 1.0,
        max: 16.0,
        step: 1.0,
        time: false,
    },
];

/// **Every widget of the panel, by name**, for a caller to number.
#[must_use]
pub fn names() -> Vec<String> {
    FIELDS
        .iter()
        .map(|field| format!("{INSPECT}:{}", field.name))
        .chain([RELATIVE.to_string(), LIST.to_string()])
        .collect()
}

/// What the inspector's fields are called.
pub(crate) fn fields() -> impl Iterator<Item = &'static str> {
    FIELDS.iter().map(|field| field.name)
}

/// The ids the caller numbered the panel's widgets with.
pub type Ids = crate::forms::Ids;

/// One note the roll draws, as the inspector reads it: its id, its onset and
/// length in beats, its value on the roll's axis, its velocity and its
/// channel counted from 1 -- and its place in the roll's report, in view
/// units, which an inspector edit writes back.
#[derive(Clone, Debug, PartialEq)]
struct Drawn {
    id: u64,
    values: [f64; 5],
    report: [f64; 6],
}

/// The notes the roll draws, in its report's order.
fn drawn(sequence: &EventSequence, domain: &YDomain, axis: &Axis, editing: &Editing) -> Vec<Drawn> {
    let projection = roll::project(sequence, domain, axis, editing);
    projection
        .note_ids
        .iter()
        .enumerate()
        .filter_map(|(i, id)| {
            let q = projection.notes.get(i * 5..i * 5 + 5)?;
            let at = axis.beat(q[0]);
            let length = axis.beat(q[0] + q[1]) - at;
            Some(Drawn {
                id: *id,
                values: [at, length, q[2], q[3], q[4] + 1.0],
                report: [*id as f64, q[0], q[1], q[2], q[3], q[4]],
            })
        })
        .collect()
}

/// **How the inspector stands**: whether its fields move the notes together
/// where they differ, and how far each has.
pub struct Way<'a> {
    pub relative: bool,
    pub moved: &'a dyn Fn(&str) -> f64,
}

/// What each field is of the notes `marked`, and the first one's values.
/// `None` with nothing marked.
fn readings(notes: &[Drawn], marked: &[u64], relative: bool) -> Option<([Reading; 5], [f64; 5])> {
    let held: Vec<[f64; 5]> = notes
        .iter()
        .filter(|n| marked.contains(&n.id))
        .map(|n| n.values)
        .collect();
    let first = *held.first()?;
    let of = |i: usize| fields::reading(held.iter().map(|v| v[i]), relative);
    let mut out = [Reading::Change; 5];
    for (i, reading) in out.iter_mut().enumerate() {
        *reading = of(i)?;
    }
    Some((out, first))
}

/// **The beat the field `name` moves of the first note**: its start, or its
/// end where the field is its length.
fn edge(name: &str, first: [f64; 5]) -> f64 {
    if name == "length" {
        first[0] + first[1]
    } else {
        first[0]
    }
}

/// **What the field `name` shows of its value `shown`**, the first note
/// starting at beat `at`: seconds where it is a time, else the value rounded.
fn worth(name: &str, shown: f64, at: f64, axis: &Axis) -> f64 {
    let secs = |beat: f64| axis.map.secs_at(beat);
    match name {
        "at" => secs(shown),
        "length" => secs(at + shown) - secs(at),
        _ => round(shown),
    }
}

/// **The list's rows**: every event of the sequence in order, a note with its
/// time, its pitch, its length, its velocity and channel, and in notation
/// mode its written value, staff and voice; a marker with what it sends.
/// Answers the rows and the id of each.
fn rows(sequence: &EventSequence, editing: &Editing) -> (Vec<Value>, Vec<u64>) {
    let runs = roll::bars(sequence);
    let notation = editing.mode == Mode::Notation;
    let mut rows = Vec::new();
    let mut ids = Vec::new();
    for event in &sequence.events {
        let keys = event.keys();
        // bars of four where the sequence states none
        let at = counting::bar_beat(event.at.0, 4.0, runs.as_chunks::<3>().0, 2);
        let row = if let Some(label) = label_of(&event.data.0) {
            let mut row = vec![json!(at), json!("marker"), json!(label)];
            row.extend((0..if notation { 4 } else { 3 }).map(|_| json!("")));
            row
        } else {
            let pitch = clausters_core::events::event::render::pitch_of(keys)
                .midinote(&clausters_core::events::event::render::scale_of(keys));
            let level = clausters_core::events::event::render::level_of(keys);
            let channel = keys.get("channel").and_then(Value::as_f64).unwrap_or(0.0);
            let held = clausters_core::events::event::render::sustain_of(keys);
            let mut row = vec![
                json!(at),
                json!("note"),
                json!(format!(
                    "{} ({})",
                    note_name(pitch.round() as i32),
                    round(pitch)
                )),
                json!(round(held)),
                json!(level.velocity().round() as i64),
                json!(channel as i64 + 1),
            ];
            if notation {
                let value = keys.get("value").and_then(Value::as_array).map_or_else(
                    String::new,
                    |v| match (v.first(), v.get(1)) {
                        (Some(n), Some(d)) => format!("{n}/{d}"),
                        _ => String::new(),
                    },
                );
                let [staff, voice] = roll::staff_voice(keys);
                row.push(json!(format!("{value} {}:{}", staff + 1, voice + 1)));
            }
            row
        };
        rows.push(Value::Array(row));
        ids.push(event.id);
    }
    (rows, ids)
}

use fields::round;

/// The list's columns.
fn columns(editing: &Editing) -> Value {
    let mut columns = vec![
        json!({"title": "Time", "w": 60}),
        json!({"title": "Kind", "w": 46}),
        json!("Pitch"),
        json!({"title": "Length", "w": 50}),
        json!({"title": "Vel", "w": 40}),
        json!({"title": "Ch", "w": 30}),
    ];
    if editing.mode == Mode::Notation {
        columns.push(json!({"title": "Written", "w": 64}));
    }
    Value::Array(columns)
}

/// **What the panel shows now**, for the sequence as it stands and the
/// notes `marked`: each widget's props by its id.
#[allow(clippy::too_many_arguments)] // what the props read
fn props(
    sequence: &EventSequence,
    domain: &YDomain,
    axis: &Axis,
    editing: &Editing,
    marked: &[u64],
    ids: &Ids,
    shows: &dyn Fn(&str) -> Value,
    way: &Way,
) -> Vec<(i32, Map<String, Value>)> {
    let notes = drawn(sequence, domain, axis, editing);
    let read = readings(&notes, marked, way.relative);
    let mut out = Vec::new();
    for (i, field) in FIELDS.iter().enumerate() {
        let Some(id) = ids.get(&format!("{INSPECT}:{}", field.name)) else {
            continue;
        };
        let reading = read.map(|(readings, _)| readings[i]);
        let mut props = fields::props(field, reading, shows(field.name));
        if field.time {
            let first = read.map_or([0.0; 5], |(_, first)| first);
            // how far a time is moved lies where the first one was before
            let start = match reading {
                Some(Reading::Change) => {
                    let edge = axis.map.secs_at(edge(field.name, first));
                    json!(edge - (way.moved)(field.name))
                }
                _ if field.name == "length" => json!(axis.map.secs_at(first[0])),
                _ => Value::Null,
            };
            props.insert("start".into(), start);
        }
        out.push((*id, props));
    }
    if let Some(id) = ids.get(RELATIVE) {
        let mut props = Map::new();
        props.insert("value".into(), json!(i32::from(way.relative)));
        out.push((*id, props));
    }
    if let Some(id) = ids.get(LIST) {
        let (rows, row_ids) = rows(sequence, editing);
        let selected: Vec<usize> = row_ids
            .iter()
            .enumerate()
            .filter(|(_, id)| marked.contains(id))
            .map(|(i, _)| i)
            .collect();
        let mut props = Map::new();
        props.insert("rows".into(), Value::Array(rows));
        props.insert("columns".into(), columns(editing));
        props.insert("selected".into(), json!(selected));
        out.push((*id, props));
    }
    out
}

/// **What the panel shows**, its widgets showing the sequence and the notes
/// `marked`, its times written by the ruler of the widget `roll`; or `None`
/// when the caller numbered none of them.
#[must_use]
#[allow(clippy::too_many_arguments)] // what the props read, and the roll
pub fn panel(
    roll: i32,
    sequence: &EventSequence,
    domain: &YDomain,
    axis: &Axis,
    editing: &Editing,
    marked: &[u64],
    ids: &Ids,
    shows: &dyn Fn(&str) -> Value,
    way: &Way,
) -> Option<Vec<Value>> {
    let shown = props(sequence, domain, axis, editing, marked, ids, shows, way);
    let widget = |id: i32, props: &Map<String, Value>, kind: Value| {
        let mut widget = props.clone();
        widget.insert("id".into(), json!(id));
        if let Value::Object(more) = kind {
            widget.extend(more);
        }
        Value::Object(widget)
    };
    let mut numbers = Vec::new();
    let mut list = Vec::new();
    for (id, props) in &shown {
        let name = ids.iter().find(|(_, i)| *i == id).map(|(n, _)| n.as_str());
        match name {
            Some(LIST) => list.push(widget(
                *id,
                props,
                json!({"type": "table", "multiple": true, "h": 320}),
            )),
            Some(RELATIVE) => {
                let kind = json!({"type": "toggle", "label": fields::RELATIVE});
                numbers.insert(0, widget(*id, props, kind));
            }
            Some(name) => {
                let named = name.strip_prefix(INSPECT).and_then(|n| n.strip_prefix(':'));
                let Some(field) = FIELDS.iter().find(|f| Some(f.name) == named) else {
                    continue;
                };
                numbers.push(fields::widget(*id, field, props, roll));
            }
            None => {}
        }
    }
    crate::panels::parted(vec![("Selection", numbers), ("Events", list)])
}

/// **What the panel's widgets are corrected with**, for the sequence as it
/// stands and the notes `marked`.
#[must_use]
#[allow(clippy::too_many_arguments)] // what the props read
pub fn corrections(
    sequence: &EventSequence,
    domain: &YDomain,
    axis: &Axis,
    editing: &Editing,
    marked: &[u64],
    ids: &Ids,
    shows: &dyn Fn(&str) -> Value,
    way: &Way,
) -> Vec<Correction> {
    crate::parameters::stated_apart(props(
        sequence, domain, axis, editing, marked, ids, shows, way,
    ))
}

/// **What each field is worth over the notes `marked`**: its name and the value
/// they share, how far it has moved them, or the first's where it shows none;
/// zero with nothing marked.
pub(crate) fn worths(
    sequence: &EventSequence,
    domain: &YDomain,
    axis: &Axis,
    editing: &Editing,
    marked: &[u64],
    way: &Way,
) -> Vec<(&'static str, f64)> {
    let read = readings(
        &drawn(sequence, domain, axis, editing),
        marked,
        way.relative,
    );
    let of = |(i, field): (usize, &Field)| {
        let worth = read.map_or(0.0, |(readings, first)| match readings[i] {
            Reading::Change => (way.moved)(field.name),
            Reading::Shared(v) | Reading::Mixed(v) => worth(field.name, v, first[0], axis),
        });
        (field.name, worth)
    };
    FIELDS.iter().enumerate().map(of).collect()
}

/// **Whether the field `name` is a change** over the notes `marked`.
pub(crate) fn is_change(
    sequence: &EventSequence,
    domain: &YDomain,
    axis: &Axis,
    editing: &Editing,
    marked: &[u64],
    relative: bool,
    name: &str,
) -> bool {
    let notes = drawn(sequence, domain, axis, editing);
    let place = FIELDS.iter().position(|f| f.name == name);
    let read = readings(&notes, marked, relative);
    matches!((place, read), (Some(i), Some((read, _))) if read[i] == Reading::Change)
}

/// **The ids of the events the rows `rows` show**, as the list numbers them.
#[must_use]
pub fn ids_of_rows(sequence: &EventSequence, rows: &[usize]) -> Vec<u64> {
    rows.iter()
        .filter_map(|r| sequence.events.get(*r))
        .map(|e| e.id)
        .collect()
}

/// What the field `name` can give a note.
fn limits(name: &str) -> (f64, f64) {
    match name {
        "at" => (0.0, f64::INFINITY),
        "length" => (1e-6, f64::INFINITY),
        _ => FIELDS
            .iter()
            .find(|f| f.name == name)
            .map_or((f64::NEG_INFINITY, f64::INFINITY), |f| (f.min, f.max)),
    }
}

/// **The roll's report with the field `name` at `value`, as its field shows it
/// ([`worths`]), over every note of `marked`**: the `notes` sextuples the
/// roll's reading takes, every other note as it is drawn. With `moved`, how
/// far the field had moved them, it is a change, and they go together
/// ([`fields::written`]); what the change is then is answered beside it.
/// `None` for a name that is no field, or nothing marked that the roll draws.
#[must_use]
#[allow(clippy::too_many_arguments)] // what the roll draws, and the field
pub fn report(
    sequence: &EventSequence,
    domain: &YDomain,
    axis: &Axis,
    editing: &Editing,
    marked: &[u64],
    name: &str,
    value: f64,
    moved: Option<f64>,
) -> Option<(Vec<Value>, Option<f64>)> {
    let notes = drawn(sequence, domain, axis, editing);
    let place = FIELDS.iter().position(|f| f.name == name)?;
    let (min, max) = limits(name);
    let held = || notes.iter().filter(|n| marked.contains(&n.id));
    let first = held().next()?.values;
    let things: Vec<Own> = held()
        .map(|n| Own {
            value: n.values[place],
            min,
            max,
        })
        .collect();
    let beat = |secs: f64| axis.beat(secs * axis.rate);
    let (values, moved) = match (FIELDS[place].time, moved) {
        // a time moved: the first note's edge goes so many seconds from where
        // it was, and every note as many beats as it
        (true, Some(before)) => {
            let edge = edge(name, first);
            let from = axis.map.secs_at(edge) - before;
            let asked = beat(from + value) - edge;
            let (values, by) = fields::written(&things, Some(0.0), asked);
            let by = by.unwrap_or(asked);
            let now = if by == asked {
                value
            } else {
                axis.map.secs_at(edge + by) - from
            };
            (values, Some(now))
        }
        // a time in beats: a length's are those it has from the first note's
        // start, which every note then takes
        (true, None) => {
            let to = match name {
                "length" => beat(axis.map.secs_at(first[0]) + value) - first[0],
                _ => beat(value),
            };
            fields::written(&things, None, to)
        }
        (false, moved) => fields::written(&things, moved, value),
    };
    let mut values = values.into_iter();
    let mut out = Vec::new();
    for note in &notes {
        let mut q = note.report;
        if marked.contains(&note.id) {
            let to = values.next()?;
            let [at, length, ..] = note.values;
            match name {
                "at" => {
                    q[1] = axis.units(to);
                    q[2] = axis.units(to + length) - q[1];
                }
                "length" => q[2] = axis.units(at + to) - q[1],
                "pitch" => q[3] = to,
                "velocity" => q[4] = to.round(),
                "channel" => q[5] = to.round() - 1.0,
                _ => return None,
            }
        }
        out.extend(q.map(|v| json!(v)));
    }
    Some((out, moved))
}

#[cfg(test)]
mod tests {
    use super::*;
    use clausters_document::events::Event;

    fn sequence() -> EventSequence {
        EventSequence::new(vec![
            Event::new(0.0, json!({"midinote": 60, "sustain": 1.0, "velocity": 80})),
            Event::new(1.0, json!({"midinote": 64, "sustain": 1.0, "velocity": 90})),
            Event::new(2.0, json!({"type": "osc", "addr": "/cue", "args": [1]})),
        ])
    }

    fn numbered() -> Ids {
        names()
            .into_iter()
            .enumerate()
            .map(|(i, n)| (n, 100 + i as i32))
            .collect()
    }

    /// The inspector `relative` or not, its fields having moved nothing.
    fn way(relative: bool) -> Way<'static> {
        let moved = &|_: &str| 0.0;
        Way { relative, moved }
    }

    #[test]
    fn the_inspector_shows_what_the_selection_shares_and_a_change_of_what_it_does_not() {
        let s = sequence();
        let ids: Vec<u64> = s.events.iter().map(|e| e.id).collect();
        let axis = Axis::constant(100.0);
        let domain = YDomain::midi();
        let editing = Editing::default();
        let shows = |_: &str| json!({"param": 9});
        let (marked, ids) = (&ids[..2], numbered());
        let on = way(true);
        let shown = corrections(&s, &domain, &axis, &editing, marked, &ids, &shows, &on);
        let worth = worths(&s, &domain, &axis, &editing, marked, &on);
        let field = |i: i64| shown.iter().find(|c| c.widget == i).unwrap().props.clone();
        assert_eq!(worth[1], ("length", 1.0), "both last a beat");
        assert!(field(101).get("value").is_none(), "its parameter says it");
        assert_eq!(field(101)["label"], json!("Length"));
        assert_eq!(field(101)["change"], json!(0));
        assert_eq!(field(102)["label"], json!("Pitch"));
        assert_eq!(field(102)["change"], json!(1), "they differ");
        assert_eq!(worth[2], ("pitch", 0.0), "never the first's");
        let off = way(false);
        let shown = corrections(&s, &domain, &axis, &editing, marked, &ids, &shows, &off);
        let field = |i: i64| shown.iter().find(|c| c.widget == i).unwrap().props.clone();
        assert_eq!(field(102)["mixed"], json!(1), "none to show");
        assert_eq!(field(101)["mixed"], json!(0));
        let list = field(106);
        assert_eq!(list["rows"].as_array().unwrap().len(), 3);
        assert_eq!(list["rows"][0][0], json!("1:1.00"));
        assert_eq!(list["rows"][2][1], json!("marker"));
        assert_eq!(list["selected"], json!([0, 1]));
    }

    #[test]
    fn a_value_typed_is_reported_on_every_selected_note() {
        let s = sequence();
        let ids: Vec<u64> = s.events.iter().map(|e| e.id).collect();
        let axis = Axis::constant(100.0);
        let values = report(
            &s,
            &YDomain::midi(),
            &axis,
            &Editing::default(),
            &ids[..1],
            "velocity",
            100.0,
            None,
        )
        .unwrap()
        .0;
        assert_eq!(values.len(), 12);
        assert_eq!(values[4], json!(100.0));
        assert_eq!(values[10], json!(90.0), "the other note as it is");
        assert!(
            report(
                &s,
                &YDomain::midi(),
                &axis,
                &Editing::default(),
                &[],
                "pitch",
                1.0,
                None
            )
            .is_none()
        );
    }

    /// **A time is seconds in its field and beats in the sequence**: over a
    /// map that doubles its tempo two notes of a beat still share a length,
    /// which says where it starts, and the length typed is as many beats on
    /// each.
    #[test]
    fn a_time_is_shown_in_seconds_and_written_in_beats() {
        let mut map = clausters_core::timing::tempomap::TempoMap::new(1.0);
        map.push(1.0, 2.0).unwrap();
        let axis = Axis { map, rate: 100.0 };
        let s = sequence();
        let ids: Vec<u64> = s.events.iter().map(|e| e.id).collect();
        let (domain, editing) = (YDomain::midi(), Editing::default());
        let on = way(true);
        let worth = worths(&s, &domain, &axis, &editing, &ids[1..2], &on);
        assert_eq!(worth[..2], [("at", 1.0), ("length", 0.5)]);
        let shows = |_: &str| Value::Null;
        let marked = &ids[..2];
        let numbers = numbered();
        let shown = corrections(&s, &domain, &axis, &editing, marked, &numbers, &shows, &on);
        let length = &shown.iter().find(|c| c.widget == 101).unwrap().props;
        assert_eq!(length["change"], 0, "a beat each");
        assert_eq!(length["start"], 0.0);
        // a second and a half from the first note is two beats of it
        let said = |marked: &[u64], name: &str, value: f64, moved| {
            report(&s, &domain, &axis, &editing, marked, name, value, moved).unwrap()
        };
        let (length, _) = said(marked, "length", 1.5, None);
        assert_eq!((&length[2], &length[8]), (&json!(150.0), &json!(100.0)));
        let (at, _) = said(&ids[..1], "at", 1.5, None);
        assert_eq!((&at[1], &at[2]), (&json!(150.0), &json!(50.0)));
        // a second later is a beat later of the first, and of the other
        let (at, moved) = said(marked, "at", 1.0, Some(0.0));
        assert_eq!((&at[1], &at[7]), (&json!(100.0), &json!(150.0)));
        assert_eq!(moved, Some(1.0));
        // and none goes before the first beat
        let (at, moved) = said(marked, "at", -3.0, Some(0.0));
        assert_eq!((&at[1], &at[7]), (&json!(0.0), &json!(100.0)));
        assert_eq!(moved, Some(0.0));
    }

    /// **Notes that differ are moved together**, and stop together.
    #[test]
    fn a_change_moves_every_note_by_the_same() {
        let s = sequence();
        let ids: Vec<u64> = s.events.iter().map(|e| e.id).collect();
        let axis = Axis::constant(100.0);
        let (domain, editing) = (YDomain::midi(), Editing::default());
        let said = |name: &str, value: f64| {
            let marked = &ids[..2];
            let moved = Some(0.0);
            report(&s, &domain, &axis, &editing, marked, name, value, moved).unwrap()
        };
        let (up, moved) = said("pitch", 1.0);
        assert_eq!(
            (&up[3], &up[9], moved),
            (&json!(61.0), &json!(65.0), Some(1.0))
        );
        let (loud, moved) = said("velocity", 60.0);
        assert_eq!((&loud[4], &loud[10]), (&json!(117.0), &json!(127.0)));
        assert_eq!(moved, Some(37.0), "as far as the loudest goes");
    }
}
