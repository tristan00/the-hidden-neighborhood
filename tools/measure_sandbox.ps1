# Measure one sandbox run: cold load (process start -> frame 5 drawn), peak memory, draw calls, frame time.
# Usage: pwsh tools/measure_sandbox.ps1 -Map london-hackney -Size 600 [-Seconds 45] [-Species raccoon]
# Prints one tab-separated line: map size load_s build_ms peak_ws_mb peak_private_mb static_dc view_dc triangles avg_ms p99_ms max_ms exit
param([string]$Map = "london-hackney", [int]$Size = 600, [int]$Seconds = 45, [string]$Species = "raccoon",
      [string]$Exe = "target/release/urban_life.exe", [string[]]$Extra = @())
$ready = Join-Path $env:TEMP ("ready_{0}_{1}.txt" -f $Map, $Size)
Remove-Item $ready -ErrorAction SilentlyContinue
$out = Join-Path $env:TEMP ("out_{0}_{1}.txt" -f $Map, $Size)
$argv = @("--sandbox", "--map", $Map, "--species", $Species, "--size", $Size, "--quit-after", $Seconds, "--ready-file", $ready) + $Extra
$sw = [Diagnostics.Stopwatch]::StartNew()
$p = Start-Process -FilePath $Exe -ArgumentList $argv -RedirectStandardOutput $out -RedirectStandardError "$out.err" -PassThru -NoNewWindow
$load = $null; $ws = 0; $pv = 0
while (-not $p.HasExited) {
    if ($null -eq $load -and (Test-Path $ready)) { $load = $sw.Elapsed.TotalSeconds }
    try { $p.Refresh(); $ws = [Math]::Max($ws, $p.PeakWorkingSet64); $pv = [Math]::Max($pv, $p.PeakVirtualMemorySize64 * 0 + $p.PrivateMemorySize64) } catch {}
    Start-Sleep -Milliseconds 200
}
$p.WaitForExit(); $txt = Get-Content $out -Raw
function M($re) { if ($txt -match $re) { $Matches } else { $null } }
$b = M 'built in (\d+) ms'; $s = M 'scene: (\d+) draw calls \(static meshes\), (\d+) triangles'
$v = M 'draw calls in view: (\d+) static \+ (\d+) dynamic = (\d+)'
$f = M 'avg ([\d.]+) ms, p99 ([\d.]+) ms, max ([\d.]+) ms'
"{0}`t{1}`t{2:N1}`t{3}`t{4:N0}`t{5:N0}`t{6}`t{7}`t{8}`t{9}`t{10}`t{11}`t{12}" -f $Map, $Size, $load, $b[1], ($ws/1MB), ($pv/1MB), $s[1], $(if ($v) {$v[3]} else {"-"}), $s[2], $f[1], $f[2], $f[3], $p.ExitCode
