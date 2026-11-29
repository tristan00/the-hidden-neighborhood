
param(
    [string]$Place = "latlon:42.444,-71.228",
    [switch]$SkipDevLevels
)

$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
$bin = Join-Path $root "target\release"
$client = Join-Path $bin "urban_life.exe"
if (-not (Test-Path $client)) { throw "$client is missing: cargo build --release -p urban_life -p mechanics" }
$failed = 0

function Show-Result([string]$name, [bool]$ok, [string]$detail) {
    $tag = if ($ok) { "ok  " } else { "FAIL" }
    Write-Output ("  {0} {1,-44} {2}" -f $tag, $name, $detail)
    if (-not $ok) { $script:failed++ }
}

$port = 7930
$indoor = "raid_a_larder", "survey_a_house", "survey_through_a_window", "ransack_a_kitchen", "caught_indoors"
foreach ($run in @(@("opossum", @("--skip", (($indoor + "dumpster_dive") -join ","))), @("raccoon", $indoor))) {
    $game = Start-Process -FilePath $client -ArgumentList @("--place", $Place, "--size", "300", "--seed", "3", "--species", $run[0], "--api", "$port", "--quit-after", "900") -PassThru
    Start-Sleep -Seconds 20
    $out = cmd /c "python `"$(Join-Path $root "tools\scenarios.py")`" --attach --port $port $($run[1] -join " ") 2>&1" | Out-String
    Show-Result "scenarios against the game window ($($run[0]))" ($LASTEXITCODE -eq 0) (($out.Trim() -split "`n" | Where-Object { $_ -match "FAIL|Error" }) -join "; ")
    Stop-Process -Id $game.Id -ErrorAction SilentlyContinue
    Start-Sleep -Seconds 2
}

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
