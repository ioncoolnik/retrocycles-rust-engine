# Capture and validate one live PresentMon run without controlling the game.
param(
    [Parameter(Mandatory = $true)][ValidateRange(1, 2147483647)][int]$ProcessId,
    [ValidateRange(5, 600)][int]$DurationSeconds = 20,
    [string]$Executable = 'artifacts/live-capture/Retrocycles-phase3b5.exe',
    [string]$ExpectedGameSha256 = '8D4DEE7FA9888599DEBEFA71F62D21B85E4749807C48B33359B97EE3555F27B4',
    [string]$Tool = 'artifacts/phase3b-final/presentation-raw/wpr-gpu-20261203-064950-pid25436/analysis/PresentMon-2.6.0-x64.exe',
    [string]$OutputRoot = 'artifacts/phase3b-final/presentation-raw',
    [ValidateRange(0, 60)][int]$DelaySeconds = 0,
    [switch]$AbsoluteTimestamps,
    [string]$ValidateExistingCsv
)
$ErrorActionPreference = 'Stop'
function Test-PresentationCsv {
    param([string]$Path, [int]$ExpectedPid, [string]$ExpectedName, [bool]$UseAbsoluteTimestamps)
    if (-not (Test-Path -LiteralPath $Path -PathType Leaf)) { throw "PresentMon CSV missing: $Path" }
    $bytes = (Get-Item -LiteralPath $Path).Length
    if ($bytes -le 0) { throw "PresentMon CSV empty: $Path" }
    $header = Get-Content -LiteralPath $Path -TotalCount 1
    $columns = @($header -split ',')
    $timeColumn = if ($UseAbsoluteTimestamps) { 'TimeInDateTime' } else { 'TimeInMs' }
    foreach ($name in @('Application', 'ProcessID', 'PresentMode', $timeColumn,
            'MsBetweenDisplayChange', 'MsUntilDisplayed', 'MsGPUTime', 'MsGPUBusy')) {
        if ($columns -notcontains $name) { throw "CSV missing column: $name" }
    }
    $rows = @(Import-Csv -LiteralPath $Path)
    if ($rows.Count -eq 0) { throw 'PresentMon CSV has no frame rows' }
    $display = 0
    $previous = $null
    foreach ($row in $rows) {
        if ($row.ProcessID -ne "$ExpectedPid" -or $row.Application -ne $ExpectedName) {
            throw "CSV row does not belong to $ExpectedName PID $ExpectedPid"
        }
        $time = if ($UseAbsoluteTimestamps) {
            [datetime]::Parse($row.TimeInDateTime, [Globalization.CultureInfo]::InvariantCulture)
        } else {
            [double]::Parse($row.TimeInMs, [Globalization.CultureInfo]::InvariantCulture)
        }
        if (($time -is [double] -and ([double]::IsNaN($time) -or [double]::IsInfinity($time))) -or
            ($null -ne $previous -and $time -lt $previous)) {
            throw 'CSV presentation timestamps are invalid or reordered'
        }
        $previous = $time
        if ($row.MsBetweenDisplayChange -ne 'NA' -and $row.MsBetweenDisplayChange) {
            $interval = [double]::Parse($row.MsBetweenDisplayChange, [Globalization.CultureInfo]::InvariantCulture)
            if ([double]::IsNaN($interval) -or [double]::IsInfinity($interval) -or $interval -le 0) { throw 'Invalid display-change interval' }
            $display++
        }
    }
    if ($display -eq 0) { throw 'CSV contains no confirmed display-change intervals' }
    [pscustomobject]@{
        csv_bytes = $bytes; csv_rows = $rows.Count; target_rows = $rows.Count
        display_interval_rows = $display
        csv_sha256 = (Get-FileHash -LiteralPath $Path -Algorithm SHA256).Hash
    }
}
$root = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$exe = (Resolve-Path (Join-Path $root $Executable)).Path
$toolPath = (Resolve-Path (Join-Path $root $Tool)).Path
$output = if ([IO.Path]::IsPathRooted($OutputRoot)) {
    [IO.Path]::GetFullPath($OutputRoot)
} else {
    [IO.Path]::GetFullPath((Join-Path $root $OutputRoot))
}
$expectedToolHash = 'B2A706BC6AD475749E3B7E3409263AA1E6906D45BDCF993F6DBC0F660188F1AF'
$gameHash = (Get-FileHash -LiteralPath $exe -Algorithm SHA256).Hash
$toolHash = (Get-FileHash -LiteralPath $toolPath -Algorithm SHA256).Hash
if ($gameHash -ne $ExpectedGameSha256) { throw "Unexpected game executable hash: $gameHash" }
if ($toolHash -ne $expectedToolHash) { throw "Unexpected PresentMon executable hash: $toolHash" }
$target = Get-CimInstance Win32_Process -Filter "ProcessId=$ProcessId"
if (-not $target -or -not $target.ExecutablePath -or $target.ExecutablePath -ine $exe) {
    throw "PID $ProcessId is not the expected executable: $exe"
}
$process = Get-Process -Id $ProcessId -ErrorAction Stop
if ($process.HasExited) { throw "PID $ProcessId exited before capture" }
if ($ValidateExistingCsv) {
    $existingPath = if ([IO.Path]::IsPathRooted($ValidateExistingCsv)) {
        $ValidateExistingCsv
    } else {
        Join-Path $root $ValidateExistingCsv
    }
    $existing = (Resolve-Path -LiteralPath $existingPath).Path
    Test-PresentationCsv -Path $existing -ExpectedPid $ProcessId -ExpectedName ([IO.Path]::GetFileName($exe)) -UseAbsoluteTimestamps $AbsoluteTimestamps.IsPresent | ConvertTo-Json
    return
}
if (-not (Test-Path -LiteralPath $output -PathType Container)) {
    New-Item -ItemType Directory -Path $output -Force | Out-Null
}
$run = Join-Path $output ('presentmon-validated-{0}-pid{1}-{2}' -f (Get-Date -Format 'yyyyMMdd-HHmmss'), $ProcessId, [guid]::NewGuid().ToString('N').Substring(0, 8))
New-Item -ItemType Directory -Path $run -ErrorAction Stop | Out-Null
$csv = Join-Path $run 'presents.csv'
$stdout = Join-Path $run 'stdout.txt'
$stderr = Join-Path $run 'stderr.txt'
$metaPath = Join-Path $run 'metadata.json'
$metadata = [ordered]@{
    status = 'started'; game_pid = $ProcessId; game_executable = $exe
    game_sha256 = $gameHash; presentmon_executable = $toolPath
    presentmon_sha256 = $toolHash; presentmon_version = '2.6.0'
    duration_seconds = $DurationSeconds; delay_seconds = $DelaySeconds
    absolute_timestamps = $AbsoluteTimestamps.IsPresent
    capture_timezone = (Get-TimeZone).Id; capture_utc_offset = (Get-Date -Format 'zzz')
    started = (Get-Date).ToString('o'); started_utc = ([DateTimeOffset]::UtcNow).ToString('o'); csv_path = $csv
    stdout_path = $stdout; stderr_path = $stderr
    command_options = '--process_id <pid> --timed <seconds> --terminate_after_timed --no_console_stats --write_display_metadata [--date_time] --output_file <absolute path>'
}
try {
    $arguments = '--process_id {0} --timed {1} --terminate_after_timed --no_console_stats --write_display_metadata --output_file "{2}"' -f $ProcessId, $DurationSeconds, $csv
    if ($DelaySeconds -gt 0) { $arguments += ' --delay ' + $DelaySeconds }
    if ($AbsoluteTimestamps) { $arguments += ' --date_time' }
    $capture = Start-Process -FilePath $toolPath -ArgumentList $arguments -WorkingDirectory $run -WindowStyle Hidden -RedirectStandardOutput $stdout -RedirectStandardError $stderr -PassThru -Wait
    $metadata.exit_code = $capture.ExitCode
    $metadata.ended = (Get-Date).ToString('o')
    $metadata.ended_utc = ([DateTimeOffset]::UtcNow).ToString('o')
    $metadata.csv_bytes = if (Test-Path -LiteralPath $csv) { (Get-Item -LiteralPath $csv).Length } else { 0 }
    if ($capture.ExitCode -ne 0) { throw "PresentMon exited with code $($capture.ExitCode)" }
    if ($metadata.csv_bytes -le 0) { throw 'PresentMon recorded but created no CSV; no matching presents may have been observed' }
    $validated = Test-PresentationCsv -Path $csv -ExpectedPid $ProcessId -ExpectedName ([IO.Path]::GetFileName($exe)) -UseAbsoluteTimestamps $AbsoluteTimestamps.IsPresent
    $metadata.csv_rows = $validated.csv_rows
    $metadata.target_rows = $validated.target_rows
    $metadata.csv_sha256 = $validated.csv_sha256
    $metadata.display_interval_rows = $validated.display_interval_rows
    $metadata.status = 'validated-target-presentations'
} catch {
    $metadata.status = 'failed'
    $metadata.error = $_.Exception.Message
} finally {
    if (-not $metadata.ended) {
        $metadata.ended = (Get-Date).ToString('o')
        $metadata.ended_utc = ([DateTimeOffset]::UtcNow).ToString('o')
    }
    $metadata | ConvertTo-Json -Depth 5 | Set-Content -LiteralPath $metaPath -Encoding UTF8
}
if ($metadata.status -ne 'validated-target-presentations') { throw "PresentMon capture failed: $($metadata.error). See $metaPath" }
Write-Output "Validated $($metadata.target_rows) target presents ($($metadata.display_interval_rows) display intervals): $csv"
