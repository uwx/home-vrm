//! Reader for unencrypted PlayStation Home BAR archives. Paths are stored as hashes.
use std::{collections::HashMap, fs, path::Path};

#[derive(Clone, Copy)]
struct Entry { offset: usize, size: usize, stored: usize, method: u32 }

/// An in-memory BAR archive. SBAR/encrypted entries are not supported.
pub struct Bar { data: Vec<u8>, entries: HashMap<u32, Entry>, flags: u32, name: Option<String> }

/// The game's case-insensitive, slash-normalized 32-bit path hash.
pub fn path_hash(path: &str) -> u32 {
    path.bytes().fold(0u32, |h, c| h.wrapping_mul(37).wrapping_add(if c == b'\\' { b'/' } else { c.to_ascii_lowercase() } as u32))
}

fn inflate(data: &[u8], raw: bool, max: usize) -> Result<Vec<u8>, String> {
    let result = if raw { miniz_oxide::inflate::decompress_to_vec_with_limit(data, max) }
        else { miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(data, max) };
    result.map_err(|e| format!("invalid deflate stream: {e:?}"))
}

impl Bar {
    pub fn open(path: impl AsRef<Path>) -> Result<Self, String> {
        let path = path.as_ref();
        let data = fs::read(path).map_err(|e| format!("read {}: {e}", path.display()))?;
        let mut bar = Self::parse(data)?;
        bar.name = path.file_name().and_then(|n| n.to_str()).map(str::to_string);
        Ok(bar)
    }

    /// The file name this archive was opened from, when it came from disk.
    /// Every entry hash, in no particular order. Needed to enumerate an archive
    /// whose entries have no stored paths.
    pub fn hashes(&self) -> Vec<u32> {
        self.entries.keys().copied().collect()
    }

    pub fn name(&self) -> Option<&str> {
        self.name.as_deref()
    }

    /// Read an entry by its stored hash. Textures are addressed this way when
    /// the archive keeps no path for them.
    pub fn read_hash(&self, hash: u32) -> Result<Option<Vec<u8>>, String> {
        let Some(e) = self.entries.get(&hash) else { return Ok(None) };
        let len = if e.stored == 0 { e.size } else { e.stored };
        let input = &self.data[e.offset..e.offset + len];
        if e.method == 3 { return Err("encrypted BAR entry is unsupported".into()); }
        let out = if e.stored == 0 { input.to_vec() } else { match e.method {
            0 => inflate(input, self.flags & 2 != 0, e.size)?,
            1 => input.to_vec(),
            2 => {
                let mut out = Vec::new(); let mut pos = 0;
                while pos < input.len() {
                    let h = input.get(pos..pos + 4).ok_or("truncated EdgeZLib chunk header")?;
                    let source = u16::from_be_bytes([h[0],h[1]]) as usize;
                    let stored = u16::from_be_bytes([h[2],h[3]]) as usize;
                    pos += 4;
                    let chunk = input.get(pos..pos + stored).ok_or("truncated EdgeZLib chunk")?;
                    if source == 0 || stored == 0 || out.len().checked_add(source).filter(|&n| n <= e.size).is_none() { return Err("invalid EdgeZLib chunk size".into()); }
                    if stored == source { out.extend_from_slice(chunk); } else {
                        let decoded = inflate(chunk, true, source)?;
                        if decoded.len() != source { return Err("EdgeZLib chunk size mismatch".into()); }
                        out.extend_from_slice(&decoded);
                    }
                    pos += stored;
                }
                out
            },
            3 => return Err("encrypted BAR entry is unsupported".into()),
            _ => unreachable!(),
        }};
        if out.len() != e.size { return Err(format!("BAR entry size mismatch: expected {}, got {}", e.size, out.len())); }
        Ok(Some(out))
    }

    pub fn parse(data: Vec<u8>) -> Result<Self, String> {
        if data.len() < 20 { return Err("truncated BAR header".into()); }
        let be = match &data[..4] { [0xad, 0xef, 0x17, 0xe1] => true, [0xe1, 0x17, 0xef, 0xad] => false, _ => return Err("not an unencrypted BAR".into()) };
        let word = |b: &[u8]| { let a: [u8; 4] = b.try_into().unwrap(); if be { u32::from_be_bytes(a) } else { u32::from_le_bytes(a) } };
        let flags = word(&data[4..8]) & 0xffff;
        if flags & !3 != 0 { return Err(format!("unsupported BAR flags {flags:#x}")); }
        let count = word(&data[16..20]) as usize;
        let table_len = count.checked_mul(16).ok_or("BAR table size overflow")?;
        let (table, base) = if flags & 1 != 0 {
            let len = word(data.get(20..24).ok_or("truncated BAR table header")?) as usize;
            let end = 24usize.checked_add(len).ok_or("BAR table size overflow")?;
            let compressed = data.get(24..end).ok_or("truncated compressed BAR table")?;
            let table = inflate(compressed, flags & 2 != 0, table_len)?;
            let base = end.checked_add(3).ok_or("BAR table size overflow")? & !3;
            (table, base)
        } else {
            let end = 20usize.checked_add(table_len).ok_or("BAR table size overflow")?;
            (data.get(20..end).ok_or("truncated BAR table")?.to_vec(), end)
        };
        if table.len() != table_len || base > data.len() { return Err("invalid BAR table size".into()); }
        let mut entries = HashMap::with_capacity(count);
        for row in table.chunks_exact(16) {
            let hash = word(&row[..4]); let packed = word(&row[4..8]);
            let size = word(&row[8..12]) as usize; let stored = word(&row[12..16]) as usize;
            let offset = base.checked_add((packed & !3) as usize).ok_or("BAR entry offset overflow")?;
            let len = if stored == 0 { size } else { stored };
            if offset.checked_add(len).filter(|&n| n <= data.len()).is_none() { return Err(format!("BAR entry {hash:08x} outside archive")); }
            if entries.insert(hash, Entry { offset, size, stored, method: packed & 3 }).is_some() { return Err(format!("duplicate BAR path hash {hash:08x}")); }
        }
        Ok(Self { data, entries, flags, name: None })
    }

    /// Read a path by hash, returning `None` when it is absent.
    pub fn read(&self, path: &str) -> Result<Option<Vec<u8>>, String> {
        let Some(e) = self.entries.get(&path_hash(path)) else { return Ok(None) };
        let len = if e.stored == 0 { e.size } else { e.stored };
        let input = &self.data[e.offset..e.offset + len];
        if e.method == 3 { return Err("encrypted BAR entry is unsupported".into()); }
        let out = if e.stored == 0 { input.to_vec() } else { match e.method {
            0 => inflate(input, self.flags & 2 != 0, e.size)?,
            1 => input.to_vec(),
            2 => {
                let mut out = Vec::new(); let mut pos = 0;
                while pos < input.len() {
                    let h = input.get(pos..pos + 4).ok_or("truncated EdgeZLib chunk header")?;
                    let source = u16::from_be_bytes([h[0],h[1]]) as usize;
                    let stored = u16::from_be_bytes([h[2],h[3]]) as usize;
                    pos += 4;
                    let chunk = input.get(pos..pos + stored).ok_or("truncated EdgeZLib chunk")?;
                    if source == 0 || stored == 0 || out.len().checked_add(source).filter(|&n| n <= e.size).is_none() { return Err("invalid EdgeZLib chunk size".into()); }
                    if stored == source { out.extend_from_slice(chunk); } else {
                        let decoded = inflate(chunk, true, source)?;
                        if decoded.len() != source { return Err("EdgeZLib chunk size mismatch".into()); }
                        out.extend_from_slice(&decoded);
                    }
                    pos += stored;
                }
                out
            },
            3 => return Err("encrypted BAR entry is unsupported".into()),
            _ => unreachable!(),
        }};
        if out.len() != e.size { return Err(format!("BAR entry size mismatch: expected {}, got {}", e.size, out.len())); }
        Ok(Some(out))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn stored_both_endians_and_hash() {
        for be in [true, false] {
            let w = |n: u32| if be { n.to_be_bytes() } else { n.to_le_bytes() };
            let mut b = Vec::new();
            for n in [0xadef17e1, 0x10000, 0, 0, 1, path_hash("avatars/preset1.avtr"), 1, 3, 3] { b.extend(w(n)); }
            b.extend(b"abc");
            let bar = Bar::parse(b).unwrap();
            assert_eq!(bar.read("AVATARS\\PRESET1.AVTR").unwrap().unwrap(), b"abc");
            assert!(bar.read("missing").unwrap().is_none());
        }
    }
    #[test] fn rejects_truncated_archive() { assert!(Bar::parse(vec![0; 20]).is_err()); }
}
