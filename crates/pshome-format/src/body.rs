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

/// How tall a height value in `-1..=1` makes the avatar, as a uniform scale on
/// the skeleton.
///
/// Unlike width there is no morph to drive: every body part carries only
/// `fatshape` and `thinshape`, the ELF names no height joint or shader constant,
/// and the customisation XML wires `BodyHeight` to nothing but the slider itself.
/// The game therefore resizes by moving bones, which PS Home's own control rig
/// does through `atg_fa_ctrl_*` handles; the body rig has no such handle, so a
/// uniform scale of the skeleton is the faithful equivalent and is what a
/// stretched bone chain already produces.
///
/// The range is Home's own: the slider randomises within +-50 of a +-100 scale,
/// so full travel is +-10%, the same order as the +/-3% head-width knob and
/// well inside what the bind pose tolerates.
pub fn height_scale(height: f32) -> f32 {
    1.0 + height.clamp(-1.0, 1.0) * 0.1
}

/// Scale every bone's parent-relative translation. Scaling the translations
/// rather than the root alone keeps the avatar's proportions - a uniform scale of
/// the whole hierarchy is what makes it taller, and doing it at the translation
/// leaves limb thickness untouched, which is the point of separating height from
/// width.
pub fn apply_height(sk: &mut crate::skn::Skeleton, height: f32) -> f32 {
    let s = height_scale(height);
    if s == 1.0 {
        return s;
    }
    for b in &mut sk.bones {
        for t in &mut b.trans {
            *t *= s;
        }
    }
    s
}

/// Scale the baked vertex positions and normals of a model by `s`.
///
/// [`apply_height`] moves the skeleton, but a mesh's vertices are baked in bind
/// space and only reach the skeleton through skin weights. The T-pose rebake
/// applies arm-rotation deltas only ([`crate::tpose`] `delta_for`), so it cannot
/// carry a uniform scale, and with `--no-tpose` nothing touches the vertices at
/// all. Without this, raising the height slider moved the head (which is rebased
/// into body space at attach time) while the clothes and skin stayed put - the
/// head sank into the collar and the neck vanished.
///
/// Normals stay unit length under a uniform scale, so they are left alone.
/// Returns how many elements changed.
pub fn scale_vertices(mdl: &mut Mdl, s: f32) -> usize {
    if s == 1.0 {
        return 0;
    }
    let mut changed = 0;
    for e in &mut mdl.elements {
        let Some(pos) = e
            .streams
            .iter_mut()
            .find(|st| st.name_hash == attr::POSITION && st.components_per_vertex() == 3)
        else {
            continue;
        };
        for v in pos.data.chunks_exact_mut(3) {
            v[0] *= s;
            v[1] *= s;
            v[2] *= s;
        }
        changed += 1;
    }
    changed
}

/// Add `weight x delta` to the positions of every element that carries a target
/// with that name hash. Returns how many elements changed. A target index past the
/// element's vertices is ignored rather than trusted.
pub fn apply(mdl: &mut Mdl, weights: &[(u32, f32)]) -> usize {
    // The expression set can name the same morph target from several arguments -
    // a race control reports its target three times at weight 1.0. Those are the
    // same blend target, so the weight is one value, not a sum: applying each in
    // turn tripled the displacement and made the shape look torn.
    let mut merged: Vec<(u32, f32)> = Vec::with_capacity(weights.len());
    for &(hash, w) in weights {
        match merged.iter_mut().find(|(h, _)| *h == hash) {
            Some(slot) => slot.1 = slot.1.max(w),
            None => merged.push((hash, w)),
        }
    }
    let weights = merged.as_slice();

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

    /// The expression set reports a race target once per argument that feeds it -
    /// three times, at the same weight. Those are one blend target, so the weight
    /// must not be summed: doing so tripled the displacement (21.9 mm where the
    /// game intends 7.3 mm) and the head looked torn.
    #[test]
    fn duplicated_weights_apply_once() {
        let Some(dir) = std::env::var_os("PSHOME_TEST_CORPUS") else { return };
        let path = std::path::Path::new(&dir)
            .join("CHARACTERS_V2/FEMALE/FEMALE01/HEAD/FEMALE01_HEAD_LOD1.MDL");
        let Ok(bytes) = std::fs::read(&path) else { return };
        let base = crate::mdl::parse(&bytes).expect("head");
        let hash = crate::mdl::parse(&bytes)
            .expect("head")
            .elements
            .iter()
            .flat_map(|e| e.blend.iter())
            .map(|t| t.name_hash)
            .next()
            .expect("a blend target");

        let peak = |weights: &[(u32, f32)]| -> f32 {
            let mut m = base.clone();
            apply(&mut m, weights);
            let pos = |mdl: &crate::mdl::Mdl| -> Vec<[f32; 3]> {
                mdl.elements
                    .iter()
                    .filter_map(|e| e.stream(crate::mdl::attr::POSITION))
                    .flat_map(|s| s.data.chunks_exact(3))
                    .map(|p| [p[0], p[1], p[2]])
                    .collect()
            };
            pos(&base)
                .iter()
                .zip(pos(&m))
                .map(|(a, b)| (0..3).fold(0f32, |acc, k| acc.max((a[k] - b[k]).abs())))
                .fold(0f32, f32::max)
        };

        let once = peak(&[(hash, 1.0)]);
        let thrice = peak(&[(hash, 1.0), (hash, 1.0), (hash, 1.0)]);
        assert!(once > 0.0, "the target moves nothing");
        assert!(
            (once - thrice).abs() < 1e-6,
            "one weight {once} differs from three {thrice}"
        );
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
    fn height_is_a_uniform_scale_of_the_bones() {
        use crate::skn::{BoneXform, Skeleton};
        let bone = |t: [f32; 3]| BoneXform {
            rot: [0.0, 0.0, 0.0, 1.0],
            trans: t,
            scale: [1.0; 3],
        };
        let mut sk = Skeleton {
            id: 0,
            bones: vec![bone([0.0, 0.9, 0.0]), bone([0.0, 0.3, 0.0])],
        };
        // Full travel is +-10%: Home's slider randomises within +-50.
        assert_eq!(height_scale(0.0), 1.0);
        assert!((height_scale(1.0) - 1.1).abs() < 1e-6);
        assert!((height_scale(-1.0) - 0.9).abs() < 1e-6);
        // Out of range clamps rather than extrapolating.
        assert_eq!(height_scale(9.0), height_scale(1.0));

        let s = apply_height(&mut sk, 1.0);
        assert!((s - 1.1).abs() < 1e-6);
        assert!((sk.bones[0].trans[1] - 0.99).abs() < 1e-6);
        assert!((sk.bones[1].trans[1] - 0.33).abs() < 1e-6);
        // Only the vertical travel is uniform; limb thickness is not touched,
        // which is the whole point of separating height from width.
        assert_eq!(sk.bones[0].scale, [1.0; 3]);

        // Zero is a no-op, so the common case costs nothing.
        let before = sk.bones[0].trans;
        apply_height(&mut sk, 0.0);
        assert_eq!(sk.bones[0].trans, before);
    }

    /// Height scales the skeleton *and* the baked vertices. Scaling only the
    /// skeleton left the clothes and skin at full size while the head - which is
    /// rebased into body space when it attaches - dropped to the scaled position,
    /// so it sank into the collar and the neck disappeared.
    #[test]
    fn height_scales_the_vertices_with_the_skeleton() {
        let mut m = mdl(vec![element(Vec::new())]);
        // Rewrite position data directly: one vertex at y = 1.0.
        m.elements[0].num_vertices = 1;
        m.elements[0]
            .streams
            .iter_mut()
            .find(|s| s.name_hash == attr::POSITION)
            .unwrap()
            .data = vec![0.0, 1.0, 0.0];

        assert_eq!(scale_vertices(&mut m, 1.0), 0, "identity is a no-op");
        assert_eq!(scale_vertices(&mut m, 0.9), 1);
        let y = m.elements[0]
            .streams
            .iter()
            .find(|s| s.name_hash == attr::POSITION)
            .unwrap()
            .data[1];
        assert!((y - 0.9).abs() < 1e-6, "y = {y}");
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
