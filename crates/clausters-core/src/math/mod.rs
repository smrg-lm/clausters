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

pub mod builtins;
pub mod envshape;
pub mod fader;
pub mod numeric;
pub mod ratio;
pub mod rng;
pub mod warp;
