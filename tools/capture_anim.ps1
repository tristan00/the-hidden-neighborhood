# Frame strips of the sandbox animals moving: walk, run, sneak, jump, climb, fence-top balance.
# Usage: pwsh tools/capture_anim.ps1 [-Out docs/sandbox/anim] [-Animals Biscuit,Pip] [-Scenes walk,run,...] [-Frames tmp/anim-frames] [-Exe target/release/urban_life.exe]
# Each strip takes two sandbox runs (a probe that logs when things happen, then the run that takes the frames), each
# well under 60 s; wall seconds are written to OUT/capture-times.txt. Frames are taken on the script's own 1/60 s clock,
# so every run shows the same instants. Raw frames go to FRAMES (tmp/anim-frames, not kept).
param(
    [string]$Out = (Join-Path $(if ($env:URBAN_LIFE_DATA) { $env:URBAN_LIFE_DATA } else { Join-Path $env:LOCALAPPDATA "urban_life" }) "docs/sandbox/anim"),
    [string]$Frames = (Join-Path $(if ($env:URBAN_LIFE_DATA) { $env:URBAN_LIFE_DATA } else { Join-Path $env:LOCALAPPDATA "urban_life" }) "tmp/anim-frames"),
    [string[]]$Animals = @("Biscuit", "Pip"),
    [string[]]$Scenes = @("walk", "run", "sneak", "jump", "climb", "balance"),
    [string]$Exe = "target/release/urban_life.exe",
    [string]$Map = "london-hackney"
)
Add-Type -AssemblyName System.Drawing
New-Item -ItemType Directory -Force $Out, $Frames | Out-Null
$exeFull = (Resolve-Path $Exe).Path

# Per animal: camera distance (m) and the crop around the animal (the camera keeps it at the same screen spot).
$cam = @{ Biscuit = @{ dist = "1.7"; crop = 520 }; Pip = @{ dist = "0.62"; crop = 330 } }
# Per scene: camera yaw, the log line that anchors the time, seconds from it to the first frame, seconds between
# frames, run length (script clock) and the number of frames.
$scene = @{
    walk    = @{ pitch = "6"; yaw = "0";   anchor = "script: walk";                      from = 2.0;  step = 0.045; quit = 6;  n = 10 }
    run     = @{ pitch = "6"; yaw = "0";   anchor = "script: run";                       from = 1.0;  step = 0.035; quit = 4;  n = 10 }
    sneak   = @{ pitch = "6"; yaw = "0";   anchor = "script: sneak";                     from = 2.0;  step = 0.12;  quit = 6;  n = 10 }
    jump    = @{ pitch = "6"; yaw = "0";   anchor = "crouch: gathering";                 from = -0.05; step = 0.06; quit = 8;  n = 10 }
    climb   = @{ pitch = "6"; yaw = "90";  anchor = "climb: ";                           from = -0.1; step = 0.1;   quit = 10; n = 10 }
    balance = @{ pitch = "16"; yaw = "0";   anchor = "transition ground -> fence";        from = 0.5;  step = 0.085; quit = 16; n = 10 }
}

function Run-Sandbox($animal, $sc, [string[]]$extra) {
    $c = $cam[$animal]; $s = $scene[$sc]
    $argv = @("--sandbox", "--map", $Map, "--animal", $animal, "--script", $sc, "--hour", "13", "--cam-yaw", $s.yaw, "--cam-pitch", $s.pitch,
              "--cam-distance", $c.dist, "--quit-after", "$($s.quit)") + $extra
    $sw = [Diagnostics.Stopwatch]::StartNew()
    $log = & $exeFull @argv 2>&1 | Out-String
    return @{ log = $log; sec = $sw.Elapsed.TotalSeconds }
}

$lines = @("animal`tscene`trun`tseconds`tresult")
foreach ($a in $Animals) {
    foreach ($sc in $Scenes) {
        $s = $scene[$sc]
        $probe = Run-Sandbox $a $sc @()
        $t0 = $null
        foreach ($l in ($probe.log -split "`n")) {
            if ($l -match "\[t=\s*([\d.]+)\] (.*)" -and $Matches[2].Contains($s.anchor)) { $t0 = [double]$Matches[1]; break }
        }
        if ($null -eq $t0) { $lines += "$a`t$sc`tprobe`t$($probe.sec)`tNO ANCHOR '$($s.anchor)'"; Write-Host $lines[-1]; continue }
        $lines += "$a`t$sc`tprobe`t{0:N1}`tok (anchor at {1:N2} s)" -f $probe.sec, $t0
        $shots = @()
        for ($k = 0; $k -lt $s.n; $k++) {
            $t = [Math]::Max(0.05, $t0 + $s.from + $k * $s.step)
            $shots += @("--shot", ("{0}/{1}-{2}-{3:D2}.png@{4:N3}" -f $Frames, $a.ToLower(), $sc, $k, $t))
        }
        $quit = [Math]::Ceiling($t0 + $s.from + $s.n * $s.step + 1.5)
        $s.quit = [Math]::Max($s.quit, $quit)
        $run = Run-Sandbox $a $sc $shots
        $ok = $run.sec -lt 60
        # Tile the frames, cropped round the animal, two rows of five.
        $crop = $cam[$a].crop
        $w = [int]($crop * 0.62); $h = [int]($crop * 0.5)
        $cols = 5; $rows = [Math]::Ceiling($s.n / $cols)
        $bmp = New-Object System.Drawing.Bitmap ($cols * $w), ($rows * $h)
        $g = [System.Drawing.Graphics]::FromImage($bmp)
        $g.InterpolationMode = [System.Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
        $font = New-Object System.Drawing.Font "Segoe UI", 11, ([System.Drawing.FontStyle]::Bold)
        for ($k = 0; $k -lt $s.n; $k++) {
            $f = [IO.Path]::Combine((Get-Location).Path, ("{0}/{1}-{2}-{3:D2}.png" -f $Frames, $a.ToLower(), $sc, $k))
            if (-not (Test-Path $f)) { $ok = $false; continue }
            $im = [System.Drawing.Image]::FromFile($f)
            # The animal sits a little below the middle of the window.
            $cw = [int]($crop * 1.24); $ch = [int]($crop)
            $src = New-Object System.Drawing.Rectangle ([int]($im.Width / 2 - $cw / 2)), ([int]($im.Height * 0.57 - $ch / 2)), $cw, $ch
            $dst = New-Object System.Drawing.Rectangle (($k % $cols) * $w), ([int][Math]::Floor($k / $cols) * $h), $w, $h
            $g.DrawImage($im, $dst, $src, [System.Drawing.GraphicsUnit]::Pixel)
            $g.DrawString(("{0}" -f ($k + 1)), $font, [System.Drawing.Brushes]::Black, $dst.X + 4, $dst.Y + 2)
            $im.Dispose()
        }
        $g.Dispose()
        $bmp.Save([IO.Path]::Combine((Get-Location).Path, ("{0}/{1}-{2}.png" -f $Out, $a.ToLower(), $sc)))
        $bmp.Dispose()
        $lines += "$a`t$sc`tshots`t{0:N1}`t{1}" -f $run.sec, $(if ($ok) { "ok" } else { "FAILED" })
        Write-Host $lines[-1]
    }
}
$lines | Set-Content "$Out/capture-times.txt"
