//! Textures read straight out of the user's own game archives.
//!
//! The item depot ships the character textures as loose files fetched per
//! archive, which needs a download. A retail install already has them inside its
//! BAR archives, keyed by the **same relative path the model names**, lower-cased
//! with `/` separators and hashed as `h = h * 37 + c`. So `--game-dir USRDIR` can
//! answer the missing textures with no network and no directory walk over the
//! ~300k files in the install.
//!
//! Only the exact path is tried, plus the model's own leading-slash variants:
//! walking `USRDIR` to match bare file names would take minutes, and the models
//! already carry the full path.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};

use pshome_format::bar::Bar;

/// Archives worth consulting, in priority order. `CVDATA` holds the character
/// viewer's textures, `COREDATA` the generic head/eye set, and the rest cover
/// shared maps that items reference.
const ARCHIVES: &[&str] = &[
    "CVDATA.BAR",
    "COREDATA.BAR",
    "LOCAL_CORE_OBJECTS.BAR",
    "ASSETS.BAR",
];

pub struct GameTextures {
    /// Opened archives, in the same order as `ARCHIVES`.
    bars: RefCell<Vec<Bar>>,
    missing: RefCell<Vec<String>>,
    hits: Cell<usize>,
}

impl GameTextures {
    /// Open the archives present under `dir`. Absent ones are simply skipped.
    pub fn open(dir: &Path) -> Option<Self> {
        let mut bars = Vec::new();
        for name in ARCHIVES {
            if let Ok(bar) = Bar::open(dir.join(name)) {
                bars.push(bar);
            }
        }
        if bars.is_empty() {
            return None;
        }
        Some(Self {
            bars: RefCell::new(bars),
            missing: RefCell::new(Vec::new()),
            hits: Cell::new(0),
        })
    }

    /// The relative paths that could not be found, for the caller's report.
    pub fn missing(&self) -> Vec<String> {
        self.missing.borrow().clone()
    }

    /// The relative paths that were resolved, for the caller's report.
    pub fn resolved(&self) -> usize {
        self.hits.get()
    }

    /// Bytes for an archive entry by hash, from the named archive only. The
    /// makeup masks have no stored path, so they are addressed by hash.
    pub fn read_hash(&self, archive: &str, hash: u32) -> Option<Vec<u8>> {
        self.bars
            .borrow()
            .iter()
            .find(|b| b.name() == Some(archive))
            .and_then(|b| b.read_hash(hash).ok().flatten())
    }

    /// Texture bytes for a model-supplied name, or `None` when no archive has it.
    pub fn read(&self, name: &str) -> Option<Vec<u8>> {
        let rel = name.trim_start_matches(['\\', '/']).replace('\\', "/");
        let bars = self.bars.borrow();
        for bar in bars.iter() {
            if let Ok(Some(bytes)) = bar.read(&rel) {
                self.hits.set(self.hits.get() + 1);
                return Some(bytes);
            }
        }
        // The generic head set also lives under a `characters_v2/generic/...`
        // path; a bare file name from a face layer is not in the archives by
        // that name, so record it rather than guessing.
        let mut missing = self.missing.borrow_mut();
        if missing.len() < 32 && !missing.iter().any(|m| m == &rel) {
            missing.push(rel);
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_directory_without_archives_yields_none() {
        let d = std::env::temp_dir().join(format!("pshome-game-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        assert!(GameTextures::open(&d).is_none());
        let _ = std::fs::remove_dir_all(&d);
    }
}
