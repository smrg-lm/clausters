//! **A picture as a PNG file**: what a window's capture (`/gui_capture`) is
//! written as, by the `png` crate the host already reads pictures with
//! (`host::picture`), so the format is written and read by one library.
//!
//! Pure: it compiles to wasm with the rest of the core, since a page writes
//! its captures into its own storage.

/// **Encodes `rgba` as a PNG of `width` by `height`**: eight bits per channel,
/// with alpha, rows top to bottom and `4 * width` bytes each, compressed
/// fast, since a capture is read once and its size matters less than the
/// time it takes. Empty for a picture the format cannot hold (no pixels on
/// a side), which is said.
///
/// Panics when `rgba` is not exactly that long -- a caller that read back a
/// texture knows its size, so a mismatch is a bug in the caller.
pub fn encode_rgba(width: u32, height: u32, rgba: &[u8]) -> Vec<u8> {
    assert_eq!(
        rgba.len(),
        width as usize * 4 * height as usize,
        "the pixels are not {width}x{height} RGBA"
    );
    let mut out = Vec::new();
    let written = (|| {
        let mut encoder = ::png::Encoder::new(&mut out, width, height);
        encoder.set_color(::png::ColorType::Rgba);
        encoder.set_depth(::png::BitDepth::Eight);
        encoder.set_compression(::png::Compression::Fast);
        let mut writer = encoder.write_header()?;
        writer.write_image_data(rgba)?;
        writer.finish()
    })();
    if let Err(e) = written {
        crate::host::diag::warn!("a {width}x{height} picture is not written as a PNG: {e}");
        return Vec::new();
    }
    out
}

/// **Reads back a PNG kept on disk** as `(width, height, rgba)`, `None` for
/// anything that is not one: what a test reads a reference picture with,
/// through the host's one reader of pictures.
#[cfg(test)]
pub(crate) fn decode_stored(png: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    crate::host::picture::decode(png).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// **What this module writes, it reads back**, the reader a reference
    /// picture is compared with.
    #[test]
    fn a_written_picture_decodes_to_its_pixels() {
        let rgba: Vec<u8> = (0..300 * 200 * 4).map(|n| (n * 7) as u8).collect();
        let png = encode_rgba(300, 200, &rgba);
        assert_eq!(decode_stored(&png), Some((300, 200, rgba)));
        assert_eq!(decode_stored(b"not a picture"), None);
    }
}
