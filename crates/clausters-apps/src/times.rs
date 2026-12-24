//! **The times on a window's toolbar**: the clock, and where the selection
//! starts, where it ends and how long it is -- the audio editor's, the
//! multitrack's and the roll's, written once.
//!
//! Each is a time field that names the window's ruler and what it `shows` of
//! the ruler's axis, so it is written in the ruler's unit, moves with the play
//! cursor and the selection, and moves them when a time is typed into it, all
//! of it in the host (`docs/gui-protocol.md`, "A `number` that is a time").
//! **An application writes none of them and hears none of them**: a time
//! typed is told by the ruler as the same gesture on it is, a cursor placed or
//! a range swept, which every application answers already.
//!
//! One clock, in the window's one unit: the View menu's Ruler changes it with
//! every other time the window shows.

use serde_json::{Value, json};

/// **The times of one window.**
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Times {
    /// The widget id of the window's time ruler.
    pub ruler: i32,
    /// Whether the tempo and the meter at the play cursor stand beside the
    /// clock: where the axis has them, the multitrack's.
    pub tempo: bool,
}

/// How large the clock is drawn, over the toolbar's own text.
const CLOCK_SIZE: f64 = 2.0;

/// How large the selection's figures and their captions are, under it, and
/// how tall each is with its caption, in logical pixels: two lines in a row
/// that is hardly taller than its tools.
const FIGURE_SIZE: f64 = 1.25;
const FIGURE_H: f64 = 44.0;

/// How wide the tempo and the meter are, in logical pixels: their longest
/// readings', so a change of either moves no tool.
const TEMPO_W: f64 = 84.0;
const METER_W: f64 = 40.0;

impl Times {
    /// A field over the ruler that shows `what`.
    fn field(&self, what: &str, tip: &str) -> Value {
        json!({"type": "number", "ruler": self.ruler, "shows": what, "tip": tip})
    }

    /// A reading of the ruler's axis at the play cursor.
    fn reading(&self, what: &str, width: f64, tip: &str) -> Value {
        json!({"type": "label", "ruler": self.ruler, "shows": what, "w": width,
            "align": "center", "muted": true, "tip": tip})
    }

    /// **The clock**: where the play cursor is, with the tempo and the meter
    /// there.
    #[must_use]
    pub fn clock(&self) -> Vec<Value> {
        let mut clock = self.field("playhead", "Play cursor");
        clock["text_size"] = json!(CLOCK_SIZE);
        let mut out = vec![clock];
        if self.tempo {
            out.push(self.reading("tempo", TEMPO_W, "Tempo at the play cursor"));
            out.push(self.reading("meter", METER_W, "Meter at the play cursor"));
        }
        out
    }

    /// **The selection's figures**: where it starts, where it ends and how
    /// long it is, each with its caption over it, which is no wider than its
    /// field and so leaves the row to the tools.
    #[must_use]
    pub fn selection(&self) -> Vec<Value> {
        [
            ("sel_start", "Start", "Selection start"),
            ("sel_end", "End", "Selection end"),
            ("sel_len", "Length", "Selection length"),
        ]
        .map(|(what, caption, tip)| {
            let mut field = self.field(what, tip);
            field["label"] = json!(caption);
            field["text_size"] = json!(FIGURE_SIZE);
            field["h"] = json!(FIGURE_H);
            field
        })
        .into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// **Every time names the ruler and what it shows of it**, and none has a
    /// value of its own; the tempo and the meter only where they are asked.
    #[test]
    fn the_times_are_the_rulers_own() {
        let shown = |nodes: Vec<Value>| -> Vec<String> {
            nodes
                .iter()
                .filter(|node| node["ruler"] == 8 && node.get("value").is_none())
                .filter_map(|node| node["shows"].as_str().map(str::to_string))
                .collect()
        };
        let mut times = Times {
            ruler: 8,
            tempo: false,
        };
        assert_eq!(shown(times.clock()), ["playhead"]);
        assert_eq!(
            shown(times.selection()),
            ["sel_start", "sel_end", "sel_len"]
        );
        times.tempo = true;
        assert_eq!(shown(times.clock()), ["playhead", "tempo", "meter"]);
    }
}
