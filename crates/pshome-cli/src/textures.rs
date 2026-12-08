//! Locating the textures an MDL material names.
//!
//! An MDL names textures by game-install path (`\characters_v2\male\male01\...`).
//! Item archives rarely mirror that path exactly: the casing differs (the depot
//! uses upper case, the MDL lower case, which matters on Linux and macOS) and
//! shared textures sit under `GENERIC_SHARED_TEXTURES\` instead of the path the
//! model asks for. So resolve by exact relative path first, then fall back to a
//! case-insensitive match on the file name across every root.

use std::cell::{Cell, Ref, RefCell};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

use pshome_format::{agf, alpha, dds, eyes, face, png, skin};

/// The options that change the avatar's look: skin tone, brow and iris colour,
/// body width.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Look {
    /// Skin tone, 0 = the original white maps.
    pub skin: usize,
    /// Brow colour, sRGB 0-1. `None` is the default brown.
    pub brow: Option<[f32; 3]>,
    /// Hair colour, sRGB 0-1. `None` leaves the grey atlas untinted.
    pub hair: Option<[f32; 3]>,
    /// Eyebrow style, as the mask's file part (`thin`, `mono`, `medium`, `thick`,
    /// `drawn`). `None` is the default, `medium`.
    pub brow_style: Option<&'static str>,
    /// Apparent iris colour, sRGB 0-255. `None` is the original iris.
    pub eyes: Option<[f32; 3]>,
    /// Body width, -1 (thinnest) to 1 (fattest); 0 is the authored body.
    pub body_width: f32,
    /// Body height, -1 (shortest) to 1 (tallest); 0 is the authored skeleton.
    /// Unlike width this is not a morph: the body meshes carry only
    /// `fatshape`/`thinshape`, so height is a uniform scale on the skeleton root,
    /// applied before the pose is composed.
    pub body_height: f32,
    /// A character-creator preset, as the game's own facial control values. The
    /// expressions are evaluated at export and baked into the head's morphs.
    pub face: Vec<(usize, f32)>,
    /// Makeup layers to paint on the head, as `(layer, 0-1 strength)`. The mask
    /// hashes live in `face::MAKEUP`; their coverage is the game's own.
    pub makeup: Vec<(&'static str, f32)>,
    /// The expression set to evaluate `face` against.
    pub face_sex: pshome_format::face_eval::Sex,
}

/// `#rrggbb` or `rrggbb`.
pub fn parse_hex(s: &str) -> Result<[u8; 3], String> {
    let h = s.trim().trim_start_matches('#');
    if h.len() != 6 || !h.is_ascii() {
        return Err(format!("expected a colour like #aabbcc, got {s:?}"));
    }
    let byte = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).map_err(|_| format!("expected a colour like #aabbcc, got {s:?}"));
    Ok([byte(0)?, byte(2)?, byte(4)?])
}

impl Look {
    /// Handle `--skin`, `--brow` and `--eyes`. A brow is a swatch name from the
    /// character creator or a hex colour; an eye colour is one of its six names or
    /// a hex colour. Any other flag is a caller bug, not a user error.
    pub fn take(&mut self, flag: &str, value: Option<&String>) -> Result<(), String> {
        let v = value.map(|s| s.as_str());
        match flag {
            "--skin" => {
                let max = skin::TONES - 1;
                self.skin = v
                    .and_then(|s| s.parse::<usize>().ok())
                    .filter(|n| *n <= max)
                    .ok_or_else(|| format!("--skin expects a tone 0..{max}"))?;
            }
            "--brow" => {
                let s = v.ok_or("--brow expects a swatch name or #rrggbb")?;
                self.brow = Some(match face::BROW_PALETTE.iter().position(|p| p.0.eq_ignore_ascii_case(s)) {
                    Some(i) => face::brow_swatch(i),
                    None => parse_hex(s)?.map(|c| c as f32 / 255.0),
                });
            }
            "--hair" => {
                let s = v.ok_or("--hair expects a swatch name or #rrggbb")?;
                self.hair = Some(match face::BROW_PALETTE.iter().position(|p| p.0.eq_ignore_ascii_case(s)) {
                    Some(i) => face::hair_swatch(i),
                    None => parse_hex(s)?.map(|c| c as f32 / 255.0),
                });
            }
            "--brow-style" => {
                let s = v.ok_or("--brow-style expects an eyebrow style name")?;
                self.brow_style = Some(face::brow_style_part(s).ok_or_else(|| {
                    format!("unknown eyebrow style {s:?}; the creator has thin, mono, normal, thick, drawn")
                })?);
            }
            "--eyes" => {
                let s = v.ok_or("--eyes expects a colour name or #rrggbb")?;
                self.eyes = match eyes::PRESETS.iter().find(|p| p.0.eq_ignore_ascii_case(s)) {
                    Some(p) => p.1.map(|c| c.map(f32::from)),
                    None => Some(parse_hex(s)?.map(f32::from)),
                };
            }
            "--body-height" => {
                let pct: f32 = v
                    .and_then(|s| s.parse().ok())
                    .filter(|p: &f32| p.is_finite() && (-100.0..=100.0).contains(p))
                    .ok_or("--body-height expects a percentage from -100 (short) to 100 (tall)")?;
                self.body_height = pct / 100.0;
            }
            "--body-width" => {
                let pct: f32 = v
                    .and_then(|s| s.parse().ok())
                    .filter(|p: &f32| p.is_finite() && (-100.0..=100.0).contains(p))
                    .ok_or("--body-width expects a percentage from -100 (thin) to 100 (fat)")?;
                self.body_width = pct / 100.0;
            }
            "--makeup" => {
                // `layer[=strength][,layer...]`; a bare name means full strength.
                let s = v.ok_or("--makeup expects layer[=strength][,layer...]")?;
                let mut out: Vec<(&'static str, f32)> = Vec::new();
                for part in s.split(',').filter(|p| !p.is_empty()) {
                    let (name, strength) = match part.split_once('=') {
                        Some((n, v)) => (n, v.parse::<f32>().map_err(|_| format!("bad strength in {part:?}"))?),
                        None => (part, 1.0),
                    };
                    let layer = face::makeup_named(name.trim())
                        .ok_or_else(|| format!("unknown makeup {name:?}; the creator has {:?}",
                            face::MAKEUP.iter().map(|m| m.name).collect::<Vec<_>>()))?;
                    if !(0.0..=1.0).contains(&strength) {
                        return Err(format!("--makeup strength {strength} is outside 0..1"));
                    }
                    out.push((layer.name, strength));
                }
                self.makeup = out;
            }
            "--face" => {
                // `CONTROL=VALUE` in the expression set's own units, -1..1. The
                // compiled formulas are authored for that range (head width is
                // `1 + v/35`, eye scale `1 + v/7`), so a menu value of 50 is 1.0
                // here and whoever reads the creator's menus divides by 50.
                let s = v.ok_or("--face expects CONTROL=VALUE[,CONTROL=VALUE]")?;
                let mut out = Vec::new();
                for pair in s.split(',').filter(|p| !p.is_empty()) {
                    let (k, val) = pair
                        .split_once('=')
                        .ok_or_else(|| format!("--face expects CONTROL=VALUE, got {pair:?}"))?;
                    let k: usize = k.trim().parse().map_err(|_| format!("bad control {k:?}"))?;
                    let val: f32 = val.trim().parse().map_err(|_| format!("bad value in {pair:?}"))?;
                    if !(-1.0..=1.0).contains(&val) {
                        return Err(format!("--face value {val} is outside -1..1"));
                    }
                    out.push((k, val));
                }
                self.face = out;
            }
            other => return Err(format!("not a look flag: {other}")),
        }
        Ok(())
    }
}

pub struct Index {
    roots: Vec<PathBuf>,
    by_name: RefCell<Option<HashMap<String, PathBuf>>>,
    look: Look,
    warned_style: Cell<bool>,
    /// The user's own BAR archives, used when no loose file matches.
    game: Option<crate::game_textures::GameTextures>,
}

impl Index {
    pub fn new(roots: Vec<PathBuf>) -> Self {
        Self {
            roots,
            by_name: RefCell::new(None),
            look: Look::default(),
            warned_style: Cell::new(false),
            game: None,
        }
    }

    /// Answer missing textures from the user's own `USRDIR` archives.
    pub fn with_game_dir(mut self, dir: &Path) -> Self {
        self.game = crate::game_textures::GameTextures::open(dir);
        self
    }

    /// How many names the archives answered, and the ones they could not.
    pub fn game_report(&self) -> Option<(usize, Vec<String>)> {
        self.game.as_ref().map(|g| (g.resolved(), g.missing()))
    }

    /// Decoded bytes for `name` from the user's archives, when installed.
    fn game_bytes(&self, name: &str) -> Option<Vec<u8>> {
        self.game.as_ref().and_then(|g| g.read(name))
    }

    /// Bytes for an archive entry addressed by hash, from one named archive.
    fn game_bytes_key(&self, hash: u32, archive: &str) -> Option<Vec<u8>> {
        self.game.as_ref().and_then(|g| g.read_hash(archive, hash))
    }

    pub fn with_look(mut self, look: Look) -> Self {
        self.look = look;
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
        let bytes = self
            .path_for(name)
            .and_then(|p| std::fs::read(p).ok())
            .or_else(|| self.game_bytes(name))?;
        let mut img = dds::parse(&bytes).ok()?;
        if let Some(male) = skin::tone_target(name) {
            skin::tint(&mut img.rgba, skin::factor(male, self.look.skin));
        }
        if let (Some(colour), true) = (self.look.eyes, eyes::is_iris_map(name)) {
            eyes::recolour(&mut img.rgba, img.width as usize, img.height as usize, colour);
        }
        // Hair is a neutral grey fibre atlas: the swatch supplies the colour and
        // the atlas keeps the shading, so this multiplies. Untinted it renders
        // grey, which is what it did before --hair existed.
        if let (Some(colour), true) = (self.look.hair, face::is_hair_map(name)) {
            face::tint_hair(&mut img.rgba, colour);
        }
        if let Some(layer) = face::layer_for(name) {
            // A style the body does not have (Monobrow on the female, Drawn on the
            // male) is not an error in the file, only for this body: warn and keep
            // the default rather than failing the whole build.
            let male = layer.skin.starts_with("male");
            let part = match self.look.brow_style {
                Some(p) if face::brow_style_exists(p, male) => p,
                Some(p) => {
                    // The head map is resolved once per material that names it.
                    if !self.warned_style.replace(true) {
                        eprintln!(
                            "warning: this body has no {p:?} eyebrows (it has {:?}); using the default",
                            face::brow_styles_for(male)
                        );
                    }
                    "medium"
                }
                None => "medium",
            };
            let style = face::style_agf(layer, part);
            // The masks ship by full path under the body's head/texgen; a bare
            // file name can only match a loose file (the depot tree), never an
            // archive entry, so build the real paths and try those too.
            let mut candidates: Vec<String> = Vec::new();
            for g in ["male", "female"] {
                candidates.push(format!("characters_v2/{g}/{g}01/head/texgen/{style}"));
            }
            candidates.push(format!("characters_v2/generic/generic_01/head/textures/{style}"));
            candidates.push(style.clone());
            let mask = candidates.iter().find_map(|p| {
                self.path_for(p)
                    .and_then(|q| std::fs::read(q).ok())
                    .or_else(|| self.game_bytes(p))
                    .and_then(|b| agf::parse(&b).ok())
            });
            match mask {
                Some(mask) => {
                    let colour = self.look.brow.unwrap_or(layer.colour);
                    face::composite(&mut img.rgba, img.width as usize, img.height as usize, &mask, colour, layer.opacity);
                }
                // A missing mask used to leave the head bare with no hint that the
                // style was ignored, which reads as "the style does nothing".
                None => {
                    if !self.warned_style.replace(true) {
                        eprintln!(
                            "warning: eyebrow mask {style} not found (it ships inside the rig \
                             archive, not the game install); eyebrows left unpainted"
                        );
                    }
                }
            }
        }
        // Makeup goes on the head map only, and after the brows so a strong
        // eyeshadow does not tint them.
        if face::is_head_map(name) {
            for &(layer, strength) in &self.look.makeup {
                let Some(m) = face::makeup_named(layer) else { continue };
                let mask = self
                    .game_bytes_key(m.hash, "COREDATA.BAR")
                    .and_then(|b| agf::parse(&b).ok());
                let Some(mask) = mask else {
                    if !self.warned_style.replace(true) {
                        eprintln!("warning: makeup mask {layer} is not in the archives; skipping");
                    }
                    continue;
                };
                face::composite_channel(
                    &mut img.rgba,
                    img.width as usize,
                    img.height as usize,
                    &mask,
                    m.channel,
                    m.colour,
                    strength,
                );
            }
        }
        if let Some(map) = alpha
            .and_then(|a| {
                self.path_for(a)
                    .and_then(|p| std::fs::read(p).ok())
                    .or_else(|| self.game_bytes(a))
            })
            .and_then(|b| dds::parse(&b).ok())
        {
            if std::env::var_os("PSHOME_ALPHA_DEBUG").is_some() {
                eprintln!("ALPHA applied to {name}");
            }
            alpha::apply_map(
                &mut img.rgba,
                img.width as usize,
                img.height as usize,
                &map.rgba,
                map.width as usize,
                map.height as usize,
            );
        }
        // PNG encoding is the build's dominant cost - a 512x512 map deflates for
        // 125-300 ms and cannot be made much faster - and a slider change only
        // alters a few textures, so the rest are re-encoded identically every
        // time. Key the finished PNG by a hash of the decoded pixels plus the
        // look settings that fed them: identical pixels are identical output.
        let key = {
            let mut h = 0xcbf2_9ce4_8422_2325u64;
            for b in &img.rgba {
                h ^= *b as u64;
                h = h.wrapping_mul(0x0100_0000_01b3);
            }
            h ^= ((img.width as u64) << 32) | img.height as u64;
            h
        };
        let dir = std::env::temp_dir().join("pshome-png-cache");
        let path = dir.join(format!("{key:016x}.png"));
        if let Ok(png) = std::fs::read(&path) {
            return Some(png);
        }
        let out = png::encode_rgba(img.width, img.height, &img.rgba);
        let _ = std::fs::create_dir_all(&dir);
        let _ = std::fs::write(&path, &out);
        Some(out)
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

    fn take(flag: &str, v: &str) -> Result<Look, String> {
        let mut l = Look::default();
        l.take(flag, Some(&v.to_string())).map(|_| l)
    }

    #[test]
    fn a_look_defaults_to_the_untouched_avatar() {
        let l = Look::default();
        assert_eq!((l.skin, l.brow, l.eyes), (0, None, None));
    }

    #[test]
    fn colours_accept_names_and_hex() {
        // A brow swatch name is the same colour the picker would send.
        assert_eq!(take("--brow", "Auburn").unwrap().brow, Some(face::brow_swatch(7)));
        let red = take("--brow", "#ff0000").unwrap().brow.unwrap();
        assert_eq!(red, [1.0, 0.0, 0.0]);
        assert_eq!(take("--eyes", "00ff80").unwrap().eyes, Some([0.0, 255.0, 128.0]));
        // The original iris is a name for "do nothing", not a colour.
        assert_eq!(take("--eyes", "browndark").unwrap().eyes, None);
        assert_eq!(take("--eyes", "bluelight").unwrap().eyes, Some([110.0, 160.0, 210.0]));
        assert_eq!(take("--skin", "11").unwrap().skin, 11);
    }

    #[test]
    fn bad_values_are_errors_not_colours() {
        for (flag, v) in [
            ("--brow", "#12345"),
            ("--brow", "#gggggg"),
            ("--brow", "nosuchswatch"),
            ("--eyes", ""),
            ("--eyes", "#12345678"),
            ("--eyes", "#ééé"),
            ("--skin", "12"),
            ("--skin", "-1"),
        ] {
            assert!(take(flag, v).is_err(), "{flag} {v:?} should be rejected");
        }
        let mut l = Look::default();
        assert!(l.take("--brow", None).is_err(), "a missing value is an error");
        assert!(l.take("--whatever", Some(&"1".to_string())).is_err());
    }

    #[test]
    fn a_brow_style_is_a_name_and_unknown_ones_are_rejected() {
        assert_eq!(take("--brow-style", "Mono").unwrap().brow_style, Some("mono"));
        assert_eq!(take("--brow-style", "normal").unwrap().brow_style, Some("medium"));
        assert_eq!(Look::default().brow_style, None);
        assert!(take("--brow-style", "bushy").is_err());
        assert!(take("--brow-style", "").is_err());
    }
}
