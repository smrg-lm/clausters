//! **What a metronome sounds**: one def, a click, which every editor's
//! metronome plays a note of per beat.
//!
//! A click is a sine of [`HERTZ`] that dies away over [`SECS`], written
//! straight to the hardware: past every track, chain and master, so no meter
//! of the document reads it and no render has it.

use serde_json::{Value, json};

/// How long a click lasts, in seconds.
pub const SECS: f64 = 0.04;

/// The pitch of a beat's click.
pub const HERTZ: f64 = 1_320.0;

/// The pitch of the click a bar starts with.
pub const BAR_HERTZ: f64 = 1_760.0;

/// The level of a beat's click, and of the one a bar starts with.
pub const AMP: (f64, f64) = (0.2, 0.35);

/// How many outputs a click plays on: the first two, or the only one.
#[must_use]
pub fn width(outputs: usize) -> usize {
    outputs.clamp(1, 2)
}

/// The name of the click's def for a device of `outputs` outputs.
#[must_use]
pub fn click_name(outputs: usize) -> String {
    format!("metronome.click.{}", width(outputs))
}

/// **The click**, for a device of `outputs` outputs: its controls are `freq`
/// and `amp`.
#[must_use]
pub fn click_def(outputs: usize) -> Value {
    let mut ugens = vec![
        json!({"kind": "Sine", "inputs": [{"control": 0}, {"const": 0.0}]}),
        json!({"kind": "Line", "inputs": [
            {"const": 1.0}, {"const": 0.0}, {"const": SECS}, {"const": 0.0}]}),
        json!({"kind": "Mul", "inputs": [{"ugen": 1}, {"ugen": 1}]}),
        json!({"kind": "Mul", "inputs": [{"ugen": 0}, {"ugen": 2}]}),
        json!({"kind": "Mul", "inputs": [{"ugen": 3}, {"control": 1}]}),
    ];
    ugens.extend(
        (0..width(outputs))
            .map(|out| json!({"kind": "Out", "inputs": [{"const": out as f64}, {"ugen": 4}]})),
    );
    json!({
        "name": click_name(outputs),
        "controls": [
            {"name": "freq", "default": HERTZ},
            {"name": "amp", "default": AMP.0},
        ],
        "ugens": ugens,
    })
}
