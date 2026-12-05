param([string]$Out = (Join-Path $(if ($env:HIDDEN_NEIGHBORHOOD_DATA) { $env:HIDDEN_NEIGHBORHOOD_DATA } elseif ($env:URBAN_LIFE_DATA) { $env:URBAN_LIFE_DATA } else { Join-Path $env:LOCALAPPDATA "hidden_neighborhood" }) "docs/sandbox/roofs/after"), [string]$Hour = "13", [string]$Exe = "target/release/hidden_neighborhood.exe")
$maps = @("london-hackney", "newyork-parkslope"); $views = @("roofgap", "street", "garden")
New-Item -ItemType Directory -Force $Out | Out-Null
$lines = @("map`tview`tseconds`tresult")
foreach ($m in $maps) { foreach ($v in $views) {
    $file = "$Out/$m-$v-day.png"
    Remove-Item $file -ErrorAction SilentlyContinue
    $sw = [Diagnostics.Stopwatch]::StartNew()
    & $Exe --sandbox --map $m --species raccoon --hour $Hour --view $v --shot "$file@4" --quit-after 5 *> $null
    $sec = $sw.Elapsed.TotalSeconds
    $ok = (Test-Path $file) -and $sec -lt 60
    $lines += ("{0}`t{1}`t{2:N1}`t{3}" -f $m, $v, $sec, $(if ($ok) { "ok" } else { "FAILED" }))
    Write-Host $lines[-1]
} }
$lines | Set-Content "$Out/capture-times.txt"
