//! Painting the layers the game's texture generator would add to a baked face map.
//!
//! The baked default head maps (`male01_skin_head_white_c.dds`) are the skin with
//! its features, but the male map has no eyebrows: the game composited those at
//! runtime from an [`Agf`](crate::agf::Agf) mask tinted by the player's brow
//! colour. [`LAYERS`] names, per skin texture, the mask to add and how to tint it.
//!
//! Both genders' default skin maps lack eyebrows (the black, asian and latina maps
//! have them painted in, but those are other tones with other makeup), so each
//! gets a layer.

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

/// One makeup layer the character creator can enable.
///
/// Named only from where the exported head shows them: each was painted on its
/// own and rendered.
///
/// The archive's other twelve 512x512 AGFs are **not** colour layers and must
/// not be composited: nine paint the whole face flat with a spine ridge, a brow
/// ridge and lip/eye creases, and are the creator's skin-feature and wrinkle
/// controls; five of those are uniform ~0.50 grey with ~0.78 peaks, i.e. relief
/// maps rather than coverage. Four more are sparse (under 7%) detail maps. The two thin curves sit under and above the lids, the wide
/// band across the upper eyes, and `lip_nose_band` covers the nose and mouth.
/// **No blusher has been identified**: the mask that looked like cheek discs when
/// flattened lands on the face's midline once mapped, so a cheek layer is still
/// missing and is not guessed at.
#[derive(Clone, Copy, Debug)]
pub struct Makeup {
    /// Name the CLI and picker use.
    pub name: &'static str,
    /// Archive hash of the mask in `COREDATA.BAR`.
    pub hash: u32,
    /// Which palette channel carries coverage: 1 = red, 2 = green, 3 = blue.
    pub channel: u8,
    /// sRGB tint at full opacity, 0-1.
    pub colour: [f32; 3],
}

pub const MAKEUP: &[Makeup] = &[
    // Thin lines along the lid margins.
    Makeup { name: "eyeliner", hash: 0xAD45_ADFC, channel: 3, colour: [0.08, 0.05, 0.04] },
    Makeup { name: "eyeliner_upper", hash: 0xEC09_8631, channel: 1, colour: [0.08, 0.05, 0.04] },
    // A band over the upper eyelid.
    Makeup { name: "eyeshadow", hash: 0x1817_8FF3, channel: 2, colour: [0.35, 0.25, 0.30] },
    // The mid-face band, nose and lips.
    Makeup { name: "lip_nose_band", hash: 0x3959_6589, channel: 2, colour: [0.72, 0.36, 0.34] },
];

/// Whether a texture is a head skin map, the only thing makeup is painted on.
pub fn is_head_map(texture: &str) -> bool {
    let n = crate::shared::basename(texture).to_ascii_lowercase();
    n.contains("skin_head")
}

/// The makeup layer with that name, if it is one.
pub fn makeup_named(name: &str) -> Option<&'static Makeup> {
    MAKEUP.iter().find(|m| m.name.eq_ignore_ascii_case(name))
}

/// Blend `colour` over the image where `mask` covers, reading the mask's own
/// palette channel. Scale is nearest-neighbour, like [`composite`].
pub fn composite_channel(
    rgba: &mut [u8],
    width: usize,
    height: usize,
    mask: &Agf,
    channel: u8,
    colour: [f32; 3],
    opacity: f32,
) {
    if width == 0 || height == 0 || rgba.len() < width * height * 4 {
        return;
    }
    let (mw, mh) = (mask.width as usize, mask.height as usize);
    let tint = colour.map(|c| c.clamp(0.0, 1.0) * 255.0);
    let ch = channel.clamp(1, 3) as usize;
    for y in 0..height {
        let src = &mask.indices[(y * mh / height) * mw..][..mw];
        for x in 0..width {
            let i = src[x * mw / width] as usize;
            let a = (mask.palette.get(i).map(|p| p[ch]).unwrap_or(0) as f32 / 255.0 * opacity)
                .clamp(0.0, 1.0);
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

/// The menus list the styles (Thin, Monobrow, Normal, Thick; the female has Drawn
/// instead of Monobrow) and a palette, but name no default, so "Normal" in dark
/// brown is a choice. The colour is the midpoint of the `browndark` swatch's two
/// tones (`0.041,0.016,0.011` and `0.460,0.185,0.075`); how the game combined the
/// two tones is not known.
pub const LAYERS: &[FaceLayer] = &[
    FaceLayer {
        skin: "male01_skin_head_white_c.dds",
        // The smallest depot object of the male rig that bundles the TEXGEN masks.
        archive: "00000000-00000000-00000010-00000000_T034",
        agf: "male01_eyebrows_medium_lod1.agf",
        colour: [0.2505, 0.1005, 0.043],
        opacity: 1.0,
    },
    FaceLayer {
        skin: "female01_skin_head_white_c.dds",
        archive: "00000000-00000000-00000010-00000001_T034",
        agf: "female01_eyebrows_medium_lod1.agf",
        colour: [0.2505, 0.1005, 0.043],
        opacity: 1.0,
    },
];

/// The character creator's eyebrow (and hair) colour swatches, `COLOUR_1` and
/// `COLOUR_2` of each `<ITEM>` in `EyebrowsColour`, identical in both genders' files.
/// `COLOUR_1` is the dark tone and `COLOUR_2` the light one (`blue` is black and
/// blue, `white` is grey and white).
/// The character creator's controls, in the game's own order.
///
/// Taken from `0x13C53C`, which tests a name against every control with a chain
/// of `strcmp`s; the chain order matches the order in
/// `HUMANFEMALE_CHARACTERCUSTOMISATION.XML`. `pshome-cli preset` stores a preset's
/// controls by this index.
///
/// The chain proves the set and the order, not the indexing: the FD05 table the
/// control resolves through is sorted by hash, so a control's *slot* is its
/// position in that ordering, not its number here. See [`FACE_SHAPE_ARGS`].
pub const CONTROL_NAMES: &[&str] = &[
    "HeadHeight",
    "CraniumWidth",
    "CraniumScale",
    "BrowWidth",
    "BrowHeight",
    "BrowAngle",
    "BrowSet",
    "FaceDepth",
    "FaceScale",
    "EyesDistanceApart",
    "EyesHeight",
    "EyesAngle",
    "EyesScale",
    "CheeksWidth",
    "CheeksHeight",
    "EarsAngle",
    "EarsScale",
    "NoseWidth",
    "NoseHeight",
    "NoseAngle",
    "NoseLength",
    "JowlWidth",
    "JowlHeight",
    "LipsWidth",
    "LipsHeight",
    "LipsDepth",
    "LipsFullness",
    "ChinWidth",
    "ChinHeight",
    "ChinAngle",
    "ChinDoubleChin",
    "NeckThickness",
    "NeckLength",
    "ForeheadSlope",
    "HeadDepth",
    "FaceWidth",
    "ForeheadWidth",
    "EyeDroop",
    "EyeOverhang",
    "EarHeight",
    "EarDepth",
    "CheekFullness",
    "CheekShape",
    "CraniumAsymmetryX",
    "CraniumAsymmetryY",
    "FaceAsymmetryX",
    "FaceAsymmetryY",
    "EyesAsymmetryX",
    "EyesAsymmetryY",
    "EarsAsymmetryX",
    "EarsAsymmetryY",
    "LipsAsymmetryX",
    "LipsAsymmetryY",
    "ChinAsymmetryX",
    "ChinAsymmetryY",
    "NoseBrokenX",
    "NoseBrokenY",
    "RaceWhite",
    "RaceEastAsian",
    "RaceAsian",
    "RaceBlack",
    "EyeWrinkles",
    "MouthWrinkles",
    "NeckWrinkles",
    "BrowWrinkles",
    "EyeDarkness",
    "BodyFatness",
    "BodyHeight",
    "RaceMiddleEastern",
    "RaceLatinoHispanic",
    "RaceNativeAmerican",
    "RaceNativeAustralian",
    "RaceNewAsian",
    "Freckles",
    "EyeShadowOpacity",
    "EyeLinerOpacity",
    "BlusherOpacity",
    "LipstickOpacity",
    "LipstickGloss",
    "HairStyleColourX",
    "HairStyleColourY",
    "LipstickColourX",
    "LipstickColourY",
    "FacialHairColourX",
    "FacialHairColourY",
    "EyebrowColourX",
    "EyebrowColourY",
    "EyeLinerColourX",
    "EyeLinerColourY",
    "BlusherColourX",
    "BlusherColourY",
    "EyeShadowColourX",
    "EyeShadowColourY",
    "HairStyleColour",
    "LipstickColour",
    "FacialHairColour",
    "EyebrowColour",
    "EyeLinerColour",
    "BlusherColour",
    "EyeShadowColour",
];

/// The expression arguments that change the head, with what each drives.
///
/// Found by running the game's own evaluator at `1.0` (`pshome-cli face`) and
/// keeping every argument with non-zero output - arrow, never inferred. The
/// picker builds its sliders from this, so it only offers knobs with an effect.
///
/// These are **argument** indices, not control numbers. The control named in each
/// label was confirmed by peak displacement matching a separately measured value
/// (see the README table); the rest are left as their morph hash because the game
/// does not name them and the control-to-slot step is only resolved for those.
pub const FACE_SHAPE_ARGS: &[(u32, &str)] = &[
    (1, "04DDBE78"),
    (5, "ED16F7A8"),
    (7, "88AF5C0D"),
    (10, "AE5487D5"),
    (14, "87C1FC51"),
    (17, "lips (FACE_lips_mod)"),
    (18, "lips (FACE_lips_mod)"),
    (26, "jaw (jawPivotJ_1)"),
    (33, "CFAF5903"),
    (34, "18529A26"),
    (35, "94AB37AA"),
    (36, "FaceAsymmetryX"),
    (37, "EarHeight"),
    (38, "LipsWidth"),
    (40, "5202F197"),
    (42, "F3430033"),
    (43, "9E2CEB7E"),
    (68, "NeckThickness"),
    (73, "814EE6A1"),
    (76, "F060712C"),
];

/// A slider's label: the control it was confirmed against, else the mesh's own
/// name for its morph target, else the hash.
///
/// Two of these were briefly mislabelled by hash when the mesh already names the
/// target (`F3430033` is `jawout`, `9E2CEB7E` is `jawleft`), so the lookup goes
/// through [`crate::mdl::blend::name_of`] rather than trusting the table above.
pub fn face_shape_label(arg: u32) -> String {
    let Some((_, raw)) = FACE_SHAPE_ARGS.iter().find(|(a, _)| *a == arg) else {
        return String::new();
    };
    if raw.contains(' ') {
        return raw.to_string();
    }
    if let Ok(h) = u32::from_str_radix(raw, 16) {
        if let Some(n) = crate::mdl::blend::name_of(h) {
            return n.to_string();
        }
        return format!("morph {raw}");
    }
    raw.to_string()
}

/// Which bone family an argument's joint channels point at.
fn family(bones: &[(crate::face_eval::ArgKind, &str)]) -> Option<&'static str> {
    const FAMILIES: &[(&str, &str)] = &[
        ("eyesocket_jnt", "eyes"),
        ("eyesocket", "eyes"),
        ("_eye", "eyes"),
        ("brow", "brow"),
        ("nose", "nose"),
        ("lips", "mouth"),
        ("tongue", "mouth"),
        ("chin", "chin"),
        ("doublechin", "chin"),
        ("cheek", "cheeks"),
        ("ear", "ears"),
        ("jowl", "jowls"),
        ("jaw", "jaw"),
        ("skull", "head"),
        ("head_scale", "head"),
        ("head_length", "head"),
        ("neck", "neck"),
        ("filler", "face"),
        ("scale_mod", "face"),
        ("glasses", "accessory"),
        ("accessory", "accessory"),
    ];
    let mut joined = String::new();
    for (_, n) in bones {
        joined.push_str(&n.to_ascii_lowercase());
        joined.push(' ');
    }
    FAMILIES
        .iter()
        .find(|(needle, _)| joined.contains(needle))
        .map(|(_, fam)| *fam)
}

/// Every argument the evaluator responds to, grouped into the menu it belongs to.
///
/// Built from [`crate::face_eval::FaceEval::effects`] rather than from morph
/// output, because a bone-only control - the whole eye menu - produces no morph
/// and was invisible to a morph-only scan.
///
/// The second argument block (342 and up) repeats the shape knobs at a fraction
/// of their range, the same morph targets at lower peaks, so it is left out
/// rather than offered as a second set of identical sliders.
pub fn shape_groups(sex: crate::face_eval::Sex) -> Vec<(&'static str, Vec<(u32, String)>)> {
    const ORDER: &[&str] = &[
        "head", "eyes", "brow", "nose", "ears", "mouth", "chin", "cheeks", "jowls", "jaw",
        "neck", "face", "shape", "accessory", "other",
    ];
    let avatar = match sex {
        crate::face_eval::Sex::Male => 0x2DA3BC3F,
        crate::face_eval::Sex::Female => 0x8B2A7276,
    };
    let Some(rig) = crate::rig::Rig::for_avatar_id(avatar) else {
        return Vec::new();
    };
    let probe = crate::face_eval::FaceEval::new(sex);
    let mut grouped: std::collections::BTreeMap<&'static str, Vec<(u32, String)>> =
        Default::default();
    for (arg, morphs, bones) in probe.effects(sex, &rig) {
        if arg >= 342 {
            continue;
        }
        let known = face_shape_label(arg);
        let label = if known.is_empty() {
            bones
                .first()
                .map(|(_, b)| format!("bone {b}"))
                .unwrap_or_else(|| format!("arg {arg}"))
        } else {
            known.clone()
        };
        // A morph slider is grouped as a shape control even when it also drags an
        // accessory bone: `LipsWidth` touches `ACCESSORY_SCALE_Z`, which is
        // incidental and once filed it under "accessory".
        let fam = if !morphs.is_empty() && !known.is_empty() {
            "shape"
        } else {
            family(&bones).unwrap_or("other")
        };
        grouped.entry(fam).or_default().push((arg, label));
    }
    ORDER
        .iter()
        .filter_map(|k| grouped.remove(*k).map(|v| (*k, v)))
        .collect()
}

#[cfg(test)]
mod control_tests {
    use super::*;

    /// The four controls whose morph was measured twice: once from the control
    /// side, and again here by peak displacement. Pinning them keeps the order
    /// from drifting, since the whole indexing depends on it.
    #[test]
    fn verified_controls_name_their_morphs() {
        for (control, name, arg) in [
            (23, "LipsWidth", 38),
            (31, "NeckThickness", 68),
            (39, "EarHeight", 37),
            (45, "FaceAsymmetryX", 36),
        ] {
            assert_eq!(CONTROL_NAMES[control], name, "control {control}");
            let label = FACE_SHAPE_ARGS
                .iter()
                .find(|(a, _)| *a == arg)
                .map(|(_, l)| *l)
                .expect("arg present");
            assert_eq!(label, name, "arg {arg}");
        }
    }

    /// The table must not silently lose or duplicate an argument; the picker
    /// builds one slider each.
    #[test]
    fn face_shape_args_are_unique() {
        let mut seen = std::collections::BTreeSet::new();
        for (a, _) in FACE_SHAPE_ARGS {
            assert!(seen.insert(*a), "argument {a} listed twice");
        }
        assert!(!seen.is_empty());
    }

    /// Every menu the evaluator can drive must appear, and the bone-only ones
    /// are the point: they produce no morph, so a morph-only scan dropped them
    /// and the eye menu vanished from the picker.
    #[test]
    fn shape_groups_cover_the_bone_only_menus() {
        let groups = shape_groups(crate::face_eval::Sex::Female);
        let names: Vec<&str> = groups.iter().map(|(n, _)| *n).collect();
        for want in ["head", "eyes", "brow", "nose", "ears", "mouth", "chin", "cheeks", "jaw"] {
            assert!(names.contains(&want), "menu {want} missing from {names:?}");
        }
        // The eye menu is entirely bone-driven; if this ever empties, the
        // enumeration fell back to morphs.
        let eyes = groups.iter().find(|(n, _)| *n == "eyes").expect("eyes");
        assert!(eyes.1.len() >= 8, "only {} eye sliders", eyes.1.len());
        // Every slider must be offerable: a blank label is a bug.
        for (name, sliders) in &groups {
            assert!(!sliders.is_empty(), "menu {name} is empty");
            for (arg, label) in sliders {
                assert!(!label.is_empty(), "arg {arg} in {name} has no label");
            }
        }
    }

    /// Hair is a neutral grey fibre atlas, so the swatch must supply the colour
    /// without destroying the shading. A multiply keeps the fibre detail; the
    /// test pins both the neutrality it depends on and that alpha survives.
    #[test]
    fn tinting_hair_colours_it_and_keeps_alpha() {
        // A grey half-intensity atlas pixel with a mid alpha.
        let mut px = vec![128, 128, 128, 200];
        tint_hair(&mut px, [1.0, 0.0, 0.0]);
        assert_eq!(px, vec![128, 0, 0, 200], "red swatch, alpha untouched");

        // Swatch 4 is "black", but the palette stores a dark/light pair and
        // brow_swatch returns their midpoint, so it is near-black, not 0.
        let mut px = vec![255, 255, 255, 255];
        tint_hair(&mut px, hair_swatch(4));
        let k = hair_swatch(4);
        assert_eq!(&px[..3], &k.map(|c| (c * 255.0).round() as u8));
        assert!(px[0] < 40, "black should be dark, got {}", px[0]);

        // Hair and eyebrows really are the same 15 swatches in the same order.
        for i in 0..BROW_PALETTE.len() {
            assert_eq!(hair_swatch(i), brow_swatch(i));
        }
    }

    /// The predicate must be specific: tinting an eye or a head map would wreck
    /// them, and the hair maps are named `<body>_Hair_<style>_C.dds`.
    #[test]
    fn only_hair_colour_maps_are_tinted() {
        assert!(is_hair_map("\\characters_v2\\female\\female01\\hair\\female01_hair_ponytight_c.dds"));
        assert!(is_hair_map("Female01_Hair_ponybangsband_C.dds"));
        assert!(!is_hair_map("female01_skin_head_white_c.dds"));
        assert!(!is_hair_map("generic01_eye_browndark_c.dds"));
        assert!(!is_hair_map("female01_hair_ponytight_n.dds"));
    }

    #[test]
    fn control_names_are_unique_and_ordered() {
        assert_eq!(CONTROL_NAMES.len(), 100);
        assert_eq!(CONTROL_NAMES[0], "HeadHeight");
        assert_eq!(CONTROL_NAMES[57], "RaceWhite");
        assert_eq!(CONTROL_NAMES[75], "EyeLinerOpacity");
        assert_eq!(CONTROL_NAMES[76], "BlusherOpacity");
        let uniq: std::collections::BTreeSet<_> = CONTROL_NAMES.iter().collect();
        assert_eq!(uniq.len(), CONTROL_NAMES.len());
    }
}

pub const BROW_PALETTE: &[(&str, [f32; 3], [f32; 3])] = &[
    ("blondedark", [0.091, 0.064, 0.038], [0.828, 0.703, 0.469]),
    ("blondelight", [0.163, 0.131, 0.048], [1.000, 0.937, 0.677]),
    ("browndark", [0.041, 0.016, 0.011], [0.460, 0.185, 0.075]),
    ("brownlight", [0.084, 0.059, 0.038], [0.533, 0.289, 0.191]),
    ("black", [0.000, 0.000, 0.000], [0.231, 0.231, 0.231]),
    ("gingerdark", [0.127, 0.015, 0.012], [0.677, 0.306, 0.043]),
    ("gingerlight", [0.274, 0.151, 0.052], [1.000, 0.763, 0.424]),
    ("auburn", [0.032, 0.001, 0.000], [0.764, 0.204, 0.008]),
    ("greydark", [0.079, 0.079, 0.079], [0.394, 0.394, 0.394]),
    ("greylight", [0.140, 0.140, 0.140], [0.698, 0.698, 0.698]),
    ("white", [0.375, 0.375, 0.375], [1.000, 1.000, 1.000]),
    ("red", [0.045, 0.015, 0.015], [0.878, 0.010, 0.010]),
    ("purple", [0.070, 0.007, 0.030], [0.878, 0.010, 0.445]),
    ("pink", [0.142, 0.000, 0.059], [1.000, 0.279, 0.863]),
    ("blue", [0.000, 0.000, 0.000], [0.245, 0.286, 0.858]),
];

/// The brow colour of swatch `index` (clamped), as the midpoint of its two tones.
pub fn brow_swatch(index: usize) -> [f32; 3] {
    let (_, dark, light) = BROW_PALETTE[index.min(BROW_PALETTE.len() - 1)];
    [0, 1, 2].map(|c| (dark[c] + light[c]) / 2.0)
}

/// Tint a hair map with a swatch colour, multiplying as the game does.
///
/// Hair ships as a neutral grey fibre atlas - measured on the female pony, every
/// opaque pixel is exactly `r == g == b` - so the colour map is luminance detail
/// and the swatch supplies the colour. Multiplying is therefore the operation the
/// game must use: the atlas already holds the shading, and the swatch only says
/// what colour that shading is. The alpha channel (the cut-out) is left alone.
///
/// Hair shares the eyebrow palette: the creator's `HairStyleColour` and
/// `EyebrowsColour` menus list the same 15 `SW_Hair_*` swatches in the same
/// order, so the choice of index is the same.
pub fn tint_hair(rgba: &mut [u8], colour: [f32; 3]) {
    if rgba.len() < 4 {
        return;
    }
    let k = colour.map(|c| c.clamp(0.0, 1.0) * 255.0);
    for px in rgba.chunks_exact_mut(4) {
        for c in 0..3 {
            px[c] = (px[c] as f32 * k[c] / 255.0).round().clamp(0.0, 255.0) as u8;
        }
    }
}

/// The hair swatch colour for a palette index, as sRGB 0-1.
pub fn hair_swatch(index: usize) -> [f32; 3] {
    brow_swatch(index)
}

/// Whether a texture is a hair colour map ("luminance detail to be tinted"),
/// rather than a head map or an eye.
pub fn is_hair_map(texture: &str) -> bool {
    let name = crate::shared::basename(texture).to_ascii_lowercase();
    name.contains("hair") && name.ends_with("_c.dds")
}

/// The layer for a skin texture, by case-insensitive file name.
pub fn layer_for(texture: &str) -> Option<&'static FaceLayer> {
    let name = crate::shared::basename(texture);
    LAYERS.iter().find(|l| l.skin.eq_ignore_ascii_case(&name))
}

/// The character creator's eyebrow styles: the name used on the command line, the
/// part of the mask file name, and which bodies have it. The menus list Thin,
/// Monobrow, Normal and Thick for the male and Thin, Drawn, Normal and Thick for
/// the female; "Normal" is the `medium` mask.
pub const BROW_STYLES: &[(&str, &str, bool, bool)] = &[
    //  name      file part  male   female
    ("thin", "thin", true, true),
    ("mono", "mono", true, false),
    ("normal", "medium", true, true),
    ("thick", "thick", true, true),
    ("drawn", "drawn", false, true),
];

/// The file part for a style name, if it exists at all.
pub fn brow_style_part(name: &str) -> Option<&'static str> {
    BROW_STYLES.iter().find(|s| s.0.eq_ignore_ascii_case(name)).map(|s| s.1)
}

/// Whether a style (by its file part) exists for this body.
pub fn brow_style_exists(part: &str, male: bool) -> bool {
    BROW_STYLES.iter().any(|s| s.1 == part && if male { s.2 } else { s.3 })
}

/// Style names available to a body, in the menu's own order.
///
/// The orders differ and are not a subset of a single list: the male menu is
/// Thin, Monobrow, Normal, Thick while the female is Thin, Drawn, Normal, Thick
/// (each `ITEM_LIST` in `*_CharacterCustomisation.xml`), and an index in a preset
/// refers to that order. Deriving one by filtering the other puts `drawn` last
/// for the female, which is wrong.
pub fn brow_styles_for(male: bool) -> Vec<&'static str> {
    if male {
        vec!["thin", "mono", "normal", "thick"]
    } else {
        vec!["thin", "drawn", "normal", "thick"]
    }
}

/// The mask file for `layer` in style `part` (the default layer is `medium`).
pub fn style_agf(layer: &FaceLayer, part: &str) -> String {
    layer.agf.replace("_medium_", &format!("_{part}_"))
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

    /// Both default skin maps get brows. (An earlier version gave the female none,
    /// believing hers were painted in; that is true of the black, asian and latina
    /// head maps but not of the default white one, so she had no brows at all.)
    #[test]
    fn both_default_skin_maps_get_brows() {
        let m = layer_for("male01_skin_head_white_c.dds").expect("male layer");
        let f = layer_for("FEMALE01_SKIN_HEAD_WHITE_C.DDS").expect("female layer, any case");
        assert!(m.agf.starts_with("male01_eyebrows"));
        assert!(f.agf.starts_with("female01_eyebrows"));
        assert_ne!(m.archive, f.archive, "each gender's masks live in its own rig object");
        assert!(layer_for(r"DATA\X\MALE01_SKIN_HEAD_WHITE_C.DDS").is_some(), "path ignored");
        // Other tones' maps are other people's paintings and already carry brows.
        assert!(layer_for("female01_skin_head_asian_c.dds").is_none());
    }

    #[test]
    fn the_default_colour_is_the_browndark_swatch_midpoint() {
        let (name, dark, light) = BROW_PALETTE[2];
        assert_eq!(name, "browndark");
        let mid = [0, 1, 2].map(|c| (dark[c] + light[c]) / 2.0);
        for l in LAYERS {
            for c in 0..3 {
                assert!((l.colour[c] - mid[c]).abs() < 1e-3, "{}: {:?} vs {mid:?}", l.skin, l.colour);
            }
        }
    }

    #[test]
    fn the_palette_is_the_games_fifteen_swatches() {
        assert_eq!(BROW_PALETTE.len(), 15);
        for (name, dark, light) in BROW_PALETTE {
            assert!(!name.is_empty());
            for c in 0..3 {
                assert!((0.0..=1.0).contains(&dark[c]) && (0.0..=1.0).contains(&light[c]), "{name}");
            }
        }
        assert_eq!(brow_swatch(usize::MAX), brow_swatch(14), "an index past the end clamps");
    }

    #[test]
    fn styles_swap_the_mask_and_only_exist_for_their_body() {
        let m = layer_for("male01_skin_head_white_c.dds").unwrap();
        let f = layer_for("female01_skin_head_white_c.dds").unwrap();
        assert_eq!(style_agf(m, brow_style_part("mono").unwrap()), "male01_eyebrows_mono_lod1.agf");
        assert_eq!(style_agf(f, brow_style_part("DRAWN").unwrap()), "female01_eyebrows_drawn_lod1.agf");
        // "normal" is the default `medium` mask, so it changes nothing.
        assert_eq!(style_agf(m, brow_style_part("normal").unwrap()), m.agf);
        assert!(brow_style_exists("mono", true) && !brow_style_exists("mono", false));
        assert!(brow_style_exists("drawn", false) && !brow_style_exists("drawn", true));
        assert_eq!(brow_styles_for(true), ["thin", "mono", "normal", "thick"]);
        // Female menu order differs in the second slot, not the last: the drawn
        // style sits after Thin in the ITEM_LIST, so a preset index of 1 means
        // drawn, not normal.
        assert_eq!(brow_styles_for(false), ["thin", "drawn", "normal", "thick"]);
        assert_eq!(brow_style_part("nonsense"), None);
    }
}
