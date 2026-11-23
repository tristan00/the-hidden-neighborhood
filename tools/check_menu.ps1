# Scripted checks of the start menu against the committed offline city fixture (fixtures/city: Guelph).
# Each run drives the real menu window with --menu-script (type a city, pick it, move the box, pick an animal,
# start), then reads what the launched game printed. No network is used.
#   1. sandbox: the box is moved by drag + arrow keys; the sandbox must log the bbox it received, equal to the
#      moved box, with its centre 300+ m from the city centre.
#   2. main game: started from the menu; it must log "map loaded".
# Usage: pwsh tools/check_menu.ps1 [-Exe target/debug/urban_life.exe]   (exit code 0 = all passed)
param([string]$Exe = "target/debug/urban_life.exe", [string]$Fixture = "fixtures/city", [int]$Budget = 90)
$ErrorActionPreference = "Stop"
$Exe = (Resolve-Path $Exe).Path
$fail = 0
function Fail($m) { Write-Host "FAIL: $m" -ForegroundColor Red; $script:fail++ }
function Pass($m) { Write-Host "ok:   $m" -ForegroundColor Green }

function Run-Menu([string]$script, [string]$name) {
    $out = Join-Path $env:TEMP "check_menu_$name.txt"
    Remove-Item $out, "$out.err" -ErrorAction SilentlyContinue
    $sw = [Diagnostics.Stopwatch]::StartNew()
    $p = Start-Process -FilePath $Exe -PassThru -NoNewWindow -RedirectStandardOutput $out -RedirectStandardError "$out.err" `
        -ArgumentList @("--menu-script", "`"$script`"", "--quit-after", "6", "--cache-dir", $Fixture)
    # the menu hands over to the game and exits; the game quits by itself after --quit-after seconds
    while (-not $p.HasExited -and $sw.Elapsed.TotalSeconds -lt $Budget) { Start-Sleep -Milliseconds 300 }
    if (-not $p.HasExited) { $p.Kill() }
    while ($sw.Elapsed.TotalSeconds -lt $Budget -and (Get-Process -Name "urban_life" -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $Exe })) { Start-Sleep -Milliseconds 300 }
    Get-Process -Name "urban_life" -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $Exe } | Stop-Process -Force
    [pscustomobject]@{ Text = (Get-Content $out -Raw); Seconds = $sw.Elapsed.TotalSeconds; Out = $out }
}

# the city centre the search finds (from the saved Nominatim answer)
$hit = (Get-ChildItem $Fixture -Filter "nominatim_*.json" | Select-Object -First 1 | Get-Content -Raw | ConvertFrom-Json)[0]
$clat = [double]$hit.lat; $clon = [double]$hit.lon

# ---- 1. sandbox
$steps = "screen start;search guelph;pick 0;drag -60 30;key ArrowLeft 6;key ArrowUp 2;animal raccoon;mode sandbox;start"
$r = Run-Menu $steps "sandbox"
if ($r.Seconds -lt $Budget) { Pass ("sandbox run finished in {0:N0} s (< $Budget s)" -f $r.Seconds) } else { Fail "sandbox run took $($r.Seconds) s" }
$sent = [regex]::Match($r.Text, 'menu: start sandbox, box ([-\d.]+),([-\d.]+),([-\d.]+),([-\d.]+)')
$got = [regex]::Match($r.Text, 'sandbox: bbox ([-\d.]+),([-\d.]+),([-\d.]+),([-\d.]+)')
if (-not $sent.Success) { Fail "the menu did not log a sandbox start`n$($r.Text)" }
elseif (-not $got.Success) { Fail "the sandbox did not log a bbox`n$($r.Text)" }
else {
    $a = 1..4 | ForEach-Object { [double]$sent.Groups[$_].Value }
    $b = 1..4 | ForEach-Object { [double]$got.Groups[$_].Value }
    $same = $true; 0..3 | ForEach-Object { if ([math]::Abs($a[$_] - $b[$_]) -gt 1e-6) { $same = $false } }
    if ($same) { Pass "sandbox received the moved box: $($got.Value -replace '^sandbox: ','')" } else { Fail "bbox differs: menu $($a -join ',') sandbox $($b -join ',')" }
    $lat = ($b[0] + $b[2]) / 2; $lon = ($b[1] + $b[3]) / 2
    $d = [math]::Sqrt([math]::Pow(($lat - $clat) * 111195, 2) + [math]::Pow(($lon - $clon) * 111195 * [math]::Cos($clat * [math]::PI / 180), 2))
    $side = ($b[2] - $b[0]) * 111195
    if ($d -ge 300) { Pass ("box centre is {0:N0} m from the city centre (>= 300 m)" -f $d) } else { Fail ("box centre only {0:N0} m from the city centre" -f $d) }
    if ([math]::Abs($side - 800) -lt 1) { Pass ("box is {0:N0} m a side (the default map size)" -f $side) } else { Fail "box side $side m" }
    if ($r.Text -match 'sandbox: map 800 m built') { Pass "sandbox built its 800 m map from that box" } else { Fail "sandbox map not built`n$($r.Text)" }
}

# ---- 2. main game
$r2 = Run-Menu "screen start;search guelph;pick 0;key ArrowLeft 3;animal raccoon;mode main;start" "main"
if ($r2.Seconds -lt $Budget) { Pass ("main game run finished in {0:N0} s (< $Budget s)" -f $r2.Seconds) } else { Fail "main game run took $($r2.Seconds) s" }
if ($r2.Text -match 'map loaded: (\S+) \(([^)]*)\)') { Pass "main game logged: map loaded: $($Matches[1]) ($($Matches[2]))" } else { Fail "main game did not log 'map loaded'`n$($r2.Text)" }

# ---- 3. every named individual the city offers: picked by name, the sandbox spawns that individual's traits
# (expected mass / squeeze / take-off / run come from the roster in crates/traverse/src/traits.rs via the sandbox's own log;
# here we require the right name and species and that no two individuals share a trait line).
$named = @(@("Biscuit","raccoon"), @("Pip","grey_squirrel"), @("Ember","red_fox"), @("Moss","virginia_opossum"), @("Tuck","brown_rat"), @("Sable","striped_skunk"))
$seen = @{}
foreach ($n in $named) {
    $r3 = Run-Menu ("screen start;search guelph;pick 0;animal " + $n[0] + ";mode sandbox;start") ("who_" + $n[0])
    $m3 = [regex]::Match($r3.Text, 'sandbox: (\w+) the (\w+) \(mass ([\d.]+) kg, squeeze ([\d.]+) cm, take-off ([\d.]+) m/s, run ([\d.]+) m/s\)')
    if (-not $m3.Success) { Fail "$($n[0]): the sandbox did not log its individual`n$($r3.Text)"; continue }
    $gotName = $m3.Groups[1].Value; $gotSp = $m3.Groups[2].Value
    if ($gotName -eq $n[0] -and $gotSp -eq $n[1]) { Pass ("menu name {0} spawned {0} the {1}: mass {2} kg, squeeze {3} cm" -f $gotName, $gotSp, $m3.Groups[3].Value, $m3.Groups[4].Value) } else { Fail "asked for $($n[0]) ($($n[1])), got $gotName the $gotSp" }
    $key = ($m3.Groups[3..6] | ForEach-Object { $_.Value }) -join ","
    if ($seen.ContainsKey($key)) { Fail "$($n[0]) has the same traits as $($seen[$key])" } else { $seen[$key] = $n[0] }
}

if ($fail -gt 0) { Write-Host "$fail check(s) failed" -ForegroundColor Red; exit 1 }
Write-Host "all menu checks passed" -ForegroundColor Green
