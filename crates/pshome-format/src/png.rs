//! Minimal PNG encoder (RGBA8, no interlacing).
//!
//! glTF can embed images only as PNG or JPEG, so texturing requires a writer.
//! Compression is delegated to `miniz_oxide` (pure Rust, wasm-clean) because the
//! stored-DEFLATE variant is not viable: an outfit's textures went from 2 MB to
//! 8.2 MB with stored blocks, which is unacceptable for a browser client that
//! streams assets per outfit.
//!
//! Scanlines use filter type 0 (None). Per-row filtering plus a better
//! compressor would shrink this further; that is a later optimisation, not a
//! correctness issue.

use miniz_oxide::deflate::compress_to_vec_zlib;

const SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];

fn crc_table() -> [u32; 256] {
    let mut t = [0u32; 256];
    let mut n = 0;
    while n < 256 {
        let mut c = n as u32;
        let mut k = 0;
        while k < 8 {
            c = if c & 1 != 0 { 0xedb8_8320 ^ (c >> 1) } else { c >> 1 };
            k += 1;
        }
        t[n] = c;
        n += 1;
    }
    t
}

fn crc32(data: &[u8]) -> u32 {
    let t = crc_table();
    let mut c = 0xffff_ffffu32;
    for b in data {
        c = t[((c ^ *b as u32) & 0xff) as usize] ^ (c >> 8);
    }
    c ^ 0xffff_ffff
}

fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    let mut body = Vec::with_capacity(4 + data.len());
    body.extend_from_slice(kind);
    body.extend_from_slice(data);
    out.extend_from_slice(&body);
    out.extend_from_slice(&crc32(&body).to_be_bytes());
}

/// Encode straight RGBA8 pixels as a PNG.
///
/// # Panics
/// If `rgba` is not exactly `width * height * 4` bytes.
pub fn encode_rgba(width: u32, height: u32, rgba: &[u8]) -> Vec<u8> {
    assert_eq!(
        rgba.len(),
        width as usize * height as usize * 4,
        "pixel buffer size must be width*height*4"
    );

    let stride = width as usize * 4;
    let mut raw = Vec::with_capacity(height as usize * (stride + 1));
    for y in 0..height as usize {
        raw.push(0); // filter: None
        raw.extend_from_slice(&rgba[y * stride..(y + 1) * stride]);
    }

    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&width.to_be_bytes());
    ihdr.extend_from_slice(&height.to_be_bytes());
    ihdr.push(8); // bit depth
    ihdr.push(6); // colour type: RGBA
    ihdr.push(0); // compression
    ihdr.push(0); // filter
    ihdr.push(0); // interlace

    let mut out = Vec::with_capacity(raw.len() / 3 + 128);
    out.extend_from_slice(&SIGNATURE);
    chunk(&mut out, b"IHDR", &ihdr);
    chunk(&mut out, b"IDAT", &compress_to_vec_zlib(&raw, 6));
    chunk(&mut out, b"IEND", &[]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use miniz_oxide::inflate::decompress_to_vec_zlib;

    #[test]
    fn crc32_matches_known_value() {
        // CRC-32/ISO-HDLC of "123456789"
        assert_eq!(crc32(b"123456789"), 0xcbf4_3926);
    }

    /// Walk the chunks of an encoded PNG back to the decompressed scanlines.
    fn roundtrip(png: &[u8]) -> (u32, u32, Vec<u8>) {
        assert_eq!(&png[0..8], &SIGNATURE);
        let mut off = 8;
        let (mut w, mut h) = (0u32, 0u32);
        let mut idat = Vec::new();
        while off < png.len() {
            let len = u32::from_be_bytes([png[off], png[off + 1], png[off + 2], png[off + 3]]) as usize;
            let kind = &png[off + 4..off + 8];
            let body = &png[off + 8..off + 8 + len];
            let crc = u32::from_be_bytes([
                png[off + 8 + len],
                png[off + 9 + len],
                png[off + 10 + len],
                png[off + 11 + len],
            ]);
            let mut checked = Vec::with_capacity(4 + len);
            checked.extend_from_slice(kind);
            checked.extend_from_slice(body);
            assert_eq!(crc, crc32(&checked), "CRC mismatch on {:?}", String::from_utf8_lossy(kind));
            match kind {
                b"IHDR" => {
                    w = u32::from_be_bytes([body[0], body[1], body[2], body[3]]);
                    h = u32::from_be_bytes([body[4], body[5], body[6], body[7]]);
                    assert_eq!(body[8], 8);
                    assert_eq!(body[9], 6);
                }
                b"IDAT" => idat.extend_from_slice(body),
                b"IEND" => {}
                other => panic!("unexpected chunk {:?}", String::from_utf8_lossy(other)),
            }
            off += 12 + len;
        }
        (w, h, decompress_to_vec_zlib(&idat).expect("IDAT must inflate"))
    }

    #[test]
    fn encodes_a_valid_png_and_pixels_roundtrip() {
        let w = 4u32;
        let h = 3u32;
        let mut rgba = Vec::new();
        for i in 0..(w * h * 4) {
            rgba.push((i * 7 % 256) as u8);
        }
        let png = encode_rgba(w, h, &rgba);
        let (gw, gh, raw) = roundtrip(&png);

        assert_eq!((gw, gh), (w, h));
        let stride = w as usize * 4;
        assert_eq!(raw.len(), h as usize * (stride + 1));
        for y in 0..h as usize {
            assert_eq!(raw[y * (stride + 1)], 0, "filter byte must be None");
            let row = &raw[y * (stride + 1) + 1..(y + 1) * (stride + 1)];
            assert_eq!(row, &rgba[y * stride..(y + 1) * stride]);
        }
    }

    #[test]
    fn compresses_flat_colour_substantially() {
        let rgba = vec![128u8; 256 * 256 * 4];
        let png = encode_rgba(256, 256, &rgba);
        // A flat image must compress far below its 256 KiB raw size.
        assert!(png.len() < 2048, "flat 256x256 PNG was {} bytes", png.len());
    }

    #[test]
    #[should_panic(expected = "width*height*4")]
    fn rejects_wrong_buffer_size() {
        let _ = encode_rgba(4, 4, &[0u8; 8]);
    }
}
