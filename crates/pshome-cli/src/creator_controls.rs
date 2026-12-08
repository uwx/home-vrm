//! Creator control indices and expression arguments, recovered from the ELF.
//!
//! The settings constructor at 0x135308 supplies the rig handle and component;
//! matching those against each expression set yields the argument indices below.
//! Multiple arguments can alias the same handle/component and must all be set.

pub(crate) type Control = (usize, &'static str, &'static [usize], &'static [usize]);

pub(crate) const CONTROLS: &[Control] = &[
    (1, "RaceWhite", &[24], &[33]),
    (2, "RaceEastAsian", &[26], &[26]),
    (3, "RaceAsian", &[27], &[35]),
    (4, "RaceBlack", &[25], &[34]),
    (5, "RaceMiddleEastern", &[29], &[37]),
    (6, "RaceLatinoHispanic", &[28], &[36]),
    (7, "RaceNativeAmerican", &[30], &[38]),
    (8, "RaceNativeAustralian", &[31], &[39]),
    (11, "HeadWidth", &[80], &[86]),
    (12, "HeadHeight", &[79], &[85]),
    (13, "CraniumWidth", &[77], &[83]),
    (14, "CraniumScale", &[78], &[84]),
    (15, "BrowWidth", &[226], &[232]),
    (16, "BrowHeight", &[225], &[231]),
    (17, "BrowAngle", &[227], &[233]),
    (18, "BrowSet", &[228], &[234]),
    (19, "FaceDepth", &[129], &[135]),
    (20, "FaceScale", &[128], &[134]),
    (21, "EyesDistanceApart", &[144], &[150]),
    (22, "EyesHeight", &[143], &[149]),
    (23, "EyesAngle", &[146], &[152]),
    (24, "EyesScale", &[145], &[151]),
    (25, "CheeksWidth", &[213], &[219]),
    (26, "CheeksHeight", &[212], &[218]),
    (27, "EarsAngle", &[182], &[188]),
    (28, "EarsScale", &[181], &[187]),
    (29, "NoseWidth", &[98], &[104]),
    (30, "NoseHeight", &[95], &[101]),
    (31, "NoseAngle", &[96], &[102]),
    (32, "NoseLength", &[97], &[103]),
    (33, "JowlWidth", &[125], &[131]),
    (34, "JowlHeight", &[124], &[130]),
    (35, "LipsWidth", &[118], &[124]),
    (36, "LipsHeight", &[117], &[123]),
    (37, "LipsDepth", &[11], &[17]),
    (38, "LipsFullness", &[12], &[18]),
    (39, "ChinWidth", &[206], &[212]),
    (40, "ChinHeight", &[205], &[211]),
    (41, "ChinAngle", &[204], &[210]),
    (42, "ChinDoubleChin", &[203], &[209]),
    (43, "NeckThickness", &[104], &[110]),
    (44, "NeckLength", &[105], &[111]),
    (45, "CraniumAsymmetryX", &[74], &[80]),
    (46, "CraniumAsymmetryY", &[73], &[79]),
    (47, "FaceAsymmetryX", &[302], &[304]),
    (48, "FaceAsymmetryY", &[303], &[305]),
    (49, "EyesAsymmetryX", &[139], &[145]),
    (50, "EyesAsymmetryY", &[140], &[146]),
    (51, "EarsAsymmetryX", &[175], &[181]),
    (52, "EarsAsymmetryY", &[176], &[182]),
    (53, "LipsAsymmetryX", &[114], &[120]),
    (54, "LipsAsymmetryY", &[113], &[119]),
    (55, "ChinAsymmetryX", &[199], &[205]),
    (56, "ChinAsymmetryY", &[200], &[206]),
    (57, "NoseBrokenX", &[90], &[96]),
    (58, "NoseBrokenY", &[91], &[97]),
    (72, "ForeheadSlope", &[82], &[88]),
    (73, "HeadDepth", &[81], &[87]),
    (74, "FaceWidth", &[130], &[136]),
    (75, "ForeheadWidth", &[131], &[137]),
    (76, "EyeDroop", &[148], &[154]),
    (77, "EyeOverhang", &[147], &[153]),
    (78, "EarHeight", &[184], &[190]),
    (79, "EarDepth", &[183], &[189]),
    (80, "CheekFullness", &[215], &[221]),
    (81, "CheekShape", &[214], &[220]),
    (106, "RaceNewAsian", &[32], &[40, 41]),
];

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{BTreeMap, BTreeSet};

    /// Controls must be unique, and every one of them must name at least one
    /// argument for each body, or the picker builds a slider that cannot move.
    #[test]
    fn every_control_has_arguments_for_both_bodies() {
        let mut seen = BTreeSet::new();
        for (id, name, male, female) in CONTROLS {
            assert!(seen.insert(*id), "control {id} ({name}) listed twice");
            assert!(!male.is_empty(), "{name} has no male argument");
            assert!(!female.is_empty(), "{name} has no female argument");
        }
    }

    /// The two bodies number their arguments independently: what is 80 on the
    /// female table is CraniumAsymmetryX, but on the male it is HeadWidth. A
    /// preset exported for one body and rebuilt with the other's indices would
    /// move a different control, so the tables must never be shared by position.
    #[test]
    fn argument_numbers_differ_between_bodies() {
        let mut by_female: BTreeMap<usize, &str> = BTreeMap::new();
        let mut differ = 0;
        for (_, name, male, female) in CONTROLS {
            for a in female.iter() {
                by_female.entry(*a).or_insert(*name);
            }
            for a in male.iter() {
                if let Some(other) = by_female.get(a) {
                    if *other != *name {
                        differ += 1;
                    }
                }
            }
        }
        assert!(
            differ > 0,
            "the bodies appear to share argument numbering; if that ever becomes \
             true the per-body tables are redundant"
        );
    }
}
