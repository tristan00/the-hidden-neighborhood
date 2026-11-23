# Compare before/after day captures: how washed out the rooftops are, and how speckled the distant grass is.
# Usage: powershell tools/measure_daylight.ps1 [-Before docs/sandbox/roofs/before] [-After docs/sandbox/roofs/after]
# Rooftop pixels: the lower half of the roofgap view (rows 360-719), where the follow camera looks at the roof; the
#   share with Rec.709 luminance above 0.9. Required: after <= half of before, on both presets.
# Distant grass: rows 250-330 of the street view (the far verge, 20-60 m out), left half of the image where the grass is;
#   the share with luminance below 0.25. Required: after < before, on both presets.
# Prints one line per preset and exits 1 on a failure.
param([string]$Before = (Join-Path $(if ($env:URBAN_LIFE_DATA) { $env:URBAN_LIFE_DATA } else { Join-Path $env:LOCALAPPDATA "urban_life" }) "docs/sandbox/roofs/before"), [string]$After = (Join-Path $(if ($env:URBAN_LIFE_DATA) { $env:URBAN_LIFE_DATA } else { Join-Path $env:LOCALAPPDATA "urban_life" }) "docs/sandbox/roofs/after"))
Add-Type -AssemblyName System.Drawing
function Share($file, $y0, $y1, $x0, $x1, $test) {
    $bmp = New-Object System.Drawing.Bitmap (Resolve-Path $file).Path
    $n = 0; $hit = 0
    for ($y = $y0; $y -lt [Math]::Min($y1, $bmp.Height); $y += 1) { for ($x = $x0; $x -lt [Math]::Min($x1, $bmp.Width); $x += 1) {
        $c = $bmp.GetPixel($x, $y); $l = (0.2126 * $c.R + 0.7152 * $c.G + 0.0722 * $c.B) / 255
        $n++; if (& $test $l) { $hit++ }
    } }
    $bmp.Dispose(); $hit / [Math]::Max($n, 1)
}
$fail = 0
foreach ($m in @("london-hackney", "newyork-parkslope")) {
    $rb = Share "$Before/$m-roofgap-day.png" 360 720 0 1280 { param($l) $l -gt 0.9 }
    $ra = Share "$After/$m-roofgap-day.png" 360 720 0 1280 { param($l) $l -gt 0.9 }
    $gb = Share "$Before/$m-street-day.png" 250 330 0 640 { param($l) $l -lt 0.25 }
    $ga = Share "$After/$m-street-day.png" 250 330 0 640 { param($l) $l -lt 0.25 }
    $okr = $ra -le $rb * 0.5; $okg = $ga -lt $gb
    if (-not ($okr -and $okg)) { $fail = 1 }
    "{0}: rooftop >0.9 luma before {1:P2} after {2:P2} [{3}]; distant grass <0.25 luma before {4:P2} after {5:P2} [{6}]" -f $m, $rb, $ra, $(if ($okr) {"ok"} else {"FAIL"}), $gb, $ga, $(if ($okg) {"ok"} else {"FAIL"})
}
exit $fail
