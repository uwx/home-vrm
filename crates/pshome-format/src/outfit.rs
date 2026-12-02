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

use crate::mdl::Mdl;
use crate::rig::Rig;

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
                 head accessories use a separate head rig and need their own skin, which is not \
                 implemented yet -- combine body items only for now",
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
        assert!(err.contains("separate head rig"), "{err}");
        assert!(err.contains("not implemented"), "{err}");
    }

    #[test]
    fn rejects_empty_input() {
        assert!(merge(&[], &crate::rig::FEMALE).is_err());
    }
}
