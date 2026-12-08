//! `pshome-cli` — skeleton inspection and validation.
//!
//! Phase M0 of the avatar->VRM pipeline: prove that an `SK08` skeleton decodes
//! and composes into a human-proportioned bind pose along the correct rig.

mod creator_controls;
mod game_textures;
mod textures;

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use pshome_format::{builtin, catalogue, dds, depot, gltf, mdl, object, outfit, png, tpose, vrm};
use pshome_format::pose::Pose;
use pshome_format::rig::{Gender, Rig, BODY_IDS};
use pshome_format::skn;

fn usage() -> ! {
    eprintln!(
        "pshome-cli — PlayStation Home asset tooling

USAGE:
    pshome-cli skn <file.skn> [--rig female|male] [--force] [--all]
    pshome-cli mdl <file.mdl> [--streams]
    pshome-cli preset <COREDATA.BAR> <number>
    pshome-cli face <male|female> [CONTROL=VALUE ...]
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
    --skin <n>        skin tone 0..11 (default 0, the original maps); see README
    --brow <c>        eyebrow colour: a character-creator swatch name or #rrggbb
    --eyes <c>        iris colour: one of the creator's six names or #rrggbb
    --body-width <p>  body width from -100 (thin) to 100 (fat), default 0
    --face <pairs>    facial controls as CONTROL=VALUE[,CONTROL=VALUE], in the
                      game's -1..1 units; evaluated and baked into the head's
                      morphs (try `pshome-cli face female 41=-0.5` to explore)
    --makeup <list>   makeup to paint on the head: eyeliner, eyeliner_upper,
                      eyeshadow, blusher; `name[=0..1]`, comma separated. Needs
                      --game-dir, since the masks live in COREDATA.BAR

EXIT:
    0  decoded and validated
    1  decode error, id mismatch, or failed human-proportion check
    2  usage error"
    );
    std::process::exit(2)
}

/// Inspect the original preset without claiming that the exporter applies it.
fn inspect_preset(args: &[String]) -> ExitCode {
    let [path, number] = args else {
        eprintln!("usage: pshome-cli preset <COREDATA.BAR> <number 1..42>");
        return ExitCode::from(2);
    };
    let number: u8 = match number.parse::<u8>() {
        Ok(n @ 1..=42) => n,
        _ => {
            eprintln!("error: preset number must be 1..42");
            return ExitCode::from(2);
        }
    };
    let archive = match pshome_format::bar::Bar::open(Path::new(path)) {
        Ok(archive) => archive,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::FAILURE;
        }
    };
    let preset = match pshome_format::avatar::load_preset(&archive, number) {
        Ok(preset) => preset,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::FAILURE;
        }
    };
    let output = serde_json::json!({
        "preset": number,
        "version": preset.version,
        "gender": preset.gender.map(|gender| match gender {
            Gender::Male => "male",
            Gender::Female => "female",
        }),
        "rig": preset.rig,
        "clothing": preset.clothing,
        "collections": preset.collections,
        "controls": preset.controls.as_slice(),
        "raw_controls": preset.raw_controls,
    });
    println!("{output}");
    ExitCode::SUCCESS
}

/// Evaluate the character creator's facial expressions and print the morph
/// weights they produce, keyed by the head model's blend-target hashes.
///
/// `pshome-cli face <male|female> [CONTROL=VALUE ...]` - each assignment drives
/// one argument of the expression set in the game's own -1..1 units.
/// `blend <file.mdl> <name|hash>...` - test candidate names against the model's
/// own blend-target hashes.
///
/// A morph target's hash is `!CRC32` of its name, so a guessed name can be
/// checked outright: a match names the target for good. With no candidates the
/// command lists the targets that still have no name, which is the list worth
/// guessing against.
fn blend_lookup(args: &[String]) -> ExitCode {
    let Some(path) = args.first() else {
        eprintln!("usage: pshome-cli blend <file.mdl> [name|hash ...]");
        return ExitCode::from(2);
    };
    let bytes = match std::fs::read(path) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("cannot read {path}: {e}");
            return ExitCode::FAILURE;
        }
    };
    let m = match pshome_format::mdl::parse(&bytes) {
        Ok(m) => m,
        Err(e) => {
            eprintln!("{path}: {e}");
            return ExitCode::FAILURE;
        }
    };
    let mut present: std::collections::BTreeMap<u32, usize> = Default::default();
    for e in &m.elements {
        for t in &e.blend {
            *present.entry(t.name_hash).or_default() += 1;
        }
    }
    if args.len() == 1 {
        println!("{:<10} {:>6}  {}", "hash", "rows", "known name");
        for (&h, &rows) in &present {
            let name = pshome_format::mdl::blend::name_of(h).unwrap_or("");
            println!("{h:08X} {rows:>6}  {name}");
        }
        return ExitCode::SUCCESS;
    }
    for cand in &args[1..] {
        // A hash given directly is looked up as is; anything else is hashed.
        let h = u32::from_str_radix(cand.trim_start_matches("0x"), 16)
            .ok()
            .filter(|_| cand.len() == 8 || cand.starts_with("0x"))
            .unwrap_or_else(|| pshome_format::object::name_hash(cand));
        let verdict = if present.contains_key(&h) {
            "TARGET"
        } else {
            "no such target"
        };
        println!("{cand:<28} -> {h:08X}  {verdict}");
    }
    ExitCode::SUCCESS
}

fn inspect_face(args: &[String]) -> ExitCode {
    use pshome_format::face_eval::{FaceEval, Sex};
    let mut sex = Sex::Female;
    let mut inputs: Vec<(usize, f32)> = Vec::new();
    for (i, a) in args.iter().enumerate() {
        match a.as_str() {
            "male" => sex = Sex::Male,
            "female" => sex = Sex::Female,
            s if s.contains('=') => {
                let (k, v) = s.split_once('=').unwrap();
                match (k.parse::<usize>(), v.parse::<f32>()) {
                    (Ok(k), Ok(v)) => inputs.push((k, v)),
                    _ => {
                        eprintln!("error: expected CONTROL=VALUE, got {s:?}");
                        return ExitCode::from(2);
                    }
                }
            }
            s if s.starts_with('-') => {
                eprintln!("hint: negative values are written CONTROL=-0.5");
                eprintln!("error: unexpected argument {s:?} (argument {i})");
                return ExitCode::from(2);
            }
            s => {
                eprintln!("error: unknown argument {s:?}");
                return ExitCode::from(2);
            }
        }
    }
    let mut eval = FaceEval::new(sex);
    for (k, v) in inputs {
        eval.set_scalar(k, v);
    }
    eval.evaluate(sex);
    let outputs: Vec<_> = eval
        .outputs()
        .filter(|(_, w)| *w != 0.0)
        .map(|(h, w)| serde_json::json!({ "hash": format!("{h:08X}"), "weight": w }))
        .collect();
    // Joint channels are reported but not applied: their handles are ATG rig
    // names resolved at runtime, so they cannot yet be mapped onto a bone.
    let joints: Vec<_> = eval
        .joint_channels(sex)
        .into_iter()
        .map(|(kind, joint, comp, v)| {
            serde_json::json!({
                "kind": match kind {
                    pshome_format::face_eval::ArgKind::Angle => "angle",
                    pshome_format::face_eval::ArgKind::Translation => "translation",
                    pshome_format::face_eval::ArgKind::Scale => "scale",
                    pshome_format::face_eval::ArgKind::Scalar => "scalar",
                },
                "joint": joint,
                "component": comp,
                "value": v,
            })
        })
        .collect();
    println!(
        "{}",
        serde_json::json!({
            "sex": match sex { Sex::Male => "male", Sex::Female => "female" },
            "arguments": eval.args().len(),
            "active": outputs,
            "joints": joints,
        })
    );
    ExitCode::SUCCESS
}

fn inspect_mdl(args: &[String]) -> ExitCode {
    let mut path: Option<PathBuf> = None;
    let mut show_streams = false;
    let mut show_bounds = false;
    let mut weights_bone: Option<String> = None;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--streams" => show_streams = true,
            "--bounds" => show_bounds = true,
            "--weights" => weights_bone = it.next().cloned(),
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

    if let Some(bone) = weights_bone {
        if dump_bone_weights(&m, &bone).is_err() {
            return ExitCode::FAILURE;
        }
    }

    for (i, e) in m.elements.iter().enumerate() {
        println!(
            "  el{i}  0x{:08X} prim={} verts={} stride={} idx={} mat=0x{:08X}",
            e.name_hash, e.primitive_type, e.num_vertices, e.vertex_stride, e.indices.len(), e.material_hash
        );
        if !e.blend.is_empty() {
            let named = e.blend.iter().filter(|t| mdl::blend::name_of(t.name_hash).is_some()).count();
            println!("        blend   {} target(s), {named} named", e.blend.len());
            if show_streams {
                for (k, t) in e.blend.iter().enumerate() {
                    let peak = t.deltas.iter().flat_map(|(_, d)| d.iter()).fold(0f32, |a, v| a.max(v.abs()));
                    println!(
                        "        target {k:2} 0x{:08X} {:<18} {:4} vertices, peak {:.1} mm",
                        t.name_hash,
                        mdl::blend::name_of(t.name_hash).unwrap_or("?"),
                        t.deltas.len(),
                        peak * 1000.0
                    );
                    // Where the target bites: unnamed morphs are only identifiable
                    // by the region and direction they move, so print the span of
                    // the vertices they touch.
                    if show_bounds {
                        let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
                        let mut n = 0;
                        if let Some(pos) = e
                            .streams
                            .iter()
                            .find(|s| s.name_hash == mdl::attr::POSITION && s.components_per_vertex() == 3)
                        {
                            for &(v, _) in &t.deltas {
                                let v = v as usize;
                                if v * 3 + 3 > pos.data.len() {
                                    continue;
                                }
                                n += 1;
                                for k in 0..3 {
                                    lo[k] = lo[k].min(pos.data[v * 3 + k]);
                                    hi[k] = hi[k].max(pos.data[v * 3 + k]);
                                }
                            }
                        }
                        if n > 0 {
                            println!(
                                "                 region x[{:+.3},{:+.3}] y[{:+.3},{:+.3}] z[{:+.3},{:+.3}]",
                                lo[0], hi[0], lo[1], hi[1], lo[2], hi[2]
                            );
                        }
                    }
                }
            }
        }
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
    for mat in &m.materials {
        let spec = pshome_format::material::spec(mat);
        println!(
            "  mat 0x{:08X} {:?}  base=0x{:08X} {:?} rs=0x{:X} test_ref={} -> {}{}",
            mat.instance_hash,
            mat.filename,
            mat.material_hash,
            spec.shade,
            mat.render_state_bits,
            mat.alpha_test_ref,
            spec.alpha_mode_str(),
            if spec.double_sided { " double-sided" } else { "" }
        );
        for (h, t) in mat.texture_hashes.iter().zip(mat.textures.iter()) {
            println!("        tex 0x{h:08X} {:?}", t.filename);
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

/// `bar <archive> <hash> [-o out.agf]` - dump one archive entry by hash.
///
/// Makeup masks have no stored path: they are addressed by hash alone, so there
/// is no other way to look at them.
/// `mask <file.agf>...` - describe each makeup mask's shape.
///
/// The masks have no stored names, so the only way to tell a cheek layer from a
/// wrinkle relief map is to measure it: how much of the face it covers, whether
/// coverage is symmetric about the vertical midline, and which rows it occupies.
fn inspect_mask(args: &[String]) -> ExitCode {
    println!("{:<14} {:>8} {:>7} {:>8} {:>8}  rows", "mask", "cover", "balance", "top%", "rows");
    for path in args.iter().filter(|a| !a.starts_with('-')) {
        let bytes = match std::fs::read(path) {
            Ok(b) => b,
            Err(e) => {
                eprintln!("{path}: {e}");
                continue;
            }
        };
        let m = match pshome_format::agf::parse(&bytes) {
            Ok(m) => m,
            Err(e) => {
                eprintln!("{path}: {e}");
                continue;
            }
        };
        let (w, h) = (m.width as usize, m.height as usize);
        // Coverage is the green channel: the four identified layers read it.
        let mut cov = 0usize;
        let mut left = 0usize;
        let mut right = 0usize;
        let mut row_lo = h;
        let mut row_hi = 0usize;
        for y in 0..h {
            for x in 0..w {
                let i = m.indices[y * w + x] as usize;
                let g = m.palette.get(i).map(|p| p[2]).unwrap_or(0);
                if g > 8 {
                    cov += 1;
                    if x < w / 2 {
                        left += 1;
                    } else {
                        right += 1;
                    }
                    row_lo = row_lo.min(y);
                    row_hi = row_hi.max(y);
                }
            }
        }
        let balance = if left.max(right) == 0 {
            1.0
        } else {
            left.min(right) as f32 / left.max(right) as f32
        };
        let name = std::path::Path::new(path)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("?");
        if let Some(dir) = args
            .windows(2)
            .find(|w| w[0] == "-o")
            .map(|w| std::path::PathBuf::from(&w[1]))
        {
            // Paint the mask flat so its shape can be looked at.
            let mut rgba = vec![0u8; w * h * 4];
            for y in 0..h {
                for x in 0..w {
                    let i = m.indices[y * w + x] as usize;
                    let g = m.palette.get(i).map(|p| p[2]).unwrap_or(0);
                    let o = (y * w + x) * 4;
                    rgba[o] = g;
                    rgba[o + 1] = g;
                    rgba[o + 2] = g;
                    rgba[o + 3] = 255;
                }
            }
            let _ = std::fs::create_dir_all(&dir);
            let _ = std::fs::write(dir.join(format!("{name}.png")), pshome_format::png::encode_rgba(w as u32, h as u32, &rgba));
        }
        println!(
            "{name:<14} {:>6.2}% {:>8.2} {:>6.1}% {:>3}-{:<3}",
            cov as f32 / (w * h) as f32 * 100.0,
            balance,
            (row_lo as f32 / h as f32) * 100.0,
            row_lo,
            row_hi
        );
    }
    ExitCode::SUCCESS
}

fn inspect_bar(args: &[String]) -> ExitCode {
    let Some(path) = args.first() else {
        eprintln!("usage: pshome-cli bar <archive.BAR> <hash> [-o out]");
        return ExitCode::from(2);
    };
    let scanning = args.iter().any(|a| a == "--scan");
    let hash = if scanning { 0 } else {
        match args.get(1).and_then(|h| u32::from_str_radix(h.trim_start_matches("0x"), 16).ok()) {
            Some(h) => h,
            None => {
                eprintln!("hash must be hex, e.g. 0xad45adfc");
                return ExitCode::from(2);
            }
        }
    };
    let archive = match pshome_format::bar::Bar::open(path) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    };
    // `--scan` walks every entry and reports the ones that are AGF masks. The
    // archive compresses every entry, so a signature search over the raw file
    // finds nothing and only the reader can say.
    if scanning {
        let mut found = 0usize;
        for h in archive.hashes() {
            let Ok(Some(bytes)) = archive.read_hash(h) else { continue };
            if bytes.len() >= 12 && &bytes[..4] == b"AGF\0" {
                let w = u32::from_be_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
                let hh = u32::from_be_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]);
                println!("{h:08x}  {w}x{hh}  {} bytes", bytes.len());
                found += 1;
            }
        }
        println!("{found} AGF entries");
        return ExitCode::SUCCESS;
    }
    let bytes = match archive.read_hash(hash) {
        Ok(Some(b)) => b,
        Ok(None) => {
            eprintln!("no entry {hash:08x}");
            return ExitCode::FAILURE;
        }
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    };
    if let Some(out) = args.windows(2).find(|w| w[0] == "-o").map(|w| &w[1]) {
        if let Err(e) = std::fs::write(out, &bytes) {
            eprintln!("cannot write {out}: {e}");
            return ExitCode::FAILURE;
        }
        println!("wrote {out} ({} bytes)", bytes.len());
        return ExitCode::SUCCESS;
    }
    println!("{hash:08x}  {} bytes  magic {:?}", bytes.len(), &bytes[..4.min(bytes.len())]);
    ExitCode::SUCCESS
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

fn export_vrm(args: &[String]) -> ExitCode {
    let mut mdl_path: Option<PathBuf> = None;
    let mut skn_path: Option<PathBuf> = None;
    let mut out: Option<PathBuf> = None;
    let mut corpus: Option<PathBuf> = None;
    let mut game_dir: Option<PathBuf> = None;
    let mut name: Option<String> = None;
    let mut do_tpose = true;
    let mut pivot = tpose::Pivot::UpperArm;
    let mut look = textures::Look::default();

    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--skn" => skn_path = it.next().map(PathBuf::from),
            "--corpus" => {
                if let Some(c) = it.next() {
                    corpus = Some(PathBuf::from(c));
                }
            }
            "--game-dir" => game_dir = it.next().map(PathBuf::from),
            "--tpose-pivot" => match it.next().map(|s| s.to_ascii_lowercase()).as_deref() {
                Some("shoulder") => pivot = tpose::Pivot::Shoulder,
                Some("upperarm") | Some("arm") => pivot = tpose::Pivot::UpperArm,
                other => {
                    eprintln!("--tpose-pivot expects shoulder|upperarm, got {other:?}");
                    return ExitCode::from(2);
                }
            },
            "--skin" | "--brow" | "--hair" | "--brow-style" | "--eyes" | "--body-width" | "--body-height" | "--face" | "--makeup" => {
                if let Err(e) = look.take(a, it.next()) {
                    eprintln!("{e}");
                    return ExitCode::from(2);
                }
            }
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

    let roots: Vec<PathBuf> = corpus
        .clone()
        .into_iter()
        .chain(mdl_path.parent().and_then(detect_corpus_root))
        .collect();
    finish_export(
        m,
        sk,
        rig,
        &out,
        roots,
        corpus,
        name,
        do_tpose,
        pivot,
        look,
        game_dir,
    )
}

/// Shared tail of `vrm` and `outfit`: T-pose, textures, VRM extension, write.
fn finish_export(
    mut m: mdl::Mdl,
    sk: skn::Skeleton,
    rig: &'static Rig,
    out: &std::path::Path,
    roots: Vec<PathBuf>,
    corpus: Option<PathBuf>,
    name: Option<String>,
    do_tpose: bool,
    pivot: tpose::Pivot,
    mut look: textures::Look,
    game_dir: Option<PathBuf>,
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
        let n = tpose::repair_arm_weights(&mut m, rig);
        println!("weights   moved the deltoid off the clavicle on {n} vertices");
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

    // Texture roots: an explicit corpus wins, otherwise search every item root.
    // Depot items each carry their own asset tree, so a path may live in any of
    // them.
    // Every root is searched: the head maps and the eyebrow masks ship in
    // different archives, and a single explicit corpus cannot hold both.
    let search: Vec<PathBuf> = if roots.is_empty() {
        corpus.into_iter().collect()
    } else {
        roots
    };
    let hit = std::cell::Cell::new(0usize);
    let missing_names = std::cell::RefCell::new(std::collections::BTreeSet::<String>::new());
    // PNG encoding dominates a build: a 512x512 map costs 125-300 ms because the
    // whole thing is deflated. Several materials name the same texture (the eye
    // and teeth maps appear twice), and the glTF builder's own cache cannot help
    // because it only sees the finished bytes. Memoising here turns each distinct
    // texture into one encode per build.
    let encoded: std::cell::RefCell<std::collections::HashMap<(String, Option<String>), Vec<u8>>> =
        Default::default();
    let mut index = textures::Index::new(search.clone()).with_look(look);
    if let Some(dir) = &game_dir {
        index = index.with_game_dir(dir);
    }
    let resolve = |n: &str, a: Option<&str>| -> Option<Vec<u8>> {
        // An alpha map that cannot be found leaves the hair a solid block of the
        // colour map's grey fill, so it is reported like any other missing texture.
        if let Some(a) = a {
            if !index.is_empty() && index.path_for(a).is_none() {
                missing_names.borrow_mut().insert(pshome_format::shared::basename(a));
            }
        }
        let key = (n.to_string(), a.map(str::to_string));
        if let Some(png) = encoded.borrow().get(&key) {
            hit.set(hit.get() + 1);
            return Some(png.clone());
        }
        match index.resolve(n, a) {
            Some(png) => {
                encoded.borrow_mut().insert(key, png.clone());
                hit.set(hit.get() + 1);
                Some(png)
            }
            None => {
                if !index.is_empty() {
                    missing_names
                        .borrow_mut()
                        .insert(pshome_format::shared::basename(n));
                }
                None
            }
        }
    };
    let resolver: Option<gltf::TextureResolver> = if search.is_empty() {
        None
    } else {
        Some(&resolve as &dyn Fn(&str, Option<&str>) -> Option<Vec<u8>>)
    };

    let totals = outfit::totals(&m);
    let mut meta = vrm::Meta::default();
    meta.name = name
        .or_else(|| {
            search
                .first()
                .and_then(|d| d.file_name())
                .map(|s| s.to_string_lossy().into_owned())
        })
        .unwrap_or_else(|| meta.name.clone());
    // Live expressions: name the head's own morph targets, bind them to VRM
    // expression presets, and let the exporter emit target accessors. Without
    // targets this is exactly the old path.
    // One entry per hash: elements share a target list, so collecting straight
    // from every element would bind the same target several times.
    let mut named: Vec<(u32, &str)> = Vec::new();
    for t in m.elements.iter().flat_map(|e| e.blend.iter()) {
        if let Some(name) = pshome_format::mdl::blend::name_of(t.name_hash) {
            if !named.iter().any(|&(h, _)| h == t.name_hash) {
                named.push((t.name_hash, name));
            }
        }
    }
    let mut targets: Vec<u32> = Vec::new();
    for &(h, _) in &named {
        if !targets.contains(&h) {
            targets.push(h);
        }
    }
    let expressions = vrm::head_expressions(&named);
    let ext = vrm::extension_json(rig, &meta);
    let ext = if targets.is_empty() {
        ext
    } else {
        match vrm::expressions_json(&expressions, 0, |h| targets.iter().position(|&t| t == h)) {
            Some(expr) => vrm::add_expressions(&ext, &expr),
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
        resolver,
        Some(&ext),
        morphs.as_ref(),
    );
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
    if search.is_empty() {
        println!("textures  none (no asset root; pass --corpus)");
    } else {
        let missing = missing_names.borrow();
        println!(
            "textures  {} resolved, {} missing ({} root{})",
            hit.get(),
            missing.len(),
            search.len(),
            if search.len() == 1 { "" } else { "s" }
        );
        for n in missing.iter() {
            println!("  missing {n}");
        }
    }
    ExitCode::SUCCESS
}

/// Recursively collect files under `root` whose name satisfies `pred`.
fn find_files(root: &Path, pred: &dyn Fn(&Path) -> bool) -> Vec<PathBuf> {
    fn walk(dir: &Path, pred: &dyn Fn(&Path) -> bool, out: &mut Vec<PathBuf>, depth: usize) {
        if depth > 12 {
            return;
        }
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for e in entries.flatten() {
            let p = e.path();
            match e.file_type() {
                Ok(t) if t.is_dir() => walk(&p, pred, out, depth + 1),
                Ok(t) if t.is_file() && pred(&p) => out.push(p),
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    walk(root, pred, &mut out, 0);
    out
}

/// Fetch the archives that the loaded models need but no fetched item provides,
/// and add them as texture roots. Returns how many were added.
///
/// Two kinds: shared textures a material names (`shared::SOURCES`), and the masks
/// of any face layer a skin texture gets (`face::LAYERS`, the male eyebrows).
///
/// A failed download is not fatal to the build: the texture is then reported as
/// missing like any other, and the avatar still exports.
fn add_shared_textures(
    models: &[mdl::Mdl],
    roots: &mut Vec<PathBuf>,
    base: &str,
    work: &Path,
) -> Result<usize, String> {
    let index = textures::Index::new(roots.clone());
    let mut missing = std::collections::BTreeSet::<String>::new();
    let mut archives: Vec<&'static str> = Vec::new();
    for m in models {
        for mat in &m.materials {
            for t in &mat.textures {
                if index.path_for(&t.filename).is_none() {
                    missing.insert(t.filename.clone());
                }
                if let Some(layer) = pshome_format::face::layer_for(&t.filename) {
                    if index.path_for(layer.agf).is_none() && !archives.contains(&layer.archive) {
                        archives.push(layer.archive);
                    }
                }
            }
        }
    }
    for src in pshome_format::shared::sources_for(missing.iter().map(String::as_str)) {
        if !archives.contains(&src.archive) {
            archives.push(src.archive);
        }
    }

    let mut added = 0;
    for archive in archives {
        let dir = work.join("_shared").join(archive);
        let cached = std::fs::read_dir(&dir).map(|mut d| d.next().is_some()).unwrap_or(false);
        if cached {
            println!("  shared    {archive} (cached)");
        } else {
            let rel = format!(
                "OBJECTS-MAPPED/ARCHIVE/{}/{}.zip",
                archive.chars().next().unwrap_or('0'),
                archive
            );
            let bytes = depot::fetch(base, &rel)?;
            std::fs::create_dir_all(&dir).map_err(|e| format!("mkdir {}: {e}", dir.display()))?;
            depot::extract_all(&bytes, &dir)?;
            println!("  shared    {archive} ({} bytes)", bytes.len());
        }
        roots.push(dir);
        added += 1;
    }
    Ok(added)
}

/// Find a `.SKN` under any of `roots` whose header id equals `want`.
fn find_skeleton(roots: &[PathBuf], want: u32) -> Option<(Vec<u8>, PathBuf)> {
    let is_skn = |p: &Path| {
        p.extension()
            .and_then(|e| e.to_str())
            .map(|e| e.eq_ignore_ascii_case("skn"))
            .unwrap_or(false)
    };
    for r in roots {
        for p in find_files(r, &is_skn) {
            let Ok(b) = std::fs::read(&p) else { continue };
            if skn::header_id(&b).ok() == Some(want) {
                return Some((b, p));
            }
        }
    }
    None
}

/// Resolve `name` (with or without a variant code) against the depot, unpack it,
/// and return the unpacked directory plus the archive name that was used.
///
/// `explicit` is a manifest-supplied path and wins over guessing, because the
/// depot's variant codes are not derivable (`T034` exists where `T031` does not).
fn fetch_item(
    base: &str,
    name: &str,
    dir: &Path,
    explicit: Option<&str>,
) -> Result<(String, usize, Vec<depot::Entry>), String> {
    let candidates: Vec<String> = if let Some(rel) = explicit {
        vec![rel.to_string()]
    } else if name.contains('_') {
        vec![format!(
            "OBJECTS-MAPPED/ARCHIVE/{}/{name}.zip",
            name.chars().next().unwrap_or('0')
        )]
    } else {
        ["T031", "T032", "T033", "T034", "T000"]
            .iter()
            .map(|c| format!("{name}_{c}"))
            .collect()
    };
    let mut last_err = String::new();
    for cand in &candidates {
        let rel = if cand.contains('/') {
            cand.clone()
        } else {
            format!(
                "OBJECTS-MAPPED/ARCHIVE/{}/{}.zip",
                cand.chars().next().unwrap_or('0'),
                cand
            )
        };
        let bytes = match depot::fetch(base, &rel) {
            Ok(b) => b,
            Err(e) => {
                last_err = e;
                continue;
            }
        };
        std::fs::create_dir_all(dir).map_err(|e| format!("mkdir {}: {e}", dir.display()))?;
        let entries = depot::extract_all(&bytes, dir)?;
        let label = cand.rsplit('/').next().unwrap_or(cand).to_string();
        return Ok((label, bytes.len(), entries));
    }
    Err(last_err)
}

/// Serve the outfit picker and a build endpoint on localhost.
///
/// A local server rather than WASM: the exporter is the same compiled code the
/// CLI exercises, and a second implementation in the browser is exactly the
/// shared-bug risk the exporter is meant to avoid.
fn serve(args: &[String]) -> ExitCode {
    use std::io::{Read, Write};
    use std::net::TcpListener;

    let mut manifest: Option<PathBuf> = None;
    let mut skn: Option<PathBuf> = None;
    let mut game_dir: Option<PathBuf> = None;
    let mut head_skn: Option<PathBuf> = None;
    let mut gender = Gender::Female;
    let mut gender_set = false;
    let mut port: u16 = 8080;
    let mut out_root = PathBuf::from("out");
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--manifest" => manifest = it.next().map(PathBuf::from),
            "--game-dir" => match it.next() {
                Some(path) => game_dir = Some(PathBuf::from(path)),
                None => {
                    eprintln!("--game-dir expects the USRDIR path");
                    return ExitCode::from(2);
                }
            },
            "--skn" => skn = it.next().map(PathBuf::from),
            "--head-skn" => head_skn = it.next().map(PathBuf::from),
            "--gender" => match it.next().map(|s| s.to_ascii_lowercase()).as_deref() {
                Some("male") | Some("m") => {
                    gender = Gender::Male;
                    gender_set = true;
                }
                Some("female") | Some("f") => {
                    gender = Gender::Female;
                    gender_set = true;
                }
                other => {
                    eprintln!("--gender expects male|female, got {other:?}");
                    return ExitCode::from(2);
                }
            },
            "--port" => match it.next().and_then(|p| p.parse().ok()) {
                Some(p) => port = p,
                None => {
                    eprintln!("--port expects a number");
                    return ExitCode::from(2);
                }
            },
            "--out" => out_root = it.next().map(PathBuf::from).unwrap_or(out_root),
            "-h" | "--help" => usage(),
            s if s.starts_with('-') => {
                eprintln!("unknown flag {s}");
                return ExitCode::from(2);
            }
            _ => {}
        }
    }
    let Some(manifest) = manifest else {
        eprintln!(
            "usage: pshome-cli serve --manifest manifest.json [--gender male|female] \
             [--skn body.skn] [--port 8080] [--game-dir USRDIR]"
        );
        return ExitCode::from(2);
    };
    let manifest_bytes = match std::fs::read(&manifest) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("cannot read {}: {e}", manifest.display());
            return ExitCode::FAILURE;
        }
    };

    // A skeleton file, when given, decides the gender; otherwise --gender does.
    if !gender_set {
        if let Some(r) = skn
            .as_ref()
            .and_then(|p| std::fs::read(p).ok())
            .and_then(|b| skn::header_id(&b).ok())
            .and_then(Rig::for_avatar_id)
        {
            gender = r.gender;
        }
    }

    // The catalogue marks each item with one of two rig uuids. Verified against
    // depot models: every `Male01_*` item carries …-00000010-00000000 and every
    // `Female01_*` item …-00000010-00000001.
    let gender_rig: Option<String> = Some(
        match gender {
            Gender::Female => "00000000-00000000-00000010-00000001",
            Gender::Male => "00000000-00000000-00000010-00000000",
        }
        .to_string(),
    );
    let presets = if let Some(dir) = &game_dir {
        let archive = match pshome_format::bar::Bar::open(dir.join("COREDATA.BAR")) {
            Ok(archive) => archive,
            Err(e) => {
                eprintln!("error: {e}");
                return ExitCode::FAILURE;
            }
        };
        let mut presets = Vec::new();
        for number in 1..=42 {
            let preset = match pshome_format::avatar::load_preset(&archive, number) {
                Ok(preset) => preset,
                Err(e) => {
                    eprintln!("error: preset {number}: {e}");
                    return ExitCode::FAILURE;
                }
            };
            if preset.gender == Some(gender) {
                // Control 9 is BodyFatness: the same quantity as --body-width, so
                // the picker can drive the verified morph path from a preset.
                let body_width = preset.controls[9].map(|v| (v / 100.0).clamp(-1.0, 1.0));
                // Control 10 is BodyHeight, the vertical axis of the same grid.
                let body_height = preset.controls[10].map(|v| (v / 100.0).clamp(-1.0, 1.0));
                // Control 0 is SkinTone, but its values run the opposite way to
                // `--skin`: measured against the preset portraits, 2 is the
                // darkest tone and 11 the lightest, while skin.rs index 0 is the
                // original white maps. Invert so the picker selects the same
                // tone the preset actually shows.
                let skin = preset.controls[0].map(|v| {
                    let c = v.round() as i32;
                    (pshome_format::skin::TONES as i32 - 1 - c).clamp(0, pshome_format::skin::TONES as i32 - 1)
                        as usize
                });
                // Control 65 is the eyebrow style, an index into that body's own
                // style list (the male and female menus differ, so it is resolved
                // per body rather than named here).
                let brow_style = preset.controls[65].map(|v| {
                    let list = pshome_format::face::brow_styles_for(gender == Gender::Male);
                    let i = (v.max(0.0) as usize).min(list.len().saturating_sub(1));
                    list[i]
                });
                presets.push(serde_json::json!({
                    "number": number,
                    "clothing": preset.clothing,
                    "body_width": body_width,
                    "body_height": body_height,
                    "skin": skin,
                    "brow_style": brow_style,
                    // Presets are stored on the menu's -100..100 scale, and the
                    // expression set takes -1..1: every formula's own constant is
                    // authored for unit input (head width is `1 + v/35`, so v=1 is
                    // +3%). Dividing by 100 restores units.
                    "face_controls": creator_controls::CONTROLS.iter().filter_map(|(id, _, _, _)| {
                        preset.controls[*id].map(|v| (*id, v / 100.0))
                    }).collect::<Vec<_>>(),
                }));
            }
        }
        presets
    } else {
        Vec::new()
    };
    let config_for = |gender: Gender| -> serde_json::Value { serde_json::json!({
        "rig": match gender {
            Gender::Female => "00000000-00000000-00000010-00000001",
            Gender::Male => "00000000-00000000-00000010-00000000",
        },
        "gender": match gender {
            Gender::Female => "female",
            Gender::Male => "male",
        },
        // The head, bare hands/feet and starting clothes, in slot order, so the
        // picker opens on a complete avatar instead of an empty stage.
        "defaults": catalogue::defaults_for(gender).all(),
        "preset_clothing": presets,
        "creator_face_controls": creator_controls::CONTROLS.iter().map(|(id, name, male, female)| {
            serde_json::json!({
                "id": id,
                "name": name,
                "args": if gender == Gender::Male { *male } else { *female },
            })
        }).collect::<Vec<_>>(),
        // Makeup layers this build can paint, and whether their masks are
        // reachable (they live in COREDATA.BAR, so --game-dir is required).
        "makeup": pshome_format::face::MAKEUP
            .iter()
            .map(|m| serde_json::json!({ "name": m.name }))
            .collect::<Vec<_>>(),
        "game_dir": game_dir.as_ref().map(|d| d.display().to_string()),
        // Skin tone swatches for this body, as sRGB. Index 0 is the original maps;
        // `skin_anchors` are the tones that are Home's own baked ones.
        "skin_tones": (0..pshome_format::skin::TONES)
            .map(|i| pshome_format::skin::tone_colour(gender == Gender::Male, i).map(|c| c.round() as u8))
            .collect::<Vec<_>>(),
        "skin_anchors": pshome_format::skin::ANCHOR_INDEX,
        // Eyebrow swatches (the character creator's own 15) and iris presets, each
        // as the sRGB to show. `brow_default` names the swatch the avatar starts on.
        "brow_palette": pshome_format::face::BROW_PALETTE
            .iter()
            .enumerate()
            .map(|(i, p)| serde_json::json!({
                "name": p.0,
                "rgb": pshome_format::face::brow_swatch(i).map(|c| (c * 255.0).round() as u8),
            }))
            .collect::<Vec<_>>(),
        "brow_default": "browndark",
        // The eyebrow styles this body has, in menu order, and the default.
        "brow_styles": pshome_format::face::brow_styles_for(gender == Gender::Male),
        "brow_style_default": "normal",
        // Hair uses the same 15 swatches as the brows - the creator's
        // HairStyleColour menu lists the identical SW_Hair_* set in the same
        // order - so one list serves both.
        "hair_palette": pshome_format::face::BROW_PALETTE
            .iter()
            .enumerate()
            .map(|(i, p)| serde_json::json!({
                "name": p.0,
                "rgb": pshome_format::face::hair_swatch(i).map(|c| (c * 255.0).round() as u8),
            }))
            .collect::<Vec<_>>(),
        "hair_default": "browndark",
        "eye_presets": pshome_format::eyes::PRESETS
            .iter()
            .map(|p| serde_json::json!({ "name": p.0, "rgb": pshome_format::eyes::swatch(p) }))
            .collect::<Vec<_>>(),
        "eye_default": "browndark",
        // Every slider the evaluator responds to, grouped by menu. Enumerated
        // from the evaluator rather than from morph output: the eye menu drives
        // bones only, and a morph-only list left it out entirely.
        "face_groups": pshome_format::face::shape_groups(if gender == Gender::Male {
            pshome_format::face_eval::Sex::Male
        } else {
            pshome_format::face_eval::Sex::Female
        })
        .into_iter()
        .map(|(name, args)| {
            serde_json::json!({
                "name": name,
                "sliders": args
                    .into_iter()
                    .map(|(arg, label)| serde_json::json!({ "arg": arg, "label": label }))
                    .collect::<Vec<_>>(),
            })
        })
        .collect::<Vec<_>>(),
    }) };
    // Both bodies, so the picker can switch without restarting the server.
    let config_json = serde_json::json!({
        "female": config_for(Gender::Female),
        "male": config_for(Gender::Male),
    })
    .to_string()
    .into_bytes();

    let listener = match TcpListener::bind(("127.0.0.1", port)) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("cannot bind 127.0.0.1:{port}: {e}");
            return ExitCode::FAILURE;
        }
    };
    println!(
        "serving   http://127.0.0.1:{port}/  ({} manifest bytes)",
        manifest_bytes.len()
    );

    for stream in listener.incoming() {
        let Ok(mut stream) = stream else { continue };
        let mut buf = Vec::with_capacity(8192);
        let mut chunk = [0u8; 8192];
        // Read headers.
        let header_end = loop {
            match stream.read(&mut chunk) {
                Ok(0) => break None,
                Ok(n) => {
                    buf.extend_from_slice(&chunk[..n]);
                    if let Some(p) = find_subslice(&buf, b"\r\n\r\n") {
                        break Some(p + 4);
                    }
                    if buf.len() > 1 << 20 {
                        break None;
                    }
                }
                Err(_) => break None,
            }
        };
        let Some(header_end) = header_end else { continue };
        let head = String::from_utf8_lossy(&buf[..header_end]).to_string();
        let mut lines = head.lines();
        let Some(request_line) = lines.next() else { continue };
        let mut parts = request_line.split_whitespace();
        let (Some(method), Some(path)) = (parts.next(), parts.next()) else {
            continue;
        };
        let path = path.split('?').next().unwrap_or(path);

        let content_length: usize = lines
            .filter_map(|l| l.strip_prefix("Content-Length:").or_else(|| l.strip_prefix("content-length:")))
            .filter_map(|v| v.trim().parse().ok())
            .next()
            .unwrap_or(0);
        let mut body = buf[header_end..].to_vec();
        while body.len() < content_length {
            match stream.read(&mut chunk) {
                Ok(0) => break,
                Ok(n) => body.extend_from_slice(&chunk[..n]),
                Err(_) => break,
            }
        }

        let (status, ctype, payload): (u16, &str, Vec<u8>) = match (method, path) {
            ("GET", "/") => (200, "text/html; charset=utf-8", INDEX_HTML.as_bytes().to_vec()),
            ("GET", "/manifest.json") => (200, "application/json", manifest_bytes.clone()),
            ("GET", "/config") => (200, "application/json", config_json.clone()),
            ("POST", "/build") => match serde_json::from_slice::<serde_json::Value>(&body) {
                Err(e) => (
                    400,
                    "application/json",
                    json_error(&format!("bad json: {e}")),
                ),
                Ok(req) => match serve_build(
                    &req,
                    skn.as_ref(),
                    head_skn.as_ref(),
                    manifest.as_path(),
                    &out_root,
                    game_dir.as_ref(),
                ) {
                    Ok(url) => (
                        200,
                        "application/json",
                        format!("{{\"url\":\"{url}\"}}").into_bytes(),
                    ),
                    Err(e) => (500, "application/json", json_error(&e)),
                },
            },
            ("GET", p) if p.starts_with("/out/") => match safe_out_path(&out_root, &p[5..]) {
                Err(()) => (403, "text/plain", b"forbidden".to_vec()),
                Ok(file) => match std::fs::read(&file) {
                    // Everything here used to be labelled glTF, so a page under
                    // /out/ was served as binary and the browser refused it.
                    Ok(bytes) => (200, content_type(&file), bytes),
                    Err(_) => (404, "text/plain", b"not found".to_vec()),
                },
            },
            _ => (404, "text/plain", b"not found".to_vec()),
        };

        let head = format!(
            "HTTP/1.1 {status} {}\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
            reason(status),
            payload.len()
        );
        let _ = stream.write_all(head.as_bytes());
        let _ = stream.write_all(&payload);
        let _ = stream.flush();
    }
    ExitCode::SUCCESS
}

fn find_subslice(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        _ => "Internal Server Error",
    }
}

fn json_error(msg: &str) -> Vec<u8> {
    serde_json::json!({ "error": msg }).to_string().into_bytes()
}

/// Content type by extension. Anything unrecognised is glTF, the format this
/// mostly serves.
fn content_type(path: &Path) -> &'static str {
    match path.extension().and_then(|e| e.to_str()) {
        Some("html") => "text/html; charset=utf-8",
        Some("js") => "text/javascript; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("json") => "application/json",
        Some("png") => "image/png",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("webp") => "image/webp",
        Some("glb") => "model/gltf-binary",
        Some("vrm") => "model/gltf-binary",
        _ => "application/octet-stream",
    }
}

fn safe_out_path(root: &Path, rel: &str) -> Result<PathBuf, ()> {
    let decoded = rel.replace("%20", " ");
    let mut out = root.to_path_buf();
    for part in decoded.split('/') {
        match part {
            "" | "." => continue,
            ".." => return Err(()),
            p if p.contains(':') || p.contains('\\') => return Err(()),
            p => out.push(p),
        }
    }
    Ok(out)
}

/// Run one build for the web UI by reusing the CLI's own argument path, so the
/// browser cannot drift from the validated pipeline.
fn serve_build(
    req: &serde_json::Value,
    skn: Option<&PathBuf>,
    head_skn: Option<&PathBuf>,
    manifest: &Path,
    out_root: &Path,
    game_dir: Option<&PathBuf>,
) -> Result<String, String> {
    let items = req
        .get("items")
        .and_then(|v| v.as_array())
        .ok_or("body needs an items array")?;
    if items.is_empty() {
        return Err("no items selected".into());
    }
    let names: Vec<String> = items
        .iter()
        .filter_map(|v| v.as_str().map(str::to_string))
        .collect();
    if names.is_empty() {
        return Err("items must be uuid strings".into());
    }
    let name = req
        .get("name")
        .and_then(|v| v.as_str())
        .unwrap_or("PS Home Avatar");
    let slug: String = name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '-' })
        .collect::<String>()
        .trim_matches('-')
        .to_string();
    let slug = if slug.is_empty() { "avatar".to_string() } else { slug };
    let dst = out_root.join("depot").join("serve").join(format!("{slug}.vrm"));
    if let Some(p) = dst.parent() {
        std::fs::create_dir_all(p).map_err(|e| format!("mkdir: {e}"))?;
    }

    let mut argv: Vec<String> = names.clone();
    argv.push("--manifest".into());
    argv.push(manifest.display().to_string());
    argv.push("--name".into());
    argv.push(name.to_string());
    argv.push("-o".into());
    argv.push(dst.display().to_string());
    // The body to build. A request-level gender wins over the server's startup
    // skeleton, which is what lets the picker switch bodies; without either, the
    // build falls back to the skeleton shipped with the item.
    if let Some(g) = req.get("gender").and_then(|v| v.as_str()) {
        match g {
            "male" | "female" => {
                argv.push("--gender".into());
                argv.push(g.to_string());
            }
            other => return Err(format!("unknown gender {other:?}; use male or female")),
        }
    } else {
        if let Some(s) = skn {
            argv.push("--skn".into());
            argv.push(s.display().to_string());
        }
        if let Some(s) = head_skn {
            argv.push("--head-skn".into());
            argv.push(s.display().to_string());
        }
    }
    // T-pose pivot: "upperarm" folds the deltoid but keeps the arm height
    // correct; "shoulder" leaves the mesh clean but lifts the arms. Let the
    // caller choose per build.
    let pivot = req.get("pivot").and_then(|v| v.as_str()).unwrap_or("upperarm");
    match pivot {
        "upperarm" | "shoulder" => {
            argv.push("--tpose-pivot".into());
            argv.push(pivot.to_string());
        }
        other => return Err(format!("unknown pivot {other:?}; use upperarm or shoulder")),
    }
    // Skin tone index, 0 = the original (white) maps.
    if let Some(v) = req.get("skin") {
        let n = v
            .as_u64()
            .and_then(|n| usize::try_from(n).ok())
            .filter(|n| *n < pshome_format::skin::TONES)
            .ok_or_else(|| format!("skin must be 0..{}", pshome_format::skin::TONES - 1))?;
        argv.push("--skin".into());
        argv.push(n.to_string());
    }
    // Brow and eye colour: a swatch name or #rrggbb, validated by the build's own
    // flag parser. Each goes in as one argv element, so it cannot become a flag.
    for (key, flag) in [
        ("brow", "--brow"),
        ("hair", "--hair"),
        ("brow_style", "--brow-style"),
        ("eyes", "--eyes"),
    ] {
        if let Some(v) = req.get(key).filter(|v| !v.is_null()) {
            let s = v.as_str().ok_or_else(|| format!("{key} must be a string"))?;
            argv.push(flag.into());
            argv.push(s.to_string());
        }
    }
    // Body width, a percentage from -100 (thin) to 100 (fat); the build's parser
    // enforces the range.
    if let Some(v) = req.get("body_width").filter(|v| !v.is_null()) {
        let n = v.as_f64().ok_or("body_width must be a number")?;
        argv.push("--body-width".into());
        argv.push(n.to_string());
    }
    // Body height, the same percentage convention; a skeleton scale rather than a
    // morph (the body carries no height target).
    if let Some(v) = req.get("body_height").filter(|v| !v.is_null()) {
        let n = v.as_f64().ok_or("body_height must be a number")?;
        argv.push("--body-height".into());
        argv.push(n.to_string());
    }
    // Facial controls, `[[control, value], ...]` in the game's -1..1 units. Each
    // pair goes in as one argv element so it cannot become a flag.
    if let Some(v) = req.get("face").filter(|v| !v.is_null()) {
        let pairs = v.as_array().ok_or("face must be an array of [control, value]")?;
        let mut parts: Vec<String> = Vec::new();
        for p in pairs {
            let a = p.as_array().ok_or("each face pair must be [control, value]")?;
            let k = a.first().and_then(|x| x.as_u64()).ok_or("face control must be a number")?;
            let val = a.get(1).and_then(|x| x.as_f64()).ok_or("face value must be a number")?;
            parts.push(format!("{k}={val}"));
        }
        if !parts.is_empty() {
            argv.push("--face".into());
            argv.push(parts.join(","));
        }
    }
    // Makeup layers with strength, `[[name, 0..1], ...]`.
    if let Some(v) = req.get("makeup").filter(|v| !v.is_null()) {
        let items = v.as_array().ok_or("makeup must be an array of [layer, strength]")?;
        let mut parts: Vec<String> = Vec::new();
        for p in items {
            let a = p.as_array().ok_or("each makeup entry must be [layer, strength]")?;
            let name = a.first().and_then(|x| x.as_str()).ok_or("makeup layer must be a string")?;
            let s = a.get(1).and_then(|x| x.as_f64()).ok_or("makeup strength must be a number")?;
            parts.push(format!("{name}={s}"));
        }
        if !parts.is_empty() {
            argv.push("--makeup".into());
            argv.push(parts.join(","));
        }
    }
    // Textures from the user's own install.
    if let Some(dir) = game_dir {
        argv.push("--game-dir".into());
        argv.push(dir.display().to_string());
    }
    println!("build     {} item(s) -> {}", names.len(), dst.display());
    // Run the build as a child of this binary: it keeps the validated CLI path
    // verbatim, and lets the real error reach the browser instead of a generic
    // failure string.
    let exe = std::env::current_exe().map_err(|e| format!("current_exe: {e}"))?;
    let out = std::process::Command::new(exe)
        .arg("build")
        .args(&argv)
        .output()
        .map_err(|e| format!("spawn build: {e}"))?;
    let stdout = String::from_utf8_lossy(&out.stdout);
    for line in stdout.lines() {
        println!("  {line}");
    }
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        let detail = stderr
            .lines()
            .rev()
            .find(|l| l.starts_with("error:") || l.starts_with("cannot"))
            .or_else(|| stderr.lines().last())
            .unwrap_or("build failed")
            .trim();
        return Err(detail.trim_start_matches("error: ").to_string());
    }
    Ok(format!("/out/depot/serve/{slug}.vrm"))
}

const INDEX_HTML: &str = include_str!("web/index.html");

/// Build a VRM from one or more depot items: fetch, unpack, resolve the models
/// and export. The skeleton still comes from the retail corpus, because item
/// archives ship meshes and textures but never a `.SKN`.
fn build_from_depot(args: &[String]) -> ExitCode {
    let mut names: Vec<String> = Vec::new();
    let mut skn_path: Option<PathBuf> = None;
    let mut out: Option<PathBuf> = None;
    let mut corpus: Option<PathBuf> = None;
    let mut name: Option<String> = None;
    let mut base = depot::DEFAULT_BASE.to_string();
    let mut head_skn_path: Option<PathBuf> = None;
    let mut manifest_path: Option<PathBuf> = None;
    let mut game_dir: Option<PathBuf> = None;
    let mut refresh = false;
    let mut do_tpose = true;
    let mut pivot = tpose::Pivot::UpperArm;
    let mut look = textures::Look::default();
    // Gender picks the embedded skeleton when no --skn is given, so the picker
    // can switch bodies without a second server.
    let mut gender: Option<Gender> = None;

    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--gender" => match it.next().map(|s| s.to_ascii_lowercase()).as_deref() {
                Some("male") | Some("m") => gender = Some(Gender::Male),
                Some("female") | Some("f") => gender = Some(Gender::Female),
                other => {
                    eprintln!("--gender expects male|female, got {other:?}");
                    return ExitCode::from(2);
                }
            },
            "--skn" => skn_path = it.next().map(PathBuf::from),
            "--head-skn" => head_skn_path = it.next().map(PathBuf::from),
            "--manifest" => manifest_path = it.next().map(PathBuf::from),
            "--game-dir" => game_dir = it.next().map(PathBuf::from),
            "--refresh" => refresh = true,
            "--base" => {
                if let Some(b) = it.next() {
                    base = b.clone();
                }
            }
            "--tpose-pivot" => match it.next().map(|s| s.to_ascii_lowercase()).as_deref() {
                Some("shoulder") => pivot = tpose::Pivot::Shoulder,
                Some("upperarm") | Some("arm") => pivot = tpose::Pivot::UpperArm,
                other => {
                    eprintln!("--tpose-pivot expects shoulder|upperarm, got {other:?}");
                    return ExitCode::from(2);
                }
            },
            "--skin" | "--brow" | "--hair" | "--brow-style" | "--eyes" | "--body-width" | "--body-height" | "--face" | "--makeup" => {
                if let Err(e) = look.take(a, it.next()) {
                    eprintln!("{e}");
                    return ExitCode::from(2);
                }
            }
            "--corpus" => corpus = it.next().map(PathBuf::from),
            "--name" => name = it.next().cloned(),
            "--no-tpose" => do_tpose = false,
            "-o" | "--out" => out = it.next().map(PathBuf::from),
            "-h" | "--help" => usage(),
            s if s.starts_with('-') => {
                eprintln!("unknown flag {s}");
                return ExitCode::from(2);
            }
            s => names.extend(s.split(',').filter(|x| !x.is_empty()).map(str::to_string)),
        }
    }
    let Some(out) = out else {
        eprintln!(
            "usage: pshome-cli build <uuid>[,<uuid>...] -o <out.vrm> \
             [--manifest manifest.json] [--skn <body.skn>] [--head-skn <head.skn>] \
             [--corpus DIR] [--base URL] [--name S] [--no-tpose] [--skin N]"
        );
        return ExitCode::from(2);
    };
    if names.is_empty() {
        eprintln!("error: no item uuids given");
        return ExitCode::from(2);
    }

    let index = match &manifest_path {
        Some(p) => match std::fs::read_to_string(p) {
            Ok(t) => match depot::zip_index_from_manifest(&t) {
                Ok(i) => {
                    println!("manifest  {} items with archives", i.len());
                    Some(i)
                }
                Err(e) => {
                    eprintln!("error: {}: {e}", p.display());
                    return ExitCode::FAILURE;
                }
            },
            Err(e) => {
                eprintln!("cannot read {}: {e}", p.display());
                return ExitCode::FAILURE;
            }
        },
        None => None,
    };

    let work = PathBuf::from("out/depot/build");
    let mut models = Vec::new();
    let mut roots: Vec<PathBuf> = Vec::new();
    for n in &names {
        let dir = work.join(n);
        println!("item      {n}");
        // A previous build's extraction is reusable; only the download is skipped.
        let cached = if refresh {
            None
        } else {
            depot::find_object_dir(&dir)
        };
        let (obj, label) = match cached {
            Some(obj) => {
                println!("  cached    {}", obj.display());
                (obj, "cache".to_string())
            }
            None => {
                let explicit = index.as_ref().and_then(|i| i.get(n)).map(String::as_str);
                let (picked, nbytes, entries) = match fetch_item(&base, n, &dir, explicit) {
                    Ok(v) => v,
                    Err(e) => {
                        eprintln!("error: {e}");
                        return ExitCode::FAILURE;
                    }
                };
                println!("  {picked}  {nbytes} bytes, {} files", entries.len());
                match depot::find_object_dir(&dir) {
                    Some(d) => (d, picked),
                    None => {
                        eprintln!("error: {picked}: no OBJECT.XML in archive");
                        return ExitCode::FAILURE;
                    }
                }
            }
        };
        // Load exactly the models the object declares. Globbing the archive is
        // wrong: bundles ship many unrelated models under one directory.
        let picked_models = match declared_models(&obj) {
            Ok(v) => v,
            Err(e) => {
                eprintln!("error: {label}: {e}");
                return ExitCode::FAILURE;
            }
        };
        for p in &picked_models {
            let bytes = match std::fs::read(p) {
                Ok(b) => b,
                Err(e) => {
                    eprintln!("cannot read {}: {e}", p.display());
                    return ExitCode::FAILURE;
                }
            };
            match mdl::parse(&bytes) {
                Ok(mut m) => {
                    let from_xml = apply_object_textures(&obj, p, &mut m);
                    println!(
                        "  model   {} ({} verts{})",
                        p.file_name().and_then(|s| s.to_str()).unwrap_or("?"),
                        m.elements.iter().map(|e| e.num_vertices as u64).sum::<u64>(),
                        if from_xml > 0 {
                            format!(", {from_xml} texture(s) from OBJECT.XML")
                        } else {
                            String::new()
                        }
                    );
                    models.push(m);
                }
                Err(e) => {
                    eprintln!("error: {}: {e}", p.display());
                    return ExitCode::FAILURE;
                }
            }
        }
        roots.push(obj);
    }
    if let Some(c) = &corpus {
        roots.push(c.clone());
    }
    // Skeletons come from the items (or the corpus) only: the shared archives
    // below are fetched for their textures and happen to bundle skeletons too.
    let skeleton_roots = roots.clone();
    if corpus.is_none() {
        // Models name shared skin/eye textures that live on the game disc, not in
        // any item archive, and the face layers need their masks. Fetch the depot
        // objects that bundle them.
        if let Err(e) = add_shared_textures(&models, &mut roots, &base, &work) {
            eprintln!("warning: shared textures unavailable: {e}");
        }
    }

    // Resolution order: an explicit file, then a skeleton shipped inside the
    // item archive (bodysuit bundles carry one per variant), then the copy
    // compiled into the binary.
    let body_id = models
        .iter()
        .map(|m| m.skeleton_id)
        .find(|id| pshome_format::rig::BODY_IDS.contains(id));
    let (skn_bytes, skn_label) = match (&skn_path, gender) {
        // An explicit skeleton always wins; otherwise the requested gender's
        // embedded skeleton, so one server can build either body.
        (None, Some(g)) => {
            let b = pshome_format::builtin::body(g).to_vec();
            let label = format!("built-in {g:?} body");
            (b, label)
        }
        (Some(p), _) => match std::fs::read(p) {
            Ok(b) => (b, p.display().to_string()),
            Err(e) => {
                eprintln!("cannot read {}: {e}", p.display());
                return ExitCode::FAILURE;
            }
        },
        (None, None) => {
            let Some(want) = body_id else {
                eprintln!("error: no body model among the given items");
                return ExitCode::FAILURE;
            };
            match find_skeleton(&skeleton_roots, want) {
                Some((b, p)) => {
                    println!("skeleton  {} (shipped with the item)", p.display());
                    (b, p.display().to_string())
                }
                None => match builtin::by_id(want) {
                    Some(b) if b.body => {
                        println!("skeleton  0x{want:08X} (built in)");
                        (b.bytes.to_vec(), format!("built-in 0x{want:08X}"))
                    }
                    _ => {
                        eprintln!(
                            "error: no skeleton 0x{want:08X} in the given items and none built in; pass --skn"
                        );
                        return ExitCode::FAILURE;
                    }
                },
            }
        }
    };
    let rig: &'static Rig = match skn::header_id(&skn_bytes).ok().and_then(Rig::for_avatar_id) {
        Some(r) => r,
        None => {
            eprintln!("error: {skn_label} is not a standard avatar skeleton");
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

    let head_id = models
        .iter()
        .map(|m| m.skeleton_id)
        .find(|id| pshome_format::rig::HEAD_IDS.contains(id));
    let head_skn = match &head_skn_path {
        Some(p) => match std::fs::read(p) {
            Ok(b) => Some((b, p.display().to_string())),
            Err(e) => {
                eprintln!("cannot read {}: {e}", p.display());
                return ExitCode::FAILURE;
            }
        },
        None if gender.is_some() => {
            let g = gender.unwrap();
            Some((pshome_format::builtin::head(g).to_vec(), format!("built-in {g:?} head")))
        }
        None => head_id.and_then(|id| {
            find_skeleton(&skeleton_roots, id)
                .map(|(b, p)| (b, format!("{} (shipped with the item)", p.display())))
                .or_else(|| {
                    builtin::by_id(id).map(|b| (b.bytes.to_vec(), format!("built-in 0x{id:08X}")))
                })
        }),
    };
    if let Some((_, label)) = &head_skn {
        if head_id.is_some() && head_skn_path.is_none() {
            println!("head skel {label}");
        }
    }

    assemble_and_export(
        models,
        sk,
        rig,
        head_skn,
        out,
        roots,
        corpus,
        name,
        do_tpose,
        pivot,
        look,
        game_dir,
    )
}

/// Pull the text of the first `<tag>` element in an XML document. Attributes on
/// the opening tag (`<template type="string">`) are tolerated.
fn first_element(xml: &str, tag: &str) -> Option<String> {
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

/// Collect every `file="…"` resource path from a `RESOURCES.XML`.
fn resource_files(xml: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = xml;
    while let Some(i) = rest.find("file=\"") {
        let start = i + 6;
        let Some(end) = rest[start..].find('"') else {
            break;
        };
        out.push(rest[start..start + end].to_string());
        rest = &rest[start + end..];
    }
    out
}

/// Resolve a resource path against an unpacked object directory, falling back to
/// a case-insensitive match because dumps disagree on casing.
fn resolve_resource(obj: &Path, rel: &str) -> Option<PathBuf> {
    let norm = rel.replace('\\', "/");
    let direct = obj.join(&norm);
    if direct.is_file() {
        return Some(direct);
    }
    let want = norm.to_ascii_lowercase();
    find_files(obj, &|c| {
        c.strip_prefix(obj)
            .map(|r| r.to_string_lossy().replace('\\', "/").to_ascii_lowercase() == want)
            .unwrap_or(false)
    })
    .into_iter()
    .next()
}

/// Replace a model's default texture names with the ones its item's `OBJECT.XML`
/// declares (see `object`), returning how many changed. An item whose XML cannot be
/// read or parsed keeps the MDL's names, which is what every build did before.
fn apply_object_textures(obj: &Path, mdl_path: &Path, m: &mut mdl::Mdl) -> usize {
    let read = |n: &str| std::fs::read_to_string(obj.join(n)).ok();
    let (Some(obj_xml), Some(res_xml)) = (read("OBJECT.XML"), read("RESOURCES.XML")) else {
        return 0;
    };
    let (declared, res) = match (object::models(&obj_xml), object::resources(&res_xml)) {
        (Ok(d), Ok(r)) => (d, r),
        (Err(e), _) | (_, Err(e)) => {
            eprintln!("warning: {}: {e}", obj.display());
            return 0;
        }
    };
    let stem = |p: &str| p.rsplit(['/', '\\']).next().unwrap_or(p).to_ascii_lowercase();
    let this = stem(&mdl_path.to_string_lossy());
    // The declaration whose LOD1 resource is this file, or the only one there is.
    let pick = declared
        .iter()
        .find(|d| d.lod1.as_ref().and_then(|l| res.get(l)).map(|f| stem(f) == this).unwrap_or(false))
        .or(if declared.len() == 1 { declared.first() } else { None });
    pick.map(|d| object::apply_textures(m, d, &res)).unwrap_or(0)
}

/// Models declared by an item's `OBJECT.XML`, not merely every `.MDL` in the
/// archive. Bundles (mini-games, themed sets) ship many unrelated models under
/// one object directory, so globbing picks up the wrong skeleton.
fn declared_models(obj: &Path) -> Result<Vec<PathBuf>, String> {
    let obj_xml = std::fs::read_to_string(obj.join("OBJECT.XML"))
        .map_err(|e| format!("read OBJECT.XML: {e}"))?;
    let res_xml = std::fs::read_to_string(obj.join("RESOURCES.XML")).unwrap_or_default();

    if !obj_xml.contains("<clothing>") {
        let template = first_element(&obj_xml, "template").unwrap_or_else(|| "?".into());
        return Err(format!(
            "not a clothing object (template {template:?}); pass a clothing item uuid"
        ));
    }

    let files = resource_files(&res_xml);
    let is_mdl = |f: &String| f.to_ascii_lowercase().ends_with(".mdl");
    let mdls: Vec<&String> = files.iter().filter(|f| is_mdl(f)).collect();

    // `<lod1>Male01_Torso_tshirt.lod1</lod1>` corresponds to
    // `.../Male01_Torso_tshirt_lod1.mdl`: dots in the declared name become
    // underscores in the file stem.
    let lod1 = first_element(&obj_xml, "lod1").map(|v| v.to_ascii_lowercase().replace('.', "_"));

    let mut picked: Vec<PathBuf> = Vec::new();
    if let Some(want) = &lod1 {
        for f in &mdls {
            let name = f.rsplit('/').next().unwrap_or(f).to_ascii_lowercase();
            let stem = name.strip_suffix(".mdl").unwrap_or(&name).replace('.', "_");
            if stem == *want {
                if let Some(p) = resolve_resource(obj, f) {
                    picked.push(p);
                }
            }
        }
    }
    if picked.is_empty() {
        // No usable declaration: fall back to LOD1 models, then anything.
        let lod1_files: Vec<&String> = mdls
            .iter()
            .copied()
            .filter(|f| f.to_ascii_lowercase().contains("lod1"))
            .collect();
        let chosen = if lod1_files.is_empty() { &mdls } else { &lod1_files };
        for f in chosen {
            if let Some(p) = resolve_resource(obj, f) {
                picked.push(p);
            }
        }
    }
    if picked.is_empty() {
        return Err("no model listed in RESOURCES.XML".to_string());
    }
    picked.sort();
    picked.dedup();
    Ok(picked)
}

/// Print which vertices a bone influences, where they sit and what else moves
/// them. Used to decide whether a shoulder band is sleeve or chest.
fn dump_bone_weights(m: &mdl::Mdl, name: &str) -> Result<(), ()> {
    if name == "*" {
        // Histogram of joint indices actually referenced, per element.
        let rig = Rig::for_avatar_id(m.skeleton_id).ok_or(())?;
        for (ei, e) in m.elements.iter().enumerate() {
            let (Some(ji), Some(wi)) = (
                e.stream(mdl::attr::BLEND_INDICES),
                e.stream(mdl::attr::BLEND_WEIGHTS),
            ) else { continue };
            let wc = wi.components_per_vertex();
            let mut hist = std::collections::BTreeMap::<usize, u32>::new();
            for v in 0..e.num_vertices as usize {
                for k in 0..wc.min(4) {
                    let i = v * 4 + k;
                    let w = v * wc + k;
                    if i >= ji.data.len() || w >= wi.data.len() {
                        continue;
                    }
                    if wi.data[w] <= 0.0 {
                        continue;
                    }
                    let j = ji.data[i] as usize;
                    *hist.entry(j).or_default() += 1;
                }
            }
            let parts: Vec<String> = hist
                .iter()
                .map(|(j, n)| format!("{}={}", rig.name(*j), n))
                .collect();
            println!("el{ei} {} joints: {}", e.num_vertices, parts.join(" "));
        }
        return Ok(());
    }
    let Some(rig) = Rig::for_avatar_id(m.skeleton_id) else {
        eprintln!("unknown skeleton 0x{:08X}", m.skeleton_id);
        return Err(());
    };
    let Some(target) = rig.index_of(name) else {
        eprintln!("no bone {name:?} in this rig");
        return Err(());
    };
    let mut count = 0usize;
    let mut wsum = 0f64;
    let mut lo = [f32::MAX; 3];
    let mut hi = [f32::MIN; 3];
    let mut co: std::collections::BTreeMap<String, f64> = Default::default();
    for e in &m.elements {
        let (Some(pos), Some(ji), Some(wi)) = (
            e.stream(mdl::attr::POSITION),
            e.stream(mdl::attr::BLEND_INDICES),
            e.stream(mdl::attr::BLEND_WEIGHTS),
        ) else {
            continue;
        };
        let wc = wi.components_per_vertex();
        for v in 0..e.num_vertices as usize {
            if v * 3 + 3 > pos.data.len() {
                break;
            }
            let mut hit = 0f32;
            let mut others: Vec<(usize, f32)> = Vec::new();
            for k in 0..wc.min(4) {
                let (ib, wb) = (v * 4 + k, v * wc + k);
                if ib >= ji.data.len() || wb >= wi.data.len() {
                    break;
                }
                let bone = ji.data[ib] as usize;
                let w = wi.data[wb];
                if w <= 1e-5 {
                    continue;
                }
                if bone == target {
                    hit = w;
                } else {
                    others.push((bone, w));
                }
            }
            if hit <= 1e-5 {
                continue;
            }
            count += 1;
            wsum += hit as f64;
            for d in 0..3 {
                let p = pos.data[v * 3 + d];
                lo[d] = lo[d].min(p);
                hi[d] = hi[d].max(p);
            }
            for (bone, w) in others {
                *co.entry(rig.name(bone).to_string()).or_insert(0.0) += w as f64;
            }
        }
    }
    if count == 0 {
        println!("weights   {name}: no influenced vertices");
        return Ok(());
    }
    println!("weights   {name} (index {target})");
    println!("  verts   {count}  weight sum {wsum:.2}");
    println!(
        "  x {:.3}..{:.3}   y {:.3}..{:.3}   z {:.3}..{:.3}",
        lo[0], hi[0], lo[1], hi[1], lo[2], hi[2]
    );
    let mut top: Vec<_> = co.into_iter().collect();
    top.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    let joiner: Vec<String> = top
        .iter()
        .take(6)
        .map(|(n, w)| format!("{n} {w:.1}"))
        .collect();
    println!("  with    {}", joiner.join(", "));
    Ok(())
}

/// Fetch one item archive from the depot, unpack it and report its contents.
fn depot_inspect(args: &[String]) -> ExitCode {
    let mut name: Option<String> = None;
    let mut out: Option<PathBuf> = None;
    let mut base = depot::DEFAULT_BASE.to_string();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "-o" | "--out" => out = it.next().map(PathBuf::from),
            "--base" => {
                if let Some(b) = it.next() {
                    base = b.clone();
                }
            }
            "-h" | "--help" => usage(),
            s if s.starts_with('-') => {
                eprintln!("unknown flag {s}");
                return ExitCode::from(2);
            }
            s => name = Some(s.to_string()),
        }
    }
    let Some(name) = name else {
        eprintln!("usage: pshome-cli depot <uuid>[_code] [-o DIR] [--base URL]");
        return ExitCode::from(2);
    };

    let dir = out.unwrap_or_else(|| PathBuf::from("out/depot").join(&name));
    if let Err(e) = std::fs::create_dir_all(&dir) {
        eprintln!("cannot create {}: {e}", dir.display());
        return ExitCode::FAILURE;
    }
    let (picked, nbytes, entries) = match fetch_item(&base, &name, &dir, None) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::FAILURE;
        }
    };

    println!("fetched   {picked} ({nbytes} bytes)");
    println!("unpacked  {} files into {}", entries.len(), dir.display());
    let mut by_ext: std::collections::BTreeMap<String, usize> = Default::default();
    for e in &entries {
        let ext = e
            .path
            .rsplit('.')
            .next()
            .unwrap_or("")
            .to_ascii_lowercase();
        *by_ext.entry(ext).or_insert(0) += 1;
    }
    let tops: Vec<String> = by_ext.iter().map(|(k, v)| format!("{k}={v}")).collect();
    println!("kinds     {}", tops.join(" "));

    match depot::find_object_dir(&dir) {
        Some(obj) => {
            println!("object    {}", obj.display());
            if let Ok(xml) = std::fs::read_to_string(obj.join("OBJECT.XML")) {
                let item = catalogue_xml_summary(&xml);
                println!("{item}");
            }
        }
        None => println!("object    (no OBJECT.XML found)"),
    }
    ExitCode::SUCCESS
}

/// Pull the slot, LOD models and skeleton out of an item's OBJECT.XML.
fn catalogue_xml_summary(xml: &str) -> String {
    let grab = |tag: &str| -> Vec<String> {
        let mut v = Vec::new();
        let open = format!("<{tag}");
        let mut rest = xml;
        while let Some(i) = rest.find(&open) {
            let after = &rest[i..];
            if let Some(gt) = after.find('>') {
                let body = &after[gt + 1..];
                if let Some(end) = body.find("</") {
                    let t = body[..end].trim();
                    if !t.is_empty() {
                        v.push(t.to_string());
                    }
                    rest = &body[end..];
                } else {
                    break;
                }
            } else {
                break;
            }
        }
        v
    };
    let ty = grab("type");
    let lod = grab("lod1");
    let skel = grab("skeleton");
    format!(
        "slot      {}\nmodels    {}\nskeleton  {}",
        ty.first().cloned().unwrap_or_default(),
        lod.first().cloned().unwrap_or_default(),
        skel.first().cloned().unwrap_or_default()
    )
}

/// Build a catalogue manifest from an `OBJECTCATALOGUE_*.xml`.
fn build_manifest(args: &[String]) -> ExitCode {
    let mut path: Option<PathBuf> = None;
    let mut out: Option<PathBuf> = None;
    let mut zip_log: Option<PathBuf> = None;
    let mut names: Option<PathBuf> = None;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "-o" | "--out" => out = it.next().map(PathBuf::from),
            "--zip-log" => zip_log = it.next().map(PathBuf::from),
            "--names" => names = it.next().map(PathBuf::from),
            "-h" | "--help" => usage(),
            s if s.starts_with('-') => {
                eprintln!("unknown flag {s}");
                return ExitCode::from(2);
            }
            s => path = Some(PathBuf::from(s)),
        }
    }
    let (Some(path), Some(out)) = (path, out) else {
        eprintln!(
            "usage: pshome-cli manifest <OBJECTCATALOGUE.xml> -o <manifest.json> \
             [--zip-log log.txt] [--names All_Items.xml]"
        );
        return ExitCode::from(2);
    };

    let xml = match std::fs::read(&path) {
        Ok(b) => String::from_utf8_lossy(&b).into_owned(),
        Err(e) => {
            eprintln!("cannot read {}: {e}", path.display());
            return ExitCode::FAILURE;
        }
    };
    let mut cat = match catalogue::parse(&xml) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::FAILURE;
        }
    };

    if let Some(p) = &names {
        let text = match std::fs::read_to_string(p) {
            Ok(t) => t,
            Err(e) => {
                eprintln!("cannot read {}: {e}", p.display());
                return ExitCode::FAILURE;
            }
        };
        let idx = catalogue::parse_names(&text);
        let filled = cat.apply_names(&idx);
        println!(
            "names     {} indexed, {} items filled ({:.1}%)",
            idx.len(),
            filled,
            100.0 * filled as f64 / cat.items.len().max(1) as f64
        );
    }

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
    let mut corpora: Vec<PathBuf> = Vec::new();
    let mut game_dir: Option<PathBuf> = None;
    let mut skn_path: Option<PathBuf> = None;
    let mut out: Option<PathBuf> = None;
    let mut corpus: Option<PathBuf> = None;
    let mut name: Option<String> = None;
    let mut do_tpose = true;
    let mut head_skn_path: Option<PathBuf> = None;
    let mut pivot = tpose::Pivot::UpperArm;
    let mut look = textures::Look::default();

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
            "--skin" | "--brow" | "--hair" | "--brow-style" | "--eyes" | "--body-width" | "--body-height" | "--face" | "--makeup" => {
                if let Err(e) = look.take(a, it.next()) {
                    eprintln!("{e}");
                    return ExitCode::from(2);
                }
            }
            "--corpus" => {
                if let Some(c) = it.next() {
                    corpora.push(PathBuf::from(c));
                }
            }
            "--game-dir" => game_dir = it.next().map(PathBuf::from),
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
             [--head-skn <head.skn>] [--corpus DIR] [--name S] [--no-tpose] [--skin N]"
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

    // Every `--corpus` is a root: the head maps and the eyebrow masks ship in
    // different archives, so one corpus cannot hold both.
    let corpus = corpora.first().cloned();
    let roots: Vec<PathBuf> = corpora
        .iter()
        .cloned()
        .chain(mdl_paths[0].parent().and_then(detect_corpus_root))
        .collect();
    let head_skn = head_skn_path.and_then(|p| match std::fs::read(&p) {
        Ok(b) => Some((b, p.display().to_string())),
        Err(e) => {
            eprintln!("cannot read {}: {e}", p.display());
            None
        }
    });
    assemble_and_export(
        models,
        sk,
        rig,
        head_skn,
        out,
        roots,
        corpus,
        name,
        do_tpose,
        pivot,
        look,
        game_dir,
    )
}

/// Partition head items off, rebake them into body space, merge everything and
/// write the VRM. Shared by `outfit` and `build`, which differ only in where the
/// MDL bytes come from.
fn assemble_and_export(
    models: Vec<mdl::Mdl>,
    mut sk: skn::Skeleton,
    rig: &'static Rig,
    head_skn: Option<(Vec<u8>, String)>,
    out: PathBuf,
    roots: Vec<PathBuf>,
    corpus: Option<PathBuf>,
    name: Option<String>,
    do_tpose: bool,
    pivot: tpose::Pivot,
    mut look: textures::Look,
    game_dir: Option<PathBuf>,
) -> ExitCode {
    // Body width is baked into the bind pose, so it goes first: before the head is
    // rebaked into body space and before the T-pose rebake reads any position.
    let mut models = models;
    // Body height is a skeleton scale, so it goes before anything reads a bone
    // position: the head is rebaked into body space and the T-pose rebake reads
    // every child offset. The meshes follow through their skin weights.
    if look.body_height != 0.0 {
        let s = pshome_format::body::apply_height(&mut sk, look.body_height);
        println!("body      height {:+}% -> scale {:.4}", (look.body_height * 100.0) as i32, s);
    }
    if look.body_width != 0.0 {
        let weights = pshome_format::body::width_weights(look.body_width);
        let n: usize = models.iter_mut().map(|m| pshome_format::body::apply(m, &weights)).sum();
        println!("body      width {:+.0}% applied to {n} element(s)", look.body_width * 100.0);
    }

    // The expression set must match the body being exported. `Look` cannot know
    // the sex when it parses `--face` and defaults to female, so a male export
    // silently evaluated the female formulas - whose handles do not exist in the
    // male rig, leaving every male control inert.
    match rig.gender {
        Gender::Male => look.face_sex = pshome_format::face_eval::Sex::Male,
        Gender::Female => look.face_sex = pshome_format::face_eval::Sex::Female,
    }

    // Facial expressions: evaluate the game's own formulas for the chosen
    // control values, then bake the resulting morph weights into the mesh. The
    // weights are keyed by the same hashes the head's blend targets use.
    if !look.face.is_empty() {
        let sex = look.face_sex;
        let mut eval = pshome_format::face_eval::FaceEval::new(sex);
        for &(k, v) in &look.face {
            // Values are menu units and go in as given: each compiled formula
            // applies its own constant (head width is `1 + v/35`). Converting
            // here as well double-applied it and flattened the knob.
            eval.set_scalar(k, v);
        }
        eval.evaluate(sex);
        let weights: Vec<(u32, f32)> = eval.outputs().filter(|(_, w)| *w != 0.0).collect();
        let n: usize = models
            .iter_mut()
            .map(|m| pshome_format::body::apply(m, &weights))
            .sum();
        println!(
            "face      {} control(s) -> {} morph weight(s), {n} element(s) changed",
            look.face.len(),
            weights.len()
        );
    }

    // Head accessories live on the head aux rig; rebake them into body space and
    // bind them to Head before merging.
    let (head_models, body_models): (Vec<_>, Vec<_>) =
        models.into_iter().partition(|m| pshome_format::rig::HEAD_IDS.contains(&m.skeleton_id));
    let mut parts = body_models;
    if !head_models.is_empty() {
        let Some((hbytes, hlabel)) = head_skn else {
            eprintln!(
                "error: {} head item(s) given but no head skeleton; pass --head-skn \
                 (e.g. ENVIRONMENTS/LOCKWOOD_STORE/CHARACTER_ANIMS/FEMALE_HEAD_BASE.SKN) \
                 or include an item archive that ships one",
                head_models.len()
            );
            return ExitCode::from(2);
        };
        let hrig: &'static Rig = match skn::header_id(&hbytes).ok().and_then(Rig::for_avatar_id) {
            Some(r) if r.is_head_rig() => r,
            _ => {
                eprintln!("error: {hlabel} is not a head aux skeleton");
                return ExitCode::FAILURE;
            }
        };
        let mut hsk = match skn::parse_with_rig(&hbytes, hrig) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("error: {e}");
                return ExitCode::FAILURE;
            }
        };
        let mut face_deform: Option<(
            pshome_format::skn::Skeleton,
            pshome_format::skn::Skeleton,
        )> = None;
        // Joint-driven face shape: the evaluator's angle/translation/scale
        // channels name bones by ~CRC32 handle, so they deform the face skeleton
        // before it is composed and the mesh follows through its skin weights.
        if !look.face.is_empty() {
            let sex = look.face_sex;
            let mut eval = pshome_format::face_eval::FaceEval::new(sex);
            for &(k, v) in &look.face {
                eval.set_scalar(k, v);
            }
            eval.evaluate(sex);
            // Keep the pristine skeleton: the deform must be a delta against the
            // bind pose, not a second copy of it.
            let bind = hsk.clone();
            let n = eval.apply_to_skeleton(&mut hsk, sex, hrig);
            if n > 0 {
                println!("face      {n} face bone(s) moved by joint channels");
                face_deform = Some((bind, hsk.clone()));
            }
        }
        let body_bind = Pose::compose(&sk, rig);
        match outfit::attach_head_deformed(
            &head_models,
            face_deform.as_ref().map(|(b, _)| b).unwrap_or(&hsk),
            hrig,
            &body_bind,
            rig,
            face_deform.as_ref().map(|(_, d)| d),
        ) {
            Ok(attached) => {
                println!(
                    "attached  {} head item(s) via {} ({})",
                    head_models.len(),
                    hrig.len(),
                    hlabel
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

    finish_export(merged, sk, rig, &out, roots, corpus, name, do_tpose, pivot, look, game_dir)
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
    let read_dds = |name: &str| -> Option<dds::Image> {
        let root = root.as_ref()?;
        let rel = name.trim_start_matches(['\\', '/']).replace('\\', "/");
        std::fs::read(root.join(&rel)).ok().and_then(|b| dds::parse(&b).ok())
    };
    let resolve = |name: &str, alpha: Option<&str>| -> Option<Vec<u8>> {
        match read_dds(name) {
            Some(mut img) => {
                hit.set(hit.get() + 1);
                if let Some(map) = alpha.and_then(read_dds) {
                    pshome_format::alpha::apply_map(
                        &mut img.rgba,
                        img.width as usize,
                        img.height as usize,
                        &map.rgba,
                        map.width as usize,
                        map.height as usize,
                    );
                }
                Some(png::encode_rgba(img.width, img.height, &img.rgba))
            }
            None => {
                miss.set(miss.get() + 1);
                None
            }
        }
    };
    let resolver: Option<gltf::TextureResolver> = if root.is_some() {
        Some(&resolve as &dyn Fn(&str, Option<&str>) -> Option<Vec<u8>>)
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
        if args[0] == "preset" {
            return inspect_preset(&args[1..]);
        }
        if args[0] == "face" {
            return inspect_face(&args[1..]);
        }
        if args[0] == "blend" {
            return blend_lookup(&args[1..]);
        }
        if args[0] == "glb" {
            return export_glb(&args[1..]);
        }
        if args[0] == "dds" {
            return inspect_dds(&args[1..]);
        }
        if args[0] == "bar" {
            return inspect_bar(&args[1..]);
        }
        if args[0] == "mask" {
            return inspect_mask(&args[1..]);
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
        if args[0] == "depot" {
            return depot_inspect(&args[1..]);
        }
        if args[0] == "build" {
            return build_from_depot(&args[1..]);
        }
        if args[0] == "serve" {
            return serve(&args[1..]);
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

#[cfg(test)]
mod tests;
