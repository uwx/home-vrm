//! Object catalogue parsing and manifest generation.
//!
//! `OBJECTCATALOGUE_*.xml` from PSHomeCacheDepot lists every catalogued object
//! with its category, clothing slot set, target rig and display tags. It is the
//! join that turns "9,876 clothing items" into a pickable wardrobe.
//!
//! The `<clothing>` element is a **space-separated set of slots**, not a single
//! value: `Tors Legs Feet` is one item covering three. The builder therefore has
//! to solve non-overlapping coverage, which is why slots are expanded here.

use quick_xml::events::Event;
use quick_xml::Reader;

/// Canonical clothing slots.
pub const SLOTS: &[&str] = &[
    "Tors",
    "Legs",
    "Feet",
    "Hands",
    "Hat",
    "Glasses",
    "HeadPhones",
    "Hair",
    "FacialHair",
    "JewelLeftEar",
    "JewelRightEar",
    "JewelBothEars",
    "Outfits",
    "Head",
];

/// Map the catalogue's own spellings onto canonical slots.
///
/// The corpus contains a few strays — `Torso` (5 items), lowercase `hat` (1) —
/// which would silently vanish from a picker that only knew the canonical set.
pub fn normalize_slot(raw: &str) -> Option<&'static str> {
    let key = raw.trim().to_ascii_lowercase();
    Some(match key.as_str() {
        "tors" | "torso" => "Tors",
        "legs" => "Legs",
        "feet" => "Feet",
        "hands" => "Hands",
        "hat" => "Hat",
        "glasses" => "Glasses",
        "headphones" => "HeadPhones",
        "hair" => "Hair",
        "facialhair" => "FacialHair",
        "jewellefttier" | "jewelleftear" => "JewelLeftEar",
        "jewelrighttier" | "jewelrightear" => "JewelRightEar",
        "jewelbothears" => "JewelBothEars",
        "outfits" => "Outfits",
        // The catalogue calls the base head a "Race" (skin/face), but it is the
        // head mesh the other parts attach to, so surface it as one.
        "race" | "head" => "Head",
        _ => return None,
    })
}

/// Child elements that describe an object but are not its category.
fn is_metadata(tag: &str) -> bool {
    matches!(
        tag,
        "targetable"
            | "portable"
            | "entitlement_id"
            | "tags"
            | "rigs"
            | "reward"
            | "price"
            | "bundle"
            | "equivalent_to"
            | "clothing"
    )
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Item {
    pub uuid: String,
    /// `clothing`, `furniture`, `mini_game`, …
    pub category: String,
    /// Canonical slots this item covers (empty for non-clothing).
    pub slots: Vec<String>,
    /// Target rig UUIDs.
    pub rigs: Vec<String>,
    /// Display name from `<tags lang="…">`.
    pub tags: String,
    /// Proper name from psho.me's index, when supplied.
    pub name: String,
    /// Content author from psho.me's index, when supplied.
    pub maker: String,
}

#[derive(Clone, Debug, Default)]
pub struct Catalogue {
    pub items: Vec<Item>,
    /// Slot tokens that did not map to a canonical slot.
    pub unknown_slots: Vec<String>,
}

/// One entry from psho.me's item index.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NameEntry {
    pub name: String,
    pub maker: String,
}

/// Parse psho.me's `All_Items.xml`. Despite the extension it is pipe-delimited:
///
/// ```text
/// uuid|nameKey|descKey|Name|Description|Category|Maker|HDK|Reward|Res:N
/// ```
///
/// Keys are upper-cased because the catalogue and this index disagree on case.
pub fn parse_names(text: &str) -> std::collections::HashMap<String, NameEntry> {
    let mut out = std::collections::HashMap::new();
    for line in text.lines() {
        let line = line.trim_end_matches(['\r', '\n']);
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let parts: Vec<&str> = line.split('|').collect();
        if parts.len() < 7 {
            continue;
        }
        let uuid = parts[0].trim().to_ascii_uppercase();
        if uuid.eq_ignore_ascii_case("UUID") {
            continue; // header row
        }
        let name = parts[3].trim();
        if uuid.is_empty() || name.is_empty() {
            continue;
        }
        // A name may exist in several category files; keep the first.
        out.entry(uuid).or_insert_with(|| NameEntry {
            name: name.to_string(),
            maker: parts[6].trim().to_string(),
        });
    }
    out
}

/// The parts a Home avatar starts with, as catalogue uuids.
///
/// Taken from the rig objects (`…00000010-00000000` male, `…00000010-00000001`
/// female), whose `compulsory_components` and `custom_components` name the head
/// and a default for each slot. Only the head and the bare hands/feet exist as
/// standalone skin meshes; there is no bare torso or legs, so Home's own default
/// for those slots is the starting clothes (T-Shirt, Jeans).
pub struct DefaultParts {
    pub head: &'static str,
    pub hair: &'static str,
    pub hands: &'static str,
    pub feet: &'static str,
    pub torso: &'static str,
    pub legs: &'static str,
}

impl DefaultParts {
    pub fn all(&self) -> [&'static str; 6] {
        [self.head, self.hair, self.hands, self.feet, self.torso, self.legs]
    }
}

pub const DEFAULT_MALE: DefaultParts = DefaultParts {
    head: "00000000-00000000-00000000-00090000",
    hair: "00000000-00000000-00000000-00010001",
    hands: "00000000-00000000-00000000-00020000",
    feet: "00000000-00000000-00000000-00050000",
    torso: "00000000-00000000-00000000-00030000",
    legs: "00000000-00000000-00000000-00040000",
};

pub const DEFAULT_FEMALE: DefaultParts = DefaultParts {
    head: "00000000-00000000-00000000-01090000",
    hair: "00000000-00000000-00000000-01010001",
    hands: "00000000-00000000-00000000-01020000",
    feet: "00000000-00000000-00000000-01050002",
    torso: "00000000-00000000-00000000-01030009",
    legs: "00000000-00000000-00000000-01040000",
};

pub fn defaults_for(gender: crate::rig::Gender) -> &'static DefaultParts {
    match gender {
        crate::rig::Gender::Female => &DEFAULT_FEMALE,
        crate::rig::Gender::Male => &DEFAULT_MALE,
    }
}

impl Catalogue {
    /// Fill `name`/`maker` from a psho.me index. Untouched items keep their tag.
    pub fn apply_names(&mut self, names: &std::collections::HashMap<String, NameEntry>) -> usize {
        let mut filled = 0;
        for item in &mut self.items {
            if let Some(e) = names.get(&item.uuid.to_ascii_uppercase()) {
                item.name = e.name.clone();
                item.maker = e.maker.clone();
                filled += 1;
            }
        }
        self.fix_heads();
        filled
    }

    /// Correct the two base-head entries.
    ///
    /// The male head is catalogued as `Race` (now `Head`). The female head,
    /// `Female01_Head_DATA`, is filed under `FacialHair` even though its model is
    /// `FEMALE01_HEAD`, so a female picker showed no head at all and offered a
    /// "facial hair" item that was really her face. Both also carry unhelpful
    /// names ("Caucasian", "Female01_Head_DATA"), so they are renamed.
    pub fn fix_heads(&mut self) {
        for item in &mut self.items {
            let is_head = item.uuid == DEFAULT_MALE.head || item.uuid == DEFAULT_FEMALE.head;
            if !is_head {
                continue;
            }
            item.slots = vec!["Head".to_string()];
            item.name = "Default Head".to_string();
        }
    }
}

pub fn parse(xml: &str) -> Result<Catalogue, String> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(true);

    let mut out = Catalogue::default();
    let mut cur: Option<Item> = None;
    let mut text_of: Option<String> = None;
    // `<tags>` repeats once per locale. Keep the English one for display and a
    // first-seen value as a fallback; taking whichever came last put Spanish and
    // Italian names in an otherwise English UI.
    let mut text_lang: Option<String> = None;
    let mut tag_en: Option<String> = None;
    let mut tag_any: Option<String> = None;

    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) => {
                let name = e.name().as_ref().to_string();
                if name == "object" {
                    let mut uuid = String::new();
                    for a in e.attributes().flatten() {
                        if a.key.as_ref() == "uuid" {
                            uuid = a.value.to_string();
                        }
                    }
                    cur = Some(Item { uuid, ..Default::default() });
                    tag_en = None;
                    tag_any = None;
                } else if let Some(item) = cur.as_mut() {
                    // The category is the element's *name*, not its text: some
                    // categories are self-closing (`<mini_game/>`) and never emit
                    // text at all, which silently dropped 1,063 items.
                    if name != "clothing" && !is_metadata(&name) && item.category.is_empty() {
                        item.category = name.clone();
                    }
                }
                text_of = Some(name.clone());
                text_lang = if name == "tags" {
                    e.attributes()
                        .flatten()
                        .find(|a| a.key.as_ref() == "lang")
                        .map(|a| a.value.to_string())
                } else {
                    None
                };
            }
            Ok(Event::Empty(e)) => {
                // Self-closing category elements (`<mini_game/>`) arrive here, not
                // as Start/End. Missing them dropped 1,063 objects.
                let name = e.name().as_ref().to_string();
                if let Some(item) = cur.as_mut() {
                    if name != "clothing" && !is_metadata(&name) && item.category.is_empty() {
                        item.category = name;
                    }
                }
            }
            Ok(Event::Text(t)) => {
                if let (Some(item), Some(field)) = (cur.as_mut(), text_of.as_deref()) {
                    let raw: &str = t.as_ref();
                    let text = quick_xml::escape::unescape(raw)
                        .map_err(|e| format!("text: {e}"))?;
                    let text = text.trim();
                    if !text.is_empty() {
                        match field {
                            "clothing" => {
                                if item.category.is_empty() {
                                    item.category = "clothing".to_string();
                                }
                                for tok in text.split_whitespace() {
                                    match normalize_slot(tok) {
                                        Some(s) => {
                                            if !item.slots.iter().any(|x| x == s) {
                                                item.slots.push(s.to_string());
                                            }
                                        }
                                        None => out.unknown_slots.push(tok.to_string()),
                                    }
                                }
                            }
                            "tags" => {
                                let is_en = text_lang
                                    .as_deref()
                                    .map(|l| l.to_ascii_lowercase().starts_with("en"))
                                    .unwrap_or(false);
                                if is_en {
                                    // en-GB wins over en-US only if it arrives first;
                                    // any English beats a non-English fallback.
                                    if tag_en.is_none()
                                        || text_lang.as_deref() == Some("en-GB")
                                    {
                                        tag_en = Some(text.to_string());
                                    }
                                }
                                if tag_any.is_none() {
                                    tag_any = Some(text.to_string());
                                }
                            }
                            "rigs" => {
                                item.rigs = text
                                    .split_whitespace()
                                    .map(|s| s.trim().to_string())
                                    .filter(|s| !s.is_empty())
                                    .collect();
                            }
                            other => {
                                // The first non-metadata child element names the category.
                                if item.category.is_empty() && !is_metadata(other) {
                                    item.category = other.to_string();
                                }
                            }
                        }
                    }
                }
            }
            Ok(Event::End(e)) => {
                if e.name().as_ref() == "object" {
                    if let Some(mut item) = cur.take() {
                        item.tags = tag_en.take().or_else(|| tag_any.take()).unwrap_or_default();
                        if !item.uuid.is_empty() {
                            out.items.push(item);
                        }
                    }
                }
                text_of = None;
                text_lang = None;
            }
            Ok(Event::Eof) => break,
            Ok(_) => {}
            Err(e) => return Err(format!("xml: {e}")),
        }
    }
    out.fix_heads();
    Ok(out)
}

impl Catalogue {
    /// Count of items per category.
    pub fn by_category(&self) -> Vec<(String, usize)> {
        let mut m = std::collections::BTreeMap::new();
        for i in &self.items {
            *m.entry(i.category.clone()).or_insert(0) += 1;
        }
        let mut v: Vec<_> = m.into_iter().collect();
        v.sort_by(|a, b| b.1.cmp(&a.1));
        v
    }

    /// Count of items per canonical slot.
    pub fn by_slot(&self) -> Vec<(String, usize)> {
        let mut m = std::collections::BTreeMap::new();
        for i in &self.items {
            for s in &i.slots {
                *m.entry(s.clone()).or_insert(0) += 1;
            }
        }
        let mut v: Vec<_> = m.into_iter().collect();
        v.sort_by(|a, b| b.1.cmp(&a.1));
        v
    }

    /// Count of clothing items per rig UUID.
    pub fn by_rig(&self) -> Vec<(String, usize)> {
        let mut m = std::collections::BTreeMap::new();
        for i in &self.items {
            if i.category != "clothing" {
                continue;
            }
            for r in &i.rigs {
                *m.entry(r.clone()).or_insert(0) += 1;
            }
        }
        let mut v: Vec<_> = m.into_iter().collect();
        v.sort_by(|a, b| b.1.cmp(&a.1));
        v
    }

    /// Serialise a manifest. Items are emitted one per line so the file stays
    /// diffable and streamable in a browser.
    pub fn to_json(&self) -> String {
        self.to_json_with(None)
    }

    /// As [`to_json`](Self::to_json), adding depot archive paths per item when a
    /// zip index is supplied.
    pub fn to_json_with(&self, zips: Option<&ZipIndex>) -> String {
        let mut s = String::with_capacity(self.items.len() * 160);
        s.push_str("{\n");
        s.push_str(&format!("  \"count\": {},\n", self.items.len()));
        s.push_str(&format!(
            "  \"clothing\": {},\n",
            self.items.iter().filter(|i| i.category == "clothing").count()
        ));
        if let Some(z) = zips {
            let available = self.items.iter().filter(|i| z.get(&i.uuid).is_some()).count();
            s.push_str(&format!("  \"available\": {},\n", available));
            s.push_str(&format!("  \"archives\": {},\n", z.len()));
        }
        s.push_str("  \"categories\": {");
        let cats: Vec<String> = self
            .by_category()
            .into_iter()
            .map(|(k, v)| format!("\"{}\": {}", esc(&k), v))
            .collect();
        s.push_str(&cats.join(", "));
        s.push_str("},\n  \"slots\": {");
        let slots: Vec<String> = self
            .by_slot()
            .into_iter()
            .map(|(k, v)| format!("\"{}\": {}", esc(&k), v))
            .collect();
        s.push_str(&slots.join(", "));
        s.push_str("},\n  \"rigs\": {");
        let rigs: Vec<String> = self
            .by_rig()
            .into_iter()
            .map(|(k, v)| format!("\"{}\": {}", esc(&k), v))
            .collect();
        s.push_str(&rigs.join(", "));
        s.push_str("},\n  \"items\": [\n");
        for (n, i) in self.items.iter().enumerate() {
            let slots: Vec<String> = i.slots.iter().map(|x| format!("\"{}\"", esc(x))).collect();
            let rigs: Vec<String> = i.rigs.iter().map(|x| format!("\"{}\"", esc(x))).collect();
            let archives = match zips {
                Some(z) => match z.get(&i.uuid) {
                    Some(names) => {
                        let paths: Vec<String> = names
                            .iter()
                            .map(|n| format!("\"{}\"", esc(&z.path_for(n))))
                            .collect();
                        format!("\"zips\": [{}]", paths.join(", "))
                    }
                    None => "\"zips\": []".to_string(),
                },
                None => "\"zips\": []".to_string(),
            };
            s.push_str(&format!(
                "    {{\"uuid\": \"{}\", \"category\": \"{}\", \"slots\": [{}], \"rigs\": [{}], {}, \"tags\": \"{}\", \"name\": \"{}\", \"maker\": \"{}\"}}{}\n",
                esc(&i.uuid),
                esc(&i.category),
                slots.join(", "),
                rigs.join(", "),
                archives,
                esc(&i.tags),
                esc(&i.name),
                esc(&i.maker),
                if n + 1 == self.items.len() { "" } else { "," }
            ));
        }
        s.push_str("  ]\n}\n");
        s
    }
}

/// Zip index built from the depot's `OBJECTS-MAPPED/log.txt`.
///
/// One line per archive, named `<uuid>_<code>` — the same basenames as the
/// sharded files. Codes are variant indexes (`T031` is the most common, then
/// `T032`…), so a single catalogue item can have several archives; up to 39 in
/// the corpus, median 1 for clothing.
#[derive(Clone, Debug, Default)]
pub struct ZipIndex {
    pub by_uuid: std::collections::BTreeMap<String, Vec<String>>,
}

impl ZipIndex {
    /// Depot-relative path for a zip basename.
    ///
    /// Archives are sharded by the first hex character of the UUID:
    /// `OBJECTS-MAPPED/ARCHIVE/0/00000000-…_T031.zip`.
    pub fn path_for(&self, name: &str) -> String {
        let shard = name.chars().next().unwrap_or('0');
        format!("OBJECTS-MAPPED/ARCHIVE/{shard}/{name}.zip")
    }

    pub fn get(&self, uuid: &str) -> Option<&Vec<String>> {
        self.by_uuid.get(uuid)
    }

    pub fn len(&self) -> usize {
        self.by_uuid.values().map(|v| v.len()).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.by_uuid.is_empty()
    }
}

/// Parse `log.txt`: one `<uuid>_<code>` basename per line.
pub fn parse_zip_log(text: &str) -> ZipIndex {
    let mut idx = ZipIndex::default();
    for line in text.lines() {
        let name = line.trim();
        if name.is_empty() || !name.contains('_') {
            continue;
        }
        let uuid = name.split('_').next().unwrap_or("").to_string();
        idx.by_uuid.entry(uuid).or_default().push(name.to_string());
    }
    for v in idx.by_uuid.values_mut() {
        v.sort();
    }
    idx
}

fn esc(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            '\r' => o.push_str("\\r"),
            '\t' => o.push_str("\\t"),
            c if (c as u32) < 0x20 => o.push_str(&format!("\\u{:04x}", c as u32)),
            c => o.push(c),
        }
    }
    o
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"<?xml version="1.0"?>
<object_catalogue>
  <object uuid="00000000-00000000-00000000-0000000B">
    <targetable />
    <portable />
    <furniture>Appliance</furniture>
    <tags lang="en-GB">Bubble Machine</tags>
  </object>
  <object uuid="00000000-00000000-00000000-00010001">
    <clothing> Hair </clothing>
    <rigs>00000000-00000000-00000010-00000000</rigs>
    <tags lang="en-GB">Spiky</tags>
  </object>
  <object uuid="00000000-00000000-00000000-00010002">
    <clothing>Tors Legs Feet</clothing>
    <rigs>00000000-00000000-00000010-00000001</rigs>
  </object>
</object_catalogue>"#;

    #[test]
    fn parses_categories_slots_and_rigs() {
        let c = parse(SAMPLE).unwrap();
        assert_eq!(c.items.len(), 3);
        assert_eq!(c.items[0].category, "furniture");
        assert!(c.items[0].slots.is_empty());
        assert_eq!(c.items[0].tags, "Bubble Machine");

        assert_eq!(c.items[1].category, "clothing");
        assert_eq!(c.items[1].slots, vec!["Hair"]);
        assert_eq!(c.items[1].rigs.len(), 1);
        assert_eq!(c.items[1].tags, "Spiky");

        // Multi-slot coverage is expanded, not treated as one slot.
        assert_eq!(c.items[2].slots, vec!["Tors", "Legs", "Feet"]);
    }

    #[test]
    fn aggregates_match_the_items() {
        let c = parse(SAMPLE).unwrap();
        assert_eq!(c.by_category()[0], ("clothing".to_string(), 2));
        let slots = c.by_slot();
        assert!(slots.contains(&("Tors".to_string(), 1)));
        assert!(slots.contains(&("Hair".to_string(), 1)));
        assert_eq!(c.by_rig().len(), 2);
    }

    #[test]
    fn normalises_stray_spellings() {
        assert_eq!(normalize_slot("Torso"), Some("Tors"));
        assert_eq!(normalize_slot("hat"), Some("Hat"));
        assert_eq!(normalize_slot("HEADPHONES"), Some("HeadPhones"));
        assert_eq!(normalize_slot("nonsense"), None);
    }

    #[test]
    fn records_unknown_slot_tokens() {
        let xml = r#"<object_catalogue>
          <object uuid="u1"><clothing>Tors Wizardry</clothing></object>
        </object_catalogue>"#;
        let c = parse(xml).unwrap();
        assert_eq!(c.items[0].slots, vec!["Tors"]);
        assert_eq!(c.unknown_slots, vec!["Wizardry"]);
    }

    #[test]
    fn self_closing_category_is_detected() {
        // `<mini_game/>` arrives as Event::Empty, never as Start+Text. Missing it
        // dropped 1,063 real objects from the manifest.
        let xml = r#"<object_catalogue>
          <object uuid="u1"><targetable /><mini_game /></object>
        </object_catalogue>"#;
        let c = parse(xml).unwrap();
        assert_eq!(c.items[0].category, "mini_game");
    }

    #[test]
    fn race_is_surfaced_as_the_head_slot() {
        assert_eq!(normalize_slot("Race"), Some("Head"));
        assert_eq!(normalize_slot("race"), Some("Head"));
        assert!(SLOTS.contains(&"Head") && !SLOTS.contains(&"Race"));
    }

    /// The female head is catalogued under FacialHair; a female picker therefore
    /// had no head part at all. Both heads must come out as `Head`, named plainly.
    #[test]
    fn both_base_heads_become_the_head_slot() {
        let xml = r#"<objectdef>
          <object uuid="00000000-00000000-00000000-00090000">
            <clothing>Race</clothing>
            <rigs>00000000-00000000-00000010-00000000</rigs>
            <tags lang="en-GB">Caucasian</tags>
          </object>
          <object uuid="00000000-00000000-00000000-01090000">
            <clothing>FacialHair</clothing>
            <rigs>00000000-00000000-00000010-00000001</rigs>
            <tags lang="en-GB">Female01_Head_DATA</tags>
          </object>
          <object uuid="00000000-00000000-00000000-01100000">
            <clothing>FacialHair</clothing>
            <tags lang="en-GB">Goatee</tags>
          </object>
        </objectdef>"#;
        let mut c = parse(xml).unwrap();
        for u in [DEFAULT_MALE.head, DEFAULT_FEMALE.head] {
            let it = c.items.iter().find(|i| i.uuid == u).unwrap();
            assert_eq!(it.slots, vec!["Head"], "{u}");
            assert_eq!(it.name, "Default Head", "{u}");
        }
        // Real facial hair is left alone.
        let beard = c.items.iter().find(|i| i.uuid.ends_with("01100000")).unwrap();
        assert_eq!(beard.slots, vec!["FacialHair"]);

        // Applying psho.me names afterwards must not bring the ugly names back.
        let idx = parse_names(
            "00000000-00000000-00000000-01090000|k|k|Female01_Head_DATA||x|Sony||||\n",
        );
        c.apply_names(&idx);
        let f = c.items.iter().find(|i| i.uuid == DEFAULT_FEMALE.head).unwrap();
        assert_eq!(f.name, "Default Head");
        assert_eq!(f.slots, vec!["Head"]);
    }

    #[test]
    fn default_parts_cover_six_distinct_slots_per_gender() {
        for g in [crate::rig::Gender::Male, crate::rig::Gender::Female] {
            let d = defaults_for(g).all();
            let mut u: Vec<&str> = d.to_vec();
            u.sort_unstable();
            u.dedup();
            assert_eq!(u.len(), 6, "defaults must be distinct: {d:?}");
        }
        // The two genders share no default.
        for m in DEFAULT_MALE.all() {
            assert!(!DEFAULT_FEMALE.all().contains(&m), "{m}");
        }
    }

    #[test]
    fn tags_prefer_english_over_later_locales() {
        let xml = r#"<objectdef>
          <object uuid="00000000-00000000-00000000-00010001">
            <clothing>Hair</clothing>
            <tags lang="es-ES">punta</tags>
            <tags lang="en-GB">Spiky</tags>
            <tags lang="it-IT">appuntito</tags>
          </object>
        </objectdef>"#;
        let c = parse(xml).unwrap();
        assert_eq!(c.items[0].tags, "Spiky");
    }

    #[test]
    fn tags_fall_back_to_the_first_locale_when_no_english_exists() {
        let xml = r#"<objectdef>
          <object uuid="00000000-00000000-00000000-00010002">
            <clothing>Hair</clothing>
            <tags lang="es-ES">Corto</tags>
            <tags lang="fr-FR">Court</tags>
          </object>
        </objectdef>"#;
        let c = parse(xml).unwrap();
        assert_eq!(c.items[0].tags, "Corto");
    }

    #[test]
    fn tags_prefer_en_gb_when_both_english_locales_exist() {
        let xml = r#"<objectdef>
          <object uuid="00000000-00000000-00000000-00010003">
            <clothing>Hat</clothing>
            <tags lang="en-US">Color</tags>
            <tags lang="en-GB">Colour</tags>
          </object>
        </objectdef>"#;
        let c = parse(xml).unwrap();
        assert_eq!(c.items[0].tags, "Colour");
    }

    #[test]
    fn parse_names_reads_the_pipe_format() {
        let text = "\
uuid|kName|kDesc|Name|Desc|Category|Maker|HDK|RWRD|Res:6\n\
00000000-00000000-00000000-00010001|kName|kDesc|Spiky Hair|A spiky do.|Clothing/Male/Hair|Granzella Inc.|HDK_1.70|NOT-RWRD|Res:6\n\
bad line without pipes\n";
        let idx = parse_names(text);
        assert_eq!(idx.len(), 1);
        let e = idx.get("00000000-00000000-00000000-00010001").unwrap();
        assert_eq!(e.name, "Spiky Hair");
        assert_eq!(e.maker, "Granzella Inc.");
    }

    #[test]
    fn apply_names_is_case_insensitive_and_keeps_tags() {
        let mut c = parse(SAMPLE).unwrap();
        let idx = parse_names(
            "00000000-00000000-00000000-00010001|kName|kDesc|Spiky Hair||x|Maker A||||\n",
        );
        let filled = c.apply_names(&idx);
        assert_eq!(filled, 1);
        let it = c.items.iter().find(|i| i.uuid.ends_with("00010001")).unwrap();
        assert_eq!(it.name, "Spiky Hair");
        assert_eq!(it.maker, "Maker A");
        // The catalogue tag is untouched; the UI prefers the proper name.
        assert_eq!(it.tags, "Spiky");
    }

    #[test]
    fn json_always_carries_name_and_maker() {
        let c = parse(SAMPLE).unwrap();
        let j = c.to_json();
        assert!(j.contains("\"name\": \"\""), "unfilled names are still emitted");
        assert!(j.contains("\"maker\": \"\""));
    }

    #[test]
    fn zip_log_groups_variants_per_uuid() {
        let log = "00000000-00000000-00000000-00010001_T031\n\
                   00000000-00000000-00000000-00010001_T001\n\
                   B3768836-CD2F4DDA-B1C95EC4-BFDECD2F_T031\n";
        let idx = parse_zip_log(log);
        assert_eq!(idx.len(), 3);
        assert_eq!(idx.by_uuid.len(), 2);
        let v = idx.get("00000000-00000000-00000000-00010001").unwrap();
        assert_eq!(v, &vec![
            "00000000-00000000-00000000-00010001_T001".to_string(),
            "00000000-00000000-00000000-00010001_T031".to_string(),
        ]);
    }

    #[test]
    fn zip_paths_shard_on_the_first_hex_character() {
        let idx = parse_zip_log("0abc_T031\nbdef_T001\n");
        assert_eq!(
            idx.path_for("0abc_T031"),
            "OBJECTS-MAPPED/ARCHIVE/0/0abc_T031.zip"
        );
        assert_eq!(
            idx.path_for("bdef_T001"),
            "OBJECTS-MAPPED/ARCHIVE/b/bdef_T001.zip"
        );
    }

    #[test]
    fn manifest_with_index_reports_availability() {
        let c = parse(SAMPLE).unwrap();
        let idx = parse_zip_log("00000000-00000000-00000000-00010001_T031\n");
        let j = c.to_json_with(Some(&idx));
        assert!(j.contains("\"available\": 1,"));
        assert!(j.contains("\"archives\": 1,"));
        assert!(j.contains(
            "\"zips\": [\"OBJECTS-MAPPED/ARCHIVE/0/00000000-00000000-00000000-00010001_T031.zip\"]"
        ));
        // Items without an archive still carry an empty array.
        assert!(j.contains("\"zips\": []"));
    }

    #[test]
    fn json_is_structurally_sane() {
        let c = parse(SAMPLE).unwrap();
        let j = c.to_json();
        assert!(j.starts_with("{\n  \"count\": 3,"));
        assert!(j.contains("\"clothing\": 2,"));
        assert!(j.contains("\"Tors\": 1"));
        assert!(j.trim_end().ends_with('}'));
    }
}
