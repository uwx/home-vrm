//! PlayStation Home binary avatar settings (`.avtr`).
use crate::{bar::Bar, rig::Gender};

/// Decoded avatar settings. Control values are signed game units, not normalized.
/// Controls absent from the older format are `None`; their exact original words
/// remain available in `raw_controls`.
#[derive(Debug, Clone)]
pub struct AvatarPreset {
    /// Version from the `cust` block (140 for current-format controls).
    pub version: u32,
    pub gender: Option<Gender>,
    /// The original rig object identifier, formatted as four big-endian words.
    pub rig: String,
    pub clothing: Vec<String>,
    /// Collection object identifiers from `cltn`, distinct from clothing.
    pub collections: Vec<String>,
    pub controls: [Option<f32>; 107],
    /// Original big-endian control words, including their otherwise ignored high bytes.
    pub raw_controls: Vec<u32>,
}

fn take<'a>(data: &'a [u8], pos: &mut usize, n: usize) -> Result<&'a [u8], String> {
    let end = pos.checked_add(n).ok_or("avatar length overflow")?;
    let result = data.get(*pos..end).ok_or("truncated avatar block")?;
    *pos = end;
    Ok(result)
}
fn word(data: &[u8], pos: &mut usize) -> Result<u32, String> {
    Ok(u32::from_be_bytes(take(data, pos, 4)?.try_into().unwrap()))
}
fn object_id(data: &[u8], pos: &mut usize) -> Result<String, String> {
    let b = take(data, pos, 16)?;
    Ok(format!("{:08X}-{:08X}-{:08X}-{:08X}",
        u32::from_be_bytes(b[0..4].try_into().unwrap()), u32::from_be_bytes(b[4..8].try_into().unwrap()),
        u32::from_be_bytes(b[8..12].try_into().unwrap()), u32::from_be_bytes(b[12..16].try_into().unwrap())))
}
fn ids(data: &[u8], pos: &mut usize) -> Result<Vec<String>, String> {
    let count = word(data, pos)? as usize;
    if count > data.len().saturating_sub(*pos) / 16 { return Err("truncated avatar object list".into()); }
    (0..count).map(|_| object_id(data, pos)).collect()
}
fn next_tag(data: &[u8], pos: usize) -> bool {
    matches!(data.get(pos..pos.saturating_add(4)), Some(b"clot" | b"cust" | b"cltn" | b"arep" | b"endb"))
}

// Legacy color vectors initialized by the executable at 0x134ad0..0x1351b8.
// Values are data lifted from the binary, so `0.318` is a channel, not 1/pi.
#[allow(clippy::approx_constant)]
const LEGACY_COLORS: [[f32; 3]; 46] = [
    [0.7, 0.6, 0.4], [0.9, 0.8, 0.5], [0.3, 0.15, 0.1],
    [0.533, 0.289, 0.191], [0.05, 0.05, 0.05], [0.677, 0.306, 0.043],
    [0.7, 0.6, 0.3], [0.5, 0.1, 0.0], [0.394, 0.394, 0.394],
    [0.698, 0.698, 0.698], [0.8, 0.8, 0.8], [0.8, 0.05, 0.05],
    [0.7, 0.05, 0.6], [0.9, 0.279, 0.863], [0.05, 0.1, 0.6],
    [1.0, 0.0, 1.0],
    [0.749, 0.592, 0.475], [0.445, 0.318, 0.239], [0.745, 0.506, 0.549],
    [0.51, 0.522, 0.349], [0.668, 0.565, 0.655], [0.443, 0.212, 0.302],
    [0.98, 0.835, 0.588], [0.216, 0.263, 0.384], [0.475, 0.459, 0.467],
    [0.184, 0.184, 0.184], [1.0, 0.0, 1.0],
    [0.02, 0.02, 0.02], [0.129, 0.145, 0.388], [0.322, 0.196, 0.157],
    [0.0, 0.278, 0.267], [1.0, 0.0, 1.0],
    [0.851, 0.106, 0.306], [0.933, 0.388, 0.439], [0.816, 0.271, 0.475],
    [0.694, 0.286, 0.263], [1.0, 0.0, 1.0],
    [1.0, 0.529, 0.722], [0.871, 0.365, 0.271], [0.902, 0.0, 0.204],
    [0.961, 0.298, 0.482], [0.773, 0.004, 0.247], [0.525, 0.082, 0.204],
    [0.478, 0.184, 0.435], [0.463, 0.196, 0.145], [0.098, 0.039, 0.039],
];

impl AvatarPreset {
    pub fn parse(data: &[u8]) -> Result<Self, String> {
        let mut pos = 0;
        let mut rig = None;
        let mut clothing = Vec::new();
        let mut collections = Vec::new();
        let mut custom = None;
        loop {
            let tag = take(data, &mut pos, 4)?;
            if tag == b"endb" { break; }
            let version = word(data, &mut pos)?;
            match tag {
                b"clot" => {
                    if rig.is_some() { return Err("duplicate avatar clothing block".into()); }
                    rig = Some(object_id(data, &mut pos)?);
                    clothing = ids(data, &mut pos)?;
                }
                b"cltn" => collections = ids(data, &mut pos)?,
                b"arep" => {
                    let n = word(data, &mut pos)? as usize;
                    let bytes = n.checked_mul(20).ok_or("avatar replacement count overflow")?;
                    take(data, &mut pos, bytes)?;
                }
                b"cust" => {
                    if custom.is_some() { return Err("duplicate avatar customization block".into()); }
                    let count = if version == 140 {
                        // Fourteen shipped presets omit control 106 despite declaring version 140.
                        // Detect the following tag before consuming it as a control word.
                        let short_end = pos.checked_add(106 * 4).ok_or("avatar length overflow")?;
                        if next_tag(data, short_end) { 106 } else { 107 }
                    } else { 89 };
                    let mut raw = Vec::with_capacity(count);
                    for _ in 0..count { raw.push(word(data, &mut pos)?); }
                    let mut controls = [None; 107];
                    if version == 140 {
                        for (i, &v) in raw.iter().enumerate() { controls[i] = Some((v as u8 as i8) as f32); }
                    } else {
                        // 0x131f74 selects a vector; 0x1325e0 multiplies its
                        // channels by 255, truncates, and stores signed bytes.
                        // Invalid indices leave the initially zero vector intact.
                        for (i, &v) in raw.iter().enumerate() {
                            let palette = match i {
                                65 => Some((0, 15, 82)), 66 => Some((0, 15, 91)),
                                68 => Some((0, 15, 94)), 70 => Some((15, 11, 100)),
                                72 => Some((26, 5, 97)), 74 => Some((31, 5, 103)),
                                76 => Some((36, 10, 88)), _ => None,
                            };
                            if let Some((base, len, target)) = palette {
                                let index = v as u8 as i8;
                                let rgb = if index >= 0 && (index as usize) < len {
                                    LEGACY_COLORS[base + index as usize]
                                } else {
                                    [0.0; 3]
                                };
                                for (channel, value) in rgb.into_iter().enumerate() {
                                    controls[target + channel] = Some((value * 255.0) as u8 as i8 as f32);
                                }
                                continue;
                            }
                            let target = match i {
                                0..=64 => Some(i),
                                67 => Some(65), 69 => Some(66), 71 => Some(67),
                                73 => Some(68), 75 => Some(69), 77..=88 => Some(i - 7),
                                _ => None,
                            };
                            if let Some(target) = target { controls[target] = Some((v as u8 as i8) as f32); }
                        }
                    }
                    // The executable resets ethnicity control 106 when the first
                    // eight ethnicity weights sum above 99 or 106 is out of range.
                    if let Some(v) = controls[106] {
                        let sum: f32 = controls[1..=8].iter().flatten().sum();
                        if sum > 99.0 || !(0.0..=100.0).contains(&v) { controls[106] = Some(0.0); }
                    }
                    custom = Some((version, raw, controls));
                }
                _ => return Err(format!("unknown avatar block {:?}", String::from_utf8_lossy(tag))),
            }
        }
        let rig = rig.ok_or("avatar has no clothing block")?;
        let gender = match rig.as_str() {
            "00000000-00000000-00000010-00000000" => Some(Gender::Male),
            "00000000-00000000-00000010-00000001" => Some(Gender::Female),
            _ => None,
        };
        let (version, raw_controls, controls) = custom.ok_or("avatar has no customization block")?;
        Ok(Self { version, gender, rig, clothing, collections, controls, raw_controls })
    }
}

/// Load one of the 42 numbered presets from the user's own COREDATA.BAR.
pub fn load_preset(bar: &Bar, number: u8) -> Result<AvatarPreset, String> {
    if !(1..=42).contains(&number) { return Err(format!("preset number {number} is outside 1..=42")); }
    let path = format!("avatars/preset{number}.avtr");
    let bytes = bar.read(&path)?.ok_or_else(|| format!("{path} not found in BAR"))?;
    AvatarPreset::parse(&bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn block(version: u32, count: usize) -> Vec<u8> {
        let mut b = b"clot\0\0\0\0".to_vec();
        b.extend_from_slice(&[0; 11]); b.push(0x10); b.extend_from_slice(&[0; 4]);
        b.extend_from_slice(&0u32.to_be_bytes());
        b.extend_from_slice(b"cust"); b.extend_from_slice(&version.to_be_bytes());
        for i in 0..count { b.extend_from_slice(&(i as u32).to_be_bytes()); }
        b.extend_from_slice(b"cltn\0\0\0\0\0\0\0\0endb"); b
    }
    #[test] fn modern_short_does_not_consume_tag() {
        let p = AvatarPreset::parse(&block(140,106)).unwrap();
        assert_eq!(p.raw_controls.len(),106); assert_eq!(p.controls[105],Some(105.0)); assert_eq!(p.controls[106],None);
        assert!(p.collections.is_empty());
    }
    #[test] fn legacy_mapping_preserves_palette_indices() {
        let mut data = block(0,89);
        let cust = data.windows(4).position(|w| w == b"cust").unwrap();
        data[cust + 8 + 65 * 4..cust + 12 + 65 * 4].copy_from_slice(&0u32.to_be_bytes());
        let p = AvatarPreset::parse(&data).unwrap();
        assert_eq!(p.controls[64],Some(64.0)); assert_eq!(p.controls[65],Some(67.0));
        assert_eq!(p.controls[81],Some(88.0)); assert_eq!(&p.controls[82..85], &[Some(-78.0),Some(-103.0),Some(102.0)]);
        assert_eq!(p.raw_controls[65],0);
    }
    #[test] fn rejects_truncated_blocks() { let mut b = block(0,89); b.truncate(100); assert!(AvatarPreset::parse(&b).is_err()); }
}
