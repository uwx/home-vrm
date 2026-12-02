//! `AGF` — the greyscale layer format the character-creator's texture generator
//! composites onto a face (the eyebrows, in `…/HEAD/TEXGEN/*.AGF`).
//!
//! It is a palettised image, run-length coded in strips of four rows. All integers
//! are big-endian:
//!
//! ```text
//! 0   "AGF\0"
//! 4   u32 width
//! 8   u32 height          (a multiple of 4)
//! 12  u32 palette count   (256)
//! 16  palette             count × 4 bytes, A R G B
//! ..  chunk size table    (height / 4) × u16, padded to a 16-byte boundary
//! ..  chunks              each holds 4 × width palette indices
//! ```
//!
//! Each chunk is PackBits-like: a byte with the high bit set is a run (`b & 0x7f`
//! copies of the next byte); otherwise it is a literal of `b` bytes that follow.
//! A chunk is padded with zero bytes to a 16-byte multiple, and its size in the
//! table includes that padding.
//!
//! The palette is a greyscale ramp (`0` below index 56, rising to `0xd0`), so the
//! image is a mask: the red channel is the layer's coverage.

const MAGIC: &[u8; 4] = b"AGF\0";
const ROWS_PER_CHUNK: usize = 4;
const MAX_DIM: u32 = 8192;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Agf {
    pub width: u32,
    pub height: u32,
    /// `[A, R, G, B]` per entry.
    pub palette: Vec<[u8; 4]>,
    /// `width × height` palette indices, row-major.
    pub indices: Vec<u8>,
}

fn be32(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

pub fn parse(b: &[u8]) -> Result<Agf, String> {
    if b.len() < 16 || &b[..4] != MAGIC {
        return Err("not an AGF file".into());
    }
    let width = be32(b, 4).ok_or("truncated header")?;
    let height = be32(b, 8).ok_or("truncated header")?;
    let npal = be32(b, 12).ok_or("truncated header")? as usize;
    if width == 0 || height == 0 || width > MAX_DIM || height > MAX_DIM {
        return Err(format!("unreasonable size {width}x{height}"));
    }
    if height as usize % ROWS_PER_CHUNK != 0 {
        return Err(format!("height {height} is not a multiple of {ROWS_PER_CHUNK}"));
    }
    if npal == 0 || npal > 256 {
        return Err(format!("palette of {npal} entries"));
    }
    let pal_end = 16 + npal * 4;
    let pal_bytes = b.get(16..pal_end).ok_or("truncated palette")?;
    let palette: Vec<[u8; 4]> = pal_bytes.chunks_exact(4).map(|c| [c[0], c[1], c[2], c[3]]).collect();

    let payload = &b[pal_end..];
    let w = width as usize;
    let nchunks = height as usize / ROWS_PER_CHUNK;
    let table_len = (nchunks * 2 + 15) & !15;
    if payload.len() < table_len {
        return Err("truncated chunk table".into());
    }

    let mut indices = Vec::with_capacity(w * height as usize);
    let mut pos = table_len;
    for c in 0..nchunks {
        let size = u16::from_be_bytes([payload[c * 2], payload[c * 2 + 1]]) as usize;
        let chunk = payload.get(pos..pos + size).ok_or_else(|| format!("chunk {c} runs past the file"))?;
        pos += size;

        let want = indices.len() + ROWS_PER_CHUNK * w;
        let mut i = 0;
        while indices.len() < want {
            let t = *chunk.get(i).ok_or_else(|| format!("chunk {c} ends early"))?;
            i += 1;
            let n = (t & 0x7f) as usize;
            if t & 0x80 != 0 {
                let v = *chunk.get(i).ok_or_else(|| format!("chunk {c}: run has no value"))?;
                i += 1;
                indices.resize(indices.len() + n, v);
            } else {
                let lit = chunk.get(i..i + n).ok_or_else(|| format!("chunk {c}: literal overruns"))?;
                indices.extend_from_slice(lit);
                i += n;
            }
        }
        if indices.len() != want {
            return Err(format!("chunk {c} decodes to {} pixels, expected {}", indices.len() - (want - ROWS_PER_CHUNK * w), ROWS_PER_CHUNK * w));
        }
    }
    Ok(Agf { width, height, palette, indices })
}

impl Agf {
    /// Coverage per pixel, 0–255: the palette's red channel.
    pub fn alpha(&self) -> Vec<u8> {
        self.indices
            .iter()
            .map(|&i| self.palette.get(i as usize).map(|p| p[1]).unwrap_or(0))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Encode `pixels` (a whole number of 4-row strips) the way the format stores it.
    fn encode(width: u32, height: u32, pal: &[[u8; 4]], pixels: &[u8]) -> Vec<u8> {
        let w = width as usize;
        let mut chunks: Vec<Vec<u8>> = Vec::new();
        for strip in pixels.chunks(ROWS_PER_CHUNK * w) {
            let mut out = Vec::new();
            let mut i = 0;
            while i < strip.len() {
                // Prefer a run when one exists, otherwise gather a literal.
                let mut run = 1;
                while i + run < strip.len() && strip[i + run] == strip[i] && run < 127 {
                    run += 1;
                }
                if run >= 3 {
                    out.extend_from_slice(&[0x80 | run as u8, strip[i]]);
                    i += run;
                } else {
                    let mut end = i + 1;
                    while end < strip.len() && end - i < 127 {
                        let mut r = 1;
                        while end + r < strip.len() && strip[end + r] == strip[end] {
                            r += 1;
                        }
                        if r >= 3 {
                            break;
                        }
                        end += 1;
                    }
                    out.push((end - i) as u8);
                    out.extend_from_slice(&strip[i..end]);
                    i = end;
                }
            }
            while out.len() % 16 != 0 {
                out.push(0);
            }
            chunks.push(out);
        }
        let mut b = Vec::new();
        b.extend_from_slice(b"AGF\0");
        b.extend_from_slice(&width.to_be_bytes());
        b.extend_from_slice(&height.to_be_bytes());
        b.extend_from_slice(&(pal.len() as u32).to_be_bytes());
        for p in pal {
            b.extend_from_slice(p);
        }
        let mut table = Vec::new();
        for c in &chunks {
            table.extend_from_slice(&(c.len() as u16).to_be_bytes());
        }
        while table.len() % 16 != 0 {
            table.push(0);
        }
        b.extend_from_slice(&table);
        for c in &chunks {
            b.extend_from_slice(c);
        }
        b
    }

    fn ramp() -> Vec<[u8; 4]> {
        (0..256).map(|i| [0xff, i as u8, i as u8, i as u8]).collect()
    }

    #[test]
    fn a_literal_and_a_run_decode_to_the_right_pixels() {
        // 8x4 = 32 pixels: 8 of 1, then 3 literals, then 21 of 0.
        let mut px = vec![1u8; 8];
        px.extend_from_slice(&[7, 9, 5]);
        px.extend(vec![0u8; 21]);
        let a = parse(&encode(8, 4, &ramp(), &px)).unwrap();
        assert_eq!((a.width, a.height), (8, 4));
        assert_eq!(a.indices, px);
    }

    #[test]
    fn every_chunk_is_independent_so_a_multi_strip_image_roundtrips() {
        // 16x16, pseudo-random with long runs, to cross strip boundaries.
        let mut s = 12345u32;
        let px: Vec<u8> = (0..16 * 16)
            .map(|i| {
                s = s.wrapping_mul(1664525).wrapping_add(1013904223);
                if (i / 7) % 3 == 0 { 0 } else { (s >> 24) as u8 }
            })
            .collect();
        let a = parse(&encode(16, 16, &ramp(), &px)).unwrap();
        assert_eq!(a.indices, px);
    }

    #[test]
    fn alpha_is_the_palette_red_channel() {
        let mut pal = ramp();
        pal[3] = [0xff, 200, 1, 2];
        let a = parse(&encode(4, 4, &pal, &[3u8; 16])).unwrap();
        assert!(a.alpha().iter().all(|&v| v == 200));
    }

    #[test]
    fn an_index_past_the_palette_is_transparent_not_a_panic() {
        let a = Agf { width: 1, height: 1, palette: vec![[0xff, 9, 9, 9]], indices: vec![5] };
        assert_eq!(a.alpha(), vec![0]);
    }

    #[test]
    fn malformed_files_are_rejected_without_panicking() {
        assert!(parse(b"").is_err());
        assert!(parse(b"NOPE0000000000000000").is_err());
        let good = encode(8, 4, &ramp(), &[2u8; 32]);
        // Every truncation must fail cleanly (or, for trailing padding, succeed).
        for cut in 0..good.len() {
            let _ = parse(&good[..cut]);
        }
        let mut bad_h = good.clone();
        bad_h[8..12].copy_from_slice(&6u32.to_be_bytes());
        assert!(parse(&bad_h).unwrap_err().contains("multiple of 4"));
        let mut huge = good.clone();
        huge[4..8].copy_from_slice(&0x7fff_ffffu32.to_be_bytes());
        assert!(parse(&huge).unwrap_err().contains("unreasonable"));
        let mut bad_pal = good.clone();
        bad_pal[12..16].copy_from_slice(&0u32.to_be_bytes());
        assert!(parse(&bad_pal).is_err());
    }

    /// A run that would overshoot its strip must be an error, not a silent
    /// misalignment of every following row.
    #[test]
    fn a_chunk_that_overruns_its_strip_is_rejected() {
        let mut b = encode(8, 4, &ramp(), &[1u8; 32]);
        // The strip is one run: [0x80|32? capped at 127] => 0xa0 0x01. Make it 100.
        let at = b.windows(2).position(|w| w == [0xa0, 0x01]).expect("run token");
        b[at] = 0x80 | 100;
        assert!(parse(&b).is_err());
    }
}
