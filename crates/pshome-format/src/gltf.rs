//! Minimal GLB (binary glTF 2.0) writer.
//!
//! Scope: one mesh, one primitive per MDL element, optional skinning. No
//! textures and no VRM extension yet — those are M1/M2 follow-ups. The point of
//! this module is that the output loads in a real glTF viewer, which is the
//! only useful definition of correct for a binary container.
//!
//! Conventions:
//! * bufferView targets are set (`ARRAY_BUFFER` / `ELEMENT_ARRAY_BUFFER`);
//! * every view starts on a 4-byte boundary;
//! * `POSITION` carries `min`/`max`, which glTF requires for skinned meshes;
//! * `JOINTS_0` is `u8` VEC4 and `WEIGHTS_0` is `f32` VEC4, renormalised,
//!   because MDL stores 4 indices but only 3 weights.

use crate::mdl::{attr, Element, Mdl};
use crate::pose::Pose;
use crate::rig::Rig;
use crate::skn::Skeleton;

const ARRAY_BUFFER: u32 = 34962;
const ELEMENT_ARRAY_BUFFER: u32 = 34963;
const FLOAT: u32 = 5126;
const UNSIGNED_BYTE: u32 = 5121;
const UNSIGNED_SHORT: u32 = 5123;

struct Builder {
    bin: Vec<u8>,
    views: Vec<String>,
    accessors: Vec<String>,
}

impl Builder {
    fn new() -> Self {
        Self { bin: Vec::new(), views: Vec::new(), accessors: Vec::new() }
    }

    fn pad4(&mut self) {
        while self.bin.len() % 4 != 0 {
            self.bin.push(0);
        }
    }

    /// Append a bufferView over the bytes already in `bin`, then an accessor
    /// over the whole view. Returns the accessor index.
    ///
    /// `byteStride` is emitted only for vertex-attribute views: the glTF spec
    /// forbids it on index and matrix views.
    fn push_view_accessor(
        &mut self,
        start: usize,
        len: usize,
        target: u32,
        component_type: u32,
        type_str: &str,
        count: usize,
        count_normalized: bool,
        min: Option<[f32; 3]>,
        max: Option<[f32; 3]>,
    ) -> usize {
        let view_index = self.views.len();
        let mut v = format!(
            r#"{{"buffer":0,"byteOffset":{},"byteLength":{}"#,
            start, len
        );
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
        if count_normalized {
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
        self.push_view_accessor(
            start,
            len,
            ARRAY_BUFFER,
            FLOAT,
            match comps { 1 => "SCALAR", 2 => "VEC2", 3 => "VEC3", 4 => "VEC4", _ => "SCALAR" },
            count,
            false,
            None,
            None,
        )
    }

    fn push_u8x4(&mut self, vals: &[u8]) -> usize {
        self.pad4();
        let start = self.bin.len();
        self.bin.extend_from_slice(vals);
        let len = self.bin.len() - start;
        let count = vals.len() / 4;
        self.push_view_accessor(start, len, ARRAY_BUFFER, UNSIGNED_BYTE, "VEC4", count, false, None, None)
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
}

/// Format a float for JSON without exponent surprises.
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

/// Build a GLB. When `pose`, `rig` and `skel` are supplied, the mesh is skinned
/// to that skeleton; otherwise it is emitted as a static mesh.
pub fn build(mdl: &Mdl, skel: Option<(&Skeleton, &Rig, &Pose)>) -> Vec<u8> {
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
        // POSITION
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
                // indices: 4 bytes per vertex already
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
                // weights: 3 components per vertex -> 4, renormalised
                let mut weights = Vec::with_capacity(nv * 4);
                let wc = wi.components_per_vertex();
                for i in 0..nv {
                    let base = i * wc;
                    if base + 3 <= wi.data.len() {
                        let w0 = wi.data[base].max(0.0);
                        let w1 = wi.data[base + 1].max(0.0);
                        let w2 = wi.data[base + 2].max(0.0);
                        let s = w0 + w1 + w2;
                        if s > 1e-6 {
                            weights.extend_from_slice(&[w0 / s, w1 / s, w2 / s, 0.0]);
                        } else {
                            weights.extend_from_slice(&[1.0, 0.0, 0.0, 0.0]);
                        }
                    } else {
                        weights.extend_from_slice(&[1.0, 0.0, 0.0, 0.0]);
                    }
                }
                let ja = b.push_u8x4(&joints);
                let wa = b.push_f32(&weights, 4);
                attrs.push(format!(r#""JOINTS_0":{ja}"#));
                attrs.push(format!(r#""WEIGHTS_0":{wa}"#));
            }
        }

        let ia = b.push_u16_indices(&tris);
        prims.push(format!(
            r#"{{"attributes":{{{}}},"indices":{},"mode":4}}"#,
            attrs.join(","),
            ia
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

        // inverse bind matrices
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
    nodes.push(r#"{"mesh":0}"#.to_string());
    scene_root.push(mesh_node.to_string());

    let skin = if has_skin {
        Some(
            nodes
                .iter()
                .find(|n| n.starts_with("__SKIN__"))
                .cloned()
                .unwrap()
                .trim_start_matches("__SKIN__")
                .to_string(),
        )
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
    json.push_str(&format!(r#""accessors":[{}],"#, b.accessors.join(",")));
    json.push_str(&format!(r#""bufferViews":[{}],"#, b.views.join(",")));
    if let Some(s) = skin {
        json.push_str(&format!(r#""skins":[{s}],"#));
    }
    json.push_str(&format!(r#""buffers":[{{"byteLength":{}}}]}}"#, bin.len()));

    // ---- GLB container ----------------------------------------------------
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
        // JSON has no exponent-free requirement, but the writer must never emit
        // a bare `inf`/`NaN` token and must round-trip.
        for v in [1e-9f32, -1e-9, 1.788, -0.563_342_3, 65504.0, 1e-20] {
            let s = fmt(v);
            assert!(!s.contains("inf") && !s.contains("NaN"), "{s}");
            let back: f32 = s.parse().unwrap_or_else(|_| panic!("{s} not a number"));
            assert!((back - v).abs() <= v.abs() * 1e-6 + 1e-12, "{v} -> {s} -> {back}");
        }
    }
}
