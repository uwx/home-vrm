//! Merging several clothing items into one model.
//!
//! All body items bind to the same 81-bone avatar rig, and their `blendIndices`
//! are already indices into that shared rig — so merging needs **no joint
//! reindexing**. It is a concatenation of elements, plus an explicit
//! element-to-material pairing.
//!
//! That pairing matters: after merging, `material_hash` lookups run against a
//! material list that spans several files, so two items that happen to share an
//! instance hash would bind each other's textures. Elements therefore carry an
//! `explicit_material` index once merged.
//!
//! ## Not mergeable: head accessories
//!
//! Hats, headphones and headdresses bind to a *different* skeleton — 92 joints
//! for female (`0x8B2A7276`) and 93 for male (`0xDE082E6B`) — which is the head
//! aux rig, not the 81-bone body rig. Their joint indices mean something else,
//! so merging them into the body skin would silently deform the wrong bones.
//! `merge` refuses instead.

use crate::mdl::{attr, Mdl};
use crate::pose::{mat4_transform_dir, mat4_transform_point, Pose};
use crate::rig::Rig;
use crate::skn::Skeleton;

/// Merge `models` into a single model bound to `rig`.
///
/// # Errors
/// If `models` is empty, or if any model binds to a different skeleton.
pub fn merge(models: &[Mdl], rig: &Rig) -> Result<Mdl, String> {
    let Some(first) = models.first() else {
        return Err("no models to merge".into());
    };

    let mut out = Mdl {
        version: first.version,
        skeleton_id: rig.avatar_id,
        joint_count: rig.len() as u32,
        elements: Vec::new(),
        materials: Vec::new(),
        bound: first.bound,
        lod: 0,
    };

    for (i, m) in models.iter().enumerate() {
        if m.skeleton_id != rig.avatar_id {
            return Err(format!(
                "model {i} binds to skeleton 0x{:08X} ({} joints), expected 0x{:08X} ({}); \
                 head accessories must go through outfit::attach_head first, which rebakes them \
                 into body space and binds them to Head",
                m.skeleton_id,
                m.joint_count,
                rig.avatar_id,
                rig.len()
            ));
        }
        for e in &m.elements {
            let mut e = e.clone();
            if let Some(mat) = m
                .materials
                .iter()
                .find(|x| x.instance_hash == e.material_hash)
            {
                e.explicit_material = Some(out.materials.len());
                out.materials.push(mat.clone());
            }
            out.elements.push(e);
        }
    }

    Ok(out)
}

/// Totals for reporting.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Totals {
    pub elements: usize,
    pub verts: u64,
    pub tris: usize,
    pub materials: usize,
}

pub fn totals(m: &Mdl) -> Totals {
    Totals {
        elements: m.elements.len(),
        verts: m.elements.iter().map(|e| e.num_vertices as u64).sum(),
        tris: m.elements.iter().filter_map(|e| e.triangle_count()).sum(),
        materials: m.materials.len(),
    }
}

/// Attach head-rig items to the body.
///
/// Head items (hats, headphones, headdresses) store their vertices in the head
/// aux rig's model space, whose root is `Spine3`. They are also effectively
/// rigid to the skull, so instead of emitting a second skin we rebake each
/// vertex into body model space and bind it rigidly to the body's `Head` bone.
///
/// That keeps the whole export on one skin, which is what every VRM viewer
/// handles without question. The cost is losing per-bone weighting *within* the
/// head item — irrelevant for a hat, and the VRM humanoid map has no facial
/// bones anyway.
///
/// The transform is `W_spine3` from the body **bind** pose. Head-item vertices
/// live in the head rig's model space (root at Spine3), so multiplying by the
/// body's Spine3 world matrix puts them in the body's model space — which is
/// what a glTF skin binds in. Binding them to `Head` then works because the
/// inverse-bind matrix we emit is derived from that same pose.
///
/// Do *not* also apply `inv(W_head)`: glTF vertices are bind-space, not
/// bone-space, and baking them into bone-local coordinates places the item
/// near the bone origin instead of on the head.
pub fn attach_head(
    items: &[Mdl],
    head_sk: &Skeleton,
    head_rig: &Rig,
    body_pose: &Pose,
    body_rig: &Rig,
) -> Result<Mdl, String> {
    let spine3 = body_rig
        .index_of("Spine3")
        .ok_or("body rig has no Spine3 to anchor the head rig to")?;
    let head = body_rig
        .index_of("Head")
        .ok_or("body rig has no Head bone to bind to")?;

    let head_pose = Pose::compose(head_sk, head_rig);
    // Sanity: the aux rig must actually root at Spine3.
    let head_root = head_rig
        .bones
        .iter()
        .position(|(_, p)| *p < 0)
        .ok_or("head rig has no root")?;
    if head_rig.name(head_root) != "Spine3" {
        return Err(format!(
            "head rig roots at {}, expected Spine3",
            head_rig.name(head_root)
        ));
    }
    let _ = &head_pose;

    let to_model = body_pose.world_matrix(spine3);

    let Some(first) = items.first() else {
        return Err("no head items".into());
    };
    let mut out = Mdl {
        version: first.version,
        skeleton_id: body_rig.avatar_id,
        joint_count: body_rig.len() as u32,
        elements: Vec::new(),
        materials: Vec::new(),
        bound: first.bound,
        lod: 0,
    };

    for m in items {
        if !head_rig_ids().contains(&m.skeleton_id) {
            return Err(format!(
                "model with skeleton 0x{:08X} is not a head rig",
                m.skeleton_id
            ));
        }
        for e in &m.elements {
            let mut e = e.clone();
            if let Some(mat) = m.materials.iter().find(|x| x.instance_hash == e.material_hash) {
                e.explicit_material = Some(out.materials.len());
                out.materials.push(mat.clone());
            }
            let nv = e.num_vertices as usize;
            for s in e.streams.iter_mut() {
                match s.name_hash {
                    attr::POSITION => {
                        for v in 0..nv.min(s.data.len() / 3) {
                            let p = [s.data[v * 3], s.data[v * 3 + 1], s.data[v * 3 + 2]];
                            let q = mat4_transform_point(&to_model, p);
                            s.data[v * 3] = q[0];
                            s.data[v * 3 + 1] = q[1];
                            s.data[v * 3 + 2] = q[2];
                        }
                    }
                    attr::NORMAL => {
                        let c = s.components_per_vertex();
                        for v in 0..nv.min(s.data.len() / c.max(1)) {
                            let n = [s.data[v * c], s.data[v * c + 1], s.data[v * c + 2]];
                            let mut d = mat4_transform_dir(&to_model, n);
                            let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
                            if len > 1e-6 {
                                d = [d[0] / len, d[1] / len, d[2] / len];
                            }
                            s.data[v * c] = d[0];
                            s.data[v * c + 1] = d[1];
                            s.data[v * c + 2] = d[2];
                        }
                    }
                    attr::BLEND_INDICES => {
                        for v in 0..s.data.len() {
                            s.data[v] = head as f32;
                        }
                    }
                    attr::BLEND_WEIGHTS => {
                        let c = s.components_per_vertex();
                        for v in 0..nv {
                            for k in 0..c {
                                let i = v * c + k;
                                if i < s.data.len() {
                                    s.data[i] = if k == 0 { 1.0 } else { 0.0 };
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
            out.elements.push(e);
        }
    }
    Ok(out)
}

fn head_rig_ids() -> &'static [u32] {
    crate::rig::HEAD_IDS
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mdl::{Element, Material};

    fn element(instance_hash: u32, verts: u32) -> Element {
        Element {
            name_hash: 1,
            primitive_type: 6,
            indices: vec![0, 1, 2],
            num_vertices: verts,
            vertex_stride: 44,
            streams: Vec::new(),
            material_hash: instance_hash,
            flags: 0,
            explicit_material: None,
        }
    }

    fn material(instance_hash: u32) -> Material {
        Material {
            filename: String::new(),
            material_hash: 0x1CA1_FF20,
            instance_hash,
            constant_hashes: Vec::new(),
            constant_data: Vec::new(),
            texture_hashes: Vec::new(),
            textures: Vec::new(),
            render_state_bits: 12,
            src_blend: 0,
            dst_blend: 0,
            alpha_test_func: 0,
            alpha_test_ref: 0.0,
        }
    }

    fn model(skel: u32, joints: u32, elems: Vec<Element>, mats: Vec<Material>) -> Mdl {
        Mdl {
            version: 0x104,
            skeleton_id: skel,
            joint_count: joints,
            elements: elems,
            materials: mats,
            bound: [0.0; 4],
            lod: 0,
        }
    }

    #[test]
    fn merges_two_models_and_pairs_materials_explicitly() {
        let rig = &crate::rig::FEMALE;
        let a = model(rig.avatar_id, 81, vec![element(0xAA, 10)], vec![material(0xAA)]);
        let b = model(rig.avatar_id, 81, vec![element(0xBB, 20)], vec![material(0xBB)]);

        let m = merge(&[a, b], rig).unwrap();
        let t = totals(&m);
        assert_eq!(t.elements, 2);
        assert_eq!(t.verts, 30);
        assert_eq!(t.materials, 2);
        assert_eq!(m.elements[0].explicit_material, Some(0));
        assert_eq!(m.elements[1].explicit_material, Some(1));
        // Each element points at its own source material.
        assert_eq!(m.materials[0].instance_hash, 0xAA);
        assert_eq!(m.materials[1].instance_hash, 0xBB);
    }

    #[test]
    fn duplicate_instance_hashes_across_models_stay_separate() {
        // Same instance hash in two different files must not collapse.
        let rig = &crate::rig::FEMALE;
        let a = model(rig.avatar_id, 81, vec![element(0xAA, 1)], vec![material(0xAA)]);
        let b = model(rig.avatar_id, 81, vec![element(0xAA, 1)], vec![material(0xAA)]);
        let m = merge(&[a, b], rig).unwrap();
        assert_eq!(m.materials.len(), 2);
        assert_eq!(m.elements[0].explicit_material, Some(0));
        assert_eq!(m.elements[1].explicit_material, Some(1));
    }

    #[test]
    fn rejects_head_accessory_skeleton() {
        let rig = &crate::rig::FEMALE;
        let body = model(rig.avatar_id, 81, vec![element(0xAA, 1)], vec![material(0xAA)]);
        // 92-bone head aux rig, as used by hats.
        let hat = model(0x8B2A7276, 92, vec![element(0xCC, 1)], vec![material(0xCC)]);
        let err = merge(&[body, hat], rig).unwrap_err();
        assert!(err.contains("0x8B2A7276"), "{err}");
        assert!(err.contains("attach_head"), "{err}");
        assert!(err.contains("rebakes them"), "{err}");
    }

    #[test]
    fn rejects_empty_input() {
        assert!(merge(&[], &crate::rig::FEMALE).is_err());
    }
}
