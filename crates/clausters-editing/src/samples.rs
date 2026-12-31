//! **What a gesture over a buffer's samples means.**
//!
//! The smallest of the ingestions and the only one whose inverse arrives with
//! the gesture: the `samples` vocabulary states the run a stroke *wrote* and
//! has no field for the run it replaced, so what the host sends beside it is
//! the inverse, and it is only knowable while the host still holds it.
//!
//! # What does not cross, and why the line is there
//!
//! The wire's own framing. A `draw` carries its run as a little-endian `f32`
//! blob, which is a `memoryview` in one client and an `ArrayBuffer` in the
//! other and cannot be either of those in a JSON request -- so a client decodes
//! the blob and this reads the numbers. That is the crate's standing rule
//! rather than an exception: it defines edits and does not encode them.

use serde_json::{Value, json};

use clausters_core::wire::osc::{OscMessage, OscType};

use crate::apply::Step;
use crate::intake::{Intake, number};

/// A reported field as a run of samples: an array as itself, a lone number as a
/// run of one, which is the difference between a `draw` and a `sample`.
fn run(value: &Value) -> Vec<f64> {
    match value {
        Value::Array(items) => items.iter().map(number).collect(),
        Value::Null => Vec::new(),
        other => vec![number(other)],
    }
}

/// **The words this domain answers for**, and the only place they are listed.
///
/// Two tags, one verb: a stroke and a single sample differ in how much they
/// carry and not in what they mean.
pub fn answers(tag: &str) -> bool {
    matches!(tag, "draw" | "sample")
}

/// **What a report over samples came to**: the write, and the run it replaced
/// when that run can undo it.
///
/// The label is here rather than at each caller for the reason every other
/// label in this crate is: a verb named two ways in two endpoints is the same
/// divergence as a verb applied two ways, only quieter.
#[derive(Debug, Clone, PartialEq)]
pub struct Write {
    /// Which channel of the samples the span belongs to.
    pub channel: u32,
    /// First frame of the span, in that channel.
    pub start: u64,
    /// The values the span now holds.
    pub values: Vec<f64>,
    /// The run it replaced, when that is an inverse the pile can apply.
    pub previous: Option<Vec<f64>>,
    /// What the undo stack shows for it.
    pub label: &'static str,
}

/// **The gesture as the write it is**, from the numbers rather than from a
/// payload.
///
/// The typed door, for a caller that is already holding the run: a host has
/// decoded the blob the wire carried, and turning it back into JSON so that
/// this crate could read it would be a conversion in each direction for a rule
/// fifteen lines long. [`intake`] is the same function with the JSON reading in
/// front of it, which is what a client needs.
///
/// `f64` and not `f32` because that is what a report's numbers are once they
/// have been read: the samples on the wire are `f32` and every value here comes
/// from one, so both conversions are exact and neither door has to know which
/// the other used.
///
/// Two rules, and both of them are *what is not an edit*:
///
/// - **A write of nothing is not one.** A stroke that covered no frame changed
///   no frame, and recording it would put an entry in the pile that undoes to
///   itself.
/// - **The inverse is stated only when it covers the same span.** An inverse
///   shorter or longer than the write it undoes would leave part of the edit
///   standing, and an entry the pile cannot invert is better recorded as one
///   than pretended.
pub fn write(
    tag: &str,
    channel: i64,
    start: i64,
    wrote: &[f64],
    previous: &[f64],
) -> Option<Write> {
    if !answers(tag) || wrote.is_empty() {
        return None;
    }
    Some(Write {
        channel: channel.max(0) as u32,
        start: start.max(0) as u64,
        values: wrote.to_vec(),
        previous: (previous.len() == wrote.len()).then(|| previous.to_vec()),
        label: "draw the samples",
    })
}

/// **Writes the straight ramp from `from` to `to`** -- each a frame and a
/// value -- into `run`, whose first frame is `start`; a frame of the ramp the
/// run does not cover is left out.
///
/// **What a stroke is between two of its points.** A pointer reports where
/// it is, not where it went, so a fast stroke arrives as a few widely spaced
/// positions; writing only those would leave the samples combed with holes,
/// and the ramp between each two is what makes the stroke a stroke. The
/// hand's stroke is drawn by it as the pointer moves, and a script's by
/// [`stroke`], so the two write the same samples for the same points.
pub fn ramp(run: &mut [f32], start: u64, from: (u64, f32), to: (u64, f32)) {
    let (lo, hi) = (from.0.min(to.0), from.0.max(to.0));
    // in frames, which a float cannot tell apart past 2^24 of them
    let span = to.0 as f64 - from.0 as f64;
    for frame in lo..=hi {
        let t = if span == 0.0 {
            1.0
        } else {
            ((frame as f64 - from.0 as f64) / span) as f32
        };
        if let Some(slot) = frame
            .checked_sub(start)
            .and_then(|i| usize::try_from(i).ok())
            .and_then(|i| run.get_mut(i))
        {
            *slot = from.1 + (to.1 - from.1) * t;
        }
    }
}

/// **The run a stroke drawn through `points` writes**, each a frame and a
/// value in the order they were drawn: its first frame, and a value for
/// every frame from the lowest point to the highest, the [`ramp`] between
/// each point and the next -- what a hand's stroke through the same points
/// writes. `None` for no point.
pub fn stroke(points: &[(u64, f32)]) -> Option<(u64, Vec<f32>)> {
    let lo = points.iter().map(|p| p.0).min()?;
    let hi = points.iter().map(|p| p.0).max()?;
    let mut run = vec![0.0; usize::try_from(hi - lo + 1).ok()?];
    ramp(&mut run, lo, points[0], points[0]);
    for pair in points.windows(2) {
        ramp(&mut run, lo, pair[0], pair[1]);
    }
    Some((lo, run))
}

/// The gesture as the write it is, with the run it replaced as its inverse --
/// [`write()`] behind the JSON reading a client's report arrives as.
pub fn intake(tag: &str, values: &[Value]) -> Intake {
    if !answers(tag) || values.len() < 4 {
        return Intake::nothing();
    }
    let (channel, start) = (number(&values[0]) as i64, number(&values[1]) as i64);
    let (wrote, previous) = (run(&values[2]), run(&values[3]));
    let Some(written) = write(tag, channel, start, &wrote, &previous) else {
        return Intake::nothing();
    };
    let payload = |values: &[f64]| json!({ "intent": "write", "channel": written.channel, "start": written.start, "values": values });
    let mut intake = Intake::edit(payload(&written.values), written.label);
    if let Some(previous) = &written.previous {
        intake.inverse = Some(payload(previous));
    }
    intake
}

/// **What a write does to the buffer the take is in**, as steps a runner
/// carries out.
///
/// A mono take is written with `/buffer_setRange`, whose positions are flat
/// samples; a take with more channels is written one channel at a time with
/// `/buffer_setRangeChannel`, whose positions are that channel's frames, so the
/// other channels are never read or written. The run is sent in chunks of at
/// most `chunk` values -- the endpoint's transport bound -- and the last one's
/// `/done` is awaited, so a caller that walks the steps learns of a refusal
/// (a run past the end of the buffer) rather than losing the write silently.
///
/// `payload` is the `write` intent a turn answered: `channel`, `start` and
/// `values`. A write of nothing is no steps.
pub fn write_steps(bufnum: i32, channels: u32, payload: &Value, chunk: usize) -> Vec<Step> {
    let values: Vec<f32> = run(payload.get("values").unwrap_or(&Value::Null))
        .into_iter()
        .map(|v| v as f32)
        .collect();
    if values.is_empty() {
        return Vec::new();
    }
    let channels = channels.max(1);
    let channel =
        (number(payload.get("channel").unwrap_or(&Value::Null)).max(0.0) as u32).min(channels - 1);
    let start = number(payload.get("start").unwrap_or(&Value::Null)).max(0.0) as usize;
    let addr = if channels == 1 {
        "/buffer_setRange"
    } else {
        "/buffer_setRangeChannel"
    };
    let chunk = chunk.max(1);
    let mut steps = Vec::new();
    for (i, part) in values.chunks(chunk).enumerate() {
        let blob = clausters_core::wire::osc::sample_blob(part);
        let mut args = vec![OscType::Int(bufnum)];
        if channels > 1 {
            args.push(OscType::Int(channel as i32));
        }
        args.push(OscType::Int((start + i * chunk) as i32));
        args.push(OscType::Blob(blob));
        steps.push(Step::Send(OscMessage {
            addr: addr.into(),
            args,
        }));
    }
    steps.push(Step::AwaitDone {
        command: addr.into(),
        index: Some(bufnum),
    });
    steps
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A stroke and a single sample are one verb said two ways.
    #[test]
    fn a_stroke_and_a_sample_are_the_same_write() {
        let stroke = intake(
            "draw",
            &[json!(0), json!(4), json!([0.5, 0.25]), json!([0.0, 0.0])],
        );
        assert_eq!(stroke.payloads.len(), 1);
        assert_eq!(stroke.payloads[0]["values"], json!([0.5, 0.25]));
        assert_eq!(stroke.inverse.as_ref().expect("inverse")["start"], json!(4));

        let one = intake("sample", &[json!(1), json!(9), json!(0.5), json!(-0.5)]);
        assert_eq!(one.payloads[0]["values"], json!([0.5]));
        assert_eq!(one.payloads[0]["channel"], json!(1));
    }

    /// A stroke is the ramp between each point and the next, over every
    /// frame from the lowest to the highest, a later stretch over an earlier
    /// one where it doubles back.
    #[test]
    fn a_stroke_ramps_between_its_points() {
        assert_eq!(stroke(&[]), None);
        assert_eq!(stroke(&[(5, 0.5)]), Some((5, vec![0.5])));
        let (start, run) = stroke(&[(2, 0.0), (6, 1.0), (4, 0.0)]).unwrap();
        assert_eq!(start, 2);
        assert_eq!(run, vec![0.0, 0.25, 0.0, 0.5, 1.0]);
        let (start, run) = stroke(&[(3, 1.0), (1, -1.0)]).unwrap();
        assert_eq!((start, run), (1, vec![-1.0, 0.0, 1.0]));
    }

    /// A stroke that wrote nothing is not an entry in the pile.
    #[test]
    fn a_write_of_nothing_is_not_an_edit() {
        let empty = intake("draw", &[json!(0), json!(0), json!([]), json!([])]);
        assert!(empty.payloads.is_empty());
        assert!(empty.refusal.is_none());
    }

    /// An inverse that does not cover the write is not stated at all.
    #[test]
    fn an_inverse_that_does_not_cover_the_write_is_not_stated() {
        let ragged = intake(
            "draw",
            &[json!(0), json!(0), json!([0.1, 0.2]), json!([0.0])],
        );
        assert_eq!(ragged.payloads.len(), 1);
        assert!(ragged.inverse.is_none());
    }

    /// **A mono take is written as flat samples, a stereo one a channel at a
    /// time**, chunked by the endpoint's bound and closed by the last chunk's
    /// `/done`.
    #[test]
    fn a_write_is_chunked_onto_the_right_command() {
        let payload =
            json!({"intent": "write", "channel": 1, "start": 4, "values": [0.5, 0.25, -1.0]});
        let addr = |step: &Step| match step {
            Step::Send(m) => m.addr.clone(),
            Step::AwaitDone { command, .. } => format!("await {command}"),
            Step::Sync(_) => "sync".into(),
            Step::Render(r) => format!("render {}", r.path),
            Step::Measure { peaks, .. } => format!("measure {peaks}"),
            Step::Replace { to, .. } => format!("replace {to}"),
            Step::Copy { to, .. } => format!("copy {to}"),
            Step::PutBack { path, .. } => format!("put back {path}"),
            Step::Store { path, .. } => format!("store {path}"),
            Step::Mark { path, .. } => format!("mark {path}"),
        };
        let mono = write_steps(7, 1, &payload, 2);
        assert_eq!(
            mono.iter().map(addr).collect::<Vec<_>>(),
            [
                "/buffer_setRange",
                "/buffer_setRange",
                "await /buffer_setRange"
            ]
        );
        let Step::Send(second) = &mono[1] else {
            panic!()
        };
        assert_eq!(
            second.args[1],
            OscType::Int(6),
            "the start advances by a chunk"
        );
        assert_eq!(
            second.args[2],
            OscType::Blob((-1.0f32).to_le_bytes().to_vec())
        );

        let stereo = write_steps(7, 2, &payload, 8);
        let Step::Send(only) = &stereo[0] else {
            panic!()
        };
        assert_eq!(only.addr, "/buffer_setRangeChannel");
        assert_eq!(
            &only.args[..3],
            &[OscType::Int(7), OscType::Int(1), OscType::Int(4)]
        );
        assert_eq!(
            stereo[1],
            Step::AwaitDone {
                command: "/buffer_setRangeChannel".into(),
                index: Some(7)
            }
        );
        assert!(write_steps(7, 1, &json!({"values": []}), 8).is_empty());
    }

    /// A tag no hand over samples makes is nothing, not a refusal.
    #[test]
    fn another_domain_s_tag_says_nothing() {
        assert_eq!(intake("points", &[json!(0.0)]), Intake::nothing());
    }
}
