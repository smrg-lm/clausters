//! **How the roll draws what a sequence holds beyond its boxes**, held by
//! the notes editor for its window and shown in a panel beside the roll
//! (`crate::panels`), as the audio editor's spectrogram settings are.
//!
//! Its sections: the **slurs** (not drawn, or one of four drawings), the
//! **articulation glyphs** (not drawn, or stacked at a note's start or in a
//! row along it, inside its box or just above), the **pitch line** between
//! the boxes, the **notes' own curves**, the **lane** under the roll (its
//! velocities drawn as a curve or as bars, its height) and the **lanes**
//! offered as tabs over it. The first two are a page's marks and draw in notation mode
//! alone, so in MIDI mode their widgets are disabled. All of it is view
//! state, outside the history, and it reaches the roll as what the roll is
//! sent: its `slur_style`, `mark_layout`, `velocities` and `lane_height`, and
//! the lines, curves and lanes it is sent or not.
//!
//! The panel's widgets are named here ([`names`]) and numbered by the caller
//! with the dialogs', so a window composed without them has no panel, and a
//! report from one is read here ([`Display::read`]). A lane's switch is one
//! of [`LANE_SLOTS`] slots, the n-th lane of the sequence in each.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::preferences::{Group, Row};

/// How wide the panel's column is.
pub const WIDTH: f64 = 260.0;

/// What the panel is called, as the View menu names it.
pub const TITLE: &str = "Display settings";

/// The prefix the panel's widgets are named under.
pub const PREFIX: &str = "display";

/// **How a slur is drawn**, by name and as the panel says it, in the order
/// offered: not at all, an arc over the notes from the first box to the
/// last as a page writes it, the same arc dashed where the slur attacks its
/// notes, a phrasing bracket over the highest box, a band behind the notes.
pub const SLURS: &[(&str, &str)] = &[
    ("none", "None"),
    ("arc", "Arc"),
    ("dashed", "Arc, dashed if attacked"),
    ("bracket", "Bracket"),
    ("band", "Band"),
];

/// **How a note's articulations are laid out**: not drawn, stacked at its
/// start, or in a row along its length.
pub const MARK_LAYOUTS: &[(&str, &str)] = &[
    ("none", "None"),
    ("stacked", "Stacked at the start"),
    ("row", "In a row along the note"),
];

/// **Where a note's articulations are drawn**: just above its box, or
/// inside it.
pub const MARK_PLACES: &[(&str, &str)] =
    &[("above", "Above the note"), ("inside", "Inside the note")];

/// **How the velocities are drawn in their lane**: a curve through each
/// note's at its start, as every other lane is one, or a bar for each note.
pub const VELOCITIES: &[(&str, &str)] = &[("curve", "Curve"), ("bars", "A bar for each note")];

/// The heights a lane takes, in logical pixels, 0 for its share of the roll.
pub const LANE_HEIGHT: (f64, f64) = (0.0, 2000.0);

/// How many lanes the panel offers a switch for: the sequence's first ones.
pub const LANE_SLOTS: usize = 16;

/// **How the roll draws what a sequence holds beyond its boxes.**
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Display {
    /// How a slur is drawn, by name ([`SLURS`]).
    pub slurs: String,
    /// How a note's articulations are laid out, by name ([`MARK_LAYOUTS`]).
    pub marks: String,
    /// Where they are drawn, by name ([`MARK_PLACES`]).
    pub marks_place: String,
    /// Whether the pitch line is drawn between the boxes.
    pub pitch_line: bool,
    /// Whether the notes' own curves are drawn against their boxes.
    pub note_curves: bool,
    /// How the velocities are drawn in their lane, by name ([`VELOCITIES`]).
    pub velocities: String,
    /// **How tall the lane is**, in logical pixels, which the divider over it
    /// sets; 0 for its share of the roll.
    pub lane_height: f64,
    /// **The lanes not offered as tabs**, by name (`velocity`, or a curve's
    /// id): a lane taken off the tabs is not drawn.
    pub hidden_lanes: Vec<String>,
}

impl Default for Display {
    fn default() -> Self {
        Self {
            slurs: "arc".into(),
            marks: "row".into(),
            marks_place: "above".into(),
            pitch_line: true,
            note_curves: true,
            velocities: "curve".into(),
            lane_height: 0.0,
            hidden_lanes: Vec::new(),
        }
    }
}

/// **The settings as they are offered**, in the panel's sections but for
/// its lanes, which are the sequence's. The panel beside the roll and the
/// preferences' page are both made of these.
#[must_use]
pub fn groups() -> Vec<Group> {
    let d = Display::default();
    vec![
        Group::new(
            "Slurs",
            vec![Row::choice("slurs", "Drawn as", SLURS, d.slurs)],
        ),
        Group::new(
            "Articulations",
            vec![
                Row::choice("marks", "Laid out", MARK_LAYOUTS, d.marks),
                Row::choice("marks_place", "Where", MARK_PLACES, d.marks_place),
            ],
        ),
        Group::new(
            "Lines and curves",
            vec![
                Row::switch("pitch_line", "Pitch line between notes", d.pitch_line),
                Row::switch("note_curves", "Notes' own curves", d.note_curves),
            ],
        ),
        Group::new(
            "Lane",
            vec![
                Row::choice("velocities", "Velocities", VELOCITIES, d.velocities),
                Row::number(
                    "lane_height",
                    "Height (0: its share)",
                    LANE_HEIGHT,
                    10.0,
                    d.lane_height,
                ),
            ],
        ),
    ]
}

/// The widgets of the panel, by name.
#[must_use]
pub fn names() -> Vec<String> {
    groups()
        .iter()
        .flat_map(|g| &g.rows)
        .map(|row| format!("{PREFIX}:{}", row.key))
        .chain((0..LANE_SLOTS).map(|i| format!("{PREFIX}:lane:{i}")))
        .collect()
}

/// The caller's widget id for each widget of the panel it numbered.
pub type Ids = crate::forms::Ids;

impl Display {
    /// **Whether lane `name` is offered as a tab.**
    #[must_use]
    pub fn shows_lane(&self, name: &str) -> bool {
        !self.hidden_lanes.iter().any(|n| n == name)
    }

    /// **Changes the settings a request names**, refusing a value none of
    /// them takes and changing nothing then. `lanes` names the lanes `{name:
    /// shown}` sets, a switch each; a name the sequence does not have is
    /// kept, for the curve it may have again after an undo.
    pub fn set(&mut self, request: &Value) -> Result<(), String> {
        let mut next = self.clone();
        let named = |value: &Value, table: &[(&str, &str)], what: &str| {
            let word = value.as_str().ok_or_else(|| format!("a {what} is named"))?;
            table
                .iter()
                .any(|(n, _)| *n == word)
                .then(|| word.to_string())
                .ok_or_else(|| {
                    let offered: Vec<&str> = table.iter().map(|(n, _)| *n).collect();
                    format!("{word:?} is no {what}: one of {offered:?}")
                })
        };
        let switch = |value: &Value, what: &str| {
            value
                .as_bool()
                .or_else(|| value.as_f64().map(|n| n != 0.0))
                .ok_or_else(|| format!("{what} is on or off"))
        };
        if let Some(slurs) = request.get("slurs") {
            next.slurs = named(slurs, SLURS, "slur drawing")?;
        }
        if let Some(marks) = request.get("marks") {
            next.marks = named(marks, MARK_LAYOUTS, "marks layout")?;
        }
        if let Some(place) = request.get("marks_place") {
            next.marks_place = named(place, MARK_PLACES, "marks place")?;
        }
        if let Some(on) = request.get("pitch_line") {
            next.pitch_line = switch(on, "the pitch line")?;
        }
        if let Some(on) = request.get("note_curves") {
            next.note_curves = switch(on, "the notes' curves")?;
        }
        if let Some(velocities) = request.get("velocities") {
            next.velocities = named(velocities, VELOCITIES, "velocities drawing")?;
        }
        if let Some(height) = request.get("lane_height") {
            let height = height
                .as_f64()
                .filter(|h| h.is_finite())
                .ok_or("a lane's height is in pixels, 0 for its share")?;
            next.lane_height = height.clamp(LANE_HEIGHT.0, LANE_HEIGHT.1).round();
        }
        if let Some(lanes) = request.get("lanes") {
            let lanes = lanes
                .as_object()
                .ok_or("lanes are {name: shown} switches")?;
            for (name, shown) in lanes {
                let shown = switch(shown, "a lane")?;
                next.hidden_lanes.retain(|n| n != name);
                if !shown {
                    next.hidden_lanes.push(name.clone());
                }
            }
        }
        *self = next;
        Ok(())
    }

    /// **What a report from the panel's widget `name` changes**, read as the
    /// request [`Display::set`] takes: a choice reports the index of what was
    /// chosen and a switch its state; a lane's switch is the slot's lane of
    /// `lanes`, the sequence's by name. `None` for a report that is not a
    /// value.
    #[must_use]
    pub fn read(name: &str, value: &Value, lanes: &[(String, String)]) -> Option<Value> {
        let part = name.strip_prefix(PREFIX)?.strip_prefix(':')?;
        if let Some(slot) = part.strip_prefix("lane:") {
            let (lane, label) = lanes.get(slot.parse::<usize>().ok()?)?;
            let shown = Row::switch(lane, label, true).read(value)?;
            return Some(json!({"lanes": {lane.clone(): shown}}));
        }
        let groups = groups();
        let row = groups
            .iter()
            .flat_map(|g| &g.rows)
            .find(|r| r.key == part)?;
        Some(json!({ part: row.read(value)? }))
    }

    /// **What the panel shows**, its widgets showing these settings over the
    /// sequence's `lanes` (name and label), or `None` when the caller
    /// numbered none of them. `notation` enables what a page's marks are.
    #[must_use]
    pub fn panel(
        &self,
        ids: &Ids,
        lanes: &[(String, String)],
        notation: bool,
    ) -> Option<Vec<Value>> {
        let sections = self.widgets(ids, lanes, notation);
        let parts = sections
            .iter()
            .map(|(title, widgets)| (title.as_str(), widgets.clone()))
            .collect();
        crate::panels::parted(parts)
    }

    /// **What the panel's widgets are corrected with**: each one's value and
    /// whether it takes a hand, as [`Display::panel`] draws them.
    #[must_use]
    pub fn corrections(
        &self,
        ids: &Ids,
        lanes: &[(String, String)],
        notation: bool,
    ) -> Vec<clausters_editing::conversation::Correction> {
        self.widgets(ids, lanes, notation)
            .into_iter()
            .flat_map(|(_, widgets)| widgets)
            .filter_map(|w| {
                let widget = w["id"].as_i64()?;
                let mut props = serde_json::Map::new();
                for key in ["index", "value", "enabled", "label"] {
                    if let Some(v) = w.get(key) {
                        props.insert(key.into(), v.clone());
                    }
                }
                Some(clausters_editing::conversation::Correction {
                    widget,
                    props: Value::Object(props),
                })
            })
            .collect()
    }

    /// **The roll's props, drawn as these settings say**: what is not drawn
    /// is sent empty (the slurs, the marks, the pitch lines, the notes'
    /// curves), and how the rest is drawn rides beside it (`slur_style`,
    /// `mark_layout`, `mark_place`, `velocities`, `lane_height`).
    pub fn apply(&self, props: &mut serde_json::Map<String, Value>) {
        let empty = |props: &mut serde_json::Map<String, Value>, key: &str| {
            if props.contains_key(key) {
                props.insert(key.into(), json!([]));
            }
        };
        if self.slurs == "none" {
            empty(props, "slurs");
        }
        if !self.pitch_line {
            empty(props, "lines");
        }
        if !self.note_curves {
            empty(props, "layers");
        }
        if self.marks == "none"
            && let Some(Value::Array(marks)) = props.get_mut("marks")
        {
            for mark in marks.iter_mut() {
                *mark = json!("");
            }
        }
        props.insert("slur_style".into(), json!(self.slurs));
        props.insert("mark_layout".into(), json!(self.marks));
        props.insert("mark_place".into(), json!(self.marks_place));
        props.insert("velocities".into(), json!(self.velocities));
        props.insert("lane_height".into(), json!(self.lane_height));
    }

    /// The panel's sections, each its title and its widgets.
    fn widgets(
        &self,
        ids: &Ids,
        lanes: &[(String, String)],
        notation: bool,
    ) -> Vec<(String, Vec<Value>)> {
        let id = |name: &str| ids.get(&format!("{PREFIX}:{name}")).copied();
        let held = json!(self);
        let mut sections: Vec<(String, Vec<Value>)> = groups()
            .iter()
            .map(|group| {
                let widgets = group.rows.iter().filter_map(|row| {
                    let mut widget = row.widget(id(&row.key)?, &held[&row.key], true);
                    // what a page's marks are takes a hand in notation mode
                    let on = match row.key.as_str() {
                        "slurs" | "marks" => notation,
                        "marks_place" => notation && self.marks != "none",
                        _ => return Some(widget),
                    };
                    widget["enabled"] = json!(u8::from(on));
                    Some(widget)
                });
                (group.title.clone(), widgets.collect())
            })
            .collect();
        let tabs = lanes
            .iter()
            .take(LANE_SLOTS)
            .enumerate()
            .filter_map(|(i, (name, label))| {
                let row = Row::switch(name, label, true);
                let shown = json!(self.shows_lane(name));
                Some(row.widget(id(&format!("lane:{i}"))?, &shown, true))
            })
            .collect();
        sections.push(("Lanes".into(), tabs));
        sections
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids() -> Ids {
        names()
            .into_iter()
            .enumerate()
            .map(|(i, n)| (n, 700 + i as i32))
            .collect()
    }

    fn lanes() -> Vec<(String, String)> {
        vec![
            ("velocity".into(), "velocity".into()),
            ("9".into(), "CC 1".into()),
        ]
    }

    /// **A request is read whole or not at all**, and a lane is switched by
    /// its name.
    #[test]
    fn a_request_is_read_whole_or_not_at_all() {
        let mut d = Display::default();
        d.set(
            &json!({"slurs": "band", "marks": "stacked", "marks_place": "inside",
            "pitch_line": false, "note_curves": 0, "lanes": {"9": false}}),
        )
        .unwrap();
        assert_eq!(
            (d.slurs.as_str(), d.marks.as_str(), d.marks_place.as_str()),
            ("band", "stacked", "inside")
        );
        assert!(!d.pitch_line && !d.note_curves);
        assert!(d.shows_lane("velocity") && !d.shows_lane("9"));
        let before = d.clone();
        assert!(d.set(&json!({"slurs": "arc", "marks": "spiral"})).is_err());
        assert!(d.set(&json!({"lanes": {"9": "maybe"}})).is_err());
        assert!(d.set(&json!({"velocities": "dots"})).is_err());
        assert!(d.set(&json!({"lane_height": "tall"})).is_err());
        assert_eq!(d, before);
        d.set(&json!({"lanes": {"9": true}})).unwrap();
        assert!(d.shows_lane("9"));
    }

    /// **The panel shows the settings, a page's marks only in notation
    /// mode, and a widget's report is the request it comes to.**
    #[test]
    fn the_panel_shows_the_settings_and_a_report_is_read_as_a_request() {
        let d = Display::default();
        let panel = d.panel(&ids(), &lanes(), false).expect("a panel");
        let parts = crate::panels::parts_of(&panel);
        let headings: Vec<&str> = parts.iter().map(|(h, _)| h.as_str()).collect();
        assert_eq!(
            headings,
            [
                "Slurs",
                "Articulations",
                "Lines and curves",
                "Lane",
                "Lanes"
            ]
        );
        assert_eq!(parts[0].1[0]["index"], 1, "an arc");
        assert_eq!(parts[0].1[0]["enabled"], 0, "a page's, in MIDI mode");
        assert_eq!(parts[3].1[0]["index"], 0, "the velocities as a curve");
        assert_eq!(parts[4].1.len(), 2);
        assert_eq!(parts[4].1[1]["label"], "CC 1");
        let notation = d.panel(&ids(), &lanes(), true).unwrap();
        assert_eq!(crate::panels::parts_of(&notation)[0].1[0]["enabled"], 1);
        assert_eq!(
            Display::read("display:slurs", &json!(3), &lanes()),
            Some(json!({"slurs": "bracket"}))
        );
        assert_eq!(
            Display::read("display:marks_place", &json!(1), &lanes()),
            Some(json!({"marks_place": "inside"}))
        );
        assert_eq!(
            Display::read("display:lane:1", &json!(0), &lanes()),
            Some(json!({"lanes": {"9": false}}))
        );
        assert_eq!(Display::read("display:lane:5", &json!(0), &lanes()), None);
        assert_eq!(Display::read("display:slurs", &json!(9), &lanes()), None);
        assert!(d.panel(&Ids::new(), &lanes(), true).is_none());
    }
}
