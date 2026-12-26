//! **How the take is listened to**: how loud and how fast, held by the
//! editor for its window whatever file is in focus.
//!
//! Both are for the ear alone. The level is the playback's output, after the
//! meter, so what is measured, saved and rendered is the take as it is; the
//! speed is how fast the take is read as it plays, at its own pitch, through
//! the stretch a multitrack's boxes are played with. A view state, outside
//! the history.
//!
//! Each is one parameter of the window (`crate::parameters`) with two
//! controls on the toolbar after the clock: a dial, which a double click puts
//! back, and the figure beside it, which is typed into.

use clausters_core::analysis::measure::amplitude_of_db;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// The slowest and the fastest a take is listened to, times its own speed: as
/// far from it each way.
pub const SPEED: (f64, f64) = (0.25, 4.0);

/// The loudest a take is listened to, over its own level, in decibels.
pub const TOP_DB: f32 = 6.0;

/// The finest step of a speed: two decimals, as it is read.
const SPEED_STEP: f64 = 0.01;

/// **One of the two**, by its name on the wire.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Control {
    Gain,
    Speed,
}

impl Control {
    pub const ALL: [Control; 2] = [Control::Gain, Control::Speed];

    /// Its name: the setting's, and its parameter's.
    pub fn name(self) -> &'static str {
        match self {
            Control::Gain => "gain",
            Control::Speed => "speed",
        }
    }

    /// The least and the most it takes.
    pub fn range(self) -> (f64, f64) {
        match self {
            Control::Gain => (0.0, f64::from(amplitude_of_db(TOP_DB))),
            Control::Speed => SPEED,
        }
    }

    /// **Its two controls**, showing `value` (its parameter's name): the dial
    /// and the figure beside it.
    fn controls(self, value: &Value) -> [Value; 2] {
        let (min, max) = self.range();
        let mut dial = json!({"min": min, "max": max, "value": value});
        let (words, tip) = match self {
            Control::Gain => {
                dial["warp"] = json!("fader");
                ("Listening gain", "Listening gain, in decibels")
            }
            Control::Speed => {
                // the same turn to half the speed as to twice it
                dial["warp"] = json!("exp");
                dial["step"] = json!(SPEED_STEP);
                dial["suffix"] = json!("x");
                ("Listening speed", "Listening speed, at the same pitch")
            }
        };
        let mut figure = dial.clone();
        dial["type"] = json!("knob");
        dial["size"] = json!("sm");
        dial["readout"] = json!(0);
        dial["label"] = json!(words);
        figure["type"] = json!("number");
        figure["tip"] = json!(tip);
        [dial, figure]
    }
}

/// **How the take is listened to.**
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Listening {
    /// The factor its samples are heard at: `1` as they are, `0` silence.
    pub gain: f64,
    /// How many times as fast as it was recorded it is heard.
    pub speed: f64,
}

impl Default for Listening {
    fn default() -> Self {
        Self {
            gain: 1.0,
            speed: 1.0,
        }
    }
}

impl Listening {
    /// What `control` stands at.
    pub fn of(&self, control: Control) -> f64 {
        match control {
            Control::Gain => self.gain,
            Control::Speed => self.speed,
        }
    }

    /// **Changes what a request names**, refusing a value outside its range
    /// and changing nothing then.
    pub fn set(&mut self, request: &Value) -> Result<(), String> {
        let mut next = *self;
        for control in Control::ALL {
            let name = control.name();
            let Some(asked) = request.get(name) else {
                continue;
            };
            let (min, max) = control.range();
            // a control's own ends come back in single precision
            let value = asked
                .as_f64()
                .filter(|v| (min - 1e-6..=max + 1e-6).contains(v))
                .ok_or_else(|| format!("{name} is a number from {min} to {max:.3}"))?
                .clamp(min, max);
            match control {
                Control::Gain => next.gain = value,
                Control::Speed => next.speed = (value / SPEED_STEP).round() * SPEED_STEP,
            }
        }
        *self = next;
        Ok(())
    }
}

/// **What stands after the clock**: each control's dial and figure, `shows`
/// saying the parameter its value is.
pub fn controls(shows: impl Fn(Control) -> Value) -> Vec<Value> {
    Control::ALL
        .into_iter()
        .flat_map(|control| control.controls(&shows(control)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// **A request is read whole or not at all**, and its own speed is
    /// exactly that, however a control's step came to it.
    #[test]
    fn a_bad_request_changes_nothing() {
        let mut l = Listening::default();
        l.set(&json!({"gain": 0.5, "speed": 1.3})).unwrap();
        assert!((l.gain, (l.speed - 1.3).abs() < 1e-9) == (0.5, true));
        for bad in [
            json!({"gain": 0.2, "speed": 9}),
            json!({"gain": 2.5}),
            json!({"speed": 0}),
            json!({"speed": "fast"}),
        ] {
            let was = l;
            assert!(l.set(&bad).is_err(), "{bad}");
            assert_eq!(l, was);
        }
        l.set(&json!({"speed": f64::from(0.999_999_9_f32)}))
            .unwrap();
        assert_eq!(l.speed, 1.0);
        l.set(&json!({"gain": f64::from(amplitude_of_db(TOP_DB))}))
            .unwrap();
    }

    /// The dial and the figure of each are one parameter over one range.
    #[test]
    fn a_dial_and_its_figure_show_one_parameter() {
        let all = controls(|c| json!({"param": c.name()}));
        for (pair, control) in all.chunks(2).zip(Control::ALL) {
            assert_eq!(pair[0]["type"], "knob");
            assert_eq!(pair[1]["type"], "number");
            for key in ["value", "min", "max", "warp", "suffix", "step"] {
                assert_eq!(pair[0][key], pair[1][key], "{key}");
            }
            assert_eq!(pair[0]["value"]["param"], control.name());
        }
    }
}
