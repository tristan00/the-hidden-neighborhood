# Capture the same street, garden and rooftop views, day and night, in each style.
# Usage: pwsh tools/capture_styles.ps1 [-Styles realism,pastel,toon,painterly] [-Views street,garden,rooftop] [-Out docs/sandbox/styles]
# Writes OUT/<style>-<view>-<day|night>.png and OUT/capture-times.txt (wall seconds per capture run; each must be < 60).
param(
    [string[]]$Styles = @("realism", "pastel", "toon", "painterly"),
    [string[]]$Views = @("street", "garden", "rooftop"),
    [string]$Out = (Join-Path $(if ($env:URBAN_LIFE_DATA) { $env:URBAN_LIFE_DATA } else { Join-Path $env:LOCALAPPDATA "urban_life" }) "docs/sandbox/styles"),
    [string]$Map = "london-hackney",
    [string]$Exe = "target/release/urban_life.exe"
)
# View table: where the animal stands (map metres), heading, camera distance / pitch / look-at height.
# street: on the pavement at the spawn, looking along the road. garden: in a yard beside a fence run.
# rooftop: on a flat roof, camera high enough to see the roof edge and the street below.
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
if ($Styles.Count -eq 4 -and $Views.Count -eq 3) {
    "style`tview`ttime`tseconds`tresult" | Set-Content "$Out/capture-times.txt"
    $lines | Add-Content "$Out/capture-times.txt"
}
