//! **The fields of a selection**: what an inspector shows of several things
//! held at once, and what a value typed there writes on each.
//!
//! One number a field ([`Reading`]): the value the things share, or, where
//! they differ, **how far all of them are moved** (the switch *Relative*, on
//! by default) or none at all. A change moves every thing by the same amount
//! and stops with the first one that reaches its end, so what is between them
//! stays; with the switch off, the value typed is every one's. No field shows
//! the value of one of them as if it were all's. The notes editor's inspector
//! of the notes marked and the multitrack's of the boxes held are each this,
//! over their own things; what a field means and how a value is written back
//! is theirs.

use serde_json::{Map, Value, json};

/// **One field**: its name among the panel's widgets, its label, the least
/// and the most it takes, its step, and whether it is a time.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Field {
    /// Its name, after the inspector's prefix.
    pub name: &'static str,
    /// What it is called.
    pub label: &'static str,
    /// The least it takes.
    pub min: f64,
    /// The most it takes.
    pub max: f64,
    /// How far a step moves it.
    pub step: f64,
    /// Whether it is a time: its value is seconds, written as the window's
    /// ruler counts.
    pub time: bool,
}

/// What the switch that chooses how a value is written is called.
pub const RELATIVE: &str = "Relative";

/// **What a field is, over the things held.**
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Reading {
    /// They have one value, which it shows.
    Shared(f64),
    /// They differ, and it is how far they are all moved.
    Change,
    /// They differ, and it shows none: the value typed is every one's. With
    /// the first's, which is where it is counted from.
    Mixed(f64),
}

/// **What a field is over things that have `values`**, the switch of the panel
/// `relative` or not. `None` with none.
pub fn reading(values: impl IntoIterator<Item = f64>, relative: bool) -> Option<Reading> {
    let mut values = values.into_iter();
    let first = values.next()?;
    // every one is asked, or the first one apart settles it
    Some(if values.all(|value| (first - value).abs() <= 1e-6) {
        Reading::Shared(first)
    } else if relative {
        Reading::Change
    } else {
        Reading::Mixed(first)
    })
}

/// The label a switch or a list over the things shows: its own, saying so where
/// they differ, which neither can draw.
pub fn label(own: &str, varies: bool) -> String {
    if varies {
        format!("{own} (varies)")
    } else {
        own.to_string()
    }
}

/// A shown value, rounded to what a field draws: never a time, whose field
/// draws it in a unit of its own.
pub fn round(v: f64) -> f64 {
    (v * 1000.0).round() / 1000.0
}

/// **A field's props** over the things held: the parameter it is the view of
/// (`shows`), which says its value; what it is of them ([`Reading`]), with the
/// range it has as that; and whether anything is held for it to edit.
pub fn props(field: &Field, reading: Option<Reading>, shows: Value) -> Map<String, Value> {
    let change = reading == Some(Reading::Change);
    let (min, max) = if change {
        let span = field.max - field.min;
        (-span, span)
    } else {
        (field.min, field.max)
    };
    let mut props = Map::new();
    props.insert("min".into(), json!(min));
    props.insert("max".into(), json!(max));
    props.insert("change".into(), json!(i32::from(change)));
    let mixed = matches!(reading, Some(Reading::Mixed(_)));
    props.insert("mixed".into(), json!(i32::from(mixed)));
    props.insert("value".into(), shows);
    props.insert("label".into(), json!(field.label));
    props.insert("enabled".into(), json!(reading.is_some()));
    props
}

/// **A field's widget**: a number with a stepper over its range, numbered
/// `id` and showing `props` ([`props`]); a time is written by the widget `ruler`.
pub fn widget(id: i32, field: &Field, props: &Map<String, Value>, ruler: i32) -> Value {
    let mut widget = props.clone();
    widget.insert("id".into(), json!(id));
    widget.extend(
        json!({"type": "number", "stepper": true,
            "step": field.step})
        .as_object()
        .cloned()
        .unwrap_or_default(),
    );
    if field.time {
        widget.insert("ruler".into(), json!(ruler));
    }
    Value::Object(widget)
}

/// **One thing a field writes on**: the value it has, and the least and the
/// most it can be given.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Own {
    pub value: f64,
    pub min: f64,
    pub max: f64,
}

/// **How far things are moved together** when a field asks for `by`: as far
/// as the first of them to reach its end, so what is between them stays. One
/// that is past its range already is held by its own value.
pub fn together(things: &[Own], by: f64) -> f64 {
    let least = |t: &Own| (t.min - t.value).min(0.0);
    let most = |t: &Own| (t.max - t.value).max(0.0);
    let from = things.iter().map(least).fold(f64::NEG_INFINITY, f64::max);
    let to = things.iter().map(most).fold(f64::INFINITY, f64::min);
    by.clamp(from, to)
}

/// **What a field at `value` makes of `things`**: with `moved`, a change, what
/// it moved them before, every one moved together by the difference; without,
/// the value itself, as far as each can be given it. Answers their values, in
/// order, and what the change is then.
pub fn written(things: &[Own], moved: Option<f64>, value: f64) -> (Vec<f64>, Option<f64>) {
    let Some(before) = moved else {
        let set = |t: &Own| value.clamp(t.min, t.max.max(t.min));
        return (things.iter().map(set).collect(), None);
    };
    let asked = value - before;
    let by = together(things, asked);
    // what was asked is said back as it was, with no rounding of its own
    let now = if by == asked { value } else { before + by };
    (things.iter().map(|t| t.value + by).collect(), Some(now))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn own(value: f64) -> Own {
        Own {
            value,
            min: 1.0,
            max: 127.0,
        }
    }

    #[test]
    fn a_field_shows_what_the_things_share_a_change_or_none() {
        assert_eq!(reading([], true), None);
        assert_eq!(reading([2.0, 2.0], true), Some(Reading::Shared(2.0)));
        assert_eq!(reading([2.0, 3.0], true), Some(Reading::Change));
        assert_eq!(reading([2.0, 3.0], false), Some(Reading::Mixed(2.0)));
        assert_eq!(label("Mute", true), "Mute (varies)");
    }

    /// A change goes either way, over a range as wide as the field's.
    #[test]
    fn a_change_has_a_range_of_its_own() {
        let field = Field {
            name: "velocity",
            label: "Velocity",
            min: 1.0,
            max: 127.0,
            step: 1.0,
            time: false,
        };
        let props = props(&field, Some(Reading::Change), Value::Null);
        assert_eq!(
            (&props["min"], &props["max"]),
            (&json!(-126.0), &json!(126.0))
        );
        assert_eq!((&props["change"], &props["mixed"]), (&json!(1), &json!(0)));
    }

    /// **Things moved together stop together**, at the first one's end, and a
    /// value typed is every one's.
    #[test]
    fn a_change_keeps_what_is_between_the_things() {
        let things = [own(40.0), own(90.0), own(120.0)];
        assert_eq!(
            written(&things, Some(0.0), 5.0),
            (vec![45.0, 95.0, 125.0], Some(5.0))
        );
        assert_eq!(
            written(&things, Some(0.0), 20.0),
            (vec![47.0, 97.0, 127.0], Some(7.0))
        );
        assert_eq!(
            written(&things, Some(5.0), 3.0),
            (vec![38.0, 88.0, 118.0], Some(3.0)),
            "counted from where it was"
        );
        assert_eq!(written(&things, None, 200.0), (vec![127.0; 3], None));
    }
}
