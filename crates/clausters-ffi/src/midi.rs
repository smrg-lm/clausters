//! **A MIDI 1.0 message taken apart** -- `clausters_core::wire::midi::Message`
//! over the C ABI, the one reader of a message's bytes.

/// **Takes the message `bytes` begin with apart**
/// (`clausters_core::wire::midi::Message::parse`), as it was sent, or as it is
/// played when `played` is non-zero (a note-on of velocity 0 is then the
/// note-off it stands for). Writes `[kind, channel, first, second]` into
/// `out` (`Message::flat`) and returns 1; returns 0, writing nothing, for
/// bytes that begin with no channel-voice message, or with one cut short.
///
/// # Safety
/// `bytes` must be readable for `len` bytes (or null with `len == 0`), and
/// `out` writable for four `i32`s.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn clausters_core_midi_parse(
    bytes: *const u8,
    len: usize,
    played: i32,
    out: *mut i32,
) -> i32 {
    let bytes = if bytes.is_null() || len == 0 {
        &[][..]
    } else {
        // SAFETY: the caller's guarantee.
        unsafe { std::slice::from_raw_parts(bytes, len) }
    };
    let Some(message) = clausters_core::wire::midi::Message::parse(bytes) else {
        return 0;
    };
    let message = if played != 0 {
        message.played()
    } else {
        message
    };
    // SAFETY: the caller's guarantee.
    unsafe { std::ptr::copy_nonoverlapping(message.flat().as_ptr(), out, 4) };
    1
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(bytes: &[u8], played: i32) -> Option<[i32; 4]> {
        let mut out = [0i32; 4];
        let found = unsafe {
            clausters_core_midi_parse(bytes.as_ptr(), bytes.len(), played, out.as_mut_ptr())
        };
        (found == 1).then_some(out)
    }

    #[test]
    fn a_message_is_its_kind_channel_and_data() {
        assert_eq!(parse(&[0x92, 60, 0], 0), Some([1, 2, 60, 0]));
        assert_eq!(parse(&[0x92, 60, 0], 1), Some([0, 2, 60, 0]));
        assert_eq!(parse(&[0xE0, 0x00, 0x40], 0), Some([6, 0, 8192, 0]));
        assert_eq!(parse(&[0xC3, 5], 0), Some([4, 3, 5, 0]));
        assert_eq!(parse(&[0x90, 60], 0), None);
        assert_eq!(parse(&[0xF8], 0), None);
    }
}
