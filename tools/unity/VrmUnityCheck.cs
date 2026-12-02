// Headless VRM 1.0 validation through UniVRM in Unity batchmode.
//
// UniVRM is the reference implementation: it parses the extension, builds the
// humanoid rig and can validate it. This script loads a .vrm, runs
// `Humanoid.Validate()`, builds the Avatar and reports geometry, then writes a
// JSON report and sets the process exit code.
//
//     Unity.exe -batchmode -nographics -quit -projectPath <proj> \
//       -executeMethod VrmUnityCheck.Run -vrm <file.vrm> -out <report.json>
//
// Placed under Assets/Editor so it compiles into an editor assembly.

using System;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using System.Linq;
using System.Text;
using UniGLTF;
using UniHumanoid;
using UnityEngine;
using UniVRM10;

public static class VrmUnityCheck
{
    static string Arg(string[] args, string name)
    {
        int i = Array.IndexOf(args, name);
        return i >= 0 && i + 1 < args.Length ? args[i + 1] : null;
    }

    static string F(float v) => v.ToString("0.#####", CultureInfo.InvariantCulture);

    public static void Run()
    {
        var args = Environment.GetCommandLineArgs();
        string vrm = Arg(args, "-vrm");
        string outPath = Arg(args, "-out");

        var sb = new StringBuilder();
        var errors = new List<string>();
        var report = new Dictionary<string, object>();

        sb.Append("{\n");
        sb.Append($"  \"vrm\": \"{(vrm ?? "").Replace("\\", "\\\\")}\",\n");
        sb.Append($"  \"unity\": \"{Application.unityVersion}\",\n");

        Vrm10Instance inst = null;
        try
        {
            // ImmediateCaller makes the async loader complete synchronously, which
            // batchmode needs; the default caller awaits frames that never tick.
            var task = Vrm10.LoadPathAsync(
                vrm,
                canLoadVrm0X: false,
                controlRigGenerationOption: ControlRigGenerationOption.None,
                showMeshes: true,
                awaitCaller: new ImmediateCaller());
            inst = task.GetAwaiter().GetResult();
        }
        catch (Exception e)
        {
            errors.Add("load failed: " + e.GetType().Name + ": " + e.Message);
        }

        if (inst == null)
        {
            errors.Add("no Vrm10Instance produced");
        }
        else
        {
            var humanoid = inst.Humanoid;
            sb.Append($"  \"humanoid_component\": {B(humanoid != null)},\n");
            if (humanoid != null)
            {
                var bones = humanoid.BoneMap.ToList();
                sb.Append($"  \"humanoid_bones\": {bones.Count},\n");
                var missing = new List<string>();
                foreach (HumanBodyBones b in Enum.GetValues(typeof(HumanBodyBones)))
                {
                    if (b == HumanBodyBones.LastBone) continue;
                    if (humanoid.GetBoneTransform(b) == null) missing.Add(b.ToString());
                }
                sb.Append($"  \"humanoid_missing\": {missing.Count},\n");
                sb.Append($"  \"humanoid_missing_names\": [{string.Join(", ", missing.Take(20).Select(m => "\"" + m + "\""))}],\n");

                // The spec-level validation UniVRM performs on the humanoid map.
                var validations = humanoid.Validate().ToList();
                var errs = validations.Where(v => v.IsError).ToList();
                var warns = validations.Where(v => !v.IsError).ToList();
                foreach (var v in errs.Take(10)) errors.Add("humanoid: " + v.Message);
                sb.Append($"  \"validation_errors\": {errs.Count},\n");
                sb.Append($"  \"validation_warnings\": {warns.Count},\n");
                sb.Append($"  \"validation_messages\": [{string.Join(", ", validations.Take(10).Select(v => "\"" + (v.IsError ? "ERR " : "WARN ") + v.Message.Replace("\"", "'") + "\""))}],\n");

                try
                {
                    var avatar = humanoid.CreateAvatar();
                    sb.Append($"  \"avatar_created\": true,\n");
                    sb.Append($"  \"avatar_is_human\": {B(avatar != null && avatar.isHuman)},\n");
                    sb.Append($"  \"avatar_human_bones\": {(avatar != null ? avatar.humanDescription.human.Length : 0)},\n");
                    if (avatar == null || !avatar.isHuman) errors.Add("Avatar.isHuman is false");
                }
                catch (Exception e)
                {
                    sb.Append("  \"avatar_created\": false,\n");
                    errors.Add("CreateAvatar failed: " + e.Message);
                }
            }
            else
            {
                errors.Add("Vrm10Instance.Humanoid is null");
            }

            // Geometry: skinned renderers and their world bounds.
            var smrs = inst.GetComponentsInChildren<SkinnedMeshRenderer>();
            int verts = smrs.Sum(r => r.sharedMesh != null ? r.sharedMesh.vertexCount : 0);
            int boneTotal = smrs.Sum(r => r.bones != null ? r.bones.Length : 0);
            sb.Append($"  \"skinned_renderers\": {smrs.Length},\n");
            sb.Append($"  \"skinned_vertices\": {verts},\n");
            sb.Append($"  \"renderer_bones\": {boneTotal},\n");
            sb.Append($"  \"unskinned_renderers\": {inst.GetComponentsInChildren<MeshRenderer>().Length},\n");

            if (smrs.Length > 0)
            {
                Bounds b = smrs[0].bounds;
                foreach (var r in smrs.Skip(1)) b.Encapsulate(r.bounds);
                sb.Append($"  \"bounds_min\": [{F(b.min.x)}, {F(b.min.y)}, {F(b.min.z)}],\n");
                sb.Append($"  \"bounds_max\": [{F(b.max.x)}, {F(b.max.y)}, {F(b.max.z)}],\n");
                sb.Append($"  \"bounds_size\": [{F(b.size.x)}, {F(b.size.y)}, {F(b.size.z)}],\n");

                // T-pose: hands level with the upper arms. Judge the residual as an
                // angle: 1.4 cm over a 0.47 m arm is 1.7 degrees, and a fixed
                // millimetre budget punishes short avatars for no reason.
                var la = humanoid?.GetBoneTransform(HumanBodyBones.LeftUpperArm);
                var lh = humanoid?.GetBoneTransform(HumanBodyBones.LeftHand);
                var ra = humanoid?.GetBoneTransform(HumanBodyBones.RightUpperArm);
                var rh = humanoid?.GetBoneTransform(HumanBodyBones.RightHand);
                if (la != null && lh != null && ra != null && rh != null)
                {
                    float dl = Mathf.Abs(lh.position.y - la.position.y);
                    float dr = Mathf.Abs(rh.position.y - ra.position.y);
                    float spanL = Mathf.Max(Mathf.Abs(lh.position.x - la.position.x), 1e-6f);
                    float spanR = Mathf.Max(Mathf.Abs(ra.position.x - rh.position.x), 1e-6f);
                    float angL = Mathf.Atan2(dl, spanL) * Mathf.Rad2Deg;
                    float angR = Mathf.Atan2(dr, spanR) * Mathf.Rad2Deg;
                    sb.Append($"  \"tpose_left_dy\": {F(dl)},\n");
                    sb.Append($"  \"tpose_right_dy\": {F(dr)},\n");
                    sb.Append($"  \"tpose_left_angle_deg\": {F(angL)},\n");
                    sb.Append($"  \"tpose_right_angle_deg\": {F(angR)},\n");
                    sb.Append($"  \"tpose_horizontal\": {B(angL < 5f && angR < 5f)},\n");
                    sb.Append($"  \"tpose_left_outboard\": {F(lh.position.x - la.position.x)},\n");
                    sb.Append($"  \"tpose_right_outboard\": {F(ra.position.x - rh.position.x)},\n");
                    if (!(angL < 5f && angR < 5f)) errors.Add($"arms not horizontal: {angL}/{angR} deg");
                }
                else
                {
                    errors.Add("humanoid arm/hand transforms not resolvable");
                }
            }
            else
            {
                errors.Add("no SkinnedMeshRenderer found");
            }
        }

        bool ok = errors.Count == 0;
        sb.Append($"  \"ok\": {B(ok)},\n");
        sb.Append($"  \"errors\": [{string.Join(", ", errors.Select(e => "\"" + e.Replace("\\", "\\\\").Replace("\"", "'").Replace("\n", " ") + "\""))}]\n");
        sb.Append("}\n");

        string json = sb.ToString();
        Debug.Log("=== VRM UNITY VALIDATION ===\n" + json);
        if (!string.IsNullOrEmpty(outPath))
            File.WriteAllText(outPath, json);

        UnityEditor.EditorApplication.Exit(ok ? 0 : 1);
    }

    static string B(bool v) => v ? "true" : "false";
}
