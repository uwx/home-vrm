//! `HM` / `MR04` model decoding.
//!
//! Verified against `FEMALE01_FULLBODYSUIT_HOSTESSSET.MDL` (5 elements, 5,812
//! vertices, 13,086 indices) and cross-checked against an independent Python
//! implementation used during format discovery.
//!
//! All integers are big-endian. The file is a tree of offset-relative
//! sub-tables: a `u32` holds a byte offset *from the position just after that
//! `u32`, so readers are cursors over the whole buffer rather than slices.
//!
//! Vertex data is interleaved at `vertex_stride` and de-interleaved per stream.
//! Attribute semantics are 32-bit name hashes; see [`attr`]. A typical skinned
//! avatar element at stride 44:
//!
//! ```text
//! offset  type          components  semantic
//!      0  f32           3           IN.position
//!     12  f32           2           IN.texCoord
//!     20  s16 normalized 4          IN.tangent
//!     28  s16 normalized 4          IN.normal
//!     36  x11y11z10     3           IN.blendWeights
//!     40  u8            4           IN.blendIndices
//! ```
//!
//! Note the asymmetry: **4 bone indices but only 3 weights**. The fourth index
//! carries no weight and must be dropped (or zero-weighted) on export.

/// Attribute name hashes, recovered from `Home.Model.Load.dll`'s name table.
pub mod attr {
    pub const POSITION: u32 = 0xD0333C_C7;
    pub const NORMAL: u32 = 0x5815_0554;
    pub const TEXCOORD: u32 = 0x8D93_833B;
    pub const TANGENT: u32 = 0x3D00_C784;
    pub const BLEND_INDICES: u32 = 0x6C90_458C;
    pub const BLEND_WEIGHTS: u32 = 0x7675_2DAF;
    pub const BLEND_COLOUR: u32 = 0xF4C7_9C95;
    pub const ICE: u32 = 0xF54A_66C1;
    pub const LOM: u32 = 0x51EF_6314;
    pub const RAD0: u32 = 0x57C8_BD5D;
    pub const RAD1: u32 = 0x20CF_8DCB;
    pub const RAD2: u32 = 0xB9C6_DC71;
}

/// Vertex component encodings (`type` byte in a stream descriptor).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ComponentType {
    /// `s16` normalized by 32767.
    SignedShortNormalized,
    Float32,
    HalfFloat,
    UnsignedByteNormalized,
    SignedShort,
    /// Packed 11:11:10 normalized, decoded to 3 components per element.
    X11Y11Z10Normalized,
    UnsignedByte,
}

impl ComponentType {
    fn from_u8(v: u8) -> Result<Self, MdlError> {
        Ok(match v {
            1 => Self::SignedShortNormalized,
            2 => Self::Float32,
            3 => Self::HalfFloat,
            4 => Self::UnsignedByteNormalized,
            5 => Self::SignedShort,
            6 => Self::X11Y11Z10Normalized,
            7 => Self::UnsignedByte,
            other => return Err(MdlError::Bad(format!("unknown component type {other}"))),
        })
    }

    /// Values emitted per element, which is *not* the `size` byte for packed types.
    pub fn components(self) -> usize {
        match self {
            Self::X11Y11Z10Normalized => 3,
            _ => 0, // caller uses the declared size
        }
    }

    pub fn byte_width(self) -> usize {
        match self {
            Self::Float32 => 4,
            Self::HalfFloat | Self::SignedShort | Self::SignedShortNormalized => 2,
            Self::UnsignedByte | Self::UnsignedByteNormalized => 1,
            Self::X11Y11Z10Normalized => 4,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Stream {
    pub name_hash: u32,
    pub offset: u8,
    pub component: ComponentType,
    /// Declared component count; for packed types the decoded length differs.
    pub size: u8,
    pub normalized: bool,
    /// De-interleaved values, `components_per_vertex * num_vertices` long.
    pub data: Vec<f32>,
}

impl Stream {
    pub fn components_per_vertex(&self) -> usize {
        match self.component {
            ComponentType::X11Y11Z10Normalized => 3,
            _ => self.size as usize,
        }
    }
}

/// Blend targets known by name.
///
/// The hash is [`crate::object::name_hash`] of the lower-case name. Names were
/// recovered by hashing candidates against the head and body models; only a
/// match is listed. `fatshape`/`thinshape` are also named in the executable. The
/// head carries 55 distinct targets, so most are still anonymous (see README).
pub mod blend {
    use crate::object::name_hash;

    pub const KNOWN: &[&str] = &[
        "fatshape",
        "thinshape",
        "jawopen",
        "jawout",
        "jawin",
        "jawleft",
        "jawright",
        "blink_l",
        "blink_r",
        "lipsdepth_l",
        "lipsdepth_r",
        "lipsfullness_up",
        "lipsfullness_down",
    ];

    /// Body width: every clothing and skin piece carries these two.
    pub fn fatshape() -> u32 {
        name_hash("fatshape")
    }
    pub fn thinshape() -> u32 {
        name_hash("thinshape")
    }

    /// The name of a target, if it is one we have identified.
    pub fn name_of(hash: u32) -> Option<&'static str> {
        KNOWN.iter().copied().find(|n| name_hash(n) == hash)
    }
}

#[derive(Clone, Debug)]
pub struct Element {
    pub name_hash: u32,
    pub primitive_type: u32,
    pub indices: Vec<u16>,
    pub num_vertices: u32,
    pub vertex_stride: u32,
    pub streams: Vec<Stream>,
    pub material_hash: u32,
    pub flags: u32,
    /// Set when several models are merged into one: the material index to use
    /// directly, instead of resolving `material_hash` against a material list
    /// that now spans multiple sources.
    pub explicit_material: Option<usize>,
    /// Morph targets, in blend-index order. Empty for most models: the body pieces
    /// carry `fatshape`/`thinshape`, the head its expressions and face types.
    pub blend: Vec<BlendTarget>,
}

/// A sparse vertex morph: position deltas, in metres, for some of the element's
/// vertices, identified by [`crate::object::name_hash`] of the target's name.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct BlendTarget {
    pub name_hash: u32,
    /// `(vertex index, delta)`.
    pub deltas: Vec<(u32, [f32; 3])>,
}

impl Element {
    pub fn stream(&self, name_hash: u32) -> Option<&Stream> {
        self.streams.iter().find(|s| s.name_hash == name_hash)
    }

    /// Convert the element's index buffer to a flat triangle list.
    ///
    /// `primitive_type` 6 is a triangle strip: consecutive triples form
    /// triangles with the winding flipped on odd steps, and strips are stitched
    /// with degenerate triangles that must be discarded. Verified visually —
    /// naive "every 3 indices is a triangle" interpretation yields a garbled
    /// mesh because 42% of the triples are degenerate stitches.
    ///
    /// Returns `None` for topologies other than the strip.
    pub fn triangles(&self) -> Option<Vec<u16>> {
        if self.primitive_type != 6 {
            return None;
        }
        let idx = &self.indices;
        let mut out = Vec::with_capacity(idx.len() * 3);
        for t in 0..idx.len().saturating_sub(2) {
            let (mut a, mut b, c) = (idx[t], idx[t + 1], idx[t + 2]);
            if t & 1 == 1 {
                std::mem::swap(&mut a, &mut b);
            }
            if a == b || b == c || a == c {
                continue;
            }
            out.extend_from_slice(&[a, b, c]);
        }
        Some(out)
    }

    /// Number of triangles after strip expansion, or `None` for other topologies.
    pub fn triangle_count(&self) -> Option<usize> {
        self.triangles().map(|t| t.len() / 3)
    }
}

#[derive(Clone, Debug)]
pub struct Texture {
    pub filename: String,
    pub wrap_bits: u32,
    pub border_colour: u32,
    pub lod_min: f32,
    pub lod_max: f32,
    pub lod_bias: f32,
}

#[derive(Clone, Debug)]
pub struct Material {
    pub filename: String,
    pub material_hash: u32,
    pub instance_hash: u32,
    pub constant_hashes: Vec<u32>,
    pub constant_data: Vec<f32>,
    pub texture_hashes: Vec<u32>,
    pub textures: Vec<Texture>,
    pub render_state_bits: u32,
    pub src_blend: u16,
    pub dst_blend: u16,
    pub alpha_test_func: u32,
    pub alpha_test_ref: f32,
}

#[derive(Clone, Debug)]
pub struct Mdl {
    pub version: u16,
    /// Skeleton id, matched against `SK08`'s id.
    pub skeleton_id: u32,
    pub joint_count: u32,
    pub elements: Vec<Element>,
    pub materials: Vec<Material>,
    pub bound: [f32; 4],
    pub lod: u32,
}

#[derive(Debug)]
pub enum MdlError {
    TooShort,
    BadMagic([u8; 4]),
    Bad(String),
    OutOfRange { at: usize, need: usize, len: usize },
}

impl std::fmt::Display for MdlError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            MdlError::TooShort => write!(f, "file too short"),
            MdlError::BadMagic(m) => write!(f, "bad magic {m:?}"),
            MdlError::Bad(s) => write!(f, "{s}"),
            MdlError::OutOfRange { at, need, len } => {
                write!(f, "read of {need} bytes at {at} exceeds file length {len}")
            }
        }
    }
}

impl std::error::Error for MdlError {}

struct Cursor<'a> {
    d: &'a [u8],
    pos: usize,
}

impl<'a> Cursor<'a> {
    fn new(d: &'a [u8], pos: usize) -> Self {
        Self { d, pos }
    }

    fn need(&self, n: usize) -> Result<(), MdlError> {
        if self.pos + n > self.d.len() {
            return Err(MdlError::OutOfRange { at: self.pos, need: n, len: self.d.len() });
        }
        Ok(())
    }

    fn u8(&mut self) -> Result<u8, MdlError> {
        self.need(1)?;
        let v = self.d[self.pos];
        self.pos += 1;
        Ok(v)
    }

    fn u16(&mut self) -> Result<u16, MdlError> {
        self.need(2)?;
        let v = u16::from_be_bytes([self.d[self.pos], self.d[self.pos + 1]]);
        self.pos += 2;
        Ok(v)
    }

    fn i16(&mut self) -> Result<i16, MdlError> {
        Ok(self.u16()? as i16)
    }

    fn u32(&mut self) -> Result<u32, MdlError> {
        self.need(4)?;
        let v = u32::from_be_bytes([
            self.d[self.pos],
            self.d[self.pos + 1],
            self.d[self.pos + 2],
            self.d[self.pos + 3],
        ]);
        self.pos += 4;
        Ok(v)
    }

    fn i32(&mut self) -> Result<i32, MdlError> {
        Ok(self.u32()? as i32)
    }

    fn f32(&mut self) -> Result<f32, MdlError> {
        Ok(f32::from_bits(self.u32()?))
    }

    /// Read a `u32` byte offset and return an absolute position.
    ///
    /// The offset is relative to the **start** of the `u32` itself, not the
    /// position after it. This is load-bearing: treating it as relative-to-after
    /// desynchronises every nested table by 4 bytes and yields garbage stream
    /// descriptors.
    fn off(&mut self) -> Result<usize, MdlError> {
        let start = self.pos;
        let rel = self.u32()? as usize;
        start.checked_add(rel).ok_or(MdlError::TooShort)
    }

    fn str(&mut self) -> Result<String, MdlError> {
        let start = self.pos;
        while self.pos < self.d.len() && self.d[self.pos] != 0 {
            self.pos += 1;
        }
        if self.pos >= self.d.len() {
            return Err(MdlError::Bad("unterminated string".into()));
        }
        let s = String::from_utf8_lossy(&self.d[start..self.pos]).into_owned();
        self.pos += 1; // NUL
        Ok(s)
    }
}

fn half_to_f32(h: u16) -> f32 {
    let sign = (h >> 15) & 1;
    let exp = (h >> 10) & 0x1f;
    let mant = h & 0x3ff;
    let v = if exp == 0 {
        // subnormal
        (mant as f32) * 2f32.powi(-24)
    } else if exp == 0x1f {
        if mant == 0 { f32::INFINITY } else { f32::NAN }
    } else {
        (1.0 + mant as f32 / 1024.0) * 2f32.powi(exp as i32 - 15)
    };
    if sign == 1 { -v } else { v }
}

fn decode_x11y11z10(v: i32) -> [f32; 3] {
    let x = ((v << 21) as u32 >> 21) as i32;
    let y = ((v << 10) as u32 >> 21) as i32;
    let z = ((v >> 22) & 0x3ff) as i32;
    let s = |c: i32, bias: i32| {
        if c > bias { (c - (bias + 1) * 2) as f32 / 1023.0 } else { c as f32 / 1023.0 }
    };
    [s(x, 1023), s(y, 1023), s(z, 1023)]
}

fn read_vertex_data(
    d: &[u8],
    base: usize,
    stream: &Stream,
    num_vertices: u32,
    stride: u32,
) -> Result<Vec<f32>, MdlError> {
    let comps = stream.components_per_vertex();
    // Elements read per vertex. A packed 11:11:10 word is one element that
    // expands to three components, so it must not be looped three times.
    let units = match stream.component {
        ComponentType::X11Y11Z10Normalized => 1,
        _ => stream.size as usize,
    };
    let mut out = Vec::with_capacity(comps * num_vertices as usize);
    let w = stream.component.byte_width();
    for i in 0..num_vertices as usize {
        let mut p = base + i * stride as usize + stream.offset as usize;
        for _ in 0..units {
            if p + w > d.len() {
                return Err(MdlError::OutOfRange { at: p, need: w, len: d.len() });
            }
            let v = match stream.component {
                ComponentType::SignedShortNormalized => {
                    let s = i16::from_be_bytes([d[p], d[p + 1]]);
                    p += 2;
                    s as f32 / 32767.0
                }
                ComponentType::Float32 => {
                    let f = f32::from_bits(u32::from_be_bytes([d[p], d[p + 1], d[p + 2], d[p + 3]]));
                    p += 4;
                    f
                }
                ComponentType::HalfFloat => {
                    let f = half_to_f32(u16::from_be_bytes([d[p], d[p + 1]]));
                    p += 2;
                    f
                }
                ComponentType::UnsignedByteNormalized => {
                    let b = d[p];
                    p += 1;
                    b as f32 / 255.0
                }
                ComponentType::SignedShort => {
                    let s = i16::from_be_bytes([d[p], d[p + 1]]);
                    p += 2;
                    s as f32
                }
                ComponentType::X11Y11Z10Normalized => {
                    let v = i32::from_be_bytes([d[p], d[p + 1], d[p + 2], d[p + 3]]);
                    p += 4;
                    out.extend_from_slice(&decode_x11y11z10(v));
                    continue;
                }
                ComponentType::UnsignedByte => {
                    let b = d[p];
                    p += 1;
                    b as f32
                }
            };
            out.push(v);
        }
    }
    Ok(out)
}

fn parse_element(c: &mut Cursor<'_>) -> Result<Element, MdlError> {
    let name_hash = c.u32()?;
    let primitive_type = c.u32()?;

    let index_count = c.i32()?;
    if index_count < 0 {
        return Err(MdlError::Bad(format!("negative index count {index_count}")));
    }
    let index_at = c.off()?;
    let mut ic = Cursor::new(c.d, index_at);
    let mut indices = Vec::with_capacity(index_count as usize);
    for _ in 0..index_count {
        indices.push(ic.u16()?);
    }

    let num_vertices = c.u32()?;
    let vertex_stride = c.u32()?;

    let vertex_base = c.off()?;
    let stream_count = c.i32()?;
    if stream_count < 0 {
        return Err(MdlError::Bad(format!("negative stream count {stream_count}")));
    }
    let stream_at = c.off()?;
    let mut sc = Cursor::new(c.d, stream_at);

    let mut streams = Vec::with_capacity(stream_count as usize);
    for _ in 0..stream_count {
        let name_hash = sc.u32()?;
        let offset = sc.u8()?;
        let component = ComponentType::from_u8(sc.u8()?)?;
        let size = sc.u8()?;
        let normalized = sc.u8()? != 0;
        let mut s = Stream {
            name_hash,
            offset,
            component,
            size,
            normalized,
            data: Vec::new(),
        };
        s.data = read_vertex_data(c.d, vertex_base, &s, num_vertices, vertex_stride)?;
        streams.push(s);
    }

    // material hash lives in a nested table
    let b3_at = c.off()?;
    let mut b3 = Cursor::new(c.d, b3_at);
    let _ = b3.off()?; // skip an offset field
    let _ = b3.u32()?;
    let material_hash = b3.u32()?;

    let blend_count = c.i32()?;
    let blend_targets_at = c.off()?;
    let blend_shape_at = c.off()?;
    let flags = c.u32()?;
    let _ = c.off()?;
    let _end_lod = c.i16()?;
    let _ = c.u16()?;
    let _ = c.off()?;
    let _ = c.u32()?;
    let _ = c.off()?;

    // Lenient: a malformed morph block must not cost the model its geometry. The
    // real-file tests assert the face and clothing morphs decode.
    let blend = parse_blend(c.d, blend_count, blend_targets_at, blend_shape_at).unwrap_or_default();

    Ok(Element {
        name_hash,
        primitive_type,
        indices,
        num_vertices,
        vertex_stride,
        streams,
        material_hash,
        flags,
        explicit_material: None,
        blend,
    })
}

/// Decode an element's blend shapes: a `(name hash, index)` table, and a block of
/// one sparse position-delta stream per target.
///
/// ```text
/// targets   count x { u32 name hash, u32 index }
/// shape     u32 stream count, offset, u32 position-stream hash
/// streams   count x { u32 elements, f32 scale, offset to elements }
/// elements  8 bytes each: u16 vertex, then 3 x i16 delta, i.e. i16/32767*scale
/// ```
///
/// Offsets are relative to their own field, as everywhere in the format. The
/// reference loader reads these fields and throws them away, which is why this was
/// never noticed: every face expression and every body-shape change lives here.
/// Returned in blend-index order.
fn parse_blend(d: &[u8], count: i32, targets_at: usize, shape_at: usize) -> Result<Vec<BlendTarget>, MdlError> {
    if count <= 0 {
        return Ok(Vec::new());
    }
    if count > 4096 {
        return Err(MdlError::Bad(format!("{count} blend targets")));
    }
    let mut tc = Cursor::new(d, targets_at);
    let mut table = Vec::with_capacity(count as usize);
    for _ in 0..count {
        let hash = tc.u32()?;
        let index = tc.u32()? as usize;
        table.push((hash, index));
    }

    let mut sc = Cursor::new(d, shape_at);
    let streams = sc.u32()? as usize;
    let records_at = sc.off()?;
    if sc.u32()? != attr::POSITION {
        // Only position morphs are modelled.
        return Ok(Vec::new());
    }
    let mut rc = Cursor::new(d, records_at);
    let mut records = Vec::with_capacity(streams.min(4096));
    for _ in 0..streams {
        let n = rc.u32()? as usize;
        let scale = rc.f32()?;
        let at = rc.off()?;
        records.push((n, scale, at));
    }

    let mut out: Vec<(usize, BlendTarget)> = Vec::with_capacity(table.len());
    for (hash, index) in table {
        let &(n, scale, at) = records
            .get(index)
            .ok_or_else(|| MdlError::Bad(format!("blend index {index} of {streams}")))?;
        let end = at.checked_add(n.checked_mul(8).ok_or(MdlError::TooShort)?).ok_or(MdlError::TooShort)?;
        let bytes = d
            .get(at..end)
            .ok_or(MdlError::OutOfRange { at, need: n * 8, len: d.len() })?;
        let mut deltas = Vec::with_capacity(n);
        for el in bytes.chunks_exact(8) {
            let vertex = u16::from_be_bytes([el[0], el[1]]) as u32;
            let s = |i: usize| i16::from_be_bytes([el[i], el[i + 1]]) as f32 / 32767.0 * scale;
            deltas.push((vertex, [s(2), s(4), s(6)]));
        }
        out.push((index, BlendTarget { name_hash: hash, deltas }));
    }
    out.sort_by_key(|(i, _)| *i);
    Ok(out.into_iter().map(|(_, t)| t).collect())
}

fn parse_material(c: &mut Cursor<'_>) -> Result<Material, MdlError> {
    let fn_at = c.off()?;
    let filename = Cursor::new(c.d, fn_at).str()?;
    let material_hash = c.u32()?;
    let instance_hash = c.u32()?;

    let constant_count = c.i32()?;
    if constant_count < 0 {
        return Err(MdlError::Bad("negative constant count".into()));
    }
    let ch_at = c.off()?;
    let cd_at = c.off()?;
    let mut ch = Cursor::new(c.d, ch_at);
    let mut constant_hashes = Vec::with_capacity(constant_count as usize);
    for _ in 0..constant_count {
        constant_hashes.push(ch.u32()?);
    }
    let mut cd = Cursor::new(c.d, cd_at);
    let mut constant_data = Vec::with_capacity(constant_count as usize * 4);
    for _ in 0..constant_count * 4 {
        constant_data.push(cd.f32()?);
    }

    let texture_count = c.i32()?;
    if texture_count < 0 {
        return Err(MdlError::Bad("negative texture count".into()));
    }
    let th_at = c.off()?;
    let tex_at = c.off()?;
    let mut th = Cursor::new(c.d, th_at);
    let mut texture_hashes = Vec::with_capacity(texture_count as usize);
    for _ in 0..texture_count {
        texture_hashes.push(th.u32()?);
    }
    let mut tc = Cursor::new(c.d, tex_at);
    let mut textures = Vec::with_capacity(texture_count as usize);
    for _ in 0..texture_count {
        let f_at = tc.off()?;
        let filename = Cursor::new(c.d, f_at).str()?;
        textures.push(Texture {
            filename,
            wrap_bits: tc.u32()?,
            border_colour: tc.u32()?,
            lod_min: tc.f32()?,
            lod_max: tc.f32()?,
            lod_bias: tc.f32()?,
        });
    }

    let render_state_bits = c.u32()?;
    let src_blend = c.u16()?;
    let dst_blend = c.u16()?;
    let alpha_test_func = c.u32()?;
    let alpha_test_ref = c.f32()?;

    let attrs_at = c.off()?;
    if attrs_at != 0 && attrs_at < c.d.len() {
        // present; contents unused for export
    }
    for _ in 0..4 {
        let _ = c.u32()?;
    }

    Ok(Material {
        filename,
        material_hash,
        instance_hash,
        constant_hashes,
        constant_data,
        texture_hashes,
        textures,
        render_state_bits,
        src_blend,
        dst_blend,
        alpha_test_func,
        alpha_test_ref,
    })
}

pub fn parse(d: &[u8]) -> Result<Mdl, MdlError> {
    if d.len() < 16 {
        return Err(MdlError::TooShort);
    }
    let version = if &d[0..4] == b"MR04" {
        0xF800 // 0x100 - 2*256 + 0, matching the reference reader's convention
    } else if &d[0..2] == b"HM" {
        u16::from_be_bytes([d[2], d[3]])
    } else {
        let mut m = [0u8; 4];
        m.copy_from_slice(&d[0..4]);
        return Err(MdlError::BadMagic(m));
    };

    let mut c = Cursor::new(d, 0);
    let _magic = c.u32()?;
    let skeleton_id = c.u32()?;
    let joint_count = c.u32()?;
    let element_count = c.u32()?;

    let elements_at = c.off()?;
    let mut ec = Cursor::new(d, elements_at);
    let mut elements = Vec::with_capacity(element_count as usize);
    for _ in 0..element_count {
        elements.push(parse_element(&mut ec)?);
    }

    let material_count = c.u32()?;
    let materials_at = c.off()?;
    let mut mc = Cursor::new(d, materials_at);
    let mut materials = Vec::with_capacity(material_count as usize);
    for _ in 0..material_count {
        materials.push(parse_material(&mut mc)?);
    }

    let bound_at = c.off()?;
    let mut bc = Cursor::new(d, bound_at);
    let mut bound = [0f32; 4];
    for slot in bound.iter_mut() {
        *slot = bc.f32()?;
    }

    let mut lod = 0;
    if version >= 0x102 {
        lod = c.u32()?;
        let _ = c.off()?;
    }

    Ok(Mdl { version, skeleton_id, joint_count, elements, materials, bound, lod })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn half_float_round_trips_known_values() {
        assert_eq!(half_to_f32(0x0000), 0.0);
        assert_eq!(half_to_f32(0x3C00), 1.0);
        assert_eq!(half_to_f32(0x4000), 2.0);
        assert_eq!(half_to_f32(0xBC00), -1.0);
        assert_eq!(half_to_f32(0x7BFF), 65504.0);
    }

    #[test]
    fn x11y11z10_decodes_cardinal_directions() {
        // All-zero packed value decodes to (0,0,0).
        assert_eq!(decode_x11y11z10(0), [0.0, 0.0, 0.0]);
        // x field all ones (no sign flip because 1023 is not > 1023).
        let v = 1023i32;
        let d = decode_x11y11z10(v);
        assert!((d[0] - 1.0).abs() < 1e-6, "{d:?}");
    }

    #[test]
    fn component_widths_are_consistent() {
        for t in [
            ComponentType::SignedShortNormalized,
            ComponentType::Float32,
            ComponentType::HalfFloat,
            ComponentType::UnsignedByteNormalized,
            ComponentType::SignedShort,
            ComponentType::X11Y11Z10Normalized,
            ComponentType::UnsignedByte,
        ] {
            assert!(t.byte_width() > 0);
        }
        assert_eq!(ComponentType::X11Y11Z10Normalized.components(), 3);
    }

    #[test]
    fn rejects_bad_magic() {
        let d = [0u8; 64];
        assert!(matches!(parse(&d), Err(MdlError::BadMagic(_))));
    }

    #[test]
    fn rejects_short_input() {
        assert!(matches!(parse(&[0u8; 4]), Err(MdlError::TooShort)));
    }

    /// A hand-built blend block: two streams, referenced out of order by a
    /// two-entry table, with every offset relative to its own field.
    fn blend_fixture() -> Vec<u8> {
        let mut b: Vec<u8> = Vec::new();
        let mut u32be = |b: &mut Vec<u8>, v: u32| b.extend_from_slice(&v.to_be_bytes());
        // 0: targets table. hash 0xB is stream 0, hash 0xA is stream 1.
        for v in [0xB, 0, 0xA, 1] {
            u32be(&mut b, v);
        }
        // 16: shape = { streams: 2, offset to records, position hash }.
        u32be(&mut b, 2);
        u32be(&mut b, 28 - 20); // field at 20, records at 28
        u32be(&mut b, attr::POSITION);
        // 28: records, 12 bytes each. Data starts at 52.
        u32be(&mut b, 1); // stream 0: one element
        u32be(&mut b, 0.5f32.to_bits());
        u32be(&mut b, 52 - 36); // field at 36
        u32be(&mut b, 2); // stream 1: two elements, after stream 0's 8 bytes
        u32be(&mut b, 2.0f32.to_bits());
        u32be(&mut b, 60 - 48); // field at 48
        assert_eq!(b.len(), 52);
        // 52: stream 0: vertex 3, delta (max, 0, -max) * 0.5
        b.extend_from_slice(&3u16.to_be_bytes());
        for v in [32767i16, 0, -32767] {
            b.extend_from_slice(&v.to_be_bytes());
        }
        // 60: stream 1: vertices 7 and 9
        for (vert, d) in [(7u16, [16384i16, 0, 0]), (9, [0, -32767, 0])] {
            b.extend_from_slice(&vert.to_be_bytes());
            for v in d {
                b.extend_from_slice(&v.to_be_bytes());
            }
        }
        b
    }

    #[test]
    fn blend_targets_decode_in_index_order_with_scaled_deltas() {
        let b = blend_fixture();
        let t = parse_blend(&b, 2, 0, 16).unwrap();
        assert_eq!(t.len(), 2);
        // Stream order, not table order: 0 is hash 0xB, 1 is hash 0xA.
        assert_eq!((t[0].name_hash, t[1].name_hash), (0xB, 0xA));
        assert_eq!(t[0].deltas, vec![(3, [0.5, 0.0, -0.5])]);
        assert_eq!(t[1].deltas.len(), 2);
        assert_eq!(t[1].deltas[0].0, 7);
        assert!((t[1].deltas[0].1[0] - 2.0 * 16384.0 / 32767.0).abs() < 1e-6);
        assert!((t[1].deltas[1].1[1] + 2.0).abs() < 1e-6, "full-scale negative is -scale");
    }

    #[test]
    fn no_targets_and_non_position_blocks_are_empty_not_errors() {
        let b = blend_fixture();
        assert_eq!(parse_blend(&b, 0, 0, 16).unwrap(), vec![]);
        let mut other = b.clone();
        other[24..28].copy_from_slice(&0x1234_5678u32.to_be_bytes()); // not POSITION
        assert_eq!(parse_blend(&other, 2, 0, 16).unwrap(), vec![]);
    }

    #[test]
    fn a_truncated_or_out_of_range_blend_block_is_an_error() {
        let b = blend_fixture();
        // Cut inside stream 1's data.
        assert!(parse_blend(&b[..b.len() - 3], 2, 0, 16).is_err());
        // A table entry that points past the streams.
        let mut bad = b.clone();
        bad[12..16].copy_from_slice(&5u32.to_be_bytes());
        assert!(parse_blend(&bad, 2, 0, 16).is_err());
        assert!(parse_blend(&b, 5000, 0, 16).is_err(), "an absurd count is refused");
    }

    #[test]
    fn the_known_names_hash_to_what_the_models_contain() {
        // Values seen in the head and clothing models.
        assert_eq!(blend::fatshape(), 0x2A39_89E9);
        assert_eq!(blend::thinshape(), 0x8075_AD5F);
        assert_eq!(blend::name_of(0x403B_8FB2), Some("jawopen"));
        assert_eq!(blend::name_of(0x73F2_6F49), Some("blink_l"));
        assert_eq!(blend::name_of(0xDEAD_BEEF), None);
    }
}
