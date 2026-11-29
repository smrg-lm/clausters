//! **The server's replies, read once** -- `clausters_core::wire::replies` over the C
//! ABI. One JSON door: the reply's kind and arguments in, its record out, or
//! `{"error": ...}`; size query, then fill.

use crate::event::json_door;

/// **A server reply read into its record**: `{"reply": "node" | "tree" |
/// "def" | "buffers" | "ugen", "args": [...]}` in, the record out
/// (`clausters_core::wire::replies::answer`), the numbers JSON cannot write spelled
/// `"NaN"`, `"Infinity"` and `"-Infinity"` both ways. Returns the byte count
/// the answer needs; with `out_cap` at least that, the answer is written.
///
/// # Safety
/// `request` must be readable for `len` bytes; `out` writable for `out_cap`
/// bytes, or null with `out_cap == 0`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn clausters_core_reply_read(
    request: *const u8,
    len: usize,
    out: *mut u8,
    out_cap: usize,
) -> usize {
    // SAFETY: forwarded from the caller.
    unsafe {
        json_door(request, len, out, out_cap, |req| {
            clausters_core::wire::replies::answer(&serde_json::Value::Object(req.clone()))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn call(req: &Value) -> Value {
        let req = req.to_string();
        let need =
            unsafe { clausters_core_reply_read(req.as_ptr(), req.len(), std::ptr::null_mut(), 0) };
        let mut buf = vec![0u8; need];
        unsafe { clausters_core_reply_read(req.as_ptr(), req.len(), buf.as_mut_ptr(), need) };
        serde_json::from_slice(&buf).unwrap()
    }

    #[test]
    fn a_reply_reads_through_the_door() {
        let tree = call(&json!({"reply": "tree", "args": [0, 0, 1, "", 1001, -1, "a"]}));
        assert_eq!(tree["children"][0]["info"]["defname"], json!("a"));
        assert_eq!(tree["info"]["head"], json!(1001));
        let refused = call(&json!({"reply": "buffers"}));
        assert!(refused["error"].is_string());
    }
}
