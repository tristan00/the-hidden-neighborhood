param([string]$Dir = (Join-Path $(if ($env:HIDDEN_NEIGHBORHOOD_DATA) { $env:HIDDEN_NEIGHBORHOOD_DATA } elseif ($env:URBAN_LIFE_DATA) { $env:URBAN_LIFE_DATA } else { Join-Path $env:LOCALAPPDATA "hidden_neighborhood" }) "docs/sandbox/styles"), [string[]]$Styles = @("place"),
      [string[]]$Views = @("street", "garden", "rooftop"))
Add-Type -AssemblyName System.Drawing
$w = 640; $h = 360
foreach ($v in $Views) {
    foreach ($t in @("day", "night")) {
        $bmp = New-Object System.Drawing.Bitmap ($w * 2), ($h * 2)
        $g = [System.Drawing.Graphics]::FromImage($bmp)
        $g.InterpolationMode = [System.Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
        $font = New-Object System.Drawing.Font "Segoe UI", 16, ([System.Drawing.FontStyle]::Bold)
        for ($k = 0; $k -lt $Styles.Count; $k++) {
            $f = [IO.Path]::Combine((Get-Location).Path, "$Dir/$($Styles[$k])-$v-$t.png")
            if (-not (Test-Path $f)) { continue }
            $im = [System.Drawing.Image]::FromFile($f)
            $x = ($k % 2) * $w; $y = [int][Math]::Floor($k / 2) * $h
            $g.DrawImage($im, $x, $y, $w, $h)
            $g.FillRectangle([System.Drawing.Brushes]::Black, $x, $y, 150, 28)
            $g.DrawString($Styles[$k], $font, [System.Drawing.Brushes]::White, $x + 4, $y + 1)
            $im.Dispose()
        }
        $bmp.Save([IO.Path]::Combine((Get-Location).Path, "$Dir/sheet-$v-$t.png"))
        $g.Dispose(); $bmp.Dispose()
    }
}
