# Day captures of the rooftop, street and garden views on both presets.
# Usage: powershell tools/capture_roofs.ps1 [-Out docs/sandbox/roofs/after] [-Hour 13]
# Writes OUT/<map>-<view>-day.png and OUT/capture-times.txt (wall seconds per run; each must be under 60).
param([string]$Out = (Join-Path $(if ($env:URBAN_LIFE_DATA) { $env:URBAN_LIFE_DATA } else { Join-Path $env:LOCALAPPDATA "urban_life" }) "docs/sandbox/roofs/after"), [string]$Hour = "13", [string]$Exe = "target/release/urban_life.exe")
$maps = @("london-hackney", "newyork-parkslope"); $views = @("roofgap", "street", "garden")
New-Item -ItemType Directory -Force $Out | Out-Null
$lines = @("map`tview`tseconds`tresult")
foreach ($m in $maps) { foreach ($v in $views) {
    $file = "$Out/$m-$v-day.png"
    Remove-Item $file -ErrorAction SilentlyContinue
    $sw = [Diagnostics.Stopwatch]::StartNew()
    & $Exe --sandbox --map $m --species raccoon --hour $Hour --view $v --shot "$file@4" --quit-after 5 *> $null
    $sec = $sw.Elapsed.TotalSeconds
    $ok = (Test-Path $file) -and $sec -lt 60
    $lines += ("{0}`t{1}`t{2:N1}`t{3}" -f $m, $v, $sec, $(if ($ok) { "ok" } else { "FAILED" }))
    Write-Host $lines[-1]
} }
$lines | Set-Content "$Out/capture-times.txt"
