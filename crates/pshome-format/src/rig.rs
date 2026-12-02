//! The PlayStation Home avatar deform skeleton.
//!
//! Names and parent links are taken verbatim from the HomeHDK art sources:
//!
//! * `artsource/TOOLS/HDKMaya/Templates/FEMALE01_WEIGHTING_TEMPLATE.ma`
//! * `artsource/TOOLS/HDKMaya/Templates/MALE01_WEIGHTING_TEMPLATE.ma`
//!
//! Both declare exactly 81 joints. The *order differs between genders*, so the
//! tables are not interchangeable: female walks `LeftUpLeg, LeftLeg, LeftFoot…`
//! while male interleaves `LeftUpLeg_Helper1, RightUpLeg_Helper1, …` first and
//! orders the fingers Index/Middle/Ring/Pinky/Thumb instead of Thumb-first.
//!
//! Bone order in an `SK08` file matches the template for that gender; this was
//! verified geometrically rather than assumed. Composing the bind pose along
//! these parents yields a human in metres:
//!
//! | rig    | height | span  | hips y | hand x |
//! |--------|--------|-------|--------|--------|
//! | female | 1.788  | 1.126 | 0.912  | ±0.465 |
//! | male   | 1.865  | 1.243 | 1.005  | ±0.502 |
//!
//! **The bind pose is an A-pose, not a T-pose.** Shoulders sit at y≈1.48 and
//! hands at y≈1.02, so the arms hang ~56° below horizontal. VRM expects a
//! T-pose, so export needs an arm-rotation step; do not assume the bind pose is
//! directly usable as a VRM rest pose.
//!
//! See `pose` for the composition that produces those numbers.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gender {
    Female,
    Male,
}

#[derive(Clone, Copy, Debug)]
pub struct RigBone {
    pub name: &'static str,
    /// Index of the parent, or `-1` for the root.
    pub parent: i16,
}

#[derive(Clone, Copy, Debug)]
pub struct Rig {
    pub gender: Gender,
    pub bones: &'static [(&'static str, i16); 81],
    /// `SK08` skeleton id this rig table is valid for.
    ///
    /// Bone count alone is **not** a sufficient guard: `CHARACTERS_V2/MALE/
    /// OPFOR_MERC/MERC_IDLE.SKN` is also 81 bones (`0xD3393773`) and composes
    /// into a plausible 1.864 m human against the male table, with only the
    /// helper and finger joints silently wrong. The id is the discriminator.
    pub avatar_id: u32,
}

/// Standard avatar skeleton ids observed in the retail corpus.
pub const AVATAR_IDS: &[u32] = &[0x2DA3BC3F, 0x51EC8E29];

pub const FEMALE_BONES: [(&str, i16); 81] = [
    ("PelvisRoot", -1), ("Pelvis", 0), ("Hips", 1),
    ("LeftUpLeg", 2), ("LeftLeg", 3), ("LeftFoot", 4),
    ("LeftToes", 5), ("LeftToesNull", 6), ("LeftUpLegTwistHelper2", 2),
    ("LeftUpLegTwistHelper1", 2), ("RightUpLeg", 2), ("RightLeg", 10),
    ("RightFoot", 11), ("RightToes", 12), ("RightToesNull", 13),
    ("RightUpLegTwistHelper2", 2), ("RightUpLegTwistHelper1", 2), ("Spine", 1),
    ("Spine1", 17), ("Spine2", 18), ("Spine3", 19),
    ("Neck", 20), ("Neck1", 21), ("Head", 22),
    ("HeadNull", 23), ("LeftShoulder", 20), ("LeftArm", 25),
    ("LeftForeArm", 26), ("LeftHand", 27), ("LeftThumb1", 28),
    ("LeftThumb2", 29), ("LeftThumb3", 30), ("LeftThumbNull", 31),
    ("LeftIndex1", 28), ("LeftIndex2", 33), ("LeftIndex3", 34),
    ("LeftIndexNull", 35), ("LeftMiddle1", 28), ("LeftMiddle2", 37),
    ("LeftMiddle3", 38), ("LeftMiddleNull", 39), ("LeftRing1", 28),
    ("LeftRing2", 41), ("LeftRing3", 42), ("LeftRingNull", 43),
    ("LeftPinky1", 28), ("LeftPinky2", 45), ("LeftPinky3", 46),
    ("LeftPinkyNull", 47), ("LeftForeArmTwistHelper1", 27), ("LeftForeArmTwistHelper2", 49),
    ("LeftArmTwistHelper1", 25), ("LeftArmTwistHelper2", 25), ("RightShoulder", 20),
    ("RightArm", 53), ("RightForeArm", 54), ("RightHand", 55),
    ("RightThumb1", 56), ("RightThumb2", 57), ("RightThumb3", 58),
    ("RightThumbNull", 59), ("RightIndex1", 56), ("RightIndex2", 61),
    ("RightIndex3", 62), ("RightIndexNull", 63), ("RightMiddle1", 56),
    ("RightMiddle2", 65), ("RightMiddle3", 66), ("RightMiddleNull", 67),
    ("RightRing1", 56), ("RightRing2", 69), ("RightRing3", 70),
    ("RightRingNull", 71), ("RightPinky1", 56), ("RightPinky2", 73),
    ("RightPinky3", 74), ("RightPinkyNull", 75), ("RightForeArmTwistHelper1", 55),
    ("RightForeArmTwistHelper2", 77), ("RightArmTwistHelper1", 53), ("RightArmTwistHelper2", 53),
];

pub const MALE_BONES: [(&str, i16); 81] = [
    ("PelvisRoot", -1), ("Pelvis", 0), ("Hips", 1),
    ("LeftUpLeg_Helper1", 2), ("RightUpLeg_Helper1", 2), ("LeftUpLeg_Helper2", 2),
    ("RightUpLeg_Helper2", 2), ("LeftUpLeg", 2), ("LeftLeg", 7),
    ("LeftFoot", 8), ("LeftToes", 9), ("LeftToesNull", 10),
    ("RightUpLeg", 2), ("RightLeg", 12), ("RightFoot", 13),
    ("RightToes", 14), ("RightToesNull", 15), ("Spine", 1),
    ("Spine1", 17), ("Spine2", 18), ("Spine3", 19),
    ("Neck", 20), ("Neck1", 21), ("Head", 22),
    ("HeadNull", 23), ("LeftShoulder", 20), ("LeftArm", 25),
    ("LeftForeArm", 26), ("LeftHand", 27), ("LeftIndex1", 28),
    ("LeftIndex2", 29), ("LeftIndex3", 30), ("LeftIndexNull", 31),
    ("LeftMiddle1", 28), ("LeftMiddle2", 33), ("LeftMiddle3", 34),
    ("LeftMiddleNull", 35), ("LeftRing1", 28), ("LeftRing2", 37),
    ("LeftRing3", 38), ("LeftRingNull", 39), ("LeftPinky1", 28),
    ("LeftPinky2", 41), ("LeftPinky3", 42), ("LeftPinkyNull", 43),
    ("LeftThumb1", 28), ("LeftThumb2", 45), ("LeftThumb3", 46),
    ("LeftThumbNull", 47), ("LeftForeArm_Helper1", 27), ("LeftForeArm_Helper2", 49),
    ("LeftArm_Helper2", 25), ("LeftArm_Helper1", 25), ("RightShoulder", 20),
    ("RightArm", 53), ("RightForeArm", 54), ("RightHand", 55),
    ("RightIndex1", 56), ("RightIndex2", 57), ("RightIndex3", 58),
    ("RightIndexNull", 59), ("RightMiddle1", 56), ("RightMiddle2", 61),
    ("RightMiddle3", 62), ("RightMiddleNull", 63), ("RightRing1", 56),
    ("RightRing2", 65), ("RightRing3", 66), ("RightRingNull", 67),
    ("RightPinky1", 56), ("RightPinky2", 69), ("RightPinky3", 70),
    ("RightPinkyNull", 71), ("RightThumb1", 56), ("RightThumb2", 73),
    ("RightThumb3", 74), ("RightThumbNull", 75), ("RightForeArm_Helper1", 55),
    ("RightForeArm_Helper2", 77), ("RightArm_Helper2", 53), ("RightArm_Helper1", 53),
];

pub const FEMALE: Rig = Rig { gender: Gender::Female, bones: &FEMALE_BONES, avatar_id: 0x2DA3BC3F };
pub const MALE: Rig = Rig { gender: Gender::Male, bones: &MALE_BONES, avatar_id: 0x51EC8E29 };

impl Rig {
    pub fn for_gender(g: Gender) -> &'static Rig {
        match g {
            Gender::Female => &FEMALE,
            Gender::Male => &MALE,
        }
    }

    /// Resolve the rig for an `SK08` skeleton id, or `None` if it is not a
    /// standard avatar skeleton.
    pub fn for_avatar_id(id: u32) -> Option<&'static Rig> {
        [&FEMALE, &MALE].into_iter().find(|r| r.avatar_id == id)
    }

    pub fn len(&self) -> usize {
        self.bones.len()
    }

    pub fn is_empty(&self) -> bool {
        self.bones.is_empty()
    }

    pub fn name(&self, i: usize) -> &'static str {
        self.bones[i].0
    }

    pub fn parent(&self, i: usize) -> Option<usize> {
        let p = self.bones[i].1;
        if p < 0 { None } else { Some(p as usize) }
    }

    pub fn index_of(&self, name: &str) -> Option<usize> {
        self.bones.iter().position(|(n, _)| *n == name)
    }

    /// Every bone must appear after its parent, and there must be exactly one root.
    pub fn validate(&self) -> Result<(), String> {
        let mut roots = 0;
        for (i, (name, parent)) in self.bones.iter().enumerate() {
            if *parent < 0 {
                roots += 1;
                if i != 0 {
                    return Err(format!("root {name} at index {i}, expected index 0"));
                }
            } else if *parent as usize >= i {
                return Err(format!("{name} at {i} has parent {parent} >= its own index"));
            }
        }
        if roots != 1 {
            return Err(format!("expected exactly 1 root, found {roots}"));
        }
        Ok(())
    }

    pub fn bones(&self) -> impl Iterator<Item = RigBone> + '_ {
        self.bones.iter().map(|(name, parent)| RigBone { name, parent: *parent })
    }
}

/// VRM 1.0 humanoid bone -> PS Home bone.
///
/// Restricted to bones whose VRM names are unambiguous. Finger joints are
/// deliberately omitted: the exact `VRMC_vrm` 1.0 finger identifiers
/// (`*Proximal` / `*Intermediate` / `*Distal` / `*Metacarpal`) must be confirmed
/// against the spec before being written into an export, and a wrong string
/// produces a silently unposed avatar.
pub const VRM_HUMANOID: &[(&str, &str)] = &[
    ("hips", "Hips"),
    ("spine", "Spine"),
    ("chest", "Spine2"),
    ("upperChest", "Spine3"),
    ("neck", "Neck1"),
    ("head", "Head"),
    ("leftShoulder", "LeftShoulder"),
    ("leftUpperArm", "LeftArm"),
    ("leftLowerArm", "LeftForeArm"),
    ("leftHand", "LeftHand"),
    ("rightShoulder", "RightShoulder"),
    ("rightUpperArm", "RightArm"),
    ("rightLowerArm", "RightForeArm"),
    ("rightHand", "RightHand"),
    ("leftUpperLeg", "LeftUpLeg"),
    ("leftLowerLeg", "LeftLeg"),
    ("leftFoot", "LeftFoot"),
    ("leftToes", "LeftToes"),
    ("rightUpperLeg", "RightUpLeg"),
    ("rightLowerLeg", "RightLeg"),
    ("rightFoot", "RightFoot"),
    ("rightToes", "RightToes"),
];

/// Bones present in the rig but intentionally not part of the VRM humanoid map:
/// `Spine1` (the rig has four spine joints, VRM three) and `Neck` (VRM's `neck`
/// is bound to `Neck1`, the immediate parent of `Head`).
pub const UNMAPPED_BY_DESIGN: &[&str] = &["Spine1", "Neck", "Pelvis", "PelvisRoot", "HeadNull"];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_rigs_validate() {
        FEMALE.validate().unwrap();
        MALE.validate().unwrap();
    }

    #[test]
    fn every_humanoid_bone_exists_in_both_rigs() {
        for rig in [&FEMALE, &MALE] {
            for (vrm, ph) in VRM_HUMANOID {
                assert!(rig.index_of(ph).is_some(), "{:?} rig missing {ph} for {vrm}", rig.gender);
            }
        }
    }

    #[test]
    fn humanoid_map_is_consistent_across_genders() {
        for (vrm, ph) in VRM_HUMANOID {
            let f = FEMALE.index_of(ph).unwrap();
            let m = MALE.index_of(ph).unwrap();
            let fp = FEMALE.parent(f).map(|i| FEMALE.name(i));
            let mp = MALE.parent(m).map(|i| MALE.name(i));
            assert_eq!(fp, mp, "{vrm} ({ph}) has a different parent across genders");
        }
    }

    #[test]
    fn vrm_names_are_unique() {
        let mut seen = std::collections::HashSet::new();
        for (vrm, _) in VRM_HUMANOID {
            assert!(seen.insert(*vrm), "duplicate VRM bone {vrm}");
        }
    }
}
