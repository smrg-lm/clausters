//! **A curve drawn as it is played, in as few points as say it**: values that
//! arrive one at a time, in the order of their instants, kept as the points
//! of straight segments that pass each of them within a tolerance.
//!
//! What a hand on a control writes comes a hundred values a second, and what
//! it says is a few lines. Simplifying it once it ended would draw one curve
//! while it is written and leave another, so it is done as the values come,
//! by **the intersection of cones** (the swinging door of process
//! historians): from the last point kept, each value passed leaves open the
//! slopes that pass it within its tolerance, and a value the open slopes do
//! not reach makes the one before it a point. A value costs the same however
//! long the curve is, nothing kept is moved again but the last point, and
//! what is drawn meanwhile is what is written at the end.

/// The least time between two values, in the unit of their instants: what a
/// value said at the instant of the one before it is moved by, so the later
/// one stands and the change is a step.
const STEP: f64 = 1e-6;

/// **The points of a curve whose values are still arriving.**
///
/// The points kept so far do not move; the last one, [`end`](Self::end),
/// follows the values until a slope from the point before it no longer
/// passes them all.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Simplifier {
    kept: Vec<(f64, f64)>,
    end: Option<(f64, f64)>,
    /// The slopes from the last point kept that pass every value since
    /// within its tolerance.
    open: (f64, f64),
}

impl Simplifier {
    /// Nothing said yet.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// **The curve is at `value` at the instant `at`**, and may be drawn
    /// anywhere `within` (its lowest and its highest) there. An instant not
    /// after the last one is a step at it.
    pub fn push(&mut self, at: f64, value: f64, within: (f64, f64)) {
        let Some(&from) = self.kept.last() else {
            self.kept.push((at, value));
            return;
        };
        let last = self.end.unwrap_or(from);
        let at = at.max(last.0 + STEP);
        let slope = |from: (f64, f64), to: f64| (to - from.1) / (at - from.0);
        let cone = |from| (slope(from, within.0), slope(from, within.1));
        let direct = slope(from, value);
        let passes = self.end.is_none() || (self.open.0 <= direct && direct <= self.open.1);
        self.open = match self.end {
            None => cone(from),
            Some(_) if passes => {
                let (lo, hi) = cone(from);
                (self.open.0.max(lo), self.open.1.min(hi))
            }
            Some(end) => {
                self.kept.push(end);
                cone(end)
            }
        };
        self.end = Some((at, value));
    }

    /// **The points that stand**, in order: the first value, and each one a
    /// segment had to end at.
    #[must_use]
    pub fn kept(&self) -> &[(f64, f64)] {
        &self.kept
    }

    /// **The last value**, the end of the segment being drawn; `None` until
    /// a second one arrived.
    #[must_use]
    pub fn end(&self) -> Option<(f64, f64)> {
        self.end
    }

    /// The last value said, whichever of the two it is in.
    #[must_use]
    pub fn last(&self) -> Option<(f64, f64)> {
        self.end.or_else(|| self.kept.last().copied())
    }

    /// Every point from the `n`th on, the end included.
    pub fn from(&self, n: usize) -> impl Iterator<Item = (f64, f64)> + '_ {
        let kept = self.kept.get(n..).unwrap_or_default();
        kept.iter().copied().chain(self.end)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn drawn(points: &[(f64, f64)], at: f64) -> f64 {
        let i = points
            .partition_point(|p| p.0 <= at)
            .clamp(1, points.len() - 1);
        let ((t0, a), (t1, b)) = (points[i - 1], points[i]);
        a + (b - a) * ((at - t0) / (t1 - t0)).clamp(0.0, 1.0)
    }

    fn traced(values: impl Iterator<Item = (f64, f64)>, tolerance: f64) -> Simplifier {
        let mut out = Simplifier::new();
        for (at, value) in values {
            out.push(at, value, (value - tolerance, value + tolerance));
        }
        out
    }

    /// **Every value is within its tolerance of the curve kept**, whatever
    /// the hand did, and at every moment of it: what is drawn while the
    /// values arrive passes the ones that came.
    #[test]
    fn every_value_is_passed_within_the_tolerance_at_any_moment() {
        let hand = |i: usize| {
            let t = i as f64 * 0.01;
            (
                t,
                (t * 1.7).sin() * (t * 0.3).cos() + 0.002 * (t * 91.0).sin(),
            )
        };
        let mut out = Simplifier::new();
        for n in 0..2_000 {
            let (t, v) = hand(n);
            out.push(t, v, (v - 0.01, v + 0.01));
            if n > 0 && n % 97 == 0 {
                let points: Vec<_> = out.from(0).collect();
                for i in 0..=n {
                    let (t, v) = hand(i);
                    assert!((drawn(&points, t) - v).abs() <= 0.01 + 1e-9, "at {t}");
                }
            }
        }
        assert!(out.kept().len() < 200, "{} points", out.kept().len());
    }

    /// **A line is two points and a hand held still adds none**, however
    /// long they last.
    #[test]
    fn a_line_and_a_still_hand_are_the_ends_of_one_segment() {
        let line = traced((0..10_000).map(|i| (i as f64, i as f64 * 0.5)), 0.01);
        assert_eq!(line.from(0).count(), 2);
        let mut still = line.clone();
        for i in 10_000..20_000 {
            still.push(i as f64, 4999.5, (4999.4, 4999.6));
        }
        assert_eq!(still.from(0).count(), 3);
    }

    /// **What stood does not move**: the points kept are the first ones of
    /// any later state, so a view told them once is told only what follows.
    #[test]
    fn points_kept_are_never_moved() {
        let mut out = Simplifier::new();
        let mut before: Vec<(f64, f64)> = Vec::new();
        for i in 0..500 {
            let v = ((i * 37) % 101) as f64 / 101.0;
            out.push(i as f64 * 0.02, v, (v - 0.05, v + 0.05));
            assert_eq!(out.kept()[..before.len()], before[..]);
            before = out.kept().to_vec();
        }
    }

    /// **Two values at one instant are a step**, the later one standing.
    #[test]
    fn a_value_at_the_same_instant_is_a_step() {
        let out = traced(
            [(1.0, 0.0), (2.0, 0.0), (2.0, 1.0), (3.0, 1.0)].into_iter(),
            0.01,
        );
        let points: Vec<_> = out.from(0).collect();
        assert!(drawn(&points, 1.99).abs() < 0.02);
        assert!((drawn(&points, 2.01) - 1.0).abs() < 0.02);
        assert_eq!(out.last(), Some((3.0, 1.0)));
    }
}
