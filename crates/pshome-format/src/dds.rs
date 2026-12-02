//! DDS container and DXT block decompression.
//!
//! PlayStation Home textures are overwhelmingly DXT1 (BC1) and DXT5 (BC3) at
//! 1024x1024, with occasional uncompressed 32-bit images. Only the top mip is
//! decoded: the exporter never needs the chain, and decoding it would multiply
//! memory four-fold for nothing.

const MAGIC: &[u8; 4] = b"DDS ";
const HEADER_LEN: usize = 124;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    /// BC1: 8-byte blocks, optional 1-bit alpha.
    Dxt1,
    /// BC3: 16-byte blocks, 8-byte interpolated alpha + BC1 colour.
    Dxt5,
    /// BC2: 16-byte blocks, 4-bit explicit alpha + BC1 colour.
    Dxt3,
    /// Uncompressed 32-bit BGRA / RGBA chosen by the bit masks.
    Rgba32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub format: Format,
    /// Straight RGBA8, row-major, `width * height * 4` bytes.
    pub rgba: Vec<u8>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum DdsError {
    TooShort,
    BadMagic,
    UnsupportedFourCc([u8; 4]),
    UnsupportedMasks { r: u32, g: u32, b: u32, a: u32 },
    Truncated { need: usize, have: usize },
    ZeroSize,
}

impl std::fmt::Display for DdsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DdsError::TooShort => write!(f, "file too short for a DDS header"),
            DdsError::BadMagic => write!(f, "not a DDS file"),
            DdsError::UnsupportedFourCc(c) => write!(f, "unsupported FourCC {c:?}"),
            DdsError::UnsupportedMasks { r, g, b, a } => {
                write!(f, "unsupported channel masks r={r:#x} g={g:#x} b={b:#x} a={a:#x}")
            }
            DdsError::Truncated { need, have } => write!(f, "need {need} bytes, have {have}"),
            DdsError::ZeroSize => write!(f, "zero-sized image"),
        }
    }
}

impl std::error::Error for DdsError {}

fn u32_at(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
}

/// Expand a 16-bit 5:6:5 colour to 8-bit RGB.
fn rgb565(c: u16) -> [u8; 3] {
    let r = ((c >> 11) & 0x1f) as u32;
    let g = ((c >> 5) & 0x3f) as u32;
    let b = (c & 0x1f) as u32;
    // Replicate high bits so full-scale maps to 255 rather than 248/252.
    [
        ((r << 3) | (r >> 2)) as u8,
        ((g << 2) | (g >> 4)) as u8,
        ((b << 3) | (b >> 2)) as u8,
    ]
}

fn interp(a: [u8; 3], b: [u8; 3], wa: u32, wb: u32, total: u32) -> [u8; 3] {
    [
        ((a[0] as u32 * wa + b[0] as u32 * wb) / total) as u8,
        ((a[1] as u32 * wa + b[1] as u32 * wb) / total) as u8,
        ((a[2] as u32 * wa + b[2] as u32 * wb) / total) as u8,
    ]
}

/// Decode one BC1 colour block into 16 RGBA texels.
fn decode_bc1_block(block: &[u8], out: &mut [[u8; 4]; 16], allow_alpha: bool) {
    let c0 = u16::from_le_bytes([block[0], block[1]]);
    let c1 = u16::from_le_bytes([block[2], block[3]]);
    let bits = u32::from_le_bytes([block[4], block[5], block[6], block[7]]);

    let p0 = rgb565(c0);
    let p1 = rgb565(c1);
    let mut pal = [[0u8; 4]; 4];
    pal[0] = [p0[0], p0[1], p0[2], 255];
    pal[1] = [p1[0], p1[1], p1[2], 255];
    if c0 > c1 {
        let a = interp(p0, p1, 2, 1, 3);
        let b = interp(p0, p1, 1, 2, 3);
        pal[2] = [a[0], a[1], a[2], 255];
        pal[3] = [b[0], b[1], b[2], 255];
    } else {
        let a = interp(p0, p1, 1, 1, 2);
        pal[2] = [a[0], a[1], a[2], 255];
        // 3-colour mode: index 3 is transparent black.
        pal[3] = [0, 0, 0, if allow_alpha { 0 } else { 255 }];
    }
    for i in 0..16 {
        let idx = ((bits >> (2 * i)) & 0b11) as usize;
        out[i] = pal[idx];
    }
}

/// Decode one BC3 alpha block into 16 alpha values (already expanded to RGBA w).
fn decode_bc3_alpha(block: &[u8], out: &mut [[u8; 4]; 16]) {
    let a0 = block[0] as u32;
    let a1 = block[1] as u32;
    let mut pal = [0u8; 8];
    pal[0] = a0 as u8;
    pal[1] = a1 as u8;
    if a0 > a1 {
        for i in 1..7 {
            pal[i + 1] = (((7 - i as u32) * a0 + i as u32 * a1) / 7) as u8;
        }
    } else {
        for i in 1..5 {
            pal[i + 1] = (((5 - i as u32) * a0 + i as u32 * a1) / 5) as u8;
        }
        pal[6] = 0;
        pal[7] = 255;
    }
    // 48 bits of 3-bit indices, 16 texels
    let mut bits: u64 = 0;
    for (i, b) in block[2..8].iter().enumerate() {
        bits |= (*b as u64) << (8 * i);
    }
    for i in 0..16 {
        let idx = ((bits >> (3 * i)) & 0b111) as usize;
        out[i][3] = pal[idx];
    }
}

pub fn parse(bytes: &[u8]) -> Result<Image, DdsError> {
    if bytes.len() < 4 + HEADER_LEN {
        return Err(DdsError::TooShort);
    }
    if &bytes[0..4] != MAGIC {
        return Err(DdsError::BadMagic);
    }
    let height = u32_at(bytes, 12);
    let width = u32_at(bytes, 16);
    if width == 0 || height == 0 {
        return Err(DdsError::ZeroSize);
    }
    let fourcc = [bytes[84], bytes[85], bytes[86], bytes[87]];
    let pf_flags = u32_at(bytes, 80);
    let (r_mask, g_mask, b_mask, a_mask) = (
        u32_at(bytes, 92),
        u32_at(bytes, 96),
        u32_at(bytes, 100),
        u32_at(bytes, 104),
    );

    let format = match &fourcc {
        b"DXT1" => Format::Dxt1,
        b"DXT3" => Format::Dxt3,
        b"DXT5" => Format::Dxt5,
        _ if pf_flags & 0x40 != 0 || (r_mask | g_mask | b_mask) != 0 => Format::Rgba32,
        _ => return Err(DdsError::UnsupportedFourCc(fourcc)),
    };

    let data_off = 4 + HEADER_LEN;
    let (w, h) = (width as usize, height as usize);
    let mut rgba = vec![0u8; w * h * 4];

    match format {
        Format::Dxt1 | Format::Dxt3 | Format::Dxt5 => {
            let block_bytes = if format == Format::Dxt1 { 8 } else { 16 };
            let bw = (w + 3) / 4;
            let bh = (h + 3) / 4;
            let need = bw * bh * block_bytes;
            if bytes.len() < data_off + need {
                return Err(DdsError::Truncated { need: data_off + need, have: bytes.len() });
            }
            let mut texels = [[0u8; 4]; 16];
            for by in 0..bh {
                for bx in 0..bw {
                    let off = data_off + (by * bw + bx) * block_bytes;
                    let block = &bytes[off..off + block_bytes];
                    for t in texels.iter_mut() {
                        *t = [0, 0, 0, 255];
                    }
                    let colour_block = match format {
                        Format::Dxt1 => &block[0..8],
                        Format::Dxt3 => &block[0..8],
                        _ => &block[8..16],
                    };
                    if format == Format::Dxt5 {
                        decode_bc3_alpha(&block[0..8], &mut texels);
                    } else if format == Format::Dxt3 {
                        // 4 bits per texel, little-endian nibbles
                        for i in 0..16 {
                            let byte = block[i / 2];
                            let nib = if i % 2 == 0 { byte & 0xf } else { byte >> 4 };
                            texels[i][3] = (nib as u8) * 17;
                        }
                    }
                    let mut colour = [[0u8; 4]; 16];
                    decode_bc1_block(colour_block, &mut colour, format == Format::Dxt1);
                    for i in 0..16 {
                        texels[i][0] = colour[i][0];
                        texels[i][1] = colour[i][1];
                        texels[i][2] = colour[i][2];
                        if format == Format::Dxt1 {
                            texels[i][3] = colour[i][3];
                        }
                    }
                    for ty in 0..4 {
                        for tx in 0..4 {
                            let x = bx * 4 + tx;
                            let y = by * 4 + ty;
                            if x >= w || y >= h {
                                continue;
                            }
                            let o = (y * w + x) * 4;
                            let t = texels[ty * 4 + tx];
                            rgba[o..o + 4].copy_from_slice(&t);
                        }
                    }
                }
            }
        }
        Format::Rgba32 => {
            let need = w * h * 4;
            if bytes.len() < data_off + need {
                return Err(DdsError::Truncated { need: data_off + need, have: bytes.len() });
            }
            if (r_mask, g_mask, b_mask, a_mask) != (0x00ff_0000, 0x0000_ff00, 0x0000_00ff, 0xff00_0000)
                && (r_mask, g_mask, b_mask) != (0x0000_00ff, 0x0000_ff00, 0x00ff_0000)
            {
                return Err(DdsError::UnsupportedMasks { r: r_mask, g: g_mask, b: b_mask, a: a_mask });
            }
            let bgra = r_mask == 0x00ff_0000;
            for i in 0..w * h {
                let s = data_off + i * 4;
                let (b0, b1, b2, b3) = (bytes[s], bytes[s + 1], bytes[s + 2], bytes[s + 3]);
                let texel: [u8; 4] = if bgra { [b2, b1, b0, b3] } else { [b0, b1, b2, b3] };
                rgba[i * 4..i * 4 + 4].copy_from_slice(&texel);
            }
        }
    }

    Ok(Image { width, height, format, rgba })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rgb565_expands_to_full_scale() {
        assert_eq!(rgb565(0xFFFF), [255, 255, 255]);
        assert_eq!(rgb565(0x0000), [0, 0, 0]);
        assert_eq!(rgb565(0xF800), [255, 0, 0]);
        assert_eq!(rgb565(0x07E0), [0, 255, 0]);
        assert_eq!(rgb565(0x001F), [0, 0, 255]);
    }

    #[test]
    fn bc1_four_colour_mode_has_opaque_alpha() {
        // c0 = white, c1 = black, c0 > c1 -> 4-colour mode, all alpha 255.
        let block = [0xFF, 0xFF, 0x00, 0x00, 0b11_10_01_00, 0, 0, 0];
        let mut out = [[0u8; 4]; 16];
        decode_bc1_block(&block, &mut out, true);
        assert_eq!(out[0], [255, 255, 255, 255]); // index 0
        assert_eq!(out[1], [0, 0, 0, 255]); // index 1
        assert_eq!(out[2][3], 255); // index 2 blended, opaque
        assert_eq!(out[3][3], 255); // index 3 blended, opaque
    }

    #[test]
    fn bc1_three_colour_mode_makes_index3_transparent() {
        // c0 = black, c1 = white, c0 <= c1 -> 3-colour + transparent
        let block = [0x00, 0x00, 0xFF, 0xFF, 0b11_00_00_00, 0, 0, 0];
        let mut out = [[0u8; 4]; 16];
        decode_bc1_block(&block, &mut out, true);
        assert_eq!(out[3][3], 0);
        assert_eq!(out[0][3], 255);
    }

    #[test]
    fn bc3_alpha_eight_value_mode() {
        // a0 > a1 selects the 8-value interpolation mode.
        let mut block = [0u8; 8];
        block[0] = 255; // a0
        block[1] = 0; // a1
        // 3-bit indices: texel0 = 0, texel1 = 1, texel7 = 7
        let mut bits: u64 = 0;
        bits |= 0 << (3 * 0);
        bits |= 1 << (3 * 1);
        bits |= 7 << (3 * 7);
        for i in 0..6 {
            block[2 + i] = ((bits >> (8 * i)) & 0xff) as u8;
        }
        let mut out = [[0u8; 4]; 16];
        decode_bc3_alpha(&block, &mut out);
        assert_eq!(out[0][3], 255, "index 0 is a0");
        assert_eq!(out[1][3], 0, "index 1 is a1");
        // index 7 -> (1*255 + 6*0) / 7 = 36
        assert_eq!(out[7][3], 36, "index 7 is the last interpolation");
        assert_eq!(out[2][3], 255, "unused texels default to index 0");
    }

    #[test]
    fn bc3_alpha_six_value_mode_has_zero_and_full() {
        let mut block = [0u8; 8];
        block[0] = 10; // a0 <= a1 -> 6-value mode
        block[1] = 200;
        block[2] = 0b0000_0111; // texel0 = 7
        let mut out = [[0u8; 4]; 16];
        decode_bc3_alpha(&block, &mut out);
        assert_eq!(out[0][3], 255, "index 7 is fully opaque");
    }

    #[test]
    fn rejects_non_dds() {
        assert_eq!(parse(&[0u8; 200]), Err(DdsError::BadMagic));
        assert_eq!(parse(&[0u8; 8]), Err(DdsError::TooShort));
    }

    fn synth_header(w: u32, h: u32, fourcc: &[u8; 4]) -> Vec<u8> {
        let mut v = vec![0u8; 128];
        v[0..4].copy_from_slice(MAGIC);
        v[4..8].copy_from_slice(&124u32.to_le_bytes());
        v[12..16].copy_from_slice(&h.to_le_bytes());
        v[16..20].copy_from_slice(&w.to_le_bytes());
        v[76..80].copy_from_slice(&32u32.to_le_bytes());
        v[84..88].copy_from_slice(fourcc);
        v
    }

    #[test]
    fn decodes_a_dxt1_image() {
        let mut d = synth_header(4, 4, b"DXT1");
        // one block: c0 white, c1 black, all indices 0
        d.extend_from_slice(&[0xFF, 0xFF, 0x00, 0x00, 0, 0, 0, 0]);
        let img = parse(&d).unwrap();
        assert_eq!((img.width, img.height, img.format), (4, 4, Format::Dxt1));
        assert_eq!(&img.rgba[0..4], &[255, 255, 255, 255]);
        assert_eq!(img.rgba.len(), 4 * 4 * 4);
    }

    #[test]
    fn decodes_a_dxt5_image_with_alpha() {
        let mut d = synth_header(4, 4, b"DXT5");
        // alpha block: a0=255, a1=0, all indices 0 -> alpha 255
        let mut blk = [0u8; 16];
        blk[0] = 255;
        blk[1] = 0;
        blk[8..12].copy_from_slice(&[0xFF, 0xFF, 0x00, 0x00]);
        d.extend_from_slice(&blk);
        let img = parse(&d).unwrap();
        assert_eq!(img.format, Format::Dxt5);
        assert_eq!(img.rgba[3], 255);
    }

    #[test]
    fn rejects_truncated_block_data() {
        let mut d = synth_header(64, 64, b"DXT1");
        d.extend_from_slice(&[0u8; 8]); // needs 256 blocks
        assert!(matches!(parse(&d), Err(DdsError::Truncated { .. })));
    }
}
