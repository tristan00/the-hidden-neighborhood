# Capture every roster individual alone, from the back, the side and the front, on the same pavement.
# Usage: pwsh tools/capture_models.ps1 [-Out docs/sandbox/models] [-Style toon]
# Writes OUT/<name>-<back|side|front>.png and OUT/capture-times.txt (wall seconds per run; each must be < 60).
param(
    [string]$Out = (Join-Path $(if ($env:URBAN_LIFE_DATA) { $env:URBAN_LIFE_DATA } else { Join-Path $env:LOCALAPPDATA "urban_life" }) "docs/sandbox/models"),
    [string]$Style = "toon",
    [string]$Map = "london-hackney",
    [string]$Exe = "target/release/urban_life.exe"
)
# Camera distance (m) per animal: about 2.5 body lengths, so each fills the frame.
$names = [ordered]@{ Biscuit = "1.9"; Pip = "0.7"; Ember = "1.9"; Moss = "1.4"; Tuck = "0.55" }
$angles = [ordered]@{ back = "0"; side = "90"; front = "180" }
New-Item -ItemType Directory -Force $Out | Out-Null
$lines = @("animal`tangle`tseconds`tresult")
foreach ($n in $names.Keys) {
    foreach ($a in $angles.Keys) {
        $file = "$Out/$($n.ToLower())-$a.png"
        $argv = @("--sandbox", "--map", $Map, "--animal", $n, "--at", "392,408", "--heading", "80", "--hour", "13",
                  "--style", $Style, "--cam-yaw", $angles[$a], "--cam-pitch", "8", "--cam-distance", $names[$n], "--screenshot", $file, "--screenshot-at", "3", "--quit-after", "4")
        $sw = [Diagnostics.Stopwatch]::StartNew()
        & $Exe @argv *> $null
        $sec = $sw.Elapsed.TotalSeconds
        $ok = (Test-Path $file) -and $sec -lt 60
        $lines += ("{0}`t{1}`t{2:N1}`t{3}" -f $n, $a, $sec, $(if ($ok) { "ok" } else { "FAILED" }))
        Write-Host $lines[-1]
    }
}
$lines | Set-Content "$Out/capture-times.txt"


