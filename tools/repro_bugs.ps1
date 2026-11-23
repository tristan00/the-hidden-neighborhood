# Run every sandbox graphics-audit repro (docs/sandbox/audit.md) and check it: under 60 s, exit code 0, zero
# below-surface warnings. Each run saves its screenshot as <Out>/<name>-<Tag>.png (default tag "after").
# Usage: pwsh tools/repro_bugs.ps1 [-Exe target/release/urban_life.exe] [-Out docs/sandbox/bugs] [-Tag after]
# Exits 1 when any repro fails its checks. `-Tag before` with an old binary regenerates the "before" shots
# (an old binary has no below-surface counter, so only the time and exit code are checked then).
param([string]$Exe = "target/release/urban_life.exe", [string]$Out = (Join-Path $(if ($env:URBAN_LIFE_DATA) { $env:URBAN_LIFE_DATA } else { Join-Path $env:LOCALAPPDATA "urban_life" }) "docs/sandbox/bugs"), [string]$Tag = "after")
$repros = @(
    @{ name = "bug1-kerb-across-junction"; args = "--map london-hackney --size 300 --species fox --at 152,25.5 --heading 80 --cam-distance 1.2" },
    @{ name = "bug2-sunk-in-road";         args = "--map london-hackney --size 300 --species rat --at 150,24 --heading 80 --cam-distance 0.5" },
    @{ name = "bug3a-through-kerb";        args = "--map london-hackney --size 300 --species rat --at 167.93,25.0 --heading 80 --cam-distance 0.6" },
    @{ name = "bug3b-through-door-step";   args = "--map london-hackney --size 300 --species rat --at 128.35,192.07 --heading -1 --cam-distance 0.7" },
    @{ name = "bug4-400m-map-load";        args = "--map london-hackney --size 400 --species fox --cam-distance 3" }
)
New-Item -ItemType Directory -Force $Out | Out-Null
$failed = 0
foreach ($r in $repros) {
    $shot = Join-Path $Out ("{0}.png" -f ($r.name -replace '^(bug\d[a-z]?)-.*$', "`$1-$Tag"))
    $argv = ("--sandbox " + $r.args + " --hour 13 --screenshot $shot --screenshot-at 2 --quit-after 3").Split(" ")
    $log = Join-Path $env:TEMP ("repro_{0}.txt" -f $r.name)
    $sw = [Diagnostics.Stopwatch]::StartNew()
    $p = Start-Process -FilePath $Exe -ArgumentList $argv -RedirectStandardOutput $log -RedirectStandardError "$log.err" -PassThru -NoNewWindow -Wait
    $secs = $sw.Elapsed.TotalSeconds
    $txt = (Get-Content $log -Raw) + (Get-Content "$log.err" -Raw)
    $warn = ([regex]::Matches($txt, 'feet below surface')).Count
    $summary = if ($txt -match 'below-surface warnings: (\d+)') { [int]$Matches[1] } else { -1 }
    $ok = ($p.ExitCode -eq 0) -and ($secs -lt 60) -and (Test-Path $shot) -and ($warn -eq 0) -and ($Tag -ne "after" -or $summary -eq 0)
    if (-not $ok) { $failed++ }
    "{0,-28} exit {1}  {2,5:N1} s  warnings {3}  summary {4}  {5}" -f $r.name, $p.ExitCode, $secs, $warn, $summary, $(if ($ok) { "OK" } else { "FAIL" })
}
exit ([int]($failed -gt 0))
