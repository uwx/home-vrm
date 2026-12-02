//! Skin tones.
//!
//! Home let the player pick one of twelve skin-tone swatches (`SW_skin_1..12` in
//! the character customisation menu) and generated the face and body colour maps
//! at runtime. The swatch icons are not in the corpus and the menu carries no RGB,
//! so the twelve colours themselves are unrecoverable.
//!
//! What *is* recoverable is the game's own tone data: the depot holds baked body
//! atlases for white, asian, latino/latina and black. Those are the neutral
//! white atlas scaled per channel: tinting the white map by the ratio of the two
//! skin colours reproduces the baked one to a mean error of 1.4-3.4 levels of 255
//! (checked on every tone, both genders). The baked *head* maps are not usable
//! directly, because they come from specific outfits and carry a painted goatee
//! (male latino) or strong makeup (female asian, latina, black).
//!
//! So a tone here is a skin colour on a ramp through those four anchors, and
//! applying it scales the white maps by `tone colour / white colour`. Tone 0 is
//! the white maps untouched, exactly as before. The twelve steps are ours, not the
//! game's: the four anchors sit on indices [`ANCHOR_INDEX`] and the rest are
//! interpolated between them in sRGB.

/// Number of selectable tones. Index 0 is the original white maps.
pub const TONES: usize = 12;

/// Tone indices that are the game's baked tones: white, asian, latino, black.
pub const ANCHOR_INDEX: [usize; 4] = [0, 4, 7, 11];

/// Median skin colour of the baked body atlas, sRGB, in anchor order.
const MALE: [[f32; 3]; 4] = [
    [233.0, 186.0, 156.0], // white
    [206.0, 175.0, 156.0], // asian
    [189.0, 154.0, 142.0], // latino
    [115.0, 83.0, 66.0],   // black
];
const FEMALE: [[f32; 3]; 4] = [
    [247.0, 204.0, 165.0], // white
    [222.0, 175.0, 134.0], // asian
    [206.0, 158.0, 132.0], // latina
    [121.0, 69.0, 52.0],   // black
];

fn anchors(male: bool) -> &'static [[f32; 3]; 4] {
    if male {
        &MALE
    } else {
        &FEMALE
    }
}

/// The skin colour of tone `index` (clamped to the last tone), sRGB 0-255.
pub fn tone_colour(male: bool, index: usize) -> [f32; 3] {
    let index = index.min(TONES - 1);
    let a = anchors(male);
    // The segment this index falls in, and how far along it.
    let seg = ANCHOR_INDEX.iter().rposition(|&i| i <= index).unwrap_or(0).min(ANCHOR_INDEX.len() - 2);
    let (lo, hi) = (ANCHOR_INDEX[seg], ANCHOR_INDEX[seg + 1]);
    let t = (index - lo) as f32 / (hi - lo) as f32;
    let mut out = [0.0; 3];
    for c in 0..3 {
        out[c] = a[seg][c] + (a[seg + 1][c] - a[seg][c]) * t;
    }
    out
}

/// Per-channel scale taking the white maps to tone `index`.
pub fn factor(male: bool, index: usize) -> [f32; 3] {
    let white = anchors(male)[0];
    let tone = tone_colour(male, index);
    [tone[0] / white[0], tone[1] / white[1], tone[2] / white[2]]
}

/// Whether `texture` is a white skin colour map a tone applies to, and for which
/// body: `Some(true)` male, `Some(false)` female. Matches the head and body maps
/// by file name, ignoring the path and case. Normal and specular maps, and the
/// maps that are already another tone, are not tinted.
pub fn tone_target(texture: &str) -> Option<bool> {
    let name = texture.rsplit(['/', '\\']).next().unwrap_or(texture).to_ascii_lowercase();
    for (prefix, male) in [("male01_", true), ("female01_", false)] {
        if let Some(rest) = name.strip_prefix(prefix) {
            if rest == "skin_head_white_c.dds" || rest == "skin_body_white_c.dds" {
                return Some(male);
            }
        }
    }
    None
}

/// Scale the RGB of an RGBA8 image; alpha is untouched.
pub fn tint(rgba: &mut [u8], factor: [f32; 3]) {
    if factor == [1.0, 1.0, 1.0] {
        return;
    }
    for px in rgba.chunks_exact_mut(4) {
        for c in 0..3 {
            px[c] = (px[c] as f32 * factor[c]).round().clamp(0.0, 255.0) as u8;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn luma(c: [f32; 3]) -> f32 {
        0.299 * c[0] + 0.587 * c[1] + 0.114 * c[2]
    }

    #[test]
    fn tone_zero_is_the_original_maps() {
        for male in [true, false] {
            assert_eq!(factor(male, 0), [1.0, 1.0, 1.0]);
            let mut px = vec![200, 100, 50, 77];
            tint(&mut px, factor(male, 0));
            assert_eq!(px, vec![200, 100, 50, 77]);
        }
    }

    #[test]
    fn the_anchors_are_exactly_the_games_baked_tones() {
        for male in [true, false] {
            for (k, &i) in ANCHOR_INDEX.iter().enumerate() {
                assert_eq!(tone_colour(male, i), anchors(male)[k], "male={male} anchor {k}");
            }
        }
    }

    #[test]
    fn tones_get_steadily_darker_with_no_reversal() {
        for male in [true, false] {
            let l: Vec<f32> = (0..TONES).map(|i| luma(tone_colour(male, i))).collect();
            for w in l.windows(2) {
                assert!(w[1] < w[0], "male={male}: not darker: {l:?}");
            }
        }
    }

    #[test]
    fn an_index_past_the_end_is_the_darkest_tone() {
        assert_eq!(tone_colour(true, 999), tone_colour(true, TONES - 1));
    }

    #[test]
    fn tinting_scales_colour_and_keeps_alpha() {
        let mut px = vec![200, 100, 50, 128, 255, 255, 255, 0];
        tint(&mut px, [0.5, 0.5, 2.0]);
        assert_eq!(px, vec![100, 50, 100, 128, 128, 128, 255, 0]);
    }

    #[test]
    fn only_the_white_head_and_body_colour_maps_are_tinted() {
        assert_eq!(tone_target("male01_skin_head_white_c.dds"), Some(true));
        assert_eq!(tone_target(r"\generic_shared_textures\characters\FEMALE01_SKIN_BODY_WHITE_C.DDS"), Some(false));
        // Not colour maps, or already another tone, or not skin.
        for no in [
            "male01_skin_body_n.dds",
            "male01_skin_body_white_s.dds",
            "male01_skin_head_black_c.dds",
            "male01_hands_foxtail_c.dds",
            "generic01_eye_browndark_c.dds",
        ] {
            assert_eq!(tone_target(no), None, "{no}");
        }
    }

    /// The darkest tone is dark enough to be a real dark skin tone, not a tint.
    #[test]
    fn the_darkest_tone_matches_the_baked_black() {
        let f = factor(false, TONES - 1);
        // Her white body skin (247,204,165) lands on (121,69,52).
        assert!((247.0 * f[0] - 121.0).abs() < 1e-3);
        assert!((204.0 * f[1] - 69.0).abs() < 1e-3);
        assert!((165.0 * f[2] - 52.0).abs() < 1e-3);
    }
}
