//! **The project a client is in** -- `clausters_core::formats::project` over
//! the C ABI, so a script finds the project the server and the GUI host find,
//! by the one rule.

use crate::event::json_door;

/// **The project, asked by one JSON document**: `{"find": {"project":
/// null | false | folder, "starts": [...]}}`, `{"create": folder}` or
/// `{"config": folder}` in, its answer or `{"error": why}` out
/// (`clausters_core::formats::project::answer`). Returns the byte count the
/// answer needs; with `out_cap` at least that, the answer is written.
///
/// # Safety
/// `request` must be readable for `len` bytes; `out` writable for `out_cap`
/// bytes, or null with `out_cap == 0`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn clausters_core_project(
    request: *const u8,
    len: usize,
    out: *mut u8,
    out_cap: usize,
) -> usize {
    // SAFETY: forwarded from the caller.
    unsafe {
        json_door(request, len, out, out_cap, |req| {
            clausters_core::formats::project::answer(&serde_json::Value::Object(req.clone()))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    /// The door is called twice, to size and to fill, and creating a project
    /// that is there already answers it.
    #[test]
    fn a_project_is_made_and_found_through_the_door() {
        let dir = std::env::temp_dir().join(format!("ffi-project-{}", std::process::id()));
        let call = |req: Value| -> Value {
            let req = req.to_string();
            let mut buf = vec![0u8; 4096];
            let n = unsafe {
                clausters_core_project(req.as_ptr(), req.len(), buf.as_mut_ptr(), buf.len())
            };
            serde_json::from_slice(&buf[..n]).unwrap()
        };
        assert_eq!(call(json!({"create": dir}))["root"], json!(dir));
        let found = call(json!({"find": {"project": dir, "starts": []}}));
        assert_eq!(found["root"], json!(dir));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
