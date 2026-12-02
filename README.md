# pshome-vrm

PlayStation Home avatar assets → VRM, in Rust.

Scope: decode the skeleton, meshes and catalogue; let a user assemble an outfit
from items; export a VRM 1.0 file usable in VRChat or any VRM-compatible
application. The client reimplementation is explicitly **out of scope** — that
already exists elsewhere.

## Status

**M0 complete. M1 geometry complete** — MDL decodes and exports to a structurally
valid, skinned GLB (verified by rendering from the exported bytes). Textures,
materials and the VRM extension remain.

| Milestone | Scope | State |
|---|---|---|
| M0 | SKN skeleton → rig + bind pose | done |
| M1 | MDL → glTF geometry + skin | **done** |
| M1b | DDS/DXT → RGBA, materials into GLB | not started |
| M2 | VRM 1.0 writer + humanoid map | not started |
| M3 | Catalogue manifest (14,340 objects, 9,876 clothing) | not started |
| M4 | Webapp (three.js preview, slot UI) | not started |
| M5 | QA | not started |

## What was established, with evidence

**Skeleton format `SK08`.** Header is `magic · skeleton id · bone count · 0x24 ·
transform_start · name_offset`, big-endian. Bone transforms are 48-byte records:
16 bytes of constant `{1,1,1,1}`, then a unit quaternion `(x,y,z,w)`, then a
parent-relative translation in metres. The final record is stored 4 bytes short,
giving the invariant `name_offset == transform_start + (n-1)*48 + 44`, which
holds for both 81-bone avatars and a 9-bone prop skeleton. `parse` enforces it.

**Bone names.** Not present in the `SKN` (they are 32-bit hashes). The
authoritative names live in the HomeHDK art sources:
`artsource/TOOLS/HDKMaya/Templates/FEMALE01_WEIGHTING_TEMPLATE.ma` and
`MALE01_WEIGHTING_TEMPLATE.ma`, 81 joints each.

**Bone order.** `SKN` bone order matches the template for its gender, verified
geometrically rather than assumed: composing the bind pose along those parents
produces a posed human in metres. Female 1.788 m, male 1.865 m.

**Gender is identified by skeleton id, not bone count.**

| id | rig | files |
|---|---|---|
| `0x2DA3BC3F` | female | `FEMALE01_FULLBODYSUIT_HOSTESSSET`, `INGAME_CHINESE_FEMALE_07` |
| `0x51EC8E29` | male | `HUSTLER`, `FORD_SALESMAN`, `BOUNCERHOME` |
| `0xD3393773` | *other* | `OPFOR_MERC/MERC_IDLE` — 81 bones, **different rig** |

`MERC_IDLE` composes into a plausible 1.864 m A-pose against the male table with
only helper and finger joints silently wrong, and passes every proportion check.
That is why `parse_with_rig` rejects on id.

**Units are metres.** Female 1.788 m, male 1.865 m. No scale calibration needed.

**The bind pose is an A-pose, not a T-pose.** Shoulders sit at y≈1.48 and hands
at y≈1.02, so the arms hang ~56° below horizontal. An earlier note in this
project claimed T-pose; that was wrong, and the mistake is worth flagging
because it is exactly the kind of claim that silently breaks VRM export. Export
needs an arm-rotation step before the pose is usable as a VRM rest pose.

## MDL (model) format

`HM` + `u16` version (or `MR04`). Big-endian, offset-relative sub-tables: a `u32`
holds a byte offset **relative to the start of that `u32`**, not to the position
after it. Getting this wrong by 4 bytes desynchronises every nested table and
produces plausible-looking garbage, so it is called out in the code.

Vertex data is interleaved at `vertex_stride` and de-interleaved per stream. A
skinned avatar element at stride 44:

| offset | type | comps | semantic |
|---|---|---|---|
| 0 | f32 | 3 | `IN.position` |
| 12 | f32 | 2 | `IN.texCoord` |
| 20 | s16 normalized | 4 | `IN.tangent` |
| 28 | s16 normalized | 4 | `IN.normal` |
| 36 | x11y11z10 | 3 | `IN.blendWeights` |
| 40 | u8 | 4 | `IN.blendIndices` |

Note the asymmetry: **4 bone indices but only 3 weights**. The fourth index
carries no weight, so it is zero-weighted on export rather than guessed at.

**`primitive_type` 6 is a triangle strip.** Consecutive triples form triangles
with the winding flipped on odd steps, and strips are stitched with degenerate
triangles that must be discarded. Interpreting it as a triangle list yields a
garbled mesh: on the torso element 4,502 of 10,587 candidate triples are
degenerate stitches. Verified by rendering both the MDL and the exported GLB.

## Usage

```sh
cargo test                                          # unit tests, no assets needed
PSHOME_CORPUS='I:/Downloads/PSH_OFFLINE_FULL/NPIA00010/USRDIR' cargo test   # + corpus regression

cargo run -- skn path/to/FILE.SKN                   # gender inferred from id
cargo run -- skn path/to/FILE.SKN --all             # every bone
cargo run -- mdl path/to/FILE.MDL --streams         # model summary
cargo run -- mdl path/to/FILE.MDL --skn FILE.SKN -o out.glb   # skinned GLB
```

Exit codes: `0` valid, `1` decode/id/proportion failure, `2` usage error.

## Layout

```
crates/pshome-format/   SK08 decode, HM/MR04 decode, rig tables, pose, GLB writer
crates/pshome-cli/      skeleton/model inspection and GLB export
```

`pshome-format` has no dependencies and no rendering code. The exporter must stay
independent of any viewer: a shared bug between preview and exporter would be
invisible, so correctness is checked against external oracles — structure against
the glTF spec, and geometry by rendering the *exported* GLB and comparing it to
the source mesh.

## Next

1. DDS/DXT1/DXT5 → RGBA; resolve `MDL.materials[].textures[]` filenames against
   `RESOURCES.XML`; emit embedded PNG/JPEG textures with a glTF material.
2. A-pose → T-pose arm rotation for the VRM rest pose.
3. VRM 1.0 extension with the humanoid map in `rig::VRM_HUMANOID` (finger bone
   identifiers still need confirming against the spec).
4. Catalogue manifest from `OBJECTCATALOGUES` + `OBJECTS-MAPPED/ARCHIVE`.
