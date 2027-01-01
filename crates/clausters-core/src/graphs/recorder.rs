//! **What records a device's inputs, and what lets them be heard.**
//!
//! Two defs, both over the hardware input buses, which come after the outputs.
//! A **take** ([`take_def`]) writes some of the inputs into one file, a
//! channel each, exactly as they arrive: no gain, no pan and no effect is in a
//! recording. An **input** ([`input_def`]) says how loud they are on a track's
//! meter and sounds them: into what the track is given, ahead of its effects,
//! or, for an editor with no track, on the device.

use serde_json::{Value, json};

use super::mixer::{METER_DECAY, METER_HOLD, control, lagged};
use crate::dsp::channel_matrix::ChannelMatrix;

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
    format!("recorder.input.{inputs}x{outputs}.{meters}")
}

/// **An input heard and metered**: `inputs` buses (`in0..`), onto `outputs`
/// buses from `out` on, a track's channels or a device's [`width`], and
/// `meters` channels of a track's meter.
///
/// It goes onto them as a track's takes do, by the standard downmix or the
/// implicit conversion ([`ChannelMatrix::downmix`]), at `amp`, zero while the
/// input is only metered. The meter is a run of buses laid out as a track's,
/// and the input's own, since the strip goes on writing the track's: a level
/// per channel from the bus `level` on, then a mark per channel, which waits.
/// A single input shows on every channel.
#[must_use]
pub fn input_def(inputs: usize, outputs: usize, meters: usize) -> Value {
    let inputs = inputs.max(1);
    let outputs = outputs.max(1);
    let mut controls: Vec<Value> = (0..inputs)
        .map(|k| control(&format!("in{k}"), 0.0))
        .collect();
    let amp = controls.len();
    controls.push(lagged("amp", 0.0));
    let level = controls.len();
    controls.push(control("level", 0.0));
    let out = controls.len();
    controls.push(control("out", 0.0));
    let mut ugens: Vec<Value> = (0..inputs)
        .map(|k| json!({"kind": "In", "inputs": [{"control": k}]}))
        .collect();
    let matrix = ChannelMatrix::downmix(inputs, outputs);
    for channel in 0..outputs {
        let from = (0..inputs).map(|k| (k, matrix.gain(channel, k)));
        for (k, gain) in from.filter(|(_, gain)| *gain != 0.0) {
            let at = ugens.len();
            ugens.push(json!({"kind": "Mul", "inputs": [{"ugen": k}, {"const": gain}]}));
            ugens.push(json!({"kind": "Mul", "inputs": [{"ugen": at}, {"control": amp}]}));
            ugens.push(json!({"kind": "Add", "inputs": [
                {"control": out}, {"const": channel as f64}]}));
            ugens.push(json!({"kind": "Out", "inputs": [{"ugen": at + 2}, {"ugen": at + 1}]}));
        }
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
}
