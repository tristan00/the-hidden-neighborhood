# Camera-mode and map audit: for each place, build the sandbox map for the menu's box round it, run a scripted route
# and cycle third person -> first person -> free camera, taking a picture in each, at several times of day. Also one
# overhead picture at noon. The script clock is fixed-step, so every hour shows the animal at the same instants.
# Usage: pwsh tools/capture_cameras.ps1 [-Places hacienda,weston] [-Hours 7,12,19.5,23] [-Out docs/sandbox/audit-ca]
# Writes OUT/<place>/<hour>-<NN>-<mode>.png, OUT/<place>/overhead.png and OUT/<place>/run-<hour>.txt (the run's log).
# Routes are map metres from the SW corner of the 800 m box (see tools/route_grid.py to pick them).
param(
    [string[]]$Places = @(),
    [string[]]$Hours = @("7", "12", "19.5", "23"),
    [string]$Out = (Join-Path $(if ($env:URBAN_LIFE_DATA) { $env:URBAN_LIFE_DATA } else { Join-Path $env:LOCALAPPDATA "urban_life" }) "tmp/audit-ca"),
    [string]$Species = "raccoon",
    [string]$Style = "",
    [string]$Cache = (Join-Path $(if ($env:URBAN_LIFE_DATA) { $env:URBAN_LIFE_DATA } else { Join-Path $env:LOCALAPPDATA "urban_life" }) "cache"),
    [string]$Exe = "target/release/urban_life.exe",
    # Only the noon overhead picture (no route runs).
    [switch]$OverheadOnly
)
$all = [ordered]@{
    hacienda   = @{ lat = 37.269222; lon = -121.959948; route = "330,407 371,407r 371,446r 410,446r 371,446r 371,400r 385,392 388,384 442,384r 442,352 442,332 432,322" }
    weston     = @{ lat = 37.278973; lon = -121.979142; route = "330,399 377,399r 377,379 339,379 340,371 339,379 377,379 387,410r 391,447r 391,470r 391,447 418,447 426,452" }
    saidel     = @{ lat = 37.252163; lon = -121.941246; route = "350,425 400,416r 408,410 408,398 408,388 400,382 432,373r 428,350r 428,325r" }
    pineforest = @{ lat = 37.251526; lon = -121.904456; route = "390,381 375,417r 395,432r 420,400r 452,350r 425,395r 400,440 418,452 445,440 455,432" }
    chateau    = @{ lat = 37.671922; lon = -121.755560; route = "360,417 395,417r 407,410 407,372r 404,345r 440,337r 425,350 425,395r 407,390 407,412 404,425 404,438 404,455" }
}
$Places = @($Places | ForEach-Object { $_ -split "," } | Where-Object { $_ })
$Hours = @($Hours | ForEach-Object { $_ -split "," } | Where-Object { $_ })
if ($Places.Count -eq 0) { $Places = @($all.Keys) }
# Picture times on the script clock and the camera for each: third, first, free, round and round.
$times = @(5, 12, 19, 26, 33, 40, 47, 54, 61)
$modes = @("third", "first", "free")
function Get-Bbox($lat, $lon, $size) {
    $ky = 6371008.8 * [Math]::PI / 180.0
    $kx = $ky * [Math]::Cos($lat * [Math]::PI / 180.0)
    $dlat = $size / 2.0 / $ky; $dlon = $size / 2.0 / $kx
    return ("{0:F7},{1:F7},{2:F7},{3:F7}" -f ($lat - $dlat), ($lon - $dlon), ($lat + $dlat), ($lon + $dlon))
}
foreach ($p in $Places) {
    $pl = $all[$p]
    if (-not $pl.route) { Write-Host "$p has no route yet, skipped"; continue }
    $dir = "$Out/$p"
    New-Item -ItemType Directory -Force $dir | Out-Null
    $bbox = Get-Bbox $pl.lat $pl.lon 800
    $common = @("--sandbox", "--bbox", $bbox, "--cache-dir", $Cache, "--species", $Species)
    if ($Style) { $common += @("--style", $Style) }
    foreach ($h in $(if ($OverheadOnly) { @() } else { $Hours })) {
        $argv = $common + @("--hour", $h, "--script", "route", "--route", $pl.route, "--quit-after", "75")
        for ($i = 0; $i -lt $times.Count; $i++) {
            $m = $modes[$i % 3]
            $t = $times[$i]
            $argv += @("--cam-at", "$($t - 1):$m", "--shot", ("{0}/{1}-{2:D2}-{3}.png@{4}" -f $dir, $h, $t, $m, $t))
        }
        $sw = [Diagnostics.Stopwatch]::StartNew()
        & $Exe @argv 2>&1 | Out-File -Encoding utf8 "$dir/run-$h.txt"
        Write-Host ("{0} hour {1}: {2:N0} s" -f $p, $h, $sw.Elapsed.TotalSeconds)
    }
    # Straight down at noon, 90 m up (above about 100 m the overhead view renders only sky; see the audit README), over the route's first point (the address itself can be inside a house, and an
    # animal started indoors keeps the camera in the room).
    $first = ($pl.route -split " ")[0].TrimEnd("r")
    Set-Content -Encoding ascii "$dir/overhead-at.txt" $first
    $argv = $common + @("--hour", "12", "--at", $first, "--overhead", "--cam-distance", "90", "--shot", "$dir/overhead.png@6", "--quit-after", "7")
    & $Exe @argv 2>&1 | Out-File -Encoding utf8 "$dir/run-overhead.txt"
}
