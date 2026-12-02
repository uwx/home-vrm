# Headless VRM validation in Unity.
#
# Copies the check script into the project, runs Unity in batchmode against a
# .vrm, and returns Unity's exit code (0 = valid humanoid avatar).
#
#   ./run_validation.ps1 -Vrm out/outfit.vrm -Project out/unityproj
param(
  [Parameter(Mandatory = $true)][string]$Vrm,
  [Parameter(Mandatory = $true)][string]$Project,
  [string]$Unity = "C:/SSDPrograms/Unity/2022.3.22f1/Editor/Unity.exe",
  [string]$Out = "out/unity_report.json"
)

$editorDir = Join-Path $Project "Assets/Editor"
New-Item -ItemType Directory -Force -Path $editorDir | Out-Null
Copy-Item "tools/unity/VrmUnityCheck.cs" $editorDir -Force

# The check needs an asmdef: ImmediateCaller lives in UniGLTF.Utils, which is
# not auto-referenced.
@'
{
  "name": "VrmUnityCheck",
  "references": ["UniGLTF.Utils", "UniGLTF", "VRM10", "UniHumanoid"],
  "includePlatforms": ["Editor"],
  "autoReferenced": true
}
'@ | Set-Content -Path (Join-Path $editorDir "VrmUnityCheck.asmdef") -Encoding utf8

$outDir = Split-Path $Out -Parent
if (-not $outDir) { $outDir = "." }
$absOut = Join-Path (Resolve-Path $outDir).Path (Split-Path $Out -Leaf)
$log = Join-Path (Resolve-Path $outDir).Path "unity_run.log"

$proc = Start-Process -FilePath $Unity -Wait -PassThru -ArgumentList @(
  "-batchmode", "-nographics", "-quit",
  "-projectPath", (Resolve-Path $Project).Path,
  "-executeMethod", "VrmUnityCheck.Run",
  "-vrm", (Resolve-Path $Vrm).Path,
  "-out", $absOut,
  "-logFile", $log
)

if (Test-Path $absOut) { Get-Content $absOut }
exit $proc.ExitCode
