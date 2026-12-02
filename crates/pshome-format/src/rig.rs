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
    /// Bone names and parent indices. A slice rather than a fixed array: the
    /// body rigs have 81 bones, the head aux rigs 92 (female) and 93 (male).
    pub bones: &'static [(&'static str, i16)],
    /// `SK08` skeleton id this rig table is valid for.
    ///
    /// Bone count alone is **not** a sufficient guard: `CHARACTERS_V2/MALE/
    /// OPFOR_MERC/MERC_IDLE.SKN` is also 81 bones (`0xD3393773`) and composes
    /// into a plausible 1.864 m human against the male table, with only the
    /// helper and finger joints silently wrong. The id is the discriminator.
    pub avatar_id: u32,
}

/// Standard avatar skeleton ids observed in the retail corpus.
pub const BODY_IDS: &[u32] = &[0x2DA3BC3F, 0x51EC8E29];

/// Head aux-skeleton ids, used by hats, headphones and headdresses.
pub const HEAD_IDS: &[u32] = &[0x8B2A7276, 0xDE082E6B];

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

/// Female head aux rig, from `artsource/TOOLS/HDKMaya/Templates/Female01_Head.ma`.
///
/// 92 joints, rooted at **`Spine3`** — the aux skeleton hangs off the chest, as
/// the avatar ODC's `<auxiliary_skeletons>` describes. Its SKN translations are
/// exactly the template's divided by 100 (Maya centimetres vs SKN metres), and
/// in the same order, so this table applies directly to `0x8B2A7276`.
///
/// Bones 63-76 are accessory controls (`ACCESSORY`, `ACCESSORY_SHIFT_XY`, …),
/// which is what hats and headphones are weighted to.
pub const HEAD_FEMALE_BONES: [(&str, i16); 92] = [
    ("Spine3", -1), ("Neck", 0), ("Neck1", 1),
    ("Head", 2), ("Head_length", 3), ("HeadNull", 4),
    ("Head_Scale", 4), ("NULL", 6), ("FACE_scale_cleaner", 7),
    ("FACE_scale_mod", 8), ("FACE_doublechin_cleaner", 9), ("FACE_doublechin_mod", 10),
    ("FACE_left_cheek_cleaner", 9), ("FACE_left_cheek_shift_compensate", 12), ("FACE_left_cheek_mod", 13),
    ("FACE_right_cheek_cleaner", 9), ("FACE_right_cheek_shift_compensate", 15), ("FACE_right_cheek_mod", 16),
    ("FACE_left_brow_cleaner", 9), ("FACE_left_brow_shift_compensate", 18), ("FACE_left_brow_socket_shift", 19),
    ("FACE_left_brow_mod", 20), ("FACE_right_brow_cleaner", 9), ("FACE_right_brow_shift_compensate", 22),
    ("FACE_right_brow_socket_shift", 23), ("FACE_right_brow_mod", 24), ("FACE_lips_cleaner", 9),
    ("FACE_lips_mod", 26), ("FACE_jowl_cleaner", 9), ("FACE_jowl_mod", 28),
    ("FACE_chin_cleaner", 9), ("FACE_chin_mod", 30), ("FACE_nose_position_cleaner", 9),
    ("FACE_nose_position_mod", 32), ("FACE_nosetip_cleaner", 33), ("FACE_nosetip_mod", 34),
    ("FACE_bridge_cleaner", 33), ("FACE_bridge_mod", 36), ("FACE_noseflare_cleaner", 33),
    ("FACE_noseflare_mod", 38), ("FACE_filler_cleaner", 9), ("FACE_filler_mod", 40),
    ("FACE_mid_brow_cleaner", 9), ("FACE_mid_brow_shift_compensate", 42), ("FACE_mid_brow_mod", 43),
    ("Glasses_compensate", 9), ("FACE_skull_cleaner", 7), ("FACE_skull_scale", 46),
    ("FACE_skull_mod", 47), ("FACE_right_ear_cleaner", 47), ("FACE_right_ear_jug_mod", 49),
    ("FACE_right_ear_mod", 50), ("FACE_left_ear_cleaner", 47), ("FACE_left_ear_jug_mod", 52),
    ("FACE_left_ear_mod", 53), ("FACE_left_eyesocket_cleaner", 7), ("FACE_left_eyesocket_mod", 55),
    ("FACE_left_eyesocket_jnt", 56), ("FACE_left_eye", 56), ("FACE_right_eyesocket_cleaner", 7),
    ("FACE_right_eyesocket_mod", 59), ("FACE_right_eyesocket_jnt", 60), ("FACE_right_eye", 60),
    ("ACCESSORY_cleaner", 7), ("ACCESSORY", 63), ("ACCESSORY_ROTATION_X_cleaner", 64),
    ("ACCESSORY_ROTATION_X", 65), ("ACCESSORY_left_mod_cleaner", 66), ("ACCESSORY_left_mod", 67),
    ("ACCESSORY_right_mod_cleaner", 66), ("ACCESSORY_right_mod", 69), ("ACCESSORY_SHIFT_XY", 65),
    ("ACCESSORY_SCALE_Z", 71), ("ACCESSORY_shift_XYZ_cleaner", 72), ("ACCESSORY_shift_XYZ", 73),
    ("ACCESSORY_bridge_cleaner", 74), ("ACCESSORY_bridge_mod", 75), ("Jaw_cleaner", 6),
    ("MIDLOD_Jaw_Open", 77), ("TEETH_shift", 78), ("jawPivotJ_1", 79),
    ("TONGUE_01", 80), ("TONGUE_02", 81), ("TONGUE_end", 82),
    ("Neck1_length", 2), ("Neck1_bloat", 84), ("Neck_length", 1),
    ("Neck_bloat", 86), ("LeftShoulder", 0), ("LeftArm", 88),
    ("RightShoulder", 0), ("RightArm", 90),
];

/// Male head aux rig, from `Male01_Head.ma`. 93 joints: the female set plus
/// `jawPivotJ_lod2`, which is why the male head skeleton id has 93 bones.
pub const HEAD_MALE_BONES: [(&str, i16); 93] = [
    ("Spine3", -1), ("Neck", 0), ("Neck1", 1),
    ("Head", 2), ("Head_length", 3), ("HeadNull", 4),
    ("Head_Scale", 4), ("NULL", 6), ("FACE_scale_cleaner", 7),
    ("FACE_scale_mod", 8), ("FACE_doublechin_cleaner", 9), ("FACE_doublechin_mod", 10),
    ("FACE_left_cheek_cleaner", 9), ("FACE_left_cheek_shift_compensate", 12), ("FACE_left_cheek_mod", 13),
    ("FACE_right_cheek_cleaner", 9), ("FACE_right_cheek_shift_compensate", 15), ("FACE_right_cheek_mod", 16),
    ("FACE_left_brow_cleaner", 9), ("FACE_left_brow_shift_compensate", 18), ("FACE_left_brow_socket_shift", 19),
    ("FACE_left_brow_mod", 20), ("FACE_right_brow_cleaner", 9), ("FACE_right_brow_shift_compensate", 22),
    ("FACE_right_brow_socket_shift", 23), ("FACE_right_brow_mod", 24), ("FACE_lips_cleaner", 9),
    ("FACE_lips_mod", 26), ("FACE_jowl_cleaner", 9), ("FACE_jowl_mod", 28),
    ("FACE_chin_cleaner", 9), ("FACE_chin_mod", 30), ("FACE_nose_position_cleaner", 9),
    ("FACE_nose_position_mod", 32), ("FACE_nosetip_cleaner", 33), ("FACE_nosetip_mod", 34),
    ("FACE_bridge_cleaner", 33), ("FACE_bridge_mod", 36), ("FACE_noseflare_cleaner", 33),
    ("FACE_noseflare_mod", 38), ("FACE_filler_cleaner", 9), ("FACE_filler_mod", 40),
    ("FACE_mid_brow_cleaner", 9), ("FACE_mid_brow_shift_compensate", 42), ("FACE_mid_brow_mod", 43),
    ("Glasses_compensate", 9), ("FACE_skull_cleaner", 7), ("FACE_skull_scale", 46),
    ("FACE_skull_mod", 47), ("FACE_right_ear_cleaner", 47), ("FACE_right_ear_jug_mod", 49),
    ("FACE_right_ear_mod", 50), ("FACE_left_ear_cleaner", 47), ("FACE_left_ear_jug_mod", 52),
    ("FACE_left_ear_mod", 53), ("FACE_left_eyesocket_cleaner", 7), ("FACE_left_eyesocket_mod", 55),
    ("FACE_left_eyesocket_jnt", 56), ("FACE_left_eye", 56), ("FACE_right_eyesocket_cleaner", 7),
    ("FACE_right_eyesocket_mod", 59), ("FACE_right_eyesocket_jnt", 60), ("FACE_right_eye", 60),
    ("ACCESSORY_cleaner", 7), ("ACCESSORY", 63), ("ACCESSORY_ROTATION_X_cleaner", 64),
    ("ACCESSORY_ROTATION_X", 65), ("ACCESSORY_left_mod_cleaner", 66), ("ACCESSORY_left_mod", 67),
    ("ACCESSORY_right_mod_cleaner", 66), ("ACCESSORY_right_mod", 69), ("ACCESSORY_SHIFT_XY", 65),
    ("ACCESSORY_SCALE_Z", 71), ("ACCESSORY_shift_XYZ_cleaner", 72), ("ACCESSORY_shift_XYZ", 73),
    ("ACCESSORY_bridge_cleaner", 74), ("ACCESSORY_bridge_mod", 75), ("Jaw_cleaner", 6),
    ("MIDLOD_Jaw_Open", 77), ("TEETH_shift", 78), ("jawPivotJ_lod1", 79),
    ("TONGUE_01", 80), ("TONGUE_02", 81), ("TONGUE_end", 82),
    ("jawPivotJ_lod2", 79), ("Neck1_length", 2), ("Neck1_bloat", 85),
    ("Neck_length", 1), ("Neck_bloat", 87), ("LeftShoulder", 0),
    ("LeftArm", 89), ("RightShoulder", 0), ("RightArm", 91),
];

pub const FEMALE: Rig = Rig { gender: Gender::Female, bones: &FEMALE_BONES, avatar_id: 0x2DA3BC3F };
pub const MALE: Rig = Rig { gender: Gender::Male, bones: &MALE_BONES, avatar_id: 0x51EC8E29 };
pub const HEAD_FEMALE: Rig = Rig {
    gender: Gender::Female,
    bones: &HEAD_FEMALE_BONES,
    avatar_id: 0x8B2A7276,
};
pub const HEAD_MALE: Rig = Rig {
    gender: Gender::Male,
    bones: &HEAD_MALE_BONES,
    avatar_id: 0xDE082E6B,
};

impl Rig {
    pub fn for_gender(g: Gender) -> &'static Rig {
        match g {
            Gender::Female => &FEMALE,
            Gender::Male => &MALE,
        }
    }

    /// Resolve the rig for an `SK08` skeleton id, or `None` if unknown.
    pub fn for_avatar_id(id: u32) -> Option<&'static Rig> {
        [&FEMALE, &MALE, &HEAD_FEMALE, &HEAD_MALE]
            .into_iter()
            .find(|r| r.avatar_id == id)
    }

    /// True for the head aux rig, which cannot be merged into the body skin.
    pub fn is_head_rig(&self) -> bool {
        HEAD_IDS.contains(&self.avatar_id)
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

/// Bones the rig has but the VRM humanoid map does not use, kept here as
/// documentation for readers of the rig tables. The authoritative humanoid
/// mapping lives in [`crate::vrm::HUMANOID_MAP`].
///
/// * `Spine1` — the rig has four spine joints (`Spine`..`Spine3`); VRM has
///   `hips`/`spine`/`chest`/`upperChest`, so one is spare.
/// * `Hips` — legs hang off it, but `hips` binds to `Pelvis` because `Spine` is
///   a sibling of `Hips`, not a child.
/// * `Neck` — VRM's `neck` is bound to `Neck1`, the immediate parent of `Head`.
/// * `PelvisRoot`, `HeadNull` — structural.
/// * `*TwistHelper*`, `*Null` — deformation helpers.
pub const UNUSED_BY_VRM: &[&str] = &["Spine1", "Hips", "Neck", "PelvisRoot", "HeadNull"];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_rigs_validate() {
        FEMALE.validate().unwrap();
        MALE.validate().unwrap();
    }

    #[test]
    fn head_rig_is_well_formed() {
        HEAD_FEMALE.validate().unwrap();
        assert_eq!(HEAD_FEMALE.len(), 92);
        assert_eq!(HEAD_FEMALE.bones[0].0, "Spine3", "aux rig roots at the chest");
        assert!(HEAD_FEMALE.is_head_rig());
        assert!(!FEMALE.is_head_rig());
        // Accessory attachment bones must exist: hats and headphones weight to them.
        for b in ["ACCESSORY", "ACCESSORY_SHIFT_XY", "Glasses_compensate"] {
            assert!(HEAD_FEMALE.index_of(b).is_some(), "missing {b}");
        }
        assert_eq!(Rig::for_avatar_id(0x8B2A7276).unwrap().avatar_id, 0x8B2A7276);
    }

    #[test]
    fn male_head_rig_is_well_formed() {
        HEAD_MALE.validate().unwrap();
        assert_eq!(HEAD_MALE.len(), 93);
        assert_eq!(HEAD_MALE.bones[0].0, "Spine3");
        assert!(HEAD_MALE.is_head_rig());
        // The extra joint versus the female set.
        assert!(HEAD_MALE.index_of("jawPivotJ_lod2").is_some());
        assert!(HEAD_FEMALE.index_of("jawPivotJ_lod2").is_none());
        assert_eq!(Rig::for_avatar_id(0xDE082E6B).unwrap().len(), 93);
        // Both head rigs must expose the accessory controls hats weight to.
        for rig in [&HEAD_FEMALE, &HEAD_MALE] {
            assert!(rig.index_of("ACCESSORY").is_some());
        }
    }

    #[test]
    fn unused_bones_exist_in_both_rigs() {
        for rig in [&FEMALE, &MALE] {
            for b in UNUSED_BY_VRM {
                assert!(rig.index_of(b).is_some(), "{:?} missing {b}", rig.gender);
            }
        }
    }
}
