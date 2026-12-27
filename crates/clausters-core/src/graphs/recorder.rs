//! **What records a device's inputs, and what lets them be heard.**
//!
//! Two defs, both over the hardware input buses, which come after the outputs.
//! A **take** ([`take_def`]) writes some of the inputs into one file, a
//! channel each, exactly as they arrive: no gain, no pan and no effect is in a
//! recording. An **input** ([`input_def`]) says how loud they are on a track's
//! meter and sounds them at the track's level, straight to the device, so it
//! is heard with the transport stopped, when nothing of the track runs.

use serde_json::{Value, json};

use super::mixer::{METER_DECAY, METER_HOLD, control, lagged};

/// The most outputs an input is heard on: the first two.
#[must_use]
pub fn width(outputs: usize) -> usize {
    outputs.clamp(1, 2)
}

/// **The take**: the input `buses`, in order, as the channels of one file of
/// 32-bit floats at `path`. The path is part of the def, as `DiskOut` has it,
/// so a def is of one take.
#[must_use]
pub fn take_def(name: &str, buses: &[usize], path: &str) -> Value {
    let mut ugens: Vec<Value> = buses
        .iter()
        .map(|bus| json!({"kind": "In", "inputs": [{"const": *bus as f64}]}))
        .collect();
    let signals: Vec<Value> = (0..buses.len()).map(|k| json!({"ugen": k})).collect();
    ugens.push(json!({"kind": "DiskOut", "inputs": signals, "path": path, "format": "float"}));
    json!({ "name": name, "controls": [], "ugens": ugens })
}

/// The name of [`input_def`].
#[must_use]
pub fn input_name(inputs: usize, outputs: usize, meters: usize) -> String {
    format!("recorder.input.{inputs}x{}.{meters}", width(outputs))
}

/// **An input heard and metered**: `inputs` buses (`in0..`), onto a device of
/// `outputs` outputs, and `meters` channels of a track's meter.
///
/// `amp0` and `amp1` are the levels on the two outputs, zero while the input is
/// only metered; an input past the second goes on the outputs in turn, and a
/// single one on both. The meter is a run of buses laid out as a track's, and
/// the input's own, since the strip goes on writing the track's: a level per
/// channel from the bus `level` on, then a mark per channel, which waits. A
/// single input shows on every channel.
#[must_use]
pub fn input_def(inputs: usize, outputs: usize, meters: usize) -> Value {
    let inputs = inputs.max(1);
    let outs = width(outputs);
    let mut controls: Vec<Value> = (0..inputs)
        .map(|k| control(&format!("in{k}"), 0.0))
        .collect();
    let amps = controls.len();
    controls.extend((0..2).map(|k| lagged(&format!("amp{k}"), 0.0)));
    let level = controls.len();
    controls.push(control("level", 0.0));
    let mut ugens: Vec<Value> = (0..inputs)
        .map(|k| json!({"kind": "In", "inputs": [{"control": k}]}))
        .collect();
    let routes: Vec<(usize, usize)> = if inputs == 1 {
        (0..outs).map(|out| (0, out)).collect()
    } else {
        (0..inputs).map(|k| (k, k % outs)).collect()
    };
    for (k, out) in routes {
        let at = ugens.len();
        ugens.push(json!({"kind": "Mul", "inputs": [{"ugen": k}, {"control": amps + out}]}));
        ugens.push(json!({"kind": "Out", "inputs": [{"const": out as f64}, {"ugen": at}]}));
    }
    for channel in 0..meters {
        let read = channel.min(inputs - 1);
        for (bus, hold) in [(channel, 0.0), (meters + channel, METER_HOLD)] {
            let at = ugens.len();
            ugens.push(json!({"kind": "Meter", "inputs": [
                {"ugen": read}, {"const": METER_DECAY}, {"const": hold}]}));
            ugens.push(json!({"kind": "Add", "inputs": [
                {"control": level}, {"const": bus as f64}]}));
            ugens.push(json!({"kind": "OutCtl", "inputs": [
                {"ugen": at + 1}, {"ugen": at}]}));
        }
    }
    json!({ "name": input_name(inputs, outputs, meters), "controls": controls, "ugens": ugens })
}

/// **The levels an input is heard at** on a device's first two outputs, for a
/// track at `gain` and `pan` (`-1` to `1`): the strip's own law, an
/// equal-power pan of a single input and a balance of several, unity at the
/// centre.
#[must_use]
pub fn levels(inputs: usize, outputs: usize, gain: f64, pan: f64) -> (f64, f64) {
    let pan = pan.clamp(-1.0, 1.0);
    if width(outputs) == 1 {
        return (gain, 0.0);
    }
    if inputs == 1 {
        let at = (pan + 1.0) * std::f64::consts::FRAC_PI_4;
        return (gain * at.cos(), gain * at.sin());
    }
    (gain * (1.0 - pan).min(1.0), gain * (1.0 + pan).min(1.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_take_is_its_inputs_and_nothing_else() {
        let def = take_def("take", &[4, 2], "/tmp/a.wav");
        let ugens = def["ugens"].as_array().unwrap();
        assert_eq!(ugens.len(), 3);
        assert_eq!(ugens[0]["inputs"][0]["const"], 4.0);
        assert_eq!(ugens[2]["inputs"], json!([{"ugen": 0}, {"ugen": 1}]));
    }

    #[test]
    fn an_input_is_heard_by_the_strips_law() {
        let (l, r) = levels(1, 2, 1.0, 0.0);
        assert!((l - r).abs() < 1e-9 && (l * l + r * r - 1.0).abs() < 1e-9);
        assert_eq!(levels(2, 2, 0.5, 0.0), (0.5, 0.5));
        assert_eq!(levels(2, 2, 1.0, 1.0), (0.0, 1.0));
        assert_eq!(levels(2, 1, 0.5, 1.0), (0.5, 0.0));
    }
}
