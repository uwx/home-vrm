//! Locating the textures an MDL material names.
//!
//! An MDL names textures by game-install path (`\characters_v2\male\male01\...`).
//! Item archives rarely mirror that path exactly: the casing differs (the depot
//! uses upper case, the MDL lower case, which matters on Linux and macOS) and
//! shared textures sit under `GENERIC_SHARED_TEXTURES\` instead of the path the
//! model asks for. So resolve by exact relative path first, then fall back to a
//! case-insensitive match on the file name across every root.

use std::cell::{Ref, RefCell};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

use pshome_format::{agf, alpha, dds, face, png, skin};

pub struct Index {
    roots: Vec<PathBuf>,
    by_name: RefCell<Option<HashMap<String, PathBuf>>>,
    /// Skin tone, 0 = the original white maps.
    skin: usize,
}

impl Index {
    pub fn new(roots: Vec<PathBuf>) -> Self {
        Self { roots, by_name: RefCell::new(None), skin: 0 }
    }

    pub fn with_skin(mut self, tone: usize) -> Self {
        self.skin = tone;
        self
    }

    pub fn is_empty(&self) -> bool {
        self.roots.is_empty()
    }

    /// Where the texture named by `name` lives, if anywhere.
    pub fn path_for(&self, name: &str) -> Option<PathBuf> {
        let rel = name.trim_start_matches(['\\', '/']).replace('\\', "/");
        for r in &self.roots {
            let p = r.join(&rel);
            if p.is_file() {
                return Some(p);
            }
        }
        let base = rel.rsplit('/').next()?.to_ascii_lowercase();
        self.names().get(&base).cloned()
    }

    /// Decode the texture to PNG. The chosen skin tone is applied to the white
    /// skin maps (see `skin`), then any face layer the game would have added (see
    /// `face::LAYERS`) is painted on top, so brows keep their own colour. A layer
    /// whose mask is absent or unreadable is skipped, leaving the plain map.
    ///
    /// `alpha` is the material's separate alpha map (hair); its coverage becomes
    /// the PNG's alpha channel. When it is absent the colour map is returned as is.
    pub fn resolve(&self, name: &str, alpha: Option<&str>) -> Option<Vec<u8>> {
        let bytes = std::fs::read(self.path_for(name)?).ok()?;
        let mut img = dds::parse(&bytes).ok()?;
        if let Some(male) = skin::tone_target(name) {
            skin::tint(&mut img.rgba, skin::factor(male, self.skin));
        }
        if let Some(layer) = face::layer_for(name) {
            let mask = self
                .path_for(layer.agf)
                .and_then(|p| std::fs::read(p).ok())
                .and_then(|b| agf::parse(&b).ok());
            if let Some(mask) = mask {
                face::composite(&mut img.rgba, img.width as usize, img.height as usize, &mask, layer.colour, layer.opacity);
            }
        }
        if let Some(map) = alpha
            .and_then(|a| self.path_for(a))
            .and_then(|p| std::fs::read(p).ok())
            .and_then(|b| dds::parse(&b).ok())
        {
            alpha::apply_map(
                &mut img.rgba,
                img.width as usize,
                img.height as usize,
                &map.rgba,
                map.width as usize,
                map.height as usize,
            );
        }
        Some(png::encode_rgba(img.width, img.height, &img.rgba))
    }

    /// Lower-case file name -> path, built on the first miss. When two roots hold
    /// the same name the earlier root wins, so an item's own copy beats a shared one.
    fn names(&self) -> Ref<'_, HashMap<String, PathBuf>> {
        if self.by_name.borrow().is_none() {
            let mut map = HashMap::new();
            for r in &self.roots {
                walk(r, 0, &mut map);
            }
            *self.by_name.borrow_mut() = Some(map);
        }
        Ref::map(self.by_name.borrow(), |m| m.as_ref().unwrap())
    }
}

fn walk(dir: &Path, depth: usize, out: &mut HashMap<String, PathBuf>) {
    if depth > 14 {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for e in entries.flatten() {
        let p = e.path();
        match e.file_type() {
            Ok(t) if t.is_dir() => walk(&p, depth + 1, out),
            Ok(t) if t.is_file() => {
                if let Some(n) = p.file_name().and_then(|n| n.to_str()) {
                    out.entry(n.to_ascii_lowercase()).or_insert(p);
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("pshome-tex-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn exact_relative_path_wins() {
        let d = tmp("exact");
        std::fs::create_dir_all(d.join("a/b")).unwrap();
        std::fs::write(d.join("a/b/t.dds"), b"x").unwrap();
        let i = Index::new(vec![d.clone()]);
        assert_eq!(i.path_for(r"\a\b\t.dds"), Some(d.join("a/b/t.dds")));
        let _ = std::fs::remove_dir_all(&d);
    }

    /// The shared head maps sit under GENERIC_SHARED_TEXTURES while the MDL asks for
    /// `shared textures\`, and in a different case. Basename must find them.
    #[test]
    fn falls_back_to_a_case_insensitive_name_match() {
        let d = tmp("fallback");
        std::fs::create_dir_all(d.join("GENERIC_SHARED_TEXTURES/CHARACTERS")).unwrap();
        std::fs::write(
            d.join("GENERIC_SHARED_TEXTURES/CHARACTERS/FEMALE01_SKIN_HEAD_WHITE_C.DDS"),
            b"x",
        )
        .unwrap();
        let i = Index::new(vec![d.clone()]);
        let got = i
            .path_for(r"\characters_v2\female\female01\shared textures\female01_skin_head_white_c.dds")
            .expect("found by name");
        assert!(got.ends_with("FEMALE01_SKIN_HEAD_WHITE_C.DDS"));
        assert!(i.path_for(r"\nope\missing.dds").is_none());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn an_earlier_root_beats_a_later_one_on_a_name_collision() {
        let a = tmp("first");
        let b = tmp("second");
        std::fs::write(a.join("same.dds"), b"A").unwrap();
        std::fs::write(b.join("SAME.DDS"), b"B").unwrap();
        let i = Index::new(vec![a.clone(), b.clone()]);
        assert_eq!(i.path_for("somewhere/else/same.dds"), Some(a.join("same.dds")));
        let _ = std::fs::remove_dir_all(&a);
        let _ = std::fs::remove_dir_all(&b);
    }
}
