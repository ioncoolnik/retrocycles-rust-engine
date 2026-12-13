$ErrorActionPreference = 'Stop'
Import-Module (Join-Path $PSScriptRoot 'c01_preflight_automation.psm1') -Force

$root = Join-Path ([IO.Path]::GetTempPath()) ('c01-automation-tests-' + [guid]::NewGuid().ToString('N'))
$var = Join-Path $root 'var'
$null = New-Item -ItemType Directory -Path $var -Force
try {
    $ladderlog = Join-Path $var 'ladderlog.txt'
    'ENCODING latin1' | Set-Content -LiteralPath $ladderlog
    if (Test-C01GameplayStarted $ladderlog) { throw 'Menu-only ladderlog incorrectly detected as gameplay' }
    Add-Content -LiteralPath $ladderlog 'NEW_ROUND 2026-12-13 12:00:00 UTC'
    if (!(Test-C01GameplayStarted $ladderlog)) { throw 'NEW_ROUND did not detect gameplay' }
    if ((Get-C01AutomationPhase $false $false $false) -ne 'waiting_for_local_game') { throw 'Wrong waiting phase' }
    if ((Get-C01AutomationPhase $false $true $false) -ne 'measuring') { throw 'Wrong measurement phase' }
    if ((Get-C01AutomationPhase $false $true $true) -ne 'finalizing') { throw 'Wrong finalization phase' }
    if ((Get-C01AutomationPhase $true $true $false) -ne 'exited') { throw 'Wrong exited phase' }

    $rows = @(
        [pscustomobject]@{ elapsed_s = '1.0' },
        [pscustomobject]@{ elapsed_s = '2.0' },
        [pscustomobject]@{ elapsed_s = '299.0' },
        [pscustomobject]@{ elapsed_s = '300.02' }
    )
    if (Test-C01ProgressCoverage $rows) { throw 'Progress trace with a large gap incorrectly passed' }
    $covered = @([pscustomobject]@{ elapsed_s = '1.0'; samples = '1'; local_missing = '0'; rim_unverified = '0'; invalid = '0' },
        [pscustomobject]@{ elapsed_s = '2.0'; samples = '2'; local_missing = '0'; rim_unverified = '0'; invalid = '0' })
    for ($i = 3; $i -le 300; $i++) {
        $covered += [pscustomobject]@{ elapsed_s = [string]$i; samples = [string]$i; local_missing = '0'; rim_unverified = '0'; invalid = '0' }
    }
    if (!(Test-C01ProgressCoverage $covered)) { throw 'Complete one-second progress trace failed' }

    $fake = [pscustomobject]@{ Exited = $false; ExitCode = 0 }
    $fake | Add-Member ScriptProperty HasExited { $this.Exited }
    $fake | Add-Member ScriptMethod Refresh {}
    $fake | Add-Member ScriptMethod CloseMainWindow { $this.Exited = $true; return $true }
    $fake | Add-Member ScriptMethod WaitForExit { param($Milliseconds) return $this.Exited }
    $stopped = Stop-C01GameNormally $fake
    if (!$stopped.requested -or !$stopped.exited -or $stopped.exit_code -ne 0) { throw 'Graceful shutdown state machine failed' }

    $summary = @(
        'route_record_accepted=0 route_record_written=0',
        'route_preflight_samples=300 route_preflight_local_missing=0 route_preflight_rim_unverified=0 route_preflight_invalid=0 route_preflight_progress_rows=300 route_preflight_status=pass',
        'route_preflight_local_marker_zero=0 route_preflight_local_marker_one=300 route_preflight_local_marker_multiple=0',
        'route_preflight_rim_reason_none=300 route_preflight_map_identity_seen=1 route_preflight_map_requested=C01/polygon/regular/40-gon-closed-1.0.aamap.xml route_preflight_map_effective=C01/polygon/regular/40-gon-closed-1.0.aamap.xml route_preflight_map_fallback=0',
        'route_preflight_rim_edges_min=62 route_preflight_rim_edges_max=62 route_preflight_rim_vertices_min=62 route_preflight_rim_vertices_max=62 route_preflight_geometry_changed_samples=0 route_preflight_geometry_snapshot_edges=62 route_preflight_progress_write_errors=0',
        'benchmark_window_s=300.02'
    ) -join "`n"
    Set-Content -LiteralPath (Join-Path $var 'arena-capture.txt') -Value $summary
    $progressPath = Join-Path $var 'arena-preflight-progress.csv'
    'elapsed_s,samples,local_missing,rim_unverified,invalid' | Set-Content -LiteralPath $progressPath
    foreach ($row in $covered) { "$($row.elapsed_s),$($row.samples),$($row.local_missing),$($row.rim_unverified),$($row.invalid)" | Add-Content -LiteralPath $progressPath }
    $geometryPath = Join-Path $var 'arena-preflight-geometry.csv'
    'edge,start_x,start_y,end_x,end_y,height' | Set-Content -LiteralPath $geometryPath
    for ($i = 0; $i -lt 62; $i++) { "$i,0,0,1,1,1" | Add-Content -LiteralPath $geometryPath }
    $report = Get-C01PreflightReport $root
    if ($report.status -ne 'PASS') { throw "Passing synthetic validator fixture rejected: $($report.reasons -join ',')" }
    $summary += "`nroute_preflight_rim_unverified=1"
    Set-Content -LiteralPath (Join-Path $var 'arena-capture.txt') -Value $summary
    $report = Get-C01PreflightReport $root
    if ($report.status -ne 'FAIL' -or $report.checks.strict_rim_complete) { throw 'Rim failure fixture incorrectly passed' }
    'C01_AUTOMATION_TESTS=PASS gameplay_signal=NEW_ROUND lifecycle=4 progress_coverage=PASS graceful_close=PASS acceptance_fail_closed=PASS'
} finally {
    Remove-Item -LiteralPath $root -Recurse -Force
}
