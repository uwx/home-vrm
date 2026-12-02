//! Regression tests against the retail corpus.
//!
//! Skipped unless `PSHOME_CORPUS` points at a `USRDIR`. Expected values were
//! measured from the shipped assets and are the numbers the Maya template
//! composition produces, so they catch any drift in layout constants,
//! composition order, or rig tables.
//!
//! ```text
//! PSHOME_CORPUS='I:/Downloads/PSH_OFFLINE_FULL/NPIA00010/USRDIR' cargo test
//! ```

use pshome_format::mdl;
use pshome_format::pose::Pose;
use pshome_format::tpose;
use pshome_format::rig::{Gender, Rig};
use pshome_format::skn;

fn corpus() -> Option<std::path::PathBuf> {
    let p = std::env::var("PSHOME_CORPUS").ok()?;
    let path = std::path::PathBuf::from(p);
    if path.is_dir() { Some(path) } else { None }
}

fn check(rel: &str, expected_id: u32, gender: Gender, height: f32, hips_y: f32, hand_x: f32) {
    let Some(root) = corpus() else {
        eprintln!("PSHOME_CORPUS unset or not a directory; skipping {rel}");
        return;
    };
    let path = root.join(rel);
    let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()));

    let rig = Rig::for_avatar_id(expected_id).expect("avatar id known");
    assert_eq!(rig.gender, gender);
    assert_eq!(skn::header_id(&bytes).unwrap(), expected_id);

    let sk = skn::parse_with_rig(&bytes, rig).expect("parse");
    assert_eq!(sk.bones.len(), 81);

    let pose = Pose::compose(&sk, rig);
    let size = pose.bounds().size();
    // Bind pose: A-pose with arms angled down, standing on y=0.
    assert!(
        (size[1] - height).abs() < 1e-3,
        "{rel}: height {} != {height}",
        size[1]
    );
    let i = |n: &str| rig.index_of(n).unwrap();
    let hips = pose.bones[i("Hips")].pos[1];
    assert!((hips - hips_y).abs() < 1e-3, "{rel}: hips y {hips} != {hips_y}");
    let lh = pose.bones[i("LeftHand")].pos[0];
    let rh = pose.bones[i("RightHand")].pos[0];
    assert!((lh - hand_x).abs() < 1e-3, "{rel}: left hand x {lh} != {hand_x}");
    assert!((rh + hand_x).abs() < 1e-3, "{rel}: right hand x {rh} != -{hand_x}");
}

#[test]
fn female_avatar_skeleton() {
    check(
        "CHARACTERS_V2/FEMALE/FEMALE01/FULLBODYSUIT/FEMALE01_FULLBODYSUIT_HOSTESSSET.SKN",
        0x2DA3BC3F,
        Gender::Female,
        1.788,
        0.912,
        0.465,
    );
}

#[test]
fn male_avatar_skeleton() {
    check(
        "CHARACTERS_V2/MALE/MALE01/FULLBODYSUIT/MALE01_FULLBODYSUIT_HUSTLER.SKN",
        0x51EC8E29,
        Gender::Male,
        1.865,
        1.005,
        0.502,
    );
}

/// A second male skeleton must decode identically to the first: the id and rig
/// are shared, only the outfit-specific bind pose differs.
#[test]
fn male_skeletons_share_identity() {
    let Some(root) = corpus() else { return };
    let a = std::fs::read(root.join(
        "CHARACTERS_V2/MALE/MALE01/FULLBODYSUIT/MALE01_FULLBODYSUIT_HUSTLER.SKN",
    ))
    .unwrap();
    let b = std::fs::read(root.join(
        "CHARACTERS_V2/MALE/MALE01/FULLBODYSUIT/MALE01_FULLBODYSUIT_FORD_SALESMAN.SKN",
    ))
    .unwrap();
    assert_eq!(skn::header_id(&a).unwrap(), skn::header_id(&b).unwrap());
    assert_eq!(skn::parse(&a).unwrap().bones.len(), skn::parse(&b).unwrap().bones.len());
}

/// `MERC_IDLE` is 81 bones but a different rig. It must never silently compose
/// against an avatar table: measured against the male table it yields a
/// plausible 1.864 m A-pose, so bone count alone is not a guard.
#[test]
fn foreign_81_bone_rig_is_rejected() {
    let Some(root) = corpus() else { return };
    let bytes = std::fs::read(root.join("CHARACTERS_V2/MALE/OPFOR_MERC/MERC_IDLE.SKN")).unwrap();
    assert_eq!(skn::parse(&bytes).unwrap().bones.len(), 81);
    for rig in [&pshome_format::rig::FEMALE, &pshome_format::rig::MALE] {
        assert!(
            matches!(
                skn::parse_with_rig(&bytes, rig),
                Err(skn::SknError::ForeignRig { .. })
            ),
            "MERC_IDLE must not compose against {:?}",
            rig.gender
        );
    }
}

const AVATAR_MDL: &str =
    "CHARACTERS_V2/FEMALE/FEMALE01/FULLBODYSUIT/FEMALE01_FULLBODYSUIT_HOSTESSSET.MDL";
const AVATAR_SKN: &str =
    "CHARACTERS_V2/FEMALE/FEMALE01/FULLBODYSUIT/FEMALE01_FULLBODYSUIT_HOSTESSSET.SKN";

#[test]
fn avatar_mdl_decodes() {
    let Some(root) = corpus() else { return };
    let bytes = std::fs::read(root.join(AVATAR_MDL)).unwrap();
    let m = mdl::parse(&bytes).unwrap();

    assert_eq!(m.version, 0x104);
    assert_eq!(m.skeleton_id, 0x2DA3BC3F);
    assert_eq!(m.joint_count, 81);
    assert_eq!(m.elements.len(), 5);
    assert_eq!(m.materials.len(), 5);

    let verts: u64 = m.elements.iter().map(|e| e.num_vertices as u64).sum();
    assert_eq!(verts, 5812);
    let tris: usize = m.elements.iter().filter_map(|e| e.triangle_count()).sum();
    assert_eq!(tris, 7426);

    // Every element is a triangle strip with the avatar's stride of 44.
    for e in &m.elements {
        assert_eq!(e.primitive_type, 6);
        assert_eq!(e.vertex_stride, 44);
        // 4 bone indices but only 3 weights.
        assert_eq!(e.stream(mdl::attr::BLEND_INDICES).unwrap().components_per_vertex(), 4);
        assert_eq!(e.stream(mdl::attr::BLEND_WEIGHTS).unwrap().components_per_vertex(), 3);
        let n = e.num_vertices as usize;
        assert_eq!(e.stream(mdl::attr::POSITION).unwrap().data.len(), n * 3);
        assert_eq!(e.stream(mdl::attr::TEXCOORD).unwrap().data.len(), n * 2);
    }
}

#[test]
fn glb_embeds_textures() {
    let Some(root) = corpus() else { return };
    let mb = std::fs::read(root.join(AVATAR_MDL)).unwrap();
    let m = mdl::parse(&mb).unwrap();

    let calls = std::cell::Cell::new(0usize);
    let resolve = |name: &str, _alpha: Option<&str>| -> Option<Vec<u8>> {
        calls.set(calls.get() + 1);
        let rel = name.trim_start_matches(['\\', '/']).replace('\\', "/");
        let bytes = std::fs::read(root.join(&rel)).ok()?;
        let img = pshome_format::dds::parse(&bytes).ok()?;
        Some(pshome_format::png::encode_rgba(img.width, img.height, &img.rgba))
    };

    let glb = pshome_format::gltf::build_with(&m, None, Some(&resolve));
    assert!(calls.get() > 0, "resolver was never consulted");
    assert!(glb.len() < 4 * 1024 * 1024, "GLB is {} bytes; compression regressed", glb.len());

    let json_len = u32::from_le_bytes([glb[12], glb[13], glb[14], glb[15]]) as usize;
    let json = std::str::from_utf8(&glb[20..20 + json_len]).unwrap();

    assert!(json.contains(r#""images":["#));
    assert!(json.contains(r#""mimeType":"image/png""#));
    assert!(json.contains(r#""baseColorTexture""#));
    assert!(json.contains(r#""samplers":["#));
    // One material per element, since every element has a distinct instance hash.
    assert_eq!(json.matches(r#""pbrMetallicRoughness""#).count(), m.elements.len());

    let bin_off = 20 + json_len;
    let bin = &glb[bin_off + 8..];
    assert!(
        bin.windows(8).any(|w| w == b"\x89PNG\r\n\x1a\n"),
        "expected an embedded PNG signature in the BIN chunk"
    );
}

#[test]
fn tpose_raises_hands_to_shoulder_height() {
    let Some(root) = corpus() else { return };
    let mb = std::fs::read(root.join(AVATAR_MDL)).unwrap();
    let sb = std::fs::read(root.join(AVATAR_SKN)).unwrap();
    let m = mdl::parse(&mb).unwrap();
    let rig = pshome_format::rig::Rig::for_avatar_id(m.skeleton_id).unwrap();
    let sk = skn::parse_with_rig(&sb, rig).unwrap();

    let t = tpose::to_t_pose(&sk, rig).expect("t-pose");
    // The A-pose hangs ~56 deg below horizontal; raising must be a real rotation.
    assert!(
        (t.left_angle_deg - 56.0).abs() < 2.0,
        "left arm raised {} deg",
        t.left_angle_deg
    );
    assert!((t.right_angle_deg - t.left_angle_deg).abs() < 0.5);

    let hand_l = t.pose.bones[rig.index_of("LeftHand").unwrap()].pos;
    let arm_l = t.pose.bones[rig.index_of("LeftArm").unwrap()].pos;
    let hand_r = t.pose.bones[rig.index_of("RightHand").unwrap()].pos;
    let arm_r = t.pose.bones[rig.index_of("RightArm").unwrap()].pos;

    // The spec's criterion is that the *upper arm* is horizontal. The hand sits
    // a few millimetres lower because the elbow retains its natural bend.
    let fore_l = t.pose.bones[rig.index_of("LeftForeArm").unwrap()].pos;
    let fore_r = t.pose.bones[rig.index_of("RightForeArm").unwrap()].pos;
    assert!(
        (fore_l[1] - arm_l[1]).abs() < 1e-3,
        "left upper arm not horizontal: {} vs {}",
        fore_l[1],
        arm_l[1]
    );
    assert!(
        (fore_r[1] - arm_r[1]).abs() < 1e-3,
        "right upper arm not horizontal: {} vs {}",
        fore_r[1],
        arm_r[1]
    );
    assert!((hand_l[1] - arm_l[1]).abs() < 0.02, "left hand droops {}", hand_l[1]);
    assert!((hand_r[1] - arm_r[1]).abs() < 0.02, "right hand droops {}", hand_r[1]);
    assert!(hand_l[0] > arm_l[0] + 0.3, "left hand x {}", hand_l[0]);
    assert!(hand_r[0] < arm_r[0] - 0.3, "right hand x {}", hand_r[0]);
    // Mirror to within a millimetre.
    assert!((hand_l[0] + hand_r[0]).abs() < 1e-3, "asymmetric: {} {}", hand_l[0], hand_r[0]);
}

#[test]
fn rebake_moves_arm_vertices_and_leaves_legs_alone() {
    let Some(root) = corpus() else { return };
    let mb = std::fs::read(root.join(AVATAR_MDL)).unwrap();
    let sb = std::fs::read(root.join(AVATAR_SKN)).unwrap();
    let m = mdl::parse(&mb).unwrap();
    let rig = pshome_format::rig::Rig::for_avatar_id(m.skeleton_id).unwrap();
    let sk = skn::parse_with_rig(&sb, rig).unwrap();
    let t = tpose::to_t_pose(&sk, rig).unwrap();

    let before = mdl::parse(&mb).unwrap();
    let after = t.rebake_mdl(&before);

    // Total vertices must be identical; only positions may change.
    let v0: u64 = before.elements.iter().map(|e| e.num_vertices as u64).sum();
    let v1: u64 = after.elements.iter().map(|e| e.num_vertices as u64).sum();
    assert_eq!(v0, v1);

    let pos = |mdl: &mdl::Mdl, e: usize| {
        mdl.elements[e].stream(mdl::attr::POSITION).unwrap().data.clone()
    };
    let mut moved = 0usize;
    let mut still = 0usize;
    for e in 0..before.elements.len() {
        let a = pos(&before, e);
        let b = pos(&after, e);
        for (x, y) in a.chunks_exact(3).zip(b.chunks_exact(3)) {
            if (x[0] - y[0]).abs() + (x[1] - y[1]).abs() + (x[2] - y[2]).abs() > 1e-4 {
                moved += 1;
            } else {
                still += 1;
            }
        }
    }
    assert!(moved > 0, "rebake moved no vertices");
    assert!(still > 0, "rebake moved every vertex; legs should be untouched");
}

#[test]
fn vrm_build_declares_extension_and_required_bones() {
    let Some(root) = corpus() else { return };
    let mb = std::fs::read(root.join(AVATAR_MDL)).unwrap();
    let sb = std::fs::read(root.join(AVATAR_SKN)).unwrap();
    let m = mdl::parse(&mb).unwrap();
    let rig = pshome_format::rig::Rig::for_avatar_id(m.skeleton_id).unwrap();
    let sk = skn::parse_with_rig(&sb, rig).unwrap();

    assert!(pshome_format::vrm::missing_required(rig).is_empty());
    let ext = pshome_format::vrm::extension_json(rig, &pshome_format::vrm::Meta::default());
    let glb = pshome_format::gltf::build_full(&m, Some((&sk, rig, &pshome_format::Pose::compose(&sk, rig))), None, Some(&ext));

    let json_len = u32::from_le_bytes([glb[12], glb[13], glb[14], glb[15]]) as usize;
    let json = std::str::from_utf8(&glb[20..20 + json_len]).unwrap();
    assert!(json.contains(r#""extensionsUsed":["VRMC_vrm"]"#));
    assert!(json.contains(r#""extensions":{"VRMC_vrm":{"specVersion":"1.0""#));
    for bone in pshome_format::vrm::REQUIRED {
        assert!(json.contains(&format!(r#""{bone}":{{"node":"#)), "missing {bone}");
    }
}

#[test]
fn vrm_json_parses_and_materials_are_lit() {
    let Some(root) = corpus() else { return };
    let mb = std::fs::read(root.join(AVATAR_MDL)).unwrap();
    let sb = std::fs::read(root.join(AVATAR_SKN)).unwrap();
    let m = mdl::parse(&mb).unwrap();
    let rig = pshome_format::rig::Rig::for_avatar_id(m.skeleton_id).unwrap();
    let sk = skn::parse_with_rig(&sb, rig).unwrap();
    let pose = Pose::compose(&sk, rig);
    let ext = pshome_format::vrm::extension_json(rig, &pshome_format::vrm::Meta::default());
    let glb = pshome_format::gltf::build_full(&m, Some((&sk, rig, &pose)), None, Some(&ext));

    let json_len = u32::from_le_bytes([glb[12], glb[13], glb[14], glb[15]]) as usize;
    let json = std::str::from_utf8(&glb[20..20 + json_len]).unwrap();
    // A real parser, not substring checks: an unterminated string once shipped a
    // corrupt GLB that every substring assertion happily passed.
    let v: serde_json::Value = serde_json::from_str(json).expect("GLB JSON must parse");

    let mats = v["materials"].as_array().expect("materials array");
    assert_eq!(mats.len(), m.elements.len(), "one material per element");
    for (i, mt) in mats.iter().enumerate() {
        assert!(
            mt["extensions"]["KHR_materials_unlit"].is_null(),
            "avatar material {i} must be lit, not unlit"
        );
        let metal = mt["pbrMetallicRoughness"]["metallicFactor"].as_f64().unwrap();
        assert_eq!(metal, 0.0, "material {i} metallic");
        let mode = mt["alphaMode"].as_str().unwrap_or("OPAQUE");
        assert!(
            ["OPAQUE", "MASK", "BLEND"].contains(&mode),
            "material {i} has unexpected alphaMode {mode}"
        );
    }

    // The humanoid map must be an object of {node: int}.
    let hb = &v["extensions"]["VRMC_vrm"]["humanoid"]["humanBones"];
    assert_eq!(hb.as_object().unwrap().len(), 52);
    for (name, bone) in hb.as_object().unwrap() {
        assert!(bone["node"].as_u64().is_some(), "{name} missing node index");
    }
}

const HAT_MDL: &str = "CHARACTERS_V2/FEMALE/FEMALE01/HAT/FEMALE01_HAT_GOLD_CAPTAINS_HAT_LOD1.MDL";
const HEAD_SKN: &str =
    "ENVIRONMENTS/LOCKWOOD_STORE/CHARACTER_ANIMS/FEMALE_HEAD_BASE.SKN";

#[test]
fn head_item_attaches_to_the_head_bone() {
    let Some(root) = corpus() else { return };

    let body_skn = std::fs::read(root.join(AVATAR_SKN)).unwrap();
    let head_skn = std::fs::read(root.join(HEAD_SKN)).unwrap();
    let hat = std::fs::read(root.join(HAT_MDL)).unwrap();

    let body_rig = pshome_format::rig::Rig::for_avatar_id(0x2DA3BC3F).unwrap();
    let body_sk = skn::parse_with_rig(&body_skn, body_rig).unwrap();
    let body_pose = Pose::compose(&body_sk, body_rig);

    let head_rig = pshome_format::rig::Rig::for_avatar_id(0x8B2A7276).unwrap();
    assert!(head_rig.is_head_rig());
    let head_sk = skn::parse_with_rig(&head_skn, head_rig).unwrap();

    let hat_mdl = mdl::parse(&hat).unwrap();
    assert_eq!(hat_mdl.skeleton_id, 0x8B2A7276);

    let attached =
        pshome_format::outfit::attach_head(&[hat_mdl], &head_sk, head_rig, &body_pose, body_rig)
            .unwrap();

    // It now belongs to the body rig.
    assert_eq!(attached.skeleton_id, body_rig.avatar_id);
    let head_index = body_rig.index_of("Head").unwrap();

    let spine3_y = body_pose.bones[body_rig.index_of("Spine3").unwrap()].pos[1];
    let mut count = 0usize;
    let mut min_y = f32::INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    let (mut on_head, mut verts) = (0usize, 0usize);
    for e in &attached.elements {
        // Head-rig bones are remapped onto body bones by name, so every index, used
        // or not, must name a bone that exists in the body skin, and the weights
        // must still sum to one.
        let ji = e.stream(mdl::attr::BLEND_INDICES).unwrap();
        for v in &ji.data {
            assert!((*v as usize) < body_rig.len(), "index {v} is not a body bone");
        }
        let wi = e.stream(mdl::attr::BLEND_WEIGHTS).unwrap();
        let c = wi.components_per_vertex();
        for (vi, chunk) in wi.data.chunks_exact(c).enumerate() {
            let sum: f32 = chunk.iter().sum();
            assert!((sum - 1.0).abs() < 1e-4, "weights sum to {sum}");
            // A hat is skull-rigid: its heaviest bone should be Head.
            let heaviest = (0..c)
                .max_by(|a, b| chunk[*a].partial_cmp(&chunk[*b]).unwrap())
                .unwrap();
            verts += 1;
            if ji.data[vi * 4 + heaviest] as usize == head_index {
                on_head += 1;
            }
        }
        // Positions are in body model space: above the chest, near the head.
        let pos = e.stream(mdl::attr::POSITION).unwrap();
        for p in pos.data.chunks_exact(3) {
            count += 1;
            min_y = min_y.min(p[1]);
            max_y = max_y.max(p[1]);
        }
    }

    assert!(count > 0);
    let frac = on_head as f32 / verts as f32;
    assert!(
        frac > 0.9,
        "only {:.0}% of hat vertices are mostly weighted to Head",
        frac * 100.0
    );
    assert!(
        min_y > spine3_y,
        "hat lowest point {min_y} should be above Spine3 at {spine3_y}"
    );
    // A hat sits around head height (1.6) and reaches past the crown.
    assert!((1.5..2.0).contains(&max_y), "hat top at {max_y}");
}

#[test]
fn glb_export_is_well_formed() {
    let Some(root) = corpus() else { return };
    let mb = std::fs::read(root.join(AVATAR_MDL)).unwrap();
    let sb = std::fs::read(root.join(AVATAR_SKN)).unwrap();
    let m = mdl::parse(&mb).unwrap();
    let rig = pshome_format::rig::Rig::for_avatar_id(m.skeleton_id).unwrap();
    let sk = skn::parse_with_rig(&sb, rig).unwrap();
    let pose = Pose::compose(&sk, rig);

    let glb = pshome_format::gltf::build(&m, Some((&sk, rig, &pose)));

    assert_eq!(&glb[0..4], b"glTF");
    let total = u32::from_le_bytes([glb[8], glb[9], glb[10], glb[11]]) as usize;
    assert_eq!(total, glb.len(), "GLB header length must match file size");

    let json_len = u32::from_le_bytes([glb[12], glb[13], glb[14], glb[15]]) as usize;
    assert_eq!(&glb[16..20], b"JSON");
    assert_eq!(json_len % 4, 0, "JSON chunk must be 4-byte aligned");
    let json = std::str::from_utf8(&glb[20..20 + json_len]).unwrap();

    let bin_off = 20 + json_len;
    let bin_len = u32::from_le_bytes([
        glb[bin_off],
        glb[bin_off + 1],
        glb[bin_off + 2],
        glb[bin_off + 3],
    ]) as usize;
    assert_eq!(&glb[bin_off + 4..bin_off + 8], b"BIN\0");
    assert_eq!(bin_off + 8 + bin_len, glb.len(), "BIN chunk must end the file");

    // Spot-check the structural claims that make it loadable.
    assert!(json.contains(r#""skins":[{"joints":["#));
    assert!(json.contains(r#""inverseBindMatrices":"#));
    // The mesh node must reference the skin. Declaring `skins` is not enough:
    // glTF only skins nodes that name one, and without this Blender imports a
    // static mesh bound to nothing.
    assert!(
        json.contains(r#""mesh":0,"skin":0"#),
        "mesh node must reference the skin"
    );
    assert!(json.contains(r#""JOINTS_0":"#));
    assert!(json.contains(r#""WEIGHTS_0":"#));
    assert!(json.contains(r#""TEXCOORD_0":"#));
    assert!(json.contains(r#""mode":4"#));
    // byteStride must not appear on index views: check by counting
    let strides = json.matches(r#""byteStride":"#).count();
    assert!(strides >= 15, "expected a byteStride per vertex attribute view");
}

