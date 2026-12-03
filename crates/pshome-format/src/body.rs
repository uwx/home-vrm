//! Body shape, from the models' own morph targets.
//!
//! Home's body width slider (`BodyFatness`) is not a skeleton scale. Every body
//! piece, clothing and bare skin alike, carries two morph targets, `fatshape` and
//! `thinshape`, which the executable names next to its neck control. Measured on
//! the male torso, `fatshape` pushes the surface out by 16 mm on average (78 mm at
//! the belly) and `thinshape` pulls it in by 7 mm (23 mm at most). The head has the
//! matching pair for the neck, at the same 2:1 ratio, so the neck can follow.
//!
//! The deltas are position-only and are baked into the bind pose, so this must run
//! before any rebake. Normals are not updated; at these magnitudes the shading error
//! is small, and a recomputed normal would disagree with the authored ones elsewhere.

use crate::mdl::{attr, blend, Mdl};

/// The head's neck targets (`fat` and `thin`), the same hashes on both genders.
pub const NECK_FAT: u32 = 0x0DDF_F0B6;
pub const NECK_THIN: u32 = 0xA793_D400;

/// Morph weights for a body width in `-1..=1`: positive is fatter, negative thinner.
/// The body and the neck move together.
pub fn width_weights(width: f32) -> [(u32, f32); 4] {
    let w = width.clamp(-1.0, 1.0);
    let (fat, thin) = (w.max(0.0), (-w).max(0.0));
    [
        (blend::fatshape(), fat),
        (blend::thinshape(), thin),
        (NECK_FAT, fat),
        (NECK_THIN, thin),
    ]
}

/// Add `weight x delta` to the positions of every element that carries a target
/// with that name hash. Returns how many elements changed. A target index past the
/// element's vertices is ignored rather than trusted.
pub fn apply(mdl: &mut Mdl, weights: &[(u32, f32)]) -> usize {
    let mut changed = 0;
    for e in &mut mdl.elements {
        let nv = e.num_vertices as usize;
        let (blend, streams) = (&e.blend, &mut e.streams);
        let Some(pos) = streams
            .iter_mut()
            .find(|s| s.name_hash == attr::POSITION && s.components_per_vertex() == 3)
        else {
            continue;
        };
        let mut touched = false;
        for &(hash, w) in weights {
            if w == 0.0 {
                continue;
            }
            let Some(t) = blend.iter().find(|t| t.name_hash == hash) else { continue };
            for (v, d) in &t.deltas {
                let v = *v as usize;
                if v >= nv || v * 3 + 3 > pos.data.len() {
                    continue;
                }
                for k in 0..3 {
                    pos.data[v * 3 + k] += w * d[k];
                }
                touched = true;
            }
        }
        changed += touched as usize;
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mdl::{BlendTarget, ComponentType, Element, Stream};

    fn element(blend: Vec<BlendTarget>) -> Element {
        Element {
            name_hash: 0,
            primitive_type: 4,
            indices: Vec::new(),
            num_vertices: 3,
            vertex_stride: 12,
            streams: vec![Stream {
                name_hash: attr::POSITION,
                offset: 0,
                component: ComponentType::Float32,
                size: 3,
                normalized: false,
                data: vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 2.0, 2.0, 2.0],
            }],
            material_hash: 0,
            flags: 0,
            explicit_material: None,
            blend,
        }
    }

    fn mdl(elements: Vec<Element>) -> Mdl {
        Mdl { version: 0x103, skeleton_id: 0, joint_count: 0, elements, materials: Vec::new(), bound: [0.0; 4], lod: 0 }
    }

    fn pos(m: &Mdl, el: usize) -> Vec<f32> {
        m.elements[el].streams[0].data.clone()
    }

    #[test]
    fn a_fat_body_moves_out_and_a_thin_one_in() {
        let fat = BlendTarget { name_hash: blend::fatshape(), deltas: vec![(1, [0.1, 0.0, 0.0])] };
        let thin = BlendTarget { name_hash: blend::thinshape(), deltas: vec![(1, [-0.02, 0.0, 0.0])] };
        let mut m = mdl(vec![element(vec![fat.clone(), thin.clone()])]);
        assert_eq!(apply(&mut m, &width_weights(1.0)), 1);
        assert!((pos(&m, 0)[3] - 1.1).abs() < 1e-6);
        assert_eq!(pos(&m, 0)[0], 0.0, "an untargeted vertex does not move");

        let mut m = mdl(vec![element(vec![fat, thin])]);
        apply(&mut m, &width_weights(-1.0));
        assert!((pos(&m, 0)[3] - 0.98).abs() < 1e-6);
    }

    #[test]
    fn the_weight_scales_the_delta_linearly() {
        let fat = BlendTarget { name_hash: blend::fatshape(), deltas: vec![(2, [0.0, 0.2, 0.0])] };
        let mut m = mdl(vec![element(vec![fat])]);
        apply(&mut m, &width_weights(0.25));
        assert!((pos(&m, 0)[7] - 2.05).abs() < 1e-6);
    }

    #[test]
    fn zero_width_and_untargeted_elements_change_nothing() {
        let fat = BlendTarget { name_hash: blend::fatshape(), deltas: vec![(0, [1.0, 1.0, 1.0])] };
        let mut m = mdl(vec![element(vec![fat]), element(Vec::new())]);
        let before = (pos(&m, 0), pos(&m, 1));
        assert_eq!(apply(&mut m, &width_weights(0.0)), 0);
        assert_eq!(apply(&mut m, &width_weights(1.0)), 1, "only the element with the target");
        assert_eq!(pos(&m, 1), before.1);
        assert_ne!(pos(&m, 0), before.0);
    }

    #[test]
    fn the_neck_follows_the_body() {
        let w = width_weights(0.5);
        assert_eq!(w[2], (NECK_FAT, 0.5));
        assert_eq!(w[3], (NECK_THIN, 0.0));
        // Out-of-range input is clamped, not extrapolated.
        assert_eq!(width_weights(5.0)[0].1, 1.0);
        assert_eq!(width_weights(-5.0)[1].1, 1.0);
    }

    #[test]
    fn a_delta_past_the_vertices_is_ignored() {
        let bad = BlendTarget { name_hash: blend::fatshape(), deltas: vec![(99, [9.0; 3])] };
        let mut m = mdl(vec![element(vec![bad])]);
        let before = pos(&m, 0);
        assert_eq!(apply(&mut m, &width_weights(1.0)), 0);
        assert_eq!(pos(&m, 0), before);
    }
}
