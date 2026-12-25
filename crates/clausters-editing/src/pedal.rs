//! **The sustain pedal of what is played**: controller 64 over a channel, as
//! the length of its notes.
//!
//! Every other controller shapes a note while it sounds, so one that names no
//! control drives nothing on a synth ([`crate::note_curves`]). The pedal is
//! not a shape: it says when a note ends. Who carries that out is whoever
//! owns the note's end. A note that is a synth, or a slot of a graph, is
//! released by the lane that made it, so it is given the length the pedal
//! gives it here ([`ends`]); a note of a node -- a plugin -- is the node's,
//! which is sent the controller ([`messages`]) and holds its notes as it
//! holds a keyboard's.
//!
//! **What is written does not change**: a note keeps its length in the
//! sequence, and only what is played of it is longer.

use std::collections::{BTreeMap, HashMap};

use serde_json::{Value, json};

use clausters_core::events::event::render::{self, Arg, Type};
use clausters_core::events::event_lane::EventLaneMessage;
use clausters_core::math::envshape::SHAPE_HOLD;
use clausters_document::events::CurveKind;
use clausters_document::multitrack::nodes::value_at;
use clausters_document::{Opaque, Point, Second};

use crate::note_curves::curve_channel;
use crate::notes_playback::{Placed, Placement};

/// The value the pedal is down from, as MIDI has it.
const DOWN: f64 = 64.0;

/// Whether a curve's `target` is the pedal: controller 64, driving no control
/// by name.
pub fn is_pedal(target: &Value) -> bool {
    CurveKind::of(target) == CurveKind::Cc(64)
}

/// What a pedal says, `(second, value)`, in order.
type Said = Vec<(f64, f64)>;

/// **What the controller says and from when**: each point's value, and the
/// instant inside a segment where it goes from up to down or back.
fn changes(points: &[Point<Second>]) -> Said {
    let mut out = Vec::with_capacity(points.len());
    for (i, point) in points.iter().enumerate() {
        let at = point.at.get();
        out.push((at, point.value));
        let Some(next) = points.get(i + 1) else {
            continue;
        };
        let (mut before, mut after) = (at, next.at.get());
        let down = point.value >= DOWN;
        if down == (next.value >= DOWN) || after <= before {
            continue;
        }
        // The first instant on the other side, which the shape says: a held
        // segment's is its end, where the next point says it already.
        while after - before > 1e-7 {
            let middle = f64::midpoint(before, after);
            if middle <= before || middle >= after {
                break;
            }
            if (value_at(points, Second(middle)) >= DOWN) == down {
                before = middle;
            } else {
                after = middle;
            }
        }
        if after < next.at.get() {
            out.push((after, if down { DOWN - 1.0 } else { DOWN }));
        }
    }
    out
}

/// **A pedal seen through a window**, `from` to `to` on the axis its points
/// are on: up before it, as it stands where the window begins, and let go
/// where it ends -- a box's notes end with the box, under the pedal or not.
pub fn windowed(points: &[Point<Second>], from: f64, to: f64) -> Vec<Point<Second>> {
    let hold = |at: f64, value: f64| Point {
        at: Second(at),
        value,
        data: Opaque(json!({"shape": SHAPE_HOLD})),
    };
    let mut out = vec![hold(from, 0.0)];
    if points.is_empty() {
        return out;
    }
    out.push(hold(from, value_at(points, Second(from))));
    out.extend(
        changes(points)
            .into_iter()
            .filter(|(at, _)| *at > from && *at < to)
            .map(|(at, value)| hold(at, value)),
    );
    out.push(hold(to, 0.0));
    out
}

/// The channel a note is on, as a curve over a channel names it.
fn channel_of(event: &Placed) -> i64 {
    let channel = event.keys.get("channel").and_then(Value::as_f64);
    channel.unwrap_or(0.0) as i64
}

/// **The pedals of a placement**, by the notes each reaches.
struct Pedals<'a> {
    /// Of each sequence, its pedals in order: the channel, or every one, and
    /// what each says.
    of: HashMap<&'a str, Vec<(Option<i64>, Said)>>,
}

impl<'a> Pedals<'a> {
    fn new(placement: &'a Placement) -> Self {
        let mut of: HashMap<&str, Vec<_>> = HashMap::new();
        for curve in &placement.curves {
            if is_pedal(&curve.target) && !curve.points.is_empty() {
                of.entry(curve.scope.as_str())
                    .or_default()
                    .push((curve_channel(&curve.target), changes(&curve.points)));
            }
        }
        Self { of }
    }

    /// The pedal over `channel` of the sequence `scope`: the first that names
    /// the channel or none.
    fn over(&self, scope: &str, channel: i64) -> Option<&[(f64, f64)]> {
        self.of
            .get(scope)?
            .iter()
            .find(|(over, _)| over.is_none_or(|c| c == channel))
            .map(|(_, said)| said.as_slice())
    }
}

/// When a pedal that is down before `end` is let go, where it is still down
/// then: `None` when it holds nothing there, and `last` where it never is.
fn let_go(said: &[(f64, f64)], end: f64, last: f64) -> Option<f64> {
    // As it stands just before the note ends: one pressed at that very
    // instant is the next chord's.
    let next = said.partition_point(|(at, _)| *at < end);
    let standing = said[next.saturating_sub(1)].1;
    if standing < DOWN {
        return None;
    }
    let up = said[next..].iter().find(|(_, value)| *value < DOWN);
    Some(up.map_or(last, |(at, _)| *at).max(end))
}

/// **Where each event is released**, in seconds of the axis: a note its own
/// sequence's pedal holds, where the pedal is let go or its key is struck
/// again; every other, where it says. A pedal never let go holds to the last
/// thing the placement has. A note of a node is released where it says, since
/// the node holds it.
pub fn ends(placement: &Placement) -> Vec<f64> {
    let mut ends: Vec<f64> = placement.events.iter().map(|event| event.end).collect();
    let pedals = Pedals::new(placement);
    if pedals.of.is_empty() {
        return ends;
    }
    let last = pedals
        .of
        .values()
        .flatten()
        .filter_map(|(_, said)| Some(said.last()?.0))
        .chain(ends.iter().copied())
        .fold(0.0, f64::max);
    type Key<'a> = (&'a str, i64, i64);
    let key = |event: &'_ Placed| {
        let pitch = render::pitch_of(&event.keys).midinote(&render::scale_of(&event.keys));
        (channel_of(event), (pitch * 1e3).round() as i64)
    };
    let held = |event: &Placed| {
        Type::of(&event.keys) == Type::Note && pedals.of.contains_key(event.scope.as_str())
    };
    // When each key is struck, in order.
    let mut struck: HashMap<Key, Vec<f64>> = HashMap::new();
    for event in placement.events.iter().filter(|event| held(event)) {
        let (channel, pitch) = key(event);
        struck
            .entry((event.scope.as_str(), channel, pitch))
            .or_default()
            .push(event.start);
    }
    for starts in struck.values_mut() {
        starts.sort_by(f64::total_cmp);
    }
    for (event, end) in placement.events.iter().zip(&mut ends) {
        if !held(event) || render::node_note_of(&event.keys).is_some() {
            continue;
        }
        let (channel, pitch) = key(event);
        let Some(up) = pedals
            .over(&event.scope, channel)
            .and_then(|said| let_go(said, *end, last))
        else {
            continue;
        };
        let starts = &struck[&(event.scope.as_str(), channel, pitch)];
        let again = starts.get(starts.partition_point(|start| *start < *end));
        *end = again.map_or(up, |start| start.min(up));
    }
    ends
}

/// **The pedal as the nodes that hold their own notes are told it**: the
/// controller, to each node a note of the placement is on, at `rate` samples
/// a second.
///
/// It is said where it moves, and again as each note starts: a lane plays
/// from wherever it is located and around a loop, so a press or a release it
/// jumped over is made up by the next note. A press is said a sample late, so
/// that a note ending on it ends. Two sequences on one node and channel have
/// one pedal, down while either's is.
pub fn messages(placement: &Placement, rate: f64) -> Vec<EventLaneMessage> {
    let pedals = Pedals::new(placement);
    if pedals.of.is_empty() {
        return Vec::new();
    }
    let sample = |secs: f64| (secs.max(0.0) * rate).round() as u64;
    // Of each node's channel: the sequences on it, and where its notes start.
    type On<'a> = (BTreeMap<&'a str, &'a [(f64, f64)]>, Vec<u64>);
    let mut on: BTreeMap<(i32, i16), On> = BTreeMap::new();
    for event in &placement.events {
        let Some(note) = render::node_note_of(&event.keys) else {
            continue;
        };
        let (said, starts) = on.entry((note.node, note.channel)).or_default();
        starts.push(sample(event.start));
        if let Some(pedal) = pedals.over(&event.scope, channel_of(event)) {
            said.insert(event.scope.as_str(), pedal);
        }
    }
    let mut out = Vec::new();
    for ((node, channel), (said, starts)) in on {
        if said.is_empty() {
            continue;
        }
        // `(position, which sequence's, its value)`, and a note's start, which
        // is nobody's.
        let mut moves: Vec<(u64, Option<(usize, f64)>)> =
            starts.into_iter().map(|at| (at, None)).collect();
        for (i, said) in said.values().enumerate() {
            let mut was = said[0].1;
            moves.push((0, Some((i, was))));
            for &(at, value) in *said {
                let press = u64::from(value >= DOWN && was < DOWN);
                moves.push((sample(at) + press, Some((i, value))));
                was = value;
            }
        }
        moves.sort_by_key(|(at, _)| *at);
        let mut standing = vec![0.0; said.len()];
        let mut last = 0.0;
        for at in moves.chunk_by(|a, b| a.0 == b.0) {
            for (i, value) in at.iter().filter_map(|(_, moved)| *moved) {
                standing[i] = value;
            }
            let value = standing.iter().copied().fold(0.0, f64::max);
            if value == last && at.iter().all(|(_, moved)| moved.is_some()) {
                continue;
            }
            last = value;
            let event = json!({
                "kind": "controller", "controller": 64, "channel": channel,
                "value": (value / 127.0).clamp(0.0, 1.0),
            });
            out.push(EventLaneMessage {
                position: at[0].0,
                addr: "/node_event".into(),
                args: vec![Arg::Int(node), Arg::Str(event.to_string())],
            });
        }
    }
    out
}

#[cfg(test)]
mod tests;
