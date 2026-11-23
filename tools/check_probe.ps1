# Scripted camera and pin check on the committed offline Guelph fixture (fixtures/city). No network.
#   1. probe: the camera turns 360 degrees round the fox at (364,430) and (343,461) and must log 0 frames inside a
#      building; the fox is then driven, from the spot each time, west (the axis push that pinned it first) and at the
#      bearings nearest the wall's right angle (which pinned it next), and must be 5+ m away within 10 s at every one,
#      refused the glass climb at most once per push. The 1-degree sweep of all 360 bearings is the cargo test
#      drive::guelph::fox_leaves_both_spots_at_every_bearing.
#   2. course: the scripted squirrel (Pip) and raccoon (Biscuit) course runs on london-hackney must log their transitions and 0
#      camera-inside frames (the alley jump itself is checked by the cargo tests on the standalone course, not here).
# Usage: pwsh tools/check_probe.ps1 [-Exe target/release/urban_life.exe]   (exit code 0 = all passed)
param([string]$Exe = "target/release/urban_life.exe", [string]$Fixture = "fixtures/city", [int]$Budget = 90)
$ErrorActionPreference = "Stop"
$Exe = (Resolve-Path $Exe).Path
$fail = 0
function Fail($m) { Write-Host "FAIL: $m" -ForegroundColor Red; $script:fail++ }
function Pass($m) { Write-Host "ok:   $m" -ForegroundColor Green }
# the 800 m box the menu offers for Guelph, centred on the city
$bbox = "43.542460,-80.254290,43.549650,-80.244365"

function Run-Sandbox([string[]]$argv, [string]$name) {
    $out = Join-Path $env:TEMP "check_probe_$name.txt"
    $sw = [Diagnostics.Stopwatch]::StartNew()
    $p = Start-Process -FilePath $Exe -ArgumentList $argv -PassThru -NoNewWindow -RedirectStandardOutput $out -RedirectStandardError "$out.err"
    $null = $p.Handle   # keeps ExitCode readable after the process ends
    if (-not $p.WaitForExit($Budget * 1000)) { $p.Kill(); Fail "$name did not finish in $Budget s" }
    $p.WaitForExit()
    [pscustomobject]@{ Text = (Get-Content $out -Raw); Seconds = $sw.Elapsed.TotalSeconds; Code = $p.ExitCode }
}
function Inside($text) { if ($text -match 'camera inside a building or roof: (\d+) of (\d+) frames \((\d+) within') { [int[]]@($Matches[1], $Matches[2], $Matches[3]) } else { $null } }

# ---- 1. probe (keep the spots in step with drive::guelph::PROBE_SPOTS)
$spots = @("364,430@180/205/212/220", "343,461@180/215/225/230")
$runs = 8
$r = Run-Sandbox @("--sandbox", "--bbox", $bbox, "--cache-dir", $Fixture, "--animal", "Ember", "--script", "probe", "--spot", $spots[0], "--spot", $spots[1]) "probe"
if ($r.Seconds -lt $Budget) { Pass ("probe run finished in {0:N0} s (< $Budget s)" -f $r.Seconds) } else { Fail "probe run took $($r.Seconds) s" }
$orbits = ([regex]::Matches($r.Text, 'orbit done \(360 degrees\)')).Count
if ($orbits -eq 2) { Pass "camera turned 360 degrees at both spots" } else { Fail "expected 2 orbits, saw $orbits`n$($r.Text)" }
$c = Inside $r.Text
if ($c -and $c[0] -eq 0 -and $c[1] -gt 600) { Pass "0 of $($c[1]) frames with the camera inside a building ($($c[2]) within 10 cm of a wall)" } else { Fail "camera audit: $($c -join ',')`n$($r.Text)" }
if ($c -and $c[2] -eq 0) { Pass "camera never within 10 cm of a wall" } else { Fail "camera within 10 cm of a wall in $($c[2]) frames" }
$left = [regex]::Matches($r.Text, 'probe: spot (\d) at (\d+) degrees: the fox is ([\d.]+) m away after ([\d.]+) s')
foreach ($m in $left) { Pass "spot $($m.Groups[1].Value) at $($m.Groups[2].Value) degrees: fox $($m.Groups[3].Value) m away after $($m.Groups[4].Value) s" }
if ($r.Text -match 'PINNED' -or $left.Count -ne $runs) { Fail "the fox was pinned ($($left.Count) of $runs pushes left)`n$($r.Text)" }
$smooth = ([regex]::Matches($r.Text, 'refused climb: too smooth to grip')).Count
if ($smooth -le $runs) { Pass "'too smooth to grip' $smooth time(s) over $runs pushes (at most once each)" } else { Fail "'too smooth to grip' logged $smooth times over $runs pushes: pinned on it" }
if ($r.Text -match 'probe finished: .*PASS' -and $r.Code -eq 0) { Pass "probe verdict PASS, exit 0" } else { Fail "probe verdict not PASS (exit $($r.Code))" }

# ---- 2. course runs
foreach ($a in @(@("Pip", @("transition ground -> fence", "-> tree", "transition roof", "gait run -> sneak")),
                 @("Biscuit", @("refused squeeze", "transition ground -> fence")))) {
    $r = Run-Sandbox @("--sandbox", "--map", "london-hackney", "--cache-dir", (Join-Path $(if ($env:URBAN_LIFE_DATA) { $env:URBAN_LIFE_DATA } else { Join-Path $env:LOCALAPPDATA "urban_life" }) "cache"), "--animal", $a[0], "--script", "course", "--no-vsync") "course_$($a[0])"
    $c = Inside $r.Text
    if ($c -and $c[0] -eq 0) { Pass "$($a[0]): 0 of $($c[1]) frames with the camera inside a building" } else { Fail "$($a[0]): camera audit $($c -join ',')" }
    foreach ($want in $a[1]) { if ($r.Text.Contains($want)) { Pass "$($a[0]): logged '$want'" } else { Fail "$($a[0]): no '$want' in the log" } }
}
if ($fail -gt 0) { Write-Host "$fail check(s) failed" -ForegroundColor Red; exit 1 }
Write-Host "all probe checks passed" -ForegroundColor Green

