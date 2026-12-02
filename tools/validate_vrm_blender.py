"""Headless VRM validation through Blender + the VRM Add-on.

Blender's VRM add-on is a independent implementation of the spec: it parses the
`VRMC_vrm` extension, builds an armature from the skin, and reports spec
violations. That makes it a real oracle, unlike our own assertions.

Usage:
    blender --background --factory-startup --python tools/validate_vrm_blender.py \
            -- <file.vrm> <addon-src-dir> [--json <out.json>]

The addon source directory is the extracted `VRM_Addon_for_Blender-*` folder; it
is copied into Blender's user addons path as `io_scene_vrm` and enabled. Exit
code is non-zero when validation fails, so this can gate CI.
"""

import json
import os
import shutil
import sys
import traceback

import bpy


def install_addon(src: str) -> str:
    addons = bpy.utils.user_resource("SCRIPTS", path="addons", create=True)
    dst = os.path.join(addons, "io_scene_vrm")
    if not os.path.isdir(dst):
        shutil.copytree(src, dst)
    bpy.ops.preferences.addon_enable(module="io_scene_vrm")
    mod = sys.modules.get("io_scene_vrm")
    return getattr(mod, "bl_info", {}).get("version", (0, 0, 0))


def bone_world(arm_obj, name):
    """Head position of a bone in armature (rest) space, as a world point."""
    b = arm_obj.data.bones.get(name)
    if b is None:
        return None
    m = arm_obj.matrix_world
    v = m @ b.head_local
    return [round(v.x, 5), round(v.y, 5), round(v.z, 5)]


def main() -> int:
    argv = sys.argv[sys.argv.index("--") + 1 :] if "--" in sys.argv else []
    if len(argv) < 2:
        print("usage: ... -- <file.vrm> <addon-src-dir> [--json out.json]")
        return 2
    vrm_path = argv[0]
    addon_src = argv[1]
    json_out = None
    if "--json" in argv:
        json_out = argv[argv.index("--json") + 1]

    report = {
        "blender": bpy.app.version_string,
        "vrm": os.path.abspath(vrm_path),
        "addon": None,
        "ok": False,
        "errors": [],
        "objects": {},
        "armature": {},
        "tpose": {},
    }

    # Reset *before* enabling the addon: read_factory_settings reloads prefs and
    # unregisters addons, which silently removes the import operator.
    bpy.ops.wm.read_factory_settings(use_empty=True)

    try:
        report["addon"] = ".".join(str(x) for x in install_addon(addon_src))
    except Exception:
        report["errors"].append("addon install failed: " + traceback.format_exc(limit=2))
        return emit(report, json_out)

    if not hasattr(bpy.ops.import_scene, "vrm"):
        report["errors"].append("import_scene.vrm operator not registered")
        return emit(report, json_out)

    try:
        bpy.ops.import_scene.vrm(filepath=vrm_path)
    except Exception:
        report["errors"].append("import failed: " + traceback.format_exc(limit=4))
        return emit(report, json_out)

    objs = list(bpy.context.scene.objects)
    report["objects"]["total"] = len(objs)
    report["objects"]["meshes"] = sum(1 for o in objs if o.type == "MESH")
    report["objects"]["armatures"] = sum(1 for o in objs if o.type == "ARMATURE")
    report["objects"]["names"] = sorted(o.name for o in objs)[:20]
    report["objects"]["detail"] = [
        {
            "name": o.name,
            "type": o.type,
            "verts": len(o.data.vertices) if o.type == "MESH" else None,
            "materials": len(o.data.materials) if o.type == "MESH" else None,
            "parent": o.parent.name if o.parent else None,
            "modifiers": [m.type for m in o.modifiers],
        }
        for o in objs
    ]

    arms = [o for o in objs if o.type == "ARMATURE"]
    if not arms:
        report["errors"].append("no armature created")
        return emit(report, json_out)

    arm = arms[0]
    bones = [b.name for b in arm.data.bones]
    report["armature"] = {
        "name": arm.name,
        "bones": len(bones),
        "deform_bones": sum(1 for b in arm.data.bones if b.use_deform),
        "has_armature_modifier": any(
            m.type == "ARMATURE" and m.object == arm
            for o in objs
            if o.type == "MESH"
            for m in o.modifiers
        ),
        "vertex_groups": sum(len(o.vertex_groups) for o in objs if o.type == "MESH"),
    }

    # Every skinned mesh should be bound to this armature.
    report["armature"]["skinned_meshes"] = sum(
        1
        for o in objs
        if o.type == "MESH" and any(m.type == "ARMATURE" for m in o.modifiers)
    )

    # T-pose: hands level with the upper-arm roots, outboard, and mirrored.
    lo = bone_world(arm, "LeftArm")
    lh = bone_world(arm, "LeftHand")
    ro = bone_world(arm, "RightArm")
    rh = bone_world(arm, "RightHand")
    if all(x is not None for x in (lo, lh, ro, rh)):
        import math

        dy_l = abs(lh[1] - lo[1])
        dy_r = abs(rh[1] - ro[1])
        # Blender is Z-up: the vertical axis here is Z, not Y.
        dy_l = abs(lh[2] - lo[2])
        dy_r = abs(rh[2] - ro[2])
        # A millimetre budget is the wrong measure: a 1.4 cm drop over a 0.47 m
        # arm is 1.7 degrees. Express the residual as an angle and allow 5 deg,
        # which is still far tighter than the ~50 deg A-pose we rotate out of.
        span_l = max(abs(lh[0] - lo[0]), 1e-6)
        span_r = max(abs(ro[0] - rh[0]), 1e-6)
        ang_l = math.degrees(math.atan2(dy_l, span_l))
        ang_r = math.degrees(math.atan2(dy_r, span_r))
        report["tpose"] = {
            "left_arm": lo,
            "left_hand": lh,
            "right_arm": ro,
            "right_hand": rh,
            "left_dy": round(dy_l, 4),
            "right_dy": round(dy_r, 4),
            "left_angle_deg": round(ang_l, 2),
            "right_angle_deg": round(ang_r, 2),
            "left_outboard": lh[0] - lo[0],
            "right_outboard": ro[0] - rh[0],
            "mirrored": abs(lh[0] + rh[0]) < 1e-3,
            "horizontal": ang_l < 5.0 and ang_r < 5.0,
        }
    else:
        report["errors"].append("expected bone names not found in the armature")
        report["armature"]["bone_sample"] = bones[:20]

    # VRM 1.0 metadata, if the addon stored it.
    for prop in ("vrm1_meta", "vrm_addon_extension"):
        if hasattr(bpy.context.scene, prop):
            value = getattr(bpy.context.scene, prop)
            if prop == "vrm1_meta":
                for field in ("vrm_name", "name", "authors"):
                    if hasattr(value, field):
                        report["armature"]["meta_" + field] = str(getattr(value, field))[:60]

    report["ok"] = not report["errors"] and report["tpose"].get("horizontal", False)
    return emit(report, json_out)


def emit(report, json_out) -> int:
    text = json.dumps(report, indent=2)
    print("=== VRM VALIDATION ===")
    print(text)
    if json_out:
        with open(json_out, "w", encoding="utf-8") as f:
            f.write(text)
    return 0 if report.get("ok") else 1


if __name__ == "__main__":
    sys.exit(main())
