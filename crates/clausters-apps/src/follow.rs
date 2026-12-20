//! **The view following the playing cursor**: a window's choice of how the
//! views on its time axis keep the cursor in sight while the transport
//! plays, chosen from the View menu's Follow or a client's `follow`.
//!
//! The field's three modes: no following, the cursor walking off the
//! view's edge; **page**, the view turning a page when the cursor reaches
//! its end; and **continuous**, the cursor standing still at the middle and
//! the lanes, the ruler and the take moving under it. A hand that scrolls,
//! zooms or edits on the view while it plays holds it until the next pass.
//!
//! It is window state, like the ruler's unit: recorded nowhere, and two
//! windows over one object may follow differently, each its own axis. The
//! window states it on its time ruler ([`crate::ruler::TimeRuler`]), a
//! member of the window's navigation group, and the host moves the group's
//! view from the transport on each tick, so no message crosses a frame.

use serde::{Deserialize, Serialize};

/// **How the views follow the playing cursor.**
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Follow {
    /// The views stay where they were left.
    #[default]
    Off,
    /// A page at a time, turned when the cursor reaches the view's end.
    Page,
    /// The cursor still at the middle, the views moving under it.
    Continuous,
}

/// **The verbs that choose the mode**, by mode: the View menu's Follow.
pub const VERBS: &[(&str, Follow)] = &[
    ("follow_off", Follow::Off),
    ("follow_page", Follow::Page),
    ("follow_continuous", Follow::Continuous),
];

impl Follow {
    /// The mode as the host's `follow` key spells it.
    #[must_use]
    pub fn prop(self) -> &'static str {
        match self {
            Follow::Off => "off",
            Follow::Page => "page",
            Follow::Continuous => "continuous",
        }
    }

    /// The mode a word says ([`Follow::prop`]).
    #[must_use]
    pub fn named(word: &str) -> Option<Follow> {
        VERBS.iter().map(|(_, f)| *f).find(|f| f.prop() == word)
    }

    /// The mode a verb of [`VERBS`] chooses.
    #[must_use]
    pub fn of_verb(verb: &str) -> Option<Follow> {
        VERBS
            .iter()
            .find(|(v, _)| *v == verb)
            .map(|(_, mode)| *mode)
    }

    /// Whether `verb` is the one that chooses this mode: the choice in
    /// force, for the window's actions.
    #[must_use]
    pub fn chosen_by(self, verb: &str) -> Option<bool> {
        Follow::of_verb(verb).map(|mode| mode == self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A mode is chosen by its verb, and only that verb reads checked.
    #[test]
    fn a_mode_is_chosen_by_its_verb() {
        for (verb, mode) in VERBS {
            assert_eq!(Follow::of_verb(verb), Some(*mode));
            assert_eq!(mode.chosen_by(verb), Some(true));
            assert_eq!(verb.strip_prefix("follow_"), Some(mode.prop()));
        }
        assert_eq!(Follow::Page.chosen_by("follow_off"), Some(false));
        assert_eq!(Follow::Page.chosen_by("ruler_time"), None);
    }
}
