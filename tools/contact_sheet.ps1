# Put the four styles of one view side by side, labelled, in one picture per view and time of day.
# Usage: pwsh tools/contact_sheet.ps1 [-Dir docs/sandbox/styles] [-Styles realism,pastel,toon,painterly]
param([string]$Dir = "docs/sandbox/styles", [string[]]$Styles = @("realism", "pastel", "toon", "painterly"),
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
            $f = Join-Path (Get-Location) "$Dir/$($Styles[$k])-$v-$t.png"
            if (-not (Test-Path $f)) { continue }
            $im = [System.Drawing.Image]::FromFile($f)
            $x = ($k % 2) * $w; $y = [int][Math]::Floor($k / 2) * $h
            $g.DrawImage($im, $x, $y, $w, $h)
            $g.FillRectangle([System.Drawing.Brushes]::Black, $x, $y, 150, 28)
            $g.DrawString($Styles[$k], $font, [System.Drawing.Brushes]::White, $x + 4, $y + 1)
            $im.Dispose()
        }
        $bmp.Save((Join-Path (Get-Location) "$Dir/sheet-$v-$t.png"))
        $g.Dispose(); $bmp.Dispose()
    }
}
