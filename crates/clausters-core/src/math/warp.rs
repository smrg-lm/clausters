//! Range mapping: SuperCollider's warp family (`linlin`, `linexp`, `explin`,
//! `expexp`, `lincurve`, `curvelin`, `range`, `exprange`), and the exponential
//! endpoint rule the envelope shapes share with it.
//!
//! **Every named function is one pair, and nothing here computes a curve
//! twice.** A map reads a position out of an input range and writes it into an
//! output range, and each half comes in the same three flavours -- linear,
//! exponential (equal ratios) and curved (a bend of `curve`) -- so the eight
//! public names are compositions of six primitives:
//!
//! | | read | write |
//! |---|---|---|
//! | linear | [`lin_unit`] | [`lin_value`] |
//! | exponential | [`exp_unit`] | [`exp_value`] |
//! | curved | [`curve_unit`] | [`curve_value`] |
//!
//! `linlin` is read-linear/write-linear, `linexp` read-linear/write-exponential,
//! and so on; [`range`] and [`exprange`] are the two linear reads over a
//! **bipolar** input, which is the source range a bare value cannot declare for
//! itself the way a UGen's `signalRange` does.
//!
//! Following the same trio as [`crate::math::builtins`], each op is also (a) a
//! `#[repr(u32)]` enum so the C ABI can pass one by integer, (b) a scalar
//! [`apply_map`] and (c) a broadcasting [`map_slice`] that writes into a
//! caller-provided output -- so a client maps a whole sequence in one crossing.
//!
//! # Zero has no ratio, and that rule lives here
//!
//! An exponential map is a ratio, so an endpoint at zero (or a pair straddling
//! it) has no map at all: SuperCollider's own answer is `NaN`, or an envelope
//! the author was supposed to know not to write. This crate answers instead --
//! an endpoint within [`EXP_EPSILON`] of zero becomes that epsilon with the
//! sign it had, and a sign change falls back to the linear map -- and
//! [`exp_ends`] is the **one** place that rule is written. `EnvGen`'s
//! exponential segment ([`crate::math::envshape`]), the server's `XLine` and every
//! exponential map here read it from there; before this module they were three
//! copies of it, which is how the same curve comes to behave differently in
//! three places.
//!
//! # Precision
//!
//! Everything is `f32`, the precision the server computes in, so a value a
//! client maps off the RT path and the same map on the audio thread agree.
//! Against **sclang** the formulas are reproduced shape for shape, but sclang
//! evaluates them in `f64` and with its own left-to-right association, so the
//! agreement is a documented tolerance rather than bit equality -- the same
//! standard the Faust equivalence is held to.

/// **The law a control's travel follows** (the `warp` prop).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Warp {
    /// The bend of `curve`, linear at zero. The default.
    #[default]
    Curve,
    /// `"exp"`: equal travel is an equal **ratio**, what a frequency or a
    /// time wants, through the core's `exp_unit`/`exp_value` pair. It holds
    /// only over a positive range: one that touches zero has no ratios.
    Ratios,
    /// `"fader"`: a gain, travelled by a mixing fader's law
    /// ([`crate::math::fader`]) and **read and typed in decibels**.
    /// It holds over a range from silence, zero, up to a gain.
    Fader,
}

impl Warp {
    /// The law a `warp` prop names; any other name is the plain travel.
    pub fn from_name(name: &str) -> Warp {
        match name {
            "exp" => Warp::Ratios,
            "fader" => Warp::Fader,
            _ => Warp::Curve,
        }
    }

    /// **The law as `lo..hi` has it**: ratios over a positive range, a
    /// fader's from zero up, and the plain travel for a range with neither.
    pub fn over(self, lo: f32, hi: f32) -> Warp {
        match self {
            Warp::Ratios if lo > 0.0 && hi > 0.0 => Warp::Ratios,
            Warp::Fader if lo == 0.0 && hi > 0.0 => Warp::Fader,
            _ => Warp::Curve,
        }
    }

    /// Where `value` stands in `lo..hi`, from 0 to 1: a control's handle and
    /// a curve's point alike. `curve` bends the plain travel.
    pub fn unit(self, value: f32, lo: f32, hi: f32, curve: f32) -> f32 {
        match self.over(lo, hi) {
            Warp::Ratios => exp_unit(value, lo, hi),
            Warp::Fader => super::fader::fader_unit(value, hi),
            Warp::Curve => curve_unit(value, lo, hi, curve),
        }
        .clamp(0.0, 1.0)
    }

    /// The value at `t` of the way along `lo..hi`, the inverse of
    /// [`unit`](Self::unit).
    pub fn value(self, t: f32, lo: f32, hi: f32, curve: f32) -> f32 {
        let t = t.clamp(0.0, 1.0);
        match self.over(lo, hi) {
            Warp::Ratios => exp_value(t, lo, hi),
            Warp::Fader => super::fader::fader_value(t, hi),
            Warp::Curve => curve_value(t, lo, hi, curve),
        }
    }
}

/// Below this magnitude an endpoint counts as zero for an exponential map.
pub const EXP_EPSILON: f32 = 1e-5;

/// An exponential endpoint: a level within [`EXP_EPSILON`] of zero becomes that
/// epsilon, keeping the sign it had -- `copysign` on a zero keeps *its* sign, so
/// a ramp from `-0.0` still goes the way its target says.
#[inline]
pub fn exp_endpoint(v: f32) -> f32 {
    if v.abs() < EXP_EPSILON {
        EXP_EPSILON.copysign(v)
    } else {
        v
    }
}

/// The two endpoints an exponential map between `a` and `b` actually runs
/// between, or `None` when there is no such map -- the endpoints straddle zero,
/// where a ratio does not exist and the caller falls back to a linear step.
///
/// The single source of this rule; see the module docs for why it is not
/// sclang's.
#[inline]
pub fn exp_ends(a: f32, b: f32) -> Option<(f32, f32)> {
    let (a, b) = (exp_endpoint(a), exp_endpoint(b));
    (a.signum() == b.signum()).then_some((a, b))
}

/// What an out-of-range input is trimmed to before it is mapped -- sclang's
/// `prune`, whose default is [`Clip::MinMax`].
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Clip {
    /// Trim to both ends.
    #[default]
    MinMax = 0,
    /// Trim to the low end only.
    Min = 1,
    /// Trim to the high end only.
    Max = 2,
    /// Map whatever arrives, extrapolating past both ends.
    None = 3,
}

impl Clip {
    pub fn from_u32(v: u32) -> Option<Clip> {
        Some(match v {
            0 => Clip::MinMax,
            1 => Clip::Min,
            2 => Clip::Max,
            3 => Clip::None,
            _ => return None,
        })
    }

    pub fn name(self) -> &'static str {
        match self {
            Clip::MinMax => "minmax",
            Clip::Min => "min",
            Clip::Max => "max",
            Clip::None => "none",
        }
    }

    pub fn from_name(name: &str) -> Option<Clip> {
        (0..).map_while(Clip::from_u32).find(|c| c.name() == name)
    }

    /// Trims `x` to `lo..hi` under this rule. The comparisons are sequential,
    /// as sclang's are, so a **reversed** range (`lo > hi`) prunes the way
    /// sclang prunes one rather than the way a sorted clamp would.
    #[inline]
    pub fn prune(self, x: f32, lo: f32, hi: f32) -> f32 {
        match self {
            Clip::None => x,
            Clip::Min => {
                if x < lo {
                    lo
                } else {
                    x
                }
            }
            Clip::Max => {
                if x > hi {
                    hi
                } else {
                    x
                }
            }
            Clip::MinMax => {
                if x < lo {
                    lo
                } else if x > hi {
                    hi
                } else {
                    x
                }
            }
        }
    }
}

// ---- the six primitives: three ways to read a position, three to write one ----
//
// Each one is `prepare(bounds).at(x)`: the coefficients a map's bounds settle
// live in [`Read`]/[`Write`] and the formula is written once, there. A caller
// with fixed bounds -- a UGen over a block, a client mapping an array -- prepares
// once and pays only the per-sample half; a caller with moving bounds spells
// the same call and pays both, which is exactly what these six do.

/// Where a map **reads** a position from: an input axis with everything that
/// does not depend on `x` already worked out.
///
/// The axis that turns out flat is not a case at [`Read::at`] time: an
/// exponential range straddling zero, and a bend under the flat threshold, both
/// *become* [`Read::Lin`] here, which is where the fallback the primitives
/// document actually happens.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Read {
    Lin { lo: f32, hi: f32 },
    Exp { lo: f32, ln_ratio: f32 },
    Curve { a: f32, b: f32, curve: f32 },
}

impl Read {
    #[inline]
    fn lin(lo: f32, hi: f32) -> Read {
        Read::Lin { lo, hi }
    }

    #[inline]
    fn exp(lo: f32, hi: f32) -> Read {
        match exp_ends(lo, hi) {
            Some((lo_e, hi_e)) => Read::Exp {
                lo: lo_e,
                ln_ratio: (hi_e / lo_e).ln(),
            },
            None => Read::Lin { lo, hi },
        }
    }

    #[inline]
    fn curve(lo: f32, hi: f32, curve: f32) -> Read {
        match curve_terms(lo, hi, curve) {
            Some((a, b, _)) => Read::Curve { a, b, curve },
            None => Read::Lin { lo, hi },
        }
    }

    #[inline]
    fn at(self, x: f32) -> f32 {
        match self {
            Read::Lin { lo, hi } => (x - lo) / (hi - lo),
            // `x` passes the same rule the ends do: an input *at* zero on a
            // range whose low end was nudged off zero has to land on that end,
            // not on `ln(0)`. Nudging both is what makes this the exact inverse
            // of `Write::Exp` at the endpoints.
            Read::Exp { lo, ln_ratio } => (exp_endpoint(x) / lo).ln() / ln_ratio,
            Read::Curve { a, b, curve } => ((b - x) / a).ln() / curve,
        }
    }
}

/// Where a map **writes** a position to: an output axis, prepared like
/// [`Read`] and the exact inverse of it axis for axis.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Write {
    Lin {
        lo: f32,
        span: f32,
    },
    /// `lo * ratio^t`, held as `log2(ratio)` in `f64` so the power is one
    /// `exp2` per sample -- cheaper than a `powf`, and the same value as a
    /// correctly rounded one on all but a vanishing share of arguments.
    Exp {
        lo: f32,
        log2_ratio: f64,
    },
    /// `b - a * grow^t`, the power held the same way as [`Write::Exp`]'s.
    Curve {
        a: f32,
        b: f32,
        log2_grow: f64,
    },
}

impl Write {
    #[inline]
    pub(crate) fn lin(lo: f32, hi: f32) -> Write {
        Write::Lin { lo, span: hi - lo }
    }

    #[inline]
    pub(crate) fn exp(lo: f32, hi: f32) -> Write {
        match exp_ends(lo, hi) {
            Some((lo_e, hi_e)) => Write::Exp {
                lo: lo_e,
                log2_ratio: ((hi_e / lo_e) as f64).log2(),
            },
            None => Write::lin(lo, hi),
        }
    }

    #[inline]
    pub(crate) fn curve(lo: f32, hi: f32, curve: f32) -> Write {
        match curve_terms(lo, hi, curve) {
            Some((a, b, grow)) => Write::Curve {
                a,
                b,
                log2_grow: (grow as f64).log2(),
            },
            None => Write::lin(lo, hi),
        }
    }

    #[inline]
    pub(crate) fn at(self, t: f32) -> f32 {
        match self {
            Write::Lin { lo, span } => t * span + lo,
            Write::Exp { lo, log2_ratio } => (t as f64 * log2_ratio).exp2() as f32 * lo,
            Write::Curve { a, b, log2_grow } => b - a * (t as f64 * log2_grow).exp2() as f32,
        }
    }
}

/// Where `x` sits in `lo..hi`, as a 0..1 position on a **linear** axis.
#[inline]
pub fn lin_unit(x: f32, lo: f32, hi: f32) -> f32 {
    Read::lin(lo, hi).at(x)
}

/// `t` written back into `lo..hi` linearly. The inverse of [`lin_unit`].
#[inline]
pub fn lin_value(t: f32, lo: f32, hi: f32) -> f32 {
    Write::lin(lo, hi).at(t)
}

/// Where `x` sits in `lo..hi` on an **exponential** axis: the position whose
/// ratio to `lo` is `x`'s, which is what makes every octave -- every decade,
/// every doubling -- take the same space. A range straddling zero has no ratio,
/// so it reads linearly (see [`exp_ends`]).
#[inline]
pub fn exp_unit(x: f32, lo: f32, hi: f32) -> f32 {
    Read::exp(lo, hi).at(x)
}

/// `t` written back into `lo..hi` exponentially -- `lo*(hi/lo)^t`. The inverse
/// of [`exp_unit`], and the same curve an exponential envelope segment and an
/// `XLine` run.
#[inline]
pub fn exp_value(t: f32, lo: f32, hi: f32) -> f32 {
    Write::exp(lo, hi).at(t)
}

/// Where `x` sits in `lo..hi` on an axis **bent** by `curve`: 0 is linear,
/// negative builds fast then slow -- most of the range spent on the first half
/// of the input, sclang's -4 default -- and positive the reverse, which is the
/// fine-at-the-bottom feel a frequency or an amplitude control wants. Unlike
/// [`exp_unit`] this one spans zero and changes sign freely, which is what
/// makes it the general control curve.
#[inline]
pub fn curve_unit(x: f32, lo: f32, hi: f32, curve: f32) -> f32 {
    Read::curve(lo, hi, curve).at(x)
}

/// `t` written back into `lo..hi` along the same bend. The inverse of
/// [`curve_unit`].
#[inline]
pub fn curve_value(t: f32, lo: f32, hi: f32, curve: f32) -> f32 {
    Write::curve(lo, hi, curve).at(t)
}

/// How flat a bend has to be to *be* the linear map -- sclang's own threshold.
///
/// One number, named once. It is what keeps `curve = 0` from dividing by zero,
/// and it is the same number the tempo map's shapes are read through, which is
/// why it lives here rather than twice.
pub const CURVE_EPSILON: f64 = 0.001;

// The two coefficients a bend is written with, generated at **each precision
// rather than shared through one**.
//
// The algebra is one thing and is written once, here. The precision is not
// incidental on either side: `warp` computes in f32 because its results must
// equal the server's `RangeMapUGen` bit for bit, and the tempo map computes in
// f64 because it inverts off the audio thread and a beat has to come back
// exactly. Computing in f64 and rounding does not reproduce the f32 answer --
// measured over 1.59 million triples, 751 thousand of them differ, by up to
// 6.1e-5 -- so a shared f64 implementation would silently move what the server
// plays. A macro is what makes "one formula" true without making "one
// precision" true with it.
macro_rules! curve_terms_at {
    ($name:ident, $float:ty) => {
        /// The two coefficients a bend is written with, shared by every
        /// direction so a curve and its inverse cannot drift apart: `(a, lo +
        /// a, e^curve)`. `None` where the bend is flat enough to be the linear
        /// map ([`CURVE_EPSILON`]).
        #[inline]
        pub(crate) fn $name(
            lo: $float,
            hi: $float,
            curve: $float,
        ) -> Option<($float, $float, $float)> {
            // The comparison stays in the caller's precision: `0.001` as an
            // f32 is not `0.001` as an f64, so casting up would move the
            // threshold for a curvature sitting on it.
            if curve.abs() < CURVE_EPSILON as $float {
                return None;
            }
            let grow = curve.exp();
            let a = (hi - lo) / (1.0 - grow);
            Some((a, lo + a, grow))
        }
    };
}

curve_terms_at!(curve_terms, f32);
curve_terms_at!(curve_terms_f64, f64);

// ---- the eight named maps, each one pair of the primitives above ----
//
// Each is its [`Map`] applied once. A caller that maps *many* values off one
// pair of ranges builds the `Map` itself and keeps it.

/// Linear in, linear out.
#[inline]
pub fn linlin(x: f32, in_lo: f32, in_hi: f32, out_lo: f32, out_hi: f32, clip: Clip) -> f32 {
    Map::new(MapOp::Linlin, in_lo, in_hi, out_lo, out_hi, 0.0, clip).at(x)
}

/// Linear in, exponential out -- a fader position to a frequency.
#[inline]
pub fn linexp(x: f32, in_lo: f32, in_hi: f32, out_lo: f32, out_hi: f32, clip: Clip) -> f32 {
    Map::new(MapOp::Linexp, in_lo, in_hi, out_lo, out_hi, 0.0, clip).at(x)
}

/// Exponential in, linear out -- a frequency to a fader position.
#[inline]
pub fn explin(x: f32, in_lo: f32, in_hi: f32, out_lo: f32, out_hi: f32, clip: Clip) -> f32 {
    Map::new(MapOp::Explin, in_lo, in_hi, out_lo, out_hi, 0.0, clip).at(x)
}

/// Exponential in, exponential out.
#[inline]
pub fn expexp(x: f32, in_lo: f32, in_hi: f32, out_lo: f32, out_hi: f32, clip: Clip) -> f32 {
    Map::new(MapOp::Expexp, in_lo, in_hi, out_lo, out_hi, 0.0, clip).at(x)
}

/// Linear in, **bent** out by `curve`.
#[inline]
pub fn lincurve(
    x: f32,
    in_lo: f32,
    in_hi: f32,
    out_lo: f32,
    out_hi: f32,
    curve: f32,
    clip: Clip,
) -> f32 {
    Map::new(MapOp::Lincurve, in_lo, in_hi, out_lo, out_hi, curve, clip).at(x)
}

/// **Bent** in by `curve`, linear out. The inverse of [`lincurve`].
#[inline]
pub fn curvelin(
    x: f32,
    in_lo: f32,
    in_hi: f32,
    out_lo: f32,
    out_hi: f32,
    curve: f32,
    clip: Clip,
) -> f32 {
    Map::new(MapOp::Curvelin, in_lo, in_hi, out_lo, out_hi, curve, clip).at(x)
}

/// A **bipolar** value (-1..1) into `lo..hi`, linearly -- sclang's `range`.
///
/// Nothing is pruned, because nothing declares the input bipolar: a UGen knows
/// its own `signalRange` and a bare number does not, so a value that overshoots
/// -1..1 overshoots the output range by the same proportion rather than being
/// silently trimmed to an assumption.
#[inline]
pub fn range(x: f32, lo: f32, hi: f32) -> f32 {
    Map::new(MapOp::Range, 0.0, 0.0, lo, hi, 0.0, Clip::None).at(x)
}

/// A **bipolar** value (-1..1) into `lo..hi`, exponentially -- sclang's
/// `exprange`. Unpruned for the reason [`range`] gives.
#[inline]
pub fn exprange(x: f32, lo: f32, hi: f32) -> f32 {
    Map::new(MapOp::Exprange, 0.0, 0.0, lo, hi, 0.0, Clip::None).at(x)
}

// ---- the op table: one map by integer, over a scalar or a whole sequence ----

/// The range maps as a C-ABI operator. The discriminants are the stable
/// contract: append only, never renumber.
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum MapOp {
    Linlin = 0,
    Linexp = 1,
    Explin = 2,
    Expexp = 3,
    Lincurve = 4,
    Curvelin = 5,
    /// `range`: the input bounds are ignored, the map is -1..1 unpruned.
    Range = 6,
    /// `exprange`: as [`MapOp::Range`], exponentially.
    Exprange = 7,
}

impl MapOp {
    pub fn from_u32(v: u32) -> Option<MapOp> {
        Some(match v {
            0 => MapOp::Linlin,
            1 => MapOp::Linexp,
            2 => MapOp::Explin,
            3 => MapOp::Expexp,
            4 => MapOp::Lincurve,
            5 => MapOp::Curvelin,
            6 => MapOp::Range,
            7 => MapOp::Exprange,
            _ => return None,
        })
    }

    /// The name every client spells this map with -- SuperCollider's own, all
    /// lowercase, as the whole operator vocabulary is.
    pub fn name(self) -> &'static str {
        match self {
            MapOp::Linlin => "linlin",
            MapOp::Linexp => "linexp",
            MapOp::Explin => "explin",
            MapOp::Expexp => "expexp",
            MapOp::Lincurve => "lincurve",
            MapOp::Curvelin => "curvelin",
            MapOp::Range => "range",
            MapOp::Exprange => "exprange",
        }
    }

    /// Resolves a name to the map (the inverse of [`name`](Self::name)).
    pub fn from_name(name: &str) -> Option<MapOp> {
        (0..)
            .map_while(MapOp::from_u32)
            .find(|op| op.name() == name)
    }

    /// Whether this map reads `curve` -- only the bent pair does.
    pub fn takes_curve(self) -> bool {
        matches!(self, MapOp::Lincurve | MapOp::Curvelin)
    }
}

/// A map with its **bounds already resolved**: the two prepared axes and the
/// clip, so mapping one more value costs the arithmetic and nothing else.
///
/// This is where a map's formula lives; the eight named functions and
/// [`apply_map`] are each one of these built and applied once. Build it
/// yourself where the bounds hold still and the values do not -- a UGen over a
/// block, a client mapping an array -- and the per-value cost loses the parts
/// that only the bounds decide: the zero-straddling test, `ln(hi/lo)`,
/// `exp(curve)` and the bend's two terms. Two of those are transcendentals, so
/// on the bent and the exponential-input maps this is the difference between
/// one call per value and three.
///
/// It is `Copy` and holds six numbers: a UGen keeps one per block on the stack,
/// never on the heap.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Map {
    clip: Clip,
    in_lo: f32,
    in_hi: f32,
    read: Read,
    write: Write,
}

impl Map {
    /// The map `op` runs between these ranges. `curve` is read only by the bent
    /// pair and `in_lo`/`in_hi` only by the six that have an input range; the
    /// rest ignore them, so one signature serves the table.
    ///
    /// `range`/`exprange` ignore the input range **and** the clip: they are the
    /// -1..1 map, unpruned, for the reason [`range`] gives.
    #[allow(clippy::too_many_arguments)]
    #[inline]
    pub fn new(
        op: MapOp,
        in_lo: f32,
        in_hi: f32,
        out_lo: f32,
        out_hi: f32,
        curve: f32,
        clip: Clip,
    ) -> Map {
        let bipolar = |write: Write| Map {
            clip: Clip::None,
            in_lo: -1.0,
            in_hi: 1.0,
            read: Read::lin(-1.0, 1.0),
            write,
        };
        let between = |read: Read, write: Write| Map {
            clip,
            in_lo,
            in_hi,
            read,
            write,
        };
        match op {
            MapOp::Linlin => between(Read::lin(in_lo, in_hi), Write::lin(out_lo, out_hi)),
            MapOp::Linexp => between(Read::lin(in_lo, in_hi), Write::exp(out_lo, out_hi)),
            MapOp::Explin => between(Read::exp(in_lo, in_hi), Write::lin(out_lo, out_hi)),
            MapOp::Expexp => between(Read::exp(in_lo, in_hi), Write::exp(out_lo, out_hi)),
            MapOp::Lincurve => {
                between(Read::lin(in_lo, in_hi), Write::curve(out_lo, out_hi, curve))
            }
            MapOp::Curvelin => {
                between(Read::curve(in_lo, in_hi, curve), Write::lin(out_lo, out_hi))
            }
            MapOp::Range => bipolar(Write::lin(out_lo, out_hi)),
            MapOp::Exprange => bipolar(Write::exp(out_lo, out_hi)),
        }
    }

    /// One value through the map: trimmed by the clip, read off the input axis,
    /// written onto the output one.
    #[inline]
    pub fn at(&self, x: f32) -> f32 {
        self.write
            .at(self.read.at(self.clip.prune(x, self.in_lo, self.in_hi)))
    }
}

/// One value through the map `op` between these ranges -- [`Map::new`] applied
/// once, which is what every named map above is.
#[allow(clippy::too_many_arguments)]
#[inline]
pub fn apply_map(
    op: MapOp,
    x: f32,
    in_lo: f32,
    in_hi: f32,
    out_lo: f32,
    out_hi: f32,
    curve: f32,
    clip: Clip,
) -> f32 {
    Map::new(op, in_lo, in_hi, out_lo, out_hi, curve, clip).at(x)
}

/// The same map over a whole sequence, into a caller-provided output -- the
/// shape a client maps an array with, and the one the C ABI and the wasm face
/// both call. `input` broadcasts when it holds a single value, exactly as
/// [`crate::math::builtins::at`] does; no allocation, so the audio thread may call it.
///
/// The bounds are one pair for the whole sequence, so the [`Map`] is built once
/// and every element pays only [`Map::at`].
#[allow(clippy::too_many_arguments)]
pub fn map_slice(
    op: MapOp,
    input: &[f32],
    out: &mut [f32],
    in_lo: f32,
    in_hi: f32,
    out_lo: f32,
    out_hi: f32,
    curve: f32,
    clip: Clip,
) {
    let map = Map::new(op, in_lo, in_hi, out_lo, out_hi, curve, clip);
    for (i, o) in out.iter_mut().enumerate() {
        *o = map.at(crate::math::builtins::at(input, i));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// **Every map is still the pair of primitives it is documented as**, bit
    /// for bit. Preparing the bounds once moved the formulas behind
    /// [`Read`]/[`Write`], so this is what says the table still wires each op
    /// to the right two axes -- and that hoisting the invariants did not shift a
    /// single result, which it may not: a def and the client control driving it
    /// read the same map, and a last-ulp difference between them is drift.
    #[test]
    fn each_named_map_is_the_pair_of_primitives_it_documents() {
        let ranges = [
            (0.0f32, 1.0f32, 20.0f32, 20000.0f32),
            (-1.0, 1.0, 100.0, 0.5),
            (20.0, 20000.0, 0.0, 1.0),
            (-5.0, 5.0, -1.0, 1.0),
            // A zero end (nudged) and a sign change (the linear fallback).
            (0.0, 1.0, 0.0, 880.0),
            (-1.0, 1.0, -20.0, 20.0),
        ];
        let same = |what: &str, a: f32, b: f32| {
            assert!(
                a.to_bits() == b.to_bits() || (a.is_nan() && b.is_nan()),
                "{what}: {a} != {b}"
            );
        };
        for &(il, ih, ol, oh) in &ranges {
            for &curve in &[0.0f32, -4.0, 4.0, 0.0005] {
                for &clip in &[Clip::MinMax, Clip::Min, Clip::Max, Clip::None] {
                    for step in -3..=13 {
                        let x = il + (ih - il) * (step as f32 / 10.0);
                        let t = lin_unit(clip.prune(x, il, ih), il, ih);
                        let e = exp_unit(clip.prune(x, il, ih), il, ih);
                        let c = curve_unit(clip.prune(x, il, ih), il, ih, curve);
                        same(
                            "linlin",
                            linlin(x, il, ih, ol, oh, clip),
                            lin_value(t, ol, oh),
                        );
                        same(
                            "linexp",
                            linexp(x, il, ih, ol, oh, clip),
                            exp_value(t, ol, oh),
                        );
                        same(
                            "explin",
                            explin(x, il, ih, ol, oh, clip),
                            lin_value(e, ol, oh),
                        );
                        same(
                            "expexp",
                            expexp(x, il, ih, ol, oh, clip),
                            exp_value(e, ol, oh),
                        );
                        same(
                            "lincurve",
                            lincurve(x, il, ih, ol, oh, curve, clip),
                            curve_value(t, ol, oh, curve),
                        );
                        same(
                            "curvelin",
                            curvelin(x, il, ih, ol, oh, curve, clip),
                            lin_value(c, ol, oh),
                        );
                        same(
                            "range",
                            range(x, ol, oh),
                            lin_value(lin_unit(x, -1.0, 1.0), ol, oh),
                        );
                        same(
                            "exprange",
                            exprange(x, ol, oh),
                            exp_value(lin_unit(x, -1.0, 1.0), ol, oh),
                        );
                    }
                }
            }
        }
    }

    /// The reference values are SuperCollider's, computed in sclang and
    /// rounded -- the family exists to agree with it, so the agreement is
    /// asserted rather than described.
    #[test]
    fn the_four_range_maps_agree_with_sclang() {
        let c = Clip::MinMax;
        // 0.5.linlin(0, 1, 20, 20000) == 10010
        assert!((linlin(0.5, 0.0, 1.0, 20.0, 20000.0, c) - 10010.0).abs() < 1e-2);
        // 0.5.linexp(0, 1, 20, 20000) == 632.4555
        assert!((linexp(0.5, 0.0, 1.0, 20.0, 20000.0, c) - 632.4555).abs() < 1e-2);
        // 632.4555.explin(20, 20000, 0, 1) == 0.5
        assert!((explin(632.4555, 20.0, 20000.0, 0.0, 1.0, c) - 0.5).abs() < 1e-5);
        // 632.4555.expexp(20, 20000, 1, 100) == 10
        assert!((expexp(632.4555, 20.0, 20000.0, 1.0, 100.0, c) - 10.0).abs() < 1e-3);
    }

    #[test]
    fn the_bent_pair_agrees_with_sclang_and_inverts() {
        // 0.5.lincurve(0, 1, 0, 1, -4) == 0.8807971
        let y = lincurve(0.5, 0.0, 1.0, 0.0, 1.0, -4.0, Clip::MinMax);
        assert!((y - 0.8807971).abs() < 1e-5, "{y}");
        // and the inverse takes it back
        let x = curvelin(y, 0.0, 1.0, 0.0, 1.0, -4.0, Clip::MinMax);
        assert!((x - 0.5).abs() < 1e-4, "{x}");
    }

    #[test]
    fn a_flat_curve_is_the_linear_map() {
        for &curve in &[0.0, 0.0009, -0.0009] {
            assert_eq!(
                lincurve(0.3, 0.0, 1.0, 10.0, 20.0, curve, Clip::MinMax),
                linlin(0.3, 0.0, 1.0, 10.0, 20.0, Clip::MinMax)
            );
        }
    }

    #[test]
    fn every_map_reads_the_position_its_inverse_writes() {
        for &t in &[0.0, 0.25, 0.5, 0.75, 1.0] {
            assert!((lin_unit(lin_value(t, -3.0, 7.0), -3.0, 7.0) - t).abs() < 1e-5);
            assert!((exp_unit(exp_value(t, 20.0, 20000.0), 20.0, 20000.0) - t).abs() < 1e-5);
            assert!((curve_unit(curve_value(t, 0.0, 1.0, -4.0), 0.0, 1.0, -4.0) - t).abs() < 1e-4);
        }
    }

    #[test]
    fn the_default_clip_trims_the_input_and_none_extrapolates() {
        assert_eq!(linlin(2.0, 0.0, 1.0, 0.0, 10.0, Clip::MinMax), 10.0);
        assert_eq!(linlin(-1.0, 0.0, 1.0, 0.0, 10.0, Clip::MinMax), 0.0);
        assert_eq!(linlin(2.0, 0.0, 1.0, 0.0, 10.0, Clip::None), 20.0);
        assert_eq!(linlin(2.0, 0.0, 1.0, 0.0, 10.0, Clip::Max), 10.0);
        assert_eq!(linlin(-1.0, 0.0, 1.0, 0.0, 10.0, Clip::Max), -10.0);
    }

    #[test]
    fn a_bipolar_value_spans_the_range_and_is_not_trimmed() {
        assert_eq!(range(-1.0, 100.0, 200.0), 100.0);
        assert_eq!(range(0.0, 100.0, 200.0), 150.0);
        assert_eq!(range(1.0, 100.0, 200.0), 200.0);
        // unpruned: nothing declares a bare value bipolar
        assert_eq!(range(2.0, 100.0, 200.0), 250.0);
        assert!((exprange(0.0, 1.0, 100.0) - 10.0).abs() < 1e-4);
    }

    #[test]
    fn zero_has_no_ratio_so_an_endpoint_is_nudged_and_a_sign_change_is_linear() {
        // Where sclang gives NaN, this gives a very steep rise.
        assert!(exp_value(0.5, 0.0, 1.0).is_finite());
        assert_eq!(exp_endpoint(0.0), EXP_EPSILON);
        assert_eq!(exp_endpoint(-0.0), -EXP_EPSILON);
        assert_eq!(exp_ends(-1.0, 1.0), None, "a sign change has no ratio");
        // The input side takes the rule too: at the low end, not at `ln(0)`.
        assert_eq!(explin(0.0, 0.0, 1.0, 0.0, 1.0, Clip::MinMax), 0.0);
        assert!(expexp(0.0, 0.0, 1.0, 1.0, 100.0, Clip::MinMax).is_finite());
        // and the fallback is exactly the linear map
        assert_eq!(exp_value(0.25, -1.0, 1.0), lin_value(0.25, -1.0, 1.0));
    }

    #[test]
    fn the_envelope_shapes_read_the_same_curve_this_module_writes() {
        // The unification this module exists for: an exponential segment and a
        // curved one are `exp_value`/`curve_value` between two levels, so a
        // client drawing an envelope and the server playing it cannot diverge.
        for &t in &[0.0, 0.3, 0.7, 0.99] {
            assert_eq!(
                crate::math::envshape::shape_value(
                    crate::math::envshape::SHAPE_EXPONENTIAL,
                    0.0,
                    0.2,
                    3.0,
                    t
                ),
                exp_value(t, 0.2, 3.0)
            );
            assert_eq!(
                crate::math::envshape::shape_value(
                    crate::math::envshape::SHAPE_CURVE,
                    -4.0,
                    0.0,
                    1.0,
                    t
                ),
                curve_value(t, 0.0, 1.0, -4.0)
            );
        }
    }

    #[test]
    fn a_sequence_is_mapped_in_one_crossing_and_a_single_value_broadcasts() {
        let mut out = [0.0f32; 3];
        map_slice(
            MapOp::Linlin,
            &[0.0, 0.5, 1.0],
            &mut out,
            0.0,
            1.0,
            0.0,
            10.0,
            0.0,
            Clip::MinMax,
        );
        assert_eq!(out, [0.0, 5.0, 10.0]);

        let mut out = [0.0f32; 3];
        map_slice(
            MapOp::Linlin,
            &[0.5],
            &mut out,
            0.0,
            1.0,
            0.0,
            10.0,
            0.0,
            Clip::MinMax,
        );
        assert_eq!(out, [5.0, 5.0, 5.0]);
    }

    #[test]
    fn every_op_and_clip_round_trips_its_name_and_number() {
        for op in (0..).map_while(MapOp::from_u32) {
            assert_eq!(MapOp::from_name(op.name()), Some(op));
            assert_eq!(MapOp::from_u32(op as u32), Some(op));
        }
        for clip in (0..).map_while(Clip::from_u32) {
            assert_eq!(Clip::from_name(clip.name()), Some(clip));
        }
        assert_eq!(MapOp::from_name("nope"), None);
    }
}
