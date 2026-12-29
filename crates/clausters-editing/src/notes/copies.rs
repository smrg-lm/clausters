//! **Notes copied and pasted, whole**: what a note is drawn with is not all it
//! is, so a copy is of the sequence's events -- their keys and their curves --
//! and a paste writes those events.
//!
//! - A copy is a sequence of its own in the format of the one it was taken
//!   from, its first note on beat 0, beside the same notes as a roll with no
//!   sequence behind it takes them ([`Content::Events`]).
//! - A paste into a sequence of that format writes the events as they are. Into
//!   another performance they are converted as the sequence they make would
//!   be, and a note keeps none of its curves where the format has no spelling
//!   for one, which is said. Onto a page they are written as notes drawn there
//!   are, and so are the notes of a roll that has no sequence.
//! - What is pasted lands in the channel or the voice edited, as a note drawn
//!   does.

use serde_json::{Value, json};

use clausters_document::Beat;
use clausters_document::clipboard::{Clipboard, Content};
use clausters_document::events::format::Format;
use clausters_document::events::{Event, EventSequence};

use super::{Axis, Editing, Mode, SEXTUPLE, YDomain, intake, monophonic, project, written};
use crate::intake::{Intake, groups, number, text};

/// The ids a report names.
pub(super) fn ids(values: &[Value]) -> Vec<u64> {
    values.iter().map(|v| number(v).max(0.0) as u64).collect()
}

/// **The notes `values` name, as the clipboard holds them**, or `None` where
/// they name none of `sequence`.
#[must_use]
pub fn copy(
    sequence: &EventSequence,
    values: &[Value],
    axis: &Axis,
    domain: &YDomain,
) -> Option<Clipboard> {
    let ids = ids(values);
    let mut events: Vec<Event> = (sequence.events.iter())
        .filter(|event| ids.contains(&event.id))
        .cloned()
        .collect();
    let first = events.iter().map(|e| e.at.0).reduce(f64::min)?;
    let mut notes = Vec::new();
    for event in &mut events {
        if let Some(y) = domain.value(event.keys()) {
            let length = event.sustain().max(0.0);
            notes.extend(super::row_of(sequence, event, y, length, axis));
        }
        event.at = Beat(event.at.0 - first);
    }
    Some(Clipboard {
        content: Content::Events {
            sequence: EventSequence {
                events,
                page: sequence.page,
                midi: sequence.midi,
                next_id: sequence.next_id,
                ..EventSequence::default()
            },
            notes,
        },
        origin: None,
    })
}

/// **The clipboard's notes at a position**, `values` being it, in the view's
/// units, and the document.
pub(super) fn paste(
    sequence: &EventSequence,
    values: &[Value],
    axis: &Axis,
    domain: &YDomain,
    editing: &Editing,
) -> Intake {
    let [at, document, ..] = values else {
        return Intake::refused("the clipboard is empty");
    };
    let at = number(at).max(0.0);
    let doc = Clipboard::parse(&text(document));
    let copied = match &doc.content {
        Content::Events { sequence, .. } => sequence,
        Content::Text { text } => {
            return match flat(text) {
                Some(rows) => drawn(sequence, &rows, at, axis, domain, editing),
                None => Intake::refused("the clipboard holds text, not notes of a piano roll"),
            };
        }
        _ => {
            return Intake::refused(format!(
                "the clipboard holds {}, not notes of a piano roll",
                doc.kind()
            ));
        }
    };
    let from = axis.beat(at);
    let page = editing.mode == Mode::Notation;
    if page && copied.format() != Format::Notation {
        let rows: Vec<[f64; 5]> = (copied.events.iter())
            .filter_map(|event| {
                let y = domain.value(event.keys())?;
                let mut there = event.clone();
                there.at = Beat(from + event.at.0);
                let length = event.sustain().max(0.0);
                let mut row = super::row_of(copied, &there, y, length, axis);
                row[0] -= at;
                Some(row)
            })
            .collect();
        return drawn(sequence, &rows, at, axis, domain, editing);
    }
    let (events, said) = in_format(copied, sequence.format());
    let mut events = sequence.numbered(&events);
    for event in &mut events {
        event.at = Beat(from + event.at.0);
    }
    if page {
        return super::notation_paste(sequence, events, editing);
    }
    if let Some(channel) = editing.channel {
        for event in &mut events {
            if let Value::Object(keys) = &mut event.data.0
                && super::channel_of(keys) != i64::from(channel)
            {
                match channel {
                    0 => keys.remove("channel"),
                    _ => keys.insert("channel".into(), json!(channel)),
                };
                keys.remove("staff");
                keys.remove("voice");
            }
        }
    }
    let mut after = sequence.events.clone();
    after.extend(events);
    if editing.monophonic {
        monophonic(sequence, &mut after, false, editing);
    }
    let intent = written(sequence, after);
    Intake {
        said,
        ..Intake::edit(
            serde_json::to_value(&intent).unwrap_or(Value::Null),
            "paste",
        )
    }
}

/// `copied`'s events as `format` says them, and what was left out of them.
fn in_format(copied: &EventSequence, format: Format) -> (Vec<Event>, Option<String>) {
    if copied.format() == format {
        return (copied.events.clone(), None);
    }
    let Format::Midi(spec) = format else {
        return (copied.as_events().events, None);
    };
    match copied.as_midi(spec) {
        Ok(copy) => (copy.events, None),
        Err(_) => {
            let mut bare = copied.clone();
            for event in &mut bare.events {
                event.automation.clear();
            }
            let events = bare.as_midi(spec).map_or(bare.events, |copy| copy.events);
            let name = spec.label();
            let said = format!("pasted without the notes' curves, which {name} cannot say");
            (events, Some(said))
        }
    }
}

/// The rows of a `notes` list, quintuples of numbers.
fn flat(text: &str) -> Option<Vec<[f64; 5]>> {
    let list: Vec<f64> = serde_json::from_str(text).ok()?;
    let (rows, left) = list.as_chunks::<5>();
    (left.is_empty() && !rows.is_empty()).then(|| rows.to_vec())
}

/// **`rows` written as notes the hand drew**, the first of them at `at`: the
/// report of a roll that holds them beside the ones it draws.
fn drawn(
    sequence: &EventSequence,
    rows: &[[f64; 5]],
    at: f64,
    axis: &Axis,
    domain: &YDomain,
    editing: &Editing,
) -> Intake {
    let first = rows.iter().map(|row| row[0]).fold(f64::INFINITY, f64::min);
    let there = project(sequence, domain, axis, editing);
    let mut report: Vec<Value> = Vec::with_capacity(there.notes.len() + SEXTUPLE * rows.len());
    for (row, id) in there.notes.as_chunks::<5>().0.iter().zip(&there.note_ids) {
        report.push(json!(id));
        report.extend(row.iter().map(|n| json!(n)));
    }
    for [start, more @ ..] in rows {
        report.extend([json!(0), json!(at + start - first)]);
        report.extend(more.iter().map(|n| json!(n)));
    }
    debug_assert!(groups(&report, SEXTUPLE).count() == there.note_ids.len() + rows.len());
    Intake {
        label: "paste".into(),
        ..intake(sequence, "notes", &report, axis, domain, editing)
    }
}
