//! **What may be chosen for the roll**, and what a window of its starts as.

use serde_json::{Value, json};

use super::NotesEditor;
use crate::follow::Follow;
use crate::preferences::{self, Applied, NOTES, Preferences, Section, section, titles};
use crate::ruler::Unit;

/// The prefix the display settings are kept under, among the rest.
pub const DISPLAY: &str = "display_";

/// What the roll declares ([`crate::preferences`]).
#[must_use]
pub fn sections() -> Vec<Section> {
    // the panel's words read under its headings; a page that lists them
    // under one says what each is of
    let display = crate::notes::display::groups()
        .into_iter()
        .flat_map(|g| g.rows)
        .map(|row| {
            let label = match row.key.as_str() {
                "slurs" => "Slurs".to_string(),
                "marks" => "Articulations".to_string(),
                "marks_place" => "Articulations, where".to_string(),
                "lane_height" => "Lane height (0: its share)".to_string(),
                _ => row.label.clone(),
            };
            let key = format!("{DISPLAY}{}", row.key);
            row.named(&key, &label)
        });
    vec![
        section(
            titles::PLAYBACK,
            vec![
                preferences::space_bar(),
                preferences::follow(),
                preferences::cursor_in_view(),
                preferences::stop_at_end(false),
            ],
        ),
        section(
            titles::EDITING,
            vec![preferences::grid(), preferences::snap()],
        ),
        section(
            titles::DISPLAY,
            [
                preferences::ruler(Unit::Beats, true),
                preferences::overview(false),
                preferences::grid_lines(),
            ]
            .into_iter()
            .chain(display)
            .collect(),
        ),
    ]
}

/// **How what was chosen reaches a roll open now** (`changed`, by key): its
/// View and Transport menus' verbs, and the grid's step and the display by
/// the calls a client makes.
#[must_use]
pub fn applied(changed: &serde_json::Map<String, Value>) -> Vec<Applied> {
    let mut out = Vec::new();
    let mut display = serde_json::Map::new();
    for (key, value) in changed {
        if let Some(name) = key.strip_prefix(DISPLAY) {
            display.insert(name.to_string(), value.clone());
            continue;
        }
        match key.as_str() {
            "grid" => out.push(Applied::Act(json!({"verb": "set",
                "call": {"verb": "sync", "grid": value}}))),
            _ => out.extend(preferences::transport_applied(key, value)),
        }
    }
    if !display.is_empty() {
        out.push(Applied::Act(json!({"verb": "set",
            "call": {"verb": "sync", "display": display}})));
    }
    out
}

impl NotesEditor {
    /// **The window starts as `chosen` says**, but for the grid where
    /// `request` names one. Where its passes end is its playback's, which
    /// reads it there.
    pub(crate) fn prefer(&mut self, chosen: &Preferences, request: &Value) {
        if !preferences::asked(request, "grid") {
            self.grid = chosen.number(NOTES, "grid");
        }
        self.snap = chosen.on(NOTES, "snap");
        if let Some(unit) = Unit::named(&chosen.word(NOTES, "ruler")) {
            self.ruler_unit = unit;
        }
        self.overview = chosen.on(NOTES, crate::overview::VERB);
        self.grid_lines = chosen.on(NOTES, crate::grid::LINES);
        if let Some(follow) = Follow::named(&chosen.word(NOTES, "follow")) {
            self.follow = follow;
        }
        let set = self.display.set(&chosen.under(NOTES, DISPLAY));
        debug_assert!(set.is_ok(), "{set:?}");
    }

    /// **The display settings as preferences**, for the reader who wants
    /// every roll to start with them.
    pub(crate) fn settings_chosen(&self) -> Value {
        preferences::from_settings(NOTES, &sections(), DISPLAY, &json!(self.display))
    }
}
