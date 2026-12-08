//! The export pipeline, free of filesystem and process use.
//!
//! `pshome-cli` owned this: pick the skeleton, bake body shape, bake face morphs,
//! deform the head skeleton, merge, T-pose, resolve textures, write the GLB. The
//! wasm bundle needs the same steps in a browser with no `std::fs` and no
//! subprocess, so the orchestration lives here and both front ends call it.
//!
//! Everything that differs between the two is a parameter: models arrive already
//! parsed from bytes, textures arrive through a closure, and the result is returned
//! as bytes rather than written to a path.

use crate::body;
use crate::face_eval::{FaceEval, Sex};
use crate::gltf;
use crate::mdl;
use crate::outfit;
use crate::pose::Pose;
use crate::rig::{Gender, Rig};
use crate::skn;
use crate::tpose::{self, Pivot};
use crate::vrm;

/// Everything the user chose that changes geometry or texture painting.
#[derive(Clone, Debug, Default)]
pub struct Look {
    pub paint: crate::paint::Paint,
    /// -1 (thinnest) to 1 (fattest).
    pub body_width: f32,
    /// -1 (shortest) to 1 (tallest); a skeleton scale, not a morph.
    pub body_height: f32,
    /// Facial control values in the game's -1..1 units.
    pub face: Vec<(usize, f32)>,
    /// The expression set to evaluate `face` against. Forced from the rig, so a
    /// caller cannot evaluate the female formulas on a male body - whose handles
    /// do not exist and leave every control inert.
    pub sex: Sex,
}

/// A finished export: the GLB plus what the pipeline did, so the caller can report
/// progress the way the CLI prints it.
pub struct Exported {
    pub glb: Vec<u8>,
    pub log: Vec<String>,
}

/// Resolve a texture name (and optional alpha map) to encoded PNG bytes.
pub type Resolver<'a> = &'a dyn Fn(&str, Option<&str>) -> Option<Vec<u8>>;

pub struct Input<'a> {
    pub models: Vec<mdl::Mdl>,
    pub skeleton: skn::Skeleton,
    pub rig: &'static Rig,
    /// Head aux skeleton bytes; required when a head item is present.
    pub head_skeleton: Option<Vec<u8>>,
    pub texture: Resolver<'a>,
    pub name: Option<String>,
    pub tpose: bool,
    pub pivot: Pivot,
    pub look: Look,
}

fn sex_for(rig: &Rig) -> Sex {
    match rig.gender {
        Gender::Male => Sex::Male,
        Gender::Female => Sex::Female,
    }
}

/// Run the pipeline and return the GLB.
///
/// The order is the CLI's and is not arbitrary: body shape is baked into the bind
/// pose, so it goes before the head is rebaked into body space; the face morphs
/// follow; the T-pose rebake comes last because it reads final positions.
pub fn run(input: Input<'_>) -> Result<Exported, String> {
    let Input {
        models,
        mut skeleton,
        rig,
        head_skeleton,
        texture,
        name,
        tpose,
        pivot,
        mut look,
    } = input;

    let violations = vrm::validate_hierarchy(rig);
    if !violations.is_empty() {
        return Err(format!(
            "humanoid hierarchy violates VRMC_vrm: {}",
            violations.join("; ")
        ));
    }
    let missing = vrm::missing_required(rig);
    if !missing.is_empty() {
        return Err(format!("rig is missing required VRM bones: {missing:?}"));
    }

    // The evaluator's formulas are per sex; a caller-supplied value is ignored.
    look.sex = sex_for(rig);

    let mut log = Vec::new();
    let mut models = models;

    // Body height moves bone offsets; body width moves vertices. Both must be in
    // place before anything reads a position.
    if look.body_height != 0.0 {
        let s = body::apply_height(&mut skeleton, look.body_height);
        log.push(format!(
            "body      height {:+.0}% -> scale {s:.4}",
            look.body_height * 100.0
        ));
    }
    if look.body_width != 0.0 {
        let weights = body::width_weights(look.body_width);
        let n: usize = models.iter_mut().map(|m| body::apply(m, &weights)).sum();
        log.push(format!(
            "body      width {:+.0}% applied to {n} element(s)",
            look.body_width * 100.0
        ));
    }
    if !look.face.is_empty() {
        let weights = face_weights(&look);
        let n: usize = models.iter_mut().map(|m| body::apply(m, &weights)).sum();
        log.push(format!(
            "face      {} control(s) -> {} morph weight(s), {n} element(s) changed",
            look.face.len(),
            weights.len()
        ));
    }

    // Head accessories live on the head aux rig, so they are rebaked into body
    // space and bound to Head before merging.
    let (head_models, body_models): (Vec<_>, Vec<_>) = models
        .into_iter()
        .partition(|m| crate::rig::HEAD_IDS.contains(&m.skeleton_id));
    let mut parts = body_models;
    if !head_models.is_empty() {
        let hbytes = head_skeleton.ok_or(
            "head items given but no head skeleton was supplied (pass --head-skn)",
        )?;
        let hrig: &'static Rig = skn::header_id(&hbytes)
            .ok()
            .and_then(Rig::for_avatar_id)
            .filter(|r| r.is_head_rig())
            .ok_or("the supplied head skeleton is not a head aux rig")?;
        let mut hsk = skn::parse_with_rig(&hbytes, hrig).map_err(|e| e.to_string())?;

        // Joint-driven face shape: the evaluator's angle, translation and scale
        // channels name bones by handle, so the deform is applied to the head
        // skeleton and the mesh follows through its skin weights. The pristine
        // copy is kept because the deform is a delta against the bind pose.
        let mut deform: Option<(skn::Skeleton, skn::Skeleton)> = None;
        if !look.face.is_empty() {
            let bind = hsk.clone();
            let sex = look.sex;
            let mut eval = FaceEval::new(sex);
            for &(k, v) in &look.face {
                eval.set_scalar(k, v);
            }
            eval.evaluate(sex);
            let n = eval.apply_to_skeleton(&mut hsk, sex, hrig);
            if n > 0 {
                log.push(format!("face      {n} face bone(s) moved by joint channels"));
                deform = Some((bind, hsk.clone()));
            }
        }

        let body_bind = Pose::compose(&skeleton, rig);
        let attached = outfit::attach_head_deformed(
            &head_models,
            deform.as_ref().map(|(b, _)| b).unwrap_or(&hsk),
            hrig,
            &body_bind,
            rig,
            deform.as_ref().map(|(_, d)| d),
        )
        .map_err(|e| e.to_string())?;
        log.push(format!(
            "attached  {} head item(s) via {}",
            head_models.len(),
            hrig.len()
        ));
        parts.push(attached);
    }

    let mut m = outfit::merge(&parts, rig).map_err(|e| e.to_string())?;

    // A-pose -> T-pose. When raising about the arm joint, the deltoid weights move
    // off the clavicle first; rotating the clavicle instead lifts the arm 11 cm.
    if tpose && pivot == Pivot::UpperArm {
        let n = tpose::repair_arm_weights(&mut m, rig);
        log.push(format!("weights   moved the deltoid off the clavicle on {n} vertices"));
    }
    let (final_sk, final_pose) = if tpose {
        let t = tpose::to_t_pose_with(&skeleton, rig, pivot)
            .ok_or("could not compute a T-pose for this rig")?;
        m = t.rebake_mdl(&m);
        (t.skeleton, t.pose)
    } else {
        (skeleton.clone(), Pose::compose(&skeleton, rig))
    };

    // Expressions: name the head's own morph targets and bind them to VRM
    // presets. One entry per hash, because elements share a target list and
    // collecting from every element would bind the same target several times.
    let mut named: Vec<(u32, &str)> = Vec::new();
    for t in m.elements.iter().flat_map(|e| e.blend.iter()) {
        if let Some(n) = mdl::blend::name_of(t.name_hash) {
            if !named.iter().any(|&(h, _)| h == t.name_hash) {
                named.push((t.name_hash, n));
            }
        }
    }
    let mut targets: Vec<u32> = Vec::new();
    for &(h, _) in &named {
        if !targets.contains(&h) {
            targets.push(h);
        }
    }

    let mut meta = vrm::Meta::default();
    if let Some(n) = name {
        meta.name = n;
    }
    let ext = vrm::extension_json(rig, &meta);
    let expressions = vrm::head_expressions(&named);
    let ext = if targets.is_empty() {
        ext
    } else {
        match vrm::expressions_json(&expressions, 0, |h| targets.iter().position(|&t| t == h)) {
            Some(e) => vrm::add_expressions(&ext, &e),
            None => ext,
        }
    };
    let morphs = if targets.is_empty() {
        None
    } else {
        Some(gltf::Morphs::new(&targets).with_expressions(&expressions))
    };

    let glb = gltf::build_full_with(
        &m,
        Some((&final_sk, rig, &final_pose)),
        Some(texture),
        Some(&ext),
        morphs.as_ref(),
    );
    Ok(Exported { glb, log })
}

/// The evaluator's morph weights for the chosen controls, zeros dropped so a
/// control that produces nothing costs nothing.
pub fn face_weights(look: &Look) -> Vec<(u32, f32)> {
    if look.face.is_empty() {
        return Vec::new();
    }
    let mut eval = FaceEval::new(look.sex);
    for &(k, v) in &look.face {
        eval.set_scalar(k, v);
    }
    eval.evaluate(look.sex);
    eval.outputs().filter(|(_, w)| *w != 0.0).collect()
}
