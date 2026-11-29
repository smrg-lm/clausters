//! **The server's replies, read once** -- `clausters_core::wire::replies` for the
//! page.

#[cfg(target_arch = "wasm32")]
use wasm_bindgen::prelude::*;

/// JS face: a server reply read into its record. `{"reply", "args"}` as JSON
/// in, the record (or `{"error"}`) as JSON out; the numbers JSON cannot write
/// are spelled `"NaN"`, `"Infinity"` and `"-Infinity"` both ways.
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen]
pub fn reply_read(request: &str) -> String {
    match serde_json::from_str(request) {
        Ok(request) => clausters_core::wire::replies::answer(&request).to_string(),
        Err(e) => serde_json::json!({ "error": e.to_string() }).to_string(),
    }
}
