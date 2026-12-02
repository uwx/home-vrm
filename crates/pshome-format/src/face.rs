//! Painting the layers the game's texture generator would add to a baked face map.
//!
//! The baked default head maps (`male01_skin_head_white_c.dds`) are the skin with
//! its features, but the male map has no eyebrows: the game composited those at
//! runtime from an [`Agf`](crate::agf::Agf) mask tinted by the player's brow
//! colour. [`LAYERS`] names, per skin texture, the mask to add and how to tint it.
//!
//! The female map already has brows painted in, so it has no layer here; adding
//! one would double them.

use crate::agf::Agf;

/// One layer to composite over a skin texture.
pub struct FaceLayer {
    /// File name of the skin texture it applies to.
    pub skin: &'static str,
    /// Depot archive that holds [`agf`](Self::agf).
    pub archive: &'static str,
    /// File name of the mask.
    pub agf: &'static str,
    /// sRGB tint, 0–1.
    pub colour: [f32; 3],
    /// Scales the mask's own coverage (its peak is 0xd0 of 0xff).
    pub opacity: f32,
}

/// The menus list four male styles (Thin, Monobrow, Normal, Thick) and a palette
/// of colours, but name no default, so "Normal" in dark brown is a choice. The
/// colour is the midpoint of the `browndark` swatch's two tones
/// (`0.041,0.016,0.011` and `0.460,0.185,0.075`).
pub const LAYERS: &[FaceLayer] = &[FaceLayer {
    skin: "male01_skin_head_white_c.dds",
    // The smallest depot object of the male rig that bundles the TEXGEN masks.
    archive: "00000000-00000000-00000010-00000000_T034",
    agf: "male01_eyebrows_medium_lod1.agf",
    colour: [0.2505, 0.1005, 0.043],
    opacity: 1.0,
}];

/// The layer for a skin texture, by case-insensitive file name.
pub fn layer_for(texture: &str) -> Option<&'static FaceLayer> {
    let name = crate::shared::basename(texture);
    LAYERS.iter().find(|l| l.skin.eq_ignore_ascii_case(&name))
}

/// Blend `colour` over an RGBA8 image wherever `mask` has coverage. The mask is
/// sampled nearest-neighbour, so it may be a different size from the image.
pub fn composite(rgba: &mut [u8], width: usize, height: usize, mask: &Agf, colour: [f32; 3], opacity: f32) {
    if width == 0 || height == 0 || rgba.len() < width * height * 4 {
        return;
    }
    let alpha = mask.alpha();
    let (mw, mh) = (mask.width as usize, mask.height as usize);
    let tint = colour.map(|c| c.clamp(0.0, 1.0) * 255.0);
    for y in 0..height {
        let row = &alpha[(y * mh / height) * mw..][..mw];
        for x in 0..width {
            let a = (row[x * mw / width] as f32 / 255.0 * opacity).clamp(0.0, 1.0);
            if a == 0.0 {
                continue;
            }
            let px = &mut rgba[(y * width + x) * 4..][..3];
            for c in 0..3 {
                px[c] = (px[c] as f32 * (1.0 - a) + tint[c] * a).round() as u8;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mask(w: u32, h: u32, cover: &[u8]) -> Agf {
        Agf {
            width: w,
            height: h,
            palette: (0..256).map(|i| [0xff, i as u8, i as u8, i as u8]).collect(),
            indices: cover.to_vec(),
        }
    }

    #[test]
    fn full_coverage_paints_the_tint_and_none_leaves_the_skin() {
        let mut img = vec![200, 150, 120, 255, 200, 150, 120, 255];
        composite(&mut img, 2, 1, &mask(2, 1, &[255, 0]), [0.0, 0.5, 1.0], 1.0);
        assert_eq!(&img[..4], &[0, 128, 255, 255], "covered pixel takes the tint, alpha untouched");
        assert_eq!(&img[4..], &[200, 150, 120, 255], "uncovered pixel is unchanged");
    }

    #[test]
    fn half_coverage_is_the_midpoint() {
        let mut img = vec![100, 100, 100, 255];
        composite(&mut img, 1, 1, &mask(1, 1, &[128]), [1.0, 1.0, 1.0], 1.0);
        // 100 * (1 - 128/255) + 255 * 128/255 = 177.5
        assert!((img[0] as i32 - 178).abs() <= 1, "{}", img[0]);
    }

    #[test]
    fn opacity_scales_coverage() {
        let mut full = vec![0, 0, 0, 255];
        let mut half = full.clone();
        composite(&mut full, 1, 1, &mask(1, 1, &[255]), [1.0; 3], 1.0);
        composite(&mut half, 1, 1, &mask(1, 1, &[255]), [1.0; 3], 0.5);
        assert_eq!(full[0], 255);
        assert_eq!(half[0], 128);
    }

    #[test]
    fn a_smaller_mask_stretches_over_the_image() {
        // A 2x2 mask with only its top-left covered paints exactly the top-left
        // quadrant of a 4x4 image.
        let mut img = vec![0u8; 4 * 4 * 4];
        composite(&mut img, 4, 4, &mask(2, 2, &[255, 0, 0, 0]), [1.0; 3], 1.0);
        for y in 0..4 {
            for x in 0..4 {
                let painted = img[(y * 4 + x) * 4] == 255;
                assert_eq!(painted, x < 2 && y < 2, "({x},{y})");
            }
        }
    }

    #[test]
    fn a_short_buffer_is_left_alone() {
        let mut img = vec![1, 2, 3];
        composite(&mut img, 2, 2, &mask(1, 1, &[255]), [1.0; 3], 1.0);
        assert_eq!(img, vec![1, 2, 3]);
    }

    #[test]
    fn only_the_male_skin_map_gets_brows() {
        assert!(layer_for("male01_skin_head_white_c.dds").is_some());
        assert!(layer_for("DATA/X/MALE01_SKIN_HEAD_WHITE_C.DDS").is_some(), "path and case ignored");
        assert!(layer_for("female01_skin_head_white_c.dds").is_none(), "her brows are baked in");
    }
}
