# p99 frame time per style from 45 s sandbox runs (same map, same view), through measure_sandbox.ps1.
# Other processes on the machine share the GPU, so a single run can land on a bad stretch: run each style -Runs times,
# interleaved (all styles, then all styles again), and read the median p99.
# -NoVsync adds --no-vsync: the default 144 Hz vsync caps every frame at 6.95 ms, which hides what a style costs.
# Usage: pwsh tools/measure_styles.ps1 [-View street|garden] [-Runs 3] [-NoVsync] [-Out docs/sandbox/styles/frame-times-street.txt]
param([string]$View = "street", [int]$Runs = 3, [switch]$NoVsync, [string]$Out = "", [int]$Seconds = 45,
      [string[]]$Styles = @("realism", "pastel", "toon", "painterly"))
$spot = @{ street = @("--heading", "80"); garden = @("--at", "74,372", "--heading", "135", "--cam-distance", "4") }
if ($Out -eq "") { $Out = (Join-Path $(if ($env:URBAN_LIFE_DATA) { $env:URBAN_LIFE_DATA } else { Join-Path $env:LOCALAPPDATA "urban_life" }) "docs/sandbox/styles/frame-times-$View") + $(if ($NoVsync) { "-novsync" } else { "" }) + ".txt" }
$vs = if ($NoVsync) { @("--no-vsync") } else { @() }
"style`trun`tmap`tsize`tload_s`tbuild_ms`tpeak_ws_mb`tpeak_private_mb`tstatic_dc`tview_dc`ttriangles`tavg_ms`tp99_ms`tmax_ms`texit" | Set-Content $Out
for ($r = 1; $r -le $Runs; $r++) {
    foreach ($s in $Styles) {
        $line = & "$PSScriptRoot/measure_sandbox.ps1" -Map london-hackney -Size 800 -Seconds $Seconds -Extra (@("--style", $s, "--hour", "13") + $vs + $spot[$View])
        Write-Host "$s`t$r`t$line"
        "$s`t$r`t$line" | Add-Content $Out
    }
}
