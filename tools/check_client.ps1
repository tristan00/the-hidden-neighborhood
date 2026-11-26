# Checks the client on its own task, headless (no window):
#   1. the scripted walk runs through the sim and saves its action log, and `replay` reproduces every tick of it
#      (the client records exactly what the sim did);
#   2. each dev-level requirement script (sneak-behind, eat-front, decoy) is met on a real place.
# Exit code 0 when everything passes, 1 otherwise.
#
#   powershell -File tools/check_client.ps1 [-Place latlon:42.444,-71.228] [-Ticks 4000] [-SkipDevLevels]

param(
    [string]$Place = "latlon:42.444,-71.228",
    [int]$Ticks = 4000,
    [switch]$SkipDevLevels
)

$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
$bin = Join-Path $root "target\release"
$client = Join-Path $bin "urban_life.exe"
$replay = Join-Path $bin "replay.exe"
foreach ($exe in @($client, $replay)) {
    if (-not (Test-Path $exe)) { throw "$exe is missing: cargo build --release -p urban_life -p replay" }
}
$work = Join-Path ([System.IO.Path]::GetTempPath()) "urban_life_check_client"
New-Item -ItemType Directory -Force $work | Out-Null
$failed = 0

function Show-Result([string]$name, [bool]$ok, [string]$detail) {
    $tag = if ($ok) { "ok  " } else { "FAIL" }
    Write-Output ("  {0} {1,-44} {2}" -f $tag, $name, $detail)
    if (-not $ok) { $script:failed++ }
}

# 1. Headless walk, then replay of its log.
$log = Join-Path $work "headless.log"
$out = & $client --headless --map test-map --ticks $Ticks --log $log 2>&1 | Out-String
Show-Result "headless walk ($Ticks ticks)" ($LASTEXITCODE -eq 0) $out.Trim()
if ($LASTEXITCODE -eq 0) {
    $out = & $replay $log --map test-map 2>&1 | Out-String
    Show-Result "replay of the client's log" ($LASTEXITCODE -eq 0) $out.Trim()
}

# 2. Dev-level requirement scripts.
if (-not $SkipDevLevels) {
    foreach ($s in @("sneak-behind", "eat-front", "decoy")) {
        $out = & $client --dev-level garden --place $Place --script $s --headless 2>&1 | Out-String
        $line = ($out -split "`n" | Where-Object { $_ -match "dev:" } | Select-Object -Last 1)
        if (-not $line) { $line = ($out.Trim() -split "`n" | Select-Object -Last 1) }
        Show-Result "dev level garden, $s" ($LASTEXITCODE -eq 0) "$line".Trim()
    }
}

if ($failed -gt 0) {
    Write-Output "check_client: $failed failed"
    exit 1
}
Write-Output "check_client: all passed"
exit 0
