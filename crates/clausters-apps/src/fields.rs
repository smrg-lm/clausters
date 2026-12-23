//! **The fields of a selection**: what an inspector shows of several things
//! held at once, and what a value typed there writes on each.
//!
//! One number a field: the value the things share, or the first's with its
//! label saying `varies` when they do not. A value typed is written on every
//! thing held, **absolutely** (each takes it) or **relatively** (each moves by
//! what the shown value moved). The notes editor's inspector of the notes
//! marked and the multitrack's of the boxes held are each this, over their
//! own things; what a field means and how a value is written back is theirs.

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

/// What each field shows of `things`, each its values in the fields' order:
/// the value they share, or the first's and `true` where they differ. `None`
/// with none.
pub fn shown<const N: usize>(
    things: impl IntoIterator<Item = [f64; N]>,
) -> Option<[(f64, bool); N]> {
    let mut things = things.into_iter();
    let mut out = things.next()?.map(|v| (v, false));
    for values in things {
        for (field, value) in out.iter_mut().zip(values) {
            if (field.0 - value).abs() > 1e-6 {
                field.1 = true;
            }
        }
    }
    Some(out)
}

/// The label a field shows: its own, saying so where the things differ.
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

/// **A field's props** for what it shows of the things held: the parameter it is
/// the view of (`shows`), which says its value; its label, which says where
/// they differ; and whether anything is held for it to edit.
pub fn props(own: &str, shown: Option<(f64, bool)>, shows: Value) -> Map<String, Value> {
    let varies = shown.is_some_and(|(_, varies)| varies);
    let mut props = Map::new();
    props.insert("value".into(), shows);
    props.insert("label".into(), json!(label(own, varies)));
    props.insert("enabled".into(), json!(shown.is_some()));
    props
}

/// **A field's widget**: a number with a stepper over its range, numbered
/// `id` and showing `props`; a time is written by the widget `ruler`.
pub fn widget(id: i32, field: &Field, props: &Map<String, Value>, ruler: i32) -> Value {
    let mut widget = props.clone();
    widget.insert("id".into(), json!(id));
    widget.extend(
        json!({"type": "number", "stepper": true,
            "min": field.min, "max": field.max, "step": field.step})
        .as_object()
        .cloned()
        .unwrap_or_default(),
    );
    if field.time {
        widget.insert("ruler".into(), json!(ruler));
    }
    Value::Object(widget)
}

/// **What a value typed writes on one thing**: the value itself, or with
/// `relative` the thing's own value moved by what the shown one moved.
pub fn applied(own: f64, shown: f64, typed: f64, relative: bool) -> f64 {
    if relative {
        own + (typed - shown)
    } else {
        typed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_field_shows_what_the_things_share_and_says_what_varies() {
        assert_eq!(shown::<2>([]), None);
        assert_eq!(
            shown([[1.0, 2.0], [1.0, 3.0]]),
            Some([(1.0, false), (2.0, true)])
        );
        assert_eq!(label("Level", true), "Level (varies)");
    }

    #[test]
    fn a_value_is_written_absolutely_or_by_what_it_moved() {
        assert_eq!(applied(-6.0, 0.0, -3.0, false), -3.0);
        assert_eq!(applied(-6.0, 0.0, -3.0, true), -9.0);
    }
}
