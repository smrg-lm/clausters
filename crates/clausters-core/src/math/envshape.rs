//! Envelope segment shapes: the interpolation curves of a breakpoint envelope.
//!
//! One segment of a breakpoint envelope runs from a start level `a` to a
//! target `b` over a duration, following one of the SuperCollider shape
//! curves; [`shape_value`] evaluates that interpolation at a normalized
//! position. It is the single source of truth for the segment math: the
//! server's `EnvGen` UGen plays envelopes through it and a client drawing or
//! editing an envelope (the GUI's breakpoint editor) evaluates the very same
//! function -- what the editor draws is what the server plays, by construction.
//!
//! Allocation-free, so the audio thread calls it directly.

/// SuperCollider envelope shape numbers, the wire form a segment's `shape`
/// input carries. `CURVE` (the custom-curvature shape) is the only one that
/// reads the segment's `curve` value.
pub const SHAPE_STEP: i32 = 0;
pub const SHAPE_LINEAR: i32 = 1;
pub const SHAPE_EXPONENTIAL: i32 = 2;
pub const SHAPE_SINE: i32 = 3;
pub const SHAPE_WELCH: i32 = 4;
pub const SHAPE_CURVE: i32 = 5;
pub const SHAPE_SQUARED: i32 = 6;
pub const SHAPE_CUBED: i32 = 7;
pub const SHAPE_HOLD: i32 = 8;

/// **A shape number's name**, as a client spells it when it writes an
/// envelope (`"lin"`, `"exp"`, `"sin"` ...): what a view shows a reader for a
/// segment. The custom-curvature shape is `"curve"`, whose value is the
/// segment's own; a number no shape has is `"?"`.
pub fn shape_name(shape: i32) -> &'static str {
    match shape {
        SHAPE_STEP => "step",
        SHAPE_LINEAR => "lin",
        SHAPE_EXPONENTIAL => "exp",
        SHAPE_SINE => "sin",
        SHAPE_WELCH => "wel",
        SHAPE_CURVE => "curve",
        SHAPE_SQUARED => "sqr",
        SHAPE_CUBED => "cub",
        SHAPE_HOLD => "hold",
        _ => "?",
    }
}

/// **The shapes a reader chooses among for a segment**, in the order a list
/// offers them: every one but the custom curvature, which a hand bends.
pub const CHOICES: [i32; 8] = [
    SHAPE_LINEAR,
    SHAPE_EXPONENTIAL,
    SHAPE_SINE,
    SHAPE_WELCH,
    SHAPE_SQUARED,
    SHAPE_CUBED,
    SHAPE_HOLD,
    SHAPE_STEP,
];

/// **What a menu or a list of an application calls a shape**, where
/// [`shape_name`] is what a program writes.
pub const fn shape_title(shape: i32) -> &'static str {
    match shape {
        SHAPE_STEP => "Step",
        SHAPE_LINEAR => "Linear",
        SHAPE_EXPONENTIAL => "Exponential",
        SHAPE_SINE => "S-curve",
        SHAPE_WELCH => "Equal power",
        SHAPE_CURVE => "Bent",
        SHAPE_SQUARED => "Squared",
        SHAPE_CUBED => "Cubed",
        SHAPE_HOLD => "Hold",
        _ => "?",
    }
}

/// **Whether a shape means anything between two levels**: an exponential goes
/// by ratios, which a zero or a change of sign has none of, and a squared one
/// by square roots, which a negative level has none of.
pub fn shape_fits(shape: i32, a: f32, b: f32) -> bool {
    match shape {
        SHAPE_EXPONENTIAL => a * b > 0.0,
        SHAPE_SQUARED => a >= 0.0 && b >= 0.0,
        _ => true,
    }
}

/// The steepest curvature [`bend_like`] answers: past it a segment is a step
/// to the eye and to the ear.
const STEEPEST: f32 = 32.0;

/// **The curvature nearest to a shape**: the one at which the
/// custom-curvature shape is where `shape` is half way from `a` to `b`. What a
/// segment starts from when a hand bends it, so it does not jump first. The
/// step and the hold have no such half way, and answer a straight line.
pub fn bend_like(shape: i32, c: f32, a: f32, b: f32) -> f32 {
    match shape {
        SHAPE_CURVE => c,
        SHAPE_STEP | SHAPE_HOLD | SHAPE_LINEAR | SHAPE_SINE => 0.0,
        _ if a == b => 0.0,
        _ => {
            let half = (shape_value(shape, c, a, b, 0.5) - a) / (b - a);
            // half way, a curvature of `c` is at 1 / (1 + e^(c/2))
            if half > 0.0 && half < 1.0 {
                (2.0 * (1.0 / half - 1.0).ln()).clamp(-STEEPEST, STEEPEST)
            } else {
                0.0
            }
        }
    }
}

/// SuperCollider envelope shape number, `t` in `[0, 1)` the position within the
/// segment, `a` the start level, `b` the target, `c` the curve value (only used
/// by the custom-curvature shape). Returns the interpolated level.
///
/// The endpoints hold: every shape yields `a` at `t == 0` and tends to `b` as
/// `t -> 1`; the exact target is committed by the caller when the segment
/// completes, so `t` never actually reaches 1.
///
/// [`Segment::new`] then [`Segment::at`]: a caller reading one segment at
/// many positions -- `EnvGen`, every sample of a segment -- prepares it once
/// and gets the same value.
#[inline]
pub fn shape_value(shape: i32, c: f32, a: f32, b: f32, t: f32) -> f32 {
    Segment::new(shape, c, a, b).at(t)
}

/// One envelope segment with everything that does not depend on the position
/// worked out: the exponential and bent shapes' powers, the cubed shape's
/// roots. What is left for [`Segment::at`] is the per-sample half, which is
/// what keeps an envelope from paying a logarithm and an exponential on every
/// sample of a segment whose levels have not moved.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Segment {
    form: Form,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Form {
    Step { b: f32 },
    Hold { a: f32 },
    Linear { a: f32, b: f32 },
    Warp(crate::math::warp::Write),
    Sine { a: f32, b: f32 },
    WelchRise { a: f32, b: f32 },
    WelchFall { a: f32, b: f32 },
    Squared { ra: f32, rb: f32 },
    Cubed { ra: f32, rb: f32 },
}

impl Segment {
    /// The segment from `a` to `b` in shape `shape` (curvature `c`, read by
    /// the custom-curvature shape only).
    #[inline]
    pub fn new(shape: i32, c: f32, a: f32, b: f32) -> Segment {
        let form = match shape {
            // Step: jump to the target immediately and hold it for the duration.
            SHAPE_STEP => Form::Step { b },
            // Hold: stay at the start level; the jump to the target happens
            // when the segment completes.
            SHAPE_HOLD => Form::Hold { a },
            // Exponential: equal ratios, which is exactly the map `warp` writes
            // between two levels -- including the rule for the levels that
            // have no ratio (a zero endpoint, a sign change). That rule is the
            // server's `XLine`'s too, so it is read from one place rather than
            // restated.
            SHAPE_EXPONENTIAL => Form::Warp(crate::math::warp::Write::exp(a, b)),
            // Sine: equal-power ease in/out (half a cosine).
            SHAPE_SINE => Form::Sine { a, b },
            // Welch: a quarter sine, concave for a rise and convex for a fall.
            SHAPE_WELCH if b >= a => Form::WelchRise { a, b },
            SHAPE_WELCH => Form::WelchFall { a, b },
            // Custom curvature: `c` bends the segment (0 == linear, positive
            // builds slowly then fast, negative the reverse).
            SHAPE_CURVE => Form::Warp(crate::math::warp::Write::curve(a, b, c)),
            // Squared / cubed: interpolate the square/cube root linearly, then
            // raise back. Squared clamps to non-negative levels (its root is
            // real only there); cubed uses the sign-preserving real cube root.
            SHAPE_SQUARED => Form::Squared {
                ra: a.max(0.0).sqrt(),
                rb: b.max(0.0).sqrt(),
            },
            SHAPE_CUBED => Form::Cubed {
                ra: a.cbrt(),
                rb: b.cbrt(),
            },
            // Linear (1) and any unknown shape.
            _ => Form::Linear { a, b },
        };
        Segment { form }
    }

    /// The level at position `t` in `[0, 1)`.
    #[inline]
    pub fn at(self, t: f32) -> f32 {
        use core::f32::consts::{FRAC_PI_2, PI};
        match self.form {
            Form::Step { b } => b,
            Form::Hold { a } => a,
            Form::Linear { a, b } => a + t * (b - a),
            Form::Warp(write) => write.at(t),
            Form::Sine { a, b } => a + (b - a) * (1.0 - (PI * t).cos()) * 0.5,
            Form::WelchRise { a, b } => a + (b - a) * (FRAC_PI_2 * t).sin(),
            Form::WelchFall { a, b } => b + (a - b) * (FRAC_PI_2 * (1.0 - t)).sin(),
            Form::Squared { ra, rb } => {
                let s = ra + t * (rb - ra);
                s * s
            }
            Form::Cubed { ra, rb } => {
                let s = ra + t * (rb - ra);
                s * s * s
            }
        }
    }
}

/// The value axis a break-point curve is **drawn** against: the break-points'
/// own range with a tenth of headroom, and a flat curve still gets a band to be
/// dragged in.
///
/// It is the fresh answer, and on its own it is right exactly once -- see
/// [`curve_axis`], which is what a view actually asks.
pub fn curve_range(values: &[f64]) -> (f64, f64) {
    let mut lo = f64::INFINITY;
    let mut hi = f64::NEG_INFINITY;
    for &v in values {
        lo = lo.min(v);
        hi = hi.max(v);
    }
    if !lo.is_finite() || !hi.is_finite() {
        lo = 0.0;
        hi = 0.0;
    }
    let mut pad = (hi - lo) * 0.1;
    if pad == 0.0 {
        pad = hi.abs() * 0.1;
    }
    if pad == 0.0 {
        pad = 1.0;
    }
    (lo - pad, hi + pad)
}

/// The axis a view keeps for one curve: [`curve_range`] the first time, and
/// afterwards the axis it was **already** drawn against, widened only where the
/// data stopped fitting inside it.
///
/// Recomputing the range on every redraw is what makes an edit rescale the
/// picture -- drag one point and every other one visibly moves -- so the axis is
/// remembered per curve and only ever **grows**: never narrowed, so a point
/// dragged down and back up leaves the drawing where it was.
///
/// **One side at a time.** Only the end that stopped holding the data moves;
/// taking the union of the two padded ranges would drop the floor as well
/// whenever the ceiling grew, which is the same jump one step removed.
///
/// `kept` is the axis in hand, or `None` for a curve being drawn for the first
/// time. The same rule serves the time axis of a standalone editor and the
/// value axis of a clip's curve body, which is why it lives here rather than in
/// any one view: a rule with two implementations is how one curve comes to be
/// drawn two ways.
pub fn curve_axis(values: &[f64], kept: Option<(f64, f64)>) -> (f64, f64) {
    let (mut lo, mut hi) = curve_range(values);
    if let Some((klo, khi)) = kept {
        let mut min = f64::INFINITY;
        let mut max = f64::NEG_INFINITY;
        for &v in values {
            min = min.min(v);
            max = max.max(v);
        }
        if !min.is_finite() {
            min = 0.0;
            max = 0.0;
        }
        if min >= klo {
            lo = klo;
        }
        if max <= khi {
            hi = khi;
        }
    }
    (lo, hi)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// **The shapes offered are every one but the bent**, each under a title of
    /// its own, and the ones that need a ratio or a root are told from the rest.
    #[test]
    fn the_shapes_offered_have_a_title_and_a_place() {
        let mut titles: Vec<&str> = CHOICES.iter().map(|s| shape_title(*s)).collect();
        titles.sort_unstable();
        titles.dedup();
        assert_eq!(titles.len(), SHAPES.len() - 1);
        assert!(!CHOICES.contains(&SHAPE_CURVE) && !titles.contains(&"?"));
        assert!(shape_fits(SHAPE_EXPONENTIAL, 0.1, 1.0));
        assert!(!shape_fits(SHAPE_EXPONENTIAL, 0.0, 1.0));
        assert!(!shape_fits(SHAPE_EXPONENTIAL, -1.0, 1.0));
        assert!(!shape_fits(SHAPE_SQUARED, -0.5, 0.5));
        assert!(shape_fits(SHAPE_CUBED, -0.5, 0.5));
    }

    const SHAPES: [i32; 9] = [
        SHAPE_STEP,
        SHAPE_LINEAR,
        SHAPE_EXPONENTIAL,
        SHAPE_SINE,
        SHAPE_WELCH,
        SHAPE_CURVE,
        SHAPE_SQUARED,
        SHAPE_CUBED,
        SHAPE_HOLD,
    ];

    /// A segment bent from a shape is half way where the shape was, rising
    /// and falling, so a hand that bends it finds it where it stood.
    #[test]
    fn a_bend_starts_where_its_shape_is() {
        for (a, b) in [(0.0, 1.0), (1.0, 0.0), (0.2, 0.7)] {
            for shape in [
                SHAPE_LINEAR,
                SHAPE_SINE,
                SHAPE_WELCH,
                SHAPE_SQUARED,
                SHAPE_CUBED,
            ] {
                let c = bend_like(shape, 0.0, a, b);
                let (was, bent) = (
                    shape_value(shape, 0.0, a, b, 0.5),
                    shape_value(SHAPE_CURVE, c, a, b, 0.5),
                );
                assert!((was - bent).abs() < 1e-3, "{shape} {a}..{b}: {was} {bent}");
            }
        }
        assert_eq!(bend_like(SHAPE_CURVE, 3.0, 0.0, 1.0), 3.0);
        assert_eq!(bend_like(SHAPE_HOLD, 0.0, 0.0, 1.0), 0.0);
    }

    #[test]
    fn endpoints_hold_for_every_shape() {
        for shape in SHAPES {
            // Step is the one exception at t == 0: it jumps to `b` at once.
            if shape != SHAPE_STEP {
                let start = shape_value(shape, 2.0, 0.25, 0.75, 0.0);
                assert!(
                    (start - 0.25).abs() < 1e-5,
                    "shape {shape} must start at `a`, got {start}"
                );
            }
            // Step jumps to `b` at once and hold stays at `a`; the others tend
            // to `b` as t -> 1.
            if shape != SHAPE_STEP && shape != SHAPE_HOLD {
                let end = shape_value(shape, 2.0, 0.25, 0.75, 0.9999);
                assert!(
                    (end - 0.75).abs() < 1e-2,
                    "shape {shape} must tend to `b`, got {end}"
                );
            }
        }
    }

    #[test]
    fn step_and_hold_are_the_two_constants() {
        assert_eq!(shape_value(SHAPE_STEP, 0.0, 0.2, 0.8, 0.5), 0.8);
        assert_eq!(shape_value(SHAPE_HOLD, 0.0, 0.2, 0.8, 0.5), 0.2);
    }

    #[test]
    fn linear_is_the_default_for_unknown_shapes() {
        assert_eq!(shape_value(SHAPE_LINEAR, 0.0, 0.0, 1.0, 0.25), 0.25);
        assert_eq!(shape_value(42, 0.0, 0.0, 1.0, 0.25), 0.25);
    }

    #[test]
    fn exponential_is_geometric_and_survives_zero_or_sign_change() {
        // 1 -> 4: the midpoint of a geometric run is 2.
        let mid = shape_value(SHAPE_EXPONENTIAL, 0.0, 1.0, 4.0, 0.5);
        assert!((mid - 2.0).abs() < 1e-5);
        // A zero endpoint is nudged rather than NaN.
        assert!(shape_value(SHAPE_EXPONENTIAL, 0.0, 0.0, 1.0, 0.5).is_finite());
        // A sign change falls back to linear.
        assert_eq!(shape_value(SHAPE_EXPONENTIAL, 0.0, -1.0, 1.0, 0.5), 0.0);
    }

    #[test]
    fn curve_zero_is_linear_and_the_sign_picks_the_bend() {
        assert_eq!(shape_value(SHAPE_CURVE, 0.0, 0.0, 1.0, 0.5), 0.5);
        // Positive curvature builds slowly then fast; negative the reverse.
        assert!(shape_value(SHAPE_CURVE, 4.0, 0.0, 1.0, 0.5) < 0.5);
        assert!(shape_value(SHAPE_CURVE, -4.0, 0.0, 1.0, 0.5) > 0.5);
    }

    #[test]
    fn welch_bends_by_direction_and_squared_clamps_negative() {
        // A rise is concave (above linear); a fall mirrors it.
        assert!(shape_value(SHAPE_WELCH, 0.0, 0.0, 1.0, 0.5) > 0.5);
        assert!(shape_value(SHAPE_WELCH, 0.0, 1.0, 0.0, 0.5) > 0.5);
        // Squared roots only non-negative levels.
        assert_eq!(shape_value(SHAPE_SQUARED, 0.0, -1.0, 1.0, 0.0), 0.0);
        // Cubed keeps the sign through the real cube root.
        let mid = shape_value(SHAPE_CUBED, 0.0, -1.0, 1.0, 0.5);
        assert!(mid.abs() < 1e-6);
    }

    #[test]
    fn a_curves_axis_is_its_range_with_a_tenth_of_headroom() {
        let (lo, hi) = curve_range(&[200.0, 4000.0, 800.0]);
        assert!((lo - (200.0 - 380.0)).abs() < 1e-9);
        assert!((hi - (4000.0 + 380.0)).abs() < 1e-9);
    }

    #[test]
    fn a_flat_curve_still_gets_a_band_to_be_dragged_in() {
        let (lo, hi) = curve_range(&[0.5, 0.5]);
        assert!(hi > lo);
        // And one flat at zero, where a proportional pad would be no pad.
        let (lo, hi) = curve_range(&[0.0, 0.0]);
        assert_eq!((lo, hi), (-1.0, 1.0));
        // No points at all is the same question with no answer in the data.
        let (lo, hi) = curve_range(&[]);
        assert_eq!((lo, hi), (-1.0, 1.0));
    }

    #[test]
    fn a_kept_axis_is_held_while_the_data_fits_inside_it() {
        let kept = curve_axis(&[0.0, 1.0], None);
        // Dragging a point down and back up must not move the drawing.
        assert_eq!(curve_axis(&[0.0, 0.5], Some(kept)), kept);
        assert_eq!(curve_axis(&[0.0, 1.0], Some(kept)), kept);
    }

    #[test]
    fn only_the_end_that_stopped_holding_the_data_moves() {
        let kept = curve_axis(&[0.0, 1.0], None);
        let (lo, hi) = curve_axis(&[0.0, 4.0], Some(kept));
        assert_eq!(lo, kept.0, "the floor still holds the data, so it stays");
        assert!(hi > kept.1, "the ceiling stopped holding it, so it grows");
    }
}
