# Observe the existing Lucent process without restarting it, trimming it or changing its settings.
param(
    [ValidateRange(1, 86400)][int]$Seconds = 96,
    [ValidateRange(1, 60)][int]$Interval = 2,
    [string]$Csv
)
$ErrorActionPreference = 'Stop'
$main = @(Get-CimInstance Win32_Process -Filter "Name='lucent-obsidian.exe'" |
    Where-Object { $_.CommandLine -and $_.CommandLine -notmatch '--lucent-(guardian|winkey|admin-keys)\b' })
if ($main.Count -ne 1) { throw 'Start one Lucent dock before sampling.' }
$proc = Get-Process -Id $main[0].ProcessId
$clock = [Diagnostics.Stopwatch]::StartNew()
if ($Csv -and (Test-Path -LiteralPath $Csv)) { throw 'Choose a new CSV file for this run.' }
for ($second = 0; $second -le $Seconds; $second += $Interval) {
    $delay = 1000 * $second - $clock.ElapsedMilliseconds
    if ($delay -gt 0) { Start-Sleep -Milliseconds $delay }
    if ($proc.HasExited) { throw 'Lucent exited. Start a new sample after a restart.' }
    $stats = Get-CimInstance Win32_PerfFormattedData_PerfProc_Process -Filter "IDProcess=$($proc.Id)"
    if (!$stats) { continue }
    $sample = [pscustomobject]@{
        Seconds = [math]::Round($clock.Elapsed.TotalSeconds, 1)
        PrivateResidentMiB = [math]::Round($stats.WorkingSetPrivate / 1MB, 2)
        TotalResidentMiB = [math]::Round($stats.WorkingSet / 1MB, 2)
        PrivateCommitMiB = [math]::Round($stats.PrivateBytes / 1MB, 2)
        Handles = $stats.HandleCount
        Threads = $stats.ThreadCount
    }
    if ($Csv) { $sample | Export-Csv -LiteralPath $Csv -NoTypeInformation -Append }
    $sample
}
