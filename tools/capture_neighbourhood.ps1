# Capture every route feature and place, day and night, on two presets, in the default style.
# Usage: pwsh tools/capture_neighbourhood.ps1 [-Maps london-hackney,newyork-parkslope] [-Views gap,hole,...] [-Out docs/sandbox/neighbourhood]
# Writes OUT/<map>-<view>-<day|night>.png and OUT/capture-times.txt (wall seconds per capture run; each must be < 60).
param(
    [string[]]$Maps = @("london-hackney", "newyork-parkslope"),
    [string[]]$Views = @("gap", "hole", "pipe", "roofgap", "garden", "street"),
    [string]$Out = (Join-Path $(if ($env:URBAN_LIFE_DATA) { $env:URBAN_LIFE_DATA } else { Join-Path $env:LOCALAPPDATA "urban_life" }) "docs/sandbox/neighbourhood"),
    [string]$Style = "",
    [string]$Exe = "target/release/urban_life.exe"
)
$time = @{ day = "13"; night = "23" }
New-Item -ItemType Directory -Force $Out | Out-Null
$lines = @("map`tview`ttime`tseconds`tresult")
foreach ($m in $Maps) { foreach ($v in $Views) { foreach ($t in @("day", "night")) {
    $file = "$Out/$m-$v-$t.png"
    Remove-Item $file -ErrorAction SilentlyContinue
    $argv = @("--sandbox", "--map", $m, "--species", "raccoon", "--hour", $time[$t], "--view", $v, "--shot", "$file@4", "--quit-after", "5")
    if ($Style) { $argv += @("--style", $Style) }
    $sw = [Diagnostics.Stopwatch]::StartNew()
    & $Exe @argv *> $null
    $sec = $sw.Elapsed.TotalSeconds
    $ok = (Test-Path $file) -and $sec -lt 60
    $lines += ("{0}`t{1}`t{2}`t{3:N1}`t{4}" -f $m, $v, $t, $sec, $(if ($ok) { "ok" } else { "FAILED" }))
    Write-Host $lines[-1]
} } }
$lines | Set-Content "$Out/capture-times.txt"
