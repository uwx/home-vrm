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

    // Diagnostic: fingerprint the attached head before merge.
    let mut m = outfit::merge(&parts, rig).map_err(|e| e.to_string())?;

    // A-pose -> T-pose. When raising about the arm joint, the deltoid weights move
    // off the clavicle first; rotating the clavicle instead lifts the arm 11 cm.
    if tpose && pivot == Pivot::UpperArm {
        let n = tpose::repair_arm_weights(&mut m, rig);
        log.push(format!("weights   moved the deltoid off the clavicle on {n} vertices"));
    }
    let (mut final_sk, final_pose) = if tpose {
        let t = tpose::to_t_pose_with(&skeleton, rig, pivot)
            .ok_or("could not compute a T-pose for this rig")?;
        m = t.rebake_mdl(&m);
        (t.skeleton, t.pose)
    } else {
        (skeleton.clone(), Pose::compose(&skeleton, rig))
    };

    // Body height is applied last, to the whole assembled avatar.
    //
    // It cannot be applied earlier. A scaled skeleton's world matrix is not a
    // uniform scale - the rotation stays unit and only the translations shrink -
    // so the head, which is placed by `body_pose * inverse(head_pose)`, came out
    // a different size from the body it was joining. Scaling the merged mesh and
    // the final skeleton together is one uniform transform applied once, which is
    // what the slider means.
    let mut final_pose = final_pose;
    if look.body_height != 0.0 {
        let s = body::apply_height(&mut final_sk, look.body_height);
        let n = body::scale_vertices(&mut m, s);
        // The pose is a world transform per bone; rebuild it from the scaled
        // skeleton so the bind and the pose agree.
        final_pose = Pose::compose(&final_sk, rig);
        log.push(format!(
            "body      height {:+.0}% -> scale {s:.4} on {n} element(s)",
            look.body_height * 100.0
        ));
    }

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

/// Load the models an unpacked item declares, plus its textures into `tree`.
///
/// An item archive is `OBJECTS/<uuid>/OBJECT.XML` plus a resource tree. The object
/// definition says which models are the avatar's - globbing the archive is wrong,
/// because bundles ship unrelated models under one directory - and which textures
/// override the ones the MDLs name.
///
/// Returns the parsed models. Textures are merged into `tree` so the caller's
/// resolver can find them.
pub fn load_item(tree: &mut crate::source::Tree, base: &str) -> Result<Vec<mdl::Mdl>, String> {
    load_item_where(tree, base, &[])
}

/// As [`load_item`], but only for the object directories named - the ones the
/// caller actually selected. Empty means every one in the tree.
pub fn load_item_where(
    tree: &mut crate::source::Tree,
    base: &str,
    wanted: &[String],
) -> Result<Vec<mdl::Mdl>, String> {
    // Every object directory in the tree. A build has several items loaded at
    // once, so taking the first would silently build only one of them.
    let mut dirs: Vec<String> = tree
        .paths()
        .filter_map(|p| p.strip_suffix("/object.xml").map(str::to_string))
        .collect();
    dirs.sort();
    if dirs.is_empty() {
        return Err("no OBJECT.XML in any loaded archive".into());
    }
    let mut all = Vec::new();
    for obj_dir in dirs {
        // Only the directories the caller asked for. Shared-texture archives ship
        // an OBJECT.XML too, and building those adds unrelated models - the male
        // head and the "pixelated" glasses come along with the female head, each
        // with its own materials, which then fight over the same vertices.
        if !wanted.is_empty() && !wanted.iter().any(|w| w.eq_ignore_ascii_case(&obj_dir)) {
            continue;
        }
        match load_one(tree, &obj_dir, base) {
            Ok(mut v) => all.append(&mut v),
            Err(e) => eprintln!("skip {obj_dir}: {e}"),
        }
    }
    if all.is_empty() {
        return Err("no clothing models in the loaded archives".into());
    }
    let _ = base;
    Ok(all)
}

fn load_one(tree: &crate::source::Tree, obj_dir: &str, base: &str) -> Result<Vec<mdl::Mdl>, String> {
    let get = |name: &str| -> Option<String> {
        tree.get(&format!("{obj_dir}/{name}"))
            .and_then(|b| std::str::from_utf8(b).ok())
            .map(str::to_string)
    };
    let obj_xml = get("OBJECT.XML").ok_or("archive has no OBJECT.XML")?;
    let res_xml = get("RESOURCES.XML").unwrap_or_default();

    // Head objects are declared as a `head` template rather than `clothing`, and
    // they are the avatar's own head - not something to refuse.
    let template = first_element(&obj_xml, "template").unwrap_or_else(|| "?".into());
    if !obj_xml.contains("<clothing>") && template != "head" {
        return Err(format!(
            "not a clothing or head object (template {template:?}); this item cannot be worn"
        ));
    }

    let declared = crate::object::models(&obj_xml).map_err(|e| e.to_string())?;
    let res = crate::object::resources(&res_xml).map_err(|e| e.to_string())?;

    // `<lod1>Male01_Torso_tshirt.lod1</lod1>` corresponds to
    // `.../Male01_Torso_tshirt_lod1.mdl`: dots in the declared name become
    // underscores in the file stem.
    let lod1 = first_element(&obj_xml, "lod1").map(|v| v.to_ascii_lowercase().replace('.', "_"));
    let mut files: Vec<String> = res
        .values()
        .filter(|f| f.to_ascii_lowercase().ends_with(".mdl"))
        .cloned()
        .collect();
    files.sort();
    files.dedup();

    let pick = |want: &str| -> Vec<String> {
        files
            .iter()
            .filter(|f| {
                let name = f.rsplit('/').next().unwrap_or(f).to_ascii_lowercase();
                let stem = name.strip_suffix(".mdl").unwrap_or(&name).replace('.', "_");
                stem == want
            })
            .cloned()
            .collect()
    };
    let mut chosen = lod1.as_deref().map(pick).unwrap_or_default();
    if chosen.is_empty() {
        // No usable declaration: fall back to LOD1 models, then anything.
        let lod1s: Vec<String> = files
            .iter()
            .filter(|f| f.to_ascii_lowercase().contains("lod1"))
            .cloned()
            .collect();
        chosen = if lod1s.is_empty() { files.clone() } else { lod1s };
    }
    if chosen.is_empty() {
        return Err("no model listed in RESOURCES.XML".into());
    }

    let mut models = Vec::new();
    for rel in chosen {
        let full = format!("{obj_dir}/{rel}");
        let bytes = tree
            .get(&full)
            .or_else(|| tree.get_by_name(&rel))
            .ok_or_else(|| format!("model {rel} is not in the archive"))?
            .to_vec();
        let mut m = mdl::parse(&bytes).map_err(|e| format!("{rel}: {e}"))?;
        // The object definition overrides the MDL's default texture names.
        if let Some(d) = declared.first() {
            crate::object::apply_textures(&mut m, d, &res);
        }
        models.push(m);
    }
    let _ = base;
    Ok(models)
}

/// The text of the first `<tag>` element, tolerating attributes on the open tag.
pub fn first_element(xml: &str, tag: &str) -> Option<String> {
    let open = format!("<{tag}");
    let mut from = 0;
    loop {
        let i = xml[from..].find(&open)? + from;
        let after = &xml[i + open.len()..];
        let next = after.chars().next()?;
        if !(next == '>' || next.is_whitespace() || next == '/') {
            from = i + open.len();
            continue;
        }
        let gt = after.find('>')?;
        let body = &after[gt + 1..];
        let end = body.find("</")?;
        return Some(body[..end].trim().to_string());
    }
}
