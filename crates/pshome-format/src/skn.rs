//! `SK08` skeleton decoding.
//!
//! Layout, verified against two retail skeletons and one 9-bone prop skeleton:
//!
//! ```text
//! off  size  field
//!   0     4  magic "SK08"
//!   4     4  skeleton id (u32 BE) -- equal to the MDL material `skel` field
//!   8     4  bone count (u32 BE)
//!  12     4  header length, always 36
//!  16     4  transform block start (u32 BE)
//!  20     4  name table offset (u32 BE)
//!  36   ...  hierarchy block: 8 bytes per bone (parent/child bookkeeping)
//!  ..   ...  transform block: 48 bytes per bone
//!  ..   ...  name-hash table
//! ```
//!
//! Transform record (48 bytes, big-endian f32 x 12):
//!
//! ```text
//!  +0   16 bytes  constant {1,1,1,1} in every bone observed
//! +16   16 bytes  rotation, unit quaternion (x, y, z, w)
//! +32   12 bytes  translation, parent-relative (metres)
//! +44    4 bytes  constant 1.0
//! ```
//!
//! The final record is stored 4 bytes short: its trailing 1.0f is omitted, so a
//! record needs 44 usable bytes, not 48. That yields the structural invariant
//!
//! ```text
//! name_offset == transform_start + (bones - 1) * 48 + 44
//! ```
//!
//! which holds for 81-bone avatars (36 + 648, 688, 4572) and for a 9-bone prop
//! skeleton (36, 112, 540). `parse` enforces it, so a misread header fails loudly.

const MAGIC: &[u8; 4] = b"SK08";
const HEADER_LEN: usize = 36;
const RECORD_STRIDE: usize = 48;
const RECORD_USABLE: usize = 44;
const QUAT_OFF: usize = 16;
const TRANS_OFF: usize = 32;
const QUAT_UNIT_TOLERANCE: f32 = 1e-3;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BoneXform {
    /// Unit quaternion as (x, y, z, w).
    pub rot: [f32; 4],
    /// Parent-relative translation in metres.
    pub trans: [f32; 3],
    /// Parent-relative scale. `SK08` stores none, so it is always 1 on load; the
    /// facial expression set writes it (joint scale handles), and it has to reach
    /// the world matrix because a helper joint's effect comes from scaling its
    /// children's offsets, not its own position.
    pub scale: [f32; 3],
}

#[derive(Clone, Debug)]
pub struct Skeleton {
    pub id: u32,
    pub bones: Vec<BoneXform>,
}

#[derive(Debug, PartialEq)]
pub enum SknError {
    TooShort { have: usize, need: usize },
    BadMagic([u8; 4]),
    BadHeaderLen(u32),
    BoneCountMismatch { header: u32, rig: usize },
    /// `name_offset` did not equal `transform_start + (n-1)*48 + 44`.
    LayoutMismatch { xform_start: u32, name_offset: u32, expected: u32 },
    ZeroBones,
    Truncated { need: usize, have: usize },
    NonUnitQuaternion { bone: usize, norm: f32 },
    /// Skeleton id does not match the rig table. Bone count agreeing is not
    /// enough — non-avatar 81-bone rigs exist and compose plausibly.
    ForeignRig { found: u32, expected: u32 },
}

impl std::fmt::Display for SknError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SknError::TooShort { have, need } => write!(f, "file is {have} bytes, need at least {need}"),
            SknError::BadMagic(m) => write!(f, "bad magic {m:?}, expected b\"SK08\""),
            SknError::BadHeaderLen(l) => write!(f, "header length {l}, expected {HEADER_LEN}"),
            SknError::BoneCountMismatch { header, rig } => {
                write!(f, "file declares {header} bones but rig has {rig}")
            }
            SknError::LayoutMismatch { xform_start, name_offset, expected } => write!(
                f,
                "layout invariant failed: name_offset={name_offset} but expected {expected} (xform_start={xform_start})"
            ),
            SknError::ZeroBones => write!(f, "bone count is zero"),
            SknError::Truncated { need, have } => write!(f, "truncated: need {need} bytes, have {have}"),
            SknError::NonUnitQuaternion { bone, norm } => {
                write!(f, "bone {bone} quaternion norm {norm} is not unit")
            }
            SknError::ForeignRig { found, expected } => write!(
                f,
                "skeleton id 0x{found:08X} does not match rig 0x{expected:08X}"
            ),
        }
    }
}

impl std::error::Error for SknError {}

fn u32_at(b: &[u8], off: usize) -> u32 {
    u32::from_be_bytes([b[off], b[off + 1], b[off + 2], b[off + 3]])
}

fn f32_at(b: &[u8], off: usize) -> f32 {
    f32::from_be_bytes([b[off], b[off + 1], b[off + 2], b[off + 3]])
}

/// Read just the skeleton id, without decoding bones.
pub fn header_id(bytes: &[u8]) -> Result<u32, SknError> {
    if bytes.len() < 8 {
        return Err(SknError::TooShort { have: bytes.len(), need: 8 });
    }
    let mut magic = [0u8; 4];
    magic.copy_from_slice(&bytes[0..4]);
    if &magic != MAGIC {
        return Err(SknError::BadMagic(magic));
    }
    Ok(u32_at(bytes, 4))
}

/// Parse a `SK08` skeleton. Does not require an expected bone count;
/// use [`parse_with_rig`] to also validate the count against a rig table.
pub fn parse(bytes: &[u8]) -> Result<Skeleton, SknError> {
    if bytes.len() < HEADER_LEN {
        return Err(SknError::TooShort { have: bytes.len(), need: HEADER_LEN });
    }
    let mut magic = [0u8; 4];
    magic.copy_from_slice(&bytes[0..4]);
    if &magic != MAGIC {
        return Err(SknError::BadMagic(magic));
    }

    let id = u32_at(bytes, 4);
    let bone_count = u32_at(bytes, 8);
    let header_len = u32_at(bytes, 12);
    let xform_start = u32_at(bytes, 16);
    let name_offset = u32_at(bytes, 20);

    if header_len as usize != HEADER_LEN {
        return Err(SknError::BadHeaderLen(header_len));
    }
    if bone_count == 0 {
        return Err(SknError::ZeroBones);
    }

    let n = bone_count as usize;
    let ups = xform_start as usize;
    if ups < HEADER_LEN {
        return Err(SknError::LayoutMismatch {
            xform_start,
            name_offset,
            expected: HEADER_LEN as u32,
        });
    }

    let expected_name_offset = ups + (n - 1) * RECORD_STRIDE + RECORD_USABLE;
    if expected_name_offset != name_offset as usize {
        return Err(SknError::LayoutMismatch {
            xform_start,
            name_offset,
            expected: expected_name_offset as u32,
        });
    }

    let need = ups + (n - 1) * RECORD_STRIDE + RECORD_USABLE;
    if bytes.len() < need {
        return Err(SknError::Truncated { need, have: bytes.len() });
    }

    let mut bones = Vec::with_capacity(n);
    for i in 0..n {
        let base = ups + i * RECORD_STRIDE;
        let rot = [
            f32_at(bytes, base + QUAT_OFF),
            f32_at(bytes, base + QUAT_OFF + 4),
            f32_at(bytes, base + QUAT_OFF + 8),
            f32_at(bytes, base + QUAT_OFF + 12),
        ];
        let norm = (rot[0] * rot[0] + rot[1] * rot[1] + rot[2] * rot[2] + rot[3] * rot[3]).sqrt();
        if (norm - 1.0).abs() > QUAT_UNIT_TOLERANCE {
            return Err(SknError::NonUnitQuaternion { bone: i, norm });
        }
        let trans = [
            f32_at(bytes, base + TRANS_OFF),
            f32_at(bytes, base + TRANS_OFF + 4),
            f32_at(bytes, base + TRANS_OFF + 8),
        ];
        bones.push(BoneXform { rot, trans, scale: [1.0; 3] });
    }

    Ok(Skeleton { id, bones })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Build a synthetic `SK08` with `n` bones, identity rotations and
    /// monotonically increasing translations along +Y.
    fn synth(n: usize, id: u32) -> Vec<u8> {
        assert!(n >= 1);
        let xform = HEADER_LEN;
        let name_off = xform + (n - 1) * RECORD_STRIDE + RECORD_USABLE;
        let mut v = vec![0u8; name_off];
        v[0..4].copy_from_slice(MAGIC);
        v[4..8].copy_from_slice(&id.to_be_bytes());
        v[8..12].copy_from_slice(&(n as u32).to_be_bytes());
        v[12..16].copy_from_slice(&(HEADER_LEN as u32).to_be_bytes());
        v[16..20].copy_from_slice(&(xform as u32).to_be_bytes());
        v[20..24].copy_from_slice(&(name_off as u32).to_be_bytes());
        for i in 0..n {
            let b = xform + i * RECORD_STRIDE;
            for k in 0..4 {
                let o = b + k * 4;
                v[o..o + 4].copy_from_slice(&1.0f32.to_be_bytes());
            }
            let q = [0.0f32, 0.0, 0.0, 1.0];
            for (k, val) in q.iter().enumerate() {
                let o = b + QUAT_OFF + k * 4;
                v[o..o + 4].copy_from_slice(&val.to_be_bytes());
            }
            let t = [0.0f32, i as f32, 0.0];
            for (k, val) in t.iter().enumerate() {
                let o = b + TRANS_OFF + k * 4;
                v[o..o + 4].copy_from_slice(&val.to_be_bytes());
            }
        }
        v
    }

    #[test]
    fn parses_synthetic_skeleton() {
        let sk = parse(&synth(3, 0xABCD1234)).unwrap();
        assert_eq!(sk.id, 0xABCD1234);
        assert_eq!(sk.bones.len(), 3);
        assert_eq!(sk.bones[2].trans, [0.0, 2.0, 0.0]);
        assert_eq!(sk.bones[0].rot, [0.0, 0.0, 0.0, 1.0]);
    }

    #[test]
    fn single_bone_is_allowed() {
        let sk = parse(&synth(1, 1)).unwrap();
        assert_eq!(sk.bones.len(), 1);
    }

    #[test]
    fn rejects_bad_magic() {
        let mut v = synth(2, 1);
        v[0] = b'X';
        assert!(matches!(parse(&v), Err(SknError::BadMagic(_))));
    }

    #[test]
    fn rejects_short_file() {
        assert!(matches!(parse(&[0u8; 4]), Err(SknError::TooShort { .. })));
        // Long enough for a header, wrong magic.
        let bad = [b'X'; 40];
        assert!(matches!(parse(&bad), Err(SknError::BadMagic(_))));
    }

    #[test]
    fn rejects_layout_mismatch() {
        let mut v = synth(4, 1);
        // name_offset no longer matches transform_start + (n-1)*48 + 44
        v[20..24].copy_from_slice(&9999u32.to_be_bytes());
        assert!(matches!(parse(&v), Err(SknError::LayoutMismatch { .. })));
    }

    #[test]
    fn rejects_truncated_body() {
        let mut v = synth(4, 1);
        let name_off = u32::from_be_bytes([v[20], v[21], v[22], v[23]]) as usize;
        v[20..24].copy_from_slice(&(name_off as u32).to_be_bytes());
        v.truncate(name_off - 8);
        // Still lays out correctly by header, but is short on data.
        assert!(parse(&v).is_err());
    }

    #[test]
    fn rejects_non_unit_quaternion() {
        let mut v = synth(2, 1);
        let o = HEADER_LEN + QUAT_OFF;
        v[o..o + 4].copy_from_slice(&5.0f32.to_be_bytes());
        match parse(&v) {
            Err(SknError::NonUnitQuaternion { bone, .. }) => assert_eq!(bone, 0),
            other => panic!("expected NonUnitQuaternion, got {other:?}"),
        }
    }

    #[test]
    fn header_id_reads_without_decoding() {
        let v = synth(5, 0xDEADBEEF);
        assert_eq!(header_id(&v).unwrap(), 0xDEADBEEF);
        assert_eq!(header_id(&v[..60]).unwrap(), 0xDEADBEEF);
    }

    #[test]
    fn foreign_rig_is_rejected_even_when_bone_count_matches() {
        // Rig with a deliberately wrong id but the right bone count.
        let mut rig = crate::rig::FEMALE;
        rig.avatar_id = 0x0000_0001;
        let v = synth(81, 0xDEAD_BEEF);
        match parse_with_rig(&v, &rig) {
            Err(SknError::ForeignRig { found, expected }) => {
                assert_eq!(found, 0xDEAD_BEEF);
                assert_eq!(expected, 1);
            }
            other => panic!("expected ForeignRig, got {other:?}"),
        }
    }

    #[test]
    fn matching_rig_parses() {
        let rig = crate::rig::FEMALE;
        let v = synth(81, rig.avatar_id);
        let sk = parse_with_rig(&v, &rig).unwrap();
        assert_eq!(sk.bones.len(), 81);
    }
}

/// Parse, then verify the skeleton id and bone count against a rig table.
///
/// The id check is load-bearing: several distinct 81-bone rigs exist in the
/// corpus, and composing one against the wrong table yields a skeleton that
/// looks correct at the hips, spine and limbs while the helper and finger
/// joints are silently wrong.
pub fn parse_with_rig(bytes: &[u8], rig: &crate::rig::Rig) -> Result<Skeleton, SknError> {
    let sk = parse(bytes)?;
    if sk.id != rig.avatar_id {
        return Err(SknError::ForeignRig { found: sk.id, expected: rig.avatar_id });
    }
    if sk.bones.len() != rig.bones.len() {
        return Err(SknError::BoneCountMismatch {
            header: sk.bones.len() as u32,
            rig: rig.bones.len(),
        });
    }
    Ok(sk)
}
