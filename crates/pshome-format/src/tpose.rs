//! A-pose to T-pose conversion.
//!
//! PS Home ships avatars with the arms hanging ~56 degrees below horizontal,
//! measured at 55.9 deg on `FEMALE01_FULLBODYSUIT_HOSTESSSET`. VRM requires a
//! T-pose, so the arms must be raised before export.
//!
//! The arm is a rigid subtree, so only the upper arm's *local* rotation changes:
//! a world-space rotation applied to a subtree leaves every parent-relative
//! transform inside it untouched. That avoids any matrix-to-quaternion
//! extraction and its numerical noise.
//!
//! Vertices are rebaked with linear blend skinning using the same weights the
//! model already carries. Vertices weighted partly to the arm and partly to the
//! torso blend between the two, which is the correct behaviour and shows up as
//! a slight stretch at the shoulder.

use crate::mdl::{attr, Element, Stream};
use crate::pose::{mat4_mul, quat_mul, quat_pos_to_mat4, Pose};
use crate::rig::Rig;
use crate::skn::Skeleton;

/// Result of raising the arms.
pub struct Tpose {
    /// Skeleton with the arm local rotations updated.
    pub skeleton: Skeleton,
    /// World pose of `skeleton`.
    pub pose: Pose,
    /// Bone indices in the left arm subtree.
    pub left_bones: Vec<usize>,
    /// Bone indices in the right arm subtree.
    pub right_bones: Vec<usize>,
    /// World-space delta applied to the left arm subtree, as `mat4`.
    pub left_delta: [[f32; 4]; 4],
    /// World-space delta applied to the right arm subtree, as `mat4`.
    pub right_delta: [[f32; 4]; 4],
    /// Rotation angle actually applied on each side, in degrees.
    pub left_angle_deg: f32,
    pub right_angle_deg: f32,
}

#[inline]
fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

#[inline]
fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

#[inline]
fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

#[inline]
fn normalize(a: [f32; 3]) -> Option<[f32; 3]> {
    let n = dot(a, a).sqrt();
    if n < 1e-8 { None } else { Some([a[0] / n, a[1] / n, a[2] / n]) }
}

fn quat_normalize(q: [f32; 4]) -> [f32; 4] {
    let n = (q[0] * q[0] + q[1] * q[1] + q[2] * q[2] + q[3] * q[3]).sqrt();
    if n < 1e-8 { [0.0, 0.0, 0.0, 1.0] } else { [q[0] / n, q[1] / n, q[2] / n, q[3] / n] }
}

#[inline]
fn quat_conjugate(q: [f32; 4]) -> [f32; 4] {
    [-q[0], -q[1], -q[2], q[3]]
}

/// Shortest-arc rotation taking unit vector `from` to unit vector `to`.
fn rotation_between(from: [f32; 3], to: [f32; 3]) -> ([f32; 4], f32) {
    let c = dot(from, to).clamp(-1.0, 1.0);
    let axis = cross(from, to);
    let s = dot(axis, axis).sqrt();
    let angle = s.atan2(c);
    if s < 1e-7 {
        if c > 0.0 {
            return ([0.0, 0.0, 0.0, 1.0], 0.0);
        }
        // 180 degrees: any axis perpendicular to `from`.
        let perp = if from[0].abs() < 0.9 { [1.0, 0.0, 0.0] } else { [0.0, 1.0, 0.0] };
        let ax = normalize(cross(from, perp)).unwrap_or([0.0, 0.0, 1.0]);
        return ([ax[0], ax[1], ax[2], 0.0], 180.0);
    }
    let half = angle * 0.5;
    let k = half.sin() / s;
    (
        quat_normalize([axis[0] * k, axis[1] * k, axis[2] * k, half.cos()]),
        angle.to_degrees(),
    )
}

/// Indices of `root` and every descendant, in parent-before-child order.
fn subtree(rig: &Rig, root: usize) -> Vec<usize> {
    let n = rig.len();
    let mut is_in = vec![false; n];
    is_in[root] = true;
    for i in 0..n {
        if let Some(p) = rig.parent(i) {
            if is_in[p] {
                is_in[i] = true;
            }
        }
    }
    (0..n).filter(|i| is_in[*i]).collect()
}

/// Which joint the arm is raised about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pivot {
    /// Rotate `LeftArm`/`RightArm`. Anatomically standard, but PS Home weights
    /// most of the sleeve to `LeftShoulder`/`Spine3`, so the sleeve stays behind
    /// and the arm creases at the deltoid.
    UpperArm,
    /// Rotate the clavicle (`LeftShoulder`), carrying the sleeve with it. The
    /// crease moves inside the torso where it is hidden.
    Shoulder,
}

/// Raise the arms to horizontal using the default pivot.
pub fn to_t_pose(sk: &Skeleton, rig: &Rig) -> Option<Tpose> {
    to_t_pose_with(sk, rig, Pivot::Shoulder)
}

/// Raise the arms to horizontal about the chosen joint.
/// Returns `None` if the rig lacks arm bones.
pub fn to_t_pose_with(sk: &Skeleton, rig: &Rig, pivot: Pivot) -> Option<Tpose> {
    let arm_l = rig.index_of("LeftArm")?;
    let fore_l = rig.index_of("LeftForeArm")?;
    let arm_r = rig.index_of("RightArm")?;
    let fore_r = rig.index_of("RightForeArm")?;

    let old = Pose::compose(sk, rig);
    // Rotate the clavicle when asked, but still compute the angle from the arm.
    let root_l = match pivot {
        Pivot::UpperArm => arm_l,
        Pivot::Shoulder => rig.parent(arm_l).unwrap_or(arm_l),
    };
    let root_r = match pivot {
        Pivot::UpperArm => arm_r,
        Pivot::Shoulder => rig.parent(arm_r).unwrap_or(arm_r),
    };
    let left_bones = subtree(rig, root_l);
    let right_bones = subtree(rig, root_r);

    let mut new_sk = sk.clone();

    // The spec's criterion is that the *upper arm* is horizontal, so the
    // rotation is derived from arm->forearm, not arm->hand. Using the hand
    // leaves the upper arm tilted while forcing the whole limb level.
    let apply_side = |arm: usize,
                      fore: usize,
                      root: usize,
                      new_sk: &mut Skeleton|
     -> Option<([[f32; 4]; 4], f32)> {
        let pivot = old.bones[root].pos;
        let dir = normalize(sub(old.bones[fore].pos, old.bones[arm].pos))?;
        // Left arm points to +X, right arm to -X.
        let target = if rig.name(arm).starts_with("Left") { [1.0, 0.0, 0.0] } else { [-1.0, 0.0, 0.0] };
        let (r, angle) = rotation_between(dir, target);
        if angle < 1e-3 {
            // Already horizontal: identity delta.
            return Some((quat_pos_to_mat4([0.0, 0.0, 0.0, 1.0], [0.0; 3]), 0.0));
        }
        let parent_q = rig
            .parent(root)
            .map(|p| old.bones[p].rot)
            .unwrap_or([0.0, 0.0, 0.0, 1.0]);
        // q_local_new = q_parent^-1 * R * q_parent * q_local
        //
        // `q_local` must come from the *skeleton* (parent-relative), not from
        // the composed pose: `old.bones[arm].rot` is already world-space, and
        // using it double-applies the parent rotation.
        let q_local = sk.bones[root].rot;
        let q_new = quat_mul(
            quat_mul(quat_mul(quat_conjugate(parent_q), r), parent_q),
            q_local,
        );
        new_sk.bones[root].rot = quat_normalize(q_new);

        // World delta: translate pivot to origin, rotate, translate back.
        let to_origin = quat_pos_to_mat4([0.0, 0.0, 0.0, 1.0], [-pivot[0], -pivot[1], -pivot[2]]);
        let rot = quat_pos_to_mat4(r, pivot);
        Some((mat4_mul(&rot, &to_origin), angle))
    };

    let (left_delta, left_angle_deg) = apply_side(arm_l, fore_l, root_l, &mut new_sk)?;
    let (right_delta, right_angle_deg) = apply_side(arm_r, fore_r, root_r, &mut new_sk)?;

    let pose = Pose::compose(&new_sk, rig);
    Some(Tpose {
        skeleton: new_sk,
        pose,
        left_bones,
        right_bones,
        left_delta,
        right_delta,
        left_angle_deg,
        right_angle_deg,
    })
}

impl Tpose {
    fn delta_for(&self, bone: usize) -> Option<&[[f32; 4]; 4]> {
        if self.left_bones.contains(&bone) {
            Some(&self.left_delta)
        } else if self.right_bones.contains(&bone) {
            Some(&self.right_delta)
        } else {
            None
        }
    }

    /// Rebase an element's POSITION and NORMAL streams in place.
    ///
    /// Uses the element's own skin weights. Vertices with no skin streams, or
    /// with no arm influence, are untouched.
    pub fn rebake_element(&self, e: &mut Element) {
        let (Some(ji), Some(wi)) = (
            e.stream(attr::BLEND_INDICES).cloned(),
            e.stream(attr::BLEND_WEIGHTS).cloned(),
        ) else {
            return;
        };
        let nv = e.num_vertices as usize;
        let mut new_pos: Option<Vec<f32>> = None;
        let mut new_nrm: Option<Vec<f32>> = None;

        if let Some(pi) = e.streams.iter().position(|s| s.name_hash == attr::POSITION) {
            let src = e.streams[pi].data.clone();
            let mut out = src.clone();
            for v in 0..nv {
                if v * 3 + 3 > src.len() {
                    break;
                }
                let p = [src[v * 3], src[v * 3 + 1], src[v * 3 + 2]];
                let (acc, wsum) = self.blend_point(v, p, &ji, &wi);
                if wsum <= 1e-6 {
                    continue;
                }
                let inv = 1.0 / wsum;
                out[v * 3] = acc[0] * inv;
                out[v * 3 + 1] = acc[1] * inv;
                out[v * 3 + 2] = acc[2] * inv;
            }
            new_pos = Some(out);
        }

        if let Some(ni) = e.streams.iter().position(|s| s.name_hash == attr::NORMAL) {
            let src = e.streams[ni].data.clone();
            let comps = e.streams[ni].components_per_vertex();
            let mut out = src.clone();
            for v in 0..nv {
                if v * comps + 3 > src.len() {
                    break;
                }
                let n = [src[v * comps], src[v * comps + 1], src[v * comps + 2]];
                let (acc, wsum) = self.blend_normal(v, n, &ji, &wi);
                if wsum <= 1e-6 {
                    continue;
                }
                let inv = 1.0 / wsum;
                out[v * comps] = acc[0] * inv;
                out[v * comps + 1] = acc[1] * inv;
                out[v * comps + 2] = acc[2] * inv;
                if comps >= 4 {
                    out[v * comps + 3] = src[v * comps + 3];
                }
            }
            new_nrm = Some(out);
        }

        if let Some(p) = new_pos {
            e.streams.iter_mut().find(|s| s.name_hash == attr::POSITION).unwrap().data = p;
        }
        if let Some(n) = new_nrm {
            e.streams.iter_mut().find(|s| s.name_hash == attr::NORMAL).unwrap().data = n;
        }
    }

    fn influences(&self, v: usize, ji: &Stream, wi: &Stream) -> Vec<(usize, f32)> {
        let mut out = Vec::with_capacity(4);
        let wc = wi.components_per_vertex();
        for k in 0..4 {
            let ib = v * 4 + k;
            let wb = v * wc + k;
            if ib >= ji.data.len() || wb >= wi.data.len() {
                break;
            }
            let bone = ji.data[ib] as usize;
            let w = wi.data[wb];
            if w > 1e-6 {
                out.push((bone, w));
            }
        }
        out
    }

    fn blend_point(
        &self,
        v: usize,
        p: [f32; 3],
        ji: &Stream,
        wi: &Stream,
    ) -> ([f32; 3], f32) {
        let mut acc = [0f32; 3];
        let mut wsum = 0.0;
        for (bone, w) in self.influences(v, ji, wi) {
            let q = match self.delta_for(bone) {
                Some(d) => crate::pose::mat4_transform_point(d, p),
                None => p,
            };
            acc[0] += q[0] * w;
            acc[1] += q[1] * w;
            acc[2] += q[2] * w;
            wsum += w;
        }
        (acc, wsum)
    }

    fn blend_normal(
        &self,
        v: usize,
        n: [f32; 3],
        ji: &Stream,
        wi: &Stream,
    ) -> ([f32; 3], f32) {
        let mut acc = [0f32; 3];
        let mut wsum = 0.0;
        for (bone, w) in self.influences(v, ji, wi) {
            let q = match self.delta_for(bone) {
                Some(d) => crate::pose::mat4_transform_dir(d, n),
                None => n,
            };
            acc[0] += q[0] * w;
            acc[1] += q[1] * w;
            acc[2] += q[2] * w;
            wsum += w;
        }
        // Renormalise so normals stay unit length after blending.
        let len = (acc[0] * acc[0] + acc[1] * acc[1] + acc[2] * acc[2]).sqrt();
        if len > 1e-6 {
            acc = [acc[0] / len, acc[1] / len, acc[2] / len];
        } else {
            acc = n;
        }
        (acc, wsum)
    }

    /// Apply the rebake to every element of a model clone.
    pub fn rebake_mdl(&self, mdl: &crate::mdl::Mdl) -> crate::mdl::Mdl {
        let mut out = mdl.clone();
        // Only rebake elements whose skeleton matches; caller guarantees it.
        for e in out.elements.iter_mut() {
            self.rebake_element(e);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rotation_between_is_identity_for_equal_vectors() {
        let (q, a) = rotation_between([1.0, 0.0, 0.0], [1.0, 0.0, 0.0]);
        assert!(a < 1e-3);
        assert!((q[3] - 1.0).abs() < 1e-6);
    }

    #[test]
    fn rotation_between_raises_a_downward_arm_to_plus_x() {
        // 56 degrees below +X.
        let d = 56f32.to_radians();
        let from = [d.cos(), -d.sin(), 0.0];
        let (q, angle) = rotation_between(from, [1.0, 0.0, 0.0]);
        assert!((angle - 56.0).abs() < 0.5, "angle {angle}");
        // Applying the rotation must land on +X.
        let to = crate::pose::quat_rotate(q, from);
        assert!((to[0] - 1.0).abs() < 1e-4, "{to:?}");
        assert!(to[1].abs() < 1e-4, "{to:?}");
    }

    #[test]
    fn rotation_between_handles_opposite_vectors() {
        let (q, angle) = rotation_between([1.0, 0.0, 0.0], [-1.0, 0.0, 0.0]);
        assert!((angle - 180.0).abs() < 1e-3);
        let to = crate::pose::quat_rotate(q, [1.0, 0.0, 0.0]);
        assert!((to[0] + 1.0).abs() < 1e-4, "{to:?}");
    }

    #[test]
    fn subtree_includes_root_and_descendants() {
        let rig = &crate::rig::FEMALE;
        let arm = rig.index_of("LeftArm").unwrap();
        let st = subtree(rig, arm);
        assert!(st.contains(&arm));
        assert!(st.contains(&rig.index_of("LeftHand").unwrap()));
        assert!(st.contains(&rig.index_of("LeftThumb1").unwrap()));
        // Must not leak into the other arm or the spine.
        assert!(!st.contains(&rig.index_of("RightArm").unwrap()));
        assert!(!st.contains(&rig.index_of("Spine3").unwrap()));
    }
}
