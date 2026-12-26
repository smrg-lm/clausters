//! **What a hand does over the spectrogram**: the tool a drag is there, and
//! how an edit of a region of the spectrum is made, held by the editor for
//! its window and shown in a panel beside the take (`crate::panels`).
//!
//! The tool says what a drag over the spectrogram selects: a stretch of time,
//! as over the waveform, a box of time by frequency, or the cells inside a
//! line drawn free-hand; or that it paints, and then what the brush does to
//! the cells it passes over. The waveform's drag is always the stretch of
//! time. All of it is a view state, outside the history: what is recorded is
//! the edit.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::preferences::{Group, Row};

/// What the panel is called, as the Process menu names it.
pub const TITLE: &str = "Spectral edit";

/// The prefix the panel's widgets are named under.
pub const PREFIX: &str = "spectral";

/// The panel's switch that hears the region selected alone, and the table of
/// what it measures.
pub const HEAR: &str = "spectral:hear";
pub const MEASURED: &str = "spectral:measured";

/// **The tools**, by name: the verb that takes each, and the plan of a drag
/// over the spectrogram.
pub const TOOLS: &[(&str, &str, &str)] = &[
    ("time", "tool_time", "select"),
    ("box", "tool_box", "select_box select"),
    ("lasso", "tool_lasso", "lasso"),
    ("brush", "tool_brush", "brush"),
];

/// **The edits of a region**: the verb of each, what the server's
/// `/buffer_spectral` calls it, and what its decibels count.
pub const EDITS: &[(&str, &str, f64)] = &[
    ("spectral_attenuate", "gain", -1.0),
    ("spectral_boost", "gain", 1.0),
    ("spectral_erase", "erase", 0.0),
    ("spectral_fill", "fill", 0.0),
];

/// What the brush does, by the last word of the verb that does it.
const PAINTS: &[(&str, &str)] = &[
    ("attenuate", "Attenuate"),
    ("boost", "Boost"),
    ("erase", "Erase"),
    ("fill", "Fill"),
];

/// How wide a brush is, in logical pixels.
const BRUSH_PX: (f64, f64) = (2.0, 200.0);
/// The widths the brush's own menu offers.
const BRUSH_SIZES: [u32; 10] = [4, 8, 12, 16, 24, 32, 48, 64, 100, 200];
/// The verb that makes the brush as wide as what follows it (`brush_size:16`).
const BRUSH_SIZE: &str = "brush_size:";
/// How much larger a step makes it, and how much smaller the other.
const BRUSH_STEP: f64 = 1.25;
/// How much louder or quieter a region is made, in decibels.
const AMOUNT_DB: (f64, f64) = (0.0, 60.0);
/// The analyses an edit is made over: the spectrogram's own (`0`), or a
/// window of so many frames.
const WINDOWS: &[(usize, &str)] = &[
    (0, "As shown"),
    (256, "256"),
    (512, "512"),
    (1024, "1024"),
    (2048, "2048"),
    (4096, "4096"),
    (8192, "8192"),
    (16_384, "16384"),
];

/// **The brush's own menu**, its tool's: the widths it takes.
pub fn brush_menu() -> Value {
    let entry = |px| json!({"label": format!("{px} px"), "verb": format!("{BRUSH_SIZE}{px}")});
    BRUSH_SIZES.map(entry).to_vec().into()
}

/// **The tool over the spectrogram, and how its edits are made.**
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Spectral {
    /// What a drag over the spectrogram is, by name ([`TOOLS`]).
    pub tool: String,
    /// What the brush does to what it passes over, by name.
    pub paint: String,
    /// The brush's width, in logical pixels.
    pub brush: f64,
    /// How much an attenuation takes and a boost adds, in decibels.
    pub db: f64,
    /// The analysis an edit is made over, in frames; `0` for the one the
    /// spectrogram shows.
    pub window: usize,
}

impl Default for Spectral {
    fn default() -> Self {
        Self {
            tool: "time".into(),
            paint: "attenuate".into(),
            brush: 16.0,
            db: 12.0,
            window: 0,
        }
    }
}

/// The settings as the panel offers them.
fn groups() -> Vec<Group> {
    let s = Spectral::default();
    vec![
        Group::new(
            "Edit",
            vec![
                Row::number("db", "Amount (dB)", AMOUNT_DB, 0.5, s.db),
                Row::choice("window", "Window size", WINDOWS, s.window),
            ],
        ),
        Group::new(
            "Brush",
            vec![
                Row::choice("paint", "Action", PAINTS, s.paint),
                Row::number("brush", "Width (px)", BRUSH_PX, 1.0, s.brush),
            ],
        ),
    ]
}

/// The widgets of the panel, by name.
pub fn names() -> Vec<String> {
    let mut names = crate::preferences::names(PREFIX, &groups());
    names.extend([HEAR, MEASURED].map(String::from));
    names
}

impl Spectral {
    /// The verbs of [`brush_menu`], each with whether its width is the brush's.
    pub fn brush_sizes(&self) -> impl Iterator<Item = (String, bool)> + '_ {
        let on = |px: u32| (format!("{BRUSH_SIZE}{px}"), self.brush == f64::from(px));
        BRUSH_SIZES.into_iter().map(on)
    }

    /// The plan of a drag over the spectrogram, by the tool in hand.
    pub fn plan(&self) -> &'static str {
        self.in_hand().2
    }

    /// The verb that took the tool in hand.
    pub fn verb(&self) -> &'static str {
        self.in_hand().1
    }

    fn in_hand(&self) -> &'static (&'static str, &'static str, &'static str) {
        let held = TOOLS.iter().find(|(name, ..)| *name == self.tool);
        held.unwrap_or(&TOOLS[0])
    }

    /// **The width the brush is after `verb`**: the one it names, or a step smaller or larger in
    /// whole pixels and always another until it is at its least or its most;
    /// `None` for any other verb.
    pub fn resized(&self, verb: &str) -> Option<f64> {
        if let Some(size) = verb.strip_prefix(BRUSH_SIZE) {
            let size: f64 = size.parse().ok()?;
            return Some(size.clamp(BRUSH_PX.0, BRUSH_PX.1));
        }
        let wide = match verb {
            "brush_smaller" => (self.brush / BRUSH_STEP).floor(),
            "brush_larger" => (self.brush * BRUSH_STEP).ceil(),
            _ => return None,
        };
        Some(wide.clamp(BRUSH_PX.0, BRUSH_PX.1))
    }

    /// The verb the brush is ([`EDITS`]).
    pub fn painted(&self) -> String {
        format!("spectral_{}", self.paint)
    }

    /// **Changes what a request names**, refusing a value none of them takes
    /// and changing nothing then.
    pub fn set(&mut self, request: &Value) -> Result<(), String> {
        let mut next = json!(self);
        if let Some(tool) = request.get("tool") {
            next["tool"] = json!(super::settings::named(
                tool,
                TOOLS.iter().map(|(name, ..)| *name),
                "tool",
            )?);
        }
        for row in groups().iter().flat_map(|group| &group.rows) {
            if let Some(value) = request.get(&row.key) {
                next[&row.key] = row.accept(value)?;
            }
        }
        *self = serde_json::from_value(next).map_err(|e| e.to_string())?;
        Ok(())
    }

    /// What a report from the panel's widget `name` changes, as the request
    /// [`Self::set`] takes.
    pub fn read(name: &str, value: &Value) -> Option<Value> {
        crate::preferences::reported(PREFIX, &groups(), name, value)
    }

    /// **What the panel shows**: the settings, and under them the edits of
    /// the region selected, each a button of its verb, whether it is `heard`
    /// alone and whether it can be, and what it `measured`. `None` when the caller numbered none of
    /// its widgets.
    pub fn contents(
        &self,
        ids: &crate::forms::Ids,
        heard: (bool, bool),
        measured: Vec<Value>,
    ) -> Option<Vec<Value>> {
        let words =
            |verb: &str| clausters_editing::verbs::label(clausters_editing::verbs::AUDIO, verb);
        let button = |verb: &str| json!({"type": "button", "variant": "outline", "verb": verb, "label": words(verb)});
        let mut out = crate::preferences::contents(PREFIX, &groups(), ids, &json!(self))?;
        out.push(json!({"type": "separator"}));
        out.extend(EDITS.iter().map(|(verb, ..)| button(verb)));
        if let (Some(hear), Some(table)) = (ids.get(HEAR), ids.get(MEASURED)) {
            out.push(json!({"type": "separator"}));
            out.push(
                json!({"type": "toggle", "id": hear, "label": words("hear_region"),
                "value": heard.0, "enabled": heard.1}),
            );
            out.push(button("measure_region"));
            out.push(crate::inspector::table(*table, MEASURED, measured));
        }
        Some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// **The brush goes from its least to its most and back**, a step of a
    /// verb never leaving it as it was between them.
    #[test]
    fn a_step_makes_the_brush_another_size() {
        let mut s = Spectral {
            brush: BRUSH_PX.0,
            ..Default::default()
        };
        for (verb, end) in [("brush_larger", BRUSH_PX.1), ("brush_smaller", BRUSH_PX.0)] {
            let mut steps = 0;
            while s.brush != end {
                let was = s.brush;
                s.brush = s.resized(verb).unwrap();
                assert_ne!(s.brush, was);
                steps += 1;
            }
            assert!(steps < 30, "{steps}");
            assert_eq!(s.resized(verb), Some(end));
        }
        assert_eq!(s.resized("tool_brush"), None);
        assert_eq!(s.resized("brush_size:48"), Some(48.0));
        assert_eq!(s.resized("brush_size:wide"), None);
    }

    /// **A request is read whole or not at all**, and every tool and edit is a
    /// verb of the audio editor's.
    #[test]
    fn a_bad_request_changes_nothing() {
        let mut s = Spectral::default();
        s.set(&json!({"tool": "lasso", "db": 6, "window": 4096, "paint": "fill"}))
            .unwrap();
        assert_eq!((s.plan(), s.verb()), ("lasso", "tool_lasso"));
        assert_eq!(
            (s.db, s.window, s.painted().as_str()),
            (6.0, 4096, "spectral_fill")
        );
        for bad in [
            json!({"tool": "hammer", "db": 3}),
            json!({"db": 300}),
            json!({"db": 3, "window": 1000}),
        ] {
            let was = s.clone();
            assert!(s.set(&bad).is_err(), "{bad}");
            assert_eq!(s, was);
        }
        let verbs = clausters_editing::verbs::AUDIO;
        for verb in TOOLS.iter().map(|t| t.1).chain(EDITS.iter().map(|e| e.0)) {
            assert!(verbs.iter().any(|v| v.name == verb), "{verb}");
        }
    }
}
