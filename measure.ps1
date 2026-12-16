# Run from the checkout in PowerShell with no other dsdows instance.
param([switch]$Tray)
$ErrorActionPreference = "Stop"
$arguments = "-d Ubuntu -- ./dsdows.exe --smoke"
if ($Tray) { $arguments += " --tray" }
if (Get-Process dsdows -ErrorAction SilentlyContinue) { throw "Exit dsdows first" }
$launcher = Start-Process wsl.exe -WindowStyle Hidden -PassThru -ArgumentList $arguments
try {
    for ($i = 0; $i -lt 60; $i++) {
        Start-Sleep -Milliseconds 250
        $app = Get-Process dsdows -ErrorAction SilentlyContinue
        if ($app -or $launcher.HasExited) { break }
    }
    if (!$app) { throw "No process found. Check %TEMP%\dsdows.log" }
    Start-Sleep -Seconds 3
    $app.Refresh()
    $start = $app.CPU
    $clock = [Diagnostics.Stopwatch]::StartNew()
    1..5 | ForEach-Object {
        Start-Sleep -Seconds 4
        $app.Refresh()
        [pscustomobject]@{
            Seconds = [math]::Round($clock.Elapsed.TotalSeconds, 2)
            WorkingBytes = $app.WorkingSet64
            PrivateBytes = $app.PrivateMemorySize64
            Handles = $app.HandleCount
            CpuSeconds = $app.CPU - $start
            OneCorePercent = [math]::Round(100 * ($app.CPU - $start) / $clock.Elapsed.TotalSeconds, 4)
        }
    }
    $launcher.WaitForExit()
    if ($launcher.ExitCode -ne 0) { throw "Smoke test failed ($($launcher.ExitCode))" }
} finally {
    if ($app) { $app.Dispose() }
    $launcher.Dispose()
}
