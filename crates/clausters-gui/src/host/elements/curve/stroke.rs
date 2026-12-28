//! **A span of a curve drawn by a hand**: a line across it, or freehand.
//!
//! The span between the press and the pointer is written over and the curve
//! outside it keeps every value it had ([`points::write_over`]), so what a
//! stroke changes is what it was drawn across. A freehand stroke is kept in as
//! few points as pass it within a pixel ([`Simplifier`]).
//!
//! What a stroke drew is a span and no point the owner has: a list stated under
//! it, or after the release and before the answer, has it drawn over again
//! ([`Strokes::over`]).

use clausters_core::math::envshape::SHAPE_LINEAR;
use clausters_core::math::simplify::Simplifier;

use crate::host::graphics::bpf::Axes;
use crate::host::structures::points::{self, BpfPoint};

/// How far from the pointer's path a freehand curve may pass, in pixels.
const TOLERANCE: f64 = 1.0;

/// One stroke.
#[derive(Debug, Clone, PartialEq)]
struct Stroke {
    /// Whether every step of the pointer is drawn, and not the line from the
    /// press to where it is.
    free: bool,
    /// Where the pointer went, in time and value, in the order of its times.
    path: Vec<(f64, f32)>,
    /// Where it was pressed, and where it last was.
    from: (f64, f32),
    last: (f64, f32),
}

/// **The strokes over a curve**: the one in the hand, and the ones let go of
/// that the owner has not answered yet.
#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct Strokes {
    held: Option<Held>,
    left: Vec<Stroke>,
}

#[derive(Debug, Clone, PartialEq)]
struct Held {
    stroke: Stroke,
    /// The curve under it, as it was pressed on.
    under: Vec<BpfPoint>,
}

fn at_pointer(ax: &Axes, at: (f64, f64)) -> (f64, f32) {
    (ax.placed(at.0).clamp(0.0, ax.dom), ax.value(at.1))
}

impl Stroke {
    /// The pointer goes to `to`: what it passed over on the way is as the way
    /// was, back over the stroke itself too.
    fn go(&mut self, to: (f64, f32)) {
        let from = self.last;
        self.last = to;
        if !self.free {
            let (a, b) = if to.0 < self.from.0 {
                (to, self.from)
            } else {
                (self.from, to)
            };
            self.path = vec![a, b];
            return;
        }
        let (a, b) = if to.0 < from.0 {
            (to, from)
        } else {
            (from, to)
        };
        let first = self.path.partition_point(|p| p.0 < a.0);
        let end = self.path.partition_point(|p| p.0 <= b.0).max(first);
        let step = if a.0 == b.0 { vec![to] } else { vec![a, b] };
        self.path.splice(first..end, step);
    }

    /// The points it draws, each value within a pixel of `ax`.
    fn points(&self, ax: Option<&Axes>) -> Vec<BpfPoint> {
        let point = |(time, value): (f64, f64)| BpfPoint {
            time,
            value: value as f32,
            shape: SHAPE_LINEAR,
            curve: 0.0,
        };
        let mut line = Simplifier::new();
        for &(time, value) in &self.path {
            let near = ax.map_or((f64::from(value), f64::from(value)), |ax| {
                let y = f64::from(ax.y(value));
                let (a, b) = (ax.value(y + TOLERANCE), ax.value(y - TOLERANCE));
                (f64::from(a.min(value)), f64::from(b.max(value)))
            });
            line.push(time, f64::from(value), near);
        }
        line.from(0).map(point).collect()
    }
}

impl Strokes {
    /// A stroke begins at `at` over `points`.
    pub(super) fn press(&mut self, points: &[BpfPoint], ax: &Axes, at: (f64, f64), free: bool) {
        let from = at_pointer(ax, at);
        self.held = Some(Held {
            stroke: Stroke {
                free,
                path: vec![from],
                from,
                last: from,
            },
            under: points.to_vec(),
        });
    }

    /// The stroke in the hand goes to `at`: the curve with it drawn.
    pub(super) fn drag(&mut self, ax: &Axes, at: (f64, f64)) -> Option<Vec<BpfPoint>> {
        let held = self.held.as_mut()?;
        held.stroke.go(at_pointer(ax, at));
        // kept as simplified, so what is drawn again later is what was seen
        Some(points::write_over(
            &held.under,
            &held.stroke.points(Some(ax)),
        ))
    }

    /// **The hand lets go**: whether it drew anything, and where it was pressed
    /// if it did not move.
    pub(super) fn release(&mut self, ax: &Axes) -> Released {
        let Some(mut held) = self.held.take() else {
            return Released::Nothing;
        };
        let (free, from) = (held.stroke.free, held.stroke.from);
        if held.stroke.path.len() < 2 {
            return if free {
                Released::Click(from)
            } else {
                Released::Nothing
            };
        }
        let drawn = held.stroke.points(Some(ax));
        held.stroke.path = drawn.iter().map(|p| (p.time, p.value)).collect();
        self.left.push(held.stroke);
        Released::Drew
    }

    /// **`points`, just stated by the owner, with what the hand drew over
    /// them.**
    pub(super) fn over(&mut self, mut points: Vec<BpfPoint>) -> Vec<BpfPoint> {
        for stroke in &self.left {
            points = points::write_over(&points, &stroke.points(None));
        }
        let Some(held) = &mut self.held else {
            return points;
        };
        held.under = points;
        if held.stroke.path.len() < 2 {
            return held.under.clone();
        }
        points::write_over(&held.under, &held.stroke.points(None))
    }

    /// Whether a stroke is in the hand.
    pub(super) fn is_held(&self) -> bool {
        self.held.is_some()
    }

    /// The owner answered what it was told.
    pub(super) fn answered(&mut self) {
        self.left.clear();
    }
}

/// What a stroke let go of was.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Released {
    /// It drew a span.
    Drew,
    /// The pencil pressed and lifted at a time and a value.
    Click((f64, f32)),
    /// No edit.
    Nothing,
}
