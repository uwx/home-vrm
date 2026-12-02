//! Canonical avatar skeletons shipped with the binary.
//!
//! Every clothing item in the catalogue is authored against one of these four
//! bind poses, so a build needs no skeleton file from the user. The depot cannot
//! supply them: its `OBJECTS/` tree is metadata, and item archives mostly ship
//! meshes and textures without a `.SKN` (bodysuit bundles are the exception).
//!
//! Provenance: the rig objects `00000000-00000000-00000010-00000000` (male) and
//! `…-00000001` (female), `SKELETON_V2/{MALE01,FEMALE01}_SKELETON.SKN` for the
//! bodies and `{MALE01,FEMALE01}_FACE_SKELETON.SKN` for the head aux rigs. Every
//! variant of those objects in the depot carries byte-identical copies. They are
//! rig definitions the whole catalogue references, not level or character art.
//!
//! They must be these, not a skeleton lifted from a clothing bundle. A suit's own
//! `.SKN` has the same id and bone lengths but is a *posed* variant: the male
//! `MALE01_FULLBODYSUIT_DISCOBOT1.SKN` has a 72 degree elbow and a twisted hand
//! that the plain male mesh does not (12 bones differ), and the female suit's head
//! rig lacks the root pitch the real one has. Early versions embedded those, which
//! bent the male arm out of its mesh and left the female head 3 cm off.
//!
//! Each is a raw `SK08` skeleton, parsed by [`crate::skn`] exactly like a file
//! from disk, so the embedded path cannot drift from the file path.

use crate::rig::Gender;

pub const BODY_FEMALE: &[u8] = include_bytes!("../data/body_female.skn");
pub const BODY_MALE: &[u8] = include_bytes!("../data/body_male.skn");
pub const HEAD_FEMALE: &[u8] = include_bytes!("../data/head_female.skn");
pub const HEAD_MALE: &[u8] = include_bytes!("../data/head_male.skn");

/// One embedded skeleton and the id it must decode to.
pub struct Builtin {
    pub id: u32,
    pub body: bool,
    pub gender: Gender,
    pub bytes: &'static [u8],
}

pub const ALL: [Builtin; 4] = [
    Builtin { id: 0x2DA3_BC3F, body: true, gender: Gender::Female, bytes: BODY_FEMALE },
    Builtin { id: 0x51EC_8E29, body: true, gender: Gender::Male, bytes: BODY_MALE },
    Builtin { id: 0x8B2A_7276, body: false, gender: Gender::Female, bytes: HEAD_FEMALE },
    Builtin { id: 0xDE08_2E6B, body: false, gender: Gender::Male, bytes: HEAD_MALE },
];

/// Look up an embedded skeleton by the id in its header.
pub fn by_id(id: u32) -> Option<&'static Builtin> {
    ALL.iter().find(|b| b.id == id)
}

/// The body skeleton for a gender.
pub fn body(gender: Gender) -> &'static [u8] {
    match gender {
        Gender::Female => BODY_FEMALE,
        Gender::Male => BODY_MALE,
    }
}

/// The head aux skeleton for a gender.
pub fn head(gender: Gender) -> &'static [u8] {
    match gender {
        Gender::Female => HEAD_FEMALE,
        Gender::Male => HEAD_MALE,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{rig::Rig, skn};

    #[test]
    fn every_embedded_skeleton_decodes_to_its_declared_id() {
        for b in &ALL {
            let id = skn::header_id(b.bytes).expect("header id");
            assert_eq!(id, b.id, "declared id does not match the header");
        }
    }

    #[test]
    fn every_embedded_skeleton_matches_a_rig() {
        for b in &ALL {
            let rig = Rig::for_avatar_id(b.id).expect("rig for embedded skeleton");
            assert_eq!(rig.gender, b.gender);
            assert_eq!(rig.is_head_rig(), !b.body);
            let sk = skn::parse_with_rig(b.bytes, rig).expect("parse");
            assert_eq!(sk.bones.len(), rig.len());
        }
    }

    #[test]
    fn body_lookup_matches_id_lookup() {
        assert_eq!(body(Gender::Female), BODY_FEMALE);
        assert_eq!(body(Gender::Male), BODY_MALE);
        assert_eq!(head(Gender::Female), HEAD_FEMALE);
        assert_eq!(head(Gender::Male), HEAD_MALE);
        assert_eq!(by_id(0x2DA3_BC3F).unwrap().bytes, BODY_FEMALE);
        assert!(by_id(0xDEAD_BEEF).is_none());
    }
}
