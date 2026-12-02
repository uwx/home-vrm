//! `pshome-cli` — skeleton inspection and validation.
//!
//! Phase M0 of the avatar->VRM pipeline: prove that an `SK08` skeleton decodes
//! and composes into a human-proportioned bind pose along the correct rig.

use std::path::PathBuf;
use std::process::ExitCode;

use pshome_format::{catalogue, dds, gltf, mdl, outfit, png, tpose, vrm};
use pshome_format::pose::Pose;
use pshome_format::rig::{Gender, Rig, BODY_IDS};
use pshome_format::skn;

fn usage() -> ! {
    eprintln!(
        "pshome-cli — PlayStation Home asset tooling

USAGE:
    pshome-cli skn <file.skn> [--rig female|male] [--force] [--all]
    pshome-cli mdl <file.mdl> [--streams]
    pshome-cli dds <file.dds> [-o out.png]
    pshome-cli glb <file.mdl> [--skn <file.skn>] -o <out.glb> [--corpus DIR]
    pshome-cli vrm <file.mdl> --skn <file.skn> -o <out.vrm> [options]
    pshome-cli outfit <a.mdl> <b.mdl> ... --skn <body.skn> -o <out.vrm> [options]

ARGS:
    <file.skn>        SK08 skeleton to decode
    --rig <gender>    override the gender inferred from the skeleton id
    --force           compose even if the skeleton id is unrecognised
    --all             print every bone, not just the VRM humanoid set

    <file.mdl>        HM/MR04 model to decode
    --streams         print per-stream detail

EXPORT OPTIONS (vrm / outfit):
    --corpus <dir>    asset root for textures (auto-detected from the model path)
    --name <text>     VRM meta name
    --head-skn <file> head aux skeleton, required when head items are present
    --no-tpose        leave the bind A-pose untouched (deviates from the VRM
                      T-pose spec, but UniVRM still accepts it as a humanoid)
    --tpose-pivot <p> shoulder | upperarm (default upperarm)
                      upperarm: skeleton correct, deltoid folds
                      shoulder: mesh smooth, arms ~11 cm too high

EXIT:
    0  decoded and validated
    1  decode error, id mismatch, or failed human-proportion check
    2  usage error"
    );
    std::process::exit(2)
}

fn inspect_mdl(args: &[String]) -> ExitCode {
    let mut path: Option<PathBuf> = None;
    let mut show_streams = false;
    for a in args {
        match a.as_str() {
            "--streams" => show_streams = true,
            "-h" | "--help" => usage(),
            s if s.starts_with('-') => {
                eprintln!("unknown flag {s}");
                return ExitCode::from(2);
            }
            s => path = Some(PathBuf::from(s)),
        }
    }
    let Some(path) = path else {
        eprintln!("missing <file.mdl>");
        return ExitCode::from(2);
    };
    let bytes = match std::fs::read(&path) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("cannot read {}: {e}", path.display());
            return ExitCode::FAILURE;
        }
    };
    let m = match mdl::parse(&bytes) {
        Ok(m) => m,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::FAILURE;
        }
    };

    let verts: u64 = m.elements.iter().map(|e| e.num_vertices as u64).sum();
    let tris: u64 = m.elements.iter().map(|e| e.indices.len() as u64 / 3).sum();
    println!("file      {}", path.display());
    println!(
        "version   0x{:X}  skeleton 0x{:08X}  joints {}",
        m.version, m.skeleton_id, m.joint_count
    );
    println!("content   {} elements, {} materials, {} verts, {} tris",
        m.elements.len(), m.materials.len(), verts, tris);
    println!("bound     [{:+.3}, {:+.3}, {:+.3}, {:+.3}]", m.bound[0], m.bound[1], m.bound[2], m.bound[3]);

    for (i, e) in m.elements.iter().enumerate() {
        println!(
            "  el{i}  0x{:08X} prim={} verts={} stride={} idx={} mat=0x{:08X}",
            e.name_hash, e.primitive_type, e.num_vertices, e.vertex_stride, e.indices.len(), e.material_hash
        );
        if show_streams {
            for s in &e.streams {
                let c = s.components_per_vertex();
                let n = c * e.num_vertices as usize;
                let head: Vec<String> = s.data.iter().take(4.min(n)).map(|v| format!("{v:+.4}")).collect();
                println!(
                    "        stream 0x{:08X} off={:<3} type={:?} size={} comps={} first=[{}]",
                    s.name_hash, s.offset, s.component, s.size, c, head.join(", ")
                );
            }
        }
    }
    ExitCode::SUCCESS
}

fn fnv1a64(b: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for c in b {
        h ^= *c as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

fn inspect_dds(args: &[String]) -> ExitCode {
    let mut path: Option<PathBuf> = None;
    let mut out: Option<PathBuf> = None;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "-o" | "--out" => out = it.next().map(PathBuf::from),
            "-h" | "--help" => usage(),
            s if s.starts_with('-') => {
                eprintln!("unknown flag {s}");
                return ExitCode::from(2);
            }
            s => path = Some(PathBuf::from(s)),
        }
    }
    let Some(path) = path else {
        eprintln!("usage: pshome-cli dds <file.dds> [-o out.png]");
        return ExitCode::from(2);
    };
    let bytes = match std::fs::read(&path) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("cannot read {}: {e}", path.display());
            return ExitCode::FAILURE;
        }
    };
    let img = match dds::parse(&bytes) {
        Ok(i) => i,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::FAILURE;
        }
    };
    println!(
        "{}x{} {:?}  rgba_fnv1a64=0x{:016X}",
        img.width,
        img.height,
        img.format,
        fnv1a64(&img.rgba)
    );
    if let Some(out) = out {
        let png = png::encode_rgba(img.width, img.height, &img.rgba);
        if let Err(e) = std::fs::write(&out, &png) {
            eprintln!("cannot write {}: {e}", out.display());
            return ExitCode::FAILURE;
        }
        println!("wrote     {} ({} bytes)", out.display(), png.len());
    }
    ExitCode::SUCCESS
}

/// Walk up from `start` looking for a directory that looks like a Home USRDIR
/// (contains the shared asset roots the MDL filenames are relative to).
fn detect_corpus_root(start: &std::path::Path) -> Option<PathBuf> {
    let mut cur = start.to_path_buf();
    for _ in 0..8 {
        for marker in ["FURNITURE", "ENVIRONMENTS", "TOOLS", "CHARACTERS_V2"] {
            if cur.join(marker).is_dir() {
                return Some(cur);
            }
        }
        if !cur.pop() {
            break;
        }
    }
    None
}

/// Decode a DDS named by an MDL texture path, relative to the corpus root.
fn resolve_texture(root: &std::path::Path, name: &str) -> Option<Vec<u8>> {
    let rel = name.trim_start_matches(['\\', '/']).replace('\\', "/");
    let bytes = std::fs::read(root.join(&rel)).ok()?;
    let img = dds::parse(&bytes).ok()?;
    Some(png::encode_rgba(img.width, img.height, &img.rgba))
}

fn export_vrm(args: &[String]) -> ExitCode {
    let mut mdl_path: Option<PathBuf> = None;
    let mut skn_path: Option<PathBuf> = None;
    let mut out: Option<PathBuf> = None;
    let mut corpus: Option<PathBuf> = None;
    let mut name: Option<String> = None;
    let mut do_tpose = true;
    let mut pivot = tpose::Pivot::UpperArm;

    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--skn" => skn_path = it.next().map(PathBuf::from),
            "--corpus" => corpus = it.next().map(PathBuf::from),
            "--tpose-pivot" => match it.next().map(|s| s.to_ascii_lowercase()).as_deref() {
                Some("shoulder") => pivot = tpose::Pivot::Shoulder,
                Some("upperarm") | Some("arm") => pivot = tpose::Pivot::UpperArm,
                other => {
                    eprintln!("--tpose-pivot expects shoulder|upperarm, got {other:?}");
                    return ExitCode::from(2);
                }
            },
            "--name" => name = it.next().cloned(),
            "--no-tpose" => do_tpose = false,
            "-o" | "--out" => out = it.next().map(PathBuf::from),
            "-h" | "--help" => usage(),
            s if s.starts_with('-') => {
                eprintln!("unknown flag {s}");
                return ExitCode::from(2);
            }
            s => mdl_path = Some(PathBuf::from(s)),
        }
    }
    let (Some(mdl_path), Some(skn_path), Some(out)) = (mdl_path, skn_path, out) else {
        eprintln!(
            "usage: pshome-cli vrm <file.mdl> --skn <file.skn> -o <out.vrm> [--corpus DIR] [--name S] [--no-tpose]"
        );
        return ExitCode::from(2);
    };

    let mdl_bytes = match std::fs::read(&mdl_path) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("cannot read {}: {e}", mdl_path.display());
            return ExitCode::FAILURE;
        }
    };
    let m = match mdl::parse(&mdl_bytes) {
        Ok(m) => m,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::FAILURE;
        }
    };

    let skn_bytes = match std::fs::read(&skn_path) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("cannot read {}: {e}", skn_path.display());
            return ExitCode::FAILURE;
        }
    };
    let rig: &'static Rig = match skn::header_id(&skn_bytes).ok().and_then(Rig::for_avatar_id) {
        Some(r) => r,
        None => {
            eprintln!("error: {} is not a standard avatar skeleton", skn_path.display());
            return ExitCode::FAILURE;
        }
    };
    if rig.avatar_id != m.skeleton_id {
        eprintln!(
            "error: model expects skeleton 0x{:08X} but the file is 0x{:08X}",
            m.skeleton_id, rig.avatar_id
        );
        return ExitCode::FAILURE;
    }
    let sk = match skn::parse_with_rig(&skn_bytes, rig) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::FAILURE;
        }
    };

    let missing = vrm::missing_required(rig);
    if !missing.is_empty() {
        eprintln!("error: rig is missing required VRM bones: {missing:?}");
        return ExitCode::FAILURE;
    }

    finish_export(
        m,
        sk,
        rig,
        &out,
        mdl_path.parent(),
        corpus,
        name,
        do_tpose,
        pivot,
    )
}

/// Shared tail of `vrm` and `outfit`: T-pose, textures, VRM extension, write.
fn finish_export(
    mut m: mdl::Mdl,
    sk: skn::Skeleton,
    rig: &'static Rig,
    out: &std::path::Path,
    hint_dir: Option<&std::path::Path>,
    corpus: Option<PathBuf>,
    name: Option<String>,
    do_tpose: bool,
    pivot: tpose::Pivot,
) -> ExitCode {
    // VRM fixes the humanoid parent-child relationships. Failing here beats
    // shipping a file Unity silently refuses to rig.
    let violations = vrm::validate_hierarchy(rig);
    if !violations.is_empty() {
        eprintln!("error: humanoid hierarchy violates VRMC_vrm:");
        for v in violations {
            eprintln!("  {v}");
        }
        return ExitCode::FAILURE;
    }

    // A-pose -> T-pose, rebaking the mesh through its existing skin weights.
    //
    // When raising about the arm joint, first move the deltoid weights off the
    // clavicle. Rotating the clavicle instead would "work" but lifts the arm
    // 11 cm, because its root sits at the sternum (x 0.017 vs the joint at
    // 0.156).
    if do_tpose && pivot == tpose::Pivot::UpperArm {
        let bind = Pose::compose(&sk, rig);
        if let (Some(sh), Some(arm)) = (rig.index_of("LeftShoulder"), rig.index_of("LeftArm")) {
            let sx = bind.bones[sh].pos[0].abs();
            let ax = bind.bones[arm].pos[0].abs();
            if ax > sx {
                let x0 = sx + 0.35 * (ax - sx);
                let x1 = ax * 1.1;
                tpose::repaint_shoulder_weights(&mut m, rig, x0, x1);
                println!("weights   repainted clavicle->upper arm across x {x0:.3}..{x1:.3}");
            }
        }
    }
    let (final_sk, final_pose, angles) = if do_tpose {
        match tpose::to_t_pose_with(&sk, rig, pivot) {
            Some(t) => {
                let angles = (t.left_angle_deg, t.right_angle_deg);
                m = t.rebake_mdl(&m);
                (t.skeleton, t.pose, angles)
            }
            None => {
                eprintln!("error: could not compute a T-pose for this rig");
                return ExitCode::FAILURE;
            }
        }
    } else {
        (sk.clone(), Pose::compose(&sk, rig), (0.0, 0.0))
    };

    let root = corpus.or_else(|| hint_dir.and_then(detect_corpus_root));
    let hit = std::cell::Cell::new(0usize);
    let miss = std::cell::Cell::new(0usize);
    let resolve = |n: &str| -> Option<Vec<u8>> {
        let r = resolve_texture(root.as_ref()?, n);
        if r.is_some() {
            hit.set(hit.get() + 1);
        } else {
            miss.set(miss.get() + 1);
        }
        r
    };
    let resolver: Option<gltf::TextureResolver> = if root.is_some() {
        Some(&resolve as &dyn Fn(&str) -> Option<Vec<u8>>)
    } else {
        None
    };

    let totals = outfit::totals(&m);
    let mut meta = vrm::Meta::default();
    meta.name = name
        .or_else(|| {
            hint_dir
                .and_then(|d| d.file_name())
                .map(|s| s.to_string_lossy().into_owned())
        })
        .unwrap_or_else(|| meta.name.clone());
    let ext = vrm::extension_json(rig, &meta);

    let glb = gltf::build_full(&m, Some((&final_sk, rig, &final_pose)), resolver, Some(&ext));
    if let Err(e) = std::fs::write(out, &glb) {
        eprintln!("cannot write {}: {e}", out.display());
        return ExitCode::FAILURE;
    }

    let bones = vrm::human_bones(rig).len();
    println!("wrote     {} ({} bytes)", out.display(), glb.len());
    println!(
        "content   {} elements, {} materials, {} verts, {} tris",
        totals.elements, totals.materials, totals.verts, totals.tris
    );
    println!(
        "vrm       VRMC_vrm 1.0, {bones} humanoid bones mapped, name {:?}",
        meta.name
    );
    println!(
        "pose      arms raised {:.1} deg / {:.1} deg (A-pose -> T-pose{})",
        angles.0,
        angles.1,
        if do_tpose { "" } else { ", disabled" }
    );
    match root {
        Some(r) => println!(
            "textures  {} resolved, {} missing (corpus {})",
            hit.get(),
            miss.get(),
            r.display()
        ),
        None => println!("textures  none (no corpus root found; pass --corpus)"),
    }
    ExitCode::SUCCESS
}

/// Build a catalogue manifest from an `OBJECTCATALOGUE_*.xml`.
fn build_manifest(args: &[String]) -> ExitCode {
    let mut path: Option<PathBuf> = None;
    let mut out: Option<PathBuf> = None;
    let mut zip_log: Option<PathBuf> = None;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "-o" | "--out" => out = it.next().map(PathBuf::from),
            "--zip-log" => zip_log = it.next().map(PathBuf::from),
            "-h" | "--help" => usage(),
            s if s.starts_with('-') => {
                eprintln!("unknown flag {s}");
                return ExitCode::from(2);
            }
            s => path = Some(PathBuf::from(s)),
        }
    }
    let (Some(path), Some(out)) = (path, out) else {
        eprintln!("usage: pshome-cli manifest <OBJECTCATALOGUE.xml> -o <manifest.json>");
        return ExitCode::from(2);
    };

    let xml = match std::fs::read(&path) {
        Ok(b) => String::from_utf8_lossy(&b).into_owned(),
        Err(e) => {
            eprintln!("cannot read {}: {e}", path.display());
            return ExitCode::FAILURE;
        }
    };
    let cat = match catalogue::parse(&xml) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::FAILURE;
        }
    };

    let zips = match &zip_log {
        Some(p) => match std::fs::read(p) {
            Ok(b) => {
                let idx = catalogue::parse_zip_log(&String::from_utf8_lossy(&b));
                println!("zip index {} archives, {} uuids", idx.len(), idx.by_uuid.len());
                Some(idx)
            }
            Err(e) => {
                eprintln!("cannot read {}: {e}", p.display());
                return ExitCode::FAILURE;
            }
        },
        None => None,
    };

    let json = cat.to_json_with(zips.as_ref());
    if let Err(e) = std::fs::write(&out, &json) {
        eprintln!("cannot write {}: {e}", out.display());
        return ExitCode::FAILURE;
    }

    let clothing = cat.items.iter().filter(|i| i.category == "clothing").count();
    println!("wrote     {} ({} bytes)", out.display(), json.len());
    println!("objects   {} total, {} clothing", cat.items.len(), clothing);
    if let Some(z) = &zips {
        let clo_with = cat
            .items
            .iter()
            .filter(|i| i.category == "clothing" && z.get(&i.uuid).is_some())
            .count();
        println!(
            "assets    {}/{} clothing have an archive ({:.1}%)",
            clo_with,
            clothing,
            100.0 * clo_with as f64 / clothing.max(1) as f64
        );
    }
    print!("categories");
    for (k, v) in cat.by_category().iter().take(8) {
        print!(" {k}={v}");
    }
    println!();
    print!("slots    ");
    for (k, v) in cat.by_slot().iter().take(16) {
        print!(" {k}={v}");
    }
    println!();
    if !cat.unknown_slots.is_empty() {
        let mut seen: Vec<&String> = Vec::new();
        for s in &cat.unknown_slots {
            if !seen.contains(&s) {
                seen.push(s);
            }
        }
        println!("unmapped  {} distinct slot token(s): {:?}", seen.len(), &seen[..seen.len().min(10)]);
    }
    ExitCode::SUCCESS
}

fn export_outfit(args: &[String]) -> ExitCode {
    let mut mdl_paths: Vec<PathBuf> = Vec::new();
    let mut skn_path: Option<PathBuf> = None;
    let mut out: Option<PathBuf> = None;
    let mut corpus: Option<PathBuf> = None;
    let mut name: Option<String> = None;
    let mut do_tpose = true;
    let mut head_skn_path: Option<PathBuf> = None;
    let mut pivot = tpose::Pivot::UpperArm;

    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--skn" => skn_path = it.next().map(PathBuf::from),
            "--head-skn" => head_skn_path = it.next().map(PathBuf::from),
            "--tpose-pivot" => match it.next().map(|s| s.to_ascii_lowercase()).as_deref() {
                Some("shoulder") => pivot = tpose::Pivot::Shoulder,
                Some("upperarm") | Some("arm") => pivot = tpose::Pivot::UpperArm,
                other => {
                    eprintln!("--tpose-pivot expects shoulder|upperarm, got {other:?}");
                    return ExitCode::from(2);
                }
            },
            "--corpus" => corpus = it.next().map(PathBuf::from),
            "--name" => name = it.next().cloned(),
            "--no-tpose" => do_tpose = false,
            "-o" | "--out" => out = it.next().map(PathBuf::from),
            "-h" | "--help" => usage(),
            s if s.starts_with('-') => {
                eprintln!("unknown flag {s}");
                return ExitCode::from(2);
            }
            s => mdl_paths.push(PathBuf::from(s)),
        }
    }
    let (Some(skn_path), Some(out)) = (skn_path, out) else {
        eprintln!(
            "usage: pshome-cli outfit <a.mdl> <b.mdl> ... --skn <body.skn> -o <out.vrm> \
             [--head-skn <head.skn>] [--corpus DIR] [--name S] [--no-tpose]"
        );
        return ExitCode::from(2);
    };
    if mdl_paths.is_empty() {
        eprintln!("error: no models given");
        return ExitCode::from(2);
    }

    let skn_bytes = match std::fs::read(&skn_path) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("cannot read {}: {e}", skn_path.display());
            return ExitCode::FAILURE;
        }
    };
    let rig: &'static Rig = match skn::header_id(&skn_bytes).ok().and_then(Rig::for_avatar_id) {
        Some(r) => r,
        None => {
            eprintln!("error: {} is not a standard avatar skeleton", skn_path.display());
            return ExitCode::FAILURE;
        }
    };
    let sk = match skn::parse_with_rig(&skn_bytes, rig) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::FAILURE;
        }
    };

    let mut models: Vec<mdl::Mdl> = Vec::with_capacity(mdl_paths.len());
    for p in &mdl_paths {
        let bytes = match std::fs::read(p) {
            Ok(b) => b,
            Err(e) => {
                eprintln!("cannot read {}: {e}", p.display());
                return ExitCode::FAILURE;
            }
        };
        match mdl::parse(&bytes) {
            Ok(m) => models.push(m),
            Err(e) => {
                eprintln!("error: {}: {e}", p.display());
                return ExitCode::FAILURE;
            }
        }
    }

    // Head accessories live on the head aux rig; rebake them into body space and
    // bind them to Head before merging.
    let (head_models, body_models): (Vec<_>, Vec<_>) =
        models.into_iter().partition(|m| pshome_format::rig::HEAD_IDS.contains(&m.skeleton_id));
    let mut parts = body_models;
    if !head_models.is_empty() {
        let Some(hp) = head_skn_path else {
            eprintln!(
                "error: {} head item(s) given but no --head-skn; pass the head skeleton \
                 (e.g. ENVIRONMENTS/LOCKWOOD_STORE/CHARACTER_ANIMS/FEMALE_HEAD_BASE.SKN)",
                head_models.len()
            );
            return ExitCode::from(2);
        };
        let hbytes = match std::fs::read(&hp) {
            Ok(b) => b,
            Err(e) => {
                eprintln!("cannot read {}: {e}", hp.display());
                return ExitCode::FAILURE;
            }
        };
        let hrig: &'static Rig = match skn::header_id(&hbytes).ok().and_then(Rig::for_avatar_id) {
            Some(r) if r.is_head_rig() => r,
            _ => {
                eprintln!("error: {} is not a head aux skeleton", hp.display());
                return ExitCode::FAILURE;
            }
        };
        let hsk = match skn::parse_with_rig(&hbytes, hrig) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("error: {e}");
                return ExitCode::FAILURE;
            }
        };
        let body_bind = Pose::compose(&sk, rig);
        match outfit::attach_head(&head_models, &hsk, hrig, &body_bind, rig) {
            Ok(attached) => {
                println!(
                    "attached  {} head item(s) via {} ({})",
                    head_models.len(),
                    hrig.len(),
                    hp.display()
                );
                parts.push(attached);
            }
            Err(e) => {
                eprintln!("error: {e}");
                return ExitCode::FAILURE;
            }
        }
    }

    let merged = match outfit::merge(&parts, rig) {
        Ok(m) => m,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::FAILURE;
        }
    };

    let missing = vrm::missing_required(rig);
    if !missing.is_empty() {
        eprintln!("error: rig is missing required VRM bones: {missing:?}");
        return ExitCode::FAILURE;
    }

    let hint = mdl_paths[0].parent();
    finish_export(merged, sk, rig, &out, hint, corpus, name, do_tpose, pivot)
}

fn export_glb(args: &[String]) -> ExitCode {
    let mut mdl_path: Option<PathBuf> = None;
    let mut skn_path: Option<PathBuf> = None;
    let mut out: Option<PathBuf> = None;
    let mut corpus: Option<PathBuf> = None;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--skn" => skn_path = it.next().map(PathBuf::from),
            "--corpus" => corpus = it.next().map(PathBuf::from),
            "-o" | "--out" => out = it.next().map(PathBuf::from),
            "-h" | "--help" => usage(),
            s if s.starts_with('-') => {
                eprintln!("unknown flag {s}");
                return ExitCode::from(2);
            }
            s => mdl_path = Some(PathBuf::from(s)),
        }
    }
    let (Some(mdl_path), Some(out)) = (mdl_path, out) else {
        eprintln!("usage: pshome-cli glb <file.mdl> [--skn <file.skn>] -o <out.glb>");
        return ExitCode::from(2);
    };

    let mdl_bytes = match std::fs::read(&mdl_path) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("cannot read {}: {e}", mdl_path.display());
            return ExitCode::FAILURE;
        }
    };
    let m = match mdl::parse(&mdl_bytes) {
        Ok(m) => m,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::FAILURE;
        }
    };

    // Skinning data only if a matching skeleton is supplied.
    let mut skel_store: Option<(skn::Skeleton, &'static Rig, Pose)> = None;
    if let Some(sp) = skn_path {
        let sb = match std::fs::read(&sp) {
            Ok(b) => b,
            Err(e) => {
                eprintln!("cannot read {}: {e}", sp.display());
                return ExitCode::FAILURE;
            }
        };
        let rig = match skn::header_id(&sb).and_then(|id| {
            Rig::for_avatar_id(id).ok_or(skn::SknError::ForeignRig {
                found: id,
                expected: m.skeleton_id,
            })
        }) {
            Ok(r) => r,
            Err(e) => {
                eprintln!("error: {e}");
                return ExitCode::FAILURE;
            }
        };
        if rig.avatar_id != m.skeleton_id {
            eprintln!(
                "error: model expects skeleton 0x{:08X} but {} is 0x{:08X}",
                m.skeleton_id,
                sp.display(),
                rig.avatar_id
            );
            return ExitCode::FAILURE;
        }
        let sk = match skn::parse_with_rig(&sb, rig) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("error: {e}");
                return ExitCode::FAILURE;
            }
        };
        let pose = Pose::compose(&sk, rig);
        skel_store = Some((sk, rig, pose));
    }

    // MDL texture filenames are relative to the corpus root (USRDIR).
    let root = corpus.or_else(|| mdl_path.parent().and_then(detect_corpus_root));
    let hit = std::cell::Cell::new(0usize);
    let miss = std::cell::Cell::new(0usize);
    let resolve = |name: &str| -> Option<Vec<u8>> {
        let root = root.as_ref()?;
        let rel = name.trim_start_matches(['\\', '/']).replace('\\', "/");
        match std::fs::read(root.join(&rel)).ok().and_then(|b| dds::parse(&b).ok()) {
            Some(img) => {
                hit.set(hit.get() + 1);
                Some(png::encode_rgba(img.width, img.height, &img.rgba))
            }
            None => {
                miss.set(miss.get() + 1);
                None
            }
        }
    };
    let resolver: Option<gltf::TextureResolver> = if root.is_some() {
        Some(&resolve as &dyn Fn(&str) -> Option<Vec<u8>>)
    } else {
        None
    };

    let glb = match &skel_store {
        Some((sk, rig, pose)) => gltf::build_with(&m, Some((sk, rig, pose)), resolver),
        None => gltf::build_with(&m, None, resolver),
    };

    if let Err(e) = std::fs::write(&out, &glb) {
        eprintln!("cannot write {}: {e}", out.display());
        return ExitCode::FAILURE;
    }

    println!(
        "wrote     {} ({} bytes, {} elements, {} verts, {} tris{})",
        out.display(),
        glb.len(),
        m.elements.len(),
        m.elements.iter().map(|e| e.num_vertices as u64).sum::<u64>(),
        m.elements.iter().filter_map(|e| e.triangle_count()).sum::<usize>(),
        if skel_store.is_some() { ", skinned" } else { ", static" }
    );
    match root {
        Some(r) => println!(
            "textures  {} resolved, {} missing (corpus {})",
            hit.get(),
            miss.get(),
            r.display()
        ),
        None => println!("textures  none (no corpus root found; pass --corpus)"),
    }
    ExitCode::SUCCESS
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() || args[0] == "-h" || args[0] == "--help" {
        usage();
    }
    if args[0] != "skn" {
        if args[0] == "mdl" {
            return inspect_mdl(&args[1..]);
        }
        if args[0] == "glb" {
            return export_glb(&args[1..]);
        }
        if args[0] == "dds" {
            return inspect_dds(&args[1..]);
        }
        if args[0] == "vrm" {
            return export_vrm(&args[1..]);
        }
        if args[0] == "outfit" {
            return export_outfit(&args[1..]);
        }
        if args[0] == "manifest" {
            return build_manifest(&args[1..]);
        }
        eprintln!("unknown subcommand {:?}\n", args[0]);
        usage();
    }

    let mut path: Option<PathBuf> = None;
    let mut explicit_rig: Option<Gender> = None;
    let mut force = false;
    let mut show_all = false;

    let mut it = args[1..].iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--rig" => match it.next().map(|s| s.to_ascii_lowercase()).as_deref() {
                Some("female") | Some("f") => explicit_rig = Some(Gender::Female),
                Some("male") | Some("m") => explicit_rig = Some(Gender::Male),
                other => {
                    eprintln!("--rig expects female|male, got {other:?}");
                    return ExitCode::from(2);
                }
            },
            "--force" => force = true,
            "--all" => show_all = true,
            "-h" | "--help" => usage(),
            s if s.starts_with('-') => {
                eprintln!("unknown flag {s}");
                return ExitCode::from(2);
            }
            s => path = Some(PathBuf::from(s)),
        }
    }

    let Some(path) = path else {
        eprintln!("missing <file.skn>");
        return ExitCode::from(2);
    };

    let bytes = match std::fs::read(&path) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("cannot read {}: {e}", path.display());
            return ExitCode::FAILURE;
        }
    };

    let id = match skn::header_id(&bytes) {
        Ok(i) => i,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::FAILURE;
        }
    };

    let rig: &'static Rig = match (explicit_rig, Rig::for_avatar_id(id)) {
        (Some(g), known) => {
            if !force {
                if let Some(k) = known {
                    if k.gender != g {
                        eprintln!(
                            "error: skeleton 0x{id:08X} is a {:?} avatar skeleton, but --rig says {:?}\n\
                             pass --force to compose anyway",
                            k.gender, g
                        );
                        return ExitCode::FAILURE;
                    }
                }
            }
            Rig::for_gender(g)
        }
        (None, Some(k)) => k,
        (None, None) => {
            if !force {
                let known: Vec<String> = BODY_IDS.iter().map(|i| format!("0x{i:08X}")).collect();
                eprintln!(
                    "error: skeleton id 0x{id:08X} is not a standard avatar rig \
                     (known: {})\nseveral distinct 81-bone rigs exist, so bone count \
                     alone cannot select a table; pass --rig + --force to compose anyway",
                    known.join(", ")
                );
                return ExitCode::FAILURE;
            }
            eprintln!("warning: composing unknown skeleton 0x{id:08X} against the female rig");
            Rig::for_gender(Gender::Female)
        }
    };

    if let Err(e) = rig.validate() {
        eprintln!("internal: rig table invalid: {e}");
        return ExitCode::FAILURE;
    }

    let sk = if force {
        match skn::parse(&bytes) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("error: {e}");
                return ExitCode::FAILURE;
            }
        }
    } else {
        match skn::parse_with_rig(&bytes, rig) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("error: {e}");
                return ExitCode::FAILURE;
            }
        }
    };

    if sk.bones.len() != rig.len() {
        eprintln!(
            "error: {} bones cannot compose against a {}-bone rig",
            sk.bones.len(),
            rig.len()
        );
        return ExitCode::FAILURE;
    }

    let pose = Pose::compose(&sk, rig);
    let b = pose.bounds();
    let size = b.size();

    println!("file      {}", path.display());
    println!(
        "skeleton  0x{:08X}  ({} bones, {:?})",
        sk.id,
        sk.bones.len(),
        rig.gender
    );
    println!(
        "bounds    x[{:+.3},{:+.3}] y[{:+.3},{:+.3}] z[{:+.3},{:+.3}]",
        b.min[0], b.max[0], b.min[1], b.max[1], b.min[2], b.max[2]
    );
    println!("size      {:.3} x {:.3} x {:.3} m", size[0], size[1], size[2]);

    // Use the humanoid `hips` bone (Pelvis), not `Hips`, so the printed number
    // matches what the VRM actually declares.
    let hips = vrm::HUMANOID_MAP
        .iter()
        .find(|(v, _)| *v == "hips")
        .and_then(|(_, p)| rig.index_of(p));
    let (Some(hips), Some(lh), Some(rh)) =
        (hips, rig.index_of("LeftHand"), rig.index_of("RightHand"))
    else {
        // A head aux rig has no humanoid mapping: no legs, no arms. Report the
        // composed skeleton instead of panicking.
        println!("\n  bones (rig has no humanoid mapping)");
        for i in 0..sk.bones.len() {
            let p = rig
                .parent(i)
                .map(|p| p.to_string())
                .unwrap_or_else(|| "-".into());
            let q = pose.bones[i].pos;
            println!(
                "  {i:3}  {p:>6}  {:<30} {:+.3}  {:+.3}  {:+.3}",
                rig.name(i),
                q[0],
                q[1],
                q[2]
            );
        }
        return ExitCode::SUCCESS;
    };
    println!("hips y    {:.3}", pose.bones[hips].pos[1]);
    println!(
        "hand x    {:.3} / {:.3}  (symmetry {:.4})",
        pose.bones[lh].pos[0],
        pose.bones[rh].pos[0],
        pose.bones[lh].pos[0] + pose.bones[rh].pos[0]
    );

    if show_all {
        println!("\n  idx  parent  name                          x       y       z");
        for i in 0..sk.bones.len() {
            let p = rig.parent(i).map(|p| p.to_string()).unwrap_or_else(|| "-".into());
            let q = pose.bones[i].pos;
            println!(
                "  {i:3}  {p:>6}  {:<28} {:+.3}  {:+.3}  {:+.3}",
                rig.name(i),
                q[0],
                q[1],
                q[2]
            );
        }
    } else {
        println!("\n  VRM humanoid mapping");
        for &(vrm_name, ph) in vrm::HUMANOID_MAP {
            let i = rig.index_of(ph).expect("humanoid bone present");
            let q = pose.bones[i].pos;
            println!(
                "  {vrm_name:<24} <- {ph:<16} {:+.3}  {:+.3}  {:+.3}",
                q[0], q[1], q[2]
            );
        }
    }

    // Human-proportion assertions. These make the composition order
    // falsifiable: a transposed quaternion multiply still yields a skeleton,
    // but not one that is 1.4-2.1 m tall with mirrored hands. They cannot,
    // however, distinguish rigs — that is the skeleton id's job.
    let mut fails = Vec::new();
    let height = size[1];
    if !(1.4..=2.1).contains(&height) {
        fails.push(format!("height {height:.3} m outside 1.4-2.1 m"));
    }
    if b.min[1].abs() > 0.05 {
        fails.push(format!("lowest bone y {:.3} not near floor", b.min[1]));
    }
    let hips_y = pose.bones[hips].pos[1];
    if !(0.7..=1.2).contains(&hips_y) {
        fails.push(format!("hips y {hips_y:.3} outside 0.7-1.2 m"));
    }
    let sym = (pose.bones[lh].pos[0] + pose.bones[rh].pos[0]).abs();
    if sym > 1e-3 {
        fails.push(format!("hands not mirrored (sum {sym:.4})"));
    }
    if pose.bones[lh].pos[0] <= 0.05 {
        fails.push("left hand is not on +x".to_string());
    }
    // PS Home ships an A-pose: arms angled down, not horizontal. Asserting the
    // angle catches a wrong rotation composition that still lands the hands at
    // a plausible height.
    let la = rig.index_of("LeftArm").unwrap();
    let dx = pose.bones[lh].pos[0] - pose.bones[la].pos[0];
    let dy = pose.bones[la].pos[1] - pose.bones[lh].pos[1];
    let arm_deg = dy.atan2(dx).to_degrees();
    println!("arm angle {arm_deg:.1} deg below horizontal (A-pose)");
    if !(20.0..=80.0).contains(&arm_deg) {
        fails.push(format!("arm angle {arm_deg:.1} deg outside 20-80 (expected A-pose)"));
    }

    if fails.is_empty() {
        println!("\nOK: bind pose validates as an A-posed human");
        ExitCode::SUCCESS
    } else {
        println!();
        for f in &fails {
            eprintln!("FAIL: {f}");
        }
        ExitCode::FAILURE
    }
}
