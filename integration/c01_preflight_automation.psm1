Set-StrictMode -Version Latest

function Test-C01GameplayStarted {
    param([Parameter(Mandatory)][string]$LadderlogPath)
    if (!(Test-Path -LiteralPath $LadderlogPath -PathType Leaf)) { return $false }
    return [bool](Select-String -LiteralPath $LadderlogPath -Pattern '^NEW_ROUND(?:\s|$)' -Quiet)
}

function Get-C01AutomationPhase {
    param(
        [Parameter(Mandatory)][bool]$ProcessExited,
        [Parameter(Mandatory)][bool]$GameplayStarted,
        [Parameter(Mandatory)][bool]$DiagnosticComplete
    )
    if ($DiagnosticComplete) { return 'finalizing' }
    if ($ProcessExited) { return 'exited' }
    if ($GameplayStarted) { return 'measuring' }
    return 'waiting_for_local_game'
}

function Get-C01ProgressRows {
    param([Parameter(Mandatory)][string]$ProgressPath)
    if (!(Test-Path -LiteralPath $ProgressPath -PathType Leaf)) { return @() }
    try { return @(Import-Csv -LiteralPath $ProgressPath -ErrorAction Stop) }
    catch { return @() } # The game may be appending the current row.
}

function Test-C01ProgressCoverage {
    param([Parameter(Mandatory)][object[]]$Rows)
    if ($Rows.Count -lt 2) { return $false }
    try {
        $elapsed = @($Rows | ForEach-Object { [double]$_.elapsed_s })
        if ($elapsed[0] -gt 2.5 -or $elapsed[-1] -lt 300.0 -or $elapsed[-1] -ge 301.0) {
            return $false
        }
        for ($i = 1; $i -lt $elapsed.Count; $i++) {
            if (($elapsed[$i] - $elapsed[$i - 1]) -gt 2.5) { return $false }
        }
        return $true
    } catch { return $false }
}

function Stop-C01GameNormally {
    param(
        [Parameter(Mandatory)]$Process,
        [int]$TimeoutMilliseconds = 30000
    )
    $Process.Refresh()
    if ($Process.HasExited) { return [pscustomobject]@{ requested = $false; exited = $true; exit_code = $Process.ExitCode } }
    $requested = [bool]$Process.CloseMainWindow()
    if (!$requested) { return [pscustomobject]@{ requested = $false; exited = $false; exit_code = $null } }
    $exited = [bool]$Process.WaitForExit($TimeoutMilliseconds)
    $Process.Refresh()
    return [pscustomobject]@{
        requested = $requested
        exited = $exited
        exit_code = $(if ($exited) { $Process.ExitCode } else { $null })
    }
}

function Get-C01PreflightReport {
    param([Parameter(Mandatory)][string]$ProfilePath)
    $var = Join-Path $ProfilePath 'var'
    $summaryPath = Join-Path $var 'arena-capture.txt'
    $progressPath = Join-Path $var 'arena-preflight-progress.csv'
    $geometryPath = Join-Path $var 'arena-preflight-geometry.csv'
    $text = if (Test-Path -LiteralPath $summaryPath) { Get-Content -LiteralPath $summaryPath -Raw } else { '' }
    $values = @{}
    foreach ($m in [regex]::Matches($text, '(?:^|\s)([A-Za-z0-9_]+)=([^\s]+)')) { $values[$m.Groups[1].Value] = $m.Groups[2].Value }
    $get = { param($name, $fallback = '') if ($values.ContainsKey($name)) { return $values[$name] }; return $fallback }
    $number = { param($name) try { return [double](& $get $name) } catch { return [double]::NaN } }
    $samples = [double](& $number 'route_preflight_samples')
    $window = [double](& $number 'benchmark_window_s')
    $missing = [double](& $number 'route_preflight_local_missing')
    $badRim = [double](& $number 'route_preflight_rim_unverified')
    $invalid = [double](& $number 'route_preflight_invalid')
    $markerZero = [double](& $number 'route_preflight_local_marker_zero')
    $markerOne = [double](& $number 'route_preflight_local_marker_one')
    $markerMultiple = [double](& $number 'route_preflight_local_marker_multiple')
    $rimCertified = [double](& $number 'route_preflight_rim_reason_none')
    $reasons = [System.Collections.Generic.List[string]]::new()
    $checks = [ordered]@{}
    $checks['summary_present'] = Test-Path -LiteralPath $summaryPath
    $checks['sample_count'] = $samples -ge 100
    $checks['measurement_window'] = $window -ge 300.0 -and $window -lt 301.0
    $checks['original_duration_minimum'] = $window -ge 299.0
    $checks['local_marker_complete'] = $missing -eq 0 -and $markerZero -eq 0 -and $markerOne -eq $samples -and $markerMultiple -eq 0
    $checks['strict_rim_complete'] = $badRim -eq 0 -and $rimCertified -eq $samples
    $checks['observations_valid'] = $invalid -eq 0
    $checks['native_status_pass'] = (& $get 'route_preflight_status') -eq 'pass'
    $expectedMap = 'C01/polygon/regular/40-gon-closed-1.0.aamap.xml'
    $checks['effective_map'] = (& $get 'route_preflight_map_identity_seen') -eq '1' -and
        (& $get 'route_preflight_map_requested') -eq $expectedMap -and
        (& $get 'route_preflight_map_effective') -eq $expectedMap -and
        (& $get 'route_preflight_map_fallback') -eq '0'
    $edgeMin = [double](& $number 'route_preflight_rim_edges_min')
    $edgeMax = [double](& $number 'route_preflight_rim_edges_max')
    $vertexMin = [double](& $number 'route_preflight_rim_vertices_min')
    $vertexMax = [double](& $number 'route_preflight_rim_vertices_max')
    $checks['stable_40gon_geometry'] = $edgeMin -ge 40 -and $edgeMin -eq $edgeMax -and
        $vertexMin -eq $vertexMax -and $edgeMin -eq $vertexMin -and
        (& $get 'route_preflight_geometry_changed_samples') -eq '0'
    $progress = @(Get-C01ProgressRows -ProgressPath $progressPath)
    $checks['progress_coverage'] = Test-C01ProgressCoverage -Rows $progress
    $progressCountsMatch = $false
    if ($progress.Count -gt 0) {
        $last = $progress[-1]
        $progressCountsMatch = [double]$last.samples -eq $samples -and
            [double]$last.local_missing -eq $missing -and
            [double]$last.rim_unverified -eq $badRim -and
            [double]$last.invalid -eq $invalid
    }
    $checks['progress_writes'] = (& $get 'route_preflight_progress_write_errors') -eq '0' -and
        (& $get 'route_preflight_progress_rows') -eq [string]$progress.Count -and $progressCountsMatch
    $geometryRows = @()
    if (Test-Path -LiteralPath $geometryPath) { $geometryRows = @(Import-Csv -LiteralPath $geometryPath) }
    $checks['geometry_snapshot'] = $geometryRows.Count -eq $edgeMax -and
        (& $number 'route_preflight_geometry_snapshot_edges') -eq $edgeMax
    $checks['recording_disabled'] = !(Test-Path -LiteralPath (Join-Path $var 'arena-route')) -and
        (& $get 'route_record_accepted') -eq '0' -and (& $get 'route_record_written') -eq '0'
    foreach ($key in @($checks.Keys)) { if (!$checks[$key]) { $reasons.Add($key) } }
    return [pscustomobject]@{
        status = $(if ($reasons.Count -eq 0) { 'PASS' } else { 'FAIL' })
        reasons = @($reasons)
        checks = $checks
        profile = $ProfilePath
        summary = $summaryPath
        progress = $progressPath
        geometry = $geometryPath
        measurement_seconds = $window
        samples = $samples
        local_missing = $missing
        local_marker_zero = $markerZero
        local_marker_one = $markerOne
        local_marker_multiple = $markerMultiple
        rim_unverified = $badRim
        rim_certified = $rimCertified
        invalid = $invalid
        map_requested = (& $get 'route_preflight_map_requested')
        map_effective = (& $get 'route_preflight_map_effective')
        map_fallback = (& $get 'route_preflight_map_fallback')
        rim_edges_min = (& $get 'route_preflight_rim_edges_min')
        rim_edges_max = (& $get 'route_preflight_rim_edges_max')
        rim_vertices_min = (& $get 'route_preflight_rim_vertices_min')
        rim_vertices_max = (& $get 'route_preflight_rim_vertices_max')
        progress_rows = $progress.Count
        final_progress = $(if ($progress.Count) { $progress[-1] } else { $null })
        summary_fields = $values
        geometry_snapshot_edges = $geometryRows.Count
    }
}

Export-ModuleMember -Function Test-C01GameplayStarted, Get-C01AutomationPhase, Get-C01ProgressRows, Test-C01ProgressCoverage, Stop-C01GameNormally, Get-C01PreflightReport
