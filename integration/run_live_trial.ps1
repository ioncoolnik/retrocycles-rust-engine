param(
    [ValidateSet('capture-only','replay-shadow','probe-shadow')][string]$Mode,
    [string]$Trial,
    [int]$Seconds = 20,
    [string]$Executable = 'artifacts/live-capture/Retrocycles-phase3b4.exe',
    [string]$DataRoot,
    [string]$Replay = 'artifacts/phase3a-live-profile/var/arena-shadow.csv.replay',
    [ValidateSet('0','1')][string]$Recording = '1',
    [string]$OutputRoot = 'artifacts/phase3b-trials'
)
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
if (-not $DataRoot) { $DataRoot = Join-Path $root 'upstream/runtime' }
$exe = (Resolve-Path (Join-Path $root $Executable)).Path
$data = (Resolve-Path $DataRoot).Path
$replayFile = (Resolve-Path (Join-Path $root $Replay)).Path
$profile = Join-Path $root (Join-Path $OutputRoot $Trial)
if (Test-Path (Join-Path $profile 'var/arena-capture.txt')) { throw "Trial already has a log: $Trial" }
New-Item -ItemType Directory -Force (Join-Path $profile 'var') | Out-Null
Copy-Item (Join-Path $root 'artifacts/phase3b-base-user.cfg') (Join-Path $profile 'var/user.cfg') -Force
$env:RETROCYCLES_ARENA_DIAGNOSTICS = '1'
$env:RETROCYCLES_ARENA_BENCH_MODE = $Mode
$env:RETROCYCLES_ARENA_BENCH_SECONDS = "$Seconds"
$env:RETROCYCLES_ARENA_REPLAY_FILE = $replayFile
$env:RETROCYCLES_ARENA_RECORD = $Recording
$env:SDL_AUDIODRIVER = 'dummy'
Remove-Item Env:RETROCYCLES_ARENA_SHADOW -ErrorAction SilentlyContinue
$arguments = '--datadir "' + $data + '" --configdir "' + (Join-Path $data 'config') +
    '" --userdatadir "' + $profile + '"'
$started = Get-Date
$process = Start-Process -FilePath $exe -ArgumentList $arguments -WorkingDirectory (Split-Path $exe) -PassThru
Write-Output "Started trial=$Trial mode=$Mode pid=$($process.Id)"
$samples = [System.Collections.Generic.List[object]]::new()
$log = Join-Path $profile 'var/arena-capture.txt'
$deadline = $started.AddMinutes(3)
while ((Get-Date) -lt $deadline) {
    $process.Refresh()
    if ($process.HasExited) { break }
    $samples.Add([pscustomobject]@{
        timestamp = (Get-Date).ToString('o')
        private_bytes = $process.PrivateMemorySize64
        working_set_bytes = $process.WorkingSet64
    })
    if (Test-Path $log) {
        Start-Sleep -Seconds 1
        break
    }
    Start-Sleep -Milliseconds 500
}
$samples | Export-Csv (Join-Path $profile 'memory.csv') -NoTypeInformation
$complete = (Test-Path $log) -and ((Get-Content $log -Tail 1) -match '^rust_walls=')
$meta = [ordered]@{
    trial = $Trial; mode = $Mode; requested_seconds = $Seconds
    recording = $Recording
    executable = $exe; executable_sha256 = (Get-FileHash $exe -Algorithm SHA256).Hash
    config_sha256 = (Get-FileHash (Join-Path $profile 'var/user.cfg') -Algorithm SHA256).Hash
    replay_sha256 = (Get-FileHash $replayFile -Algorithm SHA256).Hash
    started = $started.ToString('o'); ended = (Get-Date).ToString('o')
    log_complete = $complete; process_id = $process.Id
}
$meta | ConvertTo-Json | Set-Content (Join-Path $profile 'trial.json')
if (-not $process.HasExited) { Stop-Process -Id $process.Id -Force }
if (-not $complete) { throw "No complete timed log for $Trial" }
Write-Output "Completed trial=$Trial log=$log"
