//! The OSC codec and an OSC score file, through the core's one encoder and
//! one decoder.
//!
//! A message's arguments cross as a **typed flat buffer**: the type tags, one
//! ASCII byte per argument, and the arguments in order, little-endian, each at
//! its OSC width -- `i` an `i32`, `h` an `i64`, `f` an `f32`, `d` an `f64`, `t`
//! an `f64` of Unix seconds, `s` and `b` a `u32` byte count and the bytes, and
//! `N`, `T` and `F` nothing. A caller packs that in one call of its language's
//! own packer, and the core writes the OSC: the tag string, the padding, the
//! byte order. A decoded packet comes back in the same form.
//!
//! Every call answers by size-then-fill ([`out`]); an answer of 0 is a refusal
//! (no OSC packet and no decoded answer is empty).

use clausters_core::wire::osc::{self, OscMessage, OscPacket, OscTime, OscType};

use super::*;

/// The typed flat arguments `tags` and `values` describe, as the core's.
fn arguments(tags: &[u8], values: &[u8]) -> Option<Vec<OscType>> {
    let mut at = 0usize;
    let mut take = |n: usize| {
        let bytes = values.get(at..at.checked_add(n)?)?;
        at += n;
        Some(bytes)
    };
    let mut args = Vec::with_capacity(tags.len());
    for &tag in tags {
        args.push(match tag {
            b'i' => OscType::Int(i32::from_le_bytes(take(4)?.try_into().ok()?)),
            b'h' => OscType::Long(i64::from_le_bytes(take(8)?.try_into().ok()?)),
            b'f' => OscType::Float(f32::from_le_bytes(take(4)?.try_into().ok()?)),
            b'd' => OscType::Double(f64::from_le_bytes(take(8)?.try_into().ok()?)),
            b's' | b'b' => {
                let n = u32::from_le_bytes(take(4)?.try_into().ok()?) as usize;
                let bytes = take(n)?;
                if tag == b's' {
                    OscType::String(std::str::from_utf8(bytes).ok()?.to_string())
                } else {
                    OscType::Blob(bytes.to_vec())
                }
            }
            _ => return None,
        });
    }
    (at == values.len()).then_some(args)
}

/// One decoded message appended in the flat form: its time (`NaN` for none),
/// its address, its tags and its arguments.
fn flat(message: &OscMessage, time: Option<f64>, out: &mut Vec<u8>) {
    let bytes = |out: &mut Vec<u8>, b: &[u8]| {
        out.extend_from_slice(&(b.len() as u32).to_le_bytes());
        out.extend_from_slice(b);
    };
    out.extend_from_slice(&time.unwrap_or(f64::NAN).to_le_bytes());
    bytes(out, message.addr.as_bytes());
    let mut tags = Vec::with_capacity(message.args.len());
    let mut values = Vec::new();
    for arg in &message.args {
        tags.push(match arg {
            OscType::Int(v) => {
                values.extend_from_slice(&v.to_le_bytes());
                b'i'
            }
            OscType::Long(v) => {
                values.extend_from_slice(&v.to_le_bytes());
                b'h'
            }
            OscType::Float(v) => {
                values.extend_from_slice(&v.to_le_bytes());
                b'f'
            }
            OscType::Double(v) => {
                values.extend_from_slice(&v.to_le_bytes());
                b'd'
            }
            OscType::Time(t) => {
                values.extend_from_slice(&osc::ntp_to_unix(*t).to_le_bytes());
                b't'
            }
            OscType::String(s) => {
                bytes(&mut values, s.as_bytes());
                b's'
            }
            OscType::Blob(b) => {
                bytes(&mut values, b);
                b'b'
            }
            OscType::Bool(true) => b'T',
            OscType::Bool(false) => b'F',
            // The rest (nil, and the types this project's wire never carries:
            // infinitum, a char, a color, a MIDI message, an array) read as
            // nothing, as the page's decoder reads them.
            _ => b'N',
        });
    }
    bytes(out, &tags);
    out.extend_from_slice(&values);
}

/// The `n` packets `data` holds back to back, `lens[i]` bytes each.
///
/// # Safety
/// `data` must be readable for `data_len` bytes and `lens` for `n` entries.
unsafe fn packets<'a>(
    data: *const u8,
    data_len: usize,
    lens: *const usize,
    n: usize,
) -> Option<Vec<&'a [u8]>> {
    if n == 0 {
        return Some(Vec::new());
    }
    if data.is_null() || lens.is_null() {
        return None;
    }
    // SAFETY: the caller guarantees both reads.
    let (data, lens) = unsafe {
        (
            std::slice::from_raw_parts(data, data_len),
            std::slice::from_raw_parts(lens, n),
        )
    };
    let mut at = 0usize;
    let mut out = Vec::with_capacity(n);
    for &len in lens {
        out.push(data.get(at..at.checked_add(len)?)?);
        at += len;
    }
    (at == data.len()).then_some(out)
}

/// A slice from a pointer and a length, empty for a null pointer.
///
/// # Safety
/// `ptr` must be null or readable for `len` bytes.
unsafe fn slice<'a>(ptr: *const u8, len: usize) -> &'a [u8] {
    if ptr.is_null() || len == 0 {
        &[]
    } else {
        // SAFETY: forwarded from this function's contract.
        unsafe { std::slice::from_raw_parts(ptr, len) }
    }
}

/// **Encodes one OSC message**: the address (`addr_len` bytes of UTF-8) and
/// the arguments as typed flat data (the module's form, tags `i h f d s b`).
/// Returns the packet's byte count, written to `out` when it fits; 0 refuses
/// an address or a string that is not UTF-8, a tag of another type, and
/// values that are not the tags' arguments exactly.
///
/// # Safety
/// `addr`, `tags` and `values` must be readable for their lengths (or null
/// with a length of 0), and `out` null or writable for `out_cap` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn clausters_core_osc_encode_message(
    addr: *const u8,
    addr_len: usize,
    tags: *const u8,
    tags_len: usize,
    values: *const u8,
    values_len: usize,
    out: *mut u8,
    out_cap: usize,
) -> usize {
    out::caught(0, || {
        // SAFETY: the caller guarantees each read.
        let (addr, tags, values) = unsafe {
            (
                slice(addr, addr_len),
                slice(tags, tags_len),
                slice(values, values_len),
            )
        };
        let Ok(addr) = std::str::from_utf8(addr) else {
            return 0;
        };
        let Some(args) = arguments(tags, values) else {
            return 0;
        };
        let Ok(packet) = osc::encode(&OscPacket::Message(osc::message(addr, args))) else {
            return 0;
        };
        // SAFETY: forwarded from this function's contract.
        unsafe { out::fill(&packet, out, out_cap) }
    })
}

/// **A bundle stamped at `timetag`** (the 64 NTP bits, as
/// [`clausters_core_unix_to_ntp`] or [`clausters_core_ntp_timetag`] pack
/// them; `1` is the immediate tag) **of `n` packets already encoded**, held
/// back to back in `data`, `lens[i]` bytes each, framed as they are
/// (`clausters_core::wire::osc::bundle_of`). Returns the bundle's byte count,
/// written to `out` when it fits; 0 refuses lengths that do not add up to
/// `data_len`.
///
/// # Safety
/// `data` must be readable for `data_len` bytes and `lens` for `n` entries
/// (either may be null when `n` is 0), and `out` null or writable for
/// `out_cap` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn clausters_core_osc_encode_bundle(
    timetag: u64,
    data: *const u8,
    data_len: usize,
    lens: *const usize,
    n: usize,
    out: *mut u8,
    out_cap: usize,
) -> usize {
    out::caught(0, || {
        // SAFETY: forwarded from this function's contract.
        let Some(packets) = (unsafe { packets(data, data_len, lens, n) }) else {
            return 0;
        };
        let time = OscTime {
            seconds: (timetag >> 32) as u32,
            fractional: timetag as u32,
        };
        let bundle = osc::bundle_of(time, &packets);
        // SAFETY: forwarded from this function's contract.
        unsafe { out::fill(&bundle, out, out_cap) }
    })
}

/// **Decodes one OSC packet** through the core's one decoder, into every
/// message it holds, in order, with the time of the bundle that held it
/// (`clausters_core::wire::osc::timed_messages`). The answer: a `u32` count of
/// messages, then each as its time (an `f64` of Unix seconds, `NaN` for a
/// bare message and an immediate bundle), its address and its tags (each a
/// `u32` byte count and the bytes) and its arguments in the module's typed
/// flat form; everything little-endian. Returns the answer's byte count,
/// written to `out` when it fits; 0 refuses a packet that does not decode.
///
/// # Safety
/// `bytes` must be readable for `len` bytes, and `out` null or writable for
/// `out_cap` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn clausters_core_osc_decode_packet(
    bytes: *const u8,
    len: usize,
    out: *mut u8,
    out_cap: usize,
) -> usize {
    out::caught(0, || {
        // SAFETY: the caller guarantees the read.
        let bytes = unsafe { slice(bytes, len) };
        let Ok(messages) = osc::timed_messages(bytes) else {
            return 0;
        };
        let mut answer = (messages.len() as u32).to_le_bytes().to_vec();
        for (message, time) in &messages {
            flat(message, *time, &mut answer);
        }
        // SAFETY: forwarded from this function's contract.
        unsafe { out::fill(&answer, out, out_cap) }
    })
}

/// **Frames `n` encoded bundles into an OSC score file**, each after its byte
/// count, in the order of their times (`times[i]`, seconds from the start of
/// the render; stable, so two at one instant keep theirs): the bundles held
/// back to back in `data`, `lens[i]` bytes each
/// (`clausters_core::wire::osc::score::frame`). Returns the file's byte count,
/// written to `out` when it fits; an empty score is 0 bytes, so 0 is also
/// the refusal of lengths that do not add up to `data_len`.
///
/// # Safety
/// `times` and `lens` must be readable for `n` entries and `data` for
/// `data_len` bytes (any may be null when `n` is 0), and `out` null or
/// writable for `out_cap` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn clausters_core_osc_score(
    times: *const f64,
    data: *const u8,
    data_len: usize,
    lens: *const usize,
    n: usize,
    out: *mut u8,
    out_cap: usize,
) -> usize {
    out::caught(0, || {
        // SAFETY: forwarded from this function's contract.
        let Some(bundles) = (unsafe { packets(data, data_len, lens, n) }) else {
            return 0;
        };
        let times: &[f64] = if n == 0 || times.is_null() {
            &[]
        } else {
            // SAFETY: the caller guarantees `times` is readable for `n`.
            unsafe { std::slice::from_raw_parts(times, n) }
        };
        if times.len() != bundles.len() {
            return 0;
        }
        let file = osc::score::frame(times.iter().copied().zip(bundles));
        // SAFETY: forwarded from this function's contract.
        unsafe { out::fill(&file, out, out_cap) }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(f: impl Fn(*mut u8, usize) -> usize) -> Option<Vec<u8>> {
        let need = f(std::ptr::null_mut(), 0);
        if need == 0 {
            return None;
        }
        let mut out = vec![0u8; need];
        assert_eq!(f(out.as_mut_ptr(), need), need);
        Some(out)
    }

    fn encode(addr: &str, tags: &[u8], values: &[u8]) -> Option<Vec<u8>> {
        call(|out, cap| unsafe {
            clausters_core_osc_encode_message(
                addr.as_ptr(),
                addr.len(),
                tags.as_ptr(),
                tags.len(),
                values.as_ptr(),
                values.len(),
                out,
                cap,
            )
        })
    }

    /// The flat arguments are the core's message, byte for byte.
    #[test]
    fn a_message_is_the_encoders() {
        let mut values = Vec::new();
        values.extend_from_slice(&7i32.to_le_bytes());
        values.extend_from_slice(&(1i64 << 40).to_le_bytes());
        values.extend_from_slice(&0.5f32.to_le_bytes());
        values.extend_from_slice(&0.25f64.to_le_bytes());
        values.extend_from_slice(&2u32.to_le_bytes());
        values.extend_from_slice(b"hi");
        values.extend_from_slice(&3u32.to_le_bytes());
        values.extend_from_slice(&[1, 2, 3]);
        let packet = encode("/m", b"ihfdsb", &values).unwrap();
        let expected = osc::encode(&OscPacket::Message(osc::message(
            "/m",
            vec![
                OscType::Int(7),
                OscType::Long(1 << 40),
                OscType::Float(0.5),
                OscType::Double(0.25),
                OscType::String("hi".into()),
                OscType::Blob(vec![1, 2, 3]),
            ],
        )))
        .unwrap();
        assert_eq!(packet, expected);
        assert_eq!(encode("/m", b"", b"").unwrap(), b"/m\0\0,\0\0\0");
        // a short value, a stray byte, an unknown tag
        assert!(encode("/m", b"i", &[0, 0]).is_none());
        assert!(encode("/m", b"", &[0]).is_none());
        assert!(encode("/m", b"x", b"").is_none());
    }

    /// A decoded bundle reads back in the flat form, and a bundle of encoded
    /// packets and a score of encoded bundles are the core's.
    #[test]
    fn a_bundle_decodes_into_the_flat_form() {
        let a = encode("/a", b"i", &5i32.to_le_bytes()).unwrap();
        let b = encode("/b", b"", b"").unwrap();
        let data = [a.as_slice(), b.as_slice()].concat();
        let lens = [a.len(), b.len()];
        let bits = clausters_core_unix_to_ntp(1_700_000_000.5);
        let bundle = call(|out, cap| unsafe {
            clausters_core_osc_encode_bundle(
                bits,
                data.as_ptr(),
                data.len(),
                lens.as_ptr(),
                2,
                out,
                cap,
            )
        })
        .unwrap();
        let answer = call(|out, cap| unsafe {
            clausters_core_osc_decode_packet(bundle.as_ptr(), bundle.len(), out, cap)
        })
        .unwrap();
        let mut expected = 2u32.to_le_bytes().to_vec();
        for (addr, tags, values) in [("/a", &b"i"[..], &5i32.to_le_bytes()[..]), ("/b", b"", b"")] {
            expected.extend_from_slice(&1_700_000_000.5f64.to_le_bytes());
            expected.extend_from_slice(&(addr.len() as u32).to_le_bytes());
            expected.extend_from_slice(addr.as_bytes());
            expected.extend_from_slice(&(tags.len() as u32).to_le_bytes());
            expected.extend_from_slice(tags);
            expected.extend_from_slice(values);
        }
        assert_eq!(answer, expected);

        let times = [2.0, 1.0];
        let blens = [bundle.len(), bundle.len()];
        let both = [bundle.as_slice(), bundle.as_slice()].concat();
        let file = call(|out, cap| unsafe {
            clausters_core_osc_score(
                times.as_ptr(),
                both.as_ptr(),
                both.len(),
                blens.as_ptr(),
                2,
                out,
                cap,
            )
        })
        .unwrap();
        assert_eq!(
            file,
            osc::score::frame([(2.0, bundle.as_slice()), (1.0, bundle.as_slice())])
        );
        let refused = unsafe {
            clausters_core_osc_decode_packet(b"nope".as_ptr(), 4, std::ptr::null_mut(), 0)
        };
        assert_eq!(refused, 0);
    }
}
