//! Where an asset's bytes come from.
//!
//! The build used to reach every input through `std::fs` and `PathBuf`. That is
//! fine for the CLI but impossible in a browser, where the same bytes arrive from
//! `fetch` and an unpacked depot archive lives in memory rather than on disk.
//!
//! [`Source`] is the whole of what the export path needs: given a game-relative
//! path, hand back a tree of files. Everything else - MDL, DDS, AGF, TEXGEN, BAR
//! parsing and the glTF writer - is already pure and takes `&[u8]`.
//!
//! Two implementations exist: [`crate::depot::FsSource`] for the native CLI and a
//! HashMap-backed one in `pshome-wasm` for the browser bundle.

use std::collections::HashMap;

/// A virtual file tree keyed by game-relative path.
///
/// Paths are stored with forward slashes and no leading slash, but lookup
/// normalises, so a model asking for `\characters_v2\head\a.dds` finds
/// `characters_v2/head/a.dds`. Matching is case-insensitive because the depot
/// uses upper case while the MDLs use lower.
pub struct Tree {
    files: HashMap<String, Vec<u8>>,
}

fn norm(p: &str) -> String {
    p.trim_start_matches(['/', '\\'])
        .replace('\\', "/")
        .to_ascii_lowercase()
}

impl Tree {
    pub fn new() -> Self {
        Self { files: HashMap::new() }
    }

    pub fn insert(&mut self, path: impl AsRef<str>, bytes: Vec<u8>) {
        self.files.insert(norm(path.as_ref()), bytes);
    }

    pub fn get(&self, path: &str) -> Option<&[u8]> {
        self.files.get(&norm(path)).map(Vec::as_slice)
    }

    /// The single file whose path *ends with* `path`, if exactly one does.
    ///
    /// Depot archives store everything under `OBJECTS/<uuid>/`, while models name
    /// the game-install path without that prefix. A suffix match bridges the two;
    /// a bare-name match would not, because `characters_v2/female/female01/shared
    /// textures/x.dds` and `.../head/textures/x.dds` can share a leaf name.
    pub fn get_by_suffix(&self, path: &str) -> Option<&[u8]> {
        let want = norm(path);
        // Several items ship their own copy of a shared map - the body-skin
        // atlases ride along in feet, hands and outfit archives - and they are
        // byte-identical in practice. Pick the shortest key so the result is
        // deterministic rather than order-dependent, and note the choice in the
        // doc rather than silently varying between machines.
        let mut best: Option<(&String, &Vec<u8>)> = None;
        for (k, v) in &self.files {
            let matched = *k == want
                || (k.len() > want.len()
                    && k.ends_with(&want)
                    && k.as_bytes()[k.len() - want.len() - 1] == b'/');
            if matched && best.map(|(bk, _)| k.len() < bk.len()).unwrap_or(true) {
                best = Some((k, v));
            }
        }
        best.map(|(_, v)| v.as_slice())
    }

    /// The single file whose name (last path segment) matches, if exactly one does.
    ///
    /// MDLs name shared textures by a path the archive does not reproduce, so a
    /// bare-name fallback is needed - but only when it is unambiguous, because
    /// guessing between two same-named files paints the wrong map.
    pub fn get_by_name(&self, name: &str) -> Option<&[u8]> {
        let want = norm(name);
        let base = want.rsplit('/').next().unwrap_or(&want);
        // The same shared map is often shipped by more than one archive - the male
        // head skin lives in both the head rig object and the eye object - so a
        // second match is normal, not an error. Identical bytes make the choice
        // meaningless, and the shortest key keeps it deterministic. A genuine
        // conflict (same name, different bytes) still returns None: guessing there
        // would paint the wrong map.
        let mut hit: Option<(&String, &Vec<u8>)> = None;
        for (k, v) in &self.files {
            if k.rsplit('/').next() != Some(base) {
                continue;
            }
            match hit {
                Some((bk, bv)) => {
                    if bv.as_slice() != v.as_slice() {
                        return None;
                    }
                    if k.len() < bk.len() {
                        hit = Some((k, v));
                    }
                }
                None => hit = Some((k, v)),
            }
        }
        hit.map(|(_, v)| v.as_slice())
    }

    pub fn len(&self) -> usize {
        self.files.len()
    }

    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    pub fn paths(&self) -> impl Iterator<Item = &String> {
        self.files.keys()
    }
}

impl Default for Tree {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_normalise_across_separators_and_case() {
        let mut t = Tree::new();
        t.insert(r"CHARACTERS_V2\MALE\A.DDS", b"x".to_vec());
        assert_eq!(t.get("characters_v2/male/a.dds"), Some(&b"x"[..]));
        assert_eq!(t.get("/characters_v2/male/A.DDS"), Some(&b"x"[..]));
        assert_eq!(t.get("characters_v2/male/missing.dds"), None);
    }

    #[test]
    fn a_game_path_matches_the_archives_object_prefix() {
        let mut t = Tree::new();
        t.insert("OBJECTS/u1/CHARACTERS_V2/FEMALE/A.DDS", b"x".to_vec());
        // Models name the path without the OBJECTS/<uuid>/ prefix.
        assert_eq!(t.get_by_suffix("characters_v2/female/a.dds"), Some(&b"x"[..]));
        // A suffix that is not on a path boundary must not match: "ale/a.dds"
        // ends the stored key but not at a separator.
        assert_eq!(t.get_by_suffix("ale/a.dds"), None);
        // Several items ship their own copy; the shortest key wins so the result
        // is deterministic instead of depending on hash order.
        t.insert("OBJECTS/a-much-longer-object-id/CHARACTERS_V2/FEMALE/A.DDS", b"y".to_vec());
        assert_eq!(t.get_by_suffix("characters_v2/female/a.dds"), Some(&b"x"[..]));
    }

    /// A shared map shipped by several archives resolves as long as the copies
    /// agree. The male head skin is in both the head rig object and the eye
    /// object; treating that as ambiguous left the head untextured.
    #[test]
    fn a_bare_name_resolves_across_identical_copies() {
        let mut t = Tree::new();
        t.insert("a/x.dds", b"1".to_vec());
        assert_eq!(t.get_by_name("x.dds"), Some(&b"1"[..]));
        t.insert("much/longer/b/x.dds", b"1".to_vec());
        assert_eq!(t.get_by_name("x.dds"), Some(&b"1"[..]));
        // A conflict - same name, different bytes - is a genuine guess.
        t.insert("c/x.dds", b"2".to_vec());
        assert_eq!(t.get_by_name("x.dds"), None);
        // The full path still works either way.
        assert_eq!(t.get("a/x.dds"), Some(&b"1"[..]));
        assert_eq!(t.get("c/x.dds"), Some(&b"2"[..]));
    }
}
