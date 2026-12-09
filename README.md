# pshome-vrm

PlayStation Home avatar assets → VRM, in Rust.

Scope: decode the skeleton, meshes and catalogue; let a user assemble an outfit
from items; export a VRM 1.0 file usable in VRChat or any VRM-compatible
application. The client reimplementation is explicitly **out of scope** — that
already exists elsewhere.

## Status

**M0, M1, M1b and M2 complete.** A full avatar outfit — skeleton, skinned mesh,
materials, textures, VRM humanoid map and a T-pose — exports to a **1.14 MB
`.vrm`** that declares `VRMC_vrm` 1.0.

| Milestone | Scope | State |
|---|---|---|
| M0 | SKN skeleton → rig + bind pose | done |
| M1 | MDL → glTF geometry + skin | done |
| M1b | DDS/DXT → PNG, materials + textures in GLB | done |
| M2 | VRM 1.0 extension + humanoid map + A-pose→T-pose | done |
| M2b | Material mapping from `renderStateBits` (lit PBR, unlit for prelit) | done |
| M3 | Outfit assembly (merge body items into one skinned model) | done |
| M3b | Head accessories (hat/hair/glasses) on the 92-bone aux rig | not started |
| M4 | Catalogue manifest (14,340 objects, 9,876 clothing, slot conflicts) | not started |
| M5 | Webapp (three.js preview, slot UI) | not started |
| M6 | QA | not started |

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

## Textures and materials

DDS with DXT1/DXT5 (BC1/BC3) plus uncompressed 32-bit. Only the top mip is
decoded. Both block decoders are cross-checked against an independent Python
implementation written from the spec and agree byte-for-byte:

| file | format | RGBA fnv1a64 (both implementations) |
|---|---|---|
| `BENCHWOOD_D.DDS` | DXT1 512² | `0xC9BACADE3EA10F60` |
| `MANSION_GRANDENTRANCE_MARBLE_FLOOR_N.DDS` | DXT5 512² | `0x984FBAF24C5972F3` |

**Elements reference materials by *instance* hash, not base hash.** Every avatar
element shares base `0x1CA1FF20` (`default`); matching on the base hash silently
resolves zero materials and produces an untextured export.

Texture selection is by semantic hash in `material.texture_hashes`:
`0x64C24DD8` colour, `0xCA02FDF9` normal, `0xBFD13240` alpha map, whose coverage is
merged into the colour texture and makes the material a cut-out (see
"The alpha map" below). The colour map falls back to a `_D`/`_C` filename suffix
when the hash is absent.

**PNG compression matters.** Encoding with stored DEFLATE produced an 8.5 MB GLB
for one outfit; real DEFLATE (`miniz_oxide`) brings it to **1.14 MB**. That is
the difference between a usable browser download and not. `miniz_oxide` is the
crate's only dependency — pure Rust and wasm-clean, so the WASM target stays
viable.

Known cosmetic defect: `material.filename` decodes one character short
(`onfig\materials\atg_materials.xml`). The field is unused — texture selection
goes through `texture_hashes` — but it indicates that particular offset is
misread by one byte.

## Materials: why not MToon

`VRMC_materials_mtoon` is **optional** in the VRM 1.0 spec — a VRM with only
standard glTF materials is fully valid. It is also the wrong target here:

| evidence | source |
|---|---|
| Avatar items use `default` (101), `skin` (48), `emissive` (34), `hair` (11) | census over 80 avatar MDLs |
| **Zero** avatar materials use `prelit_*` | same |
| `default.fx` = per-pixel program over colour/normal/specular/env, technique `AmbientAnd3PointLights` | HDK `dev/config/materials/*.fx` |

That is continuous Blinn-Phong-like shading from three point lights plus
ambient. MToon's defining features — a hard lit/shade step, rim light, matcap —
are all absent. Standard glTF metallic-roughness (Unity's "Standard") is closer
to the original than MToon would be. MToon remains an option later if a
VTuber-stylised look is wanted; it is not needed for correctness.

`prelit_*` is a different case: the lighting is baked into the texture, so a lit
model double-lights it. Those map to `KHR_materials_unlit`. Across the corpus
`prelit_*` is 85.7% of instances — but it covers environments and props, not
avatars.

### renderStateBits is the authority

Do **not** infer blending from `srcBlend`/`dstBlend`: `default.fx` sets
`BlendEnable=false` while the material still carries
`srcBlend=SRC_ALPHA, dstBlend=INV_SRC_ALPHA`. Reading those fields marks every
avatar surface as cut-out.

`Home.Model.Load.dll` gives the real bits:

| bit | mask | meaning |
|---|---|---|
| 0 | 1 | alpha blend |
| 1 | 2 | alpha test |
| 2 | 4 | z-write |
| 3 | 8 | cull enabled → `doubleSided` is its inverse |

On the hostess outfit `renderStateBits = 12` (z-write + cull) so all five
materials are **opaque and single-sided**, except the martini glass at 13, which
blends. That matches what the PS3 did.

### The alpha map (hair)

Hair keeps its coverage in a **separate texture**, the `0xBFD13240` slot
(`male01_hair_spiky_a.dds`). The colour map next to it is an opaque DXT1 with a
flat grey fill between the hair cards, and glTF reads alpha only from the base
colour texture. Noticing the slot and setting `alphaMode` without ever merging the
map therefore produced a solid helmet of grey fill: the colour PNG was 100%
opaque. `alpha.rs` now folds the map into the colour texture's alpha (its mean
RGB, since DXT1 565 rounding leaves the channels slightly unequal), and the
resolver is handed the alpha map's name for exactly that (`TextureResolver` takes
an `Option<&str>`). A missing alpha map is reported like any other missing
texture.

A material with an alpha map is always exported as `MASK`. Home draws hair
blended *with* z-write (`renderStateBits` 0xD), which glTF cannot express; plain
`BLEND` writes no depth and sorts per material, so overlapping hair cards flicker.
An existing cutoff is kept, otherwise 0.5.

**Colour-map alpha is not transparency by itself.** Of 733 materials in 413
avatar models, 25 have an alpha-map slot and all 25 are hair. But 19 of the
materials the render state marks opaque have a DXT5 colour map with real alpha,
and that alpha is usually *not* coverage: the high-top shoes carry 99%
"transparent" pixels, which is packed specular data. So without an alpha map the
render state alone decides, as above. The genuine unknowns in that group are a
few decal-like items (a tattoo mesh at 100% alpha, a hat texture named
`…_C_A.DDS`); those follow the game's own opaque state until there is evidence
that the game blended them.

### Textures come from OBJECT.XML, not the MDL

An MDL's texture names are only the authoring defaults. What the game loaded is
in the item's `OBJECT.XML`: each model lists its materials, each material its
maps, and a map with `format: resource` names a resource that `RESOURCES.XML`
resolves to a file. The Home T-Shirt's MDL asks for
`male01_torso_tshirt_fro_c.dds`, which exists nowhere; its object declares the
colour map as `Male01_Torso_tshirt_orange_C.dds`, which sits in the archive. A
model is shared by many colour variants of an item, each with its own object, so
ignoring the object left every variant untextured. They rendered as the plain
white tee.

Measured on 832 clothing objects: of 313 materials that declare a colour map, 70
(22%) named in the MDL a file that is absent from the archive while the declared
one is present. In none of them was the declared file absent too, so these were
never missing assets.

`object.rs` reads both files and replaces the MDL's names (only `resource` maps;
`generated` ones are the game's runtime face and body skin, handled by `shared`).
Pairing an XML material with an MDL material is exact, not positional: an MDL
material's instance hash is `~CRC32(shadingGroup)` (`bodySG` is `0x8629F9BE`,
`hairSG` `0x66BD5385`; checked on 15 groups), and the same function gives the
texture semantics (`colourMap` is `0x64C24DD8`). Position cannot work: 7 of 49
models list their materials in a different order in the two files. Where the XML
names no shading group, the material's `type` pairs it with a remaining MDL
material of that class.

This runs in `build`, which has the item's XML. `vrm` and `outfit` take bare MDL
files and keep the MDL's names.

Effect on the default avatars: missing textures went from 1 (male) and 3 (female)
to 0. The default shoes are navy and the ponytail has its pink band.

## Outfit assembly

`pshome-cli outfit a.mdl b.mdl ... --skn rig.skn -o out.vrm` merges several
items into one model. Body items already share the 81-bone avatar rig and their
`blendIndices` are indices into that same rig, so merging needs **no joint
reindexing** — it is element concatenation plus an explicit element-to-material
pairing.

That pairing is load-bearing: after merging, `material_hash` lookups would run
against a material list spanning several files, so two items sharing an instance
hash could bind each other's textures. Merged elements therefore carry
`explicit_material`.

### Head accessories: a rig difference, not an impossibility

Hats, headphones and headdresses bind to a **different skeleton**:

| slot | skeleton id | joints |
|---|---|---|
| torso, legs, feet, hands, torsolegs, fullbodysuit | `0x2DA3BC3F` / `0x51EC8E29` | 81 |
| hat, headphones, headdress | `0x8B2A7276` / `0xDE082E6B` | 92 / 93 |

That split is by design in PS Home: the avatar ODC declares
`<auxiliary_skeletons>` with a `head` entry, and each head item says
`<skeleton>head</skeleton>`. The engine composes a main rig plus a head aux rig,
so wearing a hat with a body is obviously supported in-game.

`outfit::merge` currently refuses because it assumes one shared joint space:

```
error: model 1 binds to skeleton 0x8B2A7276 (92 joints), expected 0x2DA3BC3F (81)
```

**This is a limitation of the current implementation, not a property of the
format.** The head rig ships in the corpus — `ENVIRONMENTS/LOCKWOOD_STORE/
CHARACTER_ANIMS/FEMALE_HEAD_BASE.SKN`, 92 bones, id `0x8B2A7276`, exactly the id
hats reference — so the data needed to fix it exists.

Two candidate approaches, and what the investigation showed:

1. **Remap head joints onto the body rig.** Blocked in practice: the head SKN's
   local transforms do not match the body bind pose (it is an animation base
   pose), and its name-hash table shares only 9 hashes with the body rig's 80 —
   so the head skeleton is largely separately named, not merely reordered. A
   remap would need the head rig's own name table or an explicit Maya template.
2. **Emit a second skin.** glTF 2.0 allows any number of skins, each with its own
   joint list; VRM 1.0 constrains the *humanoid* bone nodes but does not limit
   skin count. Head items could join as additional skinned primitives under a
   head-rig skin whose root node is parented at the body's `Head`. No remapping
   and no loss of fidelity. [INFERENCE] on the VRM-specific part — the spec is
   silent rather than permissive; worth validating in UniVRM before relying on
   it.

Option 2 is the planned fix. Until then, head items are rejected loudly rather
than silently deformed.

Verified end to end: bodysuit + gold slippers + gold ring → 9 elements, 9
materials, 8,096 verts, 10,374 tris, 18 textures, **2.07 MB VRM**, rendering as a
complete figure with the martini-tray prop still in the left hand.

### Do the bones need remapping to a Unity humanoid?

**No.** VRM carries its own skeleton mapping: `humanBones` names the node for
each of the 55 humanoid slots, and UniVRM reconstructs a Unity `Humanoid` rig
*from* that map. There is no Unity-specific naming or hierarchy to adopt — that
is the entire purpose of the extension.

What VRM *does* fix is the parent-child relationship. From `humanoid.md`:

> The parent bone of the humanoid bone is fixed. If no non-essential parent bone
> exists, look for the parent bone of the parent bone.
>
> It is permissible to have non-humanoid bone nodes between humanoid bones.

So the requirement is on each bone's **nearest mapped humanoid ancestor**, which
makes PS Home's extra joints (`Spine1`, `Neck`, twist helpers, `PelvisRoot`)
harmless.

#### The bug this caught

The PS Home rig has `Spine` and `Hips` as **siblings**, both children of
`Pelvis`:

```
PelvisRoot → Pelvis → { Hips → legs, Spine → Spine1 → ... → Spine3 → Neck1 → Head }
```

Binding `hips` to `Hips` therefore left `spine` with **no humanoid ancestor**,
violating the fixed relationship — a file Unity would refuse to rig, with no
error anywhere in the export. `hips` now binds to `Pelvis`, the true common
ancestor of the spine and the legs.

`vrm::validate_hierarchy` checks all 49 required ancestor relationships against
the rig, `finish_export` fails loudly if any are violated, and a regression test
asserts that the old `hips → Hips` mapping *would* be caught.

Verified on the exported file's own node graph: `hips → Pelvis (node 1)`, and all
of `spine`, `chest`, `upperChest`, `neck`, `head`, limbs and fingers resolve to
their required ancestors. Zero violations.

## External validation (Blender + VRM Add-on)

`tools/validate_vrm_blender.py` runs headlessly:

```sh
blender --background --factory-startup --python tools/validate_vrm_blender.py -- \
  out/outfit.vrm out/vrmtool/VRM_Addon_for_Blender-release --json out/validate.json
```

Blender 4.1.1 + VRM Add-on 4.10.5 imports the outfit with **no errors**:

| check | result |
|---|---|
| armature | 81 bones, all deform |
| mesh | 6,440 verts, 7 materials, parented to armature |
| armature modifier / vertex groups | present / 81 |
| T-pose | left and right hand dy = 0.0, outboard 0.5617, mirrored |
| `VRMC_vrm` humanoid | **52 of 55 slots assigned**, names correct |

The assigned mapping, read back from the addon's own data:

```
hips -> Pelvis      spine -> Spine     chest -> Spine2    upperChest -> Spine3
neck -> Neck1       head -> Head       leftUpperArm -> LeftArm
leftHand -> LeftHand  leftThumbMetacarpal -> LeftThumb1  leftLittleDistal -> LeftPinky3
```

### The bug this found

The first import produced an **unskinned** mesh: `has_armature_modifier: false`,
`vertex_groups: 0`. The GLB declared `skins` but the mesh node never referenced
one — `{"mesh":0}` instead of `{"mesh":0,"skin":0}`. glTF only skins nodes that
name a skin, so every file was a static mesh next to a floating armature.

No internal check caught this: the geometry, the inverse-bind matrices and the
T-pose assertions were all correct, and our own renderer applies no skinning, so
it drew bind-pose vertices and looked fine. This is precisely the failure mode a
self-check cannot see.

### On the 52 "Duplicated VRM0 bone" warnings

The addon logs 52 of these — one per humanoid bone. It is a quirk of its VRM0
compatibility shim, not a defect in the file: **exporting from the addon and
re-importing its own output produces the identical 52 warnings** with the same
52/55 assignment. Control experiment, not an assumption.

## External validation (Unity + UniVRM)

`tools/unity/VrmUnityCheck.cs` loads a `.vrm` with UniVRM in Unity batchmode, runs
its own `Humanoid.Validate()`, builds the Avatar and writes a JSON report:

```sh
Unity.exe -batchmode -nographics -quit -projectPath <proj> \
  -executeMethod VrmUnityCheck.Run -vrm out/outfit.vrm -out out/unity_report.json
```

UniVRM v0.131.4 on Unity 2022.3.22f1:

| check | result |
|---|---|
| `Avatar.isHuman` | **true** |
| `avatar_human_bones` | 52 |
| humanoid missing | LeftEye, RightEye, Jaw (rig has no eye/jaw bones) |
| `Humanoid.Validate()` | **0 errors, 0 warnings** |
| renderers | 1 skinned (6,440 verts), **0 unskinned** |
| renderer bones | 81 |
| T-pose horizontal | true (hand dy = 0 both sides) |
| bounds | 1.88 × 1.93 × 0.43 m |

`Avatar.isHuman` is the property VRChat requires a VRM to produce, so two
independent implementations now agree the file is a usable humanoid avatar — not
merely structurally valid.

### Setup notes that cost time

* `Vrm10.LoadPathAsync(..., awaitCaller: new ImmediateCaller())` completes
  synchronously. The default caller awaits frames that never tick in
  `-batchmode` and hangs.
* `ImmediateCaller` lives in `UniGLTF.Utils`, which is **not** auto-referenced:
  the check needs its own `.asmdef` referencing `UniGLTF.Utils`, `UniGLTF`,
  `VRM10`, `UniHumanoid`.
* `Humanoid.Validation` fields are `Message` / `IsError`, capitalised.
* The VRM 1.0 package is `VRM-….unitypackage` (`com.vrmc.vrm`);
  `UniVRM-….unitypackage` is VRM 0.x only.

Report convention: `tpose_left_outboard` and `tpose_right_outboard` both come out
negative because Unity is left-handed with Z forward, unlike Blender. The
magnitudes match Blender's 0.56172, so the pose is symmetric; the sign is a
report convention, not a defect.

## Verification

Every layer is checked against an independent implementation or by round-tripping
through bytes, not by inspection:

| Claim | How it is proven |
|---|---|
| DXT1/DXT5 decode | independent Python decoder from the spec; RGBA fnv1a64 identical on 8 textures |
| PNG encode | chunks re-walked, CRCs recomputed, IDAT inflated, scanlines compared to input |
| GLB container | chunk lengths, 4-byte alignment, accessor/view/buffer bounds, `maxidx < verts` |
| Skinning | `ibm × bind == identity` unit test; 81 joints, IBM count matches |
| Geometry | render the *exported GLB bytes* and compare to the source MDL render |
| Textures in GLB | extract PNG from BIN chunk, inflate, hash — matches source DDS 8/8 |
| Rig selection | foreign 81-bone rig rejected by id; A-pose angle asserted at 55.9° |

One bug this caught: a naive BC3 decoder that lets the colour pass overwrite
alpha silently destroys transparency. It went unnoticed on opaque normal maps and
only showed up on hair and glass. `dds` keeps alpha for DXT5 and takes it from
the colour block only for DXT1.

A second one: the GLB JSON is assembled by string concatenation, and a raw string
literal `r#","alphaMode":"BLEND"#` swallowed the JSON value's closing quote as
its own delimiter, emitting `"BLEND}`. Every substring assertion passed; the file
was unparseable. `build_full` now parses its own output with `serde_json` in
debug builds, and the corpus test validates the whole document with a real
parser rather than `contains`.

Note on the preview render: the head appears noisy because this outfit's MDL
contains only a hair shell — the head geometry belongs to the separate
`HeadSkeleton` aux rig. That is expected, not a UV fault; the collar and tie
orientation confirm V is not flipped.

## VRM 1.0

`pshome-cli vrm` emits `VRMC_vrm` 1.0 with **52 of 55** humanoid bones mapped
(the rig has no `leftEye`, `rightEye` or `jaw`), and all 15 required bones
present.

Field names and enums were read from the published schemas in
`vrm-c/vrm-specification`, not from memory. Two traps worth recording:

* the thumb chain starts at **`ThumbMetacarpal`**, not `Proximal`;
* the little finger is **`Little`**, not `Pinky`.

A wrong bone name produces a file that loads but silently fails to pose, which is
the worst failure mode for a VRM, so `vrm.rs` asserts the vocabulary.

Meta defaults are deliberately restrictive — `avatarPermission: onlyAuthor`,
`modification: prohibited`, `allowRedistribution: false` — because the geometry
and textures are Sony's. Only `name`, `authors` and `licenseUrl` are required by
the schema, so these are choices, not constraints.

### A-pose to T-pose

PS Home ships an A-pose (~56°) and VRM requires a T-pose. The arm is a rigid
subtree, so only the upper arm's *local* rotation changes:

```text
q_local_new = q_parent⁻¹ ⊗ R ⊗ q_parent ⊗ q_local
```

where `R` is the world-space shortest-arc rotation taking the arm direction to
±X. Vertices are then rebaked with linear blend skinning through the weights the
model already carries. Measured result: hands land at exactly shoulder height,
symmetric to within 1 mm, `dx = 0.562`.

**A bug this caught:** using the *composed* pose's rotation as `q_local`
double-applies the parent, because `Pose::compose` already returns world-space
rotations. The symptom was the opposite of intent — the left arm sank further and
the right arm flipped upward — which is exactly the kind of thing a coordinate
assertion catches and a visual glance might not.

### There is no correct T-pose for this asset

VRM's T-pose is **mandatory** (`tpose.md`: "VRM models must follow…"), and it
requires raising "only the upper arm bones directly to the side". PS Home ships
an A-pose (~55°), so a rebake is unavoidable — and the geometry fights it.

Measured on the female skeleton suit (1,566 verts), by influence:

| bone | verts | x range | shares weight with |
|---|---|---|---|
| `LeftShoulder` | 238 | 0.015–0.222 | `Spine3` 112.9 |
| `LeftArm` | 41 | 0.257–0.376 | `LeftForeArm` 12.3 |
| `LeftArmTwistHelper1` | 55 | 0.152–0.346 | `LeftArm` 12.5, `LeftShoulder` 11.7 |
| `LeftArmTwistHelper2` | 88 | 0.102–0.270 | `LeftShoulder` 38.8 |

The arm joint is at x 0.156. So the upper arm proper owns only a third of the
geometry that visibly belongs to it; the rest is on the clavicle and on two twist
helpers that are **siblings of `LeftArm`**, not descendants. Rotating the arm
leaves them behind (crease); rotating the clavicle carries them but also rotates
the chest the clavicle owns (torso distortion), and lifts the arm to chin height
because the clavicle root is at the sternum.

The fix is weights, not pivot:

1. Retarget the twist-helper influences to `LeftArm`. They sit at the same bind
   transform, so bind geometry cannot change; only posing does.
2. For each vertex that is already partly on the arm, move that same fraction of
   its clavicle weight across. Pure-clavicle vertices — the chest — are untouched.

That changes 168 vertices and conserves weight exactly per vertex. With the arm
pivot, the shoulder is now continuous and the torso is unchanged:

| mode | `leftUpperArm` | mesh | spec |
|---|---|---|---|
| `--tpose-pivot upperarm` (default) | y 1.478, x 0.156 — correct | smooth | T-pose |
| `--tpose-pivot shoulder` | y **1.590** (chin height), x 0.092 | torso distortion | not a T-pose |
| `--no-tpose` | bind pose | pristine | deviates |

Unity reports `avatar_is_human: true`, 0 validation errors and 52 bones for both
the repaired upper-arm file and the A-pose one — the A-pose is a valid humanoid,
just not a T-posed one.

### The rotation reference

The angle is derived from **arm→forearm**, not arm→hand. arm→hand forces the
whole limb level and leaves the upper arm tilted; the spec's criterion is that
the upper arm is horizontal, which arm→forearm satisfies directly (residual
hand droop 3.4 mm, from the elbow's natural bend).

## Catalogue manifest

`pshome-cli manifest OBJECTCATALOGUE_*.xml -o manifest.json` turns the depot's
catalogue into a pickable wardrobe. Against `OBJECTCATALOGUE_2010-11-05`
(9.4 MB):

```
objects   14340 total, 9876 clothing
categories clothing=9876 furniture=2490 mini_game=1034 category_id=702
           world_map=102 scene_entitlement=63 communication_id=37 arcade_game=29
slots     Tors=4198 Legs=1370 Hat=1285 Feet=1180 Hands=1165 Glasses=347
          HeadPhones=221 Outfits=190 Hair=149 JewelLeftEar=93 JewelRightEar=69
          FacialHair=25 JewelBothEars=3 Head=2
rigs      00000000-…-00000010-00000000 (male) 5052
          00000000-…-00000010-00000001 (female) 4824
```

The rig split matches an independent Python census exactly, which is the useful
cross-check: the manifest is not just parsing, it agrees with a separate
implementation on the numbers that matter.

Slot counts are **coverage**, not item counts — `Tors=4198` exceeds the 4,005
single-`Tors` items because multi-slot entries (`Tors Legs Feet`, 101 items) count
toward each slot they claim. That is the number an outfit builder needs, since it
must refuse overlapping coverage.

### Two bugs this caught

Both were silent data loss:

1. **Category came from element text.** `<mini_game/>` is self-closing and never
   emits text, so 1,063 objects had an empty category. The category is the
   element's *name*; its text is the subcategory (`<furniture>Appliance</furniture>`).
2. **`Event::Empty` was unhandled.** quick-xml reports `<mini_game/>` as `Empty`,
   not `Start`+`End`, so even the name fix did nothing until that arm existed.

Result: 1,063 → **6** uncategorised objects.

`<clothing>` is a space-separated slot *set*, and a few strays need normalising —
`Torso` (5 items), lowercase `hat` (1) — which a picker that only knew the
canonical spellings would silently hide.

### Joining the depot's archive index

`--zip-log` takes the depot's `OBJECTS-MAPPED/log.txt` (3.2 MB, one
`<uuid>_<code>` basename per line) and adds a `zips` array per item, so a UI can
go straight from a clicked item to the files to fetch:

```
objects   14340 total, 9876 clothing
assets    9746/9876 clothing have an archive (98.7%)
archives  77658 across 68326 uuids
```

Paths are sharded on the first hex character of the UUID:
`OBJECTS-MAPPED/ARCHIVE/0/00000000-…-00010001_T031.zip`. Verified end to end —
three constructed paths all return HTTP 200 from the xet CDN (206 KB, 182 KB,
290 KB).

`<code>` is a variant index, not a territory: `T031` dominates (40,387
archives), then `T032` (15,939), `T033` (7,655)…. One UUID can carry up to 39
variants, though clothing is usually just 1 (median 1, max 5). All variants of an
item are listed so a caller can fall back if one is unavailable.

349 of 14,340 catalogue items have no archive at all — those are listed with an
empty `zips` array rather than omitted, so absence is visible rather than silent.

## Usage

```sh
cargo test                                          # unit tests, no assets needed
PSHOME_CORPUS='I:/Downloads/PSH_OFFLINE_FULL/NPIA00010/USRDIR' cargo test   # + corpus regression

cargo run -- skn path/to/FILE.SKN                   # gender inferred from id
cargo run -- skn path/to/FILE.SKN --all             # every bone
cargo run -- mdl path/to/FILE.MDL --streams         # model summary
cargo run -- mdl path/to/FILE.MDL --skn FILE.SKN -o out.glb   # skinned GLB
cargo run -- dds path/to/FILE.DDS -o out.png        # texture decode
cargo run -- vrm path/to/FILE.MDL --skn FILE.SKN -o out.vrm \
             --corpus USRDIR --name "Casino Hostess"          # VRM 1.0
cargo run -- outfit torso.mdl legs.mdl feet.mdl --skn rig.skn \
             -o outfit.vrm --corpus USRDIR                    # assembled outfit
cargo run -- manifest OBJECTCATALOGUE.xml --zip-log log.txt \
             --names All_Items.xml -o out/manifest.json       # catalogue index
cargo run -- depot 00000000-00000000-00000000-00010001 \
             -o out/depot/hair                                # fetch + unpack one item
cargo run -- build 00000000-00000000-00000000-00030000,00000000-00000000-00000000-00010025 \
             --manifest out/manifest.json -o out.vrm            # build from the depot
cargo run -- serve --manifest out/manifest.json --gender female --port 8080
```

Exit codes: `0` valid, `1` decode/id/proportion failure, `2` usage error.

### Building from the depot

`depot` fetches one item archive, unpacks it and prints what it found:

```
fetched   00000000-00000000-00000000-00010001_T031.zip (206596 bytes)
unpacked  10 files into out/depot/test1
kinds     dds=3 mdl=3 txt=1 xml=3
object    out/depot/test1\OBJECTS\00000000-00000000-00000000-00010001
slot      Hair
models    Male01_Hair_spiky.lod1
skeleton  head
```

`build` does the same for several items and exports a VRM. Extracted archives are
reused on later builds (delete `out/depot/build/` or pass `--refresh` to force a
re-download). Two other details matter:

**Variant codes are not derivable.** A bare UUID may exist only as `T034`, so
`--manifest out/manifest.json` is the reliable way to resolve it; without one the
tool falls back to trying `T031…T034` and `T000`, which fails for items that use
a higher code.

**Models come from `OBJECT.XML`, not from globbing.** Some uuids are bundles —
one mini-game object shipped 83 files and seven unrelated models, including a
37-joint `DRAGON_SPEEDWINGS_GOLD` — so the declared `<lod1>` resolved through
`RESOURCES.XML` is the only correct answer. Non-clothing objects are rejected
with their template name.

**Skeletons are compiled in.** The four bind poses the catalogue is authored
against ship inside the binary (22 KB total): `body_female`, `body_male`,
`head_female`, `head_male`. A build picks the one whose header id matches the
model, so `--skn` is never needed. Resolution order is explicit file → a
skeleton inside the fetched archive (bodysuit bundles carry one per variant) →
the embedded copy.

Textures resolve across every fetched item, so a torso that references the shared
skin atlas needs the body item in the same build; missing maps are reported
rather than silently white.

The embedded files are retail PlayStation Home 1.86 content. The game is
abandonware and its developer, Sony's London Studio, is closed; these are the rig
definitions the entire catalogue references — four skeletons, no art. They come
from the rig objects `…00000010-00000000` / `…00000001` (`SKELETON_V2/`).

Verified end to end: the male skeleton suit resolves to `T034`, builds to 719,452
bytes / 1,177 verts / 52 humanoid bones, and passes both oracles — Unity
(`avatar_is_human: true`, 0 validation errors) and Blender (`ok: true`). A
skeleton-suit plus cowboy hat built with no `--skn` at all gives 1,012,788 bytes,
1,681 verts, and passes Unity with the same zero errors.

### Outfit picker

`serve` hosts a single-page picker at `http://127.0.0.1:8080/`:

| Route | Returns |
|---|---|
| `GET /` | the picker page (embedded in the binary) |
| `GET /manifest.json` | the catalogue manifest as built by `manifest` |
| `POST /build` | `{"items":[uuid,…],"name":"…"}` → `{"url":"/out/depot/serve/<slug>.vrm"}` |
| `GET /out/<path>` | a built file, path-traversal refused |

The build endpoint calls the same `build` code path the CLI uses. That is the
reason for a local server instead of a WASM port: a second exporter implementation
in the browser would be able to drift from the one the oracles validate, and a
shared bug between preview and export is exactly what this project tests against.

Items are shown as a thumbnail grid (three columns at 400 px), each card carrying
its name and slot. Selecting one that claims a slot replaces whatever held that
slot (a three-slot outfit evicts a torso), and the preview is `GLTFLoader` on the
produced GLB — no VRM-specific viewer needed to see geometry, since a VRM is a
skinned GLB. three.js is loaded from unpkg, so the page needs network access even
though the asset pipeline does not.

**The picker opens on a complete avatar.** Home's body is not one mesh: the head,
the bare hands (which include the whole bare arm) and the bare feet are ordinary
catalogue items, and the body is covered by the starting clothes. The defaults
come from the game's own **rig objects** (`…00000010-00000000` male,
`…00000010-00000001` female), whose `compulsory_components` and
`custom_components` name the head and a default for every slot. `/config` returns
them and the picker preselects them:

| slot | male | female |
|---|---|---|
| Head | `…00090000` | `…01090000` |
| Hair | `…00010001` Spiky | `…01010001` Ponytail |
| Hands | `…00020000` Bare Hands | `…01020000` Bare Hands |
| Feet | `…00050000` Smart Shoes | `…01050002` Bar Shoes |
| Tors | `…00030000` T-Shirt | `…01030009` T-Shirt |
| Legs | `…00040000` Jeans | `…01040000` Blue Jeans |

There is no bare torso or legs mesh, so those two defaults are the clothing Home
started with. They are ordinary selections: picking anything in a slot replaces
its default and clicking one removes it. An `Outfits` item is a combined top and
trousers, so it evicts both.

Two catalogue quirks this needed fixing. The male head is catalogued as `Race`,
which is now surfaced as a `Head` slot. The female head, `Female01_Head_DATA`, is
filed under `FacialHair` (its model is `FEMALE01_HEAD`), so a female picker showed
no head and offered her face as "facial hair"; both heads are now `Head` and named
"Default Head".

### The face

The head object marks its skin colour map `format: generated, source:
MaleHeadColour`, and the game's executable contains the machinery that fills it
(`ActorGeneratedTexture`, `TexGen`, parameters `SkinTone`, `EyeColour`,
`EyebrowColour`, `LipstickColour`, …). That is the player's *customised* face.
For the **default** face nothing needs reversing: the head's MDL material still
names the baked textures the engine overrides, and they are ordinary files.

| material | named by the MDL | |
|---|---|---|
| skin | `male01_skin_head_white_c/n/s.dds`, `female01_skin_head_white_c/n/s.dds` | full face: skin tone, lips, lids, blush, ears |
| eyes | `generic01_eye_browndark_c.dds` | iris |
| body skin | `generic_shared_textures/characters/{male01,female01}_skin_body_white_c/s.dds`, `_n.dds` | the bare arm of any hands item that is not Bare Hands |

They live on the game disc, not in the item's own archive, so `shared.rs` lists the
smallest depot objects that happen to bundle each one (a male head-texture
object, a female one, an eye object, and a small bare-feet item per gender for the
body atlas; about 0.3–0.7 MB each). `build` notices
which referenced textures nothing provides, fetches those archives once, and
caches them under `out/depot/build/_shared/`. Texture lookup is by exact path
first, then by case-insensitive file name across every root, which is also what
makes Linux and macOS work (the depot is upper case, the MDL lower case).

The body atlas matters more than it looks. Hands items such as gloves or the Fox
Tail are complete hand-and-arm meshes in two parts: the item's own texture for
the glove or tail, and the shared skin for the bare forearm. Only the Bare Hands
archive carried that atlas, so picking any other hands item (which correctly
evicts Bare Hands, one item per slot) left the forearm untextured and white.

Verified: the baked map lands on the Home head mesh with every feature on its
vertex, so the two share a UV layout.

**Eyebrows.** The female map has thin brows painted in; the male map has none,
because the game composited them at runtime from
`Male01_Eyebrows_{Thin,Mono,Medium,Thick}_lod{1,2,3}.agf` in the male rig object
(`…00000010-00000000`, under `CHARACTERS_V2/MALE/MALE01/HEAD/TEXGEN/`). `agf.rs`
decodes them. AGF is a greyscale mask in the head's UV space, not geometry:

```
"AGF\0"  u32 width  u32 height  u32 palette count (256)      big-endian
palette  count × [A R G B]       a greyscale ramp: 0 below index 56, up to 0xd0
table    (height/4) × u16        byte size of each chunk, padded to 16 bytes
chunks   each = 4 rows × width palette indices, PackBits-style:
           high bit set  -> run of (b & 0x7f) copies of the next byte
           otherwise     -> literal of b bytes
         zero-padded to a multiple of 16
```

`LOD1` is 512×512, the same size as the head colour map, so the mask lands pixel
for pixel (a smaller LOD is stretched). `face.rs` blends a tint over the skin
map wherever the mask has coverage, and `build` does so when it resolves a
default skin map, fetching the gender's rig archive (`…_T034`, about 2.4 MB,
cached) for the masks.

**Correction.** Both genders get a brow layer. An earlier version gave the
female none, on the belief that her map has brows painted in. That is true of the
*black, asian and latina* head maps (which are other people's paintings), but her
default white map has only faint eyelid shading, so she had no brows at all until
this fix. Her masks are `Female01_Eyebrows_{Thin,Medium,Thick,Drawn}`.

What was recovered and what was chosen: the format, the mask, the style names and
the colour palette (each swatch is a dark and a light tone) are read from the
data. The menus name no *default*, so the style ("Normal") and colour (the
midpoint of the `browndark` swatch) are picked, in `face::LAYERS`. How the game
combined the swatch's two tones is not known: the baked asian/latina/black brows
are hand paintings (they do not follow any mask), so they cannot test it.

### Eyebrow and eye colour

`--brow <swatch|#rrggbb>` and `--eyes <name|#rrggbb>` on `build`, `vrm` and
`outfit`, and `brow` / `eyes` fields in the `/build` request. The picker has a
swatch row and a custom colour picker for each. Unset, both are byte-identical
to the default.

**Eyebrows** are recolourable exactly as the game did it, because they were never
baked: a mask tinted at runtime. The 15 swatches are the character creator's own
(`EyebrowsColour`, identical for both genders, `face::BROW_PALETTE`); any other
colour is a custom tint.

**Irises are different, and my first approach to them was wrong.** In the game each
eye colour was its own hand-painted 64×64 texture (`Generic01_eye_{bluedark,
bluelight,browndark,brownlight,brownmid,greenmid}_C.dds`). The depot has only
`browndark`, and the other eye textures in the corpus are different artwork, so I
concluded there was nothing to fit a recolour against. **That was wrong: the game
install has all six** (see the next section), and they differ from my guesses in
structure, not just colour. `eyes.rs` still recolours the one texture the depot
gives us: inside the measured iris disc (centre of the map, radius 13.1 px) it keeps
the texture's own fibre and shading and replaces its mean colour, leaving the
sclera, veins and pupil alone. Colours are the *apparent* iris colour: the iris is
dark and the engine lights it, so the texture mean is the colour times a fixed
gain. `browndark` is the identity. The other five presets are approximations
and should be replaced by the real textures when a game install is available.

### Eyebrow style

`--brow-style thin|mono|normal|thick|drawn` (a `brow_style` field; a dropdown in the
picker). The male has Thin, Mono, Normal and Thick, the female Thin, Normal, Thick
and Drawn, as in the creator. Asking for one the body lacks warns once and keeps
the default. Normal is the default and is byte-identical to before.

### Body width, and what the character creator is made of

`--body-width -100..100` (a `body_width` field; a slider in the picker).
`--body-height -100..100` (`body_height`; also a slider) is **not** a morph and
does not share this machinery - see "Body height" below.

**Home's face and body shapes are morph targets, and the model parser used to throw
them away.** Each MDL element has a blend table that the reference loader reads and
discards (`mdl::parse_blend` decodes it):

```
targets   count x { u32 name hash, u32 blend index }        hash = ~CRC32(name)
shape     u32 streams, offset, u32 position hash
streams   count x { u32 elements, f32 scale, offset }
elements  u16 vertex + 3 x i16 delta                        delta = i16 / 32767 * scale
```

Every body piece (clothing and bare skin alike) carries `fatshape` and `thinshape`,
and the head carries the same pair for the neck, so the body width slider is
exactly these two. Measured on the male torso, fat is +16 mm on average (78 mm at
the belly) and thin -7 mm, so the slider is asymmetric, as in the game. The deltas
are baked into the bind pose before anything else touches the geometry. Male
chest 32 / 37 / 39 cm and waist 35 / 37 / 44 cm at thin / normal / fat.

### Gender

`serve` starts on one body but the picker can switch: the Body selector refills
skin ramp, brow styles, face sliders, presets and item pool from `/config`, which
now carries both genders, and each build passes `gender` through to the child
(`build --gender male|female`). Both bodies' skeletons are embedded, so a switch
needs no files on disk.

**That switch exposed a real bug.** `face::shape_groups` picked the rig to probe by
a match that was crossed and then wrong - male resolved the *female body*
(`0x2DA3BC3F`), whose bones share almost nothing with the face. The male slider
list collapsed to **2 groups** and the picker offered 4 face sliders instead of 26.
Both sexes must resolve their own **head** aux rig (`0xDE082E6B` male,
`0x8B2A7276` female); the slider groups drive face bones, not body bones. Corrected,
each side yields 15 groups / 25-26 sliders, and `each_sex_builds_its_own_slider_list`
fails with "Male gave only 2 groups" if the ids are crossed again.

### Body height

`--body-height -100..100`. The customisation XML puts `BodyHeight` on the vertical
axis of the same "Body Width and Height" grid that carries `BodyFatness`
(`HUMANFEMALE_CHARACTERCUSTOMISATION.XML`, menu `Body`), and presets store it as
control 10 - but unlike width it drives **no morph at all**:

- Every body part carries only `fatshape` and `thinshape`. Enumerating the blend
  tables of 40 female body, clothing and head models yields exactly those two plus
  the face targets.
- The ELF names no height bone, joint or shader constant. The only `atg_fa_ctrl_*`
  handles are five face controls (`head_height_width`, `head_slope_depth`,
  `neck_length_thickness`, `nose_length_angle`, `neck_weight_fat`).
- No data file other than the customisation XML mentions `BodyHeight`, and it maps
  the slider to nothing but itself.

So height is a **skeleton transform**: every bone's parent-relative translation is
scaled uniformly (`body::apply_height`). That is what PS Home's rigged control
chain produces anyway, and scaling translations rather than bone scales leaves
limb thickness alone - which is the whole point of separating height from width.
Full travel is +-10% (`1 + v/10`): the menu randomises within +-50 of a +-100
slider, the same order as the +-3% head-width knob. Verified: head top 1792.7 mm
at 0, 1952.8 mm at +100% (x1.100), 1632.5 mm at -100% (x0.900).

The one honest gap: the game's exact percentage is not recoverable from the files
on disk, so the 10% figure is a reasoned choice matching Home's slider range, not
a constant extracted from the executable.

**The head** has 51 targets on the face element, 13 on the eyelashes and 8 on the
eye cover, with deltas up to 35 mm. Names recovered by hashing candidates against
them: `jawopen`, `jawout`, `jawin`, `jawleft`, `jawright`, `blink_l`, `blink_r`,
`lipsdepth_l/r`, `lipsfullness_up/down`. Forty-six of the 55 distinct targets are
still anonymous. By their geometry the anonymous ones are:

| indices | what | evidence |
|---|---|---|
| 4-11, 31-39 | lips and mouth corners, mostly in left/right pairs | 70-370 vertices on `FACE_lips_mod`, mirrored in x |
| 14-30 | brows, eye sockets and lids, in pairs | vertices on `FACE_*_brow_mod` / `eyesocket` |
| 24, 50 | nose flare, left and right | 111 vertices on `noseflare` |
| 41, 42, 44-47, 49 | whole-face morphs (1,100-1,400 vertices each) | seven of them |
| 43, 48 | neck fat / thin | `Spine3`, `Neck1_*` bones, 280-390 vertices |

Seven whole-face morphs plus the unmorphed base are eight, and the creator's bone
structure menu has eight types (White, EastAsian, Asian, Black, MiddleEast, Latino,
NativeAmerican, NativeAustralian). That fits the base mesh being White. **Which
morph is which race is not established**; the control rig's list order is a
hypothesis, not evidence.

**The control rig.** `HumanMale_HeadControlRig.xml` lists 39 controls
(`atg_fa_ctrl_*`) and the face has a 93-bone skeleton of `FACE_*_mod` bones, so
the knobs drive both bones and morphs. `male_head.rig` (`FD05`) is a table of 57
name hashes, 34 of which are those control names; the rest of the file and the
mapping from a control to its targets and bones are **not decoded**. The 11 face
menus map onto the controls (each two-axis grid is one control with a positive and a
negative target).

**What is in the game install, and what is not**

`USRDIR` is a developer install (`HomeDeveloper.self`, 01.86.09), and its BAR
archives are **not encrypted**. An earlier version of this section said they were,
and was wrong: the "noise" came from reading entries at absolute file offsets. The
layout, from `Home.BAR.dll`; the eight examined top-level archives contain 2,887
entries, none using method 3:

```
header   u32 0xADEF17E1, u32 (version << 16 | flags), i32 priority, i32 id, u32 files
         endianness is whatever makes the magic read correctly; flags: 1 ZTOC, 2 LeanZLib
ZTOC     u32 compressed length, then a deflate block (raw if LeanZLib, else zlib)
         holding the table; the data region starts at 20 + 4 + length, padded to 4
table    files x { i32 path hash, u32 offset | method, u32 size, u32 stored size }
         method = low 2 bits: 0 zlib, 1 stored, 2 EdgeZLib, 3 needs an external cipher
         offset is RELATIVE to the data region, not the file
EdgeZLib chunks of { u16 stored, u16 size (big-endian) } then raw deflate
path     h = h * 37 + c over the lower-cased path, '/' separators, 32-bit
```

(Paths are only hashes; entries are named by hashing strings from the executable.
No entry used method 3.) What this opened up, none of it in the depot:

- **All six iris textures** (`generic01_eye_{bluedark,bluelight,browndark,
  brownlight,brownmid,greenmid}_c.dds`, 2,176 bytes each) are in `COREDATA.BAR`,
  same layout and geometry as the one we ship. My recolour approximations were
  visibly wrong against them: `brownlight` is a multi-tone **hazel** iris, not a
  brown, and `bluelight` is a grey-blue. One recolour of the dark-brown texture
  cannot reproduce that structure, so these should be used directly.
- **Skin feature layers**, as 512x512 `.agf` masks (16, in three LODs each), all in
  `COREDATA.BAR`: the freckles (green channel is the broad density across the nose
  and cheeks, blue the individual dots), two eyeliner/eyelid shapes, a large
  eye-area shadow mask, face and body wrinkle intensity, and mid-grey relief maps
  that look like wrinkle normal deltas. Three are blank placeholders (alpha 0).
  Their names are not recovered, so which is which is read from their shape.
  Some use the green or blue palette channel, not red.
- **`preset1`-`preset42`** thumbnails (`avatars/preset%d.dds`, 128x128 DXT1 with a
  mip chain, 42 distinct images) and portraits (`.png`) for the character preset
  menu, text lists of which presets each region offers (`Preset41, Preset42,
  Preset21..26, Preset2, Preset1, ...`, 18-20 names each, with several one-line
  "default preset" files), and the six default-avatar headshots
  (`avatars/defaultm-01..03.jpg`, `defaultf-01..03.jpg`, 128x128 JPEGs).
- **The skin swatches** (`SW_skin_1..12.dds`, 128x128), the UI palette icons. Their
  colours run from (225,184,162) to (65,36,21), much wider than the ramp in
  `skin.rs`, which was fitted to the baked ethnic head textures. They are what the
  menu *drew*, not what the engine *lit*, so I have not changed the ramp.
- The character viewer's data (`CVDATA.BAR`): the head models, both head rigs
  (`.rig`), both control-rig XMLs and the viewer's asset manifest.
- **Nested BARs.** `LOCAL_CORE_OBJECTS.BAR` holds 131 BARs (one per core object:
  object definition, resources, localisation, scripts, repertoires; 2,147 entries,
  all decodable) and the two avatar objects' definitions, which list the files an
  avatar is made of (`FaceDefinition` = `male_head.rig`, `FaceCustomisation` and
  `RigSettings` = the CharacterCustomisation XML, `control_rig`, `emotes`, the
  eyebrow `.agf` files).

**Preset settings recovered**

All 42 `avatars/preset1.avtr` through `avatars/preset42.avtr`, and the six
`avatars/default{m,f}-0{1,2,3}.avtr` files, are in `COREDATA.BAR`. Their
`clot` block contains clothing UUIDs; `cust` contains customisation data.
In all 48 records, a big-endian clothing count at offset 24 is followed at
offset 28 by that many 16-byte UUIDs, immediately followed by `cust`.
All 48 extracted records start with `clot`, contain `cust`, and end with
`endb`. Their complete customisation schema is not yet decoded. Earlier
versions of this document incorrectly described these records as cloth
simulation data and said the preset settings could not be found.

Inspect a preset from your own install:

```sh
pshome-cli preset /path/to/USRDIR/COREDATA.BAR 1
```

The JSON contains the rig, clothing, collections, original control words and
decoded modern control indices, including legacy palette colours. Values are
signed game bytes (RGB channels above 127 wrap negative); `null` means a control
is unavailable, including the missing word in presets 27–40. The executable's
optional runtime hair-colour override is not represented. This command inspects
settings only.

To select a preset in the picker, start the server with
`--game-dir /path/to/USRDIR`. The dropdown includes presets for the selected
body; it reports missing clothing instead of silently omitting items.

What a preset selection applies **today** is its clothing, its skin tone and its
body width. The skin control is **inverted** relative to `--skin`: measured
against the preset portraits, control 2 is the darkest tone and 11 the lightest,
while `skin.rs` index 0 is the original white maps, so the preset's value is
mapped to `11 - control`. Verified in the picker: preset 2 (control 5) selects
swatch 6.
Control 9 is `BodyFatness` (`0x13cdfc` assigns ID 9 immediately after the name
comparison), which is the same quantity as `--body-width`, so it drives the
verified `fatshape`/`thinshape` morphs. Preset 8, for example, is +90%.

Everything else needs the compiled face evaluator and is **not** applied: face
shape, race/ethnicity weights, skin tone, eyebrows, makeup, wrinkles, freckles
and body height. The reader exposes those values faithfully, but the exporter
does not consume them, so the picker does not pretend to reproduce them.

The debug executable loads the names from `Avatars/Presets/<locale>.txt`,
falling back to `en-GB`; the default-avatar lists use
`Avatars/Defaults/{Male,Female}/<locale>.txt`. It loads each selected record
from `Avatars/<name>.avtr` (`0x950cc`), rather than from the presets-list
directory. These files are inside the archive even though the loose
`USRDIR/AVATARS` directory is empty.

The loader at `0x950cc` reads each block as a four-byte tag and big-endian
version, then uses the block-specific parser's returned end pointer. `cust`
version 140 reads 107 big-endian words; the legacy parser reads 89 and maps
their indices to modern controls. The game uses each word's signed low byte.
Presets 27–40 declare version 140 but have only 106 words before `cltn`;
presets 41–42 have 107. In this debug executable the former therefore consume
the `cltn` tag as a control and do not continue parsing that block normally.
Treat this as a version mismatch, not a fully understood alternative layout.

**Control rig mapping**

The debug executable contains the facial expressions, not just the `FD05` rig
data. `ControlRig.cpp` at `0x540880` selects one of two compiled expression
sets, with 364 arguments and 46 evaluator functions, or 366 arguments and 48
functions. At `0x53ff30` it resolves expression arguments to mesh and blend-target
indices; the rig also binds arguments to skeleton joints. The embedded male
`FD05` definition is byte-identical to the mapped C160 `male_head.rig`.

The control-record initializer at `0x135308` provides rig-handle hashes and
axes, while `0x1343fc` binds ordinary controls to those handles. Control bytes
are normalized by `0.01`. Several controls use special paths for body, skin,
and colors rather than direct rig inputs.

**The expression sets themselves are decoded.** Each is built by a constructor
(`0x557ce8` female, `0x574f80` male) into a struct whose fields are: argument
count (+0x08), a 16-byte descriptor array (+0x0c) of `{index, type, component,
hash}`, the joint-angle/translation/scale vector vectors (+0x10, +0x18, +0x28),
a sorted rig-handle hash table (+0x2c) with its count (+0x30), the scalar-argument
count (+0x40) and an optional `{hash, float}` default table (+0x44). Female:
366 arguments, 23/35/66 vectors, 3 rig hashes, 29 scalars. Male: 364 arguments,
23/35/63 vectors, 3 rig hashes, 29 scalars.

Types are 0 = rig-handle vector component, 1 = joint angle, 2 = joint
translation, 3 = scalar (the morph/expression outputs), 6 = joint scale. The 100
(female) and 97 (male) type-0 arguments are the evaluator's true inputs, and only
the race controls' hashes appear in the small rig-hash table, which is why skin,
makeup and the face-shape knobs cannot be reproduced without running the
formulas. Every one of the head's morph targets is a type-3 output hash, so the
hash table is also the whole control-to-morph mapping.

The formulas are now executed by the exporter. `face_eval` interprets the
extracted PowerPC subset, and `pshome-cli face <male|female> [CONTROL=VALUE ...]`
prints the morph weights a set of control values produces:

```sh
pshome-cli face female 41=-0.5
# {"active":[{"hash":"403B8FB2","weight":0.5}, ...],"arguments":366,"sex":"female"}
```

`0x403B8FB2` is `jawopen`. The expression is **two-sided**: negative input opens
the jaw, so `-1` gives weight 1 and `+1` gives 0. Zero input leaves every output
at zero. That sign convention is the game's, verified from its own code rather
than guessed.

Getting the interpreter faithful took three real bugs, each found by comparing
against the Python harness: `fsel`/`fmr`/`fneg`/`fabs` share their low XO bits
and need the full 10-bit XO; the formulas load float constants from `.rodata`
(emitted as `CONST_WORDS`) that a code-only reader returned as zero; and a
branch or call leaving the extracted region is the shared epilogue, not an
error.

Those weights are applied on export with `--face`:

```sh
pshome-cli outfit HEAD.mdl --skn BODY.skn --head-skn FACE.skn -o out.vrm --face 41=-1
# face      1 control(s) -> 2 morph weight(s), 2 element(s) changed
```

The evaluator's weights are keyed by the head's own blend-target hashes, so they
go through the same morph path body width uses and are baked into the bind pose.
Verified on the female head: `41=-1` moves 609 vertices in the jaw region
(y 1.50-1.65 m, below the nose) downward by up to 35 mm and forward by up to
31 mm, while the rest of the head is untouched.

### Textures from your own install

`--game-dir /path/to/USRDIR` answers textures no item archive carries. The head
and eye maps live only inside the game's BARs, so without it a head exports
plain white:

```
without --game-dir : textures  6 resolved, 3 missing
with    --game-dir : textures 14 resolved, 0 missing
```

All seven head materials gain a base-colour map, and the export grows from
359 KB to 802 KB. Verified in a viewer: skin, irises, lips and shading, against
a flat white head.

The lookup is by the exact relative path the model names, lower-cased and
hashed - no directory walk. Walking `USRDIR` would be minutes of I/O over ~300k
files, and the models already carry full paths. Loose files still win when
present, so a corpus and a game install can be combined.

### Makeup

`--makeup eyeliner,eyeshadow` paints the character creator's makeup onto the
head map, and the picker has the same four layers as swatches (it only shows
them when `--game-dir` is set, since the masks live in `COREDATA.BAR`):

| layer | mask | coverage | where it lands |
|---|---|---|---|
| `eyeliner` | `AD45ADFC` (blue) | 1.7% | lower lid line |
| `eyeliner_upper` | `EC098631` (red) | 0.7% | upper lid line |
| `eyeshadow` | `18178FF3` (green) | 21.6% | band over the eyes |
| `lip_nose_band` | `39596589` (green) | 9.4% | nose and mouth |

Named by exporting each on its own and rendering it, not from the flattened
masks: one that looks like a pair of cheek discs in image space lands on the
face's midline once UV-mapped. For the same reason **no blusher is claimed** -
the cheek layer is still unidentified, and four of the sixteen masks are blank
placeholders.

Colour and strength follow the creator's sliders (`name=0..1`); tint values are
approximations for the default eyeliner/eyeshadow colours.

The archive's other twelve 512x512 masks are **not** colour layers and are not
composited as any: nine paint the whole face flat with a spine ridge, a brow
ridge and eye/lip creases - the skin-feature and wrinkle controls - and five of
those sit at a uniform ~0.50 grey with ~0.78 peaks, so they are relief maps.
Four more are sparse detail maps under 7% coverage. Rendering them in colour is
what exposed this: they tint the whole head.

### Face shape

The creator's grid labels are in `HUMANFEMALE_CHARACTERCUSTOMISATION.XML`.
The ELF function at `0x13C53C` assigns explicit control indices; its string
comparison order is not the control-index order.

The user-facing names the grid axes belong to - "Skull Width and Height" is
`HeadWidth`/`HeadHeight`, "Cranium Width and Scale" is
`CraniumWidth`/`CraniumScale`, and so on - come from that XML's `ITEM_GRID`
blocks.

The settings constructor at `0x135308` assigns rig-handle hashes and axis
flags to control indices. The expression set references the same handles.
For the female set, Eyes Spacing / Height map to arguments 150 / 149, Eyes
Angle / Size to 152 / 151, and Lips Width / Height to 124 / 123. The picker
exposes the recovered creator controls for both bodies and applies mapped
face values from presets. The female `RaceNewAsian` handle aliases arguments
40 and 41, so both receive the same input.
The descriptor extractor must preserve the constructor's initialization
register: both constructors enter the initialization branch with `r3 = 1`
and copy it to `r30`. Treating `mr` as a no-op incorrectly recorded both male
Lips Depth / Fullness descriptors as component 0. The corrected descriptors
select separate components.

The mapping was the whole difficulty. A joint argument selects a 12-byte record
`{handle, -1, orient}` from `exprset+0x14/0x1c/0x44`; that handle is `~CRC32` of
the bone name in **lower case** (`0xa7b8f40f` is `tongue_01`) and is resolved at
runtime by `0x808A18`. It is *not* the record index - record 0 is the tongue while
bone 0 is Spine3 - which is why using the index swung the whole head by 247 mm.
All 23 angle, 35 translation and 29 scale handles resolve against the head rig
for both bodies.

On the export path the channels move the face bones, and the deformation is
appended to the head's skin matrix as `pose(a) * inverse(bind(a))`: passing the
deformed skeleton in as if it were the bind pose cancels exactly, because the
skin matrix inverts the pose it is handed. Verified: the jaw pivot (arg 41, 22
deg) moves 169 vertices by up to 32 mm, the eyesockets 109, the tongue 116. A
regression test fails if the jaw ever moves a vertex by more than 0.10 m.

Scale needed a real field. `SK08` stores rot and translation only, and the
"fold scale into the bone's translation" shortcut does nothing to a scale-only
helper joint: its own offset is not what moves the face, scaling its children's
is. `BoneXform` and `BoneWorld` now carry `scale`, `Pose::compose` multiplies a
parent's scale into its child's offset, and `world_matrix` includes it, so the
affine inverse was generalised off the orthonormal `Rᵀ` path. Three knobs that
moved nothing now move faces: arg 134 1275 vertices, arg 124 564, arg 131 70.

The FD05 table is sorted by hash - it is the binary-search index the control
resolves through - so a control's slot is its position in that ordering, not its
control number. That is why the numbering appears shuffled.

`/config` also exposes evaluator arguments in `face_groups`, grouped by the
bones they affect. These groups are diagnostic, not creator menus; the picker
instead uses `creator_face_controls`, derived from the verified handle and axis
mappings.

**The creator's coordinate space is -100..100, and the expression set takes -1..1.**
One divide by 100 bridges them, and it is the only conversion: the XML authors no
slider limits (only a `RANDOMISE_MIN/MAX` of -50..50, which is the "randomise"
button's range, not the slider's), while presets store values across the full
-100..100 - 38 shape controls hit +/-100 in the presets. The compiled formulas
saturate at unit input, so -1..1 is exactly full travel and anything past it is a
slider with a dead end. Measured progression for three controls, menu 25/50/75/100:
head width 0.6/1.3/1.9/2.6 mm, eye scale 0.7/1.5/2.2/2.9 mm, race weight
5.5/10.9/16.4/21.9 mm - all smooth and monotonic, with no cliff.

**The expression set takes -1..1, not menu units.** Each compiled formula is
authored for that range - head width is `1 + v/35`, eye scale `1 + v/7` - so a
menu value of 50 must arrive as 1.0. Feeding menu units straight in put the
eyeball at 8x and the head at 698 mm; dividing by 1000 made every knob invisible.
The conversions are therefore one divide by 50 for menu sliders and by 100 for
presets (stored on a -100..100 scale).

Preset 2, which previously spiked the eyes 5x: the seven head elements now sit
within -17 %..0 % of the neutral head and the export produces 5 morph weights
across 4 elements. Two tests pin this - head width at +1 must be 1.0286, and no
single argument at +1 may move a channel by 60 or more.

**Build time is dominated by PNG encoding**, not by fetching or geometry: a
512x512 map deflates for 125-300 ms and a full avatar has ~17 distinct maps, while
everything up to the VRM write takes 0.18 s. Two fixes, both with byte-identical
output: the texture resolver memoises per build (several materials name the same
eye/teeth maps, which were encoded twice), and finished PNGs are cached on disk
keyed by a hash of the decoded pixels. A full avatar build went 3.35 s -> 0.37 s
(9x), verified identical by md5 and the same 29 resolved textures.

**Duplicate morph hashes must be applied once.** The expression set names one
blend target from every argument that feeds it: a race control reports its target
three times at weight 1.0. `body::apply` used to add each in turn, so the target
was applied three times and the shape looked torn - RaceWhite at full weight moved
21.9 mm where the game intends 7.3 mm, and all eight races at once moved 95.2 mm
instead of 31.7. Duplicates are now merged by taking the weight once.

**Morph coverage.** 49 arguments produce a morph; 11 of them belong to a creator
control (the eight races, `LipsDepth`, `LipsFullness`, `RaceNewAsian`). The other
38 address internal bone lanes - `tongue_01`, `FACE_scale_mod`, `FACE_skull_mod`
and so on - or are the duplicate weight-scaled block at 342+. So the creator's own
control set is fully wired: nothing it exposes is missing, and the remainder is
machinery, not a gap.

**The two bodies number arguments independently**: argument 80 is
`CraniumAsymmetryX` on the female table but `HeadWidth` on the male, and fifteen
such collisions exist. A preset exported for one body and rebuilt against the
other's indices would move a different control, so the tables are kept per-body
and a test asserts they stay distinct.

The male table is now verified against real geometry: the male head, body and
face skeletons are fetchable from the depot (`build 00000000-00000000-00000000-01090000`
resolves them under `CHARACTERS_V2/MALE/MALE01` and `depot/rigm`).

Fixing that exposed a second bug: `Look::face_sex` defaults to female and nothing
derived it from the skeleton, so a **male export evaluated the female expression
set**. Its handles do not exist in the male rig, so every male control was inert -
the export reported "0 bones moved" and the geometry never changed. The export now
takes the sex from the chosen head rig. With that, male preset 3 applies 4 morph
weights across 4 elements and moves 39 bones, and a single male joint control moves
the geometry along the axis it targets (FACE_scale_mod on Z: -2.15%).

The female creator's eye axes resolve as follows: spacing 150, height 149,
angle 152, size 151, droop 154 and overhang 153. These are expression argument
indices, not creator-control numbers.

The second argument block (342 and up) repeats the shape knobs at a fraction of
their range - identical morph targets, smaller peaks - so it is left out rather
than offered as a duplicate set of sliders. Each was found
by running the evaluator at 1.0 and keeping the non-zero outputs; an argument is
labelled by the bone its handle resolves to, or else by its morph hash, because
the game does not name most of them. `/build` accepts `face=[[arg, value], ...]`
and the result was checked end to end: jaw 169 vertices / 32 mm, scale 1398
vertices / 5.3 mm in the served VRM.

`--face` takes the **argument** index, not the control number. Use
`pshome-cli face female <arg>=1` to see which morphs a value produces.

### What an actual render shows

The measurements above are geometry; rendering the exported VRM is what exposed
the remaining faults. Rendering the head alone is correct - tinted skin, painted
brows, eyes, nose, lips, ears all where they belong. Rendering the full avatar
shows two defects that no vertex count could:

- ~~**Grey hair.**~~ Fixed. The hair colour map is a neutral grey fibre atlas -
  every opaque pixel of the female ponytail is exactly `r == g == b`, mean
  `(61,61,61)` - so it is luminance detail awaiting a colour, and the swatch must
  be *multiplied* in, which keeps the fibre shading. Hair shares the eyebrow
  palette: the creator's `HairStyleColour` and `EyebrowsColour` menus list the
  same 15 `SW_Hair_*` swatches in the same order. `--hair <swatch|#rrggbb>` (and
  `hair` on the picker's `/build`) tints it; verified on the exported texture,
  auburn giving `(24,6,0)` and blue `(7,9,26)` where both were `(61,61,61)`.
- ~~**Ragged hairline.**~~ Fixed. Hair carries its coverage in a separate alpha
  map (`_a.dds`, wired through `alphaMap`), and that map's edge is a soft strand
  feather - 18.5k partial pixels, not a binary cut. The material was `alphaMode
  MASK` at cutoff 0.2, which slices that feather into a hard sawtooth. Rendering
  the same asset both ways settled it: MASK spikes every strand tip, BLEND keeps
  them. A material with an alpha map now blends.

  The earlier note blamed the colour atlas's own alpha; measuring the exported
  alpha showed it matching the `_a.dds` map (18,618 partial pixels against
  18,469), so the map *was* being applied and the cutout was the real fault.
  The old choice was deliberate - Home draws hair blended *with* z-write, which
  glTF cannot express, and cut-out avoids overlapping cards sorting wrongly. The
  hair here is a shell rather than a stack of cards, so there is nothing to sort.

Both were visible only in a render, which is why the earlier work - all of it
verified by displacement and vertex counts - missed them.

### Bone structure (race)

The creator's eight "Bone Structure" types are the race controls 1-8. The
evaluator drives them, but the head meshes carry **disjoint** sets of race
blendshapes:

| body | controls with geometry | output morphs |
|---|---|---|
| female | 1, 5, 7 | 3 sculpts (6.5 / 10.9 / 13.3 mm peak) |
| male | 1, 4, 8 | 3 sculpts |

The rest emit nothing at any weight, so selecting them is a no-op rather than an
error: the head simply has no shape for it. Verified by exporting each and
measuring vertices moved >2 mm (83 / 190 / 68) and by rendering them: brow
ridge, eye depth, nose width and jaw differ, which is what "bone structure"
means.

The mapping from a control to a menu type is **not** established, and the two
bodies do not share it, so the CLI takes the raw control number (`--face 1=1`)
rather than a race name. Naming them would be a guess.

### Live expressions

Exports also carry the head's morphs as real glTF targets, so a VRM viewer can
animate them instead of baking one expression in:

| expression | target | vertices | motion |
|---|---|---|---|
| `aa` | `jawopen` | 609 | 35 mm down, 31 mm forward |
| `blinkLeft` | `blink_l` | 27 | 9 mm, mean x +0.030 |
| `blinkRight` | `blink_r` | 27 | 9 mm, mean x -0.035 |
| `blink` | both eyelids | - | the pair, for an auto-blinker |

Every primitive declares the same target list (glTF requires it), and a
primitive that has no delta for a target gets an explicit all-zero accessor. The
one vertex shared by `blink_l` and `blink_r` is where the two lids meet.
Left and right are checked against geometry, not the hash's name: the two means
are mirrored about the face's centre.

Morph deltas are carried through the head rebake with the same per-vertex skin
blend as POSITION, as directions rather than points - the base position already
picked up each bone's translation.

**What is feasible, in order of value**

1. ~~Load the real irises and skin maps from the user's install~~ - done, see
   `--game-dir` below.
2. Race morphs, once the target-to-race mapping is checked. The evaluator already
   produces the race blendshape weights; only their identity is unverified.
3. Makeup, from the COREDATA layer masks (already extracted, not yet applied).
4. ~~More expression presets.~~ `head_expressions` emitted only the targets with a
   VRM preset slot (`aa`, `blink`, `blinkLeft`, `blinkRight`) and silently dropped
   the rest. The seven named head targets are all jaw or eyelid, and four of the
   jaw ones - `jawin`, `jawout`, `jawleft`, `jawright` - have no preset name, so
   they now go under `expressions.custom`, which the schema leaves open for
   exactly this. Nine custom expressions are emitted where there were none.
   The 46 unnamed targets stay unbound: naming them is a guess unless the name
   hashes to the target, which is how `pout`, `ee` and `oo` were found, and the
   rest of the guess space produced nothing.

### Skin tones

The picker has a row of 12 swatches (`--skin 0..11` on `build`, `vrm` and
`outfit`; a `skin` field in the `/build` request). Tone 0 is the original maps,
and with it the output is byte-identical to before.

Home let the player choose among twelve swatches (`SW_skin_1..12`), but the
icons are not in the corpus and the menu has no RGB, so **the game's twelve
colours are not recoverable**. What is recoverable is its baked tones. The depot
has body atlases for white, asian, latino/latina and black (and a grey that is
the chrome droid's, which is not a human tone and is left out). Those turn out
to be the white atlas scaled per channel: tinting the white map by
`tone colour / white colour` reproduces each baked atlas to a mean error of
1.4–3.4 levels out of 255 (`skin.rs` documents the check; grey, being a flat
desaturated grey, does not fit and errs by 4–5.5).

So a tone is a skin colour on a ramp through those four anchors, and the white
head and body maps are scaled by it: tone 1, 5, 8 and 12 are Home's own baked
white, asian, latino/latina and black, the other eight are interpolated between
them. The same factor goes on the head and the body so the neck seam keeps its
relationship. Normal and specular maps are untouched, and the eyebrows are
composited after the tint so they keep their colour.

**Why not just use the baked tone maps?** They were tried first and rejected on
sight: the baked *head* maps come from specific outfits. The male latino head has
a goatee painted into it, and the female asian, latina and black heads carry
heavy eye shadow, lipstick and blush. Swapping the file would give the tone plus
someone's makeup.

Limits: only the maps named `{male01,female01}_skin_{head,body}_white_c.dds` are
tinted, so an item that carries its own skin texture under another name keeps
its colour. Freckles, brow wrinkles and the other `SkinFeatures` sliders are not
reproduced.

**Still missing:**

- **Face shape.** It is driven by a control rig (`atg_fa_ctrl_*`: ethnicity
  blends, jaw, brows, nose…), not by the mesh. The default is the raw mesh.
- **Hair colour.** Hair renders grey because its tint is the game's
  `HairStyleColour`, which is generated at runtime. (Item colour *variants*, such
  as the Home T-Shirt, are not missing: see "Textures come from OBJECT.XML".)

The head is bound to the body skeleton through the engine's own bone mapping (the
head rig's `mapping_bones`: `Spine3`, `Neck`, `Neck1`, `Head`, shoulders), so the
neck keeps deforming with the head. There is no jaw or eye movement yet.

**Head alignment.** Both head rigs have a root pitched by a few degrees (5.5° on
the female, 4.6° on the male), so their vertices are not in `Spine3`'s frame. A
rigid attach by `Spine3` rotated the head a second time, pitching it up and
pushing it back about 3 cm at the nose. The per-bone mapping above removes that
for both genders.

This was first "fixed" for the male only. The female looked unaffected because
the embedded female head rig had been taken from a suit bundle, whose root has no
rotation; with the canonical rig her head moves **+34.5 mm** forward (nose tip z
0.081 → 0.117). See the next section for why the source file mattered.

**The embedded skeletons are the rig objects', not a suit's.** A clothing
bundle's own `.SKN` has the same id and bone lengths as the canonical rig but may
be a *posed* variant. The male `MALE01_FULLBODYSUIT_DISCOBOT1.SKN`, which is what
was first embedded (byte-identical), has a 72° elbow and a 61° hand twist that the
plain male mesh does not (12 bones differ). Every build of plain male items
therefore had a forearm pointing forward out of a straight mesh, and the sleeves,
weighted to helper bones the repair did not know the names of
(`LeftArm_Helper1`, not `LeftArmTwistHelper1`), stayed behind as the arm rose. The
embedded female head, `FEMALE_HEAD_BASE.SKN`, lacked the root pitch.

The canonical `SKELETON_V2/*.SKN` are byte-identical across all 19–20 copies of
each rig object in the local corpus. The embedded female body and male head
already matched them. A way to catch this again: for a bare-arm item, every arm
joint should sit inside its own mesh. The female did; the male's hand joint was
11 cm above its mesh.

**Selection builds immediately.** There is no separate Build step: a pick or
unpick debounces 350 ms and rebuilds, with a dirty flag so a second change during
a build re-runs once it finishes. The button remains for a manual retry.

**T-pose pivot is switchable.** The `T-pose pivot` selector sends `pivot:
"upperarm" | "shoulder"` with the build and the server forwards it as
`--tpose-pivot`. Changing it rebuilds immediately. `upperarm` (default) keeps the
arm height correct and, after the weight repair, a clean shoulder; `shoulder`
raises the arms to chin height and distorts the torso — it is kept for comparison.

**Names and previews come from psho.me.** The catalogue's `<tags>` only covers
97% of clothing and leaves the rest showing internal filenames. `manifest
--names` merges psho.me's pipe-delimited `All_Items.xml`, which indexes 66,678
uuids — 13,879 of our 14,340 items (96.8%), 9,701 of 9,876 clothing (98.2%) — and
adds the content author too. Thumbnails are `https://psho.me/OBJECTS/<uuid>/
ITEM.PNG` (640×640), loaded lazily per row with the slot's initial as a fallback
if the image is missing.

Two catalogue details the picker depends on:

- **Display names are English.** `<tags>` repeats once per locale and the parser
  used to keep whichever came last, so an English UI showed `punta`, `Corto`,
  `Raya lado`. It now prefers `en-GB`, then any `en-*`, then the first locale as a
  fallback. 297 of 9,876 clothing items have no `<tags>` at all and fall back to
  their filename.
- **Rig uuids separate the genders.** Every clothing item carries exactly one of
  two rigs; the depot's `Male01_*` models all carry `…-00000010-00000000` and the
  `Female01_*` ones `…-00000010-00000001`. `serve --gender` reports the matching
  rig at `/config`, and the picker hides the other body's items by default
  (`show all genders` reveals them). Counts follow: 4,997 of 9,746 wearable items
  are for the male body.

Verified in a real browser: 9,746 wearable items listed, male skeleton suit plus a
cowboy hat builds and renders in T-pose with a working download, and selecting the
female suit evicts the male one from the `Outfits` slot. The file the UI produced
(1,012,796 bytes) passes Unity with `avatar_is_human: true`, 0 validation errors
and 52 humanoid bones.


## Layout

```
crates/pshome-format/   SK08, HM/MR04, DDS, PNG, rig, pose, T-pose, VRM, GLB
crates/pshome-cli/      skeleton/model/texture inspection, GLB and VRM export
crates/pshome-wasm/     the exporter for the browser
web/                    standalone page: wasm + bundled data, no server
```

`pshome-format` has no dependencies and no rendering code. The exporter must stay
independent of any viewer: a shared bug between preview and exporter would be
invisible, so correctness is checked against external oracles — structure against
the glTF spec, and geometry by rendering the *exported* GLB and comparing it to
the source mesh.

### Standalone web bundle

`tools/build-web.sh` produces a static `web/` that builds avatars entirely in the
browser — no server, no subprocess. Everything above the network boundary is the
same Rust the CLI runs:

```
web/index.html        the picker, with the fetch/build endpoints replaced by wasm
web/pkg/              pshome_wasm.wasm (~650 KB) and its glue
web/data/coredata.bar   committed: presets + makeup masks, not on the depot
web/data/manifest.json  committed: the catalogue, from the game's own XML
web/data/config.json    generated by `serve --web-only` at build time
```

`coredata.bar` and `manifest.json` are committed because nothing can regenerate
them without a retail install: the first is a game archive, the second comes from
`OBJECTCATALOGUE.xml`. Both are long-abandonware data, and without them a
published page has no presets and no item list. `config.json` is *not* committed -
it is derived from those two, so `--web-only` regenerates it and it cannot drift.

`--web-only` writes the data and exits instead of binding a port, and it reads
`COREDATA.BAR` from the bundled copy when no `--game-dir` is given. The config
carries `has_core_data` rather than a path, so a published build does not leak the
directory of the machine that produced it.

**Publishing.** `.github/workflows/pages.yml` builds the bundle and deploys it to
GitHub Pages on every push to `master`. The page needs no server: `web/` is static
and every avatar is assembled in the browser, with depot archives fetched from
HuggingFace at runtime. Paths in the page are relative, so it works unchanged from
a project subpath (`/<repo>/`) - verified by serving the built site under one.

**The pipeline had to leave the CLI to make this work.** It reached every input
through `std::fs` and `PathBuf`, neither of which exists in a browser, so the
steps now live in `pshome-format::export` and take models parsed from bytes plus a
texture-resolver closure. `pshome-cli` calls the same function, so there is one
implementation rather than a second one that can drift. Verified byte-identical:
the same outfit hashes the same before and after the move.

Three path details only show up in a browser, because the depot is a zip rather
than a tree:

- Archives store files as `OBJECTS/<uuid>/CHARACTERS_V2/...` while models name
  `characters_v2/...`, so texture lookup needs a **suffix** match on a path
  boundary. A bare-filename match is not enough: `shared textures/x.dds` and
  `head/textures/x.dds` share a leaf name.
- Several items ship their own copy of a shared map (the body-skin atlas rides
  along in feet, hands and outfit archives). Those copies are identical, so the
  lookup takes the shortest key rather than refusing as ambiguous.
- A shared-texture archive also carries an `OBJECT.XML`. Building *every* object in
  the tree therefore pulls in unrelated models — the male head arrives with the
  female one and they fight over the same vertices — so only the object
  directories contributed by the *selected items* are built.

Textures resolve to the same bytes as the CLI's, which is checked by comparing
material and image counts and rendering both.

## License

MIT — see `LICENSE`. The four embedded skeletons are the only game data in the
repository; meshes and textures are fetched at build time and never redistributed.

## Next

1. **Manifest bootstrap**: fetch the catalogue XML and archive log from the depot
   on first run, so `serve` needs no arguments and no local files.
2. **Body requirement**: refuse to export a torso with no body mesh, which is
   valid but renders an invisible avatar.
3. Optional: fold the shoulder pivot out of the UI now that weight repair makes
   the upper-arm pivot clean; it survives only as an A/B comparison.
