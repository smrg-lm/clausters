//! **Numbers**: the value rules the server computes and every client binds.
//!
//! - [`builtins`] -- the unary and binary operators on scalars and slices, the
//!   server's `BinaryOp`/`UnaryOp` tables.
//! - [`numeric`] -- the functions sclang has on a number that are not operators
//!   (`erf`, `tgamma`, the Bessel functions).
//! - [`rng`] -- the seeded white-noise generator, the server's, so a client
//!   reproduces a noise stream sample for sample.
//! - [`ratio`] -- exact rational arithmetic, in lowest terms.
//! - [`warp`] -- range mapping: SuperCollider's warp family (`linlin`,
//!   `linexp`, `lincurve`, ...).
//! - [`envshape`] -- the envelope segment shapes `EnvGen` plays and an editor
//!   draws, and a curve's axis.
//! - [`simplify`] -- a curve kept in few points as its values arrive.

pub mod builtins;
pub mod envshape;
pub mod fader;
pub mod numeric;
pub mod ratio;
pub mod rng;
pub mod simplify;
pub mod warp;

/// FNV-1a over the text: the same number for the same text in every client and
/// every run, which is all a name made from a content has to be.
pub(crate) fn fnv(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    })
}
