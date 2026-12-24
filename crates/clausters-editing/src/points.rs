//! **A break-point curve as the props a host draws it with.**
//!
//! The smallest projection there is, and the shape all of them have: the
//! structure comes in as the flat quads the `bpf` widget speaks, whatever the
//! view is already holding comes in beside it, and what goes back is the props
//! -- the points, the value axis, and the time the curve spans.
//!
//! # Both axes only grow, and that is the whole of the rule
//!
//! A range recomputed on every redraw makes an edit rescale the picture, so
//! dragging one point visibly moves every other one. The value axis is
//! [`clausters_core::math::envshape::curve_axis`]'s -- the data's range with headroom
//! the first time, widened afterwards only where the data stopped fitting. The
//! time axis is the same rule with nothing to pad: the last point's time, and
//! never shorter than it has been.
//!
//! # What the caller still holds
//!
//! The axis and the span it settled on, which come back in the props and go in
//! again next time. They are **view state** -- what a window is looking at --
//! and view state belongs to whoever is looking, not to a projection.

use serde_json::{Map, Value, json};

use clausters_core::math::envshape::curve_axis;
use clausters_document::Opaque;
use clausters_document::points::Point;
use clausters_document::timebase::Axis as TimeAxis;

use crate::intake::Intake;

/// What the `bpf` widget sends and takes: flat `t v shape curve` quads.
pub const QUAD: usize = 4;

/// The value axis and the time span a curve is drawn against.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Axis {
    pub min: f64,
    pub max: f64,
    /// The time the curve spans: its last point, never shorter than `held`.
    pub duration: f64,
}

/// The axis `points` is drawn against, given the one the view already has.
///
/// `kept` is `None` for a curve being drawn for the first time; `held` is the
/// span in hand, `0.0` for the same case.
pub fn axis(points: &[f64], kept: Option<(f64, f64)>, held: f64) -> Axis {
    let mut values = Vec::with_capacity(points.len() / QUAD);
    let mut duration = held;
    for quad in points.as_chunks::<QUAD>().0 {
        duration = duration.max(quad[0]);
        values.push(quad[1]);
    }
    let (min, max) = curve_axis(&values, kept);
    Axis { min, max, duration }
}

/// The props a `bpf` is drawn with: the points, the axis they stand on, and
/// the time they span.
///
/// `duration` is written only when there is one -- a curve with a single point
/// at time zero spans nothing, and stating a zero duration would pin the widget
/// to an axis of no width rather than letting it keep the one it has.
pub fn props(points: &[f64], kept: Option<(f64, f64)>, held: f64) -> Map<String, Value> {
    let axis = axis(points, kept, held);
    let mut out = Map::new();
    out.insert("points".into(), json!(points));
    out.insert("min".into(), json!(axis.min));
    out.insert("max".into(), json!(axis.max));
    if axis.duration > 0.0 {
        out.insert("duration".into(), json!(axis.duration));
    }
    out
}

/// [`props`] as a JSON object, which is what the two doors carry.
pub fn props_json(points: &[f64], kept: Option<(f64, f64)>, held: f64) -> String {
    Value::Object(props(points, kept, held)).to_string()
}

/// **A break point as the wire carries it**: where it sits -- `at`, already in
/// the units the view counts -- what it says there, and the shape and the
/// curvature of the segment it starts, read off the point's `data`. A point
/// that says nothing about its segment is linear, which is what a curve drawn
/// somewhere that has no shapes means.
///
/// The one reading of a point's `data` every curve on screen goes through:
/// a curve editor's, a multitrack's automation and a roll's.
pub fn quad<T: TimeAxis>(at: f64, point: &Point<T>) -> [f64; QUAD] {
    let data = point.data.0.as_object();
    let read = |key: &str, default: f64| {
        data.and_then(|d| d.get(key))
            .and_then(Value::as_f64)
            .unwrap_or(default)
    };
    [at, point.value, read("shape", 1.0), read("curve", 0.0)]
}

/// **A break point out of the wire's numbers** -- the other direction of
/// [`quad`], with `at` already taken back to the curve's own time.
///
/// **What a shape is stays the client's.** The document carries a point's
/// `data` and never reads it, which is what keeps an undo from putting a bent
/// curve back straight; this only says where on the point it rides.
pub fn point<T: TimeAxis>(at: T, value: f64, shape: f64, curve: f64) -> Point<T> {
    Point {
        at,
        value,
        data: Opaque(json!({ "shape": shape as i64, "curve": curve })),
    }
}

/// Whether two curves say the same thing, as a widget that holds them as `f32`
/// hands them back: a report of an untouched curve is not an edit of it.
pub fn same<T: TimeAxis>(a: &[Point<T>], b: &[Point<T>]) -> bool {
    let close = |x: f64, y: f64| (x - y).abs() <= 1e-4 * x.abs().max(1.0);
    a.len() == b.len()
        && a.iter().zip(b).all(|(p, q)| {
            quad(p.at.number(), p)
                .iter()
                .zip(quad(q.at.number(), q))
                .all(|(x, y)| close(*x, y))
        })
}

/// The curve as the `points` vocabulary holds it, out of the flat `t v shape
/// curve` quads the widget and an `Env` both speak.
pub fn state(points: &[f64]) -> Vec<Point> {
    points
        .as_chunks::<QUAD>()
        .0
        .iter()
        .map(|q| point(q[0], q[1], q[2], q[3]))
        .collect()
}

/// The other direction: a curve as the flat quads, on its own time.
pub fn quads(points: &[Point]) -> Vec<f64> {
    points.iter().flat_map(|p| quad(p.at, p)).collect()
}

/// **The value range of the parameter a curve automates**, out of its target:
/// `{"port": name}`, of a strip or of a send, the strip's table's range for
/// that port (`clausters_core::graphs::mixer::ports`), `{"cc": n}` 0 to 127, `{"bend":
/// ...}` 2 semitones either way, `{"pressure": ...}`, `{"timbre": ...}`,
/// `{"control": name}` and anything else 0 to 1 -- and a `min`/`max` on the
/// target wins, either end alone.
///
/// **The document says what a curve automates and never reads it**, so the
/// range is a fact about the parameter and is stated where the parameter is.
/// This is the one reading of it: the roll's curves, the multitrack's and the
/// points editor's bounds all go through here.
pub fn range(target: &Value) -> (f64, f64) {
    let target = target.as_object();
    let has = |key: &str| target.is_some_and(|t| t.contains_key(key));
    let read = |key: &str| target.and_then(|t| t.get(key)).and_then(Value::as_f64);
    // a send is a strip of its own, with the same ports
    let on_strip = |t: &&serde_json::Map<String, Value>| {
        let owner = t.get("owner").and_then(Value::as_str).unwrap_or_default();
        owner.is_empty() || owner.starts_with("send/")
    };
    let strip = target
        .filter(on_strip)
        .and_then(|t| t.get("port"))
        .and_then(Value::as_str)
        .and_then(clausters_core::graphs::mixer::ports::strip_port);
    let (min, max) = if let Some(port) = strip {
        (port.min, port.max)
    } else if has("cc") {
        (0.0, 127.0)
    } else if has("bend") {
        (-2.0, 2.0)
    } else {
        (0.0, 1.0)
    };
    (read("min").unwrap_or(min), read("max").unwrap_or(max))
}

/// **What a gesture over a curve means.**
///
/// One tag and one verb: a `bpf` reports the whole curve, so the edit is the
/// curve it now is. An empty report is not an edit -- a widget that has drawn
/// nothing yet says nothing about the structure behind it, and writing an empty
/// curve over a full one is not what a hand that has not moved did.
pub fn intake(tag: &str, values: &[f64]) -> Intake {
    if tag != "points" || values.is_empty() {
        return Intake::nothing();
    }
    Intake::edit(
        json!({ "intent": "setpoints", "points": state(values) }),
        "draw the curve",
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A trailing partial quad is dropped rather than guessed at -- the rule
    /// every flat payload in this system follows.
    #[test]
    fn a_partial_quad_is_not_a_point() {
        let whole = axis(&[0.0, 1.0, 1.0, 0.0, 2.0, 3.0, 1.0, 0.0], None, 0.0);
        let ragged = axis(&[0.0, 1.0, 1.0, 0.0, 2.0, 3.0, 1.0], None, 0.0);
        assert_eq!(whole.duration, 2.0);
        assert_eq!(ragged.duration, 0.0, "the half point says nothing");
        let alone = axis(&[0.0, 1.0, 1.0, 0.0], None, 0.0);
        assert_eq!(
            (ragged.min, ragged.max),
            (alone.min, alone.max),
            "and its value is not read either"
        );
    }

    /// **Neither axis narrows.** A point dragged down and back up leaves the
    /// drawing where it was, and a curve shortened keeps the time it had.
    #[test]
    fn an_axis_in_hand_is_widened_and_never_narrowed() {
        let first = axis(&[0.0, 0.0, 1.0, 0.0, 4.0, 1.0, 1.0, 0.0], None, 0.0);
        let kept = Some((first.min, first.max));
        let smaller = axis(
            &[0.0, 0.0, 1.0, 0.0, 2.0, 0.5, 1.0, 0.0],
            kept,
            first.duration,
        );
        assert_eq!((smaller.min, smaller.max), (first.min, first.max));
        assert_eq!(smaller.duration, 4.0, "the span it has been is the span");

        let bigger = axis(
            &[0.0, 0.0, 1.0, 0.0, 9.0, 4.0, 1.0, 0.0],
            kept,
            first.duration,
        );
        assert!(bigger.max > first.max, "and it grows where the data left");
        assert_eq!(bigger.duration, 9.0);
    }

    /// **A parameter's range is read one way**: by what it automates, with a
    /// `min`/`max` on the target winning, either end alone.
    #[test]
    fn a_range_is_the_parameter_s() {
        assert_eq!(range(&json!({"cc": 74})), (0.0, 127.0));
        assert_eq!(range(&json!({"bend": true, "channel": 1})), (-2.0, 2.0));
        assert_eq!(range(&json!({"pressure": true})), (0.0, 1.0));
        assert_eq!(range(&json!({"port": 3})), (0.0, 1.0), "a level, unity");
        assert_eq!(
            range(&json!({"port": "pan"})),
            (-1.0, 1.0),
            "the strip's table"
        );
        assert_eq!(range(&json!({"port": "width"})), (0.0, 2.0));
        assert_eq!(range(&json!({"bend": true, "max": 12.0})), (-2.0, 12.0));
        assert_eq!(range(&json!({"min": -1.0, "max": 1.0})), (-1.0, 1.0));
        assert_eq!(range(&Value::Null), (0.0, 1.0));
    }

    /// A curve that spans nothing states no duration, rather than stating zero.
    #[test]
    fn a_curve_that_spans_nothing_says_nothing_about_time() {
        let flat = props(&[0.0, 0.5, 1.0, 0.0], None, 0.0);
        assert!(!flat.contains_key("duration"));
        assert!(flat.contains_key("min") && flat.contains_key("max"));

        let spanning = props(&[0.0, 0.5, 1.0, 0.0, 3.0, 0.5, 1.0, 0.0], None, 0.0);
        assert_eq!(spanning["duration"], json!(3.0));
    }
}
