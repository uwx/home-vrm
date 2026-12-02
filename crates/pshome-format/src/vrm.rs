//! `VRMC_vrm` 1.0 extension.
//!
//! Field names, the 55-bone vocabulary and the meta enum values were taken from
//! the published schemas under `vrm-c/vrm-specification` rather than from
//! memory — a wrong bone name or enum string yields a file that silently fails
//! to load, which is the worst failure mode for a VRM.
//!
//! Sources:
//! * `VRMC_vrm.schema.json` — `specVersion`, `meta`, `humanoid` are required
//! * `VRMC_vrm.humanoid.humanBones.schema.json` — 55 names, 15 required
//! * `VRMC_vrm.meta.schema.json` — `name`, `authors`, `licenseUrl` required
//!
//! We map 52 of 55: the rig has no `leftEye`, `rightEye` or `jaw` bones.

use crate::rig::Rig;

/// PS Home bone -> VRM 1.0 humanoid bone, in a stable order.
///
/// Note the VRM vocabulary: the thumb starts at `ThumbMetacarpal`, and the
/// little finger is `Little`, not `Pinky`. The PS Home rig has four thumb
/// joints (`LeftThumb1..3` plus `LeftThumbNull`) and only three VRM slots, so
/// `ThumbNull` is unused.
pub const HUMANOID_MAP: &[(&str, &str)] = &[
    // torso
    //
    // `hips` maps to `Pelvis`, not `Hips`. In the PS Home rig `Spine` and `Hips`
    // are *siblings* — both children of `Pelvis` — so mapping hips to `Hips`
    // leaves `spine` with no humanoid ancestor, which violates the spec's fixed
    // parent-child relationship. `Pelvis` is the real common ancestor of the
    // spine and the legs, and is where the hip rotation belongs.
    ("hips", "Pelvis"),
    ("spine", "Spine"),
    ("chest", "Spine2"),
    ("upperChest", "Spine3"),
    ("neck", "Neck1"),
    ("head", "Head"),
    // left leg
    ("leftUpperLeg", "LeftUpLeg"),
    ("leftLowerLeg", "LeftLeg"),
    ("leftFoot", "LeftFoot"),
    ("leftToes", "LeftToes"),
    // right leg
    ("rightUpperLeg", "RightUpLeg"),
    ("rightLowerLeg", "RightLeg"),
    ("rightFoot", "RightFoot"),
    ("rightToes", "RightToes"),
    // left arm
    ("leftShoulder", "LeftShoulder"),
    ("leftUpperArm", "LeftArm"),
    ("leftLowerArm", "LeftForeArm"),
    ("leftHand", "LeftHand"),
    // right arm
    ("rightShoulder", "RightShoulder"),
    ("rightUpperArm", "RightArm"),
    ("rightLowerArm", "RightForeArm"),
    ("rightHand", "RightHand"),
    // left hand: thumb has metacarpal/proximal/distal, others proximal/intermediate/distal
    ("leftThumbMetacarpal", "LeftThumb1"),
    ("leftThumbProximal", "LeftThumb2"),
    ("leftThumbDistal", "LeftThumb3"),
    ("leftIndexProximal", "LeftIndex1"),
    ("leftIndexIntermediate", "LeftIndex2"),
    ("leftIndexDistal", "LeftIndex3"),
    ("leftMiddleProximal", "LeftMiddle1"),
    ("leftMiddleIntermediate", "LeftMiddle2"),
    ("leftMiddleDistal", "LeftMiddle3"),
    ("leftRingProximal", "LeftRing1"),
    ("leftRingIntermediate", "LeftRing2"),
    ("leftRingDistal", "LeftRing3"),
    ("leftLittleProximal", "LeftPinky1"),
    ("leftLittleIntermediate", "LeftPinky2"),
    ("leftLittleDistal", "LeftPinky3"),
    // right hand
    ("rightThumbMetacarpal", "RightThumb1"),
    ("rightThumbProximal", "RightThumb2"),
    ("rightThumbDistal", "RightThumb3"),
    ("rightIndexProximal", "RightIndex1"),
    ("rightIndexIntermediate", "RightIndex2"),
    ("rightIndexDistal", "RightIndex3"),
    ("rightMiddleProximal", "RightMiddle1"),
    ("rightMiddleIntermediate", "RightMiddle2"),
    ("rightMiddleDistal", "RightMiddle3"),
    ("rightRingProximal", "RightRing1"),
    ("rightRingIntermediate", "RightRing2"),
    ("rightRingDistal", "RightRing3"),
    ("rightLittleProximal", "RightPinky1"),
    ("rightLittleIntermediate", "RightPinky2"),
    ("rightLittleDistal", "RightPinky3"),
];

/// Bones VRM requires in `humanBones`, per the schema.
pub const REQUIRED: &[&str] = &[
    "hips",
    "spine",
    "head",
    "leftUpperLeg",
    "leftLowerLeg",
    "leftFoot",
    "rightUpperLeg",
    "rightLowerLeg",
    "rightFoot",
    "leftUpperArm",
    "leftLowerArm",
    "leftHand",
    "rightUpperArm",
    "rightLowerArm",
    "rightHand",
];

/// Fixed parent-child relationships, from `humanoid.md`.
///
/// The spec states: *"The parent bone of the humanoid bone is fixed. If no
/// non-essential parent bone exists, look for the parent bone of the parent
/// bone."* and *"It is permissible to have non-humanoid bone nodes between
/// humanoid bones."*
///
/// So the requirement is on the **nearest mapped humanoid ancestor**, which is
/// why the PS Home rig's extra `Spine1`, `Neck`, `Pelvis`-above-hips and helper
/// bones are fine as long as those relationships hold.
pub const REQUIRED_ANCESTOR: &[(&str, &str)] = &[
    ("spine", "hips"),
    ("chest", "spine"),
    ("upperChest", "chest"),
    ("neck", "upperChest"),
    ("head", "neck"),
    ("leftShoulder", "upperChest"),
    ("leftUpperArm", "leftShoulder"),
    ("leftLowerArm", "leftUpperArm"),
    ("leftHand", "leftLowerArm"),
    ("rightShoulder", "upperChest"),
    ("rightUpperArm", "rightShoulder"),
    ("rightLowerArm", "rightUpperArm"),
    ("rightHand", "rightLowerArm"),
    ("leftUpperLeg", "hips"),
    ("leftLowerLeg", "leftUpperLeg"),
    ("leftFoot", "leftLowerLeg"),
    ("leftToes", "leftFoot"),
    ("rightUpperLeg", "hips"),
    ("rightLowerLeg", "rightUpperLeg"),
    ("rightFoot", "rightLowerLeg"),
    ("rightToes", "rightFoot"),
    ("leftThumbMetacarpal", "leftHand"),
    ("leftThumbProximal", "leftThumbMetacarpal"),
    ("leftThumbDistal", "leftThumbProximal"),
    ("leftIndexProximal", "leftHand"),
    ("leftIndexIntermediate", "leftIndexProximal"),
    ("leftIndexDistal", "leftIndexIntermediate"),
    ("leftMiddleProximal", "leftHand"),
    ("leftMiddleIntermediate", "leftMiddleProximal"),
    ("leftMiddleDistal", "leftMiddleIntermediate"),
    ("leftRingProximal", "leftHand"),
    ("leftRingIntermediate", "leftRingProximal"),
    ("leftRingDistal", "leftRingIntermediate"),
    ("leftLittleProximal", "leftHand"),
    ("leftLittleIntermediate", "leftLittleProximal"),
    ("leftLittleDistal", "leftLittleIntermediate"),
    ("rightThumbMetacarpal", "rightHand"),
    ("rightThumbProximal", "rightThumbMetacarpal"),
    ("rightThumbDistal", "rightThumbProximal"),
    ("rightIndexProximal", "rightHand"),
    ("rightIndexIntermediate", "rightIndexProximal"),
    ("rightIndexDistal", "rightIndexIntermediate"),
    ("rightMiddleProximal", "rightHand"),
    ("rightMiddleIntermediate", "rightMiddleProximal"),
    ("rightMiddleDistal", "rightMiddleIntermediate"),
    ("rightRingProximal", "rightHand"),
    ("rightRingIntermediate", "rightRingProximal"),
    ("rightRingDistal", "rightRingIntermediate"),
    ("rightLittleProximal", "rightHand"),
    ("rightLittleIntermediate", "rightLittleProximal"),
    ("rightLittleDistal", "rightLittleIntermediate"),
];

/// Check the humanoid parent-child relationships. Empty means compliant.
pub fn validate_hierarchy(rig: &Rig) -> Vec<String> {
    let map = human_bones(rig);
    let find = |name: &str| map.iter().find(|(n, _)| *n == name).map(|(_, i)| *i);
    let name_of = |idx: usize| map.iter().find(|(_, i)| *i == idx).map(|(n, _)| *n);

    let mut errors = Vec::new();
    for (child, expected) in REQUIRED_ANCESTOR {
        // Skip pairs where either bone is absent from this rig.
        let (Some(child_idx), Some(_)) = (find(child), find(expected)) else {
            continue;
        };
        // Walk up to the nearest *mapped* humanoid bone, skipping non-humanoid
        // nodes, which the spec explicitly permits.
        let mut cur = child_idx;
        let mut found = None;
        while let Some(p) = rig.parent(cur) {
            if let Some(n) = name_of(p) {
                found = Some(n);
                break;
            }
            cur = p;
        }
        match found {
            None => errors.push(format!(
                "{child}: no humanoid ancestor, spec requires {expected}"
            )),
            Some(f) if f != *expected => errors.push(format!(
                "{child}: nearest humanoid ancestor is {f}, spec requires {expected}"
            )),
            _ => {}
        }
    }
    errors
}

/// Metadata block. Only `name`, `authors` and `licenseUrl` are required, but the
/// defaults here are deliberately restrictive: the geometry and textures are
/// Sony's, so an export must not imply redistribution rights.
#[derive(Clone, Debug)]
pub struct Meta {
    pub name: String,
    pub version: String,
    pub authors: Vec<String>,
    pub license_url: String,
    pub avatar_permission: &'static str,
    pub commercial_usage: &'static str,
    pub modification: &'static str,
    pub allow_redistribution: bool,
    pub credit_notation: &'static str,
}

impl Default for Meta {
    fn default() -> Self {
        Self {
            name: "PS Home avatar".into(),
            version: "1.0".into(),
            authors: vec!["PS Home asset export".into()],
            license_url: "https://vrm.dev/licenses/1.0/".into(),
            avatar_permission: "onlyAuthor",
            commercial_usage: "personalNonProfit",
            modification: "prohibited",
            allow_redistribution: false,
            credit_notation: "required",
        }
    }
}

fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

/// Bone name -> node index pairs for every mapped bone present in the rig.
pub fn human_bones(rig: &Rig) -> Vec<(&'static str, usize)> {
    HUMANOID_MAP
        .iter()
        .filter_map(|(vrm, phome)| rig.index_of(phome).map(|i| (*vrm, i)))
        .collect()
}

/// Which required bones are missing. Empty means the rig is exportable.
pub fn missing_required(rig: &Rig) -> Vec<&'static str> {
    REQUIRED
        .iter()
        .copied()
        .filter(|r| {
            !HUMANOID_MAP
                .iter()
                .any(|(v, p)| v == r && rig.index_of(p).is_some())
        })
        .collect()
}

/// Serialise the `VRMC_vrm` extension object (the value of `extensions.VRMC_vrm`).
pub fn extension_json(rig: &Rig, meta: &Meta) -> String {
    let bones: Vec<String> = human_bones(rig)
        .into_iter()
        .map(|(name, node)| format!(r#""{name}":{{"node":{node}}}"#))
        .collect();
    let authors: Vec<String> = meta.authors.iter().map(|a| format!(r#""{}""#, escape(a))).collect();
    format!(
        concat!(
            r#"{{"specVersion":"1.0","#,
            r#""meta":{{"name":"{name}","version":"{ver}","authors":[{authors}],"#,
            r#""licenseUrl":"{lic}","avatarPermission":"{av}","#,
            r#""commercialUsage":"{cu}","modification":"{mod}","#,
            r#""allowRedistribution":{redist},"creditNotation":"{credit}"}},"#,
            r#""humanoid":{{"humanBones":{{{bones}}}}}}}"#
        ),
        name = escape(&meta.name),
        ver = escape(&meta.version),
        authors = authors.join(","),
        lic = escape(&meta.license_url),
        av = meta.avatar_permission,
        cu = meta.commercial_usage,
        mod = meta.modification,
        redist = meta.allow_redistribution,
        credit = meta.credit_notation,
        bones = bones.join(","),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rig::{FEMALE, MALE};

    #[test]
    fn both_rigs_map_all_required_bones() {
        for rig in [&FEMALE, &MALE] {
            assert!(
                missing_required(rig).is_empty(),
                "{:?} missing {:?}",
                rig.gender,
                missing_required(rig)
            );
        }
    }

    #[test]
    fn maps_52_of_55_bones() {
        // 55 total, minus leftEye/rightEye/jaw which the rig does not have.
        assert_eq!(human_bones(&FEMALE).len(), 52);
    }

    #[test]
    fn vrm_names_are_unique() {
        let mut seen = std::collections::HashSet::new();
        for (v, _) in HUMANOID_MAP {
            assert!(seen.insert(*v), "duplicate {v}");
        }
    }

    #[test]
    fn thumb_and_little_use_vrm_vocabulary() {
        // Guards against the natural-but-wrong "ThumbProximal" for the first
        // thumb joint and "Pinky" instead of "Little".
        let names: Vec<&str> = HUMANOID_MAP.iter().map(|(v, _)| *v).collect();
        assert!(names.contains(&"leftThumbMetacarpal"));
        assert!(names.contains(&"leftLittleProximal"));
        assert!(!names.contains(&"leftPinkyProximal"));
    }

    #[test]
    fn extension_json_is_well_formed_shape() {
        let j = extension_json(&FEMALE, &Meta::default());
        assert!(j.starts_with(r#"{"specVersion":"1.0","meta":{"#));
        assert!(j.contains(r#""licenseUrl":"https://vrm.dev/licenses/1.0/""#));
        // hips binds to Pelvis (index 1), not Hips (2).
        assert!(
            j.contains(r#""humanoid":{"humanBones":{"hips":{"node":1}"#),
            "{j}"
        );
        assert!(j.contains(r#""leftLittleDistal":{"node":47}"#));
        assert!(j.ends_with("}}"));
    }

    #[test]
    fn both_rigs_satisfy_the_humanoid_hierarchy() {
        for rig in [&FEMALE, &MALE] {
            let errs = validate_hierarchy(rig);
            assert!(errs.is_empty(), "{:?}: {errs:?}", rig.gender);
        }
    }

    #[test]
    fn hips_is_the_common_ancestor_of_spine_and_legs() {
        // The whole reason hips maps to Pelvis: Spine and Hips are siblings in
        // the PS Home rig, so binding hips to Hips orphans the spine.
        let rig = &FEMALE;
        let hips = HUMANOID_MAP.iter().find(|(v, _)| *v == "hips").unwrap().1;
        assert_eq!(hips, "Pelvis");
        let spine = rig.index_of("Spine").unwrap();
        let upleg = rig.index_of("LeftUpLeg").unwrap();
        // Both chains must pass through Pelvis.
        let passes_through = |mut i: usize, target: usize| loop {
            if i == target {
                return true;
            }
            match rig.parent(i) {
                Some(p) => i = p,
                None => return false,
            }
        };
        let pelvis = rig.index_of(hips).unwrap();
        assert!(passes_through(spine, pelvis));
        assert!(passes_through(upleg, pelvis));
    }

    #[test]
    fn validator_would_catch_the_sibling_spine() {
        // Regression guard: with the old hips->Hips mapping the validator must
        // report the orphaned spine. Build that map by hand.
        let rig = &FEMALE;
        let old: Vec<(&str, usize)> = HUMANOID_MAP
            .iter()
            .map(|(v, p)| {
                let p = if *v == "hips" { "Hips" } else { *p };
                (*v, rig.index_of(p).unwrap())
            })
            .collect();
        let name_of = |idx: usize| old.iter().find(|(_, i)| *i == idx).map(|(n, _)| *n);
        let spine = old.iter().find(|(n, _)| *n == "spine").unwrap().1;
        let mut cur = spine;
        let mut found = None;
        while let Some(p) = rig.parent(cur) {
            if let Some(n) = name_of(p) {
                found = Some(n);
                break;
            }
            cur = p;
        }
        assert_eq!(found, None, "old mapping should orphan the spine");
    }

    #[test]
    fn meta_rejects_permissive_defaults() {
        let m = Meta::default();
        assert_eq!(m.avatar_permission, "onlyAuthor");
        assert!(!m.allow_redistribution);
        assert_eq!(m.modification, "prohibited");
    }
}
