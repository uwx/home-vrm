//! Shared textures that item archives reference but do not contain.
//!
//! Avatar models name their skin and eye textures by game-install path
//! (`characters_v2/female/female01/shared textures/female01_skin_head_white_c.dds`,
//! `generic_shared_textures/characters/male01_skin_body_white_c.dds`), and those
//! files live on the disc, not in the item's own archive. The head object marks
//! the colour maps `generated` because the game overrides them with the player's
//! face settings at runtime — but the MDL material still names the default
//! textures, which is exactly the default face. The body skin atlas is the same
//! story: a hands item such as a glove carries the glove's own texture but leaves
//! its bare-arm part pointing at the shared skin.
//!
//! Each file is available from some depot object that happens to bundle it. These
//! are the smallest such objects, found by scanning the corpus for an exact
//! basename and keeping the smallest archive in the depot's index.
//!
//! The table is data, not logic: it only needs to be right, and the
//! `every_default_head_texture_is_provided` test guards that it stays complete.

/// One depot archive and the texture basenames (lower case) it is known to hold.
pub struct Source {
    /// Archive name without the `.zip`, e.g. `8E83…_T032`.
    pub archive: &'static str,
    pub provides: &'static [&'static str],
}

pub const SOURCES: &[Source] = &[
    Source {
        archive: "8E83F8DB-D33F449A-B984FB40-45B58F4F_T032",
        provides: &[
            "male01_skin_head_white_c.dds",
            "male01_skin_head_n.dds",
            "male01_skin_head_white_s.dds",
        ],
    },
    Source {
        archive: "B25524E9-5B544535-921C756F-3BCFEF2A_T031",
        provides: &[
            "female01_skin_head_white_c.dds",
            "female01_skin_head_n.dds",
            "female01_skin_head_white_s.dds",
        ],
    },
    Source {
        archive: "3D2CCA12-78AF4A6C-82133897-C33AD1CC_T032",
        provides: &["generic01_eye_browndark_c.dds"],
    },
    // The body skin atlas, for any hands/torso/legs item that is not itself a
    // bare-skin item. Both archives are small bare-feet items.
    Source {
        archive: "00000000-00000000-00000000-00050038_T000",
        provides: &[
            "male01_skin_body_white_c.dds",
            "male01_skin_body_white_s.dds",
            "male01_skin_body_n.dds",
        ],
    },
    Source {
        archive: "00000000-00000000-00000000-01050048_T000",
        provides: &[
            "female01_skin_body_white_c.dds",
            "female01_skin_body_s.dds",
            "female01_skin_body_n.dds",
        ],
    },
];

/// Lower-case final path component, accepting either separator.
pub fn basename(path: &str) -> String {
    path.rsplit(['/', '\\']).next().unwrap_or(path).to_ascii_lowercase()
}

/// Archives to fetch so that every name in `missing` that we know a source for is
/// covered. Names nobody provides are ignored; each archive appears once.
pub fn sources_for<'a, I>(missing: I) -> Vec<&'static Source>
where
    I: IntoIterator<Item = &'a str>,
{
    let mut out: Vec<&'static Source> = Vec::new();
    for name in missing {
        let name = basename(name);
        if let Some(src) = SOURCES.iter().find(|s| s.provides.contains(&name.as_str())) {
            if !out.iter().any(|o| o.archive == src.archive) {
                out.push(src);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The names the default head materials ask for, taken from the head MDLs of
    /// `…00090000` and `…01090000` (`pshome-cli mdl … `).
    const DEFAULT_HEAD_TEXTURES: &[&str] = &[
        r"\characters_v2\male\male01\shared textures\male01_skin_head_white_c.dds",
        r"\characters_v2\male\male01\shared textures\male01_skin_head_n.dds",
        r"\characters_v2\male\male01\shared textures\male01_skin_head_white_s.dds",
        r"\characters_v2\female\female01\shared textures\female01_skin_head_white_c.dds",
        r"\characters_v2\female\female01\shared textures\female01_skin_head_n.dds",
        r"\characters_v2\female\female01\shared textures\female01_skin_head_white_s.dds",
        r"\characters_v2\generic\generic_01\head\textures\generic01_eye_browndark_c.dds",
    ];

    #[test]
    fn every_default_head_texture_is_provided() {
        for t in DEFAULT_HEAD_TEXTURES {
            assert!(
                !sources_for([*t]).is_empty(),
                "no depot source for {t}"
            );
        }
    }

    /// The skin atlas a hands model falls back to for its bare-arm part. Taken
    /// from the Vampire Gloves (Men) and Fox Tail models. Without it, any hands
    /// item that is not Bare Hands rendered its forearm as untextured white,
    /// because only the Bare Hands archive happened to carry the atlas.
    #[test]
    fn every_body_skin_texture_is_provided() {
        for t in [
            r"\generic_shared_textures\characters\male01_skin_body_white_c.dds",
            r"\generic_shared_textures\characters\male01_skin_body_white_s.dds",
            r"\generic_shared_textures\characters\male01_skin_body_n.dds",
            r"\generic_shared_textures\characters\female01_skin_body_white_c.dds",
            r"\generic_shared_textures\characters\female01_skin_body_s.dds",
            r"\generic_shared_textures\characters\female01_skin_body_n.dds",
        ] {
            assert!(!sources_for([t]).is_empty(), "no depot source for {t}");
        }
    }

    #[test]
    fn sources_are_deduplicated_and_unknowns_ignored() {
        let got = sources_for([
            r"\x\MALE01_SKIN_HEAD_WHITE_C.DDS",
            "male01_skin_head_n.dds",
            "something_nobody_ships.dds",
        ]);
        assert_eq!(got.len(), 1, "one archive covers both male maps");
        assert!(got[0].archive.starts_with("8E83F8DB"));
    }

    #[test]
    fn basename_handles_both_separators_and_case() {
        assert_eq!(basename(r"\a\b\C.DDS"), "c.dds");
        assert_eq!(basename("a/b/C.dds"), "c.dds");
        assert_eq!(basename("c.dds"), "c.dds");
    }

    #[test]
    fn archive_names_are_well_formed() {
        for s in SOURCES {
            let (uuid, code) = s.archive.rsplit_once('_').expect("uuid_code");
            assert_eq!(uuid.split('-').count(), 4, "{uuid}");
            assert!(code.len() >= 4, "{code}");
            for p in s.provides {
                assert_eq!(*p, p.to_ascii_lowercase(), "keep names lower case");
            }
        }
    }
}
