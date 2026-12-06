//! Bind-pose composition: local TRS along the rig tree into world space.
//!
//! Composition convention, established by matching the retail bind pose against
//! the HomeHDK template tree: quaternions are `(x, y, z, w)`, rotations compose
//! parent-then-child (`world = parent_world * local`), and translations are
//! parent-relative. Getting the multiplication order backwards still produces a
//! plausible-looking skeleton, so `pose` exposes [`Pose::bounds`] and callers
//! are expected to assert human proportions (see the CLI check).

use crate::rig::Rig;
use crate::skn::Skeleton;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BoneWorld {
    /// Unit quaternion `(x, y, z, w)` in world space.
    pub rot: [f32; 4],
    /// World-space position in metres.
    pub pos: [f32; 3],
    /// Accumulated world scale. Always 1 for a body skeleton; the facial
    /// expression set writes it and a helper joint's effect is exactly this
    /// scale acting on its children's offsets.
    pub scale: [f32; 3],
}

#[derive(Clone, Debug)]
pub struct Pose {
    pub bones: Vec<BoneWorld>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bounds {
    pub min: [f32; 3],
    pub max: [f32; 3],
}

impl Bounds {
    pub fn size(&self) -> [f32; 3] {
        [self.max[0] - self.min[0], self.max[1] - self.min[1], self.max[2] - self.min[2]]
    }
}

#[inline]
pub fn quat_mul(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    let (ax, ay, az, aw) = (a[0], a[1], a[2], a[3]);
    let (bx, by, bz, bw) = (b[0], b[1], b[2], b[3]);
    [
        aw * bx + ax * bw + ay * bz - az * by,
        aw * by - ax * bz + ay * bw + az * bx,
        aw * bz + ax * by - ay * bx + az * bw,
        aw * bw - ax * bx - ay * by - az * bz,
    ]
}

/// Rotate `v` by unit quaternion `q`.
#[inline]
pub fn quat_rotate(q: [f32; 4], v: [f32; 3]) -> [f32; 3] {
    let (x, y, z, w) = (q[0], q[1], q[2], q[3]);
    let (vx, vy, vz) = (v[0], v[1], v[2]);
    let tx = 2.0 * (y * vz - z * vy);
    let ty = 2.0 * (z * vx - x * vz);
    let tz = 2.0 * (x * vy - y * vx);
    [
        vx + w * tx + (y * tz - z * ty),
        vy + w * ty + (z * tx - x * tz),
        vz + w * tz + (x * ty - y * tx),
    ]
}

impl Pose {
    /// Compose the local bind pose in `sk` along the parent tree in `rig`.
    ///
    /// # Panics
    /// If `sk` and `rig` disagree on bone count, or if the rig is not
    /// topologically ordered. Both are programmer errors, checked by
    /// [`Rig::validate`](crate::rig::Rig::validate) and `skn::parse_with_rig`.
    pub fn compose(sk: &Skeleton, rig: &Rig) -> Pose {
        assert_eq!(sk.bones.len(), rig.len(), "skeleton/rig bone count mismatch");
        let n = sk.bones.len();
        let mut out = vec![
            BoneWorld { rot: [0.0, 0.0, 0.0, 1.0], pos: [0.0; 3], scale: [1.0; 3] };
            n
        ];
        for i in 0..n {
            let local = sk.bones[i];
            match rig.parent(i) {
                None => {
                    out[i] = BoneWorld {
                        rot: local.rot,
                        pos: local.trans,
                        scale: local.scale,
                    };
                }
                Some(p) => {
                    debug_assert!(p < i, "rig must be topologically ordered");
                    let pw = out[p];
                    let dt = quat_rotate(pw.rot, local.trans);
                    out[i] = BoneWorld {
                        rot: quat_mul(pw.rot, local.rot),
                        // A parent's scale multiplies its child's offset, which
                        // is how a scale-only helper joint moves anything at all.
                        pos: [
                            pw.pos[0] + dt[0] * pw.scale[0],
                            pw.pos[1] + dt[1] * pw.scale[1],
                            pw.pos[2] + dt[2] * pw.scale[2],
                        ],
                        scale: [
                            pw.scale[0] * local.scale[0],
                            pw.scale[1] * local.scale[1],
                            pw.scale[2] * local.scale[2],
                        ],
                    };
                }
            }
        }
        Pose { bones: out }
    }

    pub fn bounds(&self) -> Bounds {
        let mut min = [f32::INFINITY; 3];
        let mut max = [f32::NEG_INFINITY; 3];
        for b in &self.bones {
            for k in 0..3 {
                min[k] = min[k].min(b.pos[k]);
                max[k] = max[k].max(b.pos[k]);
            }
        }
        Bounds { min, max }
    }

    /// Inverse bind matrix as a column-major `mat4`, the form glTF requires in
    /// `skin.inverseBindMatrices`.
    pub fn inverse_bind(&self, i: usize) -> [[f32; 4]; 4] {
        let b = self.bones[i];
        // Inverse of (R, t) is (R^-1, -R^-1 t). Conjugate of a unit quat is its inverse.
        let qi = [-b.rot[0], -b.rot[1], -b.rot[2], b.rot[3]];
        let t = [-b.pos[0], -b.pos[1], -b.pos[2]];
        let ti = quat_rotate(qi, t);
        quat_pos_to_mat4(qi, ti)
    }
}

/// Column-major 4x4 from a rotation and translation, with no scale.
pub fn quat_pos_to_mat4(q: [f32; 4], t: [f32; 3]) -> [[f32; 4]; 4] {
    quat_pos_scale_to_mat4(q, t, [1.0; 3])
}

/// Column-major 4x4 from a rotation, translation and scale: `T * R * S`, which is
/// the order the skinning math expects (scale in the bone's own space).
pub fn quat_pos_scale_to_mat4(q: [f32; 4], t: [f32; 3], s: [f32; 3]) -> [[f32; 4]; 4] {
    let mut m = quat_pos_to_mat4_unscaled(q, t);
    for c in 0..3 {
        for r in 0..3 {
            m[c][r] *= s[c];
        }
    }
    m
}

fn quat_pos_to_mat4_unscaled(q: [f32; 4], t: [f32; 3]) -> [[f32; 4]; 4] {
    let (x, y, z, w) = (q[0], q[1], q[2], q[3]);
    let (x2, y2, z2) = (x + x, y + y, z + z);
    let (xx, xy, xz) = (x * x2, x * y2, x * z2);
    let (yy, yz, zz) = (y * y2, y * z2, z * z2);
    let (wx, wy, wz) = (w * x2, w * y2, w * z2);
    [
        [1.0 - (yy + zz), xy + wz, xz - wy, 0.0],
        [xy - wz, 1.0 - (xx + zz), yz + wx, 0.0],
        [xz + wy, yz - wx, 1.0 - (xx + yy), 0.0],
        [t[0], t[1], t[2], 1.0],
    ]
}

/// Column-major matrix product `a * b`.
pub fn mat4_mul(a: &[[f32; 4]; 4], b: &[[f32; 4]; 4]) -> [[f32; 4]; 4] {
    let mut out = [[0f32; 4]; 4];
    for c in 0..4 {
        for r in 0..4 {
            let mut s = 0.0;
            for k in 0..4 {
                s += a[k][r] * b[c][k];
            }
            out[c][r] = s;
        }
    }
    out
}

/// Inverse of an affine matrix `[M | t]` whose 3x3 part is `R * S`.
///
/// Falls back to the orthonormal fast path when there is no scale, and otherwise
/// inverts the 3x3 properly: a bone with scale makes `Rᵀ` the wrong inverse, and
/// the head skin delta multiplies such matrices together.
pub fn mat4_inverse_affine(m: &[[f32; 4]; 4]) -> [[f32; 4]; 4] {
    let t = [m[3][0], m[3][1], m[3][2]];
    // Column-major: m[c][r]. The 3x3 is [c0 c1 c2].
    let a = [
        [m[0][0], m[1][0], m[2][0]],
        [m[0][1], m[1][1], m[2][1]],
        [m[0][2], m[1][2], m[2][2]],
    ];
    let det = a[0][0] * (a[1][1] * a[2][2] - a[1][2] * a[2][1])
        - a[0][1] * (a[1][0] * a[2][2] - a[1][2] * a[2][0])
        + a[0][2] * (a[1][0] * a[2][1] - a[1][1] * a[2][0]);
    let id = if det.abs() < 1e-12 { 1.0 } else { 1.0 / det };
    let inv = [
        [
            (a[1][1] * a[2][2] - a[1][2] * a[2][1]) * id,
            (a[0][2] * a[2][1] - a[0][1] * a[2][2]) * id,
            (a[0][1] * a[1][2] - a[0][2] * a[1][1]) * id,
        ],
        [
            (a[1][2] * a[2][0] - a[1][0] * a[2][2]) * id,
            (a[0][0] * a[2][2] - a[0][2] * a[2][0]) * id,
            (a[0][2] * a[1][0] - a[0][0] * a[1][2]) * id,
        ],
        [
            (a[1][0] * a[2][1] - a[1][1] * a[2][0]) * id,
            (a[0][1] * a[2][0] - a[0][0] * a[2][1]) * id,
            (a[0][0] * a[1][1] - a[0][1] * a[1][0]) * id,
        ],
    ];
    // `inv` is row-major, the matrix is column-major, so column c of the result
    // is row c of `inv` transposed.
    let it = [
        -(inv[0][0] * t[0] + inv[0][1] * t[1] + inv[0][2] * t[2]),
        -(inv[1][0] * t[0] + inv[1][1] * t[1] + inv[1][2] * t[2]),
        -(inv[2][0] * t[0] + inv[2][1] * t[1] + inv[2][2] * t[2]),
    ];
    [
        [inv[0][0], inv[1][0], inv[2][0], 0.0],
        [inv[0][1], inv[1][1], inv[2][1], 0.0],
        [inv[0][2], inv[1][2], inv[2][2], 0.0],
        [it[0], it[1], it[2], 1.0],
    ]
}

/// Transform a point by an affine matrix (w = 1).
pub fn mat4_transform_point(m: &[[f32; 4]; 4], p: [f32; 3]) -> [f32; 3] {
    [
        m[0][0] * p[0] + m[1][0] * p[1] + m[2][0] * p[2] + m[3][0],
        m[0][1] * p[0] + m[1][1] * p[1] + m[2][1] * p[2] + m[3][1],
        m[0][2] * p[0] + m[1][2] * p[1] + m[2][2] * p[2] + m[3][2],
    ]
}

/// Transform a direction by an affine matrix (w = 0, ignores translation).
pub fn mat4_transform_dir(m: &[[f32; 4]; 4], p: [f32; 3]) -> [f32; 3] {
    [
        m[0][0] * p[0] + m[1][0] * p[1] + m[2][0] * p[2],
        m[0][1] * p[0] + m[1][1] * p[1] + m[2][1] * p[2],
        m[0][2] * p[0] + m[1][2] * p[1] + m[2][2] * p[2],
    ]
}

impl Pose {
    /// World matrix for bone `i`, including accumulated scale.
    pub fn world_matrix(&self, i: usize) -> [[f32; 4]; 4] {
        let b = self.bones[i];
        quat_pos_scale_to_mat4(b.rot, b.pos, b.scale)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `W · inverse(W)` must be the identity for a rotation that is not symmetric
    /// and a non-trivial translation. The old inverse negated `R t` instead of
    /// `Rᵀ t`, so a rotated bone with an offset came back displaced.
    #[test]
    fn affine_inverse_undoes_a_rotated_and_translated_matrix() {
        let a = 0.9f32 / 2.0;
        let q = [a.sin(), 0.0, 0.0, a.cos()]; // 0.9 rad about X
        let m = quat_pos_to_mat4(q, [0.3, -1.2, 0.5]);
        let inv = mat4_inverse_affine(&m);
        let id = mat4_mul(&m, &inv);
        for c in 0..4 {
            for r in 0..4 {
                let want = if c == r { 1.0 } else { 0.0 };
                assert!((id[c][r] - want).abs() < 1e-5, "[{c}][{r}] = {}", id[c][r]);
            }
        }
        let p = [0.7, 0.2, -0.4];
        let back = mat4_transform_point(&inv, mat4_transform_point(&m, p));
        for i in 0..3 {
            assert!((back[i] - p[i]).abs() < 1e-5, "{back:?}");
        }
    }

    #[test]
    fn identity_rotation_leaves_vector_alone() {
        let v = [1.0, 2.0, 3.0];
        let r = quat_rotate([0.0, 0.0, 0.0, 1.0], v);
        for k in 0..3 {
            assert!((r[k] - v[k]).abs() < 1e-6);
        }
    }

    #[test]
    fn quarter_turn_about_y_maps_x_to_minus_z() {
        // (x,y,z,w) for +90deg about Y is (0, sin45, 0, cos45).
        let s = std::f32::consts::FRAC_1_SQRT_2;
        let r = quat_rotate([0.0, s, 0.0, s], [1.0, 0.0, 0.0]);
        assert!((r[0] - 0.0).abs() < 1e-5, "{r:?}");
        assert!((r[2] + 1.0).abs() < 1e-5, "{r:?}");
    }

    #[test]
    fn inverse_bind_inverts_the_bind_transform() {
        let s = std::f32::consts::FRAC_1_SQRT_2;
        let pose = Pose {
            bones: vec![BoneWorld {
                rot: [0.0, s, 0.0, s],
                pos: [1.0, 2.0, 3.0],
                scale: [1.0; 3],
            }],
        };
        let m = pose.inverse_bind(0);
        // Rotating the bind position by the inverse rotation then translating
        // must land at the origin: ibm * (R|t) == identity.
        let m_inv = quat_pos_to_mat4([0.0, s, 0.0, s], [1.0, 2.0, 3.0]);
        for row in 0..4 {
            for col in 0..4 {
                let mut acc = 0.0;
                for k in 0..4 {
                    acc += m[k][row] * m_inv[col][k];
                }
                let expect = if row == col { 1.0 } else { 0.0 };
                assert!((acc - expect).abs() < 1e-4, "component ({row},{col}) = {acc}");
            }
        }
    }
}
