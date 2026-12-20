//! **What may be chosen for the score editor**, and what a window of its
//! starts as.

use clausters_notation::View;

use super::ScoreEditor;
use crate::preferences::{self, Preferences, Row, SCORE, Section, section, titles};

/// What the score editor declares ([`crate::preferences`]).
#[must_use]
pub fn sections() -> Vec<Section> {
    vec![
        section(
            titles::PLAYBACK,
            vec![preferences::space_bar(), preferences::stop_at_end(true)],
        ),
        section(
            titles::DISPLAY,
            vec![Row::choice(
                "layout",
                "Layout",
                &[
                    (View::Page.word(), "Pages"),
                    (View::Continuous.word(), "One continuous system"),
                ],
                View::Page.word(),
            )],
        ),
    ]
}

impl ScoreEditor {
    /// **The window starts as `chosen` says.** Where its passes end is its
    /// playback's, which reads it there.
    pub(crate) fn prefer(&mut self, chosen: &Preferences) {
        if let Some(view) = View::parse(&chosen.word(SCORE, "layout")) {
            self.view = view;
        }
    }
}
