//! Turning an authored texture into the one the selected look needs.
//!
//! The steps are fixed by the game's own pipeline: apply the skin tone to the
//! white skin maps, recolour the iris, tint the hair atlas, paint the eyebrow
//! layer, then the makeup layers, then attach the material's alpha map. Each step
//! is a pure transform over decoded RGBA; the only outside input is the mask bytes
//! for the eyebrow and makeup layers, which arrive through a closure so this works
//! identically from the filesystem and a browser.
//!
//! Everything here used to live inside the CLI's `textures::Index::resolve`, which
//! meant the wasm build would have had to duplicate it.

use crate::{agf, alpha, dds, eyes, face, png, skin};

/// The look settings that change a texture. Same fields as the CLI's `Look`,
/// duplicated as a plain struct so this crate stays free of CLI types.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Paint {
    /// Skin tone index; 0 is the original white maps.
    pub skin: usize,
    pub brow: Option<[f32; 3]>,
    pub hair: Option<[f32; 3]>,
    /// Eyebrow style part: `thin`, `mono`, `medium`, `thick`, `drawn`.
    pub brow_style: Option<&'static str>,
    /// Iris colour, sRGB 0-255.
    pub eyes: Option<[f32; 3]>,
    pub makeup: Vec<(&'static str, f32)>,
}

/// How a texture was produced, for the caller's reporting.
#[derive(Debug, PartialEq)]
pub enum Painted {
    /// The plain map, unchanged.
    Plain(Vec<u8>),
    /// Repainted, plus any warnings worth surfacing.
    Repainted(Vec<u8>, Vec<String>),
}

/// Look up the bytes of the eyebrow mask named `part` for a body.
///
/// The cards ship under the body's `head/texgen`; a bare name only ever matches a
/// loose depot file. The caller supplies the lookup so this stays I/O-free.
pub fn brow_mask_paths(part: &str) -> Vec<String> {
    let mut v = Vec::new();
    for g in ["male", "female"] {
        v.push(format!("characters_v2/{g}/{g}01/head/texgen/{part}"));
    }
    v.push(format!("characters_v2/generic/generic_01/head/textures/{part}"));
    v.push(part.to_string());
    v
}

/// Decode `bytes` and apply every look step that touches a map named `name`.
///
/// `mask` returns the eyebrow mask bytes for a style part, `makeup` the bytes for a
/// layer from `COREDATA.BAR` by archive hash. Both may return `None`, which is
/// reported as a warning rather than failing the build: a missing mask leaves the
/// map as authored, which is what the game does when a style is unavailable.
pub fn texture(
    name: &str,
    bytes: &[u8],
    alpha_dds: Option<&[u8]>,
    paint: &Paint,
    mask: &dyn Fn(&str) -> Option<Vec<u8>>,
    makeup: &dyn Fn(u32) -> Option<Vec<u8>>,
) -> Option<Painted> {
    let mut img = dds::parse(bytes).ok()?;
    let (w, h) = (img.width as usize, img.height as usize);
    let mut warnings = Vec::new();
    let mut changed = false;

    if let Some(male) = skin::tone_target(name) {
        skin::tint(&mut img.rgba, skin::factor(male, paint.skin));
        changed = true;
    }
    if let (Some(colour), true) = (paint.eyes, eyes::is_iris_map(name)) {
        eyes::recolour(&mut img.rgba, w, h, colour);
        changed = true;
    }
    // Hair is a neutral grey fibre atlas: the swatch supplies the colour and the
    // atlas keeps the shading, so this multiplies.
    if let (Some(colour), true) = (paint.hair, face::is_hair_map(name)) {
        face::tint_hair(&mut img.rgba, colour);
        changed = true;
    }

    if let Some(layer) = face::layer_for(name) {
        let male = layer.skin.starts_with("male");
        // A style this body does not have is not an error in the file, only for
        // this body: fall back to the default rather than failing the build.
        let part = match paint.brow_style {
            Some(p) if face::brow_style_exists(p, male) => p,
            Some(p) => {
                warnings.push(format!(
                    "this body has no {p:?} eyebrows (it has {:?}); using the default",
                    face::brow_styles_for(male)
                ));
                "medium"
            }
            None => "medium",
        };
        let style = face::style_agf(layer, part);
        match mask(&style).and_then(|b| agf::parse(&b).ok()) {
            Some(mask) => {
                let colour = paint.brow.unwrap_or(layer.colour);
                face::composite(&mut img.rgba, w, h, &mask, colour, layer.opacity);
                changed = true;
            }
            None => warnings.push(format!(
                "eyebrow mask {style} not found (it ships inside the rig archive, \
                 not the game install); eyebrows left unpainted"
            )),
        }
    }

    // Makeup goes on the head map only, and after the brows so a strong eyeshadow
    // does not tint them.
    if face::is_head_map(name) {
        for &(layer, strength) in &paint.makeup {
            let Some(m) = face::makeup_named(layer) else { continue };
            match makeup(m.hash).and_then(|b| agf::parse(&b).ok()) {
                Some(mask) => {
                    face::composite_channel(&mut img.rgba, w, h, &mask, m.channel, m.colour, strength);
                    changed = true;
                }
                None => warnings.push(format!("makeup mask {layer} is not in the archives; skipping")),
            }
        }
    }

    // The material's separate alpha map carries the coverage the colour map lacks
    // (hair's strand ends). It is applied to the pixels, before encoding, because
    // the PNG keeps one alpha channel.
    if let Some(map) = alpha_dds.and_then(|b| dds::parse(b).ok()) {
        alpha::apply_map(&mut img.rgba, w, h, &map.rgba, map.width as usize, map.height as usize);
        changed = true;
    }

    if !changed && warnings.is_empty() {
        return Some(Painted::Plain(png::encode_rgba(img.width, img.height, &img.rgba)));
    }
    Some(Painted::Repainted(png::encode_rgba(img.width, img.height, &img.rgba), warnings))
}



#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn brow_mask_paths_cover_both_bodies_and_the_generic_tree() {
        let paths = brow_mask_paths("thin");
        assert!(paths.iter().any(|p| p.contains("female") && p.ends_with("/thin")));
        assert!(paths.iter().any(|p| p.contains("male") && p.ends_with("/thin")));
        assert!(paths.iter().any(|p| p.starts_with("characters_v2/generic")));
        // The bare name last, as the weakest match.
        assert_eq!(paths.last().map(String::as_str), Some("thin"));
    }

    #[test]
    fn a_plain_map_reports_no_work() {
        // A 1x1 opaque DDS through the real decoder, so this exercises the path
        // rather than a hand-made PNG.
        let dds = one_by_one_dds();
        let out = texture("nothing.dds", &dds, None, &Paint::default(), &|_| None, &|_| None);
        assert!(matches!(out, Some(Painted::Plain(_))));
    }

    /// A 4x4 DXT1 block of solid white, laid out as `dds::parse` expects.
    fn one_by_one_dds() -> Vec<u8> {
        let mut v = vec![0u8; 128];
        v[0..4].copy_from_slice(b"DDS ");
        v[4..8].copy_from_slice(&124u32.to_le_bytes());
        v[12..16].copy_from_slice(&4u32.to_le_bytes()); // height
        v[16..20].copy_from_slice(&4u32.to_le_bytes()); // width
        v[76..80].copy_from_slice(&32u32.to_le_bytes()); // pixelformat size
        v[84..88].copy_from_slice(b"DXT1");
        // one block: c0 white, c1 black, all indices 0
        v.extend_from_slice(&[0xFF, 0xFF, 0x00, 0x00, 0, 0, 0, 0]);
        v
    }

}
