
param(
    [string]$Place = "latlon:42.444,-71.228",
    [switch]$SkipDevLevels
)

$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
$bin = Join-Path $root "target\release"
$client = Join-Path $bin "hidden_neighborhood.exe"
if (-not (Test-Path $client)) { throw "$client is missing: cargo build --release -p hidden_neighborhood -p mechanics" }
$failed = 0

function Show-Result([string]$name, [bool]$ok, [string]$detail) {
    $tag = if ($ok) { "ok  " } else { "FAIL" }
    Write-Output ("  {0} {1,-44} {2}" -f $tag, $name, $detail)
    if (-not $ok) { $script:failed++ }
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
