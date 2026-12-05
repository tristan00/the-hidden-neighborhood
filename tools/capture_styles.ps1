param(
    [string[]]$Styles = @("place"),
    [string[]]$Views = @("street", "garden", "rooftop"),
    [string]$Out = (Join-Path $(if ($env:HIDDEN_NEIGHBORHOOD_DATA) { $env:HIDDEN_NEIGHBORHOOD_DATA } elseif ($env:URBAN_LIFE_DATA) { $env:URBAN_LIFE_DATA } else { Join-Path $env:LOCALAPPDATA "hidden_neighborhood" }) "docs/sandbox/styles"),
    [string]$Map = "london-hackney",
    [string]$Exe = "target/release/hidden_neighborhood.exe"
)
$view = @{
    street  = @("--at", "394,402", "--heading", "80");
    garden  = @("--at", "74,372", "--heading", "135", "--cam-distance", "4");
    rooftop = @("--at", "440,343", "--heading", "315", "--cam-distance", "5", "--cam-pitch", "25", "--cam-eye", "0.5");
}
$time = @{ day = "13"; night = "23" }
New-Item -ItemType Directory -Force $Out | Out-Null
$lines = @()
foreach ($s in $Styles) {
    foreach ($v in $Views) {
        foreach ($t in @("day", "night")) {
            $file = "$Out/$s-$v-$t.png"
            $argv = @("--sandbox", "--map", $Map, "--species", "raccoon", "--hour", $time[$t], "--style", $s) + $view[$v] +
                    @("--shot", "$file@4", "--quit-after", "5")
            $sw = [Diagnostics.Stopwatch]::StartNew()
            & $Exe @argv *> $null
            $sec = $sw.Elapsed.TotalSeconds
            $ok = (Test-Path $file) -and $sec -lt 60
            $lines += ("{0}`t{1}`t{2}`t{3:N1}`t{4}" -f $s, $v, $t, $sec, $(if ($ok) { "ok" } else { "FAILED" }))
            Write-Host $lines[-1]
        }
    }
}
if ($Styles.Count -eq 1 -and $Views.Count -eq 3) {
    "style`tview`ttime`tseconds`tresult" | Set-Content "$Out/capture-times.txt"
    $lines | Add-Content "$Out/capture-times.txt"
}
