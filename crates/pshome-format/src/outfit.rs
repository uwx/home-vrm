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

use crate::mdl::{attr, BlendTarget, Element, Mdl};
use crate::pose::{
    mat4_inverse_affine, mat4_mul, mat4_transform_dir, mat4_transform_point, Pose,
};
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

    // The merged model is what the GLB writer sees, so it must already present a
    // single target list: glTF requires every primitive of one mesh to declare
    // the same morph targets, and the body's `fatshape`/`thinshape` are two of
    // the head's 55.
    share_blend_targets(&mut out);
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

type Mat4 = [[f32; 4]; 4];

/// Attach head-rig items to the body, skinned the way the engine skins them.
///
/// Head items — the base head, hair, hats, headphones — store their vertices in
/// the head aux rig's model space (root `Spine3`) and weight them to that rig's
/// bones. The rig object declares which head bones the engine maps onto the body
/// by name (`Spine3`, `Neck`, `Neck1`, `Head`, …); every other head bone (jaw,
/// eyes, …) hangs off one of those.
///
/// At runtime a vertex follows `Σ wᵢ · W_body[bᵢ] · inverse(W_head[bᵢ])`, where
/// `bᵢ` is the body bone a head bone maps to. That is the identity-like case only
/// if the head rig's bind pose is expressed the same way as the body's, and the
/// two genders differ: the female head rig's root has no rotation of its own, so
/// the mapping reduces to a rigid attach by `Spine3`; the male head rig's root
/// carries the body's `Spine3` pitch, so a rigid attach rotated it a second time
/// and left the male head pitched up and about 3 cm too far back.
///
/// So each vertex is baked into body space through that blend, and its weights
/// are remapped onto the body bones, so the neck keeps deforming with the head
/// and the export stays on one skin. Head bones with no body counterpart follow
/// their nearest mapped ancestor.
///
/// Morph deltas are baked by the same per-vertex blend, as directions: the base
/// position already carries the per-bone translation, so applying it to the delta
/// too would double it. Vertex indices need no remapping — the bake rewrites
/// streams in place and never reorders vertices — but each element is then given
/// one shared target list (see [`share_blend_targets`]), since glTF addresses
/// morph targets by index across a whole mesh.
pub fn attach_head(
    items: &[Mdl],
    head_sk: &Skeleton,
    head_rig: &Rig,
    body_pose: &Pose,
    body_rig: &Rig,
) -> Result<Mdl, String> {
    attach_head_deformed(items, head_sk, head_rig, body_pose, body_rig, None)
}

/// [`attach_head`], additionally applying a face deformation.
///
/// `deform_sk` is the same skeleton with joint channels baked in. The head mesh
/// is authored in the bind pose, and the bind terms below cancel a straight
/// substitution, so the deformation has to be appended as a skinning delta
/// `D_a = pose(a) * inverse(bind(a))` - `M_a * D_a` - rather than by passing the
/// deformed skeleton in as if it were the bind.
pub fn attach_head_deformed(
    items: &[Mdl],
    head_sk: &Skeleton,
    head_rig: &Rig,
    body_pose: &Pose,
    body_rig: &Rig,
    deform_sk: Option<&Skeleton>,
) -> Result<Mdl, String> {
    let spine3 = body_rig
        .index_of("Spine3")
        .ok_or("body rig has no Spine3 to anchor the head rig to")?;
    if body_rig.index_of("Head").is_none() {
        return Err("body rig has no Head bone to bind to".into());
    }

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

    let mut skin = head_skin_matrices(head_rig, &head_pose, body_rig, body_pose, spine3);
    if let Some(dsk) = deform_sk {
        let dpose = Pose::compose(dsk, head_rig);
        for (a, entry) in skin.iter_mut().enumerate() {
            let delta = mat4_mul(
                &dpose.world_matrix(a),
                &mat4_inverse_affine(&head_pose.world_matrix(a)),
            );
            entry.1 = mat4_mul(&entry.1, &delta);
        }
    }
    // Used only for a stray element that carries no skin streams at all.
    let rigid = body_pose.world_matrix(spine3);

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
            bake_head_element(&mut e, &skin, &rigid);
            out.elements.push(e);
        }
    }
    share_blend_targets(&mut out);
    Ok(out)
}

/// Give every element the same morph-target list, in the same order.
///
/// glTF requires every primitive of one mesh to declare the same target count,
/// and a target's meaning is its index — so merging cannot simply concatenate
/// the elements' own lists. The union of hashes is built in first-seen order
/// across the model's elements, which is the head's own blend-index order for
/// the first element that carries each target, and every element is then given
/// that list: a target it did not have becomes an empty delta list. An element
/// with no targets of its own therefore reports zero movement for them, which is
/// exactly what padding it costs.
///
/// A model with no targets at all is left untouched, so exports without morphs
/// keep byte-identical output.
///
/// Both `attach_head` and `merge` run this, so a model that reaches the GLB
/// writer already presents one target list; the writer can take the first
/// non-empty element's list as the mesh's morph names.
pub(crate) fn share_blend_targets(m: &mut Mdl) {
    // A target is identified by its slot, so a hash that occurs twice within one
    // element keeps two slots: the shared list repeats a hash as often as the
    // element that carries it most often does. Collapsing them would silently
    // drop one target's deltas.
    let mut hashes: Vec<u32> = Vec::new();
    let mut slots: Vec<usize> = Vec::new();
    for e in &m.elements {
        let mut counts: Vec<(u32, usize)> = Vec::new();
        for t in &e.blend {
            match counts.iter_mut().find(|(h, _)| *h == t.name_hash) {
                Some(c) => c.1 += 1,
                None => counts.push((t.name_hash, 1)),
            }
        }
        for (h, n) in counts {
            match hashes.iter().position(|x| *x == h) {
                Some(i) => slots[i] = slots[i].max(n),
                None => {
                    hashes.push(h);
                    slots.push(n);
                }
            }
        }
    }
    if hashes.is_empty() {
        return;
    }
    let shared: Vec<u32> = hashes
        .iter()
        .zip(&slots)
        .flat_map(|(&h, &n)| std::iter::repeat(h).take(n))
        .collect();

    for e in &mut m.elements {
        let mut old = std::mem::take(&mut e.blend);
        // `remove` takes the earliest remaining occurrence, so repeated hashes
        // fill their slots in the element's original order.
        e.blend = shared
            .iter()
            .map(|&h| match old.iter().position(|t| t.name_hash == h) {
                Some(i) => old.remove(i),
                None => BlendTarget { name_hash: h, deltas: Vec::new() },
            })
            .collect();
    }
}

/// For each head-rig bone: the body bone it follows and the matrix carrying a
/// vertex bound to it from head-rig bind space into body bind space.
///
/// A head bone with no body counterpart is paired with its nearest ancestor that
/// has one, matrix included: in the bind pose a descendant's skin matrix equals
/// its mapped ancestor's.
fn head_skin_matrices(
    head_rig: &Rig,
    head_pose: &Pose,
    body_rig: &Rig,
    body_pose: &Pose,
    fallback_body: usize,
) -> Vec<(usize, Mat4)> {
    (0..head_rig.len())
        .map(|h| {
            let mut a = h;
            let body_bone = loop {
                if let Some(b) = body_rig.index_of(head_rig.name(a)) {
                    break b;
                }
                match head_rig.parent(a) {
                    Some(p) => a = p,
                    None => break fallback_body,
                }
            };
            let m = mat4_mul(
                &body_pose.world_matrix(body_bone),
                &mat4_inverse_affine(&head_pose.world_matrix(a)),
            );
            (body_bone, m)
        })
        .collect()
}

/// Bake one element into body space and remap its weights onto body bones.
fn bake_head_element(e: &mut Element, skin: &[(usize, Mat4)], rigid: &Mat4) {
    let nv = e.num_vertices as usize;
    let pi = e.streams.iter().position(|s| s.name_hash == attr::POSITION);
    let ni = e.streams.iter().position(|s| s.name_hash == attr::NORMAL);
    let ji = e.streams.iter().position(|s| s.name_hash == attr::BLEND_INDICES);
    let wi = e.streams.iter().position(|s| s.name_hash == attr::BLEND_WEIGHTS);

    let (Some(ji), Some(wi)) = (ji, wi) else {
        // No skin: carry the element rigidly with Spine3, as a static prop.
        if let Some(pi) = pi {
            let s = &mut e.streams[pi];
            for v in 0..nv.min(s.data.len() / 3) {
                let p = [s.data[v * 3], s.data[v * 3 + 1], s.data[v * 3 + 2]];
                let q = mat4_transform_point(rigid, p);
                s.data[v * 3..v * 3 + 3].copy_from_slice(&q);
            }
        }
        if let Some(ni) = ni {
            let s = &mut e.streams[ni];
            let c = s.components_per_vertex().max(3);
            for v in 0..nv.min(s.data.len() / c) {
                let n = [s.data[v * c], s.data[v * c + 1], s.data[v * c + 2]];
                let d = normalized(mat4_transform_dir(rigid, n));
                s.data[v * c..v * c + 3].copy_from_slice(&d);
            }
        }
        // A morph delta is a displacement, so it takes the same rigid motion
        // without the translation: only the rotation part applies.
        let baked = e
            .stream(attr::POSITION)
            .map(|s| s.data.len() / 3)
            .unwrap_or(nv)
            .min(nv);
        for t in &mut e.blend {
            t.deltas.retain_mut(|(v, d)| {
                if *v as usize >= baked {
                    return false;
                }
                *d = mat4_transform_dir(rigid, *d);
                true
            });
        }
        return;
    };

    let wc = e.streams[wi].components_per_vertex().max(1);
    let idx_in = e.streams[ji].data.clone();
    let w_in = e.streams[wi].data.clone();
    let mut idx_out = idx_in.clone();
    let mut w_out = w_in.clone();
    let mut pos = pi.map(|i| e.streams[i].data.clone());
    let mut nrm = ni.map(|i| e.streams[i].data.clone());
    let nc = ni.map(|i| e.streams[i].components_per_vertex().max(3)).unwrap_or(3);

    for v in 0..nv {
        let (buf, n) = blend_influences(&idx_in, &w_in, wc, v);
        let inf = &buf[..n];
        let mat_of = |h: usize| skin.get(h).copied().unwrap_or(skin[0]);

        if let Some(p) = pos.as_mut() {
            if v * 3 + 3 <= p.len() {
                let src = [p[v * 3], p[v * 3 + 1], p[v * 3 + 2]];
                let mut acc = [0f32; 3];
                for (h, w) in inf {
                    let q = mat4_transform_point(&mat_of(*h).1, src);
                    for d in 0..3 {
                        acc[d] += q[d] * w;
                    }
                }
                p[v * 3..v * 3 + 3].copy_from_slice(&acc);
            }
        }
        if let Some(n) = nrm.as_mut() {
            if v * nc + 3 <= n.len() {
                let src = [n[v * nc], n[v * nc + 1], n[v * nc + 2]];
                let mut acc = [0f32; 3];
                for (h, w) in inf {
                    let q = mat4_transform_dir(&mat_of(*h).1, src);
                    for d in 0..3 {
                        acc[d] += q[d] * w;
                    }
                }
                let d = normalized(acc);
                n[v * nc..v * nc + 3].copy_from_slice(&d);
            }
        }

        // Remap onto body bones, merging head bones that share a target.
        let mut merged: Vec<(usize, f32)> = Vec::with_capacity(inf.len());
        for (h, w) in inf {
            let b = mat_of(*h).0;
            match merged.iter_mut().find(|(mb, _)| *mb == b) {
                Some(slot) => slot.1 += *w,
                None => merged.push((b, *w)),
            }
        }
        merged.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
        for k in 0..wc {
            let (b, w) = merged.get(k).copied().unwrap_or((merged[0].0, 0.0));
            if v * 4 + k < idx_out.len() {
                idx_out[v * 4 + k] = b as f32;
            }
            if v * wc + k < w_out.len() {
                w_out[v * wc + k] = w;
            }
        }
        // Index slots beyond the stored weights (the padding slot, plus the third
        // for 2-weight models) carry no weight but must still name a bone that
        // exists in the body skin.
        for k in wc..4 {
            if v * 4 + k < idx_out.len() {
                idx_out[v * 4 + k] = merged[0].0 as f32;
            }
        }
    }

    // The bake rewrites streams in place and never reorders vertices, so a morph
    // delta's vertex index is already the index of the vertex it moves; only the
    // count can be wrong, and `bake_blend_deltas` drops those. Bound on the
    // positions actually present, since a truncated stream stops the bake early.
    let baked = pos.as_ref().map(|p| p.len() / 3).unwrap_or(nv).min(nv);

    if let (Some(pi), Some(p)) = (pi, pos) {
        e.streams[pi].data = p;
    }
    if let (Some(ni), Some(n)) = (ni, nrm) {
        e.streams[ni].data = n;
    }
    e.streams[ji].data = idx_out;
    e.streams[wi].data = w_out;

    bake_blend_deltas(e, &idx_in, &w_in, wc, baked, skin);
}

/// Skin one vertex's morph deltas into body space.
///
/// A delta is the displacement of a vertex from its base position, so it follows
/// the same blended skin matrix as POSITION but as a direction: the per-bone
/// translation is already accounted for by the already-baked base position and
/// would be applied twice if the deltas were transformed as points. Weights and
/// vertex indices are the element's own, taken before the weight remap so a head
/// bone that merged into a body ancestor contributes with its original weight.
///
/// `skin[0]` is the fallback for an out-of-range bone, matching POSITION.
fn bake_blend_deltas(
    e: &mut Element,
    idx_in: &[f32],
    w_in: &[f32],
    wc: usize,
    nv: usize,
    skin: &[(usize, Mat4)],
) {
    if e.blend.is_empty() {
        return;
    }
    for t in &mut e.blend {
        // A delta naming a vertex past the element is stale data; drop it rather
        // than ship an index the merged primitive cannot address.
        t.deltas.retain_mut(|(v, d)| {
            let v = *v as usize;
            if v >= nv {
                return false;
            }
            let (buf, n) = blend_influences(idx_in, w_in, wc, v);
            let mut acc = [0f32; 3];
            for (h, w) in &buf[..n] {
                let m = &skin.get(*h).copied().unwrap_or(skin[0]).1;
                let q = mat4_transform_dir(m, *d);
                for k in 0..3 {
                    acc[k] += q[k] * w;
                }
            }
            *d = acc;
            true
        });
    }
}

/// A vertex's skin influences, normalised to sum to one.
///
/// Only the explicit weights count; the fourth index slot is padding, so iterate
/// the weights (see `tpose::Tpose::influences`). A vertex with no usable weight
/// falls back to bone 0, as the rest of the bake does.
///
/// Returns the buffer and how many of its four slots are used. A head model
/// stores at most three weights and four indices; a corrupt size beyond four is
/// clamped, since a glTF primitive carries one `JOINTS_0` set of four anyway.
fn blend_influences(idx_in: &[f32], w_in: &[f32], wc: usize, v: usize) -> ([(usize, f32); 4], usize) {
    let mut buf = [(0usize, 0.0f32); 4];
    let mut n = 0;
    for k in 0..wc.min(4) {
        let (ib, wb) = (v * 4 + k, v * wc + k);
        if ib >= idx_in.len() || wb >= w_in.len() {
            break;
        }
        if w_in[wb] > 1e-6 {
            buf[n] = (idx_in[ib] as usize, w_in[wb]);
            n += 1;
        }
    }
    if n == 0 {
        buf[0] = (0, 1.0);
        n = 1;
    }
    let sum: f32 = buf[..n].iter().map(|(_, w)| *w).sum();
    for slot in buf[..n].iter_mut() {
        slot.1 /= sum;
    }
    (buf, n)
}

fn normalized(v: [f32; 3]) -> [f32; 3] {
    let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if len > 1e-6 {
        [v[0] / len, v[1] / len, v[2] / len]
    } else {
        v
    }
}

fn head_rig_ids() -> &'static [u32] {
    crate::rig::HEAD_IDS
}

#[cfg(test)]
mod head_attach_tests {
    use super::*;
    use crate::builtin;
    use crate::mdl::{ComponentType, Stream};
    use crate::rig::Gender;
    use crate::skn;

    struct Pair {
        body_rig: &'static Rig,
        body_sk: Skeleton,
        head_rig: &'static Rig,
        head_sk: Skeleton,
    }

    fn pair(gender: Gender) -> Pair {
        let load = |body: bool| {
            let b = builtin::ALL
                .iter()
                .find(|b| b.body == body && b.gender == gender)
                .expect("embedded skeleton");
            let rig = Rig::for_avatar_id(b.id).expect("rig");
            (rig, skn::parse_with_rig(b.bytes, rig).expect("parse"))
        };
        let (body_rig, body_sk) = load(true);
        let (head_rig, head_sk) = load(false);
        Pair { body_rig, body_sk, head_rig, head_sk }
    }

    fn stream(name_hash: u32, component: ComponentType, size: u8, data: Vec<f32>) -> Stream {
        Stream { name_hash, offset: 0, component, size, normalized: false, data }
    }

    /// One vertex at `pos`, normal +Z, bound 100% to head-rig bone `bone`.
    fn head_model(head_rig: &Rig, bone: usize, pos: [f32; 3]) -> Mdl {
        let e = Element {
            name_hash: 1,
            primitive_type: 4,
            indices: Vec::new(),
            num_vertices: 1,
            vertex_stride: 44,
            streams: vec![
                stream(attr::POSITION, ComponentType::Float32, 3, pos.to_vec()),
                stream(attr::NORMAL, ComponentType::Float32, 3, vec![0.0, 0.0, 1.0]),
                stream(
                    attr::BLEND_INDICES,
                    ComponentType::UnsignedByte,
                    4,
                    vec![bone as f32, 0.0, 0.0, 0.0],
                ),
                stream(
                    attr::BLEND_WEIGHTS,
                    ComponentType::X11Y11Z10Normalized,
                    3,
                    vec![1.0, 0.0, 0.0],
                ),
            ],
            material_hash: 0,
            flags: 0,
            explicit_material: None,
            blend: Vec::new(),
        };
        Mdl {
            version: 0x103,
            skeleton_id: head_rig.avatar_id,
            joint_count: head_rig.len() as u32,
            elements: vec![e],
            materials: Vec::new(),
            bound: [0.0; 4],
            lod: 0,
        }
    }

    fn attach(p: &Pair, bone: usize, pos: [f32; 3]) -> Mdl {
        let body_pose = Pose::compose(&p.body_sk, p.body_rig);
        attach_head(&[head_model(p.head_rig, bone, pos)], &p.head_sk, p.head_rig, &body_pose, p.body_rig)
            .expect("attach")
    }

    fn position(m: &Mdl) -> [f32; 3] {
        let d = &m.elements[0].stream(attr::POSITION).unwrap().data;
        [d[0], d[1], d[2]]
    }

    fn close(a: [f32; 3], b: [f32; 3], tol: f32) -> bool {
        (0..3).all(|i| (a[i] - b[i]).abs() < tol)
    }

    /// The head rig's `Head` joint must land on the body's `Head` joint.
    ///
    /// Regression: attaching by `Spine3` alone put the head rig's `Head` joint
    /// about 3 cm off the body's, because the head rig's root is already pitched.
    #[test]
    fn the_head_joint_lands_on_the_body_head_joint() {
        for g in [Gender::Female, Gender::Male] {
            let p = pair(g);
            let head_pose = Pose::compose(&p.head_sk, p.head_rig);
            let body_pose = Pose::compose(&p.body_sk, p.body_rig);
            let hr = p.head_rig.index_of("Head").unwrap();
            let bh = p.body_rig.index_of("Head").unwrap();
            let got = position(&attach(&p, hr, head_pose.bones[hr].pos));
            let want = body_pose.bones[bh].pos;
            assert!(
                close(got, want, 1e-4),
                "{g:?}: head joint at {got:?}, body Head at {want:?}"
            );
        }
    }

    /// A vertex bound to the shared `Spine3` keeps its offset from it, measured in
    /// each rig's own `Spine3` frame.
    #[test]
    fn a_spine3_vertex_keeps_its_offset_from_spine3() {
        for g in [Gender::Female, Gender::Male] {
            let p = pair(g);
            let head_pose = Pose::compose(&p.head_sk, p.head_rig);
            let body_pose = Pose::compose(&p.body_sk, p.body_rig);
            let root = p.head_rig.index_of("Spine3").unwrap();
            let s3 = p.body_rig.index_of("Spine3").unwrap();
            let local = [0.01, 0.12, 0.03];
            let got = position(&attach(&p, root, local));
            let in_frame = mat4_transform_point(&mat4_inverse_affine(&head_pose.world_matrix(root)), local);
            let want = mat4_transform_point(&body_pose.world_matrix(s3), in_frame);
            assert!(close(got, want, 1e-4), "{g:?}: {got:?} vs {want:?}");
        }
    }

    /// Face bones have no body counterpart; they must follow the `Head` joint.
    #[test]
    fn an_unmapped_face_bone_follows_the_head() {
        let p = pair(Gender::Female);
        let head_pose = Pose::compose(&p.head_sk, p.head_rig);
        let body_pose = Pose::compose(&p.body_sk, p.body_rig);
        let unmapped = (0..p.head_rig.len())
            .find(|&i| p.body_rig.index_of(p.head_rig.name(i)).is_none())
            .expect("a face-only bone");
        let hr = p.head_rig.index_of("Head").unwrap();
        let bh = p.body_rig.index_of("Head").unwrap();

        let pos = head_pose.bones[unmapped].pos;
        let got = position(&attach(&p, unmapped, pos));
        // A bone riding on Head moves by the same rigid transform as Head.
        let m = mat4_mul(
            &body_pose.world_matrix(bh),
            &mat4_inverse_affine(&head_pose.world_matrix(hr)),
        );
        let want = mat4_transform_point(&m, pos);
        assert!(
            close(got, want, 1e-4),
            "{}: {got:?} vs {want:?}",
            p.head_rig.name(unmapped)
        );
    }

    /// Weights end up on valid body bones, sum to one, and normals stay unit.
    #[test]
    fn remapped_weights_are_valid_body_bones() {
        let p = pair(Gender::Female);
        let hr = p.head_rig.index_of("Head").unwrap();
        let m = attach(&p, hr, [0.0, 0.3, 0.03]);
        let e = &m.elements[0];
        let ji = &e.stream(attr::BLEND_INDICES).unwrap().data;
        let wi = &e.stream(attr::BLEND_WEIGHTS).unwrap().data;
        for k in 0..4 {
            assert!((ji[k] as usize) < p.body_rig.len(), "index {k} = {}", ji[k]);
        }
        assert_eq!(ji[0] as usize, p.body_rig.index_of("Head").unwrap());
        assert!((wi.iter().sum::<f32>() - 1.0).abs() < 1e-6, "{wi:?}");
        let n = &e.stream(attr::NORMAL).unwrap().data;
        let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
        assert!((len - 1.0).abs() < 1e-5, "normal length {len}");
        assert_eq!(m.skeleton_id, p.body_rig.avatar_id);
    }

    /// Why a rigid attach by `Spine3` is wrong for both genders.
    ///
    /// A head rig's root carries a small pitch of its own (5.5 degrees on the
    /// female rig, 4.6 on the male), so its vertices are not in `Spine3`'s frame.
    /// Attaching rigidly by `Spine3` rotated the head a second time: pitched it up
    /// and pushed it back, about 3 cm at the nose. The per-bone mapping accounts
    /// for the root rotation by construction.
    ///
    /// (The female used to pass as "unaffected": the embedded female head rig came
    /// from a suit bundle whose root had no rotation. The canonical rig from the
    /// rig object, which every plain head item is authored against, does.)
    #[test]
    fn both_head_rigs_need_more_than_a_rigid_spine3_attach() {
        for g in [Gender::Female, Gender::Male] {
            let p = pair(g);
            let head_pose = Pose::compose(&p.head_sk, p.head_rig);
            let body_pose = Pose::compose(&p.body_sk, p.body_rig);
            let s3 = p.body_rig.index_of("Spine3").unwrap();
            let rigid = body_pose.world_matrix(s3);
            let skin = head_skin_matrices(p.head_rig, &head_pose, p.body_rig, &body_pose, s3);
            let mut max = 0f32;
            for name in ["Spine3", "Neck", "Neck1", "Head", "LeftShoulder", "RightShoulder"] {
                let m = &skin[p.head_rig.index_of(name).unwrap()].1;
                for c in 0..4 {
                    for r in 0..4 {
                        max = max.max((m[c][r] - rigid[c][r]).abs());
                    }
                }
            }
            assert!(max > 1e-3, "{g:?}: a rigid attach would already be right ({max})");

            // Descendants resolve to a mapped ancestor, so face bones follow it too.
            let nul = p.head_rig.index_of("NULL").unwrap();
            assert_eq!(p.body_rig.name(skin[nul].0), "Head", "{g:?}");
        }
    }

    /// Version-0x101 models (the ponytail hair) store two weights and four indices
    /// such as `[48, 48, 48, 48]`. Every index slot, used or not, must come out as
    /// a body bone: a stray head-rig index (the rig has 92 bones, the body skin 81)
    /// made viewers crash on a joint that does not exist.
    #[test]
    fn a_two_weight_model_leaves_no_stray_head_rig_index() {
        let p = pair(Gender::Female);
        let high = (p.body_rig.len() + 4) as f32; // a head-rig-only index
        let mut m = head_model(p.head_rig, 0, [0.0, 0.3, 0.03]);
        {
            let e = &mut m.elements[0];
            e.num_vertices = 2;
            for s in e.streams.iter_mut() {
                match s.name_hash {
                    attr::POSITION => s.data = vec![0.0, 0.3, 0.03, 0.0, 0.31, 0.03],
                    attr::NORMAL => s.data = vec![0.0, 0.0, 1.0, 0.0, 0.0, 1.0],
                    attr::BLEND_INDICES => s.data = vec![high, high, high, high, 7.0, 7.0, 7.0, 7.0],
                    attr::BLEND_WEIGHTS => {
                        s.component = ComponentType::SignedShortNormalized;
                        s.size = 2;
                        s.data = vec![1.0, 0.0, 1.0, 0.0];
                    }
                    _ => {}
                }
            }
        }
        let body_pose = Pose::compose(&p.body_sk, p.body_rig);
        let out = attach_head(&[m], &p.head_sk, p.head_rig, &body_pose, p.body_rig).unwrap();
        let ji = &out.elements[0].stream(attr::BLEND_INDICES).unwrap().data;
        assert_eq!(ji.len(), 8);
        for (i, j) in ji.iter().enumerate() {
            assert!((*j as usize) < p.body_rig.len(), "slot {i} = {j}");
        }
        let wi = &out.elements[0].stream(attr::BLEND_WEIGHTS).unwrap().data;
        assert_eq!(wi.len(), 4, "still two weights per vertex");
        assert!((wi[0] + wi[1] - 1.0).abs() < 1e-6 && (wi[2] + wi[3] - 1.0).abs() < 1e-6, "{wi:?}");
    }

    /// A morphed vertex must land where the morphed base vertex lands: the delta
    /// takes the same blended skin matrix, so `baked(p + d) == baked(p) + baked(d)`.
    ///
    /// Regression: deltas stayed in the head rig's bind space, so a head that was
    /// rotated into place still morphed along the old axes.
    #[test]
    fn morph_deltas_take_the_same_skin_blend_as_their_vertex() {
        for g in [Gender::Female, Gender::Male] {
            let p = pair(g);
            let head_pose = Pose::compose(&p.head_sk, p.head_rig);
            let body_pose = Pose::compose(&p.body_sk, p.body_rig);
            let hr = p.head_rig.index_of("Head").unwrap();
            let bh = p.body_rig.index_of("Head").unwrap();
            let m = mat4_mul(
                &body_pose.world_matrix(bh),
                &mat4_inverse_affine(&head_pose.world_matrix(hr)),
            );
            let base = [0.0, 0.3, 0.03];
            let delta = [0.004, -0.012, 0.003];

            let mut head = head_model(p.head_rig, hr, base);
            head.elements[0].blend = vec![BlendTarget { name_hash: 7, deltas: vec![(0, delta)] }];
            let body_pose_ = Pose::compose(&p.body_sk, p.body_rig);
            let out = attach_head(&[head], &p.head_sk, p.head_rig, &body_pose_, p.body_rig).unwrap();
            let got = out.elements[0].blend[0].deltas[0].1;

            let want = mat4_transform_dir(&m, delta);
            assert!(close(got, want, 1e-6), "{g:?}: {got:?} vs {want:?}");

            // `baked(p + d)` must equal `baked(p) + baked(d)`, which is the whole
            // point: a delta is a displacement, not an absolute position.
            let bp = mat4_transform_point(&m, base);
            let bpd = mat4_transform_point(&m, [base[0] + delta[0], base[1] + delta[1], base[2] + delta[2]]);
            let sum = [bp[0] + got[0], bp[1] + got[1], bp[2] + got[2]];
            assert!(close(sum, bpd, 1e-6), "{g:?}: {sum:?} vs {bpd:?}");
        }
    }

    /// The fourth index slot is padding, not a fourth influence; a delta must not
    /// be pulled toward bone 0 by it. Two equal-weight influences land halfway.
    #[test]
    fn padding_index_does_not_influence_morph_deltas() {
        let p = pair(Gender::Female);
        let head_pose = Pose::compose(&p.head_sk, p.head_rig);
        let body_pose = Pose::compose(&p.body_sk, p.body_rig);
        let hr = p.head_rig.index_of("Head").unwrap();
        let spine3 = p.head_rig.index_of("Spine3").unwrap();

        let base = [0.0, 0.3, 0.03];
        let mut head = head_model(p.head_rig, hr, base);
        {
            let e = &mut head.elements[0];
            for s in e.streams.iter_mut() {
                match s.name_hash {
                    attr::BLEND_INDICES => {
                        s.data = vec![hr as f32, spine3 as f32, 0.0, 0.0];
                    }
                    attr::BLEND_WEIGHTS => {
                        s.size = 2;
                        s.data = vec![0.5, 0.5];
                    }
                    _ => {}
                }
            }
            e.blend = vec![BlendTarget { name_hash: 7, deltas: vec![(0, [0.01, 0.0, 0.0])] }];
        }
        let out = attach_head(&[head], &p.head_sk, p.head_rig, &body_pose, p.body_rig).unwrap();
        let got = out.elements[0].blend[0].deltas[0].1;

        let skin = head_skin_matrices(p.head_rig, &head_pose, p.body_rig, &body_pose,
            p.body_rig.index_of("Spine3").unwrap());
        let a = mat4_transform_dir(&skin[hr].1, [0.01, 0.0, 0.0]);
        let b = mat4_transform_dir(&skin[spine3].1, [0.01, 0.0, 0.0]);
        let want = [0.5 * a[0] + 0.5 * b[0], 0.5 * a[1] + 0.5 * b[1], 0.5 * a[2] + 0.5 * b[2]];
        assert!(close(got, want, 1e-6), "{got:?} vs {want:?}");
    }

    /// A model with no skin streams is carried rigidly, so its deltas rotate with
    /// `Spine3` but pick up no translation: a zero delta stays zero.
    #[test]
    fn a_skin_free_elements_deltas_rotate_without_translation() {
        let p = pair(Gender::Female);
        let mut head = head_model(p.head_rig, 0, [0.0, 0.3, 0.03]);
        {
            let e = &mut head.elements[0];
            e.streams.retain(|s| s.name_hash == attr::POSITION);
            e.blend = vec![BlendTarget {
                name_hash: 7,
                deltas: vec![(0, [0.01, 0.0, 0.0]), (0, [0.0, 0.0, 0.0]), (9, [0.5, 0.0, 0.0])],
            }];
        }
        let body_pose = Pose::compose(&p.body_sk, p.body_rig);
        let out = attach_head(&[head], &p.head_sk, p.head_rig, &body_pose, p.body_rig).unwrap();
        let deltas = &out.elements[0].blend[0].deltas;
        let rigid = body_pose.world_matrix(p.body_rig.index_of("Spine3").unwrap());
        let want = mat4_transform_dir(&rigid, [0.01, 0.0, 0.0]);
        assert!(close(deltas[0].1, want, 1e-6), "{:?} vs {want:?}", deltas[0].1);
        assert_eq!(deltas[1].1, [0.0, 0.0, 0.0], "translation leaked into a delta");
        // A delta naming a vertex the single-vertex element does not have is
        // dropped, not shipped with an index nothing can address.
        assert_eq!(deltas.len(), 2, "{deltas:?}");
    }

    /// Every element of the attached model must expose the same target list, in
    /// the same order: glTF keys morph targets by index across a whole mesh.
    #[test]
    fn all_elements_share_one_target_list() {
        let p = pair(Gender::Female);
        let hr = p.head_rig.index_of("Head").unwrap();
        let mut head = head_model(p.head_rig, hr, [0.0, 0.3, 0.03]);
        {
            let e = &mut head.elements[0];
            e.num_vertices = 2;
            for s in e.streams.iter_mut() {
                match s.name_hash {
                    attr::POSITION => s.data = vec![0.0, 0.3, 0.03, 0.01, 0.3, 0.03],
                    attr::BLEND_INDICES => {
                        s.data = vec![hr as f32, 0.0, 0.0, 0.0, hr as f32, 0.0, 0.0, 0.0]
                    }
                    attr::BLEND_WEIGHTS => s.data = vec![1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
                    _ => {}
                }
            }
            // Out of order, and the second element knows only one of them.
            e.blend = vec![
                BlendTarget { name_hash: 0xB0B0, deltas: vec![(1, [0.001, 0.0, 0.0])] },
                BlendTarget { name_hash: 0xA0A0, deltas: vec![(0, [0.0, 0.002, 0.0])] },
            ];
            let mut second = e.clone();
            second.blend = vec![BlendTarget {
                name_hash: 0xA0A0,
                deltas: vec![(1, [0.0, 0.0, 0.003])],
            }];
            head.elements.push(second);
        }
        let body_pose = Pose::compose(&p.body_sk, p.body_rig);
        let out = attach_head(&[head], &p.head_sk, p.head_rig, &body_pose, p.body_rig).unwrap();

        let first: Vec<u32> = out.elements[0].blend.iter().map(|t| t.name_hash).collect();
        assert_eq!(first, vec![0xB0B0, 0xA0A0], "first-seen order is kept");
        for e in &out.elements {
            let hs: Vec<u32> = e.blend.iter().map(|t| t.name_hash).collect();
            assert_eq!(hs, first, "elements disagree on the target list");
        }
        // The padded target is present but empty: it moves nothing.
        assert!(out.elements[1].blend[0].deltas.is_empty());
        assert_eq!(out.elements[1].blend[1].deltas.len(), 1);
    }

    /// A head with no morph targets must not grow any.
    #[test]
    fn a_head_without_targets_gains_none() {
        let p = pair(Gender::Female);
        let hr = p.head_rig.index_of("Head").unwrap();
        let m = attach(&p, hr, [0.0, 0.3, 0.03]);
        assert!(m.elements[0].blend.is_empty());
    }

    /// A repeated hash stays repeated: a target is a slot, so collapsing two slots
    /// with the same name would drop one of their delta sets.
    #[test]
    fn repeated_hashes_keep_their_slots() {
        let p = pair(Gender::Female);
        let hr = p.head_rig.index_of("Head").unwrap();
        let mut head = head_model(p.head_rig, hr, [0.0, 0.3, 0.03]);
        {
            let e = &mut head.elements[0];
            e.blend = vec![
                BlendTarget { name_hash: 0xA0A0, deltas: vec![(0, [0.001, 0.0, 0.0])] },
                BlendTarget { name_hash: 0xA0A0, deltas: vec![(0, [0.0, 0.002, 0.0])] },
            ];
            // A second element carries the same hash only once and must be padded
            // back up to two slots.
            let mut second = e.clone();
            second.blend = vec![BlendTarget {
                name_hash: 0xA0A0,
                deltas: vec![(0, [0.0, 0.0, 0.003])],
            }];
            head.elements.push(second);
        }
        let body_pose = Pose::compose(&p.body_sk, p.body_rig);
        let out = attach_head(&[head], &p.head_sk, p.head_rig, &body_pose, p.body_rig).unwrap();
        assert_eq!(out.elements[0].blend.len(), 2);
        assert_eq!(out.elements[1].blend.len(), 2, "padded to the repeated count");
        assert_ne!(
            out.elements[0].blend[0].deltas[0].1,
            out.elements[0].blend[1].deltas[0].1,
            "the two slots keep their own deltas"
        );
        assert_eq!(out.elements[1].blend[1].deltas.len(), 0);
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
            blend: Vec::new(),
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
