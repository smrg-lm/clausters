//! **The grid a hand's edits land on**: the step a box or a note is moved,
//! drawn, split and quantized by, chosen from the View menu's Grid, the
//! toolbar beside the snap switch or a client's `grid`.
//!
//! It is a length **in beats**, a quarter note each, so it follows the
//! tempo; and window state, like the ruler's unit: recorded nowhere, and two
//! windows over one object may each have their own. A script may ask for a
//! step that is no note's length, and then none of these is in force.
//! Whether a hand's edits land on it at all is the snap switch's
//! (`snap`), and what a new window starts with is a preference.

use serde_json::{Value, json};

use clausters_core::timing::counting::BeatGrid;
use clausters_editing::verbs::{self, Verb};

/// **Shows the grid's lines, or hides them**: the View menu's Grid lines, a
/// line at each bar and at each step down the views. The window's, as the step
/// is.
pub const LINES: &str = "grid_lines";

/// **The steps offered**, by the verb that chooses each: its beats and the
/// short word the toolbar shows, a note's fraction of a whole one, `T` a
/// triplet's. Their words are the verb table's.
pub const VERBS: &[(&str, f64, &str)] = &[
    ("grid_whole", 4.0, "1/1"),
    ("grid_half", 2.0, "1/2"),
    ("grid_quarter", 1.0, "1/4"),
    ("grid_eighth", 0.5, "1/8"),
    ("grid_sixteenth", 0.25, "1/16"),
    ("grid_thirty_second", 0.125, "1/32"),
    ("grid_quarter_triplet", 2.0 / 3.0, "1/4 T"),
    ("grid_eighth_triplet", 1.0 / 3.0, "1/8 T"),
    ("grid_sixteenth_triplet", 1.0 / 6.0, "1/16 T"),
];

/// **The grid of `step` beats over an axis' `bars`**, flat `beat length
/// number` triples: bars of 4/4 where it states none.
#[must_use]
pub fn of(step: f64, bars: &[f64]) -> BeatGrid<'_> {
    BeatGrid {
        step,
        quant: 4.0,
        runs: bars.as_chunks::<3>().0,
    }
}

/// The step a verb of [`VERBS`] chooses, in beats.
#[must_use]
pub fn of_verb(verb: &str) -> Option<f64> {
    VERBS.iter().find(|(v, ..)| *v == verb).map(|v| v.1)
}

/// Whether `verb` is the one that chooses `grid`: the choice in force, for
/// the window's actions. `None` where it is no verb of these.
#[must_use]
pub fn chosen_by(grid: f64, verb: &str) -> Option<bool> {
    of_verb(verb).map(|step| (step - grid).abs() < 1e-6)
}

/// **The steps as a preference offers them**: each one's beats and its words.
#[must_use]
pub fn steps() -> Vec<(f64, &'static str)> {
    VERBS
        .iter()
        .filter_map(|(verb, beats, _)| Some((*beats, verbs::find(verbs::WINDOW, verb)?.label)))
        .collect()
}

/// The menu's entries, in the words of `scope` (or the window's), each with
/// its short one.
#[must_use]
pub fn entries(scope: &[Verb]) -> Vec<Value> {
    VERBS
        .iter()
        .map(|(verb, _, short)| {
            let mut entry = crate::chrome::word(scope, verb);
            entry["short"] = json!(short);
            entry
        })
        .collect()
}

/// How wide the toolbar's chooser is: the size role of its longest step's
/// width, so choosing another moves no tool.
const WIDTH: &str = "grid_w";

/// **The toolbar's chooser**: a button that opens the menu and shows the step
/// in force, the word Grid where a script set one that is none of these.
#[must_use]
pub fn tool(scope: &[Verb]) -> Value {
    json!({"type": "button", "flat": true, "label": "Grid", "w": WIDTH,
        "tip": "Grid", "menu": verbs::titled(Value::Array(entries(scope)))})
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A step is chosen by its verb, and only that verb reads checked; a
    /// script's own step leaves none.
    #[test]
    fn a_step_is_chosen_by_its_verb() {
        for (verb, beats, _) in VERBS {
            let on: Vec<&str> = VERBS
                .iter()
                .filter(|(v, ..)| chosen_by(*beats, v) == Some(true))
                .map(|(v, ..)| *v)
                .collect();
            assert_eq!(on, [*verb]);
        }
        assert!(VERBS.iter().all(|(v, ..)| chosen_by(0.3, v) == Some(false)));
        assert_eq!(chosen_by(0.25, "snap"), None);
        assert!(VERBS.iter().any(|v| v.1 == crate::DEFAULT_GRID));
    }

    /// Every step has its words in the verb table and its short one in the
    /// menu, which is how the chooser says it.
    #[test]
    fn the_chooser_holds_every_step() {
        let tool = tool(verbs::NOTES);
        let menu = tool["menu"].as_array().expect("a menu");
        assert_eq!(menu.len(), VERBS.len());
        for (entry, (verb, _, short)) in menu.iter().zip(VERBS) {
            assert_eq!(
                (entry["verb"].as_str(), entry["short"].as_str()),
                (Some(*verb), Some(*short))
            );
            assert_ne!(entry["label"], "");
        }
    }
}
