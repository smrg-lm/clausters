//! **The configuration file's path** -- `clausters_core::formats::config` over the C
//! ABI, so a client finds the user's file where the server and the GUI host
//! find it, by the one rule.

use crate::out::fill;

/// **The user's configuration file**: `$CLAUSTERS_CONFIG` when it is set,
/// else `clausters/config.toml` in the platform's configuration folder
/// (`clausters_core::formats::config::user_config_path`). Its bytes are the path's own
/// on a Unix, UTF-8 elsewhere. Returns the byte count the path needs, `0`
/// when the platform names no configuration folder; with `out_cap` at least
/// that, the path is written.
///
/// # Safety
/// `out` must be writable for `out_cap` bytes, or null with `out_cap == 0`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn clausters_core_config_user_path(out: *mut u8, out_cap: usize) -> usize {
    let Some(path) = clausters_core::formats::config::user_config_path() else {
        return 0;
    };
    #[cfg(unix)]
    let bytes = {
        use std::os::unix::ffi::OsStrExt;
        path.as_os_str().as_bytes().to_vec()
    };
    #[cfg(not(unix))]
    let bytes = path.to_string_lossy().into_owned().into_bytes();
    // SAFETY: forwarded from the caller.
    unsafe { fill(&bytes, out, out_cap) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_path_is_the_core_s() {
        let need = unsafe { clausters_core_config_user_path(std::ptr::null_mut(), 0) };
        let mut buf = vec![0u8; need];
        unsafe { clausters_core_config_user_path(buf.as_mut_ptr(), need) };
        let expected =
            clausters_core::formats::config::user_config_path().map(|p| p.into_os_string());
        let got = (need > 0).then(|| String::from_utf8(buf).unwrap().into());
        assert_eq!(got, expected);
    }
}
