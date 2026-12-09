//! Mapping PlayStation Home materials onto glTF/VRM material properties.
//!
//! ## Why not MToon
//!
//! `VRMC_materials_mtoon` is optional in the VRM 1.0 spec: a VRM with only
//! standard glTF materials is fully valid. It is also the *wrong* target for
//! this content, on the evidence:
//!
//! * Avatar items use `default` (101 of 194 material instances across 80 avatar
//!   MDLs), `skin` (48), `emissive` (34) and `hair` (11). **Zero** use a
//!   `prelit_*` material.
//! * `default.fx` compiles a per-pixel program over
//!   `colourSampler, normalSampler, specularSampler, envSampler` with technique
//!   `AmbientAnd3PointLights` — a continuous diffuse term from three point
//!   lights plus ambient, i.e. Blinn-Phong-like shading.
//! * MToon's defining features are a hard lit/shade step, rim light and matcap.
//!   PS Home has none of them.
//!
//! So standard glTF metallic-roughness (what Unity calls the Standard shader) is
//! *closer* to the original than MToon would be. MToon stays available as an
//! opt-in if a VTubing-oriented look is wanted later.
//!
//! ## Prelit is a different case
//!
//! `prelit_*` materials have the lighting baked into the texture. Representing
//! them with a lit model double-lights them, so they map to
//! `KHR_materials_unlit`. Across the whole corpus `prelit_*` is 85.7% of
//! instances, but it covers environments and props, not avatars.

use crate::mdl::Material;

/// Base material hashes, recovered from `Home.Model.Load.dll`'s name table and
/// confirmed against `atg_materials.xml`.
pub mod base {
    pub const DEFAULT: u32 = 0x1CA1_FF20;
    pub const GLASS: u32 = 0xE734_40A0;
    pub const BLEND: u32 = 0x5462_8ED7;
    pub const HAIR: u32 = 0x6308_9EE6;
    pub const SKIN: u32 = 0xFD86_97E1;
    pub const PRELIT: u32 = 0x686F_B08C;
    pub const PRELIT_BLEND: u32 = 0xCC53_9D6D;
    pub const PRELIT_DEFAULT: u32 = 0x8635_60FD;
    pub const PRELIT_GLASS: u32 = 0x7F05_531A;
    pub const EMISSIVE: u32 = 0x030F_D39B;
    pub const WATER: u32 = 0x04CC_EB25;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShadeClass {
    /// Dynamically lit: 3-point lights + ambient.
    Lit,
    /// Lighting baked into the texture; must not be lit again.
    Prelit,
    /// Alpha-blended with low roughness.
    Glass,
    /// Alpha-cutout hair.
    Hair,
    /// Skin: lit, high roughness.
    Skin,
    /// Self-illuminated, additively blended.
    Emissive,
    /// Blended, near-mirror.
    Water,
    /// Unknown hash: treat as lit.
    Unknown,
}

pub fn classify(base_hash: u32) -> ShadeClass {
    match base_hash {
        base::DEFAULT | base::BLEND => ShadeClass::Lit,
        base::PRELIT | base::PRELIT_DEFAULT | base::PRELIT_BLEND => ShadeClass::Prelit,
        base::GLASS | base::PRELIT_GLASS => ShadeClass::Glass,
        base::HAIR => ShadeClass::Hair,
        base::SKIN => ShadeClass::Skin,
        base::EMISSIVE => ShadeClass::Emissive,
        base::WATER => ShadeClass::Water,
        _ => ShadeClass::Unknown,
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum AlphaMode {
    Opaque,
    Mask(f32),
    Blend,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MaterialSpec {
    pub shade: ShadeClass,
    pub alpha: AlphaMode,
    /// `renderStateBits`, kept so the two-pass case can be recognised.
    pub bits: u32,
    pub metallic: f32,
    pub roughness: f32,
    pub double_sided: bool,
    /// Emit `KHR_materials_unlit`.
    pub unlit: bool,
    /// Treat the colour map as emissive rather than albedo.
    pub emissive: bool,
}

/// Render-state bit meanings, from `Home.Model.Load.dll`
/// (`Material.IsAlphaBlendEnabled` and friends):
///
/// | bit | mask | meaning |
/// |-----|------|---------|
/// | 0 | 1 | alpha blend enabled |
/// | 1 | 2 | alpha test enabled |
/// | 2 | 4 | z-write enabled |
/// | 3 | 8 | cull enabled (so the inverse is double-sided) |
const RS_ALPHA_BLEND: u32 = 1;
const RS_ALPHA_TEST: u32 = 2;
const RS_CULL: u32 = 8;
const RS_ZWRITE: u32 = 4;

/// Derive glTF properties from an MDL material.
///
/// `renderStateBits` is the authority, not the per-material blend and alpha-test
/// *fields*: `default.fx` declares `BlendEnable=false; AlphaTestEnable=false`
/// while still carrying `srcBlend=SRC_ALPHA, dstBlend=INV_SRC_ALPHA`, so reading
/// those fields directly marks every avatar surface as cut-out.
pub fn spec(m: &Material) -> MaterialSpec {
    let shade = classify(m.material_hash);
    let bits = m.render_state_bits;
    let blend = bits & RS_ALPHA_BLEND != 0;
    let test = bits & RS_ALPHA_TEST != 0;
    let cull = bits & RS_CULL != 0;

    // PS Home can discard and blend; glTF must pick one. Transparent classes
    // prefer BLEND because that is their visual intent; everything else keeps
    // the cut-out.
    let transparent_class = matches!(shade, ShadeClass::Glass | ShadeClass::Water);
    let alpha = match (test, blend, transparent_class) {
        (true, _, true) => AlphaMode::Blend,
        (true, _, false) => {
            let r = m.alpha_test_ref;
            AlphaMode::Mask(if (0.0..=1.0).contains(&r) { r } else { 0.5 })
        }
        (false, true, _) => AlphaMode::Blend,
        (false, false, _) => AlphaMode::Opaque,
    };

    let (metallic, roughness, unlit, emissive) = match shade {
        ShadeClass::Prelit => (0.0, 1.0, true, false),
        ShadeClass::Glass => (0.0, 0.1, false, false),
        ShadeClass::Hair => (0.0, 0.6, false, false),
        ShadeClass::Skin => (0.0, 0.8, false, false),
        ShadeClass::Emissive => (0.0, 1.0, true, true),
        ShadeClass::Water => (0.0, 0.05, false, false),
        // Metallic 0 keeps albedo readable under arbitrary lighting; PS Home's
        // specular term is a plain highlight, not a metal workflow.
        ShadeClass::Lit | ShadeClass::Unknown => (0.0, 0.7, false, false),
    };

    MaterialSpec {
        shade,
        alpha,
        bits,
        metallic,
        roughness,
        double_sided: !cull,
        unlit,
        emissive,
    }
}

impl MaterialSpec {
    pub fn alpha_mode_str(&self) -> &'static str {
        match self.alpha {
            AlphaMode::Opaque => "OPAQUE",
            AlphaMode::Mask(_) => "MASK",
            AlphaMode::Blend => "BLEND",
        }
    }

    /// True when the render state both tests and blends, which the game does for
    /// hair (`rs` bit 0 and bit 1 both set). glTF allows one alpha mode per
    /// material, so the faithful encoding is two passes over the same geometry:
    /// a MASK pass that writes depth, then a BLEND pass for the soft edge.
    /// Neither alone is right - MASK spikes the strand tips, BLEND loses the
    /// depth write and back faces draw over front ones.
    pub fn wants_two_pass(&self) -> bool {
        self.bits & RS_ALPHA_TEST != 0
            && self.bits & RS_ALPHA_BLEND != 0
            && self.bits & RS_ZWRITE != 0
    }

    /// The alpha mode once it is known whether the material has a separate alpha
    /// map (`alphaMap`, used by hair).
    ///
    /// With a map the material cuts out, and the caller adds a second BLEND pass
    /// when [`wants_two_pass`](Self::wants_two_pass) holds. Cut-out alone was
    /// tried and gave a sawtooth where the alpha map's edge is a soft feather;
    /// blend alone lost the depth write, so distant hair drew over nearer hair.
    /// The game does both, and two passes is how that is spelled in glTF.
    pub fn alpha_with_map(&self, has_alpha_map: bool) -> AlphaMode {
        match (has_alpha_map, self.alpha) {
            (true, AlphaMode::Mask(r)) => AlphaMode::Mask(r),
            (true, _) => AlphaMode::Mask(0.5),
            // A blend with no alpha map has nothing to be transparent with.
            // Colour-map alpha in Home is *not* coverage - the high-top shoes
            // pack a 99% "see through" DXT5 alpha that is specular data - so a
            // material that blends without an alpha map is opaque in effect.
            //
            // glTF's BLEND would still cost the depth write, and that shows: a
            // hand seen edge-on drew its far fingers over the near ones, because
            // a blended primitive sorts as one unit instead of per pixel. The
            // game writes depth for these materials, so opaque is what it looks
            // like. Hair, which really does feather, has an alpha map and is
            // unaffected.
            (false, AlphaMode::Blend) => AlphaMode::Opaque,
            (false, a) => a,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mat(base_hash: u32) -> Material {
        Material {
            filename: String::new(),
            material_hash: base_hash,
            instance_hash: 0,
            constant_hashes: Vec::new(),
            constant_data: Vec::new(),
            texture_hashes: Vec::new(),
            textures: Vec::new(),
            render_state_bits: 0,
            src_blend: 0,
            dst_blend: 0,
            alpha_test_func: 0,
            alpha_test_ref: 0.0,
        }
    }

    #[test]
    fn avatar_materials_are_lit_not_unlit() {
        // The whole point of the MToon discussion: avatars are dynamically lit.
        for h in [base::DEFAULT, base::BLEND, base::SKIN, base::HAIR] {
            assert!(!spec(&mat(h)).unlit, "{h:#x} must not be unlit");
        }
    }

    #[test]
    fn prelit_and_emissive_are_unlit() {
        for h in [base::PRELIT, base::PRELIT_DEFAULT, base::PRELIT_BLEND, base::EMISSIVE] {
            assert!(spec(&mat(h)).unlit, "{h:#x} must be unlit");
        }
    }

    #[test]
    fn alpha_test_bit_becomes_mask_with_the_source_cutoff() {
        let mut m = mat(base::HAIR);
        m.render_state_bits = RS_ALPHA_TEST;
        m.alpha_test_ref = 0.75;
        assert_eq!(spec(&m).alpha, AlphaMode::Mask(0.75));
        m.alpha_test_ref = 0.5;
        assert_eq!(spec(&m).alpha, AlphaMode::Mask(0.5));
    }

    #[test]
    fn alpha_blend_bit_becomes_blend() {
        let mut m = mat(base::DEFAULT);
        m.render_state_bits = RS_ALPHA_BLEND;
        assert_eq!(spec(&m).alpha, AlphaMode::Blend);
    }

    #[test]
    fn hostess_render_state_is_opaque_and_single_sided() {
        // 12 = z-write + cull, no blend, no test. This is the most common state
        // on avatar clothing, so it must not come out as cut-out.
        let mut m = mat(base::DEFAULT);
        m.render_state_bits = 12;
        m.alpha_test_ref = 0.75;
        m.src_blend = 0x0302;
        m.dst_blend = 0x0303;
        let s = spec(&m);
        assert_eq!(s.alpha, AlphaMode::Opaque);
        assert!(!s.double_sided, "cull bit set must mean single-sided");
    }

    #[test]
    fn cull_clear_means_double_sided() {
        let mut m = mat(base::DEFAULT);
        m.render_state_bits = 4; // z-write only, no cull
        assert!(spec(&m).double_sided);
    }

    #[test]
    fn glass_with_alpha_test_still_blends() {
        let mut m = mat(base::GLASS);
        m.render_state_bits = RS_ALPHA_TEST;
        m.alpha_test_ref = 0.5;
        assert_eq!(spec(&m).alpha, AlphaMode::Blend);
    }

    #[test]
    fn no_blend_and_no_test_is_opaque() {
        let m = mat(base::DEFAULT);
        assert_eq!(spec(&m).alpha, AlphaMode::Opaque);
    }

    #[test]
    fn alpha_test_beats_blending_for_opaque_classes() {
        let mut m = mat(base::HAIR);
        m.render_state_bits = RS_ALPHA_TEST | RS_ALPHA_BLEND;
        m.alpha_test_ref = 0.5;
        assert_eq!(spec(&m).alpha, AlphaMode::Mask(0.5));
    }

    #[test]
    fn glass_and_water_are_low_roughness_and_double_sided() {
        for h in [base::GLASS, base::WATER] {
            let s = spec(&mat(h));
            assert!(s.roughness < 0.2, "{h:#x} roughness {}", s.roughness);
            assert!(s.double_sided);
        }
    }

    #[test]
    fn unknown_hash_defaults_to_lit() {
        let s = spec(&mat(0xDEAD_BEEF));
        assert_eq!(s.shade, ShadeClass::Unknown);
        assert!(!s.unlit);
    }

    #[test]
    fn every_known_base_hash_classifies() {
        let known = [
            base::DEFAULT, base::GLASS, base::BLEND, base::HAIR, base::SKIN,
            base::PRELIT, base::PRELIT_BLEND, base::PRELIT_DEFAULT, base::PRELIT_GLASS,
            base::EMISSIVE, base::WATER,
        ];
        for h in known {
            assert_ne!(classify(h), ShadeClass::Unknown, "{h:#x}");
        }
    }

    fn spec_with(alpha: AlphaMode) -> MaterialSpec {
        MaterialSpec { alpha, ..spec(&mat(base::HAIR)) }
    }

    /// A separate alpha map is a soft strand feather, so the material blends.
    /// Cutting out instead slices the feather into a sawtooth along the hairline;
    /// rendering both modes on the same asset is what settled it.
    #[test]
    fn an_alpha_map_makes_the_material_cut_out() {
        assert_eq!(spec_with(AlphaMode::Opaque).alpha_with_map(true), AlphaMode::Mask(0.5));
        assert_eq!(spec_with(AlphaMode::Blend).alpha_with_map(true), AlphaMode::Mask(0.5));
        // The authored cutoff is kept, so the strands survive as the game intends.
        assert_eq!(spec_with(AlphaMode::Mask(0.3)).alpha_with_map(true), AlphaMode::Mask(0.3));
    }

    /// Hair's render state is `rs=0x7`: alpha test, alpha blend and z-write. glTF
    /// takes one alpha mode, so the exporter draws it twice - a MASK pass that
    /// writes depth and a BLEND pass for the feathered edge. Cut-out alone spiked
    /// the strand tips; blend alone lost the depth write and let distant hair draw
    /// over nearer hair.
    #[test]
    fn hair_render_state_asks_for_two_passes() {
        // The real hair material's bits: alpha test + blend + z-write.
        let mut h = mat(base::HAIR);
        h.render_state_bits = RS_ALPHA_TEST | RS_ALPHA_BLEND | RS_ZWRITE;
        h.alpha_test_ref = 0.2;
        assert!(spec(&h).wants_two_pass(), "rs={:#x}", h.render_state_bits);

        // A plain lit material must not pay for a second pass.
        assert!(!spec(&mat(base::DEFAULT)).wants_two_pass());
    }

    /// Without a map the render state is untouched, so an opaque material stays
    /// opaque: the colour map's own alpha is packed specular there, not coverage.
    #[test]
    fn without_an_alpha_map_the_render_state_stands() {
        assert_eq!(spec_with(AlphaMode::Opaque).alpha_with_map(false), AlphaMode::Opaque);
        assert_eq!(spec_with(AlphaMode::Mask(0.3)).alpha_with_map(false), AlphaMode::Mask(0.3));
    }

    /// Without an alpha map there is nothing to blend by, so a blend state
    /// collapses to opaque. Colour-map alpha in Home is *not* transparency: the
    /// high-top shoes carry a 99% "see through" DXT5 alpha that is packed
    /// specular data. Keeping BLEND there only loses the depth write, which sorts
    /// a closed mesh against itself - a hand edge-on drew far fingers over near.
    #[test]
    fn without_a_map_a_blend_is_opaque() {
        assert_eq!(spec_with(AlphaMode::Blend).alpha_with_map(false), AlphaMode::Opaque);
        // The rest are untouched.
        assert_eq!(spec_with(AlphaMode::Opaque).alpha_with_map(false), AlphaMode::Opaque);
        assert_eq!(spec_with(AlphaMode::Mask(0.4)).alpha_with_map(false), AlphaMode::Mask(0.4));
    }
}
