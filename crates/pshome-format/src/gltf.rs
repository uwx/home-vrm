//! Minimal GLB (binary glTF 2.0) writer.
//!
//! Scope: one mesh, one primitive per MDL element, optional skinning, optional
//! embedded PNG textures, optional live morph targets and the `VRMC_vrm`
//! extension that binds them to expressions.
//!
//! The only useful definition of correct for a binary container is that it loads
//! in a real viewer, so the writer keeps to the spec tightly:
//!
//! * bufferView targets are set (`ARRAY_BUFFER` / `ELEMENT_ARRAY_BUFFER`);
//! * every view starts on a 4-byte boundary;
//! * `byteStride` appears **only** on vertex-attribute views, since the spec
//!   forbids it on index and matrix views;
//! * `POSITION` carries `min`/`max`, which glTF requires for skinned meshes;
//! * every primitive of the mesh declares the same morph targets, in the same
//!   order, because a VRM expression binds a target by mesh-wide index;
//! * `JOINTS_0` is `u8` VEC4 and `WEIGHTS_0` is `f32` VEC4, renormalised,
//!   because MDL stores 4 indices but only 3 weights.

use std::collections::HashMap;

use crate::mdl::{attr, Element, Mdl};
use crate::pose::Pose;
use crate::rig::Rig;
use crate::skn::Skeleton;
use crate::vrm;

const ARRAY_BUFFER: u32 = 34962;
const ELEMENT_ARRAY_BUFFER: u32 = 34963;
const FLOAT: u32 = 5126;
const UNSIGNED_BYTE: u32 = 5121;
const UNSIGNED_SHORT: u32 = 5123;
const UNSIGNED_INT: u32 = 5125;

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

    /// Append a POSITION morph target and return its accessor index.
    ///
    /// Sparse is the right encoding here: a target moves a few hundred of the
    /// head's vertices, so a dense VEC3 per vertex would be megabytes of zeros
    /// per target. Deltas are sorted because the spec requires strictly
    /// increasing sparse indices, and the base is left undefined — that means
    /// zero-initialised, so no base buffer is needed either.
    ///
    /// A target that moves nothing gets an accessor with no buffer view at all:
    /// still one entry per primitive, as glTF demands, and zero bytes on disk.
    fn push_morph_positions(&mut self, deltas: &[(u32, [f32; 3])], nv: usize) -> usize {
        let mut d: Vec<(u32, [f32; 3])> = deltas
            .iter()
            .copied()
            .filter(|(v, delta)| {
                // glTF forbids non-finite morph data, and a delta that moves
                // nothing is indistinguishable from an omitted one.
                (*v as usize) < nv
                    && delta.iter().all(|c| c.is_finite())
                    && delta.iter().any(|c| *c != 0.0)
            })
            .collect();
        d.sort_by_key(|(v, _)| *v);
        // Duplicate indices would violate the "strictly increasing" rule; the
        // deltas are additive, so merging them keeps the meaning. `dedup_by`
        // removes its first argument, so the sum lands in the surviving one.
        d.dedup_by(|dup, kept| {
            let same = dup.0 == kept.0;
            if same {
                for k in 0..3 {
                    kept.1[k] += dup.1[k];
                }
            }
            same
        });
        // Cancelling deltas must not leave a sparse entry that does nothing,
        // and a sum can overflow to infinity even from finite parts.
        d.retain(|(_, delta)| delta.iter().any(|c| *c != 0.0) && delta.iter().all(|c| c.is_finite()));

        // Every vertex without a sparse entry reads as zero, so the accessor's
        // bounds must include zero even when every delta pushes one way.
        let mut min = [0f32; 3];
        let mut max = [0f32; 3];
        for (_, delta) in &d {
            for k in 0..3 {
                min[k] = min[k].min(delta[k]);
                max[k] = max[k].max(delta[k]);
            }
        }

        if d.is_empty() {
            let index = self.accessors.len();
            self.accessors.push(format!(
                r#"{{"componentType":{},"count":{},"type":"VEC3","min":[0,0,0],"max":[0,0,0]}}"#,
                FLOAT, nv
            ));
            return index;
        }

        let idx_component = if nv <= u16::MAX as usize { UNSIGNED_SHORT } else { UNSIGNED_INT };
        self.pad4();
        let indices_start = self.bin.len();
        for (v, _) in &d {
            if idx_component == UNSIGNED_SHORT {
                self.bin.extend_from_slice(&(*v as u16).to_le_bytes());
            } else {
                self.bin.extend_from_slice(&v.to_le_bytes());
            }
        }
        let indices_len = self.bin.len() - indices_start;
        let indices_view = self.views.len();
        self.views.push(format!(
            r#"{{"buffer":0,"byteOffset":{},"byteLength":{}}}"#,
            indices_start, indices_len
        ));

        self.pad4();
        let values_start = self.bin.len();
        for (_, delta) in &d {
            for c in delta {
                self.bin.extend_from_slice(&c.to_le_bytes());
            }
        }
        let values_len = self.bin.len() - values_start;
        let values_view = self.views.len();
        self.views.push(format!(
            r#"{{"buffer":0,"byteOffset":{},"byteLength":{}}}"#,
            values_start, values_len
        ));

        let index = self.accessors.len();
        self.accessors.push(format!(
            r#"{{"componentType":{},"count":{},"type":"VEC3","min":[{},{},{}],"max":[{},{},{}],"sparse":{{"count":{},"indices":{{"bufferView":{},"componentType":{}}},"values":{{"bufferView":{}}}}}}}"#,
            FLOAT,
            nv,
            fmt(min[0]), fmt(min[1]), fmt(min[2]),
            fmt(max[0]), fmt(max[1]), fmt(max[2]),
            d.len(),
            indices_view,
            idx_component,
            values_view
        ));
        index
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
pub(crate) fn fmt(v: f32) -> String {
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

/// Live morph targets plus the VRM expressions that drive them.
///
/// `targets` is the mesh's morph-target order: position `i` in the slice is
/// morph target `i` in every primitive, which is how a caller passes its
/// `(hash, index)` pairs. The model's own delta lists are looked up by hash at
/// build time, so elements that carry no delta for a target still get an empty
/// target entry and the primitive counts stay equal.
///
/// Expressions bind by hash too; the writer resolves them against `targets`
/// once the mesh node index is known. Targets the caller does not order here
/// are not exported.
#[derive(Clone, Copy, Debug, Default)]
pub struct Morphs<'a> {
    pub targets: &'a [u32],
    /// Default morph weights, one per target. Missing entries are zero.
    pub weights: &'a [f32],
    pub expressions: &'a [vrm::Expression],
}

impl<'a> Morphs<'a> {
    /// Morph targets in mesh order, all at weight zero, with no expressions.
    pub fn new(targets: &'a [u32]) -> Self {
        Self { targets, weights: &[], expressions: &[] }
    }

    pub fn with_weights(mut self, weights: &'a [f32]) -> Self {
        self.weights = weights;
        self
    }

    pub fn with_expressions(mut self, expressions: &'a [vrm::Expression]) -> Self {
        self.expressions = expressions;
        self
    }
}

/// Turn `(target hash, morph index)` pairs into the hash slice [`Morphs`] wants.
///
/// The slice position must equal the index, because a glTF target is identified
/// solely by its position in the mesh. Reordering here once, instead of at
/// every call site, is what keeps a misordered pair from binding the wrong
/// shape in a viewer. Indices must form a contiguous `0..=max` range: a hole
/// would shift every later target, so it is an error rather than a silent
/// zero.
pub fn order_targets(pairs: &[(u32, usize)]) -> Result<Vec<u32>, String> {
    let Some(max) = pairs.iter().map(|(_, i)| *i).max() else {
        return Ok(Vec::new());
    };
    // A contiguous range of `pairs.len()` slots has max == len - 1; anything
    // larger is a caller bug and must not drive an allocation.
    if max >= pairs.len() {
        return Err(format!(
            "morph target index {max} is outside 0..{}",
            pairs.len()
        ));
    }
    let mut out: Vec<Option<u32>> = vec![None; pairs.len()];
    for &(hash, index) in pairs {
        if out[index].is_some() {
            return Err(format!("morph target index {index} is used twice"));
        }
        out[index] = Some(hash);
    }
    out.into_iter()
        .enumerate()
        .map(|(i, h)| h.ok_or_else(|| format!("morph target index {i} is missing")))
        .collect()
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
    build_full_with(mdl, skel, resolve, vrm, None)
}

/// Build a GLB with morph targets and the `VRMC_vrm` expressions binding them.
///
/// With `morphs` absent this is exactly [`build_full`]: no `targets`, no
/// `weights`, and the extension value untouched.
pub fn build_full_with(
    mdl: &Mdl,
    skel: Option<(&Skeleton, &Rig, &Pose)>,
    resolve: Option<TextureResolver<'_>>,
    vrm: Option<&str>,
    morphs: Option<&Morphs<'_>>,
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
        let mut blend_ref: Option<String> = None;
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
            let mut blend_pass: Option<String> = None;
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
            // Build the blend twin before the mask material is moved into the
            // list, so it can share the same pbr/normal strings.
            blend_pass = if spec.wants_two_pass() && alpha.is_some() {
                let mut bm = String::from("{");
                bm.push_str(&pbr);
                if let Some(ti) = nrm {
                    bm.push_str(&format!(r#","normalTexture":{{"index":{ti}}}"#));
                }
                if spec.emissive {
                    bm.push_str(r#","emissiveFactor":[1,1,1]"#);
                }
                bm.push_str(r#","alphaMode":"BLEND""#);
                if spec.double_sided {
                    bm.push_str(r#","doubleSided":true"#);
                }
                if spec.unlit {
                    bm.push_str(r#","extensions":{"KHR_materials_unlit":{}}"#);
                }
                bm.push('}');
                Some(bm)
            } else {
                None
            };
            let mi = b.materials.len();
            b.materials.push(m);
            mat_ref = format!(r#","material":{mi}"#);
            blend_ref = blend_pass.map(|bm| {
                let bi = b.materials.len();
                b.materials.push(bm);
                format!(r#","material":{bi}"#)
            });
            // The blend pass material, when the render state both tests and
            // blends: same textures and flags, only the alpha mode differs.
            blend_pass = if spec.wants_two_pass() && alpha.is_some() {
                let mut bm = String::from("{");
                bm.push_str(&pbr);
                if let Some(ti) = nrm {
                    bm.push_str(&format!(r#","normalTexture":{{"index":{ti}}}"#));
                }
                if spec.emissive {
                    bm.push_str(r#","emissiveFactor":[1,1,1]"#);
                }
                bm.push_str(r#","alphaMode":"BLEND""#);
                if spec.double_sided {
                    bm.push_str(r#","doubleSided":true"#);
                }
                if spec.unlit {
                    bm.push_str(r#","extensions":{"KHR_materials_unlit":{}}"#);
                }
                bm.push('}');
                Some(bm)
            } else {
                None
            };
        }

        let ia = b.push_u16_indices(&tris);
        // One target entry per caller-supplied target, whether or not this
        // element carries deltas for it: glTF requires the same target count on
        // every primitive of the mesh, and the VRM binds by index.
        let mut morph_targets: Vec<String> = Vec::new();
        if let Some(m) = morphs {
            let nv = pos.len() / 3;
            for &hash in m.targets {
                let deltas = e
                    .blend
                    .iter()
                    .find(|t| t.name_hash == hash)
                    .map(|t| t.deltas.as_slice())
                    .unwrap_or(&[]);
                let acc = b.push_morph_positions(deltas, nv);
                morph_targets.push(format!(r#"{{"POSITION":{acc}}}"#));
            }
        }
        let mut prim = format!(
            r#"{{"attributes":{{{}}},"indices":{}{},"mode":4"#,
            attrs.join(","),
            ia,
            mat_ref
        );
        if !morph_targets.is_empty() {
            prim.push_str(&format!(r#","targets":[{}]"#, morph_targets.join(",")));
        }
        prim.push('}');
        prims.push(prim);

        // Hair both alpha-tests and blends in the game (render state bits 0, 1
        // and 4). glTF allows one alpha mode per material, so the second pass is
        // a second primitive over the same geometry with a BLEND material: the
        // MASK pass writes depth, which fixes back faces drawing over front, and
        // the BLEND pass supplies the soft strand edge the cut-out would spike.
        if let Some(mr) = blend_ref.as_ref() {
            let mut blend_prim = format!(
                r#"{{"attributes":{{{}}},"indices":{}{},"mode":4"#,
                attrs.join(","),
                ia,
                mr
            );
            if !morph_targets.is_empty() {
                blend_prim.push_str(&format!(r#","targets":[{}]"#, morph_targets.join(",")));
            }
            blend_prim.push('}');
            prims.push(blend_prim);
        }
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

    // Default weights are one entry per target, in mesh order; a target the
    // caller gave no weight for starts at zero, as VRM expects.
    let mut mesh = String::from(r#"{"primitives":["#);
    mesh.push_str(&prims.join(","));
    mesh.push(']');
    if let Some(m) = morphs {
        if !m.targets.is_empty() && !prims.is_empty() {
            let w: Vec<String> = (0..m.targets.len())
                .map(|i| fmt(m.weights.get(i).copied().unwrap_or(0.0)))
                .collect();
            mesh.push_str(&format!(r#","weights":[{}]"#, w.join(",")));
            // glTF has no target names, but Blender and friends read the
            // conventional `extras.targetNames`, which is what turns a target
            // into a named shape key instead of an anonymous one.
            let names: Vec<String> = m
                .targets
                .iter()
                .map(|&h| {
                    let n = crate::mdl::blend::name_of(h)
                        .map(str::to_string)
                        .unwrap_or_else(|| format!("{h:08X}"));
                    format!("\"{}\"", json_escape(&n))
                })
                .collect();
            mesh.push_str(&format!(r#","extras":{{"targetNames":[{}]}}"#, names.join(",")));
        }
    }
    mesh.push('}');

    // Expressions bind to the mesh node, whose index is only known now: it
    // follows the bone nodes. The extension value was serialised earlier, so
    // the `expressions` member is rewritten here. Only the writer knows the
    // node index, so any block a caller added provisionally is replaced rather
    // than trusted; with nothing to bind, the member becomes empty.
    let vrm_json: Option<String> = match (vrm, morphs) {
        // Expressions bind a mesh target; without exported targets there is
        // nothing to bind, so the caller's value is left alone.
        (Some(v), Some(m)) if !m.targets.is_empty() && !m.expressions.is_empty() => {
            // No primitive means nothing to bind; an empty block keeps the
            // extension valid instead of pointing at a node index that is not
            // a mesh.
            let e = if prims.is_empty() {
                None
            } else {
                let index_of = |hash: u32| m.targets.iter().position(|&h| h == hash);
                crate::vrm::expressions_json(m.expressions, mesh_node, index_of)
            };
            let e = e.unwrap_or_else(|| "{}".to_string());
            Some(crate::vrm::add_expressions(v, &e))
        }
        (v, _) => v.map(str::to_string),
    };
    let vrm = vrm_json.as_deref();

    let mut json = String::new();
    json.push_str(r#"{"asset":{"version":"2.0","generator":"pshome-vrm"},"#);
    json.push_str(&format!(r#""scene":0,"scenes":[{{"nodes":[{}]}}],"#, scene_root.join(",")));
    json.push_str(&format!(r#""nodes":[{}],"#, nodes.join(",")));
    json.push_str(&format!(r#""meshes":[{mesh}],"#));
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
    use crate::mdl::{BlendTarget, ComponentType, Stream};

    fn json_of(glb: &[u8]) -> serde_json::Value {
        let len = u32::from_le_bytes([glb[12], glb[13], glb[14], glb[15]]) as usize;
        serde_json::from_slice(&glb[20..20 + len]).expect("GLB JSON must parse")
    }

    fn bin_of(glb: &[u8]) -> &[u8] {
        let json_len = u32::from_le_bytes([glb[12], glb[13], glb[14], glb[15]]) as usize;
        let off = 20 + json_len;
        let len = u32::from_le_bytes([glb[off], glb[off + 1], glb[off + 2], glb[off + 3]]) as usize;
        &glb[off + 8..off + 8 + len]
    }

    /// Bytes of one bufferView, as the JSON describes it.
    fn view_bytes<'a>(glb: &'a [u8], j: &serde_json::Value, view: usize) -> &'a [u8] {
        let v = &j["bufferViews"][view];
        let start = v["byteOffset"].as_u64().unwrap() as usize;
        let len = v["byteLength"].as_u64().unwrap() as usize;
        &bin_of(glb)[start..start + len]
    }

    /// The sparse index list of a morph accessor, decoded from the BIN chunk.
    fn sparse_indices(glb: &[u8], j: &serde_json::Value, acc: &serde_json::Value) -> Vec<u32> {
        let sparse = &acc["sparse"];
        let count = sparse["count"].as_u64().unwrap() as usize;
        let view = sparse["indices"]["bufferView"].as_u64().unwrap() as usize;
        let bytes = view_bytes(glb, j, view);
        match sparse["indices"]["componentType"].as_u64().unwrap() {
            5123 => bytes
                .chunks_exact(2)
                .take(count)
                .map(|c| u16::from_le_bytes([c[0], c[1]]) as u32)
                .collect(),
            _ => bytes
                .chunks_exact(4)
                .take(count)
                .map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]]))
                .collect(),
        }
    }

    fn sparse_values(glb: &[u8], j: &serde_json::Value, acc: &serde_json::Value) -> Vec<[f32; 3]> {
        let sparse = &acc["sparse"];
        let count = sparse["count"].as_u64().unwrap() as usize;
        let view = sparse["values"]["bufferView"].as_u64().unwrap() as usize;
        view_bytes(glb, j, view)
            .chunks_exact(12)
            .take(count)
            .map(|c| {
                let f = |i: usize| f32::from_le_bytes([c[i], c[i + 1], c[i + 2], c[i + 3]]);
                [f(0), f(4), f(8)]
            })
            .collect()
    }

    /// Two interleaved elements: the first carries both targets, the second only
    /// one, which is the case the shared target list must pad.
    fn two_element_model() -> Mdl {
        let stream = |data: Vec<f32>| Stream {
            name_hash: attr::POSITION,
            offset: 0,
            component: ComponentType::Float32,
            size: 3,
            normalized: false,
            data,
        };
        let element = |blend: Vec<BlendTarget>| Element {
            name_hash: 0,
            primitive_type: 6,
            indices: vec![0, 1, 2],
            num_vertices: 3,
            vertex_stride: 12,
            streams: vec![stream(vec![0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0])],
            material_hash: 0,
            flags: 0,
            explicit_material: None,
            blend,
        };
        Mdl {
            version: 0x100,
            skeleton_id: 0,
            joint_count: 0,
            elements: vec![
                element(vec![
                    BlendTarget { name_hash: 7, deltas: vec![(1, [0.0, 0.1, 0.0])] },
                    BlendTarget { name_hash: 9, deltas: vec![(2, [0.0, 0.0, -0.2])] },
                ]),
                element(vec![BlendTarget { name_hash: 9, deltas: vec![(0, [0.05, 0.0, 0.0])] }]),
            ],
            materials: Vec::new(),
            bound: [0.0; 4],
            lod: 0,
        }
    }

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

    #[test]
    fn no_morphs_keeps_the_plain_primitive_shape() {
        let m = two_element_model();
        let j = json_of(&build(&m, None));
        assert!(j["meshes"][0].get("weights").is_none());
        for p in j["meshes"][0]["primitives"].as_array().unwrap() {
            assert!(p.get("targets").is_none(), "{p}");
        }
    }

    #[test]
    fn every_primitive_declares_the_same_targets_even_without_deltas() {
        let m = two_element_model();
        let targets = [7u32, 9];
        let glb = build_full_with(&m, None, None, None, Some(&Morphs::new(&targets)));
        let j = json_of(&glb);
        for p in j["meshes"][0]["primitives"].as_array().unwrap() {
            assert_eq!(p["targets"].as_array().unwrap().len(), 2, "{p}");
        }
    }

    #[test]
    fn a_target_without_deltas_is_a_zero_accessor_with_no_buffer_view() {
        let m = two_element_model();
        let targets = [7u32, 9];
        let j = json_of(&build_full_with(&m, None, None, None, Some(&Morphs::new(&targets))));
        let second = &j["meshes"][0]["primitives"][1]["targets"][0]["POSITION"];
        let acc = &j["accessors"][second.as_u64().unwrap() as usize];
        assert!(acc.get("bufferView").is_none(), "{acc}");
        assert!(acc.get("sparse").is_none(), "{acc}");
        assert_eq!(acc["count"], 3);
        assert_eq!(acc["min"], serde_json::json!([0, 0, 0]));
    }

    #[test]
    fn sparse_targets_are_sorted_and_cover_the_deltas() {
        let m = two_element_model();
        let targets = [9u32];
        let glb = build_full_with(&m, None, None, None, Some(&Morphs::new(&targets)));
        let j = json_of(&glb);
        let prim = &j["meshes"][0]["primitives"][0];
        let acc = &j["accessors"][prim["targets"][0]["POSITION"].as_u64().unwrap() as usize];
        let sparse = &acc["sparse"];
        assert_eq!(sparse["count"], 1);
        assert_eq!(acc["count"], 3);
        // Bounds include the implied zero, so a one-way push has a zero extreme.
        assert_eq!(acc["min"], serde_json::json!([0, 0, -0.2]));
        assert_eq!(acc["max"], serde_json::json!([0, 0, 0]));
        // And the bytes agree with the JSON.
        assert_eq!(sparse_indices(&glb, &j, acc), vec![2]);
        assert_eq!(sparse_values(&glb, &j, acc), vec![[0.0, 0.0, -0.2]]);
    }

    #[test]
    fn unsorted_and_duplicate_deltas_are_ordered_and_summed() {
        let stream = |data: Vec<f32>| Stream {
            name_hash: attr::POSITION,
            offset: 0,
            component: ComponentType::Float32,
            size: 3,
            normalized: false,
            data,
        };
        // Deliberately out of order, with vertex 2 listed twice, plus a
        // dead entry (zero delta), an out-of-range vertex and a NaN.
        let m = Mdl {
            version: 0x100,
            skeleton_id: 0,
            joint_count: 0,
            elements: vec![Element {
                name_hash: 0,
                primitive_type: 6,
                indices: vec![0, 1, 2],
                num_vertices: 3,
                vertex_stride: 12,
                streams: vec![stream(vec![0.0; 9])],
                material_hash: 0,
                flags: 0,
                explicit_material: None,
                blend: vec![BlendTarget {
                    name_hash: 7,
                    deltas: vec![
                        (2, [0.1, 0.0, 0.0]),
                        (0, [0.5, 0.0, 0.0]),
                        (2, [0.1, 0.0, 0.0]),
                        (1, [0.0; 3]),
                        (99, [9.0, 9.0, 9.0]),
                        (1, [f32::NAN, 0.0, 0.0]),
                    ],
                }],
            }],
            materials: Vec::new(),
            bound: [0.0; 4],
            lod: 0,
        };
        let targets = [7u32];
        let glb = build_full_with(&m, None, None, None, Some(&Morphs::new(&targets)));
        let j = json_of(&glb);
        let acc = &j["accessors"][j["meshes"][0]["primitives"][0]["targets"][0]["POSITION"]
            .as_u64()
            .unwrap() as usize];
        assert_eq!(sparse_indices(&glb, &j, acc), vec![0, 2], "sorted, unique, in range");
        let values = sparse_values(&glb, &j, acc);
        assert_eq!(values.len(), 2);
        assert!((values[0][0] - 0.5).abs() < 1e-6);
        assert!((values[1][0] - 0.2).abs() < 1e-6, "duplicates summed: {:?}", values[1]);
    }

    #[test]
    fn mesh_weights_are_one_per_target_and_missing_ones_are_zero() {
        let m = two_element_model();
        let targets = [7u32, 9];
        let weights = [0.25f32];
        let morphs = Morphs::new(&targets).with_weights(&weights);
        let j = json_of(&build_full_with(&m, None, None, None, Some(&morphs)));
        assert_eq!(j["meshes"][0]["weights"], serde_json::json!([0.25, 0]));
        // Unnamed targets still get a stable, unique name in `extras`.
        assert_eq!(j["meshes"][0]["extras"]["targetNames"], serde_json::json!(["00000007", "00000009"]));
    }

    #[test]
    fn order_targets_rejects_gaps_and_duplicates() {
        assert_eq!(order_targets(&[(9, 1), (7, 0)]).unwrap(), vec![7, 9]);
        assert!(order_targets(&[(7, 0), (9, 2)]).is_err(), "index past the end");
        assert!(order_targets(&[(7, 0), (9, 0)]).is_err(), "duplicate index");
        assert!(order_targets(&[(7, 0), (9, 2), (8, 2)]).is_err(), "two hashes, one slot");
        assert_eq!(order_targets(&[]).unwrap(), Vec::<u32>::new());
    }

    #[test]
    fn expressions_bind_the_mesh_node_and_resolved_target_indices() {
        let m = two_element_model();
        let targets = [7u32, 9];
        let expressions = vec![
            vrm::Expression::new("aa", vec![(9, 1.0)]),
            vrm::Expression::new("customShape", vec![(7, 0.5), (999, 1.0)]),
        ];
        let ext = vrm::extension_json(&crate::rig::FEMALE, &vrm::Meta::default());
        let morphs = Morphs::new(&targets).with_expressions(&expressions);
        let glb = build_full_with(&m, None, None, Some(&ext), Some(&morphs));
        let j = json_of(&glb);

        // Bones are absent here, so the mesh node is index 0.
        assert_eq!(j["nodes"][0]["mesh"], 0);
        let e = &j["extensions"]["VRMC_vrm"]["expressions"];
        assert_eq!(e["preset"]["aa"]["morphTargetBinds"][0]["index"], 1);
        assert_eq!(e["preset"]["aa"]["morphTargetBinds"][0]["node"], 0);
        // An unresolvable hash is dropped rather than emitted as index 0.
        assert_eq!(e["custom"]["customShape"]["morphTargetBinds"].as_array().unwrap().len(), 1);
        assert_eq!(e["custom"]["customShape"]["morphTargetBinds"][0]["weight"], 0.5);
        // The rest of the extension survives the merge.
        assert_eq!(j["extensions"]["VRMC_vrm"]["specVersion"], "1.0");
    }
}
