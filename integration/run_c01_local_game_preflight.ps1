param(
    [Parameter(Mandatory = $true)][string]$Package,
    [Parameter(Mandatory = $true)][ValidatePattern('^[A-Fa-f0-9]{64}$')][string]$ExpectedExecutableSha256
)

$ErrorActionPreference = 'Stop'
$repo = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$packagePath = (Resolve-Path (Join-Path $repo $Package)).Path
$exe = Join-Path $packagePath 'Retrocycles.exe'
if (!(Test-Path -LiteralPath $exe -PathType Leaf)) { throw "Missing executable: $exe" }
$actualHash = (Get-FileHash -LiteralPath $exe -Algorithm SHA256).Hash
if ($actualHash -ne $ExpectedExecutableSha256.ToUpperInvariant()) {
    throw "Executable SHA-256 mismatch: expected $ExpectedExecutableSha256, got $actualHash"
}

$stamp = Get-Date -Format 'yyyyMMdd-HHmmss'
$profile = Join-Path $repo "artifacts/c01-workload-preflight-$stamp"
if (Test-Path -LiteralPath $profile) { throw "Refusing to reuse profile: $profile" }
$var = Join-Path $profile 'var'
$null = New-Item -ItemType Directory -Path $var
Copy-Item -LiteralPath (Join-Path $PSScriptRoot 'c01-local-game-capture.autoexec.cfg') `
    -Destination (Join-Path $var 'autoexec.cfg')

$old = @{}
foreach ($name in @('RETROCYCLES_ARENA_ROUTE_RECORD', 'RETROCYCLES_ARENA_DIAGNOSTICS',
                    'RETROCYCLES_ARENA_PREFLIGHT', 'RETROCYCLES_ARENA_BENCH_SECONDS',
                    'RETROCYCLES_ARENA_BENCH_MODE')) {
    $old[$name] = [Environment]::GetEnvironmentVariable($name, 'Process')
}
try {
    $env:RETROCYCLES_ARENA_ROUTE_RECORD = '0'
    $env:RETROCYCLES_ARENA_DIAGNOSTICS = '1'
    $env:RETROCYCLES_ARENA_PREFLIGHT = '1'
    $env:RETROCYCLES_ARENA_BENCH_SECONDS = '300'
    $env:RETROCYCLES_ARENA_BENCH_MODE = 'capture-only'
    $gameArgs = '--datadir "' + $packagePath + '" --configdir "' + (Join-Path $packagePath 'config') +
        '" --userdatadir "' + $profile + '"'
    $game = Start-Process -FilePath $exe -ArgumentList $gameArgs -WorkingDirectory $packagePath -PassThru
    Write-Host "Preflight game PID=$($game.Id) PROFILE=$profile EXE_SHA256=$actualHash"
    Write-Host 'Manually select Play Game > Local Game and play normally for the complete 300-second preflight window.'
    Write-Host 'Then close the game normally. Recording is disabled; no route capture is created.'
    $windowFinished = $false
    while (!$game.HasExited) {
        if (!$windowFinished -and (Test-Path -LiteralPath (Join-Path $var 'arena-capture.txt'))) {
            $summaryText = Get-Content -LiteralPath (Join-Path $var 'arena-capture.txt') -Raw
            if ($summaryText -match 'route_preflight_status=') {
                Write-Host 'The 300-second preflight window has ended. Close the game normally now.'
                $windowFinished = $true
            }
        }
        if (!$game.HasExited) { Start-Sleep -Seconds 1 }
        $game.Refresh()
    }
} finally {
    foreach ($name in $old.Keys) {
        if ($null -eq $old[$name]) { [Environment]::SetEnvironmentVariable($name, $null, 'Process') }
        else { [Environment]::SetEnvironmentVariable($name, $old[$name], 'Process') }
    }
}

$summary = Join-Path $var 'arena-capture.txt'
if (!(Test-Path -LiteralPath $summary)) { throw "Preflight produced no summary: $summary" }
$text = Get-Content -LiteralPath $summary -Raw
function Read-Field([string]$Name) {
    $match = [regex]::Match($text, '(?:^|\s)' + [regex]::Escape($Name) + '=([^\s]+)')
    if (!$match.Success) { throw "Preflight summary is missing $Name" }
    return $match.Groups[1].Value
}
$observations = [int64](Read-Field 'route_preflight_samples')
$missingLocal = [int64](Read-Field 'route_preflight_local_missing')
$badRim = [int64](Read-Field 'route_preflight_rim_unverified')
$invalid = [int64](Read-Field 'route_preflight_invalid')
$status = Read-Field 'route_preflight_status'
$window = [double](Read-Field 'benchmark_window_s')
if ($observations -lt 100 -or $window -lt 299 -or $missingLocal -ne 0 -or $badRim -ne 0 -or
    $invalid -ne 0 -or $status -ne 'pass') {
    throw "Preflight failed: samples=$observations window_s=$window local_missing=$missingLocal rim_unverified=$badRim invalid=$invalid status=$status; inspect $summary"
}
$mapSeen = Read-Field 'route_preflight_map_identity_seen'
$requestedMap = Read-Field 'route_preflight_map_requested'
$effectiveMap = Read-Field 'route_preflight_map_effective'
$mapFallback = Read-Field 'route_preflight_map_fallback'
$snapshotEdges = [int64](Read-Field 'route_preflight_geometry_snapshot_edges')
$edgeMin = [int64](Read-Field 'route_preflight_rim_edges_min')
$edgeMax = [int64](Read-Field 'route_preflight_rim_edges_max')
$vertexMin = [int64](Read-Field 'route_preflight_rim_vertices_min')
$vertexMax = [int64](Read-Field 'route_preflight_rim_vertices_max')
$certifiedRims = [int64](Read-Field 'route_preflight_rim_reason_none')
$geometryChanges = [int64](Read-Field 'route_preflight_geometry_changed_samples')
$localReasons = [int64](Read-Field 'route_preflight_local_reason_present') +
    [int64](Read-Field 'route_preflight_local_reason_no_config') +
    [int64](Read-Field 'route_preflight_local_reason_no_net_player') +
    [int64](Read-Field 'route_preflight_local_reason_cycle_absent') +
    [int64](Read-Field 'route_preflight_local_reason_unclassified')
$markersZero = [int64](Read-Field 'route_preflight_local_marker_zero')
$markersOne = [int64](Read-Field 'route_preflight_local_marker_one')
$markersMultiple = [int64](Read-Field 'route_preflight_local_marker_multiple')
$rimReasons = [int64](Read-Field 'route_preflight_rim_reason_none') +
    [int64](Read-Field 'route_preflight_rim_reason_edge_count') +
    [int64](Read-Field 'route_preflight_rim_reason_invalid_edge') +
    [int64](Read-Field 'route_preflight_rim_reason_vertex_edge_count') +
    [int64](Read-Field 'route_preflight_rim_reason_vertex_degree') +
    [int64](Read-Field 'route_preflight_rim_reason_open_disconnected') +
    [int64](Read-Field 'route_preflight_rim_reason_self_intersection') +
    [int64](Read-Field 'route_preflight_rim_reason_mixed_turn') +
    [int64](Read-Field 'route_preflight_rim_reason_degenerate')
$geometryFile = Join-Path $var 'arena-preflight-geometry.csv'
if ($mapSeen -ne '1' -or $requestedMap -ne 'C01/polygon/regular/40-gon-closed-1.0.aamap.xml' -or
    $effectiveMap -ne $requestedMap -or $mapFallback -ne '0' -or $edgeMin -lt 3 -or
    $edgeMin -lt 40 -or $edgeMin -ne $edgeMax -or $vertexMin -ne $vertexMax -or $edgeMin -ne $vertexMin -or
    $certifiedRims -ne $observations -or $markersZero -ne 0 -or $markersOne -ne $observations -or
    $markersMultiple -ne 0 -or $geometryChanges -ne 0 -or
    $snapshotEdges -ne $edgeMin -or $localReasons -ne $observations -or $rimReasons -ne $observations -or
    !(Test-Path -LiteralPath $geometryFile)) {
    throw "Preflight diagnostics incomplete or inconsistent: map_seen=$mapSeen requested=$requestedMap effective=$effectiveMap fallback=$mapFallback edges=$edgeMin..$edgeMax vertices=$vertexMin..$vertexMax geometry_changes=$geometryChanges local_reason_total=$localReasons rim_reason_total=$rimReasons geometry_file=$geometryFile"
}
$geometryRows = @(Import-Csv -LiteralPath $geometryFile)
if ($geometryRows.Count -ne $snapshotEdges) {
    throw "Geometry snapshot row mismatch: rows=$($geometryRows.Count) expected=$snapshotEdges"
}
if (Test-Path -LiteralPath (Join-Path $var 'arena-route')) {
    throw 'Recording was expected to be disabled, but an arena-route directory exists.'
}
Write-Host "PREFLIGHT=PASS samples=$observations window_s=$window summary=$summary"
