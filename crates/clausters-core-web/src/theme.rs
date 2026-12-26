//! **A theme's file** for the page: `clausters_core::formats::theme`, one JSON
//! request in and one JSON answer out, the documents the C ABI takes.

#[cfg(target_arch = "wasm32")]
use wasm_bindgen::prelude::*;

/// JS face: `{"parse": text}` in, the theme out; `{"text": theme}` in, its
/// file's text out; `{"error"}` for what is neither.
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen]
pub fn theme_file(request: &str) -> String {
    crate::plugin::json_door(request, clausters_core::formats::theme::answer)
}
