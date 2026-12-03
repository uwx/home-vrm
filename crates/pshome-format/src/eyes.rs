//! Iris colour.
//!
//! The character creator offers six eye colours, `Generic01_eye_{bluedark,
//! bluelight,browndark,brownlight,brownmid,greenmid}_C.dds`, each its own
//! hand-painted 64x64 texture. The depot has only `browndark`; the other five are
//! in the game install's `COREDATA.BAR` and differ from a recolour of `browndark`
//! in structure (the hazel iris has several tones, not one hue). Using them needs
//! a BAR reader, which this tool does not have yet.
//!
//! So an iris colour here is a recolour of the one texture the depot gives us, and
//! an approximation. It keeps the iris's own fibre and shading structure and
//! replaces its mean colour, inside the iris disc only; the sclera, veins and pupil
//! darkness are untouched. `browndark` is the identity, so the default is the
//! game's own texture.
//!
//! Colours are given as the *apparent* iris colour. The texture's iris is dark
//! (mean about 36,14,11) and the engine's lighting brightens it, so the texture
//! mean is the requested colour times [`GAIN`].

/// The texture the heads' eye material names.
pub const IRIS_TEXTURE: &str = "generic01_eye_browndark_c.dds";

/// Texture iris mean = requested apparent colour x this. Chosen so that the
/// original iris (mean 36,14,11) corresponds to an apparent 90,35,27.
pub const GAIN: f32 = 0.4;

/// Iris geometry of the 64x64 map, as fractions of its width: the iris disc is
/// centred on the texture and 13.1 px (of 64) in radius, with the pupil inside
/// it. Measured on `generic01_eye_browndark_c.dds`.
const IRIS_RADIUS: f32 = 13.1 / 64.0;
const PUPIL_RADIUS: f32 = 4.8 / 64.0;
/// Anti-aliasing at the iris edge.
const EDGE: f32 = 0.8 / 64.0;

/// The creator's six eye colours as apparent colours, sRGB 0-255. `None` is the
/// original texture. Except for `browndark`, these are guesses from the names, and
/// they are poor ones: the game's real textures (in `COREDATA.BAR`, not the depot)
/// show `brownlight` is a multi-tone hazel and `bluelight` a grey-blue.
pub const PRESETS: &[(&str, Option<[u8; 3]>)] = &[
    ("browndark", None),
    ("brownmid", Some([130, 80, 40])),
    ("brownlight", Some([165, 115, 65])),
    ("bluedark", Some([50, 85, 135])),
    ("bluelight", Some([110, 160, 210])),
    ("greenmid", Some([80, 130, 75])),
];

/// The apparent colour to show for a preset: its colour, or the original's.
pub fn swatch(preset: &(&str, Option<[u8; 3]>)) -> [u8; 3] {
    preset.1.unwrap_or([90, 35, 27])
}

/// Whether `texture` is the iris map the recolour applies to.
pub fn is_iris_map(texture: &str) -> bool {
    crate::shared::basename(texture) == IRIS_TEXTURE
}

fn luma(p: &[u8]) -> f32 {
    0.299 * p[0] as f32 + 0.587 * p[1] as f32 + 0.114 * p[2] as f32
}

/// Recolour the iris of an RGBA8 eye map to the apparent colour `colour`
/// (sRGB 0-255). A map whose iris has no brightness to scale, or a buffer that is
/// too short, is left alone.
pub fn recolour(rgba: &mut [u8], width: usize, height: usize, colour: [f32; 3]) {
    if width == 0 || height == 0 || rgba.len() < width * height * 4 {
        return;
    }
    let (w, h) = (width as f32, height as f32);
    let (cx, cy) = ((w - 1.0) / 2.0, (h - 1.0) / 2.0);
    let (r_iris, r_pupil, edge) = (IRIS_RADIUS * w, PUPIL_RADIUS * w, (EDGE * w).max(0.5));
    let dist = |x: usize, y: usize| ((x as f32 - cx).powi(2) + (y as f32 - cy).powi(2)).sqrt();

    // The iris's own mean brightness, excluding the pupil and the edge.
    let (mut sum, mut n) = (0.0f32, 0u32);
    for y in 0..height {
        for x in 0..width {
            let d = dist(x, y);
            if d > r_pupil * 1.25 && d < r_iris - edge {
                sum += luma(&rgba[(y * width + x) * 4..]);
                n += 1;
            }
        }
    }
    if n == 0 || sum / (n as f32) < 1.0 {
        return;
    }
    let l_ref = sum / n as f32;
    let target = colour.map(|c| c.clamp(0.0, 255.0) * GAIN);

    for y in 0..height {
        for x in 0..width {
            let mut wgt = ((r_iris + edge * 0.5 - dist(x, y)) / edge).clamp(0.0, 1.0);
            if wgt == 0.0 {
                continue;
            }
            let px = &mut rgba[(y * width + x) * 4..][..3];
            let k = luma(px) / l_ref;
            // The iris is dark. An anti-aliased edge pixel that is mostly sclera is
            // many times brighter than the iris mean, and scaling it would draw a
            // bright coloured halo; such a pixel is not iris, so it keeps its value.
            wgt *= 1.0 - (k - 2.0).clamp(0.0, 1.0);
            if wgt == 0.0 {
                continue;
            }
            for c in 0..3 {
                let new = (target[c] * k).clamp(0.0, 255.0);
                px[c] = (px[c] as f32 * (1.0 - wgt) + new * wgt).round() as u8;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 64x64 eye: a reddish-brown iris with a black pupil on a pale sclera, in
    /// the measured geometry, with a little shading so structure can be checked.
    fn eye() -> Vec<u8> {
        let mut img = vec![0u8; 64 * 64 * 4];
        for y in 0..64 {
            for x in 0..64 {
                let d = (((x as f32 - 31.5).powi(2)) + ((y as f32 - 31.5).powi(2))).sqrt();
                let px = &mut img[(y * 64 + x) * 4..][..4];
                let c = if d < 4.8 {
                    [0, 0, 0]
                } else if d < 13.1 {
                    // Fibre shading: brighter toward the rim.
                    let s = 0.6 + 0.8 * (d - 4.8) / 8.3;
                    [(36.0 * s) as u8, (14.0 * s) as u8, (11.0 * s) as u8]
                } else {
                    [170, 160, 150]
                };
                px.copy_from_slice(&[c[0], c[1], c[2], 255]);
            }
        }
        img
    }

    fn annulus_mean(img: &[u8]) -> [f32; 3] {
        let (mut s, mut n) = ([0f32; 3], 0f32);
        for y in 0..64 {
            for x in 0..64 {
                let d = (((x as f32 - 31.5).powi(2)) + ((y as f32 - 31.5).powi(2))).sqrt();
                if d > 6.5 && d < 12.0 {
                    for c in 0..3 {
                        s[c] += img[(y * 64 + x) * 4 + c] as f32;
                    }
                    n += 1.0;
                }
            }
        }
        s.map(|v| v / n)
    }

    #[test]
    fn the_iris_takes_the_requested_colour() {
        let mut img = eye();
        recolour(&mut img, 64, 64, [110.0, 160.0, 210.0]);
        let m = annulus_mean(&img);
        let want = [110.0 * GAIN, 160.0 * GAIN, 210.0 * GAIN];
        for c in 0..3 {
            assert!((m[c] - want[c]).abs() < 2.5, "channel {c}: {m:?} vs {want:?}");
        }
    }

    #[test]
    fn the_sclera_and_the_pupil_are_left_alone() {
        let orig = eye();
        let mut img = orig.clone();
        recolour(&mut img, 64, 64, [50.0, 85.0, 135.0]);
        // Corner (sclera) unchanged; centre (pupil) still black.
        assert_eq!(&img[..4], &orig[..4]);
        let c = (31 * 64 + 31) * 4;
        assert_eq!(&img[c..c + 3], &[0, 0, 0]);
        // Alpha is never touched.
        assert!(img.chunks_exact(4).all(|p| p[3] == 255));
    }

    /// The iris keeps its own shading: darker pixels stay darker.
    #[test]
    fn the_iris_structure_is_preserved() {
        let mut img = eye();
        recolour(&mut img, 64, 64, [80.0, 130.0, 75.0]);
        let at = |r: f32| {
            let x = (31.5 + r) as usize;
            luma(&img[(31 * 64 + x) * 4..])
        };
        assert!(at(6.0) < at(9.0) && at(9.0) < at(12.0), "{} {} {}", at(6.0), at(9.0), at(12.0));
    }

    /// The same iris colour on a map of a different size lands in the same place.
    #[test]
    fn the_geometry_scales_with_the_map() {
        let mut small = eye();
        recolour(&mut small, 64, 64, [110.0, 160.0, 210.0]);
        // Build the same eye at 128x128 by nearest-neighbour doubling.
        let mut big = vec![0u8; 128 * 128 * 4];
        let src = eye();
        for y in 0..128 {
            for x in 0..128 {
                big[(y * 128 + x) * 4..][..4].copy_from_slice(&src[((y / 2) * 64 + x / 2) * 4..][..4]);
            }
        }
        recolour(&mut big, 128, 128, [110.0, 160.0, 210.0]);
        let (a, b) = (&small[(20 * 64 + 25) * 4..][..3], &big[(40 * 128 + 50) * 4..][..3]);
        for c in 0..3 {
            assert!((a[c] as i32 - b[c] as i32).abs() <= 3, "{a:?} vs {b:?}");
        }
    }

    #[test]
    fn a_black_or_short_map_is_a_no_op() {
        let mut black = vec![0u8; 64 * 64 * 4];
        recolour(&mut black, 64, 64, [200.0, 0.0, 0.0]);
        assert!(black.iter().all(|&b| b == 0));
        let mut short = vec![9u8; 8];
        recolour(&mut short, 64, 64, [200.0, 0.0, 0.0]);
        assert_eq!(short, vec![9u8; 8]);
    }

    #[test]
    fn the_presets_are_the_creators_six_and_browndark_is_the_original() {
        let names: Vec<&str> = PRESETS.iter().map(|p| p.0).collect();
        assert_eq!(names, ["browndark", "brownmid", "brownlight", "bluedark", "bluelight", "greenmid"]);
        assert_eq!(PRESETS[0].1, None, "the default must not be touched");
        assert!(is_iris_map(r"\characters_v2\generic\generic_01\head\textures\GENERIC01_EYE_BROWNDARK_C.DDS"));
        assert!(!is_iris_map("female01_eye_green_c.dds"));
        // The original's apparent colour times the gain is its texture mean.
        let s = swatch(&PRESETS[0]);
        assert!(((s[0] as f32 * GAIN) - 36.0).abs() < 1.0);
    }
}
