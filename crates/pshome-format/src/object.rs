//! Texture declarations in an item's `OBJECT.XML` and `RESOURCES.XML`.
//!
//! An MDL names a texture per material, but those names are only the authoring
//! defaults. The object definition is what the game loaded: each model lists its
//! materials, each material lists its maps, and a map with `format: resource`
//! names a resource that `RESOURCES.XML` resolves to a file.
//!
//! ```text
//! <material><type>default</type>
//!   <map><name>colourMap</name>
//!        <source>Male01_Torso_tshirt.default.colourMap</source>
//!        <format>resource</format></map>
//! RESOURCES.XML: <texture name="Male01_Torso_tshirt.default.colourMap"
//!                         file="…/Male01_Torso_tshirt_orange_C.dds"/>
//! ```
//!
//! Here the MDL says `male01_torso_tshirt_fro_c.dds`, a file that exists nowhere,
//! and the object says orange. Ignoring the object leaves every colour variant of
//! a shared model untextured. (`format: generated` maps are the game's runtime
//! face and body skin; the MDL's default names stand in for those, see `shared`.)
//!
//! # Which MDL material is which
//!
//! An MDL material's *instance hash* is `~CRC32(shadingGroup)`: `bodySG` is
//! `0x8629F9BE` in every model, `hairSG` `0x66BD5385`, and so on (verified on 15
//! distinct groups). That keys the XML's materials to the MDL's exactly. Position
//! cannot: the female skin and default materials are in opposite orders in the two
//! files. Where the XML omits the shading group, the material's `type` pairs it
//! with a remaining MDL material of that class.

use std::collections::HashMap;

use quick_xml::events::Event;
use quick_xml::Reader;

use crate::material::{classify, ShadeClass};
use crate::mdl::Mdl;

/// One `<map>`: which slot, which resource, and how it is produced.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MapDecl {
    /// `colourMap`, `normalMap`, `specularMap`, `alphaMap`.
    pub name: String,
    /// A resource name (`format: resource`) or a generator name (`generated`).
    pub source: String,
    pub format: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct MaterialDecl {
    /// `default`, `skin`, `hair`, ...
    pub kind: String,
    pub shading_group: Option<String>,
    pub maps: Vec<MapDecl>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ModelDecl {
    pub name: String,
    /// The LOD1 resource name, e.g. `Male01_Torso_tshirt.lod1`.
    pub lod1: Option<String>,
    pub materials: Vec<MaterialDecl>,
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut c = 0xFFFF_FFFFu32;
    for &b in bytes {
        c ^= b as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 { (c >> 1) ^ 0xEDB8_8320 } else { c >> 1 };
        }
    }
    !c
}

/// Home's name hash: the bitwise NOT of the CRC-32, case-sensitive. It gives the
/// loader's texture semantics (`colourMap` is `0x64C24DD8`) and a material's
/// instance hash from its shading group.
pub fn name_hash(name: &str) -> u32 {
    !crc32(name.as_bytes())
}

/// Every `<model>` of an object definition, with its materials and maps.
pub fn models(xml: &str) -> Result<Vec<ModelDecl>, String> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(true);

    let mut stack: Vec<String> = Vec::new();
    let mut out = Vec::new();
    let mut model: Option<ModelDecl> = None;
    let mut mat: Option<MaterialDecl> = None;
    let mut map: Option<MapDecl> = None;

    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) => {
                let name = e.name().as_ref().to_string();
                match (name.as_str(), stack.last().map(String::as_str)) {
                    ("model", Some("models")) => model = Some(ModelDecl::default()),
                    ("material", Some("materials")) => mat = Some(MaterialDecl::default()),
                    ("map", Some("maps")) => map = Some(MapDecl::default()),
                    _ => {}
                }
                stack.push(name);
            }
            Ok(Event::End(_)) => {
                let name = stack.pop().unwrap_or_default();
                match (name.as_str(), stack.last().map(String::as_str)) {
                    ("map", Some("maps")) => {
                        if let (Some(m), Some(x)) = (map.take(), mat.as_mut()) {
                            x.maps.push(m);
                        }
                    }
                    ("material", Some("materials")) => {
                        if let (Some(m), Some(x)) = (mat.take(), model.as_mut()) {
                            x.materials.push(m);
                        }
                    }
                    ("model", Some("models")) => out.extend(model.take()),
                    _ => {}
                }
            }
            Ok(Event::Text(t)) => {
                let raw: &str = t.as_ref();
                let text = quick_xml::escape::unescape(raw).map_err(|e| format!("text: {e}"))?;
                let text = text.trim();
                let n = stack.len();
                if text.is_empty() || n < 2 {
                    continue;
                }
                let (parent, field) = (stack[n - 2].as_str(), stack[n - 1].as_str());
                match (parent, field) {
                    ("map", "name") => {
                        if let Some(m) = map.as_mut() {
                            m.name = text.to_string();
                        }
                    }
                    ("map", "source") => {
                        if let Some(m) = map.as_mut() {
                            m.source = text.to_string();
                        }
                    }
                    ("map", "format") => {
                        if let Some(m) = map.as_mut() {
                            m.format = text.to_string();
                        }
                    }
                    ("material", "type") => {
                        if let Some(m) = mat.as_mut() {
                            m.kind = text.to_string();
                        }
                    }
                    ("material", "shadingGroup") => {
                        if let Some(m) = mat.as_mut() {
                            m.shading_group = Some(text.to_string());
                        }
                    }
                    ("lods", "lod1") => {
                        if let Some(m) = model.as_mut() {
                            m.lod1 = Some(text.to_string());
                        }
                    }
                    ("model", "name") if map.is_none() && mat.is_none() => {
                        if let Some(m) = model.as_mut() {
                            m.name = text.to_string();
                        }
                    }
                    _ => {}
                }
            }
            Ok(Event::Eof) => break,
            Err(e) => return Err(format!("xml: {e}")),
            _ => {}
        }
    }
    Ok(out)
}

/// `RESOURCES.XML`: resource name -> file path, for textures and models.
pub fn resources(xml: &str) -> Result<HashMap<String, String>, String> {
    let mut reader = Reader::from_str(xml);
    let mut out = HashMap::new();
    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) | Ok(Event::Empty(e)) => {
                let tag = e.name().as_ref().to_string();
                if tag == "texture" || tag == "model" {
                    let (mut name, mut file) = (None, None);
                    for a in e.attributes().flatten() {
                        match a.key.as_ref() {
                            "name" => name = Some(a.value.to_string()),
                            "file" => file = Some(a.value.to_string()),
                            _ => {}
                        }
                    }
                    if let (Some(n), Some(f)) = (name, file) {
                        out.insert(n, f);
                    }
                }
            }
            Ok(Event::Eof) => break,
            Err(e) => return Err(format!("xml: {e}")),
            _ => {}
        }
    }
    Ok(out)
}

/// Whether an object material `type` describes this MDL shading class.
fn kind_matches(kind: &str, shade: ShadeClass) -> bool {
    match kind.to_ascii_lowercase().as_str() {
        "default" | "blend" => matches!(shade, ShadeClass::Lit | ShadeClass::Prelit | ShadeClass::Unknown),
        "skin" => shade == ShadeClass::Skin,
        "hair" => shade == ShadeClass::Hair,
        "glass" => shade == ShadeClass::Glass,
        "emissive" => shade == ShadeClass::Emissive,
        "water" => shade == ShadeClass::Water,
        _ => false,
    }
}

fn norm(path: &str) -> String {
    path.replace('\\', "/").trim_start_matches('/').to_ascii_lowercase()
}

/// Pair each object material with an MDL material, as `object[i] -> mdl[j]`.
///
/// By shading-group hash first (preferring one whose class also agrees, since a
/// group such as `headSG` can carry both a `default` and a `skin` entry), then by
/// class for the entries that name no group or whose group is not found.
fn pair_materials(mdl: &Mdl, model: &ModelDecl) -> Vec<Option<usize>> {
    let n = mdl.materials.len();
    let mut taken = vec![false; n];
    let mut out: Vec<Option<usize>> = vec![None; model.materials.len()];
    let class = |j: usize| classify(mdl.materials[j].material_hash);

    for pass in 0..3 {
        for (i, x) in model.materials.iter().enumerate() {
            if out[i].is_some() {
                continue;
            }
            let by_hash = x.shading_group.as_deref().map(name_hash);
            let found = (0..n).find(|&j| {
                if taken[j] {
                    return false;
                }
                let hash_ok = by_hash == Some(mdl.materials[j].instance_hash);
                let kind_ok = kind_matches(&x.kind, class(j));
                match pass {
                    0 => hash_ok && kind_ok,
                    1 => hash_ok,
                    _ => kind_ok,
                }
            });
            if let Some(j) = found {
                out[i] = Some(j);
                taken[j] = true;
            }
        }
    }
    out
}

/// Replace the MDL's default texture names with the ones the object declares.
/// Only `format: resource` maps that resolve through `res` and whose slot the MDL
/// material already has are touched. Returns how many names actually changed.
pub fn apply_textures(mdl: &mut Mdl, model: &ModelDecl, res: &HashMap<String, String>) -> usize {
    let pairs = pair_materials(mdl, model);
    let mut changed = 0;
    for (x, j) in model.materials.iter().zip(pairs) {
        let Some(j) = j else { continue };
        let m = &mut mdl.materials[j];
        for map in x.maps.iter().filter(|p| p.format.eq_ignore_ascii_case("resource")) {
            let Some(file) = res.get(&map.source) else { continue };
            let slot = name_hash(&map.name);
            let Some(k) = m.texture_hashes.iter().position(|&h| h == slot) else { continue };
            if norm(&m.textures[k].filename) != norm(file) {
                m.textures[k].filename = file.clone();
                changed += 1;
            }
        }
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::material::base;
    use crate::mdl::{Material, Texture};

    #[test]
    fn the_hash_reproduces_the_loaders_known_names_and_shading_groups() {
        // From `Home.Model.Load.dll`'s name table.
        assert_eq!(name_hash("colourMap"), 0x64C2_4DD8);
        assert_eq!(name_hash("normalMap"), 0xCA02_FDF9);
        assert_eq!(name_hash("specularMap"), 0xBDC2_AFC4);
        assert_eq!(name_hash("alphaMap"), 0xBFD1_3240);
        assert_eq!(name_hash("default"), base::DEFAULT);
        assert_eq!(name_hash("skin"), base::SKIN);
        // Instance hashes seen in real models.
        assert_eq!(name_hash("bodySG"), 0x8629_F9BE);
        assert_eq!(name_hash("hairSG"), 0x66BD_5385);
        assert_eq!(name_hash("torsoSG"), 0x432B_8352);
        assert_eq!(name_hash("hairgripSG"), 0xDC1C_BA48);
        // Case matters.
        assert_ne!(name_hash("bodysg"), name_hash("bodySG"));
    }

    const TSHIRT: &str = r#"<?xml version="1.0"?>
<objectdef xmlns="http://home.scedev.net/schema/object">
  <header><name type="string">Name</name></header>
  <clothing>
    <name type="string">Home t-shirt</name>
    <models type="list">
      <model type="bag">
        <name type="string">Male01_Torso_tshirt</name>
        <lods type="bag"><lod1 type="string">Male01_Torso_tshirt.lod1</lod1></lods>
        <materials type="list">
          <material type="bag">
            <type type="string">default</type>
            <maps type="list">
              <map type="bag"><name type="string">colourMap</name><source type="string">T.default.colourMap</source><format type="string">resource</format></map>
              <map type="bag"><name type="string">normalMap</name><source type="string">T.default.normalMap</source><format type="string">resource</format></map>
            </maps>
          </material>
          <material type="bag">
            <type type="string">skin</type>
            <shadingGroup type="string">bodySG</shadingGroup>
            <maps type="list">
              <map type="bag"><name type="string">colourMap</name><source type="string">MaleSkinBodyColour</source><format type="string">generated</format></map>
            </maps>
          </material>
        </materials>
      </model>
    </models>
  </clothing>
</objectdef>"#;

    const RES: &str = r#"<resources xmlns="http://home.scedev.net/schema/object"><local>
  <model name="Male01_Torso_tshirt.lod1" file="Characters_V2/Male/Male01/Torso/Male01_Torso_tshirt_lod1.mdl" />
  <texture name="T.default.colourMap" file="Characters_V2/Male/Male01/Torso/Textures/Male01_Torso_tshirt_orange_C.dds" />
  <texture name="T.default.normalMap" file="Characters_V2/Male/Male01/Torso/Textures/Male01_Torso_tshirt_N.dds" />
</local></resources>"#;

    fn tex(name: &str) -> Texture {
        Texture { filename: name.into(), wrap_bits: 0, border_colour: 0, lod_min: 0.0, lod_max: 0.0, lod_bias: 0.0 }
    }

    fn material(base_hash: u32, instance: u32, colour: &str, normal: &str) -> Material {
        Material {
            filename: String::new(),
            material_hash: base_hash,
            instance_hash: instance,
            constant_hashes: Vec::new(),
            constant_data: Vec::new(),
            texture_hashes: vec![name_hash("colourMap"), name_hash("normalMap")],
            textures: vec![tex(colour), tex(normal)],
            render_state_bits: 0,
            src_blend: 0,
            dst_blend: 0,
            alpha_test_func: 0,
            alpha_test_ref: 0.0,
        }
    }

    fn mdl_of(materials: Vec<Material>) -> Mdl {
        Mdl { version: 0x103, skeleton_id: 0, joint_count: 0, elements: Vec::new(), materials, bound: [0.0; 4], lod: 0 }
    }

    #[test]
    fn the_object_definition_parses_into_models_materials_and_maps() {
        let m = models(TSHIRT).unwrap();
        assert_eq!(m.len(), 1);
        assert_eq!(m[0].name, "Male01_Torso_tshirt");
        assert_eq!(m[0].lod1.as_deref(), Some("Male01_Torso_tshirt.lod1"));
        assert_eq!(m[0].materials.len(), 2);
        assert_eq!(m[0].materials[0].kind, "default");
        assert_eq!(m[0].materials[0].shading_group, None);
        assert_eq!(m[0].materials[0].maps[0].source, "T.default.colourMap");
        assert_eq!(m[0].materials[1].shading_group.as_deref(), Some("bodySG"));
        assert_eq!(m[0].materials[1].maps[0].format, "generated");
        // The model's own name must not be clobbered by a map's `<name>`.
        assert_eq!(m[0].name, "Male01_Torso_tshirt");
    }

    #[test]
    fn resources_map_names_to_files() {
        let r = resources(RES).unwrap();
        assert!(r["T.default.colourMap"].ends_with("tshirt_orange_C.dds"));
        assert!(r.contains_key("Male01_Torso_tshirt.lod1"));
    }

    /// The reported bug: the MDL names `…tshirt_fro_c.dds`, which exists nowhere;
    /// the object says orange.
    #[test]
    fn the_declared_texture_replaces_the_mdl_default() {
        let model = &models(TSHIRT).unwrap()[0];
        let mut m = mdl_of(vec![
            material(
                base::DEFAULT,
                name_hash("torsoSG"),
                r"\characters_v2\male\male01\torso\textures\male01_torso_tshirt_fro_c.dds",
                r"\characters_v2\male\male01\torso\textures\male01_torso_tshirt_n.dds",
            ),
            material(base::SKIN, name_hash("bodySG"), r"\shared\male01_skin_body_white_c.dds", r"\shared\male01_skin_body_n.dds"),
        ]);
        let n = apply_textures(&mut m, model, &resources(RES).unwrap());
        assert_eq!(n, 1, "colour changes; the normal map is the same file");
        assert!(m.materials[0].textures[0].filename.ends_with("tshirt_orange_C.dds"));
        // `generated` maps keep the MDL's default names.
        assert!(m.materials[1].textures[0].filename.ends_with("male01_skin_body_white_c.dds"));
    }

    /// Female skin and default are in opposite orders in the two files, so the
    /// pairing must follow the shading-group hash, not position.
    #[test]
    fn pairing_follows_the_shading_group_not_the_order() {
        let mut model = models(TSHIRT).unwrap().remove(0);
        model.materials[0].shading_group = Some("torsoSG".into());
        let mut m = mdl_of(vec![
            // MDL order: skin first.
            material(base::SKIN, name_hash("bodySG"), "skin_c", "skin_n"),
            material(base::DEFAULT, name_hash("torsoSG"), "tee_fro_c", "tee_n"),
        ]);
        apply_textures(&mut m, &model, &resources(RES).unwrap());
        assert_eq!(m.materials[0].textures[0].filename, "skin_c", "skin untouched");
        assert!(m.materials[1].textures[0].filename.ends_with("tshirt_orange_C.dds"));
    }

    /// With no shading group the class pairs them, so a reordered MDL still works.
    #[test]
    fn without_a_shading_group_the_class_pairs_them() {
        let model = &models(TSHIRT).unwrap()[0];
        let mut m = mdl_of(vec![
            material(base::SKIN, name_hash("bodySG"), "skin_c", "skin_n"),
            material(base::DEFAULT, 0x1234_5678, "tee_fro_c", "tee_n"),
        ]);
        apply_textures(&mut m, model, &resources(RES).unwrap());
        assert_eq!(m.materials[0].textures[0].filename, "skin_c");
        assert!(m.materials[1].textures[0].filename.ends_with("tshirt_orange_C.dds"));
    }

    #[test]
    fn an_unresolvable_or_absent_slot_changes_nothing() {
        let model = &models(TSHIRT).unwrap()[0];
        let mut m = mdl_of(vec![material(base::DEFAULT, name_hash("torsoSG"), "a_c", "a_n")]);
        // No resources at all: nothing resolves.
        assert_eq!(apply_textures(&mut m, model, &HashMap::new()), 0);
        // The MDL material has no colour slot: nothing to replace.
        m.materials[0].texture_hashes = vec![name_hash("normalMap")];
        m.materials[0].textures = vec![tex("a_n")];
        assert_eq!(apply_textures(&mut m, model, &resources(RES).unwrap()), 1, "only the normal map applies");
        assert!(m.materials[0].textures[0].filename.ends_with("tshirt_N.dds"));
    }

    #[test]
    fn a_name_that_already_matches_is_not_counted_as_a_change() {
        let model = &models(TSHIRT).unwrap()[0];
        let res = resources(RES).unwrap();
        let mut m = mdl_of(vec![material(
            base::DEFAULT,
            name_hash("torsoSG"),
            r"\Characters_V2\Male\Male01\Torso\Textures\MALE01_TORSO_TSHIRT_ORANGE_C.DDS",
            "/characters_v2/male/male01/torso/textures/male01_torso_tshirt_n.dds",
        )]);
        assert_eq!(apply_textures(&mut m, model, &res), 0);
    }

    #[test]
    fn malformed_xml_is_an_error_not_a_panic() {
        assert!(models("<a><b></a>").is_err());
        assert!(resources("<a><b></a>").is_err());
    }
}
