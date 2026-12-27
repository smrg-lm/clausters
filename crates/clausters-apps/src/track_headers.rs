//! **What a track's header shows**: its controls, in the order they matter in.
//!
//! A header is a narrow band, and what it has no room for is not drawn. The
//! order says which gives way: the name is first and always there, and the
//! controls after it are laid out in the order of [`CONTROLS`], so where the
//! band is short it is the last of them that go. A reader also chooses which
//! are shown at all: a switch each in the View menu, which the preferences
//! say a new window starts with. The choice is the window's, and the
//! multitrack is not asked.

use clausters_core::graphs::mixer::{GAIN, MUTE, PAN, WIDTH};

/// The solo switch.
pub const SOLO: &str = "solo";
/// The switch that shows a track's automation rows.
pub const AUTOMATION: &str = "automation";
/// The switch that bypasses a track's effects.
pub const EFFECTS: &str = "effects";
/// The switch that shows a track's take lanes.
pub const LANES: &str = "lanes";
/// The switch that arms a track.
pub const ARM: &str = "arm";
/// The switch that says whether a track's input is heard.
pub const MONITOR: &str = "monitor";
/// The meter, along the band's right edge.
pub const METER: &str = "meter";

/// **The controls of a header, in the order they are laid out**, by the port
/// each is of or by what it shows, with the verb that shows or hides it and
/// its name in the preferences.
pub const CONTROLS: [(&str, &str, &str); 11] = [
    (GAIN, "header_gain", "Volume in the header"),
    (MUTE, "header_mute", "Mute in the header"),
    (SOLO, "header_solo", "Solo in the header"),
    (
        AUTOMATION,
        "header_automation",
        "Automation switch in the header",
    ),
    (EFFECTS, "header_effects", "Effects switch in the header"),
    (ARM, "header_arm", "Arm in the header"),
    (MONITOR, "header_monitor", "Input monitoring in the header"),
    (PAN, "header_pan", "Pan in the header"),
    (WIDTH, "header_width", "Width in the header"),
    (LANES, "header_lanes", "Take lanes switch in the header"),
    (METER, "header_meter", "Meter in the header"),
];

/// **Which controls the headers of a window show**: all of them, until a
/// reader says otherwise.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shown([bool; CONTROLS.len()]);

impl Default for Shown {
    fn default() -> Self {
        Self([true; CONTROLS.len()])
    }
}

fn place(verb: &str) -> Option<usize> {
    CONTROLS.iter().position(|(_, of, _)| *of == verb)
}

impl Shown {
    /// Shows what `verb` names, or hides it; whether it names a control.
    pub fn turn(&mut self, verb: &str) -> bool {
        let Some(i) = place(verb) else {
            return false;
        };
        self.0[i] = !self.0[i];
        true
    }

    /// Whether the control `verb` names is shown, where it names one.
    #[must_use]
    pub fn chosen_by(&self, verb: &str) -> Option<bool> {
        place(verb).map(|i| self.0[i])
    }

    /// Shows or hides the control `verb` names.
    pub fn set(&mut self, verb: &str, on: bool) {
        if let Some(i) = place(verb) {
            self.0[i] = on;
        }
    }

    /// The names of those shown, in their order.
    #[must_use]
    pub fn names(&self) -> Vec<&'static str> {
        CONTROLS
            .iter()
            .zip(self.0)
            .filter(|(_, on)| *on)
            .map(|((name, ..), _)| *name)
            .collect()
    }
}

/// Whether `verb` shows or hides a control of the headers.
#[must_use]
pub fn is_verb(verb: &str) -> bool {
    place(verb).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_control_is_hidden_and_shown_by_its_verb() {
        let mut shown = Shown::default();
        assert_eq!(shown.names().len(), CONTROLS.len());
        assert_eq!(
            shown.names()[..4],
            ["gain", "mute", "solo", "automation"],
            "what a narrow header keeps"
        );
        assert!(shown.turn("header_pan"));
        assert_eq!(shown.chosen_by("header_pan"), Some(false));
        assert!(!shown.names().contains(&"pan"));
        assert!(!shown.turn("snap"), "no control");
        shown.set("header_pan", true);
        assert_eq!(shown, Shown::default());
    }
}
