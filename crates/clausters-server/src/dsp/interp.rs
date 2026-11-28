//! The four-point cubic every interpolating UGen reads between two values
//! with: scsynth's `cubicinterp`, the Catmull-Rom (Hermite, x-form) through
//! four values, at the precision each caller keeps -- `f32` as scsynth's,
//! `f64` where a delay line or a buffer read keeps its position in it.
//!
//! One kernel, so a delay, a buffer read, a noise, a grain and a chaotic
//! map draw the same curve through the same four values. A caller that
//! reads one curve many times (a map's period) keeps its
//! [`coefficients`] and asks [`at`] for each point.

use std::ops::{Add, Mul, Sub};

/// A precision the cubic is evaluated in: `f32` or `f64`.
pub(crate) trait Real:
    Copy + From<f32> + Add<Output = Self> + Sub<Output = Self> + Mul<Output = Self>
{
}

impl<T> Real for T where T: Copy + From<f32> + Add<Output = T> + Sub<Output = T> + Mul<Output = T> {}

/// The cubic through `y0`..`y3` as its four coefficients, lowest power
/// first: it runs from `y1` (at 0) to `y2` (at 1).
#[inline(always)]
pub(crate) fn coefficients<T: Real>(y0: T, y1: T, y2: T, y3: T) -> [T; 4] {
    let k = T::from;
    [
        y1,
        k(0.5) * (y2 - y0),
        y0 - k(2.5) * y1 + k(2.0) * y2 - k(0.5) * y3,
        k(0.5) * (y3 - y0) + k(1.5) * (y1 - y2),
    ]
}

/// The cubic of `coefficients` at `x`, by Horner's rule.
#[inline(always)]
pub(crate) fn at<T: Real>([c0, c1, c2, c3]: [T; 4], x: T) -> T {
    ((c3 * x + c2) * x + c1) * x + c0
}

/// The cubic through `y0`..`y3` at `x`, the fraction of the way from `y1` to
/// `y2`.
#[inline(always)]
pub(crate) fn cubic<T: Real>(x: T, y0: T, y1: T, y2: T, y3: T) -> T {
    at(coefficients(y0, y1, y2, y3), x)
}
