//! Clausters shared native core.
//!
//! The single source of truth for the value- and time-level computations that
//! must agree between the server (`clausters`) and every client (Python now,
//! JavaScript later). The builtins/rng/tempoclock hot paths (and [`dsp::fft`]) are
//! allocation-free so the audio thread can call them directly; the server
//! refactors its native UGens onto them, which makes client-side results match
//! the server **by construction** for the operations the server computes
//! natively. See `clients/python/PLAN.md`.
//!
//! Boundary rule (project-wide): only flat data crosses any binding --
//! `f32`/`f64`/integers and slices of them, never a library type. The C ABI
//! over this crate lives in the sibling `clausters-ffi` crate.
//!
//! # Modules
//!
//! The modules are grouped by what each one is, and each group's page lists
//! its own:
//!
//! - [`math`] -- numbers.
//! - [`dsp`] -- signal processing.
//! - [`analysis`] -- what a signal measures.
//! - [`timing`] -- time.
//! - [`wire`] -- what crosses between processes.
//! - [`formats`] -- formats kept in files.
//! - [`platform`] -- where a program runs.
//! - [`events`] -- events.
//! - [`graphs`] -- programs as nodes and defs.
//! - [`takes`] -- a take's parts, as arithmetic.

pub mod analysis;
pub mod dsp;
pub mod events;
pub mod formats;
pub mod graphs;
pub mod math;
pub mod platform;
pub mod takes;
pub mod timing;
pub mod wire;
