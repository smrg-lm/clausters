//! **What each port of the strip is**: its value domain, its unit, its range
//! and the value it starts at.
//!
//! A port is a name ([`super::GAIN`], [`super::PAN`] ...) that a curve
//! drives, a header control writes and a `/node_set` reaches. What a value of
//! it *means* is written here, once, beside the strip that has it: the range
//! a curve is drawn over and a control turns through, the shapes a curve of
//! it may take, and what holds where nothing is written. A client reads the
//! table ([`strip_json`]) rather than keeping one of its own, so a pan is
//! `-1..1` everywhere it is shown.
//!
//! # Three domains
//!
//! - **Continuous**: any value in the range, and any segment shape between
//!   two (a gain, a pan, a width).
//! - **Stepped**: one of a list of values, held until the next point: a curve
//!   of it only steps, and a value written between two steps snaps to the
//!   nearer.
//! - **Toggle**: a stepped port of two values, `0` and `1` (a mute, a
//!   bypass). A ramp of a mute would be a fade nobody asked for and a click
//!   where it ends, so a toggle's curve only steps.

use serde_json::{Value, json};

use crate::math::envshape;

/// What values a port takes, and so which shapes a curve of it may have.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Domain {
    /// Any value in the range; any segment shape.
    Continuous,
    /// One of [`Port::values`]; only steps.
    Stepped,
    /// `0` or `1`; only steps.
    Toggle,
}

impl Domain {
    /// The word the table is written in ([`strip_json`]).
    pub fn name(self) -> &'static str {
        match self {
            Self::Continuous => "continuous",
            Self::Stepped => "stepped",
            Self::Toggle => "toggle",
        }
    }
}

/// One port of the strip.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Port {
    /// Its name, the one a curve's target and a `/node_set` say.
    pub name: &'static str,
    /// What values it takes.
    pub domain: Domain,
    /// **What a value of it is**: `"gain"` a linear amplitude (shown in
    /// decibels), `"position"` a place from left (`-1`) to right (`1`),
    /// `"ratio"` a factor over what the source has, `"switch"` off or on.
    pub unit: &'static str,
    /// The lowest value a control or a curve's lane reaches.
    pub min: f64,
    /// The highest.
    pub max: f64,
    /// What holds where nothing is written: before a curve's first point, and
    /// on a strip nobody set.
    pub initial: f64,
    /// The values a stepped port takes, in order; empty for the other two.
    pub values: &'static [f64],
}

/// The unit of a port that is a level, a linear gain.
const LEVEL_UNIT: &str = "gain";

/// **The loudest a level turns to**: 6 dB over unity, the headroom a mixing
/// fader has over the mark it rests at.
pub const LEVEL_MAX: f64 = 1.995_262_314_968_879_5;

impl Port {
    /// **Whether it is a level**, which a control turns by a fader's law
    /// ([`crate::math::fader`]) and reads in decibels.
    pub fn is_level(&self) -> bool {
        self.unit == LEVEL_UNIT
    }

    /// **Whether a curve's segment may have `shape`**: any on a continuous
    /// port, and a step or a hold (`envshape`'s two that jump) on the others.
    pub fn admits_shape(&self, shape: i32) -> bool {
        match self.domain {
            Domain::Continuous => true,
            Domain::Stepped | Domain::Toggle => {
                shape == envshape::SHAPE_STEP || shape == envshape::SHAPE_HOLD
            }
        }
    }

    /// The shape a curve of this port is drawn with where a hand adds a
    /// point: linear on a continuous port, a hold (the value stays until the
    /// next point) on the others.
    pub fn default_shape(&self) -> i32 {
        match self.domain {
            Domain::Continuous => envshape::SHAPE_LINEAR,
            Domain::Stepped | Domain::Toggle => envshape::SHAPE_HOLD,
        }
    }

    /// **`value` as this port takes it**: unchanged on a continuous port
    /// (a range is where a control turns, not a limit on what a script
    /// writes), the nearer of `0` and `1` on a toggle, the nearest of its
    /// values on a stepped one.
    pub fn snap(&self, value: f64) -> f64 {
        match self.domain {
            Domain::Continuous => value,
            Domain::Toggle => {
                if value >= 0.5 {
                    1.0
                } else {
                    0.0
                }
            }
            Domain::Stepped => self
                .values
                .iter()
                .copied()
                .min_by(|a, b| (a - value).abs().total_cmp(&(b - value).abs()))
                .unwrap_or(value),
        }
    }

    /// The port as the table writes it ([`strip_json`]).
    pub fn json(&self) -> Value {
        let mut out = json!({
            "name": self.name,
            "domain": self.domain.name(),
            "unit": self.unit,
            "min": self.min,
            "max": self.max,
            "initial": self.initial,
        });
        if !self.values.is_empty() {
            out["values"] = json!(self.values);
        }
        out
    }
}

/// **The strip's ports**, in the order a header shows their controls: the
/// fader, the image, the mute. A clip's, a track's and the master's strip are
/// one def ([`super::strip_def`]), so this is every strip's.
pub const STRIP: [Port; 4] = [
    Port {
        name: super::GAIN,
        domain: Domain::Continuous,
        unit: LEVEL_UNIT,
        min: 0.0,
        max: LEVEL_MAX,
        initial: 1.0,
        values: &[],
    },
    Port {
        name: super::PAN,
        domain: Domain::Continuous,
        unit: "position",
        min: -1.0,
        max: 1.0,
        initial: 0.0,
        values: &[],
    },
    Port {
        name: super::WIDTH,
        domain: Domain::Continuous,
        unit: "ratio",
        min: 0.0,
        max: 2.0,
        initial: 1.0,
        values: &[],
    },
    Port {
        name: super::MUTE,
        domain: Domain::Toggle,
        unit: "switch",
        min: 0.0,
        max: 1.0,
        initial: 0.0,
        values: &[],
    },
];

/// The strip's port called `name`, or `None` for a name the strip has not.
pub fn strip_port(name: &str) -> Option<&'static Port> {
    STRIP.iter().find(|port| port.name == name)
}

/// **The table as a client reads it**: a list of `{name, domain, unit, min,
/// max, initial}` (and `values` on a stepped port), in [`STRIP`]'s order.
pub fn strip_json() -> Value {
    Value::Array(STRIP.iter().map(Port::json).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The table names the strip's own controls and nothing else: a port here
    /// that the def has not would be a curve driving nothing.
    #[test]
    fn every_port_is_a_control_of_the_strip() {
        let def = super::super::strip_def(2, 2).expect("a stereo strip");
        let controls: Vec<&str> = def["controls"]
            .as_array()
            .expect("controls")
            .iter()
            .filter_map(|c| c["name"].as_str())
            .collect();
        for port in STRIP {
            assert!(controls.contains(&port.name), "{} is a control", port.name);
            assert!(port.min <= port.initial && port.initial <= port.max);
        }
    }

    #[test]
    fn a_toggle_only_steps_and_snaps_to_off_or_on() {
        let mute = strip_port(super::super::MUTE).expect("mute");
        assert_eq!(mute.domain, Domain::Toggle);
        assert!(!mute.admits_shape(envshape::SHAPE_LINEAR));
        assert!(mute.admits_shape(envshape::SHAPE_HOLD));
        assert!(mute.admits_shape(envshape::SHAPE_STEP));
        assert_eq!((mute.snap(0.3), mute.snap(0.7)), (0.0, 1.0));
        assert_eq!(mute.default_shape(), envshape::SHAPE_HOLD);
    }

    #[test]
    fn a_stepped_port_snaps_to_its_nearest_value() {
        let port = Port {
            name: "mode",
            domain: Domain::Stepped,
            unit: "choice",
            min: 0.0,
            max: 4.0,
            initial: 0.0,
            values: &[0.0, 1.0, 4.0],
        };
        assert_eq!(port.snap(2.4), 1.0);
        assert_eq!(port.snap(2.6), 4.0);
        assert!(!port.admits_shape(envshape::SHAPE_SINE));
        assert_eq!(port.json()["values"], json!([0.0, 1.0, 4.0]));
    }

    #[test]
    fn a_continuous_port_takes_any_value_and_shape() {
        let pan = strip_port(super::super::PAN).expect("pan");
        assert_eq!(pan.snap(-3.0), -3.0);
        assert!(pan.admits_shape(envshape::SHAPE_SINE));
        assert_eq!((pan.min, pan.max, pan.initial), (-1.0, 1.0, 0.0));
        assert_eq!(strip_json()[1]["unit"], json!("position"));
    }
}
