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
//! * `VRMC_vrm.expressions.schema.json` — 18 preset names under `preset`,
//!   arbitrary names under `custom`; a bind is `{node, index, weight}` and the
//!   weight is bounded to `0..=1`
//!
//! We map 52 of 55: the rig has no `leftEye`, `rightEye` or `jaw` bones, and
//! `jawopen` is a morph target rather than a bone.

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

/// The eighteen preset expression names in `VRMC_vrm.expressions.preset`.
pub const PRESET_EXPRESSIONS: &[&str] = &[
    "happy",
    "angry",
    "sad",
    "relaxed",
    "surprised",
    "aa",
    "ih",
    "ou",
    "ee",
    "oh",
    "blink",
    "blinkLeft",
    "blinkRight",
    "lookUp",
    "lookDown",
    "lookLeft",
    "lookRight",
    "neutral",
];

/// One VRM expression and the morph targets that drive it.
///
/// Binds are by name hash rather than target index: the caller knows the head's
/// blend-target hashes, while only the glTF writer knows the target order it
/// emitted. Resolution happens at assembly time.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Expression {
    /// VRM expression name. A preset name is written under `preset`, any other
    /// name under `custom`, which the schema leaves open.
    pub name: String,
    /// `(morph target hash, weight)`: the target weight applied at expression
    /// value 1.
    pub binds: Vec<(u32, f32)>,
}

impl Expression {
    pub fn new(name: impl Into<String>, binds: Vec<(u32, f32)>) -> Self {
        Self { name: name.into(), binds }
    }

    /// The canonical preset spelling, or `None` for a custom expression.
    ///
    /// Normalising means `BlinkLeft` or `blink_left` cannot become a custom
    /// expression that merely shadows the preset.
    pub fn preset_name(&self) -> Option<&'static str> {
        let mut n: String = self
            .name
            .chars()
            .filter(|c| c.is_ascii_alphanumeric())
            .map(|c| c.to_ascii_lowercase())
            .collect();
        const PREFIX: &str = "blendshape";
        if n.starts_with(PREFIX) {
            n.replace_range(..PREFIX.len(), "");
        }
        PRESET_EXPRESSIONS.iter().copied().find(|p| {
            p.chars()
                .filter(|c| c.is_ascii_alphanumeric())
                .map(|c| c.to_ascii_lowercase())
                .eq(n.chars())
        })
    }
}

/// The VRM preset expression a Home morph-target name drives.
///
/// `mdl::blend::name_of` gives the Home names: `jawopen` opens the mouth, so it
/// is `aa`, and `blink_l`/`blink_r` are the two eyelids. A target already named
/// after a VRM preset is accepted too, in any case and with separators or a
/// `blendShape` prefix, so both spellings reach the same preset. Anything else
/// returns `None` and is left to the caller as a custom expression.
pub fn preset_for_target(name: &str) -> Option<&'static str> {
    let mut n: String = name
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_lowercase())
        .collect();
    const PREFIX: &str = "blendshape";
    if n.starts_with(PREFIX) {
        n.replace_range(..PREFIX.len(), "");
    }
    match n.as_str() {
        "jawopen" => Some("aa"),
        "blinkl" => Some("blinkLeft"),
        "blinkr" => Some("blinkRight"),
        _ => PRESET_EXPRESSIONS
            .iter()
            .copied()
            .find(|p| p.eq_ignore_ascii_case(n.as_str())),
    }
}

fn push_bind(groups: &mut Vec<(&'static str, Vec<(u32, f32)>)>, name: &'static str, hash: u32) {
    match groups.iter_mut().find(|(n, _)| *n == name) {
        Some((_, binds)) => binds.push((hash, 1.0)),
        None => groups.push((name, vec![(hash, 1.0)])),
    }
}

/// Expressions for a head's named morph targets, ready to hand to
/// [`crate::gltf::Morphs`].
///
/// Unnamed targets are skipped, because a VRM expression needs a VRM name; a
/// caller that names one itself passes an [`Expression`] instead, which lands in
/// `expressions.custom`. When both eyelids are present, `blink` is emitted as
/// well and binds both: that is the preset an auto-blinker drives.
pub fn head_expressions(targets: &[(u32, &str)]) -> Vec<Expression> {
    let mut preset: Vec<(&'static str, Vec<(u32, f32)>)> = Vec::new();
    // Targets the mesh names but VRM has no preset slot for: `jawleft`, `jawout`,
    // `jawin`, `jawright`. VRM carries those under `expressions.custom`, which is
    // exactly what the schema leaves open, so they are emitted as custom rather
    // than dropped.
    let mut custom: Vec<(String, Vec<(u32, f32)>)> = Vec::new();
    let mut left: Vec<u32> = Vec::new();
    let mut right: Vec<u32> = Vec::new();
    for &(hash, name) in targets {
        let Some(p) = preset_for_target(name) else {
            match custom.iter_mut().find(|(n, _)| n.eq_ignore_ascii_case(name)) {
                Some((_, binds)) => binds.push((hash, 1.0)),
                None => custom.push((name.to_string(), vec![(hash, 1.0)])),
            }
            continue;
        };
        match p {
            "blinkLeft" => left.push(hash),
            "blinkRight" => right.push(hash),
            _ => {}
        }
        push_bind(&mut preset, p, hash);
    }
    if !left.is_empty() && !right.is_empty() && !preset.iter().any(|(n, _)| *n == "blink") {
        preset.push(("blink", left.into_iter().chain(right).map(|h| (h, 1.0)).collect()));
    }
    preset
        .into_iter()
        .map(|(name, binds)| Expression::new(name, binds))
        .chain(custom.into_iter().map(|(n, b)| Expression::new(n, b)))
        .collect()
}

/// The `expressions` member of `VRMC_vrm`, built from `expressions`.
///
/// `node` is the glTF node carrying the mesh, and `index_of` resolves a target
/// hash to its morph-target index in that mesh. Binds that do not resolve — and
/// expressions left with no bind — are dropped. Returns `None` when nothing
/// remains, so a VRM without expressions is left untouched.
pub fn expressions_json(
    expressions: &[Expression],
    node: usize,
    index_of: impl Fn(u32) -> Option<usize>,
) -> Option<String> {
    let mut preset: Vec<(&'static str, Vec<String>)> = Vec::new();
    let mut custom: Vec<(String, Vec<String>)> = Vec::new();
    for e in expressions {
        let binds: Vec<String> = e
            .binds
            .iter()
            .filter_map(|&(hash, weight)| {
                index_of(hash).map(|i| {
                    // The schema bounds a bind's weight to [0, 1]; a larger
                    // value is invalid, not a multi-application.
                    let weight = if weight.is_finite() { weight.clamp(0.0, 1.0) } else { 0.0 };
                    format!(r#"{{"node":{node},"index":{i},"weight":{}}}"#, crate::gltf::fmt(weight))
                })
            })
            .collect();
        if binds.is_empty() {
            continue;
        }
        // Duplicate names merge: several Home targets can drive one VRM
        // expression, and a JSON object cannot repeat a key.
        if let Some(name) = e.preset_name() {
            match preset.iter().position(|(n, _)| *n == name) {
                Some(i) => preset[i].1.extend(binds),
                None => preset.push((name, binds)),
            }
        } else {
            match custom.iter().position(|(n, _)| *n == e.name) {
                Some(i) => custom[i].1.extend(binds),
                None => custom.push((e.name.clone(), binds)),
            }
        }
    }
    if preset.is_empty() && custom.is_empty() {
        return None;
    }
    // Both buckets are JSON objects keyed by expression name; presets carry the
    // canonical spelling, custom names the caller's.
    let preset_entries: Vec<String> = preset
        .iter()
        .map(|(n, b)| format!(r#""{}":{{"morphTargetBinds":[{}]}}"#, escape(n), b.join(",")))
        .collect();
    let custom_entries: Vec<String> = custom
        .iter()
        .map(|(n, b)| format!(r#""{}":{{"morphTargetBinds":[{}]}}"#, escape(n), b.join(",")))
        .collect();
    let mut parts: Vec<String> = Vec::new();
    if !preset_entries.is_empty() {
        parts.push(format!(r#""preset":{{{}}}"#, preset_entries.join(",")));
    }
    if !custom_entries.is_empty() {
        parts.push(format!(r#""custom":{{{}}}"#, custom_entries.join(",")));
    }
    Some(format!("{{{}}}", parts.join(",")))
}

/// Byte span of a top-level member in a JSON object body (the text between the
/// braces), from its key through the end of its value.
///
/// A byte scan is used instead of a `serde_json` round-trip because `Map` is
/// sorted by default, which would reorder `specVersion`/`meta`/`humanoid` and
/// rewrite the extension beyond what this merge is meant to touch.
fn member_span(body: &str, key: &str) -> Option<(usize, usize)> {
    let b = body.as_bytes();
    let mut i = 0usize;
    while i < b.len() {
        // At the top level a value can only follow a key, so anything but a
        // string here is whitespace or a comma.
        if b[i] != b'"' {
            i += 1;
            continue;
        }
        let start = i;
        let (mut j, mut esc, mut escaped) = (i + 1, false, false);
        while j < b.len() {
            match b[j] {
                _ if esc => {
                    esc = false;
                    escaped = true;
                }
                b'\\' => esc = true,
                b'"' => break,
                _ => {}
            }
            j += 1;
        }
        if j >= b.len() {
            return None;
        }
        let mut k = j + 1;
        while k < b.len() && b[k].is_ascii_whitespace() {
            k += 1;
        }
        if k >= b.len() {
            return None;
        }
        // A string that is not followed by `:` is a value, not a key: skip it
        // and keep scanning, or `{"name":"expressions"}` would abort the scan.
        if b[k] != b':' {
            i = k;
            continue;
        }
        // Only an unescaped key can equal a plain name; the rest need decoding,
        // which no VRMC_vrm member name requires.
        let is_target = !escaped && &body[start + 1..j] == key;
        k += 1;
        // Run to the end of the value: the next top-level comma, or the end of
        // the object body. Braces and brackets nest; strings are skipped.
        let (mut nested, mut in_str, mut esc) = (0isize, false, false);
        while k < b.len() {
            let c = b[k];
            if in_str {
                match c {
                    _ if esc => esc = false,
                    b'\\' => esc = true,
                    b'"' => in_str = false,
                    _ => {}
                }
            } else {
                match c {
                    b'"' => in_str = true,
                    b'{' | b'[' => nested += 1,
                    b'}' | b']' => {
                        if nested == 0 {
                            break;
                        }
                        nested -= 1;
                    }
                    b',' if nested == 0 => break,
                    _ => {}
                }
            }
            k += 1;
        }
        if is_target {
            return Some((start, k));
        }
        i = k;
    }
    None
}

/// Insert the `expressions` object into a serialised `VRMC_vrm` extension,
/// replacing any member already there.
///
/// The extension is serialised before the glTF writer knows the mesh node
/// index, so the bindings are merged afterwards, and a caller may already have
/// added a provisional block. Replacing rather than appending keeps the JSON
/// free of duplicate keys. A value that is not a JSON object is returned
/// unchanged rather than corrupted.
pub fn add_expressions(vrm: &str, expressions: &str) -> String {
    let Ok(serde_json::Value::Object(_)) = serde_json::from_str::<serde_json::Value>(vrm) else {
        return vrm.to_string();
    };
    if serde_json::from_str::<serde_json::Value>(expressions).is_err() {
        return vrm.to_string();
    }
    let trimmed = vrm.trim();
    let Some(body) = trimmed.strip_prefix('{').and_then(|s| s.strip_suffix('}')) else {
        return vrm.to_string();
    };
    let body = match member_span(body, "expressions") {
        Some((start, end)) => {
            // Take exactly one separating comma with the member, preferring the
            // one before it; a lone member has neither.
            let bytes = body.as_bytes();
            let mut from = start;
            let mut to = end;
            let mut p = start;
            while p > 0 && bytes[p - 1].is_ascii_whitespace() {
                p -= 1;
            }
            if p > 0 && bytes[p - 1] == b',' {
                from = p - 1;
            } else {
                let mut q = end;
                while q < bytes.len() && bytes[q].is_ascii_whitespace() {
                    q += 1;
                }
                if q < bytes.len() && bytes[q] == b',' {
                    to = q + 1;
                }
            }
            format!("{}{}", &body[..from], &body[to..])
        }
        None => body.to_string(),
    };
    let comma = if body.trim().is_empty() { "" } else { "," };
    format!(r#"{{{body}{comma}"expressions":{expressions}}}"#)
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

    #[test]
    fn home_target_names_map_to_vrm_presets() {
        assert_eq!(preset_for_target("jawopen"), Some("aa"));
        assert_eq!(preset_for_target("blink_l"), Some("blinkLeft"));
        assert_eq!(preset_for_target("blink_r"), Some("blinkRight"));
        assert_eq!(preset_for_target("blink"), Some("blink"));
        // A name already spelled the VRM way, with any case or separators.
        assert_eq!(preset_for_target("blendShape.blinkLeft"), Some("blinkLeft"));
        assert_eq!(preset_for_target("BlendShape_AA"), Some("aa"));
        assert_eq!(preset_for_target("happy"), Some("happy"));
        assert_eq!(preset_for_target("lipsdepth_l"), None);
    }

    #[test]
    fn head_expressions_add_a_combined_blink_only_when_both_eyes_exist() {
        let l = crate::object::name_hash("blink_l");
        let r = crate::object::name_hash("blink_r");
        let jaw = crate::object::name_hash("jawopen");
        let e = head_expressions(&[(l, "blink_l"), (r, "blink_r"), (jaw, "jawopen")]);
        let names: Vec<&str> = e.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["blinkLeft", "blinkRight", "aa", "blink"]);
        let blink = e.iter().find(|e| e.name == "blink").unwrap();
        assert_eq!(blink.binds, vec![(l, 1.0), (r, 1.0)]);

        let only_left = head_expressions(&[(l, "blink_l")]);
        assert_eq!(only_left.len(), 1);
        assert_eq!(only_left[0].name, "blinkLeft");
    }

    #[test]
    fn custom_expressions_are_kept_apart_from_the_presets() {
        let lips = crate::object::name_hash("lipsdepth_l");
        let jaw = crate::object::name_hash("jawopen");
        // A preset and a caller-named custom expression resolve side by side.
        let e = vec![
            Expression::new("aa", vec![(jaw, 1.0)]),
            Expression::new("lipsdepth_l", vec![(lips, 1.0)]),
        ];
        let j = expressions_json(&e, 0, |h| {
            if h == jaw {
                Some(0)
            } else if h == lips {
                Some(1)
            } else {
                None
            }
        })
        .unwrap();
        assert!(j.contains(r#""preset":{"aa":{"morphTargetBinds":[{"node":0,"index":0,"weight":1}]}}"#), "{j}");
        assert!(j.contains(r#""custom":{"lipsdepth_l":{"morphTargetBinds":[{"node":0,"index":1,"weight":1}]}}"#), "{j}");
    }

    #[test]
    fn expressions_json_splits_preset_from_custom_and_drops_unresolved_binds() {
        let e = vec![
            Expression::new("aa", vec![(5, 1.0), (6, 1.0)]),
            Expression::new("mouthCorner", vec![(7, 0.5)]),
            Expression::new("gone", vec![(8, 1.0)]),
        ];
        let j = expressions_json(&e, 3, |h| match h {
            5 | 7 => Some(0),
            6 => Some(1),
            _ => None,
        })
        .unwrap();
        assert!(j.contains(r#""preset":{"aa":{"morphTargetBinds":[{"node":3,"index":0,"weight":1},{"node":3,"index":1,"weight":1}]}}"#), "{j}");
        assert!(j.contains(r#""custom":{"mouthCorner":{"morphTargetBinds":[{"node":3,"index":0,"weight":0.5}]}}"#), "{j}");
        assert!(!j.contains("gone"), "{j}");
        assert!(expressions_json(&e, 3, |_| None).is_none());
    }

    #[test]
    fn add_expressions_keeps_the_rest_of_the_extension() {
        let base = extension_json(&FEMALE, &Meta::default());
        let merged = add_expressions(&base, r#"{"preset":{}}"#);
        let v: serde_json::Value = serde_json::from_str(&merged).unwrap();
        assert_eq!(v["specVersion"], "1.0");
        assert_eq!(v["expressions"]["preset"], serde_json::json!({}));
        // Key order of the untouched members is preserved, not resorted.
        assert!(merged.starts_with(r#"{"specVersion":"1.0","meta":{"#), "{merged}");
        // A non-JSON value is passed through rather than mangled.
        assert_eq!(add_expressions("not json", "{}"), "not json");
    }

    #[test]
    fn add_expressions_replaces_a_member_instead_of_duplicating_it() {
        // A provisional block is what the exporter passes before it knows the
        // mesh node; the writer's later merge must not leave two keys.
        for base in [
            r#"{"a":1,"expressions":{"preset":{}},"b":2}"#,
            r#"{"expressions":{"preset":{}},"b":2}"#,
            r#"{"a":1,"expressions":{"preset":{}}}"#,
        ] {
            let merged = add_expressions(base, r#"{"preset":{"aa":{"morphTargetBinds":[]}}}"#);
            let v: serde_json::Value = serde_json::from_str(&merged).unwrap();
            assert_eq!(v["expressions"]["preset"]["aa"]["morphTargetBinds"], serde_json::json!([]));
            assert_eq!(merged.matches(r#""expressions""#).count(), 1, "{merged}");
            assert!(v.get("a").is_none() || v["a"] == 1, "{merged}");
            assert!(v.get("b").is_none() || v["b"] == 2, "{merged}");
        }
    }

    #[test]
    fn add_expressions_rejects_non_object_input() {
        assert_eq!(add_expressions("[1,2]", "{}"), "[1,2]");
        assert_eq!(add_expressions(r#"{"a":1}"#, "not json"), r#"{"a":1}"#);
    }

    #[test]
    fn a_string_value_named_like_the_member_does_not_confuse_the_scan() {
        // `meta.name` could legitimately be "expressions"; that must not be
        // mistaken for the member to replace.
        let base = r#"{"meta":{"name":"expressions"},"humanoid":{"humanBones":{}}}"#;
        let merged = add_expressions(base, r#"{"preset":{}}"#);
        let v: serde_json::Value = serde_json::from_str(&merged).unwrap();
        assert_eq!(v["meta"]["name"], "expressions");
        assert_eq!(v["humanoid"]["humanBones"], serde_json::json!({}));
        assert_eq!(v["expressions"]["preset"], serde_json::json!({}));
        assert_eq!(merged.matches(r#""expressions":{"#).count(), 1, "{merged}");
    }
}
