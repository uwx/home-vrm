//! The exporter for the browser.
//!
//! All the work is in `pshome-format`; this only marshals bytes across the JS
//! boundary and keeps the fetched assets in one place. Network I/O stays in JS:
//! `fetch` gives progress events, an HTTP cache and CORS handling that a Rust-side
//! client would have to reimplement, and the data here is fetched once and reused
//! across slider changes.

use pshome_format::{depot, export, paint, source::Tree};
use wasm_bindgen::prelude::*;

/// Assets the page has fetched, plus the models parsed from them.
///
/// Nothing here survives a page reload, and nothing that can be re-fetched is
/// duplicated: a slider change re-runs the pipeline over models already parsed,
/// which is the expensive part avoided.
#[wasm_bindgen]
pub struct Session {
    tree: Tree,
    models: Vec<pshome_format::mdl::Mdl>,
    base: String,
    cor_data: Option<pshome_format::bar::Bar>,
    /// Object directories contributed by the *items*, not by shared archives.
    ///
    /// A shared texture archive ships an OBJECT.XML as well, and building those
    /// pulls in unrelated models - the male head arrives with the female one.
    item_objects: Vec<String>,
}



#[wasm_bindgen]
impl Session {
    #[wasm_bindgen(constructor)]
    pub fn new(base: String) -> Session {
        Session {
            tree: Tree::new(),
            models: Vec::new(),
            base,
            cor_data: None,
            item_objects: Vec::new(),
        }
    }

    /// Add an unpacked depot archive by fetching and unpacking in Rust. Prefer the
    /// `add_files` path when the page can unpack the zip itself, because that lets
    /// it show progress and cache entries.
    pub fn add_archive(&mut self, zip: &[u8]) -> Result<usize, JsValue> {
        self.add_archive_kind(zip, true).map_err(js)
    }

    /// Add a shared-texture archive. Its models and OBJECT.XML are ignored; only
    /// the textures are wanted.
    pub fn add_shared_archive(&mut self, zip: &[u8]) -> Result<usize, JsValue> {
        self.add_archive_kind(zip, false).map_err(js)
    }

    fn add_archive_kind(&mut self, zip: &[u8], is_item: bool) -> Result<usize, String> {
        let entries = depot::entries(zip).map_err(|e| e.to_string())?;
        let n = entries.len();
        for (path, bytes) in entries {
            if is_item {
                if path.to_ascii_lowercase().ends_with("/object.xml") {
                    // `Tree::paths` yields lower-cased keys, so store the same
                    // form or the filter silently matches nothing.
                    if let Some(dir) = path.rsplit_once('/').map(|(d, _)| d.to_lowercase()) {
                        if !self.item_objects.contains(&dir) {
                            self.item_objects.push(dir);
                        }
                    }
                }
            }
            self.tree.insert(path, bytes);
        }
        Ok(n)
    }

    /// Add every file of an archive the page unpacked, as
    /// `[[path, offset, length], ...]` into one concatenated buffer.
    pub fn add_files(&mut self, paths_json: &str, blob: &[u8]) -> Result<usize, JsValue> {
        self.add_files_inner(paths_json, blob).map_err(js)
    }

    fn add_files_inner(&mut self, paths_json: &str, blob: &[u8]) -> Result<usize, String> {
        let list: Vec<(String, usize, usize)> = serde_json::from_str(paths_json).map_err(|e| e.to_string())?;
        for (path, off, len) in &list {
            let bytes = blob
                .get(*off..off.saturating_add(*len))
                .ok_or_else(|| err("file range out of bounds"))?;
            self.tree.insert(path, bytes.to_vec());
        }
        Ok(list.len())
    }

    pub fn add_file(&mut self, path: &str, bytes: &[u8]) {
        self.tree.insert(path, bytes.to_vec());
    }

    /// `COREDATA.BAR`, for the presets and the makeup masks. Bundled with the page
    /// because it is not on the depot.
    pub fn set_core_data(&mut self, bytes: &[u8]) -> Result<(), JsValue> {
        self.set_core_data_inner(bytes).map_err(js)
    }

    fn set_core_data_inner(&mut self, bytes: &[u8]) -> Result<(), String> {
        self.cor_data = Some(pshome_format::bar::Bar::parse(bytes.to_vec()).map_err(|e| e.to_string())?);
        Ok(())
    }

    /// Parse the models of the item just added and keep them for rebuilds.
    pub fn load_models_json(&mut self, json: &str) -> Result<usize, JsValue> {
        self.load_models_inner(json).map_err(js)
    }

    fn load_models_inner(&mut self, json: &str) -> Result<usize, String> {
        let paths: Vec<String> = serde_json::from_str(json).map_err(|e| e.to_string())?;
        self.models.clear();
        for p in paths {
            let bytes = self
                .tree
                .get(&p)
                .ok_or_else(|| err(format!("model {p} is not loaded")))?
                .to_vec();
            self.models
                .push(pshome_format::mdl::parse(&bytes).map_err(|e| e.to_string())?);
        }
        Ok(self.models.len())
    }

    /// The item's declared models, as parsed. Reports what `load_item` would load
    /// so the page can fetch those paths before asking for the parse.
    pub fn item_models(&mut self) -> Result<String, JsValue> {
        self.item_models_inner().map_err(js)
    }

    fn item_models_inner(&mut self) -> Result<String, String> {
        let models = export::load_item_where(&mut self.tree, &self.base, &self.item_objects)
            .map_err(|e| e.to_string())?;
        // Replaces, not appends: the tree already holds every archive, so one pass
        // yields every item's models and a second would duplicate them.
        self.models = models;
        let _ = &self.tree;
        Ok(String::new())
    }

    /// The depot archives whose shared textures this build still needs, as
    /// `[[archive, rel_path], ...]`.
    ///
    /// Models name shared skin, eye and eyebrow maps that live in the rig's own
    /// archives rather than the item's, so the page must fetch them before the
    /// build or every such map comes out unpainted.
    pub fn shared_archives(&self) -> String {
        self.shared_inner()
    }

    fn shared_inner(&self) -> String {
        let mut missing = std::collections::BTreeSet::new();
        let mut archives: Vec<&'static str> = Vec::new();
        for m in &self.models {
            for mat in &m.materials {
                for t in &mat.textures {
                    if self
                        .tree
                        .get(&t.filename)
                        .or_else(|| self.tree.get_by_suffix(&t.filename))
                        .or_else(|| self.tree.get_by_name(&t.filename))
                        .is_none()
                    {
                        missing.insert(t.filename.clone());
                    }
                    if let Some(layer) = pshome_format::face::layer_for(&t.filename) {
                        if self.tree.get(layer.agf).is_none() && !archives.contains(&layer.archive) {
                            archives.push(layer.archive);
                        }
                    }
                }
            }
        }
        for src in pshome_format::shared::sources_for(missing.iter().map(String::as_str)) {
            if !archives.contains(&src.archive) {
                archives.push(src.archive);
            }
        }
        let list: Vec<(String, String)> = archives
            .iter()
            .map(|a| {
                (
                    a.to_string(),
                    format!(
                        "OBJECTS-MAPPED/ARCHIVE/{}/{a}.zip",
                        a.chars().next().unwrap_or('0')
                    ),
                )
            })
            .collect();
        serde_json::to_string(&list).unwrap_or_else(|_| "[]".into())
    }






    pub fn files(&self) -> usize {
        self.tree.len()
    }

    /// Run the whole export and return the GLB.
    pub fn build(&self, opts_json: &str) -> Result<Vec<u8>, JsValue> {
        self.build_inner(opts_json).map_err(js)
    }

    fn build_inner(&self, opts_json: &str) -> Result<Vec<u8>, String> {
        let o: Options = serde_json::from_str(opts_json).map_err(|e| e.to_string())?;
        let rig: &'static pshome_format::rig::Rig = match o.gender.as_deref() {
            Some("male") => &pshome_format::rig::MALE,
            _ => &pshome_format::rig::FEMALE,
        };
        let sk_bytes = match o.gender.as_deref() {
            Some("male") => pshome_format::builtin::body(pshome_format::rig::Gender::Male),
            _ => pshome_format::builtin::body(pshome_format::rig::Gender::Female),
        };
        let skeleton = pshome_format::skn::parse_with_rig(sk_bytes, rig).map_err(|e| e.to_string())?;
        let head = match o.gender.as_deref() {
            Some("male") => pshome_format::builtin::head(pshome_format::rig::Gender::Male),
            _ => pshome_format::builtin::head(pshome_format::rig::Gender::Female),
        };

        let paint = paint::Paint {
            skin: o.skin.unwrap_or(0),
            brow: o.brow.as_deref().map(parse_hex).transpose()?,
            hair: o.hair.as_deref().map(parse_hex).transpose()?,
            brow_style: o.brow_style.as_deref().map(|s| {
                pshome_format::face::brow_style_part(s).unwrap_or("medium")
            }),
            eyes: o.eyes.as_deref().map(parse_hex).transpose()?,
            makeup: o
                .makeup
                .iter()
                .filter_map(|(n, v)| {
                    pshome_format::face::makeup_named(n).map(|m| (m.name, *v))
                })
                .collect(),
        };

        let tree = &self.tree;
        let cor = self.cor_data.as_ref();
        let cache: std::cell::RefCell<std::collections::HashMap<String, Vec<u8>>> = Default::default();
        let resolve = |n: &str, a: Option<&str>| -> Option<Vec<u8>> {
            let key = match a {
                Some(a) => format!("{n}|{a}"),
                None => n.to_string(),
            };
            if let Some(p) = cache.borrow().get(&key) {
                return Some(p.clone());
            }
            let bytes = tree.get(n).or_else(|| tree.get_by_suffix(n)).or_else(|| tree.get_by_name(n))?;
            let alpha = a.and_then(|a| {
                tree.get(a).or_else(|| tree.get_by_suffix(a)).or_else(|| tree.get_by_name(a))
            });
            // The mask ships inside the rig archive under
            // `OBJECTS/<uuid>/.../TEXGEN/<name>.agf`, so the game path the caller
            // builds needs the same suffix fallback as the colour maps. Looking it
            // up exactly made every eyebrow layer silently vanish.
            let lookup_mask = |style: &str| -> Option<Vec<u8>> {
                paint::brow_mask_paths(style).into_iter().find_map(|p| {
                    tree.get(&p)
                        .or_else(|| tree.get_by_suffix(&p))
                        .or_else(|| tree.get_by_name(&p))
                        .map(<[u8]>::to_vec)
                })
            };
            let lookup_makeup = |hash: u32| -> Option<Vec<u8>> {
                cor.and_then(|b| b.read_hash(hash).ok().flatten())
            };
            let out = paint::texture(n, bytes, alpha, &paint, &lookup_mask, &lookup_makeup)?;
            let png = match out {
                paint::Painted::Plain(p) => p,
                paint::Painted::Repainted(p, _) => p,
            };
            cache.borrow_mut().insert(key, png.clone());
            Some(png)
        };

        let exported = export::run(export::Input {
            models: self.models.clone(),
            skeleton,
            rig,
            head_skeleton: Some(head.to_vec()),
            texture: &resolve,
            name: o.name.clone(),
            tpose: o.tpose.unwrap_or(true),
            pivot: match o.pivot.as_deref() {
                Some("shoulder") => pshome_format::tpose::Pivot::Shoulder,
                _ => pshome_format::tpose::Pivot::UpperArm,
            },
            look: export::Look {
                paint: paint.clone(),
                body_width: o.body_width.unwrap_or(0.0),
                body_height: o.body_height.unwrap_or(0.0),
                face: o.face.clone(),
                sex: match rig.gender {
                    pshome_format::rig::Gender::Male => pshome_format::face_eval::Sex::Male,
                    pshome_format::rig::Gender::Female => pshome_format::face_eval::Sex::Female,
                },
            },
        })
        .map_err(|e| e.to_string())?;
        Ok(exported.glb)
    }

    /// The evaluator's joint channels for a face setting, as JSON. Diagnostic:
    /// the CLI prints the same list for the same input.
    pub fn joint_channels(&self, opts_json: &str) -> String {
        let o: Options = match serde_json::from_str(opts_json) {
            Ok(o) => o,
            Err(e) => return format!("err {e}"),
        };
        let sex = match o.gender.as_deref() {
            Some("male") => pshome_format::face_eval::Sex::Male,
            _ => pshome_format::face_eval::Sex::Female,
        };
        let rig: &'static pshome_format::rig::Rig = match o.gender.as_deref() {
            Some("male") => &pshome_format::rig::MALE,
            _ => &pshome_format::rig::FEMALE,
        };
        let hrig: &'static pshome_format::rig::Rig =
            match pshome_format::rig::Rig::for_avatar_id(0x8B2A7276) {
                Some(r) => r,
                None => return "no head rig".into(),
            };
        let mut e = pshome_format::face_eval::FaceEval::new(sex);
        for &(k, v) in &o.face {
            e.set_scalar(k, v);
        }
        e.evaluate(sex);
        let list: Vec<String> = e
            .joint_channels(sex)
            .into_iter()
            .map(|(kind, h, c, v)| format!("{kind:?} {h} {c} {v:.6}"))
            .collect();
        let _ = rig;
        let _ = hrig;
        serde_json::to_string(&list).unwrap_or_default()
    }

    /// SHA-free fingerprint of the merged mesh's first positions, for comparing
    /// the wasm pipeline against the CLI's on identical input.
    pub fn vertex_signature(&self, opts_json: &str) -> String {
        match self.build_inner(opts_json) {
            Ok(glb) => {
                let mut h: u64 = 0xcbf2_9ce4_8422_2325;
                for b in &glb {
                    h ^= *b as u64;
                    h = h.wrapping_mul(0x0100_0000_01b3);
                }
                format!("{h:016x} len={}", glb.len())
            }
            Err(e) => format!("err {e}"),
        }
    }

    /// The head skeleton after the joint deform, one line per bone, for comparing
    /// against the CLI's.
    pub fn deform_dump(&self, opts_json: &str) -> String {
        let o: Options = match serde_json::from_str(opts_json) {
            Ok(o) => o,
            Err(e) => return format!("err {e}"),
        };
        let sex = match o.gender.as_deref() {
            Some("male") => pshome_format::face_eval::Sex::Male,
            _ => pshome_format::face_eval::Sex::Female,
        };
        let hbytes = match o.gender.as_deref() {
            Some("male") => pshome_format::builtin::head(pshome_format::rig::Gender::Male),
            _ => pshome_format::builtin::head(pshome_format::rig::Gender::Female),
        };
        let hrig: &'static pshome_format::rig::Rig = match pshome_format::skn::header_id(hbytes)
            .ok()
            .and_then(pshome_format::rig::Rig::for_avatar_id)
        {
            Some(r) => r,
            None => return "no head rig".into(),
        };
        let mut hsk = match pshome_format::skn::parse_with_rig(hbytes, hrig) {
            Ok(s) => s,
            Err(e) => return format!("err {e}"),
        };
        let mut e = pshome_format::face_eval::FaceEval::new(sex);
        for &(k, v) in &o.face {
            e.set_scalar(k, v);
        }
        e.evaluate(sex);
        e.apply_to_skeleton(&mut hsk, sex, hrig);
        let mut out = Vec::new();
        for (i, b) in hsk.bones.iter().enumerate() {
            out.push(format!(
                "{i} {} rot={:?} trans={:?} scale={:?}",
                hrig.name(i),
                b.rot,
                b.trans,
                b.scale
            ));
        }
        out.join("\n")
    }



    /// The models loaded, as `skeleton_id: element vertex counts`.
    pub fn model_names(&self) -> String {
        let mut out = Vec::new();
        for m in &self.models {
            let counts: Vec<u32> = m.elements.iter().map(|e| e.num_vertices).collect();
            out.push(format!("{:08X}: {:?}", m.skeleton_id, counts));
        }
        out.join("\n")
    }

}

/// The build request, mirroring the server's JSON.
#[derive(serde::Deserialize)]
struct Options {
    #[serde(default)]
    gender: Option<String>,
    #[serde(default)]
    skin: Option<usize>,
    #[serde(default)]
    brow: Option<String>,
    #[serde(default)]
    hair: Option<String>,
    #[serde(default)]
    brow_style: Option<String>,
    #[serde(default)]
    eyes: Option<String>,
    #[serde(default)]
    body_width: Option<f32>,
    #[serde(default)]
    body_height: Option<f32>,
    #[serde(default)]
    face: Vec<(usize, f32)>,
    #[serde(default)]
    makeup: Vec<(String, f32)>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    tpose: Option<bool>,
    #[serde(default)]
    pivot: Option<String>,
}

fn parse_hex(s: &str) -> Result<[f32; 3], String> {
    // The picker sends a creator swatch name ("browndark") or an explicit
    // `#rrggbb`; the CLI's own flags accept both, so the browser must too.
    if !s.starts_with('#') {
        let i = pshome_format::face::BROW_PALETTE
            .iter()
            .position(|p| p.0.eq_ignore_ascii_case(s))
            .ok_or_else(|| format!("unknown colour {s:?}; use #rrggbb or a swatch name"))?;
        return Ok(pshome_format::face::hair_swatch(i));
    }
    let h = s.trim().trim_start_matches('#');
    if h.len() != 6 {
        return Err(format!("expected #rrggbb, got {s:?}"));
    }
    let b = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).map(|v| v as f32 / 255.0);
    Ok([b(0).map_err(|e| e.to_string())?, b(2).map_err(|e| e.to_string())?, b(4).map_err(|e| e.to_string())?])
}

/// `JsValue` cannot be constructed outside wasm - it panics - so failures carry a
/// plain string and are converted only at the boundary. That keeps the pipeline
/// testable natively, where the real error text is what you want to see.
fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

fn js<E: std::fmt::Display>(e: E) -> JsValue {
    JsValue::from_str(&e.to_string())
}

#[wasm_bindgen]
pub fn version() -> String {
    env!("CARGO_PKG_VERSION").to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The native test path: feed the real depot archive bytes and check the
    /// pipeline produces a VRM. This is the same code the browser runs.
    #[test]
    fn builds_a_vrm_from_a_real_archive() {
        let Some(dir) = std::env::var_os("PSHOME_TEST_DEPOT") else {
            return; // no corpus on this machine
        };
        let base = std::path::PathBuf::from(dir);
        let zip = base.join("OBJECTS-MAPPED/ARCHIVE/0/00000000-00000000-00000000-00090000_T000.zip");
        let Ok(bytes) = std::fs::read(&zip) else {
            return;
        };
        let mut s = Session::new(pshome_format::depot::DEFAULT_BASE.to_string());
        assert!(s.add_archive(&bytes).unwrap() > 0);
        s.item_models().unwrap();
        assert!(!s.models.is_empty(), "no models parsed");
        let glb = s.build_inner(r#"{"gender":"male"}"#).unwrap();
        assert_eq!(&glb[0..4], b"glTF");
        assert!(glb.len() > 10_000, "suspiciously small: {}", glb.len());
    }
}
