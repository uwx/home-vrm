//! Minimal GLB (binary glTF 2.0) writer.
//!
//! Scope: one mesh, one primitive per MDL element, optional skinning, optional
//! embedded PNG textures. No VRM extension yet — that is M2.
//!
//! The only useful definition of correct for a binary container is that it loads
//! in a real viewer, so the writer keeps to the spec tightly:
//!
//! * bufferView targets are set (`ARRAY_BUFFER` / `ELEMENT_ARRAY_BUFFER`);
//! * every view starts on a 4-byte boundary;
//! * `byteStride` appears **only** on vertex-attribute views, since the spec
//!   forbids it on index and matrix views;
//! * `POSITION` carries `min`/`max`, which glTF requires for skinned meshes;
//! * `JOINTS_0` is `u8` VEC4 and `WEIGHTS_0` is `f32` VEC4, renormalised,
//!   because MDL stores 4 indices but only 3 weights.

use std::collections::HashMap;

use crate::mdl::{attr, Element, Mdl};
use crate::pose::Pose;
use crate::rig::Rig;
use crate::skn::Skeleton;

const ARRAY_BUFFER: u32 = 34962;
const ELEMENT_ARRAY_BUFFER: u32 = 34963;
const FLOAT: u32 = 5126;
const UNSIGNED_BYTE: u32 = 5121;
const UNSIGNED_SHORT: u32 = 5123;

/// Texture semantic hashes, from `Home.Model.Load.dll`'s name table.
mod tex_semantic {
    pub const COLOUR_MAP: u32 = 0x64C2_4DD8;
    pub const NORMAL_MAP: u32 = 0xCA02_FDF9;
    pub const ALPHA_MAP: u32 = 0xBFD1_3240;
}

/// Escape a string for embedding in JSON.
fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

/// Supplies PNG bytes for an MDL texture filename, or `None` if unavailable.
///
/// The second argument is the material's separate alpha map, when it has one
/// (hair): the returned PNG must carry that coverage in its alpha channel, because
/// glTF reads alpha only from the base colour texture. It is `None` for every
/// other texture.
///
/// Kept as a callback so this crate never touches the filesystem and stays
/// usable from WASM.
pub type TextureResolver<'a> = &'a dyn Fn(&str, Option<&str>) -> Option<Vec<u8>>;

/// Pack a model's per-vertex weights into glTF's four-wide, normalised form.
///
/// A model stores `per_vertex` weights per vertex — 3 for most (`x11y11z10`), 2 for
/// version `0x101` models such as the hair — but always 4 bone indices. Only the
/// stored weights count; the remaining glTF slots are zero. Reading a fixed three
/// would, for a 2-weight model, take the *next vertex's* first weight as this
/// vertex's third.
pub(crate) fn pack_weights(data: &[f32], per_vertex: usize, nv: usize) -> Vec<f32> {
    let take = per_vertex.min(4);
    let mut out = Vec::with_capacity(nv * 4);
    for i in 0..nv {
        let base = i * per_vertex;
        let mut w = [0f32; 4];
        let mut ok = take > 0;
        for k in 0..take {
            match data.get(base + k) {
                Some(v) => w[k] = v.max(0.0),
                None => ok = false,
            }
        }
        let s: f32 = w.iter().sum();
        if ok && s > 1e-6 {
            out.extend_from_slice(&[w[0] / s, w[1] / s, w[2] / s, w[3] / s]);
        } else {
            out.extend_from_slice(&[1.0, 0.0, 0.0, 0.0]);
        }
    }
    out
}

#[cfg(test)]
mod weight_tests {
    use super::pack_weights;

    #[test]
    fn three_weights_are_normalised_into_the_first_three_slots() {
        let w = pack_weights(&[0.5, 0.25, 0.25], 3, 1);
        assert_eq!(w, vec![0.5, 0.25, 0.25, 0.0]);
    }

    /// A 2-weight model must not borrow the next vertex's first weight as a third.
    #[test]
    fn two_weight_models_do_not_read_across_vertices() {
        // Vertex 0 is [0.75, 0.25]; vertex 1 is [1.0, 0.0].
        let w = pack_weights(&[0.75, 0.25, 1.0, 0.0], 2, 2);
        assert_eq!(&w[0..4], &[0.75, 0.25, 0.0, 0.0], "vertex 0");
        assert_eq!(&w[4..8], &[1.0, 0.0, 0.0, 0.0], "vertex 1");
    }

    #[test]
    fn four_weights_are_all_kept() {
        let w = pack_weights(&[0.4, 0.3, 0.2, 0.1], 4, 1);
        for (g, e) in w.iter().zip([0.4, 0.3, 0.2, 0.1]) {
            assert!((g - e).abs() < 1e-6, "{w:?}");
        }
    }

    #[test]
    fn unweighted_or_truncated_vertices_fall_back_to_the_first_bone() {
        assert_eq!(pack_weights(&[0.0, 0.0, 0.0], 3, 1), vec![1.0, 0.0, 0.0, 0.0]);
        // Second vertex is cut off mid-weights.
        let w = pack_weights(&[1.0, 0.0, 0.0, 0.5], 3, 2);
        assert_eq!(&w[4..8], &[1.0, 0.0, 0.0, 0.0]);
    }
}

struct Builder {
    bin: Vec<u8>,
    views: Vec<String>,
    accessors: Vec<String>,
    images: Vec<String>,
    textures: Vec<String>,
    materials: Vec<String>,
    /// filename -> texture index, to avoid embedding one image repeatedly.
    tex_cache: HashMap<String, usize>,
    /// Set when any material emits `KHR_materials_unlit`.
    uses_unlit: bool,
}

impl Builder {
    fn new() -> Self {
        Self {
            bin: Vec::new(),
            views: Vec::new(),
            accessors: Vec::new(),
            images: Vec::new(),
            textures: Vec::new(),
            materials: Vec::new(),
            tex_cache: HashMap::new(),
            uses_unlit: false,
        }
    }

    fn pad4(&mut self) {
        while self.bin.len() % 4 != 0 {
            self.bin.push(0);
        }
    }

    /// Append a bufferView over the bytes already in `bin`, then an accessor
    /// over the whole view. Returns the accessor index.
    fn push_view_accessor(
        &mut self,
        start: usize,
        len: usize,
        target: u32,
        component_type: u32,
        type_str: &str,
        count: usize,
        normalized: bool,
        min: Option<[f32; 3]>,
        max: Option<[f32; 3]>,
    ) -> usize {
        let view_index = self.views.len();
        let mut v = format!(r#"{{"buffer":0,"byteOffset":{},"byteLength":{}"#, start, len);
        if target == ARRAY_BUFFER && count > 0 {
            v.push_str(&format!(r#","byteStride":{}"#, len / count));
            v.push_str(&format!(r#","target":{target}"#));
        } else if target != 0 {
            v.push_str(&format!(r#","target":{target}"#));
        }
        v.push('}');
        self.views.push(v);

        let acc_index = self.accessors.len();
        let mut a = format!(
            r#"{{"bufferView":{},"byteOffset":0,"componentType":{},"count":{},"type":"{}""#,
            view_index, component_type, count, type_str
        );
        if normalized {
            a.push_str(r#","normalized":true"#);
        }
        if let (Some(min), Some(max)) = (min, max) {
            a.push_str(&format!(
                r#","min":[{},{},{}],"max":[{},{},{}]"#,
                fmt(min[0]), fmt(min[1]), fmt(min[2]),
                fmt(max[0]), fmt(max[1]), fmt(max[2])
            ));
        }
        a.push('}');
        self.accessors.push(a);
        acc_index
    }

    fn push_f32(&mut self, vals: &[f32], comps: usize) -> usize {
        self.pad4();
        let start = self.bin.len();
        for v in vals {
            self.bin.extend_from_slice(&v.to_le_bytes());
        }
        let len = self.bin.len() - start;
        let count = vals.len() / comps.max(1);
        let ty = match comps {
            1 => "SCALAR",
            2 => "VEC2",
            3 => "VEC3",
            4 => "VEC4",
            _ => "SCALAR",
        };
        self.push_view_accessor(start, len, ARRAY_BUFFER, FLOAT, ty, count, false, None, None)
    }

    fn push_u8x4(&mut self, vals: &[u8]) -> usize {
        self.pad4();
        let start = self.bin.len();
        self.bin.extend_from_slice(vals);
        let len = self.bin.len() - start;
        self.push_view_accessor(start, len, ARRAY_BUFFER, UNSIGNED_BYTE, "VEC4", vals.len() / 4, false, None, None)
    }

    fn push_u16_indices(&mut self, vals: &[u16]) -> usize {
        self.pad4();
        let start = self.bin.len();
        for v in vals {
            self.bin.extend_from_slice(&v.to_le_bytes());
        }
        let len = self.bin.len() - start;
        self.push_view_accessor(start, len, ELEMENT_ARRAY_BUFFER, UNSIGNED_SHORT, "SCALAR", vals.len(), false, None, None)
    }

    /// Embed a PNG and return a texture index (creating an image + sampler once).
    fn push_texture(&mut self, key: &str, png: Vec<u8>) -> usize {
        if let Some(i) = self.tex_cache.get(key) {
            return *i;
        }
        self.pad4();
        let start = self.bin.len();
        self.bin.extend_from_slice(&png);
        let len = self.bin.len() - start;
        // Image bufferViews must not carry a target.
        let view_index = self.views.len();
        self.views.push(format!(
            r#"{{"buffer":0,"byteOffset":{},"byteLength":{}}}"#,
            start, len
        ));
        let image_index = self.images.len();
        // A merged colour+alpha texture is keyed "colour|alpha"; name it after the colour.
        let name = key.split('|').next().unwrap_or(key);
        let base = name.rsplit(['\\', '/']).next().unwrap_or(name);
        self.images.push(format!(
            r#"{{"bufferView":{},"mimeType":"image/png","name":"{}"}}"#,
            view_index,
            json_escape(base)
        ));
        let tex_index = self.textures.len();
        self.textures.push(format!(r#"{{"sampler":0,"source":{}}}"#, image_index));
        self.tex_cache.insert(key.to_string(), tex_index);
        tex_index
    }
}

/// Format a float for JSON without emitting `inf`/`NaN` tokens.
fn fmt(v: f32) -> String {
    if !v.is_finite() {
        return "0".into();
    }
    let s = format!("{v}");
    if s.contains(['e', 'E']) { format!("{v:.7}") } else { s }
}

fn positions(e: &Element) -> Option<Vec<f32>> {
    let s = e.stream(attr::POSITION)?;
    if s.components_per_vertex() != 3 {
        return None;
    }
    Some(s.data.clone())
}

fn scaled_xyz(s: &crate::mdl::Stream) -> Option<Vec<f32>> {
    let c = s.components_per_vertex();
    if c < 3 {
        return None;
    }
    let mut out = Vec::with_capacity(s.data.len() / c * 3);
    for chunk in s.data.chunks_exact(c) {
        out.extend_from_slice(&chunk[..3]);
    }
    Some(out)
}

/// Build a GLB without textures.
pub fn build(mdl: &Mdl, skel: Option<(&Skeleton, &Rig, &Pose)>) -> Vec<u8> {
    build_with(mdl, skel, None)
}

/// Build a GLB, optionally embedding textures resolved from MDL filenames.
pub fn build_with(
    mdl: &Mdl,
    skel: Option<(&Skeleton, &Rig, &Pose)>,
    resolve: Option<TextureResolver<'_>>,
) -> Vec<u8> {
    build_full(mdl, skel, resolve, None)
}

/// Build a GLB with an optional `VRMC_vrm` extension object.
///
/// `vrm` is the serialised value of `extensions.VRMC_vrm`; when present the
/// document also declares `extensionsUsed`.
pub fn build_full(
    mdl: &Mdl,
    skel: Option<(&Skeleton, &Rig, &Pose)>,
    resolve: Option<TextureResolver<'_>>,
    vrm: Option<&str>,
) -> Vec<u8> {
    let mut b = Builder::new();
    let mut prims: Vec<String> = Vec::new();

    for e in &mdl.elements {
        let Some(pos) = positions(e) else { continue };
        let Some(tris) = e.triangles() else { continue };
        if tris.is_empty() {
            continue;
        }

        let mut min = [f32::INFINITY; 3];
        let mut max = [f32::NEG_INFINITY; 3];
        for p in pos.chunks_exact(3) {
            for k in 0..3 {
                min[k] = min[k].min(p[k]);
                max[k] = max[k].max(p[k]);
            }
        }

        let mut attrs = Vec::new();
        b.pad4();
        let start = b.bin.len();
        for v in &pos {
            b.bin.extend_from_slice(&v.to_le_bytes());
        }
        let len = b.bin.len() - start;
        let pos_acc = b.push_view_accessor(
            start, len, ARRAY_BUFFER, FLOAT, "VEC3", pos.len() / 3, false, Some(min), Some(max),
        );
        attrs.push(format!(r#""POSITION":{pos_acc}"#));

        if let Some(s) = e.stream(attr::NORMAL) {
            if let Some(n) = scaled_xyz(s) {
                let acc = b.push_f32(&n, 3);
                attrs.push(format!(r#""NORMAL":{acc}"#));
            }
        }
        if let Some(s) = e.stream(attr::TEXCOORD) {
            let c = s.components_per_vertex();
            if c >= 2 {
                let mut uv = Vec::with_capacity(s.data.len() / c * 2);
                for chunk in s.data.chunks_exact(c) {
                    uv.extend_from_slice(&chunk[..2]);
                }
                let acc = b.push_f32(&uv, 2);
                attrs.push(format!(r#""TEXCOORD_0":{acc}"#));
            }
        }

        if skel.is_some() {
            if let (Some(ji), Some(wi)) = (e.stream(attr::BLEND_INDICES), e.stream(attr::BLEND_WEIGHTS)) {
                let nv = e.num_vertices as usize;
                let mut joints = Vec::with_capacity(nv * 4);
                for i in 0..nv {
                    let base = i * 4;
                    if base + 4 <= ji.data.len() {
                        for k in 0..4 {
                            joints.push(ji.data[base + k] as u8);
                        }
                    } else {
                        joints.extend_from_slice(&[0, 0, 0, 0]);
                    }
                }
                let weights = pack_weights(&wi.data, wi.components_per_vertex(), nv);
                let ja = b.push_u8x4(&joints);
                let wa = b.push_f32(&weights, 4);
                attrs.push(format!(r#""JOINTS_0":{ja}"#));
                attrs.push(format!(r#""WEIGHTS_0":{wa}"#));
            }
        }

        // Material for this element, if the model carries one.
        //
        // Elements reference the material by its *instance* hash, not the base
        // material hash: every avatar element shares base `0x1CA1FF20`
        // ("default") while carrying a distinct instance hash.
        let mut mat_ref = String::new();
        let mat = match e.explicit_material {
            Some(i) => mdl.materials.get(i),
            None => mdl
                .materials
                .iter()
                .find(|m| m.instance_hash == e.material_hash),
        };
        if let Some(mat) = mat {
            let mut colour: Option<&str> = None;
            let mut normal: Option<&str> = None;
            let mut alpha: Option<&str> = None;
            for (h, t) in mat.texture_hashes.iter().zip(mat.textures.iter()) {
                match *h {
                    tex_semantic::COLOUR_MAP => colour = Some(&t.filename),
                    tex_semantic::NORMAL_MAP => normal = Some(&t.filename),
                    tex_semantic::ALPHA_MAP => alpha = Some(&t.filename),
                    _ => {}
                }
            }
            // Fallback: PS Home names colour maps `_D` (diffuse) or `_C` (colour).
            if colour.is_none() {
                colour = mat
                    .textures
                    .iter()
                    .map(|t| t.filename.as_str())
                    .find(|f| {
                        let u = f.to_ascii_uppercase();
                        u.contains("_D.") || u.contains("_C.")
                    });
            }

            // The colour map carries the alpha map's coverage when there is one, so
            // it is cached under both names.
            let base = resolve.zip(colour).and_then(|(r, f)| {
                let key = match alpha {
                    Some(a) => format!("{f}|{a}"),
                    None => f.to_string(),
                };
                r(f, alpha).map(|png| b.push_texture(&key, png))
            });
            let nrm = resolve
                .zip(normal)
                .and_then(|(r, f)| r(f, None).map(|png| b.push_texture(f, png)));

            // With an alpha map the coverage is real and the material is a cut-out
            // (see `MaterialSpec::alpha_with_map`); otherwise render state decides.
            let spec = crate::material::spec(mat);
            let alpha_mode = spec.alpha_with_map(alpha.is_some());

            let mut m = String::from("{");
            let mut pbr = format!(
                r#""pbrMetallicRoughness":{{"metallicFactor":{},"roughnessFactor":{}"#,
                fmt(spec.metallic),
                fmt(spec.roughness)
            );
            if let Some(ti) = base {
                pbr.push_str(&format!(r#","baseColorTexture":{{"index":{ti}}}"#));
            }
            pbr.push('}');
            m.push_str(&pbr);
            if let Some(ti) = nrm {
                m.push_str(&format!(r#","normalTexture":{{"index":{ti}}}"#));
            }
            if spec.emissive {
                m.push_str(r#","emissiveFactor":[1,1,1]"#);
            }
            match alpha_mode {
                crate::material::AlphaMode::Opaque => {}
                crate::material::AlphaMode::Mask(cutoff) => {
                    m.push_str(&format!(r#","alphaMode":"MASK","alphaCutoff":{}"#, fmt(cutoff)));
                }
                crate::material::AlphaMode::Blend => {
                    // Note the doubled quote: a raw string `r#"..."#` would
                    // otherwise consume the closing quote of the JSON value as
                    // its own delimiter.
                    m.push_str(r#","alphaMode":"BLEND""#);
                }
            }
            if spec.double_sided {
                m.push_str(r#","doubleSided":true"#);
            }
            if spec.unlit {
                m.push_str(r#","extensions":{"KHR_materials_unlit":{}}"#);
                b.uses_unlit = true;
            }
            m.push('}');
            let mi = b.materials.len();
            b.materials.push(m);
            mat_ref = format!(r#","material":{mi}"#);
        }

        let ia = b.push_u16_indices(&tris);
        prims.push(format!(
            r#"{{"attributes":{{{}}},"indices":{}{},"mode":4}}"#,
            attrs.join(","),
            ia,
            mat_ref
        ));
    }

    // ---- nodes ------------------------------------------------------------
    let mut nodes: Vec<String> = Vec::new();
    let mut scene_root: Vec<String> = Vec::new();
    let mut has_skin = false;

    if let Some((sk, rig, pose)) = skel {
        let nb = sk.bones.len().min(rig.len());
        for i in 0..nb {
            let x = sk.bones[i];
            let mut children: Vec<String> = Vec::new();
            for j in 0..nb {
                if rig.parent(j) == Some(i) {
                    children.push(j.to_string());
                }
            }
            let mut node = format!(
                r#"{{"name":"{}","translation":[{},{},{}],"rotation":[{},{},{},{}]"#,
                rig.name(i),
                fmt(x.trans[0]), fmt(x.trans[1]), fmt(x.trans[2]),
                fmt(x.rot[0]), fmt(x.rot[1]), fmt(x.rot[2]), fmt(x.rot[3])
            );
            if !children.is_empty() {
                node.push_str(&format!(r#","children":[{}]"#, children.join(",")));
            }
            node.push('}');
            nodes.push(node);
        }

        b.pad4();
        let start = b.bin.len();
        for i in 0..nb {
            for col in pose.inverse_bind(i) {
                for v in col {
                    b.bin.extend_from_slice(&v.to_le_bytes());
                }
            }
        }
        let len = b.bin.len() - start;
        let ibm = b.push_view_accessor(start, len, 0, FLOAT, "MAT4", nb, false, None, None);
        let joints: Vec<String> = (0..nb).map(|i| i.to_string()).collect();
        has_skin = true;
        nodes.push(format!(
            r#"__SKIN__{{"joints":[{}],"inverseBindMatrices":{}}}"#,
            joints.join(","),
            ibm
        ));
        for i in 0..nb {
            if rig.parent(i).is_none() {
                scene_root.push(i.to_string());
            }
        }
    }

    let mesh_node = nodes.iter().filter(|n| !n.starts_with("__SKIN__")).count();
    // A mesh node must *reference* the skin, otherwise the mesh is unskinned and
    // importers bind nothing: glTF declares `skins` globally but skinning only
    // applies to nodes that name one.
    if has_skin {
        nodes.push(r#"{"mesh":0,"skin":0}"#.to_string());
    } else {
        nodes.push(r#"{"mesh":0}"#.to_string());
    }
    scene_root.push(mesh_node.to_string());

    let skin = if has_skin {
        nodes
            .iter()
            .find(|n| n.starts_with("__SKIN__"))
            .cloned()
            .map(|s| s.trim_start_matches("__SKIN__").to_string())
    } else {
        None
    };
    nodes.retain(|n| !n.starts_with("__SKIN__"));

    b.pad4();
    let bin = std::mem::take(&mut b.bin);

    let mut json = String::new();
    json.push_str(r#"{"asset":{"version":"2.0","generator":"pshome-vrm"},"#);
    json.push_str(&format!(r#""scene":0,"scenes":[{{"nodes":[{}]}}],"#, scene_root.join(",")));
    json.push_str(&format!(r#""nodes":[{}],"#, nodes.join(",")));
    json.push_str(&format!(r#""meshes":[{{"primitives":[{}]}}],"#, prims.join(",")));
    if !b.materials.is_empty() {
        json.push_str(&format!(r#""materials":[{}],"#, b.materials.join(",")));
    }
    if !b.textures.is_empty() {
        json.push_str(r#""samplers":[{"magFilter":9729,"minFilter":9987,"wrapS":10497,"wrapT":10497}],"#);
        json.push_str(&format!(r#""textures":[{}],"#, b.textures.join(",")));
        json.push_str(&format!(r#""images":[{}],"#, b.images.join(",")));
    }
    json.push_str(&format!(r#""accessors":[{}],"#, b.accessors.join(",")));
    json.push_str(&format!(r#""bufferViews":[{}],"#, b.views.join(",")));
    if let Some(s) = skin {
        json.push_str(&format!(r#""skins":[{s}],"#));
    }
    json.push_str(&format!(r#""buffers":[{{"byteLength":{}}}]}}"#, bin.len()));

    // Extension bookkeeping must land at the document root, after `buffers`.
    let mut used: Vec<&str> = Vec::new();
    if b.uses_unlit {
        used.push("KHR_materials_unlit");
    }
    if vrm.is_some() {
        used.push("VRMC_vrm");
    }
    if !used.is_empty() {
        let tail = json.pop(); // '}'
        debug_assert_eq!(tail, Some('}'));
        let list: Vec<String> = used.iter().map(|s| format!("\"{s}\"")).collect();
        json.push_str(&format!(r#","extensionsUsed":[{}]"#, list.join(",")));
        if let Some(v) = vrm {
            json.push_str(&format!(r#","extensions":{{"VRMC_vrm":{v}}}"#));
        }
        json.push('}');
    }

    // Self-check: the JSON is assembled by string concatenation, which has
    // already produced one unterminated string that shipped a corrupt GLB.
    // Parsing our own output turns that class of bug into an immediate failure.
    debug_assert!(
        serde_json::from_str::<serde_json::Value>(&json).is_ok(),
        "GLB JSON is malformed: {}",
        &json[..json.len().min(400)]
    );

    let mut json_bytes = json.into_bytes();
    while json_bytes.len() % 4 != 0 {
        json_bytes.push(b' ');
    }
    let total = 12 + 8 + json_bytes.len() + 8 + bin.len();
    let mut out = Vec::with_capacity(total);
    out.extend_from_slice(b"glTF");
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&(total as u32).to_le_bytes());
    out.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(b"JSON");
    out.extend_from_slice(&json_bytes);
    out.extend_from_slice(&(bin.len() as u32).to_le_bytes());
    out.extend_from_slice(b"BIN\0");
    out.extend_from_slice(&bin);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn float_formatting_is_json_safe() {
        assert_eq!(fmt(0.0), "0");
        assert_eq!(fmt(-0.5), "-0.5");
        assert_eq!(fmt(f32::NAN), "0");
        for v in [1e-9f32, -1e-9, 1.788, -0.563_342_3, 65504.0, 1e-20] {
            let s = fmt(v);
            assert!(!s.contains("inf") && !s.contains("NaN"), "{s}");
            let back: f32 = s.parse().unwrap_or_else(|_| panic!("{s} not a number"));
            assert!((back - v).abs() <= v.abs() * 1e-6 + 1e-12, "{v} -> {s} -> {back}");
        }
    }
}
