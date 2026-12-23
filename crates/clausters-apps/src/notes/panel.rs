//! **The notes editor's panel**: the inspector of the selected notes and the
//! list of the sequence's events, beside the roll (`crate::panels`).
//!
//! Both show what the sequence holds and follow the roll's selection both
//! ways: the roll tells what the hand marked (`marked`), the inspector shows
//! those notes and the list selects their rows, and a row chosen in the list
//! marks its note on the roll. A value typed in the inspector is written on
//! every selected note **as the roll would write it**: the notes are reported
//! to the roll's own reading (`clausters_editing::notes::intake`) with that
//! value changed, so each mode keeps its rules -- a written value on the
//! reading's grid in notation mode, the page's keys dropped where MIDI mode
//! contradicts them -- and the edit is one entry of the sequence's history.
//!
//! What the inspector shows of the selection is one value a field when the
//! notes agree, and the first note's value with its label saying `varies`
//! when they do not (`worths`): a parameter the window declares, which the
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

use crate::fields::{self, Field};

/// How wide the panel's column is.
pub const WIDTH: f64 = 360.0;

/// What the panel is called: the selected notes inspected, and the events
/// of the sequence listed.
pub const TITLE: &str = "Inspector";

/// The prefix the inspector's fields are named under.
pub const INSPECT: &str = "inspect";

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
        .chain(std::iter::once(LIST.to_string()))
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

/// What each field shows of the notes `marked`: the value they share, or the
/// first's and `true` where they differ. `None` with nothing marked.
fn shown(notes: &[Drawn], marked: &[u64]) -> Option<[(f64, bool); 5]> {
    fields::shown(
        notes
            .iter()
            .filter(|n| marked.contains(&n.id))
            .map(|n| n.values),
    )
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
fn props(
    sequence: &EventSequence,
    domain: &YDomain,
    axis: &Axis,
    editing: &Editing,
    marked: &[u64],
    ids: &Ids,
    shows: &dyn Fn(&str) -> Value,
) -> Vec<(i32, Map<String, Value>)> {
    let notes = drawn(sequence, domain, axis, editing);
    let fields = shown(&notes, marked);
    let mut out = Vec::new();
    for (i, field) in FIELDS.iter().enumerate() {
        let Some(id) = ids.get(&format!("{INSPECT}:{}", field.name)) else {
            continue;
        };
        let shown = fields.map(|f| f[i]);
        let mut props = fields::props(field.label, shown, shows(field.name));
        if field.name == "length" {
            let at = fields.map_or(0.0, |f| f[0].0);
            props.insert("start".into(), json!(axis.map.secs_at(at)));
        }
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
) -> Option<Vec<Value>> {
    let shown = props(sequence, domain, axis, editing, marked, ids, shows);
    let widget = |id: i32, props: &Map<String, Value>, kind: Value| {
        let mut widget = props.clone();
        widget.insert("id".into(), json!(id));
        if let Value::Object(more) = kind {
            widget.extend(more);
        }
        Value::Object(widget)
    };
    let mut fields = Vec::new();
    let mut list = Vec::new();
    for (id, props) in &shown {
        let name = ids.iter().find(|(_, i)| *i == id).map(|(n, _)| n.as_str());
        match name {
            Some(LIST) => list.push(widget(
                *id,
                props,
                json!({"type": "table", "multiple": true, "h": 320}),
            )),
            Some(name) => {
                let named = name.strip_prefix(INSPECT).and_then(|n| n.strip_prefix(':'));
                let Some(field) = FIELDS.iter().find(|f| Some(f.name) == named) else {
                    continue;
                };
                fields.push(crate::fields::widget(*id, field, props, roll));
            }
            None => {}
        }
    }
    crate::panels::parted(vec![("Selection", fields), ("Events", list)])
}

/// **What the panel's widgets are corrected with**, for the sequence as it
/// stands and the notes `marked`.
#[must_use]
pub fn corrections(
    sequence: &EventSequence,
    domain: &YDomain,
    axis: &Axis,
    editing: &Editing,
    marked: &[u64],
    ids: &Ids,
    shows: &dyn Fn(&str) -> Value,
) -> Vec<Correction> {
    crate::parameters::stated_apart(props(sequence, domain, axis, editing, marked, ids, shows))
}

/// **What each field is worth over the notes `marked`**: its name and the value
/// they share, or the first's; zero with nothing marked.
pub(crate) fn worths(
    sequence: &EventSequence,
    domain: &YDomain,
    axis: &Axis,
    editing: &Editing,
    marked: &[u64],
) -> Vec<(&'static str, f64)> {
    let shown = shown(&drawn(sequence, domain, axis, editing), marked);
    let at = shown.map_or(0.0, |s| s[0].0);
    let of = |(i, field): (usize, &Field)| {
        let worth = shown.map_or(0.0, |s| worth(field.name, s[i].0, at, axis));
        (field.name, worth)
    };
    FIELDS.iter().enumerate().map(of).collect()
}

/// **The ids of the events the rows `rows` show**, as the list numbers them.
#[must_use]
pub fn ids_of_rows(sequence: &EventSequence, rows: &[usize]) -> Vec<u64> {
    rows.iter()
        .filter_map(|r| sequence.events.get(*r))
        .map(|e| e.id)
        .collect()
}

/// **The roll's report with the field `name` set to `value`, as its field
/// shows it ([`worths`]), on every note of `marked`**: the `notes` sextuples the roll's reading takes, every other
/// note as it is drawn. `None` for a name that is no field, or nothing
/// marked that the roll draws.
#[must_use]
pub fn report(
    sequence: &EventSequence,
    domain: &YDomain,
    axis: &Axis,
    editing: &Editing,
    marked: &[u64],
    name: &str,
    value: f64,
) -> Option<Vec<Value>> {
    let notes = drawn(sequence, domain, axis, editing);
    let first = notes.iter().find(|n| marked.contains(&n.id))?.values[0];
    // a time in beats: a length's are those it has from the first note's
    // start, which every note then takes
    let value = match name {
        "at" => axis.beat(value.max(0.0) * axis.rate),
        "length" => axis.beat((axis.map.secs_at(first) + value) * axis.rate) - first,
        _ => value,
    };
    let mut out = Vec::new();
    for note in notes {
        let mut q = note.report;
        if marked.contains(&note.id) {
            let at = note.values[0];
            match name {
                "at" => {
                    let start = axis.units(value);
                    let end = axis.units(value + note.values[1]);
                    q[1] = start;
                    q[2] = end - start;
                }
                "length" => q[2] = axis.units(at + value.max(1e-6)) - q[1],
                "pitch" => q[3] = value,
                "velocity" => q[4] = value.round().clamp(1.0, 127.0),
                "channel" => q[5] = (value.round() - 1.0).clamp(0.0, 15.0),
                _ => return None,
            }
        }
        out.extend(q.map(|v| json!(v)));
    }
    Some(out)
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

    #[test]
    fn the_inspector_shows_what_the_selection_shares_and_says_what_varies() {
        let s = sequence();
        let ids: Vec<u64> = s.events.iter().map(|e| e.id).collect();
        let axis = Axis::constant(100.0);
        let domain = YDomain::midi();
        let editing = Editing::default();
        let shows = |_: &str| json!({"param": 9});
        let shown = corrections(&s, &domain, &axis, &editing, &ids[..2], &numbered(), &shows);
        let worth = worths(&s, &domain, &axis, &editing, &ids[..2]);
        let field = |i: i64| shown.iter().find(|c| c.widget == i).unwrap().props.clone();
        assert_eq!(worth[1], ("length", 1.0), "both last a beat");
        assert!(field(101).get("value").is_none(), "its parameter says it");
        assert_eq!(field(101)["label"], json!("Length"));
        assert_eq!(field(102)["label"], json!("Pitch (varies)"));
        assert_eq!(worth[2], ("pitch", 60.0), "the first's");
        let list = field(105);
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
        )
        .unwrap();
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
                1.0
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
        let worth = worths(&s, &domain, &axis, &editing, &ids[1..2]);
        assert_eq!(worth[..2], [("at", 1.0), ("length", 0.5)]);
        let shows = |_: &str| Value::Null;
        let marked = &ids[..2];
        let shown = corrections(&s, &domain, &axis, &editing, marked, &numbered(), &shows);
        let length = &shown.iter().find(|c| c.widget == 101).unwrap().props;
        assert_eq!(length["label"], "Length", "a beat each");
        assert_eq!(length["start"], 0.0);
        // a second and a half from the first note is two beats of it
        let said = report(&s, &domain, &axis, &editing, marked, "length", 1.5).unwrap();
        assert_eq!((&said[2], &said[8]), (&json!(150.0), &json!(100.0)));
        let said = report(&s, &domain, &axis, &editing, &ids[..1], "at", 1.5).unwrap();
        assert_eq!((&said[1], &said[2]), (&json!(150.0), &json!(50.0)));
    }
}
