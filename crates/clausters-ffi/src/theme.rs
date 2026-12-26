//! **A theme's file** -- `clausters_core::formats::theme` over the C ABI, so a
//! script reads and writes the file the GUI host reads.

use crate::event::json_door;

/// **A theme's file, asked by one JSON document**: `{"parse": text}` answers
/// the theme and `{"text": theme}` its file's text, or `{"error": why}`
/// (`clausters_core::formats::theme::answer`). Returns the byte count the
/// answer needs; with `out_cap` at least that, the answer is written.
///
/// # Safety
/// `request` must be readable for `len` bytes; `out` writable for `out_cap`
/// bytes, or null with `out_cap == 0`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn clausters_core_theme_file(
    request: *const u8,
    len: usize,
    out: *mut u8,
    out_cap: usize,
) -> usize {
    // SAFETY: forwarded from the caller.
    unsafe {
        json_door(request, len, out, out_cap, |req| {
            clausters_core::formats::theme::answer(&serde_json::Value::Object(req.clone()))
        })
    }
}
