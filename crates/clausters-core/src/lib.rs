//! **The shared core**: every rule that more than one crate or client reads,
//! written once.
//!
//! The server, the GUI host and the applications link it as Rust; the Python
//! client binds it through the C ABI (`clausters-ffi`) and the web client
//! through wasm (`clausters-core-web`), so a value, a time or a format means
//! the same thing in every one of them **by construction**. What is here is a
//! rule, never a program's own state: a module that comes to have one reader
//! moves to that reader's crate, or says in its own page why it stays.
//!
//! What the audio thread calls (the operators, the generator, the FFT, the
//! clock's arithmetic) allocates nothing, locks nothing and does no I/O, and
//! what is native only (the configuration file's parser, the platform's
//! folders) is gated off `wasm32`. Only flat data crosses a binding --
//! `f32`/`f64`/integers and slices of them, never a library type.
//!
//! # Modules
//!
//! Grouped by what each module is; each group's page lists its own.
//!
//! - [`math`] -- numbers: the operators the server computes and every client
//!   binds, the numeric functions, the seeded generator, exact ratios, warps
//!   and envelope shapes.
//! - [`dsp`] -- signal processing the audio thread and the analyses share: the
//!   FFT, its windows, resampling, the denormals policy, a channel matrix.
//! - [`analysis`] -- what a signal measures, as every view and meter reads it:
//!   peaks, the short-time transform, spectral summaries, loudness, the stereo
//!   field, the frequency scales.
//! - [`timing`] -- where a beat, a second, a sample and a timetag stand to each
//!   other: a time on an axis, the tempo map, the clock's arithmetic, a
//!   transport's pass, a timeline's plan.
//! - [`wire`] -- what crosses between processes: OSC, the server's replies,
//!   MIDI, the shared memory's layouts and the id spaces.
//! - [`formats`] -- formats kept in files: sound files, the component bundle,
//!   the configuration, the caches' bytes.
//! - [`platform`] -- where a program runs: its files, folders, records and
//!   threads, natively and in a page.
//! - [`events`] -- what a note's keys mean, and the lanes and graphs it plays
//!   in.
//! - [`graphs`] -- programs as nodes and defs: the editors' node systems, a
//!   node's generic editor, the patcher's pass, a plugin def's recipe.
//! - [`takes`] -- which frame of a source a frame of a segment list or a track
//!   reads.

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
