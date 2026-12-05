param([string]$View = "street", [int]$Runs = 3, [switch]$NoVsync, [string]$Out = "", [int]$Seconds = 45,
      [string[]]$Styles = @("place"))
$spot = @{ street = @("--heading", "80"); garden = @("--at", "74,372", "--heading", "135", "--cam-distance", "4") }
if ($Out -eq "") { $Out = (Join-Path $(if ($env:HIDDEN_NEIGHBORHOOD_DATA) { $env:HIDDEN_NEIGHBORHOOD_DATA } elseif ($env:URBAN_LIFE_DATA) { $env:URBAN_LIFE_DATA } else { Join-Path $env:LOCALAPPDATA "hidden_neighborhood" }) "docs/sandbox/styles/frame-times-$View") + $(if ($NoVsync) { "-novsync" } else { "" }) + ".txt" }
$vs = if ($NoVsync) { @("--no-vsync") } else { @() }
"style`trun`tmap`tsize`tload_s`tbuild_ms`tpeak_ws_mb`tpeak_private_mb`tstatic_dc`tview_dc`ttriangles`tavg_ms`tp99_ms`tmax_ms`texit" | Set-Content $Out
for ($r = 1; $r -le $Runs; $r++) {
    foreach ($s in $Styles) {
        $line = & "$PSScriptRoot/measure_sandbox.ps1" -Map london-hackney -Size 800 -Seconds $Seconds -Extra (@("--style", $s, "--hour", "13") + $vs + $spot[$View])
        Write-Host "$s`t$r`t$line"
        "$s`t$r`t$line" | Add-Content $Out
    }
}
