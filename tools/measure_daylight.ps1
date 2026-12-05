param([string]$Before = (Join-Path $(if ($env:HIDDEN_NEIGHBORHOOD_DATA) { $env:HIDDEN_NEIGHBORHOOD_DATA } elseif ($env:URBAN_LIFE_DATA) { $env:URBAN_LIFE_DATA } else { Join-Path $env:LOCALAPPDATA "hidden_neighborhood" }) "docs/sandbox/roofs/before"), [string]$After = (Join-Path $(if ($env:HIDDEN_NEIGHBORHOOD_DATA) { $env:HIDDEN_NEIGHBORHOOD_DATA } elseif ($env:URBAN_LIFE_DATA) { $env:URBAN_LIFE_DATA } else { Join-Path $env:LOCALAPPDATA "hidden_neighborhood" }) "docs/sandbox/roofs/after"))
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
