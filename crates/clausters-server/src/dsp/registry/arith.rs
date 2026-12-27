//! Arithmetic: the generic op UGens and the fused forms.
//!
//! One slice of the catalog, in its place in the table order;
//! `super::FAMILIES` concatenates them all.

use super::*;
use clausters_core::math::builtins::BoundOp;

pub(super) static UGENS: &[UGenDescriptor] = &[
    // --- arithmetic: the generic op UGens, selected by a core opcode
    //     index; every math need is one more `clausters_core::math::builtins` entry,
    //     not a new kind. `Add`/`Sub`/`Mul`/`Div` stay as thin aliases below
    //     for back-compat with existing defs. ---
    desc_op("BinaryOpUGen", Fixed(2), I_AB, OpFamily::Binary, |c, _| {
        Box::new(BinaryOp::from_index(c.op.unwrap_or(0)))
    }),
    desc_op("UnaryOpUGen", Fixed(1), I_A, OpFamily::Unary, |c, _| {
        Box::new(UnaryOp::from_index(c.op.unwrap_or(0)))
    }),
    // The range maps (`clausters_core::math::warp`), one generic kind carrying the
    // map by name -- the same argument `BinaryOpUGen` makes, and the same
    // function a client computes a *value* with, so a mapped signal and a
    // mapped fader position cannot drift. `clip` rides as static config beside
    // `op`; the bounds are ordinary inputs, so a range may be modulated.
    desc_op("RangeMapUGen", Fixed(6), I_MAP, OpFamily::Map, |c, _| {
        Box::new(RangeMap::from_index(c.op.unwrap_or(0), c.clip.unwrap_or(0)))
    }),
    // A random draw per sample from `clausters_core::math::rng::Draw`, by name --
    // the distribution a client draws a value from. Seeded like every
    // stochastic UGen.
    desc_draws(desc_op(
        "RandOpUGen",
        Fixed(2),
        I_RANDOP,
        OpFamily::Draw,
        |c, ctx| Box::new(RandOp::new(c.op.unwrap_or(0), ctx.rand())),
    )),
    // An input kept inside `lo..hi`: `clausters_core::math::builtins::apply_bound`,
    // the function a client clips, wraps or folds a value with.
    desc(
        "Clip",
        Fixed(3),
        I_BOUND,
        Ar,
        R_KR_AR,
        Normal,
        BusRole::None,
        false,
        |_, _| Box::new(Bound::new(BoundOp::Clip)),
    ),
    desc(
        "Wrap",
        Fixed(3),
        I_BOUND,
        Ar,
        R_KR_AR,
        Normal,
        BusRole::None,
        false,
        |_, _| Box::new(Bound::new(BoundOp::Wrap)),
    ),
    desc(
        "Fold",
        Fixed(3),
        I_BOUND,
        Ar,
        R_KR_AR,
        Normal,
        BusRole::None,
        false,
        |_, _| Box::new(Bound::new(BoundOp::Fold)),
    ),
    // Fused forms scsynth optimizes (fixed kinds, not op-table entries).
    desc(
        "MulAdd",
        Fixed(3),
        I_ABC,
        Ar,
        R_KR_AR,
        Normal,
        BusRole::None,
        false,
        |_, _| Box::new(MulAdd),
    ),
    desc(
        "Sum3",
        Fixed(3),
        I_ABC,
        Ar,
        R_KR_AR,
        Normal,
        BusRole::None,
        false,
        |_, _| Box::new(Sum3),
    ),
    desc(
        "Sum4",
        Fixed(4),
        &[inp("a", 0.0), inp("b", 0.0), inp("c", 0.0), inp("d", 0.0)],
        Ar,
        R_KR_AR,
        Normal,
        BusRole::None,
        false,
        |_, _| Box::new(Sum4),
    ),
    // Aliases for the four operator kinds (back-compat).
    desc(
        "Add",
        Fixed(2),
        I_AB,
        Ar,
        R_KR_AR,
        Normal,
        BusRole::None,
        false,
        |_, _| Box::new(BinaryOp::new(BinOp::Add)),
    ),
    desc(
        "Sub",
        Fixed(2),
        I_AB,
        Ar,
        R_KR_AR,
        Normal,
        BusRole::None,
        false,
        |_, _| Box::new(BinaryOp::new(BinOp::Sub)),
    ),
    desc(
        "Mul",
        Fixed(2),
        I_AB,
        Ar,
        R_KR_AR,
        Normal,
        BusRole::None,
        false,
        |_, _| Box::new(BinaryOp::new(BinOp::Mul)),
    ),
    desc(
        "Div",
        Fixed(2),
        &[inp("a", 0.0), inp("b", 1.0)],
        Ar,
        R_KR_AR,
        Normal,
        BusRole::None,
        false,
        |_, _| Box::new(BinaryOp::new(BinOp::Div)),
    ),
    // --- scsynth's maps and tests of a value ---
    plain(
        "LinExp",
        &[
            inp("signal", 0.0),
            inp("srclo", 0.0),
            inp("srchi", 1.0),
            inp("dstlo", 1.0),
            inp("dsthi", 2.0),
        ],
        |_, _| Box::new(LinExp),
    ),
    plain(
        "InRange",
        &[inp("signal", 0.0), inp("lo", 0.0), inp("hi", 1.0)],
        |_, _| Box::new(InRange),
    ),
    plain(
        "InRect",
        &[
            inp("x", 0.0),
            inp("y", 0.0),
            inp("left", 0.0),
            inp("top", 0.0),
            inp("right", 1.0),
            inp("bottom", 1.0),
        ],
        |_, _| Box::new(InRect),
    ),
    plain(
        "ModDif",
        &[inp("x", 0.0), inp("y", 0.0), inp("mod", 1.0)],
        |_, _| Box::new(ModDif::default()),
    ),
    plain(
        "Unwrap",
        &[inp("signal", 0.0), inp("lo", 0.0), inp("hi", 1.0)],
        |_, _| Box::new(Unwrap::default()),
    ),
    desc(
        "AmpComp",
        Fixed(3),
        &[
            inp("freq", 261.62558),
            inp("root", 261.62558),
            inp("exp", 0.3333),
        ],
        Kr,
        R_IR_KR_AR,
        Normal,
        BusRole::None,
        false,
        |_, _| Box::new(AmpComp),
    ),
    desc(
        "AmpCompA",
        Fixed(4),
        &[
            inp("freq", 1000.0),
            inp("root", 0.0),
            inp("min_amp", 0.32),
            inp("root_amp", 1.0),
        ],
        Kr,
        R_IR_KR_AR,
        Normal,
        BusRole::None,
        false,
        |_, _| Box::new(AmpCompA),
    ),
    // --- the rate converters ---
    desc(
        "K2A",
        Fixed(1),
        I_SIGNAL,
        Ar,
        R_AR,
        Normal,
        BusRole::None,
        false,
        |_, _| Box::new(K2A::default()),
    ),
    desc(
        "A2K",
        Fixed(1),
        I_SIGNAL,
        Kr,
        R_KR,
        Normal,
        BusRole::None,
        false,
        |_, _| Box::new(A2K),
    ),
    desc(
        "T2A",
        Fixed(2),
        &[inp("signal", 0.0), inp_opt("offset", 0.0)],
        Ar,
        R_AR,
        Normal,
        BusRole::None,
        false,
        |_, _| Box::new(T2A::default()),
    ),
    desc(
        "T2K",
        Fixed(1),
        I_SIGNAL,
        Kr,
        R_KR,
        Normal,
        BusRole::None,
        false,
        |_, _| Box::new(T2K),
    ),
    plain("DC", &[inp("signal", 0.0)], |_, _| Box::new(Dc::default())),
    plain("Hasher", I_SIGNAL, |_, _| Box::new(Hasher)),
    plain(
        "MantissaMask",
        &[inp("signal", 0.0), inp("bits", 3.0)],
        |_, _| Box::new(MantissaMask),
    ),
];
