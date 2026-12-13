param(
    [Parameter(Mandatory = $true)][string]$Package,
    [Parameter(Mandatory = $true)][ValidatePattern('^[A-Fa-f0-9]{64}$')][string]$ExpectedExecutableSha256,
    [ValidateRange(1, 60)][int]$GameplayStartTimeoutMinutes = 15
)

$ErrorActionPreference = 'Stop'
$repo = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
Import-Module (Join-Path $PSScriptRoot 'c01_preflight_automation.psm1') -Force
$packagePath = (Resolve-Path (Join-Path $repo $Package)).Path
$exe = Join-Path $packagePath 'Retrocycles.exe'
if (!(Test-Path -LiteralPath $exe -PathType Leaf)) { throw "Missing executable: $exe" }
$actualHash = (Get-FileHash -LiteralPath $exe -Algorithm SHA256).Hash
if ($actualHash -ne $ExpectedExecutableSha256.ToUpperInvariant()) {
    throw "Executable SHA-256 mismatch: expected $ExpectedExecutableSha256, got $actualHash"
}

$stamp = Get-Date -Format 'yyyyMMdd-HHmmss-fff'
$profile = Join-Path $repo "artifacts/c01-automated-preflight-$stamp"
if (Test-Path -LiteralPath $profile) { throw "Refusing to reuse profile: $profile" }
$var = Join-Path $profile 'var'
$null = New-Item -ItemType Directory -Path $var -Force
Copy-Item -LiteralPath (Join-Path $PSScriptRoot 'c01-local-game-capture.autoexec.cfg') `
    -Destination (Join-Path $var 'autoexec.cfg')
$expectedCfgHash = (Get-FileHash -LiteralPath (Join-Path $var 'autoexec.cfg') -Algorithm SHA256).Hash

$names = @('RETROCYCLES_ARENA_ROUTE_RECORD', 'RETROCYCLES_ARENA_DIAGNOSTICS',
    'RETROCYCLES_ARENA_PREFLIGHT', 'RETROCYCLES_ARENA_BENCH_SECONDS',
    'RETROCYCLES_ARENA_BENCH_MODE')
$old = @{}
foreach ($name in $names) { $old[$name] = [Environment]::GetEnvironmentVariable($name, 'Process') }
$game = $null
$gameplaySeen = $false
$shutdown = [pscustomobject]@{ requested = $false; exited = $false; exit_code = $null }
$stopReason = 'unknown'
$lastProgressPrint = [DateTime]::MinValue
$launchUtc = [DateTimeOffset]::UtcNow
$runError = $null
try {
    $env:RETROCYCLES_ARENA_ROUTE_RECORD = '0'
    $env:RETROCYCLES_ARENA_DIAGNOSTICS = '1'
    $env:RETROCYCLES_ARENA_PREFLIGHT = '1'
    $env:RETROCYCLES_ARENA_BENCH_SECONDS = '300'
    $env:RETROCYCLES_ARENA_BENCH_MODE = 'capture-only'
    $gameArgs = '--datadir "' + $packagePath + '" --configdir "' + (Join-Path $packagePath 'config') +
        '" --userdatadir "' + $profile + '"'
    $game = Start-Process -FilePath $exe -ArgumentList $gameArgs -WorkingDirectory $packagePath -PassThru
    $launch = [ordered]@{
        status = 'launched'
        package = $packagePath
        executable = $exe
        executable_sha256 = $actualHash
        profile = $profile
        autoexec_sha256 = $expectedCfgHash
        process_id = $game.Id
        launch_utc = $launchUtc.ToString('o')
        requested_measurement_seconds = 300
        route_recording_enabled = $false
        gameplay_signal = 'fresh ladderlog NEW_ROUND plus native benchmark window'
    }
    $launch | ConvertTo-Json -Depth 5 | Set-Content -LiteralPath (Join-Path $profile 'automation-launch.json') -Encoding utf8
    Write-Host "PREFLIGHT_LAUNCHED PID=$($game.Id) PROFILE=$profile SHA256=$actualHash ROUTE_RECORDING=OFF"
    Write-Host 'Start Play Game > Local Game in the game window. Menu time is excluded; monitoring starts on the fresh NEW_ROUND signal.'
    $deadline = [DateTime]::UtcNow.AddMinutes($GameplayStartTimeoutMinutes)
    $summaryPath = Join-Path $var 'arena-capture.txt'
    $progressPath = Join-Path $var 'arena-preflight-progress.csv'
    $ladderlog = Join-Path $var 'ladderlog.txt'
    while ([DateTime]::UtcNow -lt $deadline) {
        $game.Refresh()
        if ($game.HasExited) { $stopReason = 'process_exited_before_final_summary'; break }
        if (!$gameplaySeen -and (Test-C01GameplayStarted -LadderlogPath $ladderlog)) {
            $gameplaySeen = $true
            Write-Host "GAMEPLAY_CONFIRMED_UTC=$([DateTimeOffset]::UtcNow.ToString('o')) SIGNAL=NEW_ROUND"
        }
        if ($gameplaySeen) {
            $progress = @(Get-C01ProgressRows -ProgressPath $progressPath)
            if ($progress.Count -gt 0 -and ([DateTime]::UtcNow - $lastProgressPrint).TotalSeconds -ge 15) {
                $p = $progress[-1]
                Write-Host "MONITOR_JSON=$($p | ConvertTo-Json -Compress)"
                $lastProgressPrint = [DateTime]::UtcNow
            }
        }
        if (Test-Path -LiteralPath $summaryPath -PathType Leaf) {
            $summaryText = Get-Content -LiteralPath $summaryPath -Raw
            $windowMatch = [regex]::Match($summaryText, '(?:^|\s)benchmark_window_s=([0-9]+(?:\.[0-9]+)?)')
            if ($windowMatch.Success) {
                $window = [double]$windowMatch.Groups[1].Value
                $stopReason = if ($window -ge 300.0) { '300_second_measurement_finalized' } else { 'game_ended_before_300_seconds' }
                break
            }
        }
        Start-Sleep -Seconds 1
    }
    if ($stopReason -eq 'unknown') { $stopReason = 'gameplay_start_timeout' }
    $game.Refresh()
    if (!$game.HasExited) {
        $shutdown = Stop-C01GameNormally -Process $game -TimeoutMilliseconds 30000
    } else {
        $shutdown = [pscustomobject]@{ requested = $false; exited = $true; exit_code = $game.ExitCode }
    }
} catch {
    $runError = $_.Exception.Message
    if ($game) {
        $game.Refresh()
        if (!$game.HasExited) { $shutdown = Stop-C01GameNormally -Process $game -TimeoutMilliseconds 30000 }
    }
} finally {
    foreach ($name in $names) {
        if ($null -eq $old[$name]) { [Environment]::SetEnvironmentVariable($name, $null, 'Process') }
        else { [Environment]::SetEnvironmentVariable($name, $old[$name], 'Process') }
    }
}

$validation = Get-C01PreflightReport -ProfilePath $profile
$report = [ordered]@{
    status = $(if ($validation.status -eq 'PASS' -and $gameplaySeen -and $shutdown.exited -and $shutdown.exit_code -eq 0) { 'PASS' } else { 'FAIL' })
    stop_reason = $stopReason
    error = $runError
    executable_sha256 = $actualHash
    profile = $profile
    gameplay_confirmed = $gameplaySeen
    measurement_seconds = $validation.measurement_seconds
    samples = $validation.samples
    local_missing = $validation.local_missing
    local_marker_zero = $validation.local_marker_zero
    local_marker_one = $validation.local_marker_one
    local_marker_multiple = $validation.local_marker_multiple
    rim_unverified = $validation.rim_unverified
    rim_certified = $validation.rim_certified
    invalid = $validation.invalid
    requested_map = $validation.map_requested
    effective_map = $validation.map_effective
    map_fallback = $validation.map_fallback
    rim_edges_min = $validation.rim_edges_min
    rim_edges_max = $validation.rim_edges_max
    rim_vertices_min = $validation.rim_vertices_min
    rim_vertices_max = $validation.rim_vertices_max
    progress_rows = $validation.progress_rows
    geometry_snapshot_edges = $validation.geometry_snapshot_edges
    final_progress = $validation.final_progress
    diagnostic_counters = $validation.summary_fields
    graceful_close_requested = $shutdown.requested
    process_terminated = $shutdown.exited
    exit_code = $shutdown.exit_code
    checks = $validation.checks
    failed_checks = $validation.reasons
    summary = $validation.summary
    progress_log = $validation.progress
    geometry_snapshot = $validation.geometry
}
$reportPath = Join-Path $profile 'automation-report.json'
$report | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath $reportPath -Encoding utf8
Write-Host "PREFLIGHT=$($report.status) STOP_REASON=$stopReason GAMEPLAY=$gameplaySeen MEASUREMENT_S=$($validation.measurement_seconds) SAMPLES=$($validation.samples) REPORT=$reportPath"
if ($report.status -ne 'PASS') {
    Write-Host "FAILED_CHECKS=$($validation.reasons -join ',') SHUTDOWN_EXIT=$($shutdown.exit_code)"
    exit 1
}
exit 0
