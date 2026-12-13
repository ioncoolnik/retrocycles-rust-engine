# Run manually from an authorized elevated PowerShell after starting the match.
param(
    [ValidateRange(5, 600)][int]$DurationSeconds = 20,
    [ValidateRange(1, 2147483647)][int]$ProcessId,
    [string]$Executable = 'artifacts/live-capture/Retrocycles-phase3b5.exe',
    [string]$OutputDirectory = 'artifacts/phase3b-final/presentation-raw',
    [switch]$DryRun
)
$ErrorActionPreference = 'Stop'
$project = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$expected = (Resolve-Path (Join-Path $project $Executable)).Path
$expectedHash = '8D4DEE7FA9888599DEBEFA71F62D21B85E4749807C48B33359B97EE3555F27B4'
$actualHash = (Get-FileHash -LiteralPath $expected -Algorithm SHA256).Hash
if ($actualHash -ne $expectedHash) { throw "Executable hash mismatch: $actualHash" }
$candidate = @(Get-CimInstance Win32_Process -Filter "Name='Retrocycles-phase3b5.exe'" |
    Where-Object { $_.ExecutablePath -and ([IO.Path]::GetFullPath($_.ExecutablePath) -ieq $expected) })
if ($PSBoundParameters.ContainsKey('ProcessId')) { $candidate = @($candidate | Where-Object ProcessId -eq $ProcessId) }
if ($candidate.Count -ne 1) { throw "Expected exactly one running $expected process; found $($candidate.Count). Supply -ProcessId if needed." }
$game = Get-Process -Id $candidate[0].ProcessId -ErrorAction Stop
if ($game.HasExited) { throw 'Game process exited before capture.' }
$wpr = Get-Command wpr.exe -ErrorAction Stop
$profiles = & $wpr.Source -profiles 2>&1 | Out-String
if ($LASTEXITCODE -ne 0 -or $profiles -notmatch '(?m)^\s*GPU\s+') { throw 'WPR GPU profile unavailable.' }
$version = if ($profiles -match 'Windows Performance Recorder Version\s+[0-9.]+') { $Matches[0] } else { 'unknown' }
$status = & $wpr.Source -status 2>&1 | Out-String
if ($LASTEXITCODE -ne 0 -or $status -notmatch 'WPR is not recording') { throw 'WPR already recording or status unrecognized; leaving existing session untouched.' }
$admin = [Security.Principal.WindowsPrincipal]::new([Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
$destination = if ([IO.Path]::IsPathRooted($OutputDirectory)) { [IO.Path]::GetFullPath($OutputDirectory) } else { [IO.Path]::GetFullPath((Join-Path $project $OutputDirectory)) }
$run = Join-Path $destination ('wpr-gpu-{0}-pid{1}' -f (Get-Date -Format 'yyyyMMdd-HHmmss'), $game.Id)
$metadata = [ordered]@{
    status = 'prepared'; capture_tool = $wpr.Source; wpr_version = $version
    profile = 'GPU'; mode = 'filemode'; duration_seconds = $DurationSeconds
    executable = $expected; executable_sha256 = $actualHash; process_id = $game.Id
    process_start_time = $game.StartTime.ToString('o'); process_main_window_handle = $game.MainWindowHandle.ToInt64()
    is_administrator = $admin; output_directory = $run
}
if ($DryRun) { $metadata | ConvertTo-Json -Depth 4; return }
if (-not $admin) { throw 'Administrator rights required for WPR GPU capture. Reopen PowerShell as administrator and rerun manually.' }
New-Item -ItemType Directory -Path $run -ErrorAction Stop | Out-Null
$startedTrace = $false
$trace = Join-Path $run 'gpu.etl'
$metadata.started = (Get-Date).ToString('o')
try {
    $startOutput = & $wpr.Source -start GPU -filemode 2>&1 | Out-String
    $startOutput | Set-Content -LiteralPath (Join-Path $run 'wpr-start.txt')
    if ($LASTEXITCODE -ne 0) { throw "WPR start failed: $startOutput" }
    $startedTrace = $true
    Start-Sleep -Seconds $DurationSeconds
    $game.Refresh()
    $metadata.process_alive_at_end = -not $game.HasExited
} catch {
    $metadata.error = $_.Exception.Message
} finally {
    if ($startedTrace) {
        $stopOutput = & $wpr.Source -stop $trace 2>&1 | Out-String
        $metadata.wpr_stop_exit_code = $LASTEXITCODE
        $stopOutput | Set-Content -LiteralPath (Join-Path $run 'wpr-stop.txt')
    }
    $metadata.ended = (Get-Date).ToString('o')
    $metadata.trace_bytes = if (Test-Path -LiteralPath $trace) { (Get-Item -LiteralPath $trace).Length } else { 0 }
    $metadata.status = if ($startedTrace -and $metadata.wpr_stop_exit_code -eq 0 -and $metadata.trace_bytes -gt 0 -and $metadata.process_alive_at_end) { 'captured-unverified' } else { 'failed' }
    $metadata | ConvertTo-Json -Depth 4 | Set-Content -LiteralPath (Join-Path $run 'metadata.json')
}
if ($metadata.status -ne 'captured-unverified') { throw "Capture failed; inspect $run/metadata.json" }
Write-Output "ETL captured at $trace. Presentation events still require analysis."
