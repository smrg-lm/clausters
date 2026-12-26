//! **What may be chosen for the score editor**, and what a window of its
//! starts as.

use clausters_notation::View;

use super::ScoreEditor;
use crate::preferences::{self, Applied, Preferences, Row, SCORE, Section, section, titles};

/// What the score editor declares ([`crate::preferences`]).
#[must_use]
pub fn sections() -> Vec<Section> {
    vec![
        section(
            titles::PLAYBACK,
            vec![
                preferences::space_bar(),
                preferences::cursor_in_view(),
                preferences::stop_at_end(true),
            ],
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

/// **How what was chosen reaches a score open now** (`changed`, by key): the
/// end switch's verb, and the layout by the call a client makes.
#[must_use]
pub fn applied(changed: &serde_json::Map<String, serde_json::Value>) -> Vec<Applied> {
    let mut out = Vec::new();
    for (key, value) in changed {
        match key.as_str() {
            "layout" => out.push(Applied::Act(serde_json::json!({"verb": "set",
                "call": {"verb": "sync", "layout": value}}))),
            _ => out.extend(preferences::transport_applied(key, value)),
        }
    }
    out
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
