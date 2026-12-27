//! Numeric builtins on scalars and slices.
//!
//! Two operator families, each as (a) a `#[repr(u32)]` enum so the C ABI can
//! pass an op by integer, (b) a scalar `apply_*` function, and (c) a
//! broadcasting slice `*_slice` function that writes into a caller-provided
//! output (no allocation -- the audio thread and the FFI both call these).
//!
//! Semantics: `Add`/`Sub`/`Mul`/`Div` are exactly the server's `dsp::binop`
//! (so the refactored server stays bit-identical). The remaining ops mirror
//! Faust's Signal API (`sin`, `log`, `min`, `pow`, ..., see the server's
//! `faust::signals`) with the same formula; they are *not* guaranteed
//! bit-identical to Faust's LLVM codegen -- that is the documented tolerance.
//!
//! Slice broadcasting is [`at`]'s rule, which the server's UGens read their
//! inputs with: a length-1 input is a constant broadcast over the block, any
//! other length is indexed per frame.

/// Reads input `i` from a block or a single-sample (constant) slice -- the
/// one rule, which the server's UGens read their inputs with (`dsp::at`), so
/// slice ops broadcast identically on both sides.
#[inline(always)]
pub fn at(input: &[f32], i: usize) -> f32 {
    if input.len() == 1 { input[0] } else { input[i] }
}

/// Binary operators. The discriminants are the stable C-ABI contract: append
/// only, never renumber.
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum BinaryOp {
    Add = 0,
    Sub = 1,
    Mul = 2,
    Div = 3,
    /// Floored modulo, scsynth's `sc_mod`: the result takes the divisor's
    /// side, so `mod(-1, 3)` is `2` and a phase wraps into `[0, b)` from either
    /// direction. A zero divisor gives `0`.
    Mod = 4,
    /// **Signed** power, scsynth's: `-((-a)^b)` for a negative base, so the
    /// power of a bipolar signal is a bipolar signal rather than NaN.
    Pow = 5,
    Min = 6,
    Max = 7,
    Atan2 = 8,
    Gt = 9,
    Lt = 10,
    Ge = 11,
    Le = 12,
    Eq = 13,
    Ne = 14,
    /// Bitwise ops act on the `i32` casts of the operands, as Faust does.
    /// The cast **saturates**: an operand past the `i32` range is `i32::MIN`
    /// or `i32::MAX` and a NaN is `0` (x86's C cast would give `i32::MIN` for
    /// all three; that is undefined behaviour in C and not reproduced).
    And = 15,
    Or = 16,
    Xor = 17,
    /// Left/right shift of the first operand's `i32` cast by the second's.
    /// The count is taken modulo 32, as the instruction does, so a negative or
    /// `>= 32` count wraps rather than clearing the word; the right shift is
    /// arithmetic (it keeps the sign).
    Lsh = 18,
    Rsh = 19,
    /// `sqrt(a*a + b*b)`, as the libm's `hypot` computes it -- without
    /// overflowing on the squares.
    Hypot = 20,
    /// `a*b + a`.
    Ring1 = 21,
    /// `a*b + a + b`.
    Ring2 = 22,
    /// `a*a*b`.
    Ring3 = 23,
    /// `a*a*b - a*b*b`.
    Ring4 = 24,
    /// `a*a + b*b`.
    Sumsqr = 25,
    /// `a*a - b*b`.
    Difsqr = 26,
    /// `(a+b)*(a+b)`.
    Sqrsum = 27,
    /// `(a-b)*(a-b)`.
    Sqrdif = 28,
    /// `abs(a - b)`.
    Absdif = 29,
    /// `a < b ? 0 : a` (gate `a` below threshold `b`).
    Thresh = 30,
    /// Clip `a` to the symmetric range `[-b, b]`.
    Clip2 = 31,
    /// `a - clip2(a, b)` -- the part of `a` outside `[-b, b]`.
    Excess = 32,
    /// Round `a` to the nearest multiple of `b` (`b == 0` passes `a` through).
    Round = 33,
    /// Truncate `a` toward zero-of-grid to a multiple of `b` (`b == 0` = `a`).
    Trunc = 34,
    /// Fold `a` into the symmetric range `[-b, b]` (reflecting at both ends,
    /// repeatedly). The bilateral form of scsynth's `sc_fold`.
    Fold2 = 35,
    /// Wrap `a` into the symmetric range `[-b, b]` (modulo, not reflecting).
    /// The bilateral form of scsynth's `sc_wrap`.
    Wrap2 = 36,
    /// Greatest common divisor of the **integer truncations** of `a` and `b`.
    Gcd = 37,
    /// Least common multiple of the **integer truncations** of `a` and `b`.
    Lcm = 38,
    /// A cheap approximation of `hypot` (see [`apply_binary`] for the exact
    /// formula and its error bound).
    HypotApx = 39,
    /// `floor(a / b)`: the quotient rounded toward minus infinity.
    Idiv = 40,
    /// Round `a` **up** to a multiple of `b` (`b == 0` passes `a` through).
    Roundup = 41,
    /// Unsigned right shift of `a`'s `i32` cast, read as `u32`: the sign bit
    /// shifts in as zero. The count wraps modulo 32 like the other shifts.
    Urshift = 42,
    /// Two-quadrant multiply: `a * b` where `b > 0`, `0` otherwise.
    Amclip = 43,
    /// `a` where `a >= 0`, `a * b` below zero: scale the negative half.
    Scaleneg = 44,
    /// `a`, ignoring `b` -- the operator that keeps a second input in the
    /// graph (so it is computed) without letting it reach the output.
    Firstarg = 45,
}

impl BinaryOp {
    /// Maps a C-ABI discriminant back to the enum.
    pub fn from_u32(v: u32) -> Option<BinaryOp> {
        use BinaryOp::*;
        Some(match v {
            0 => Add,
            1 => Sub,
            2 => Mul,
            3 => Div,
            4 => Mod,
            5 => Pow,
            6 => Min,
            7 => Max,
            8 => Atan2,
            9 => Gt,
            10 => Lt,
            11 => Ge,
            12 => Le,
            13 => Eq,
            14 => Ne,
            15 => And,
            16 => Or,
            17 => Xor,
            18 => Lsh,
            19 => Rsh,
            20 => Hypot,
            21 => Ring1,
            22 => Ring2,
            23 => Ring3,
            24 => Ring4,
            25 => Sumsqr,
            26 => Difsqr,
            27 => Sqrsum,
            28 => Sqrdif,
            29 => Absdif,
            30 => Thresh,
            31 => Clip2,
            32 => Excess,
            33 => Round,
            34 => Trunc,
            35 => Fold2,
            36 => Wrap2,
            37 => Gcd,
            38 => Lcm,
            39 => HypotApx,
            40 => Idiv,
            41 => Roundup,
            42 => Urshift,
            43 => Amclip,
            44 => Scaleneg,
            45 => Firstarg,
            _ => return None,
        })
    }

    /// The operator's **wire name** -- the public identifier a def uses
    /// (`BinaryOpUGen`'s `"op"` field). The numeric discriminant above is an
    /// internal C-ABI detail; names are what cross the wire and appear in docs.
    pub fn name(self) -> &'static str {
        use BinaryOp::*;
        match self {
            Add => "add",
            Sub => "sub",
            Mul => "mul",
            Div => "div",
            Mod => "mod",
            Pow => "pow",
            Min => "min",
            Max => "max",
            Atan2 => "atan2",
            Gt => "gt",
            Lt => "lt",
            Ge => "ge",
            Le => "le",
            Eq => "eq",
            Ne => "ne",
            And => "bitand",
            Or => "bitor",
            Xor => "bitxor",
            Lsh => "lshift",
            Rsh => "rshift",
            Hypot => "hypot",
            Ring1 => "ring1",
            Ring2 => "ring2",
            Ring3 => "ring3",
            Ring4 => "ring4",
            Sumsqr => "sumsqr",
            Difsqr => "difsqr",
            Sqrsum => "sqrsum",
            Sqrdif => "sqrdif",
            Absdif => "absdif",
            Thresh => "thresh",
            Clip2 => "clip2",
            Excess => "excess",
            Round => "round",
            Trunc => "trunc",
            Fold2 => "fold2",
            Wrap2 => "wrap2",
            Gcd => "gcd",
            Lcm => "lcm",
            // Lowercase and **joined**, like every other name in this table,
            // even where sclang's selector is camelCase (`hypotApx`), and like
            // `asint`/`asfloat` for the same reason.
            HypotApx => "hypotapx",
            Idiv => "idiv",
            Roundup => "roundup",
            Urshift => "urshift",
            Amclip => "amclip",
            Scaleneg => "scaleneg",
            Firstarg => "firstarg",
        }
    }

    /// Resolves a wire name to the operator (the inverse of [`name`](Self::name)).
    ///
    /// A def stored before the vocabulary lost its three underscores still
    /// loads: `hypot_apx` resolves here and nothing emits it. That tolerance is
    /// **input-only and permanent** -- one line, no schedule, and the reason a
    /// rename of a name that is inside stored documents cost nothing.
    pub fn from_name(name: &str) -> Option<BinaryOp> {
        let name = match name {
            "hypot_apx" => "hypotapx",
            other => other,
        };
        (0..)
            .map_while(BinaryOp::from_u32)
            .find(|op| op.name() == name)
    }
}

/// Unary operators. Discriminants are the stable C-ABI contract.
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum UnaryOp {
    Neg = 0,
    Abs = 1,
    Sine = 2,
    Cos = 3,
    Tan = 4,
    Asin = 5,
    Acos = 6,
    Atan = 7,
    Exp = 8,
    Exp10 = 9,
    Log = 10,
    /// Base-10 logarithm **of `|x|`**, scsynth's, so a negative input gives
    /// the logarithm of its magnitude rather than NaN.
    Log10 = 11,
    /// **Signed** square root, scsynth's: `-sqrt(-x)` below zero, so the root
    /// of a bipolar signal is a bipolar signal rather than NaN.
    Sqrt = 12,
    Floor = 13,
    Ceil = 14,
    /// Round to nearest, ties to even (C `rint`).
    Rint = 15,
    /// Truncating cast to `i32` and back (C `int(x)`).
    IntCast = 16,
    /// Identity for `f32` input (Faust `float(x)`); kept for op-table symmetry.
    FloatCast = 17,
    /// `x*x`.
    Squared = 18,
    /// `x*x*x`.
    Cubed = 19,
    /// `1.0 / x`.
    Recip = 20,
    /// Fractional part `x - floor(x)`.
    Frac = 21,
    /// `-1`, `0` or `1` by the sign of `x`.
    Sign = 22,
    /// Base-2 logarithm.
    Log2 = 23,
    Sinh = 24,
    Cosh = 25,
    Tanh = 26,
    /// MIDI note number to frequency in Hz (12-TET, A4 = 69 = 440 Hz).
    Midicps = 27,
    /// Frequency in Hz to MIDI note number.
    Cpsmidi = 28,
    /// Semitone interval to a frequency ratio (`2^(x/12)`).
    Midiratio = 29,
    /// Frequency ratio to a semitone interval (`12*log2(x)`).
    Ratiomidi = 30,
    /// Decibels to a linear amplitude (`10^(x/20)`).
    Dbamp = 31,
    /// Linear amplitude to decibels (`20*log10(x)`).
    Ampdb = 32,
    /// Decimal octave (A440 = 4.75) to frequency in Hz.
    Octcps = 33,
    /// Frequency in Hz to decimal octave.
    Cpsoct = 34,
    /// Soft distortion `x / (1 + |x|)` (range +/-1).
    Distort = 35,
    /// Cubic softclip: linear for `|x| <= 0.5`, saturating beyond.
    Softclip = 36,
    /// Bitwise complement of the `i32` cast.
    Bitnot = 37,
    /// The window shapes over a phase in `[0, 1]`, zero outside it: the
    /// rectangle (`1` inside) ...
    Rectwindow = 38,
    /// ... the Hann window, `0.5 - 0.5*cos(2*pi*x)` ...
    Hanwindow = 39,
    /// ... the Welch window, `sin(pi*x)` ...
    Welwindow = 40,
    /// ... and the triangle, rising to `1` at `0.5`.
    Triwindow = 41,
    /// `x` clamped into `[0, 1]`.
    Ramp = 42,
    /// The S-curve `x*x*(3 - 2*x)` over `[0, 1]`, clamped outside it.
    Scurve = 43,
}

impl UnaryOp {
    pub fn from_u32(v: u32) -> Option<UnaryOp> {
        use UnaryOp::*;
        Some(match v {
            0 => Neg,
            1 => Abs,
            2 => Sine,
            3 => Cos,
            4 => Tan,
            5 => Asin,
            6 => Acos,
            7 => Atan,
            8 => Exp,
            9 => Exp10,
            10 => Log,
            11 => Log10,
            12 => Sqrt,
            13 => Floor,
            14 => Ceil,
            15 => Rint,
            16 => IntCast,
            17 => FloatCast,
            18 => Squared,
            19 => Cubed,
            20 => Recip,
            21 => Frac,
            22 => Sign,
            23 => Log2,
            24 => Sinh,
            25 => Cosh,
            26 => Tanh,
            27 => Midicps,
            28 => Cpsmidi,
            29 => Midiratio,
            30 => Ratiomidi,
            31 => Dbamp,
            32 => Ampdb,
            33 => Octcps,
            34 => Cpsoct,
            35 => Distort,
            36 => Softclip,
            37 => Bitnot,
            38 => Rectwindow,
            39 => Hanwindow,
            40 => Welwindow,
            41 => Triwindow,
            42 => Ramp,
            43 => Scurve,
            _ => return None,
        })
    }

    /// The operator's **wire name** -- see [`BinaryOp::name`].
    pub fn name(self) -> &'static str {
        use UnaryOp::*;
        match self {
            Neg => "neg",
            Abs => "abs",
            Sine => "sin",
            Cos => "cos",
            Tan => "tan",
            Asin => "asin",
            Acos => "acos",
            Atan => "atan",
            Exp => "exp",
            Exp10 => "exp10",
            Log => "log",
            Log10 => "log10",
            Sqrt => "sqrt",
            Floor => "floor",
            Ceil => "ceil",
            Rint => "rint",
            IntCast => "asint",
            FloatCast => "asfloat",
            Squared => "squared",
            Cubed => "cubed",
            Recip => "recip",
            Frac => "frac",
            Sign => "sign",
            Log2 => "log2",
            Sinh => "sinh",
            Cosh => "cosh",
            Tanh => "tanh",
            Midicps => "midicps",
            Cpsmidi => "cpsmidi",
            Midiratio => "midiratio",
            Ratiomidi => "ratiomidi",
            Dbamp => "dbamp",
            Ampdb => "ampdb",
            Octcps => "octcps",
            Cpsoct => "cpsoct",
            Distort => "distort",
            Softclip => "softclip",
            Bitnot => "bitnot",
            Rectwindow => "rectwindow",
            Hanwindow => "hanwindow",
            Welwindow => "welwindow",
            Triwindow => "triwindow",
            Ramp => "ramp",
            Scurve => "scurve",
        }
    }

    /// Resolves a wire name to the operator (the inverse of [`name`](Self::name)).
    ///
    /// A def stored before the vocabulary lost its three underscores still
    /// loads: `as_int` and `as_float` resolve here and nothing emits them --
    /// input-only and permanent, like [`BinaryOp::from_name`]'s.
    pub fn from_name(name: &str) -> Option<UnaryOp> {
        let name = match name {
            "as_int" => "asint",
            "as_float" => "asfloat",
            other => other,
        };
        (0..)
            .map_while(UnaryOp::from_u32)
            .find(|op| op.name() == name)
    }
}

/// `sqrt(2) - 1`, the coefficient of [`BinaryOp::HypotApx`]. Derived in `f64`
/// and then rounded once, which is what scsynth's `kFSQRT2M1` does -- computing
/// it in `f32` throughout would land a ULP away and cost the bit-parity the
/// operator table exists for.
const SQRT2_MINUS_1: f32 = (core::f64::consts::SQRT_2 - 1.0) as f32;

/// **scsynth's `sc_wrap` at one width**: it writes the rule for `float`
/// and again for `double`, and so does this, once.
macro_rules! sc_wrap_at {
    ($(#[$doc:meta])* $vis:vis fn $name:ident($t:ty)) => {
        $(#[$doc])*
        #[inline]
        $vis fn $name(x: $t, lo: $t, hi: $t) -> $t {
            let range = hi - lo;
            let x = if x >= hi {
                let shifted = x - range;
                if shifted < hi {
                    return shifted;
                }
                shifted
            } else if x < lo {
                let shifted = x + range;
                if shifted >= lo {
                    return shifted;
                }
                shifted
            } else {
                return x;
            };
            if hi == lo {
                return lo;
            }
            x - range * ((x - lo) / range).floor()
        }
    };
}

sc_wrap_at!(
    /// Wraps `x` into `[lo, hi)`, scsynth's `sc_wrap` -- including its two
    /// single-shift fast paths, which are not merely an optimization: the
    /// general branch below runs on the *already shifted* value, so a
    /// faithful port has to keep the same shape.
    pub fn wrap(f32)
);

sc_wrap_at!(
    /// [`wrap`] in `f64`, scsynth's `double` `sc_wrap`: what a position too
    /// long for a float's precision wraps with (a phase counted in frames).
    pub fn wrap_f64(f64)
);

/// **scsynth's `sc_mod` at one width**, written once as `sc_wrap_at` is.
macro_rules! sc_mod_at {
    ($(#[$doc:meta])* $vis:vis fn $name:ident($t:ty)) => {
        $(#[$doc])*
        #[inline]
        $vis fn $name(x: $t, hi: $t) -> $t {
            let lo = 0.0;
            let x = if x >= hi {
                let shifted = x - hi;
                if shifted < hi {
                    return shifted;
                }
                shifted
            } else if x < lo {
                let shifted = x + hi;
                if shifted >= lo {
                    return shifted;
                }
                shifted
            } else {
                return x;
            };
            if hi == lo {
                return lo;
            }
            x - hi * (x / hi).floor()
        }
    };
}

sc_mod_at!(
    /// Floored modulo into `[0, hi)`, scsynth's `sc_mod`, two fast paths and
    /// all: the result is `in` shifted by one `hi` where one shift lands it,
    /// and the floor division only past that. Ported as written rather than
    /// as `in - hi * floor(in / hi)`, which rounds differently on the shifted
    /// paths. A zero `hi` gives `0`; a negative `hi` follows the same code,
    /// as scsynth's does.
    fn sc_mod(f32)
);

sc_mod_at!(
    /// `sc_mod` in `f64`, scsynth's `double` one: what a chaotic map's
    /// state, kept in `f64`, is taken modulo with.
    pub fn mod_f64(f64)
);

/// Folds `x` into `[lo, hi]`, scsynth's `sc_fold` -- reflecting at both ends as
/// many times as needed. Note the general branch measures from the **original**
/// `x`, not from the once-reflected value, as scsynth's does.
///
/// Public because the bounded random walks (`Dbrown`/`Dibrown`, and the
/// Gendy walks between their mirrors) turn their steps around with exactly
/// this, and a walk that folded differently from `fold2` would be a second
/// definition of the same word.
#[inline]
pub fn fold(x: f32, lo: f32, hi: f32) -> f32 {
    let offset = x - lo;
    if x >= hi {
        let reflected = hi + hi - x;
        if reflected >= lo {
            return reflected;
        }
    } else if x < lo {
        let reflected = lo + lo - x;
        if reflected < hi {
            return reflected;
        }
    } else {
        return x;
    }
    if hi == lo {
        return lo;
    }
    let range = hi - lo;
    let range2 = range + range;
    let c = offset - range2 * (offset / range2).floor();
    (if c >= range { range2 - c } else { c }) + lo
}

/// Clips `x` into `[lo, hi]`, scsynth's `sc_clip`: `max(min(x, hi), lo)` with
/// the standard library's comparisons, so a NaN passes through and a `lo`
/// above `hi` gives `lo`.
#[inline]
pub fn clip(x: f32, lo: f32, hi: f32) -> f32 {
    let below = if hi < x { hi } else { x };
    if below < lo { lo } else { below }
}

/// The operators with **two bounds**: an input kept inside `lo..hi` by
/// clipping, wrapping or folding -- the general form of `clip2`/`wrap2`/
/// `fold2`, whose range is the symmetric `-b..b`. The discriminants are the
/// stable C-ABI contract: append only, never renumber.
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum BoundOp {
    /// [`clip`]: held at the nearer bound.
    Clip = 0,
    /// [`wrap`]: taken modulo the range, into `[lo, hi)`.
    Wrap = 1,
    /// [`fold`]: reflected at the bounds, as many times as needed.
    Fold = 2,
}

impl BoundOp {
    /// Maps a C-ABI discriminant back to the enum.
    pub fn from_u32(v: u32) -> Option<BoundOp> {
        Some(match v {
            0 => BoundOp::Clip,
            1 => BoundOp::Wrap,
            2 => BoundOp::Fold,
            _ => return None,
        })
    }

    /// The operator's name -- what a client calls it and what the server's
    /// UGen of the same family is (`Clip`, `Wrap`, `Fold`), lowercased.
    pub fn name(self) -> &'static str {
        match self {
            BoundOp::Clip => "clip",
            BoundOp::Wrap => "wrap",
            BoundOp::Fold => "fold",
        }
    }

    /// Resolves a name to the operator (the inverse of [`name`](Self::name)).
    pub fn from_name(name: &str) -> Option<BoundOp> {
        (0..)
            .map_while(BoundOp::from_u32)
            .find(|op| op.name() == name)
    }
}

/// Applies a two-bound operator to a scalar.
#[inline]
pub fn apply_bound(op: BoundOp, x: f32, lo: f32, hi: f32) -> f32 {
    match op {
        BoundOp::Clip => clip(x, lo, hi),
        BoundOp::Wrap => wrap(x, lo, hi),
        BoundOp::Fold => fold(x, lo, hi),
    }
}

/// A two-bound operator over broadcasting inputs into `out` (its length is the
/// frame count; an input of length 1 is a constant). Allocation-free.
#[inline]
pub fn bound_slice(op: BoundOp, x: &[f32], lo: &[f32], hi: &[f32], out: &mut [f32]) {
    for (i, s) in out.iter_mut().enumerate() {
        *s = apply_bound(op, at(x, i), at(lo, i), at(hi, i));
    }
}

/// Greatest common divisor with scsynth's sign convention: the result is
/// negative only when **both** operands are non-positive, and a zero operand
/// returns the other one unchanged.
///
/// Euclid runs on the unsigned magnitudes so that an operand of `i64::MIN`
/// (reachable, since a float-to-int cast saturates) cannot overflow its own
/// negation.
#[inline]
fn gcd_i64(a: i64, b: i64) -> i64 {
    if a == 0 {
        return b;
    }
    if b == 0 {
        return a;
    }
    let negative = a <= 0 && b <= 0;
    let (mut x, mut y) = (a.unsigned_abs(), b.unsigned_abs());
    if x == 1 || y == 1 {
        return if negative { -1 } else { 1 };
    }
    while y > 0 {
        let t = x % y;
        x = y;
        y = t;
    }
    let g = x.min(i64::MAX as u64) as i64;
    if negative { -g } else { g }
}

/// Applies a binary operator to two scalars.
#[inline]
pub fn apply_binary(op: BinaryOp, a: f32, b: f32) -> f32 {
    use BinaryOp::*;
    match op {
        Add => a + b,
        Sub => a - b,
        Mul => a * b,
        Div => a / b,
        Mod => sc_mod(a, b),
        Pow => {
            if a >= 0.0 {
                a.powf(b)
            } else {
                -(-a).powf(b)
            }
        }
        // Explicit comparison (Faust's `select2(a<b, ...)`) for a deterministic
        // result independent of platform fmin/fmax NaN handling.
        Min => {
            if a < b {
                a
            } else {
                b
            }
        }
        Max => {
            if a > b {
                a
            } else {
                b
            }
        }
        Atan2 => a.atan2(b),
        Gt => (a > b) as i32 as f32,
        Lt => (a < b) as i32 as f32,
        Ge => (a >= b) as i32 as f32,
        Le => (a <= b) as i32 as f32,
        Eq => (a == b) as i32 as f32,
        Ne => (a != b) as i32 as f32,
        And => ((a as i32) & (b as i32)) as f32,
        Or => ((a as i32) | (b as i32)) as f32,
        Xor => ((a as i32) ^ (b as i32)) as f32,
        Lsh => ((a as i32).wrapping_shl(b as i32 as u32)) as f32,
        Rsh => ((a as i32).wrapping_shr(b as i32 as u32)) as f32,
        // The libm's `hypotf`, scsynth's: exact where the naive form loses
        // the low bits, and it cannot overflow on the squares.
        Hypot => a.hypot(b),
        Ring1 => a * b + a,
        Ring2 => a * b + a + b,
        Ring3 => a * a * b,
        Ring4 => a * a * b - a * b * b,
        Sumsqr => a * a + b * b,
        Difsqr => a * a - b * b,
        Sqrsum => (a + b) * (a + b),
        Sqrdif => (a - b) * (a - b),
        Absdif => (a - b).abs(),
        Thresh => {
            if a < b {
                0.0
            } else {
                a
            }
        }
        Clip2 => {
            if a < -b {
                -b
            } else if a > b {
                b
            } else {
                a
            }
        }
        Excess => {
            let clipped = if a < -b {
                -b
            } else if a > b {
                b
            } else {
                a
            };
            a - clipped
        }
        // scsynth `sc_round`/`sc_trunc`: snap to a grid of step `b`; a zero step
        // is the identity (no grid).
        Round => {
            if b == 0.0 {
                a
            } else {
                (a / b + 0.5).floor() * b
            }
        }
        Trunc => {
            if b == 0.0 {
                a
            } else {
                (a / b).floor() * b
            }
        }
        // scsynth's bilateral `sc_fold2`/`sc_wrap2`: the ranged fold/wrap over
        // the symmetric interval `[-b, b]`.
        Fold2 => fold(a, -b, b),
        Wrap2 => wrap(a, -b, b),
        // scsynth truncates both operands to integers first, so `gcd(6.7, 4.2)`
        // is `gcd(6, 4)` = 2. The sign convention is scsynth's: negative only
        // when *both* operands are non-positive.
        Gcd => gcd_i64(a as i64, b as i64) as f32,
        Lcm => {
            let (x, y) = (a as i64, b as i64);
            if x == 0 || y == 0 {
                0.0
            } else {
                // scsynth computes `(x*y)/gcd`; dividing first keeps the same
                // value while pushing the overflow threshold far out, and the
                // saturation makes the worst case a finite number instead of a
                // debug-build panic -- this runs on the audio thread.
                let g = gcd_i64(x, y);
                // (the division saturates too: the least integer over -1)
                x.saturating_div(g).saturating_mul(y) as f32
            }
        }
        // scsynth's `sc_hypotx`: `|a| + |b| - (sqrt(2) - 1)*min(|a|, |b|)`.
        // Deliberately approximate and always **greater than or equal to** the
        // true hypotenuse: exact on the axes (one operand zero), +12.1% on the
        // diagonal, and worst at `atan(2 - sqrt(2))` ~ 30.4 deg, where the
        // ratio is `sqrt(1 + (2 - sqrt(2))^2)` ~ +15.9%. (The diagonal is the
        // intuitive guess and it is not the maximum -- the sweep in the tests
        // is what establishes the bound.)
        // Reproduced as scsynth defines it rather than "corrected", because the
        // whole contract of the operator is to be the cheap one and a def
        // ported from sclang must not change value. (scsynth's own comment
        // above the function describes a *different* quantity -- the octagonal
        // distance `max + (sqrt(2)-1)*min` -- which its formula does not
        // compute; the formula is what both implementations agree on.)
        HypotApx => {
            let (x, y) = (a.abs(), b.abs());
            x + y - SQRT2_MINUS_1 * x.min(y)
        }
        Idiv => (a / b).floor(),
        // scsynth's `sc_roundUp`, the ceiling sibling of `Round`/`Trunc`.
        Roundup => {
            if b == 0.0 {
                a
            } else {
                (a / b).ceil() * b
            }
        }
        Urshift => ((a as i32 as u32).wrapping_shr(b as i32 as u32)) as f32,
        // scsynth's own `float` form, `a * 0.5 * (b + |b|)`, which is `a*b`
        // for a positive `b` and `0` for any other without a branch.
        Amclip => a * 0.5 * (b + b.abs()),
        // The UGen kernels' form. (The `float` specialization of
        // `sc_scaleneg` in scsynth's header computes `-a*b` below zero; none
        // of its kernels call it -- see `docs/decisions.md`.)
        Scaleneg => {
            if a >= 0.0 {
                a
            } else {
                a * b
            }
        }
        Firstarg => a,
    }
}

/// Applies a unary operator to a scalar.
#[inline]
pub fn apply_unary(op: UnaryOp, x: f32) -> f32 {
    use UnaryOp::*;
    match op {
        Neg => -x,
        Abs => x.abs(),
        Sine => x.sin(),
        Cos => x.cos(),
        Tan => x.tan(),
        Asin => x.asin(),
        Acos => x.acos(),
        Atan => x.atan(),
        Exp => x.exp(),
        Exp10 => 10.0f32.powf(x),
        Log => x.ln(),
        Log10 => x.abs().log10(),
        Sqrt => {
            if x < 0.0 {
                -(-x).sqrt()
            } else {
                x.sqrt()
            }
        }
        Floor => x.floor(),
        Ceil => x.ceil(),
        Rint => x.round_ties_even(),
        IntCast => x as i32 as f32,
        FloatCast => x,
        Squared => x * x,
        Cubed => x * x * x,
        Recip => 1.0 / x,
        Frac => x - x.floor(),
        Sign => {
            if x > 0.0 {
                1.0
            } else if x < 0.0 {
                -1.0
            } else {
                0.0
            }
        }
        Log2 => x.log2(),
        Sinh => x.sinh(),
        Cosh => x.cosh(),
        Tanh => x.tanh(),
        // Music-theory conversions (12-TET, A4 = 440 Hz, decimal octave A440 =
        // 4.75). These are the single source of truth the client's off-RT
        // helpers and the server's `midi` path both consume, so they match to
        // the bit.
        Midicps => 440.0 * (2.0f32).powf((x - 69.0) / 12.0),
        Cpsmidi => 69.0 + 12.0 * (x / 440.0).log2(),
        Midiratio => (2.0f32).powf(x / 12.0),
        Ratiomidi => 12.0 * x.log2(),
        Dbamp => (10.0f32).powf(x * 0.05),
        Ampdb => x.log10() * 20.0,
        Octcps => 440.0 * (2.0f32).powf(x - 4.75),
        Cpsoct => (x / 440.0).log2() + 4.75,
        Distort => x / (1.0 + x.abs()),
        Softclip => {
            let a = x.abs();
            if a <= 0.5 { x } else { (a - 0.25) / x }
        }
        Bitnot => !(x as i32) as f32,
        // The windows are scsynth's as written, comparisons and precision
        // included: outside `[0, 1]` is zero, but a NaN fails both tests and
        // goes on through the formula. Hann takes the phase times `2*pi` in
        // `f32` and the cosine in `f64`; Welch multiplies by `pi` in `f64`.
        Rectwindow => {
            if x < 0.0 || x > 1.0 {
                0.0
            } else {
                1.0
            }
        }
        Hanwindow => {
            if x < 0.0 || x > 1.0 {
                0.0
            } else {
                0.5 - 0.5 * ((x * core::f32::consts::TAU) as f64).cos() as f32
            }
        }
        Welwindow => {
            if x < 0.0 || x > 1.0 {
                0.0
            } else {
                (x as f64 * core::f64::consts::PI).sin() as f32
            }
        }
        Triwindow => {
            if x < 0.0 || x > 1.0 {
                0.0
            } else if x < 0.5 {
                2.0 * x
            } else {
                -2.0 * x + 2.0
            }
        }
        // Not `clamp`: scsynth answers `x <= 0` with `+0`, so `-0.0` comes out
        // as `+0.0`, where `clamp` would hand the negative zero back.
        #[allow(clippy::manual_clamp)]
        Ramp => {
            if x <= 0.0 {
                0.0
            } else if x >= 1.0 {
                1.0
            } else {
                x
            }
        }
        Scurve => {
            if x <= 0.0 {
                0.0
            } else if x >= 1.0 {
                1.0
            } else {
                x * x * (3.0 - 2.0 * x)
            }
        }
    }
}

/// Applies `f` element-wise over two broadcasting inputs.
///
/// The **broadcast shape is resolved once, before the loop**: each arm slices
/// its inputs to `out.len()` up front, so the body is a flat `f(x, y)` over
/// slices of statically equal length -- no per-sample branch, no bounds check,
/// and a shape the autovectorizer can take. That is the whole point of this
/// helper; it is what [`at`] cannot give, since its branch is per sample.
///
/// A length other than 1 or `out.len()` panics, as indexing did before.
#[inline(always)]
fn map2<F: Fn(f32, f32) -> f32>(a: &[f32], b: &[f32], out: &mut [f32], f: F) {
    let n = out.len();
    if n == 0 {
        return;
    }
    match (a.len() == 1, b.len() == 1) {
        (true, true) => out.fill(f(a[0], b[0])),
        (true, false) => {
            let x = a[0];
            for (o, &y) in out.iter_mut().zip(&b[..n]) {
                *o = f(x, y);
            }
        }
        (false, true) => {
            let y = b[0];
            for (o, &x) in out.iter_mut().zip(&a[..n]) {
                *o = f(x, y);
            }
        }
        (false, false) => {
            for (o, (&x, &y)) in out.iter_mut().zip(a[..n].iter().zip(&b[..n])) {
                *o = f(x, y);
            }
        }
    }
}

/// [`map2`] with one input.
#[inline(always)]
fn map1<F: Fn(f32) -> f32>(a: &[f32], out: &mut [f32], f: F) {
    let n = out.len();
    if n == 0 {
        return;
    }
    if a.len() == 1 {
        out.fill(f(a[0]));
    } else {
        for (o, &x) in out.iter_mut().zip(&a[..n]) {
            *o = f(x);
        }
    }
}

/// `a*b + c` over broadcasting inputs -- the fused multiply-accumulate, computed
/// as `add(mul(a, b), c)` so it is bit-identical to the two operators applied in
/// that order. Allocation-free.
///
/// The body is deliberately the naive one, [`at`] per sample and all. Hoisting
/// the broadcast shape out of it -- one `const bool` per input, so the decision
/// is made at compile time -- was written, measured and reverted: it is worth
/// 1.03-1.23x on the operator alone and **nothing measurable at the engine**,
/// because an arithmetic row is 5-10 ns of a block that spends ~135 ns in one
/// `Sine`. `docs/decisions.md` carries the figures. Anyone tempted again should
/// beat that measurement first; the operator match in [`binary_slice`], which
/// *was* worth hoisting, is the contrasting case.
#[inline]
pub fn mul_add_slice(a: &[f32], b: &[f32], c: &[f32], out: &mut [f32]) {
    for (i, s) in out.iter_mut().enumerate() {
        let prod = apply_binary(BinaryOp::Mul, at(a, i), at(b, i));
        *s = apply_binary(BinaryOp::Add, prod, at(c, i));
    }
}

/// `a + b + c` over broadcasting inputs, added left to right. Allocation-free.
#[inline]
pub fn sum3_slice(a: &[f32], b: &[f32], c: &[f32], out: &mut [f32]) {
    for (i, s) in out.iter_mut().enumerate() {
        let ab = apply_binary(BinaryOp::Add, at(a, i), at(b, i));
        *s = apply_binary(BinaryOp::Add, ab, at(c, i));
    }
}

/// `a + b + c + d` over broadcasting inputs, added left to right.
/// Allocation-free.
#[inline]
pub fn sum4_slice(a: &[f32], b: &[f32], c: &[f32], d: &[f32], out: &mut [f32]) {
    for (i, s) in out.iter_mut().enumerate() {
        let ab = apply_binary(BinaryOp::Add, at(a, i), at(b, i));
        let abc = apply_binary(BinaryOp::Add, ab, at(c, i));
        *s = apply_binary(BinaryOp::Add, abc, at(d, i));
    }
}

/// Generates `binary_slice`/`unary_slice` as a match that picks the operator
/// **once**, before the loop, and hands [`map2`]/[`map1`] a closure that is
/// monomorphic in it.
///
/// The closure still calls `apply_*`, so the scalar function stays the single
/// definition of every operator's arithmetic and the slice path cannot drift
/// from it; with the operator a constant at each call site it folds away, which
/// is what leaves the loop body flat. Written out by hand this would be one arm
/// per operator saying the same thing 77 times. A variant missing from the list
/// below fails to compile -- the generated match is exhaustive.
macro_rules! slice_dispatch {
    (binary: $($b:ident),+ $(,)?; unary: $($u:ident),+ $(,)?) => {
        /// Broadcasting binary op over slices into `out` (length defines the
        /// frame count). Allocation-free.
        #[inline]
        pub fn binary_slice(op: BinaryOp, a: &[f32], b: &[f32], out: &mut [f32]) {
            match op {
                $(BinaryOp::$b => map2(a, b, out, |x, y| apply_binary(BinaryOp::$b, x, y)),)+
            }
        }

        /// Broadcasting unary op over a slice into `out`. Allocation-free.
        #[inline]
        pub fn unary_slice(op: UnaryOp, a: &[f32], out: &mut [f32]) {
            match op {
                $(UnaryOp::$u => map1(a, out, |x| apply_unary(UnaryOp::$u, x)),)+
            }
        }
    };
}

slice_dispatch! {
    binary:
        Add, Sub, Mul, Div, Mod, Pow, Min, Max, Atan2,
        Gt, Lt, Ge, Le, Eq, Ne,
        And, Or, Xor, Lsh, Rsh,
        Hypot, Ring1, Ring2, Ring3, Ring4,
        Sumsqr, Difsqr, Sqrsum, Sqrdif, Absdif,
        Thresh, Clip2, Excess, Round, Trunc, Fold2, Wrap2,
        Gcd, Lcm, HypotApx,
        Idiv, Roundup, Urshift, Amclip, Scaleneg, Firstarg;
    unary:
        Neg, Abs, Sine, Cos, Tan, Asin, Acos, Atan,
        Exp, Exp10, Log, Log10, Log2, Sqrt,
        Floor, Ceil, Rint, IntCast, FloatCast,
        Squared, Cubed, Recip, Frac, Sign,
        Sinh, Cosh, Tanh,
        Midicps, Cpsmidi, Midiratio, Ratiomidi,
        Dbamp, Ampdb, Octcps, Cpsoct,
        Distort, Softclip,
        Bitnot, Rectwindow, Hanwindow, Welwindow, Triwindow, Ramp, Scurve,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arithmetic_matches_the_server_binop() {
        // The exact expressions dsp::binop computes, kept here as the contract.
        let (x, y) = (1.5f32, -0.25f32);
        assert_eq!(apply_binary(BinaryOp::Add, x, y), x + y);
        assert_eq!(apply_binary(BinaryOp::Sub, x, y), x - y);
        assert_eq!(apply_binary(BinaryOp::Mul, x, y), x * y);
        assert_eq!(apply_binary(BinaryOp::Div, x, y), x / y);
    }

    /// scsynth's meaning for the five operators where C's differs: a
    /// bipolar signal through `sqrt` or `pow` stays bipolar, `log10` reads the
    /// magnitude, `mod` is floored.
    #[test]
    fn signed_and_floored_operators_are_scsynths() {
        use BinaryOp::{Mod, Pow};
        use UnaryOp::{Cpsoct, Log10, Sqrt};
        assert_eq!(apply_unary(Sqrt, -4.0), -2.0);
        assert_eq!(apply_unary(Sqrt, 9.0), 3.0);
        assert_eq!(apply_unary(Log10, -100.0), 2.0);
        assert_eq!(apply_binary(Pow, -2.0, 2.0), -4.0, "signed, not even");
        assert_eq!(apply_binary(Pow, -8.0, 3.0), -512.0);
        assert!(apply_binary(Pow, -2.0, 0.5) < 0.0, "a value, not NaN");
        assert_eq!(apply_binary(Mod, -1.0, 3.0), 2.0);
        assert_eq!(apply_binary(Mod, 7.0, 3.0), 1.0);
        assert_eq!(apply_binary(Mod, -7.5, 2.0), 0.5);
        assert_eq!(apply_binary(Mod, 5.0, 0.0), 0.0, "a zero divisor is 0");
        assert_eq!(apply_binary(Mod, 2.5, 4.0), 2.5);
        assert_eq!(apply_unary(Cpsoct, 440.0), 4.75);
    }

    /// The bitwise operators' edge cases, which C leaves undefined: the cast
    /// saturates and a shift count wraps modulo 32.
    #[test]
    fn bitwise_edges_are_the_cores() {
        use BinaryOp::{And, Lsh, Rsh};
        assert_eq!(apply_binary(And, 3.0e10, -1.0), i32::MAX as f32);
        assert_eq!(apply_binary(And, f32::NAN, -1.0), 0.0);
        assert_eq!(apply_binary(Lsh, 1.0, 33.0), 2.0);
        assert_eq!(apply_binary(Lsh, 1.0, -31.0), 2.0);
        assert_eq!(apply_binary(Rsh, -8.0, 1.0), -4.0);
    }

    #[test]
    fn comparisons_are_zero_or_one() {
        assert_eq!(apply_binary(BinaryOp::Gt, 2.0, 1.0), 1.0);
        assert_eq!(apply_binary(BinaryOp::Gt, 1.0, 2.0), 0.0);
        assert_eq!(apply_binary(BinaryOp::Eq, 1.0, 1.0), 1.0);
    }

    #[test]
    fn unary_round_ties_to_even() {
        assert_eq!(apply_unary(UnaryOp::Rint, 0.5), 0.0);
        assert_eq!(apply_unary(UnaryOp::Rint, 1.5), 2.0);
        assert_eq!(apply_unary(UnaryOp::Rint, 2.5), 2.0);
    }

    #[test]
    fn slice_ops_broadcast_a_constant() {
        let a = [2.0f32]; // length-1: a broadcast constant
        let b = [10.0f32, 20.0, 30.0];
        let mut out = [0.0f32; 3];
        binary_slice(BinaryOp::Add, &a, &b, &mut out);
        assert_eq!(out, [12.0, 22.0, 32.0]);
    }

    #[test]
    fn slice_ops_are_the_scalar_ops_element_by_element() {
        // The invariant the dispatch rests on: hoisting the operator match and
        // the broadcast shape out of the loop must not move a single bit. The
        // reference here is the naive formulation the loops used to be --
        // `apply_*` under `at` -- checked bit-exactly (`to_bits`, so a NaN must
        // be the *same* NaN) over every operator, every broadcast shape, and
        // operands that reach the edge cases: zero and signed zero, negatives
        // (`Pow`, `Sqrt`, `Log`), the shift and gcd integer casts, infinities
        // and NaN itself.
        let vals = [
            0.0f32,
            -0.0,
            1.0,
            -1.0,
            0.5,
            -2.5,
            3.0,
            1e-30,
            1e30,
            f32::INFINITY,
            f32::NEG_INFINITY,
            f32::NAN,
        ];
        let n = vals.len();
        let bin = (0..40).map(|v| BinaryOp::from_u32(v).unwrap());
        for op in bin {
            for shape in 0..4 {
                let (a, b) = match shape {
                    0 => (vals.to_vec(), vals.to_vec()),
                    1 => (vec![vals[5]], vals.to_vec()),
                    2 => (vals.to_vec(), vec![vals[5]]),
                    _ => (vec![vals[3]], vec![vals[5]]),
                };
                let mut got = vec![0.0f32; n];
                binary_slice(op, &a, &b, &mut got);
                for (i, g) in got.iter().enumerate() {
                    let want = apply_binary(op, at(&a, i), at(&b, i));
                    assert_eq!(
                        g.to_bits(),
                        want.to_bits(),
                        "{op:?} shape {shape} frame {i}: {g} != {want}"
                    );
                }
            }
        }
        for op in (0..37).map(|v| UnaryOp::from_u32(v).unwrap()) {
            for a in [vals.to_vec(), vec![vals[5]]] {
                let mut got = vec![0.0f32; n];
                unary_slice(op, &a, &mut got);
                for (i, g) in got.iter().enumerate() {
                    let want = apply_unary(op, at(&a, i));
                    assert_eq!(g.to_bits(), want.to_bits(), "{op:?} frame {i}");
                }
            }
        }
    }

    #[test]
    fn fused_ops_are_the_scalar_ops_element_by_element() {
        // Pins the fused rows' **contract** over every broadcast shape: the
        // operand order (`add(mul(a,b),c)`, sums left to right) and `at`'s
        // broadcasting. Float addition does not associate, so a reordering
        // shows up here bit-exactly.
        //
        // Today the bodies *are* this formulation, so the assert is a
        // restatement -- deliberately. It is the harness for the next attempt at
        // rewriting them (the reverted broadcast hoist split on exactly these
        // sixteen shapes), which is when a restatement becomes a test.
        let vals = [0.0f32, -0.0, 1.5, -2.5, 1e30, f32::INFINITY, f32::NAN, 0.25];
        let n = vals.len();
        let pick =
            |k: bool, off: usize| -> Vec<f32> { if k { vec![vals[off]] } else { vals.to_vec() } };
        for shape in 0..16u32 {
            let (ka, kb, kc, kd) = (
                shape & 1 != 0,
                shape & 2 != 0,
                shape & 4 != 0,
                shape & 8 != 0,
            );
            let (a, b, c, d) = (pick(ka, 2), pick(kb, 3), pick(kc, 7), pick(kd, 2));
            let mut got = vec![0.0f32; n];

            mul_add_slice(&a, &b, &c, &mut got);
            for (i, g) in got.iter().enumerate() {
                let prod = apply_binary(BinaryOp::Mul, at(&a, i), at(&b, i));
                let want = apply_binary(BinaryOp::Add, prod, at(&c, i));
                assert_eq!(
                    g.to_bits(),
                    want.to_bits(),
                    "MulAdd shape {shape} frame {i}"
                );
            }

            sum3_slice(&a, &b, &c, &mut got);
            for (i, g) in got.iter().enumerate() {
                let ab = apply_binary(BinaryOp::Add, at(&a, i), at(&b, i));
                let want = apply_binary(BinaryOp::Add, ab, at(&c, i));
                assert_eq!(g.to_bits(), want.to_bits(), "Sum3 shape {shape} frame {i}");
            }

            sum4_slice(&a, &b, &c, &d, &mut got);
            for (i, g) in got.iter().enumerate() {
                let ab = apply_binary(BinaryOp::Add, at(&a, i), at(&b, i));
                let abc = apply_binary(BinaryOp::Add, ab, at(&c, i));
                let want = apply_binary(BinaryOp::Add, abc, at(&d, i));
                assert_eq!(g.to_bits(), want.to_bits(), "Sum4 shape {shape} frame {i}");
            }
        }
    }

    #[test]
    fn slice_ops_accept_an_empty_frame_count() {
        // Reachable from the C ABI (`n == 0` with length-1 or empty inputs) and
        // a no-op there before the shapes were hoisted; it must stay one.
        let mut out: [f32; 0] = [];
        binary_slice(BinaryOp::Add, &[], &[], &mut out);
        unary_slice(UnaryOp::Neg, &[], &mut out);
        mul_add_slice(&[], &[], &[], &mut out);
        sum3_slice(&[], &[], &[], &mut out);
        sum4_slice(&[], &[], &[], &[], &mut out);
    }

    #[test]
    fn enum_discriminants_round_trip() {
        // Contiguous and stable: every discriminant maps back to itself, and
        // one past the end is unknown (guards an accidental gap).
        for v in 0..=45u32 {
            assert_eq!(BinaryOp::from_u32(v).map(|o| o as u32), Some(v));
        }
        assert_eq!(BinaryOp::from_u32(46), None);
        for v in 0..=43u32 {
            assert_eq!(UnaryOp::from_u32(v).map(|o| o as u32), Some(v));
        }
        assert_eq!(UnaryOp::from_u32(44), None);
        for v in 0..=2u32 {
            assert_eq!(BoundOp::from_u32(v).map(|o| o as u32), Some(v));
        }
        assert_eq!(BoundOp::from_u32(3), None);
    }

    /// The two-bound operators are scsynth's `sc_clip`/`sc_wrap`/`sc_fold`,
    /// and the symmetric operators are the special case `lo = -b, hi = b`.
    #[test]
    fn bound_ops_generalize_the_symmetric_ones() {
        assert_eq!(apply_bound(BoundOp::Clip, 5.0, 1.0, 3.0), 3.0);
        assert_eq!(apply_bound(BoundOp::Clip, -5.0, 1.0, 3.0), 1.0);
        assert!(apply_bound(BoundOp::Clip, f32::NAN, 1.0, 3.0).is_nan());
        assert_eq!(apply_bound(BoundOp::Wrap, 3.5, 1.0, 3.0), 1.5);
        assert_eq!(apply_bound(BoundOp::Fold, 3.5, 1.0, 3.0), 2.5);
        for i in -40..40 {
            let x = i as f32 * 0.37;
            let b = 1.25;
            let pairs = [
                (BoundOp::Clip, BinaryOp::Clip2),
                (BoundOp::Wrap, BinaryOp::Wrap2),
                (BoundOp::Fold, BinaryOp::Fold2),
            ];
            for (bound, sym) in pairs {
                assert_eq!(apply_bound(bound, x, -b, b), apply_binary(sym, x, b), "{x}");
            }
        }
        for name in ["clip", "wrap", "fold"] {
            assert_eq!(BoundOp::from_name(name).map(|o| o.name()), Some(name));
        }
    }

    #[test]
    fn operator_names_round_trip() {
        // Every operator's wire name resolves back to it, and names are unique.
        let mut seen = std::collections::HashSet::new();
        for op in (0..).map_while(BinaryOp::from_u32) {
            assert_eq!(BinaryOp::from_name(op.name()), Some(op));
            assert!(
                seen.insert(op.name()),
                "duplicate binary name {}",
                op.name()
            );
        }
        for op in (0..).map_while(UnaryOp::from_u32) {
            assert_eq!(UnaryOp::from_name(op.name()), Some(op));
            assert!(seen.insert(op.name()), "duplicate unary name {}", op.name());
        }
        assert_eq!(BinaryOp::from_name("nope"), None);
        assert_eq!(UnaryOp::from_name("nope"), None);
    }

    /// **The vocabulary is lowercase and joined, with no exceptions.** Three
    /// names carried an underscore against the table's own stated rule; the
    /// underscored spellings still *resolve*, because they are inside defs
    /// stored before the rename, and nothing emits them any more.
    #[test]
    fn the_underscored_spellings_still_load_and_are_never_written() {
        assert_eq!(UnaryOp::from_name("as_int"), Some(UnaryOp::IntCast));
        assert_eq!(UnaryOp::from_name("as_float"), Some(UnaryOp::FloatCast));
        assert_eq!(BinaryOp::from_name("hypot_apx"), Some(BinaryOp::HypotApx));
        assert_eq!(UnaryOp::IntCast.name(), "asint");
        assert_eq!(UnaryOp::FloatCast.name(), "asfloat");
        assert_eq!(BinaryOp::HypotApx.name(), "hypotapx");
        for op in (0..).map_while(BinaryOp::from_u32) {
            assert!(
                !op.name().contains('_'),
                "{} carries an underscore",
                op.name()
            );
        }
        for op in (0..).map_while(UnaryOp::from_u32) {
            assert!(
                !op.name().contains('_'),
                "{} carries an underscore",
                op.name()
            );
        }
    }

    #[test]
    fn extended_binary_ops() {
        use BinaryOp::*;
        assert_eq!(apply_binary(Hypot, 3.0, 4.0), 5.0);
        assert_eq!(apply_binary(Ring1, 2.0, 3.0), 2.0 * 3.0 + 2.0);
        assert_eq!(apply_binary(Sumsqr, 2.0, 3.0), 13.0);
        assert_eq!(apply_binary(Sqrsum, 2.0, 3.0), 25.0);
        assert_eq!(apply_binary(Absdif, 2.0, 5.0), 3.0);
        assert_eq!(apply_binary(Thresh, 0.3, 0.5), 0.0);
        assert_eq!(apply_binary(Thresh, 0.7, 0.5), 0.7);
        assert_eq!(apply_binary(Clip2, 5.0, 1.0), 1.0);
        assert_eq!(apply_binary(Clip2, -5.0, 1.0), -1.0);
        assert_eq!(apply_binary(Excess, 5.0, 1.0), 4.0);
        assert_eq!(apply_binary(Round, 1.2, 0.5), 1.0);
        assert_eq!(apply_binary(Round, 1.3, 0.5), 1.5);
        assert_eq!(apply_binary(Trunc, 1.9, 1.0), 1.0);
        assert_eq!(apply_binary(Round, 1.7, 0.0), 1.7); // zero step = identity
    }

    /// `fold2` reflects at both ends of `[-b, b]`, as many times as needed --
    /// the values below are hand-unfolded, not captured from the code.
    #[test]
    fn fold2_reflects_repeatedly() {
        use BinaryOp::Fold2;
        assert_eq!(apply_binary(Fold2, 0.5, 1.0), 0.5); // inside, untouched
        assert_eq!(apply_binary(Fold2, 1.5, 1.0), 0.5); // one reflection at +1
        assert_eq!(apply_binary(Fold2, -1.5, 1.0), -0.5); // one at -1
        assert_eq!(apply_binary(Fold2, 2.5, 1.0), -0.5); // 2.5 -> -0.5
        // 3.5 -> reflect at +1 -> -1.5 -> reflect at -1 -> -0.5.
        assert_eq!(apply_binary(Fold2, 3.5, 1.0), -0.5);
        assert_eq!(apply_binary(Fold2, 4.5, 1.0), 0.5);
        // The fold is symmetric, and the fixed points are the bounds.
        assert_eq!(apply_binary(Fold2, 1.0, 1.0), 1.0);
        assert_eq!(apply_binary(Fold2, -1.0, 1.0), -1.0);
    }

    /// `wrap2` is modulo into the half-open `[-b, b)`, never reflecting.
    #[test]
    fn wrap2_is_modulo_not_reflection() {
        use BinaryOp::Wrap2;
        assert_eq!(apply_binary(Wrap2, 0.5, 1.0), 0.5);
        assert_eq!(apply_binary(Wrap2, 1.5, 1.0), -0.5); // one period down
        assert_eq!(apply_binary(Wrap2, -1.5, 1.0), 0.5); // one period up
        assert_eq!(apply_binary(Wrap2, 3.5, 1.0), -0.5); // two periods down
        assert_eq!(apply_binary(Wrap2, -3.5, 1.0), 0.5);
        // The range is half-open: the upper bound wraps, the lower does not.
        assert_eq!(apply_binary(Wrap2, 1.0, 1.0), -1.0);
        assert_eq!(apply_binary(Wrap2, -1.0, 1.0), -1.0);
    }

    /// `gcd`/`lcm` truncate to integers first and carry scsynth's sign rule:
    /// the result is negative only when **both** operands are non-positive.
    #[test]
    fn gcd_and_lcm_truncate_and_keep_scsynth_signs() {
        use BinaryOp::{Gcd, Lcm};
        assert_eq!(apply_binary(Gcd, 6.0, 4.0), 2.0);
        assert_eq!(apply_binary(Gcd, 6.7, 4.2), 2.0); // truncated to 6 and 4
        assert_eq!(apply_binary(Gcd, -6.0, 4.0), 2.0); // one negative: positive
        assert_eq!(apply_binary(Gcd, -6.0, -4.0), -2.0); // both: negative
        assert_eq!(apply_binary(Gcd, 0.0, 5.0), 5.0); // a zero passes the other
        assert_eq!(apply_binary(Gcd, 7.0, 1.0), 1.0); // coprime
        assert_eq!(apply_binary(Gcd, 17.0, 5.0), 1.0);
        assert_eq!(apply_binary(Gcd, 48.0, 18.0), 6.0);

        assert_eq!(apply_binary(Lcm, 4.0, 6.0), 12.0);
        assert_eq!(apply_binary(Lcm, 0.0, 6.0), 0.0);
        assert_eq!(apply_binary(Lcm, -4.0, 6.0), -12.0);
        assert_eq!(apply_binary(Lcm, -4.0, -6.0), -12.0);
        // The identity that defines the pair, on a case with a shared factor.
        for (a, b) in [(12.0f32, 18.0f32), (35.0, 21.0), (9.0, 28.0)] {
            let g = apply_binary(Gcd, a, b);
            let l = apply_binary(Lcm, a, b);
            assert_eq!(g * l, a * b, "gcd*lcm == a*b for ({a}, {b})");
        }
    }

    /// Every operator answers every pair of numbers there is: none of them
    /// panics on what no integer holds.
    #[test]
    fn no_operator_panics_at_the_ends_of_the_numbers() {
        let ends = [
            0.0,
            -0.0,
            1.0,
            -1.0,
            31.0,
            -33.0,
            0.5,
            1e10,
            -1e10,
            1e19,
            -1e19,
            f32::MAX,
            f32::MIN,
            f32::MIN_POSITIVE,
            f32::INFINITY,
            f32::NEG_INFINITY,
            f32::NAN,
        ];
        for op in (0..).map_while(BinaryOp::from_u32) {
            for a in ends {
                for b in ends {
                    apply_binary(op, a, b);
                }
            }
        }
        for op in (0..).map_while(UnaryOp::from_u32) {
            for x in ends {
                apply_unary(op, x);
            }
        }
        assert!(apply_binary(BinaryOp::Lcm, -1e19, -1.0).is_finite());
    }

    /// `hypot_apx` is the cheap approximation, reproduced from scsynth's
    /// formula. It never under-estimates; its error is 0 on the axes, +12.1 %
    /// on the diagonal, and peaks at +15.9 % near 30.4 deg -- the maximum is
    /// *not* on the diagonal, which is why the bound is swept rather than
    /// assumed.
    #[test]
    fn hypot_apx_error_stays_within_its_documented_bound() {
        use BinaryOp::HypotApx;
        assert_eq!(apply_binary(HypotApx, 3.0, 0.0), 3.0); // exact on an axis
        assert_eq!(apply_binary(HypotApx, 0.0, -4.0), 4.0); // and symmetric
        // 3, 4: 7 - (sqrt(2)-1)*3.
        let k = (core::f64::consts::SQRT_2 - 1.0) as f32;
        assert!((apply_binary(HypotApx, 3.0, 4.0) - (7.0 - k * 3.0)).abs() < 1e-6);
        // The diagonal, where the intuitive worst case sits: 2 - (sqrt(2)-1).
        assert!((apply_binary(HypotApx, 1.0, 1.0) / 2.0f32.sqrt() - 1.1213).abs() < 1e-4);

        // Sweep a quadrant on the unit circle, where the true hypotenuse is 1:
        // check the one-sided claim everywhere and locate the actual maximum.
        // Analytically the ratio is `cos t + (2 - sqrt(2)) sin t`, maximal at
        // `tan t = 2 - sqrt(2)` with value `sqrt(1 + (2 - sqrt(2))^2)`.
        let beta = 2.0 - core::f32::consts::SQRT_2;
        let peak = (1.0 + beta * beta).sqrt();
        let (mut worst, mut worst_deg) = (0.0f32, 0.0f32);
        for i in 0..=9000 {
            let deg = i as f32 / 100.0;
            let (y, x) = deg.to_radians().sin_cos();
            let ratio = apply_binary(HypotApx, x, y) / x.hypot(y);
            assert!(ratio >= 1.0 - 1e-6, "under-estimated at {deg} deg: {ratio}");
            if ratio - 1.0 > worst {
                (worst, worst_deg) = (ratio - 1.0, deg);
            }
        }
        assert!(
            (worst - (peak - 1.0)).abs() < 1e-4,
            "measured worst error {worst} != analytic {}",
            peak - 1.0
        );
        assert!(
            (worst_deg - beta.atan().to_degrees()).abs() < 0.05,
            "worst case at {worst_deg} deg, expected {} deg",
            beta.atan().to_degrees()
        );
    }

    #[test]
    fn extended_unary_ops() {
        use UnaryOp::*;
        assert_eq!(apply_unary(Squared, 3.0), 9.0);
        assert_eq!(apply_unary(Cubed, 2.0), 8.0);
        assert_eq!(apply_unary(Recip, 4.0), 0.25);
        assert_eq!(apply_unary(Sign, -2.0), -1.0);
        assert_eq!(apply_unary(Sign, 0.0), 0.0);
        // A4 round-trips through the pitch conversions.
        assert!((apply_unary(Midicps, 69.0) - 440.0).abs() < 1e-3);
        assert!((apply_unary(Cpsmidi, 440.0) - 69.0).abs() < 1e-4);
        assert!((apply_unary(Midiratio, 12.0) - 2.0).abs() < 1e-5);
        assert!((apply_unary(Dbamp, 0.0) - 1.0).abs() < 1e-6);
        assert!((apply_unary(Ampdb, 1.0)).abs() < 1e-4);
        // Distort/softclip stay bounded and pass small inputs through.
        assert_eq!(apply_unary(Softclip, 0.25), 0.25);
        assert!(apply_unary(Distort, 100.0) < 1.0);
    }
}
