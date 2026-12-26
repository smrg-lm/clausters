//! C ABI over [`clausters_core`] -- the language-agnostic surface for client
//! bindings.
//!
//! Same contract as the server's embed ABI (`clausters::embed`): only flat
//! data crosses -- `f32`/`f64`/integers and pointer+length arrays, never a
//! library type. A thin per-language wrapper (Python `ctypes` now, JS N-API or
//! wasm later) sits on top. Check [`clausters_core_abi_version`] first.
//!
//! Scope: the numeric builtins, the seeded RNG and the timing/sample-conversion
//! scalars, the **document** surface ([`clausters_document_apply`] -- one
//! implementation of what an edit means, bound by every client rather than
//! re-derived per language), plus a **WebSocket client transport** (`clausters_ws_*`, in
//! [`ws`]) -- the carrier a browser-less binding uses to reach a `--ws` server,
//! sharing the server's WebSocket implementation (`tungstenite`) instead of
//! re-implementing the framing per language. OSC bundle assembly stays in
//! `clausters_core::wire::osc` (Rust-tested).
//!
//! Two optional features widen that surface, both off by default: `notation`
//! adds the notation layer's pure half (see `clausters_notation`), and
//! `verovio` adds the engraver and the editable score on top of it -- the one
//! that links libverovio, so it stays opt-in the way the Faust family does in
//! the server.

use clausters_core::timing::clocksync::SampleClockModel;
use std::sync::Mutex;

use clausters_core::analysis::peaks::{self, MultiPyramid, Pyramid};
use clausters_core::dsp::window::Window;
use clausters_core::math::rng::{Rng, WhiteNoise};
use clausters_core::timing::tempoclock::{self, Scheduler};

mod apps;
mod builtins;
mod bundle;
mod clocksync;
mod config;
mod document;
mod editing;
mod envshape;
mod event;
mod history;
mod measure;
mod midi;
#[cfg(feature = "notation")]
pub mod notation;
mod osc;
mod out;
mod patch;
mod plugin;
mod project;
mod registry;
mod replies;
mod rng;
mod scale;
mod sched;
pub mod shm;
mod tempomap;
mod theme;
mod time;
mod timeline;
mod widgetids;
pub mod ws;

// Every module's `extern "C"` items are re-exported here. The C symbols do not
// care which file declares them (`no_mangle` names are flat), but a Rust caller
// -- this crate's own `notation` module, a doc link, a binding that links the
// crate -- keeps naming them `clausters_ffi::...`.
pub use builtins::*;
pub use bundle::*;
pub use clocksync::*;
pub use config::*;
pub use document::*;
pub use event::*;
pub use history::*;
pub use measure::*;
pub use midi::*;
pub use osc::*;
pub use patch::*;
pub use plugin::*;
pub use registry::*;
pub use replies::*;
pub use rng::*;
pub use scale::*;
pub use sched::*;
pub use theme::*;
pub use time::*;

/// The C ABI version of this surface. Bump on any incompatible change; what
/// each version changed is recorded in `docs/core-abi-versions.md`.
pub const CORE_ABI_VERSION: u32 = 107;

/// Returns [`CORE_ABI_VERSION`]; call before anything else.
#[unsafe(no_mangle)]
pub extern "C" fn clausters_core_abi_version() -> u32 {
    CORE_ABI_VERSION
}

/// The document file format this build writes -- [`clausters_document::file::FORMAT`].
///
/// A client **carries** this number rather than knowing it. It was restated in
/// both clients until 2026-09-12, and by then it had already drifted: the crate
/// moved to 2 for a source whose samples are spans of other sources, and both
/// clients went on stamping 1 onto files that could contain one. The document file
/// module's own rule is that the shape lives once beside the tree it carries,
/// and the number is part of the shape.
#[unsafe(no_mangle)]
pub extern "C" fn clausters_document_format() -> u32 {
    clausters_document::file::FORMAT
}

/// **A document file written in an older format, as this build writes it** --
/// [`clausters_document::file::migrate`] over the document file's JSON. A document file
/// already at the current format comes back unchanged, and text that is not
/// JSON answers `0`.
///
/// Sizes with a null `out` and fills with a second call.
///
/// # Safety
/// `file` must be null or readable for `file_len` bytes, and `out` null
/// or writable for `out_cap` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn clausters_document_migrate(
    file: *const u8,
    file_len: usize,
    out: *mut u8,
    out_cap: usize,
) -> usize {
    // SAFETY: forwarded from this function's own contract.
    let Some(text) = (unsafe { crate::out::text(file, file_len) }) else {
        return 0;
    };
    let Ok(written) = serde_json::from_str::<serde_json::Value>(&text) else {
        return 0;
    };
    let answer = clausters_document::file::migrate(written).to_string();
    // SAFETY: forwarded from this function's own contract. A pure read.
    unsafe { crate::out::fill(answer.as_bytes(), out, out_cap) }
}

/// **A value of the document, read or written as the crate reads and writes
/// it** ([`clausters_document::value::answer`]): `{"read": kind, "value":
/// ...}` answers the value whole, every default a value written out, and
/// `{"write": kind, "value": ...}` answers it with every default left out,
/// each as `{"value": ...}`, or `{"error": ...}` naming what the crate
/// refused. The kinds are a fade, a content, a curve, a tempo, a meter, a
/// span, a source and a document file.
///
/// Sizes with a null `out` and fills with a second call.
///
/// # Safety
/// `request` must be null or readable for `request_len` bytes, and `out`
/// null or writable for `out_cap` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn clausters_document_value(
    request: *const u8,
    request_len: usize,
    out: *mut u8,
    out_cap: usize,
) -> usize {
    // SAFETY: forwarded from this function's own contract.
    unsafe {
        crate::event::json_door(request, request_len, out, out_cap, |req| {
            clausters_apps::values::answer(&serde_json::Value::Object(req.clone()))
        })
    }
}
