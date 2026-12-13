# Phase 3B controlled live benchmark

## Status

**Phase 3B closed on 4 December 2026 (India Standard Time), with the
measurement limitations below retained.**
Nine 20-second trials verified CPU-loop and SDL swap timing across all three
modes. Six additional trials verified recording on/off with identical replay
decisions. The later paired display campaign has three accepted 20-second
trials per mode, with full PresentMon and foreground coverage. PresentMon's
explicit `Dropped` field was retained. An offline replay experiment now
measures recording-related Rust allocations and output-writing CPU cycles.
Live allocation counts and a reliable time value for the full recording CPU
cost were not obtained. The trial modes kept native gameplay in control.
Phase 4 architecture review follows this closure; no Phase 4 implementation
is included here.

## Final audit

| Evidence | Verified result | Limit |
| --- | --- | --- |
| Three-mode CPU and SDL benchmark | Nine accepted trials, three per mode. Two earlier trials rejected. Stored trial and comparison CSVs reproduced from raw logs. | Mean loop differences of 2.7–2.8 µs are comparable to trial variation. No measurable speedup or penalty established. SDL measures swap calls. |
| Recording on/off | Six accepted live trials, three per condition, zero rejected. Each processed 229 decisions with checksum `fa1cec27bebf19f5`. On-minus-off mean loop interval was 4.95 µs and mean sampled peak private memory was 2,367,488 bytes higher. A separate offline experiment measured 234 additional Rust allocations requesting 2,370,335 bytes per session, and output-writing CPU cycles. | No statistically meaningful live loop effect established. Live allocation count, committed buffer memory, and full recording CPU time remain unmeasured. Offline cycles are not elapsed microseconds. |
| Native clearance probes | 370 batches across three earlier probe runs. Mean aggregate cost was 12.954 ms per trial. Worst recorded batch was 8.56 ms. | Measured on the game thread. Worker-thread safety and a causal presentation impact remain unverified. |
| Windows display timing | The later paired campaign accepted nine trials, three per mode. Each has full CPU/PresentMon overlap, foreground coverage, executable and tool identity, and explicit displayed/dropped/unknown counts. | Live match conditions differ. The legacy `Dropped` flag identifies presents that did not display, without identifying why. |

The earlier audit independently matched all 15 accepted trial metadata files to
the current executable bytes, each trial's saved `var/user.cfg`, and the
canonical replay. Both campaigns' trial configurations matched their
recorded `572CB627…` SHA-256. The current common seed file has SHA-256
`23F2A35B95D37310FE29CD6DF705082CA8C612D7AAAC38A37160218A87B01B56`.
Use a preserved trial configuration with a verified digest to reproduce
the earlier campaigns. p6 recorded the newer seed's hash in preflight.
The saved p6 configuration reflects the exited game and differs from that
preflight digest.

### Presentation pilots p1–p6

CPU values below are the recorded aggregates, in microseconds. A logged
window duration does not establish that an ETW trace covered it.

| Pilot | CPU window (s) | Accepted | Loop mean / p99 (µs) | PresentMon evidence | Audit disposition |
| --- | ---: | ---: | ---: | --- | --- |
| p1 | 20.0064 | 157 | 3381.73 / 15281.8 | No trace | CPU observations only. PID 22992 was reported, with no saved PID or executable identity in this trial's raw log. |
| p2 | 20.0094 | 234 | 3204.59 / 5192.9 | PID 8872, exit 6, access denied, no CSV | CPU observations only. Capture metadata's game and tool hashes match the available files. |
| p3 | — | — | — | PID 1804, 2,710 calls, 36 display intervals, 19.072 s relative span | Standalone display evidence. CSV identity and hash passed. No CPU log. |
| p4 | 20.0079 | 4 | 6909.98 / 16739.9 | No trace | Insufficient observations for comparison. Raw log has no process identity. |
| p5 | 24.8769 | 215 | 2786.48 / 4157.1 | PID 16412, 10,762 calls, 1,796 display intervals, 29.980 s relative span | CPU and display files exist. The CPU window was outside the 20 ± 0.2 s target and there is no common timestamp basis, so overlap is unverified. |
| p6 | 20.0007 (monotonic) | 235 | 3089.33 / 5061.0 | PID 19840, 14,448 calls across the CSV, including 6,616 inside the CPU UTC interval | Paired. PID, executable path and SHA-256, row order, clock conversion, and full window coverage verified. |

p3 and p5 CSV hashes match their saved validation records. p2, p3, and p5
record the `phase3b5.exe` digest, while p6 records the
`phase3b5-wallclock.exe` digest. The archived PresentMon binary also matches
the recorded tool digest. The earlier PID 25436 standalone trace reproduced
2,851 target rows and 454 display intervals. The WPR ETL hash matched its
record and its saved decode has 39 DWM rows and zero target rows.

### Checks run for this audit

- `cargo test --workspace --locked --quiet` and the corresponding
  `--release` command each passed 82 tests and one doctest.
- Both benchmark summarizers were run with their CSV output redirected to
  an in-memory comparison. All five saved summary tables matched.
- An independent raw CSV audit checked hashes, PID and application identity,
  row order, the p6 UTC conversion against both trace boundaries, the
  overlap count, and the display-interval distribution. p2 remains a
  recorded capture failure. The audit ran no new live trials.

### Closed-phase limitations

1. Live allocation counts and committed recording memory were not isolated.
   The paired worker-cycle deltas below change sign, and the opt-in worker
   stage timer measures elapsed time rather than CPU time. A full recording
   CPU estimate remains unavailable. Offline allocation and output-cycle
   results cannot be substituted for live counters.
2. Treat the paired display comparison as descriptive. All modes used one
   executable and settings, but native live matches were not identical.
   Deterministic replay establishes the planner's fixed input sequence in
   replay-shadow, not identical native gameplay across all modes.

## Procedure and identity

Run `integration/run_live_trial.ps1 -Mode <capture-only|replay-shadow|probe-shadow>
-Trial <unique-id> -Seconds 20` from the repository root. The script copies
`artifacts/phase3b-base-user.cfg` into an isolated profile, launches
`artifacts/live-capture/Retrocycles-phase3b4.exe`, samples process private and
working-set bytes every 500 ms, waits for a complete timed log, then stops only
that diagnostic process. In the visible game window choose **Play Game → Local
Game**. The timer starts at the first simulation step and closes diagnostics
after 20 seconds without changing game controls or using Escape. Each trial
directory contains `trial.json`, `memory.csv`, and `var/arena-capture.txt`;
shadow modes also contain `var/arena-shadow.csv` and a replay file.

All nine valid runs used executable SHA-256
`331DC5FF29D5F0EFADA68AB839F2FF630700F77CE93C4C146B1916A1E986A117`,
configuration SHA-256
`572CB627ED79E38E1B84278F09B7ED613B2C7D8410A0E8DD1AECA917041A6ADF`,
and canonical replay SHA-256
`47AC91E8AFA228F0E853FC2EF102D6EAF9C983291566CDCA68E6A168294C2AF7`.
The settings file specifies windowed 640×480, VSync 1, maximum FPS 360, and
swap mode 1. The same `upstream/runtime` resources and local game menu were
used for all trials. That runtime displays the upstream *Armagetron Advanced*
branding; the tested executable is the Rust-integrated diagnostic build.

Run `python integration/summarize_phase3b.py` to regenerate `valid.csv`,
`rejected.csv`, and `comparison.csv` under `artifacts/phase3b-trials`. The
script checks complete logs, expected mode, 20 ± 0.2-second window, nonzero
swaps, probe presence, snapshot count, and executable/config/replay hashes.
The old 220-second `a1` trial and the pre-fix `a1-window` trial are rejected
and excluded. Each valid trial had two round generations and 233–235 accepted
snapshots. These are closely matched conditions, not an identical movement or
collision sequence. Replay-shadow evaluates the old canonical planner inputs,
not current live positions.

## Results

Values below are **means of three per-trial summaries**, in microseconds.
They are not pooled frame-level percentiles. Full per-trial mean, median, p95,
p99, maximum, counts, and source paths are in `valid.csv`.

| Mode | CPU loop mean ± trial SD | CPU loop p99 | Swap interval mean | Swap interval p99 | Swap-call mean | Peak private bytes, mean |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Capture-only | 2839.31 ± 2.15 | 4404.00 | 2842.29 | 5136.67 | 445.36 | 88,031,232 |
| Replay-shadow | 2842.04 ± 3.26 | 4430.53 | 2838.49 | 5106.40 | 439.48 | 90,604,885 |
| Probe-shadow | 2842.15 ± 5.32 | 4401.10 | 2839.87 | 5085.07 | 449.98 | 90,320,896 |

The differences in loop means are around 2.7–2.8 µs relative to capture-only,
similar to the between-trial variation. Swap intervals do not show a consistent
increase. These nine runs do not establish a measurable frame-rate penalty or
speedup. The 640×480, VSync-enabled setup may mask small CPU changes.

Probe-shadow ran 123, 123, and 124 native probe batches. Their mean durations
were 85.83, 113.21, and 115.96 µs; p95 durations were 102.1, 115.1, and
126.7 µs; p99 durations were 157, 147, and 165 µs. The measured probe total
averaged 12,954 µs per 20-second trial. Maximum outliers reached 5.33–8.56 ms.
Probes run on the game thread; the 20-second mean cost is small, but rare
outliers matter for frame pacing. `gSensor` reads native grid, wall, and cycle
objects, so moving it to a worker would require proven thread-safe snapshots
and lifetime management.

Replay-shadow processed 229 canonical inputs in each run with zero queue drops.
Probe-shadow recorded 123–124 live decisions with zero queue drops. The worker
and log buffer are therefore different workloads across these modes. The
fixed buffer reservation reported by the Rust bridge is 2,327,456 bytes in
these runs; it is **not** a measurement of committed memory. Sampled peak
private bytes were about 2.3–2.6 MB higher in shadow modes than capture-only,
but that difference includes the worker thread, replay dataset, planner,
allocator, and recording buffer. It cannot be attributed to recording alone.
The post-window `shadow_finish_us` values include worker join and CSV/replay
serialization and are in `valid.csv`; they do not isolate in-loop record cost.
That initial three-mode comparison did not isolate recording. The matched
recording-on/off comparison below addresses its CPU-loop and private-memory
proxies; allocation counts remain unavailable.

## SDL timing and initial tracing limitation

`rSysdep.cpp` uses SDL 1 `SDL_GL_SwapBuffers` (or Win32 `SwapBuffers` on the
native fallback). The diagnostic clock records time between swap **calls** and
time blocked inside each call. It does not observe when a frame reaches the
display. PresentMon was absent at the time of the initial CPU trials.
Windows Performance Recorder exposes
a GPU profile, but starting it returned `0xC5585011` because the current
non-administrator session could not enable system performance profiling. Thus
actual application-present/display-present intervals and drops were not
measured.

## Recording-only matched comparison (2026-12-03)

The bridge now accepts `RETROCYCLES_ARENA_RECORD=0` to omit decision rows and
the replay file while leaving observation capture, the replay-shadow worker,
planner calls, and decisions active. Six alternating 20-second trials used the
same `Retrocycles-phase3b5.exe` (SHA-256
`8D4DEE7FA9888599DEBEFA71F62D21B85E4749807C48B33359B97EE3555F27B4`),
config, canonical replay, resources, window setup, frame limit, and VSync.
All trials had two generations, 234–235 accepted observations, zero rejected
observations and probes, 229 processed planner decisions, zero queue drops,
and identical decision checksum `fa1cec27bebf19f5`. Recording-on wrote 229
rows and a replay file per trial; recording-off wrote neither. This verifies
equivalent replay inputs and outputs, although the live game states were not
identical. The worker still runs in both conditions. The 20-second timer began
on the first game step; the diagnostic instance was stopped after a complete
log. The installed build and shortcuts were untouched.

The table gives the mean of three per-trial statistics, with trial ranges in
parentheses. Units are microseconds unless specified. These are distributions
of CPU loop intervals and SDL swap calls, **not display presentation times**.

| Statistic | Recording off | Recording on |
|---|---:|---:|
| CPU loop mean | 2855.43 (2841.96–2865.73) | 2860.38 (2851.06–2865.10) |
| CPU loop median | 2995.00 (2987.50–2999.30) | 2994.33 (2991.50–2997.70) |
| CPU loop p95 / p99 | 4080.03 / 4434.50 | 4065.53 / 4451.43 |
| CPU loop maximum | 11061.50 (7189–17585) | 11101.90 (7447–17349) |
| Swap interval mean | 2849.73 (2839–2855.93) | 2853.29 (2845.97–2862.08) |
| Swap interval median | 2942.80 | 2943.13 |
| Swap interval p95 / p99 | 4511.80 / 5175.33 | 4506.23 / 5146.77 |
| Swap interval maximum | 33295 (24725–41507) | 34652 (19237–46215) |
| Swap-call mean / median | 454.55 / 345.43 | 464.83 / 355.30 |
| Swap-call p95 / p99 | 1196.73 / 1993.47 | 1226.27 / 2018.57 |
| Swap-call maximum | 7855 (3681–14211) | 7191 (4470–11243) |
| Private bytes, peak mean | 88,337,067 | 90,704,555 |
| Private bytes, sampled mean | 86,310,649 | 86,756,643 |
| Worker finish wall time | 1978 | 3979 |

On-minus-off CPU-loop mean was 4.95 µs, smaller than trial-to-trial spread;
there is no defensible statistically meaningful loop-overhead conclusion from
three nonidentical live matches. Swap-call mean increased 10.28 µs, but this
is not proof of a presentation or recording effect. Post-window worker finish
time increased about 2 ms and includes join and file serialization; it is
wall time, not isolated CPU time. Recording throughput was 229 decisions per
20-second trial (about 11.45/s). The fixed-buffer accounting fell from
2,327,456 to 928 bytes when recording was disabled, a 2,326,528-byte capacity
difference. Sampled private-memory peak rose about 2.37 MB with recording;
sampled means varied more and can include allocator and game-state effects.
The fixed buffer is reserved capacity, not a committed-memory measurement.
Allocation counts and file-write CPU time were not available. The worker,
planner, and canonical replay were present in both conditions, so their fixed
cost must not be attributed to recording.

Raw logs and memory samples are in `artifacts/phase3b-final/raw/`.
`recording-valid.csv` has all six trials; `recording-rejected.csv` reports no
rejected trials. Reproduce with the same executable and config using
`integration/run_live_trial.ps1 -Mode replay-shadow -Recording 1` or
`-Recording 0`, `-Seconds 20`, distinct `-Trial` names, and the same
`-OutputRoot`; start Play Game → Local Game for each. Run
`python integration/summarize_recording.py` to validate completeness, hashes,
record counts, decisions, and timing windows.

## Earlier display capture attempts

At this point in the initial investigation no display-present trace had been
captured and PresentMon was absent. The available
Windows Performance Recorder is version 10.0.26100 (CoreSystem). Its GPU
profile start previously failed with `0xC5585011` in this non-administrator
session; the Administrators group is deny-only. The failure and absent trace
are recorded in `artifacts/phase3b-final/presentation-trace.csv`. No dropped
or discarded display frames or presentation modes can be reported from SDL
swap instrumentation.

An authorized administrator can install a supported PresentMon build and
capture the `Retrocycles-phase3b5.exe` process during three matched runs per
condition, exporting per-present timestamps, display status, and presentation
mode. Alternatively start WPR's GPU profile from an elevated terminal with
`wpr -start GPU -filemode`, run the match, then `wpr -stop trace.etl` and
inspect the ETL in Windows Performance Analyzer. Stop the trace if collection
fails; do not elevate the game or disable security controls. Keep the same
executable/config, 20-second window, and mode labels, and retain raw traces.
### Administrator-run ETW procedure

`integration/capture_presentation.ps1` uses the installed WPR 10.0.26100 GPU
profile. It checks for the exact `Retrocycles-phase3b5.exe` SHA-256 above,
requires one matching running process (or `-ProcessId`), refuses to disturb an
existing WPR session, and checks administrator membership. It never starts or
controls the game. `-DryRun` performs prerequisites without starting a trace
or creating output. The prior `0xC5585011` means this procedure must be run
manually in an authorized elevated PowerShell; the script does not elevate.

1. Launch `artifacts/live-capture/Retrocycles-phase3b5.exe` with the same
   resources, graphics config, window dimensions, limiter and VSync used in
   the matched benchmark. Enter Play Game → Local Game and start a match.
   Keep the game running and unobscured. Do not press Escape to control the
   benchmark.
2. Open PowerShell **as administrator**. From the project root, run
   `./integration/capture_presentation.ps1 -ProcessId <game PID> -DryRun`.
   Confirm the printed executable hash, PID, `is_administrator: true`, GPU
   profile, and intended output path. The script will reject a wrong binary.
3. Run `./integration/capture_presentation.ps1 -ProcessId <game PID>
   -DurationSeconds 20`. It starts `wpr -start GPU -filemode`, waits 20 seconds,
   and calls `wpr -stop` even if the wait or verification fails. Run separate
   captures for each comparable condition; keep their trial labels alongside
   the generated run directories. WPR traces system-wide GPU activity, so
   analysis must filter the recorded PID.
4. Each run creates `artifacts/phase3b-final/presentation-raw/
   wpr-gpu-<timestamp>-pid<PID>/` with `gpu.etl`, `metadata.json`,
   `wpr-start.txt`, and `wpr-stop.txt`. A `captured-unverified` status proves
   only that a nonempty ETL was saved while the game stayed alive. A failed
   start/stop remains in metadata and is not a valid measurement.
5. Analyze the ETL using a compatible PresentMon console build (not installed
   here): `PresentMon-<version>-x64.exe --etl_file <gpu.etl>
   --process_id <PID> --output_file <presents.csv>`. Preserve dropped rows;
   do **not** use `--exclude_dropped` or `--no_track_display`. Record the
   PresentMon version and exact command. Verify that the CSV has rows for the
   target PID, `PresentMode`, `DisplayedTime`, and dropped/discarded status.
   Calculate intervals from successive displayed events for that PID and
   swap chain; report median, mean, p95, p99, maximum, drops, and mode counts.
   If the WPR ETL cannot be decoded into those fields, mark the trial invalid
   and use a supported live PresentMon capture instead. An ETL file alone is
   not a display-presentation measurement.

PresentMon's [console documentation](https://github.com/GameTechDev/PresentMon/blob/main/README-ConsoleApplication.md)
defines `--etl_file`, PID filtering, CSV output, `PresentMode`, and
`DisplayedTime`. Microsoft's [WPR guidance](https://learn.microsoft.com/en-us/windows/apps/develop/performance/disk-memory)
identifies `0xC5585011` with a non-administrator profiling attempt.

### 2026-12-03 capture attempt

The verified `Retrocycles-phase3b5.exe` ran as PID 24080 with a responsive
window. A dry run confirmed its exact path and SHA-256, WPR GPU profile
availability, and an idle WPR session, but reported `is_administrator: false`.
The user's subsequent PowerShell window blocked `.ps1` execution; its policy
list had all scopes undefined and its administrator check also returned false
twice. The current token has Administrators as deny-only and is not in the
Performance Log Users group. No WPR trace started, no ETL or presentation CSV
was created, and no display events were measured. A compatible PresentMon
console is also absent. The trace is blocked pending an authorized elevated
terminal or an authorized Performance Log Users account plus a supported
PresentMon install. Do not change execution policy or treat the running game
as presentation evidence. Phase 3B remains partial.

### 2026-12-03 ETL analysis of the successful GPU capture

An authorized administrator subsequently captured
`artifacts/phase3b-final/presentation-raw/wpr-gpu-20261203-064950-pid25436/gpu.etl`
with WPR 10.0.26100 GPU/filemode. Its metadata records the exact benchmark
executable SHA-256, target PID 25436, an elevated session, a live main window,
and WPR stop exit code 0. The ETL is 385,875,968 bytes; SHA-256 is
`c867f009dd04eabd477df8020d59c537176f28d95dc13e3abfe80cb2f30b6905`.
The configured capture window was 20 seconds; `tracerpt` reports 22 seconds
of ETL coverage. The wider metadata start-to-end wall time includes WPR
startup/stop work and must not be used as the presentation interval.

`tracerpt` 10.0.26100.9818 successfully generated `analysis/etl-summary.txt`
and `analysis/etl-report.xml` without changing the ETL. It counted 3,999,008
events in 368 buffers with zero lost events. DxgKrnl and DXGI providers are
present. The summary did not list Dwm-Core or Win32k providers. Provider
presence alone does not establish displayed frames for this OpenGL client.

The official Intel PresentMon 2.6.0 console executable was downloaded from
the [GameTechDev release](https://github.com/GameTechDev/PresentMon/releases/tag/v2.6.0).
Its SHA-256 matched GitHub's published asset digest
`b2a706bc6ad475749e3b7e3409263aa1e6906d45bdcf993f6dbc0f660188f1af`,
and Windows verified its Intel code signature. Its own `--help` confirmed
`--etl_file`, `--process_id`, and `--output_file`. Offline decoding filtered
to PID 25436 returned exit code 0 but created no CSV rows. An unfiltered
decode created `analysis/presents-all.csv` with exactly 39 rows, all for
`dwm.exe` PID 1628 and **zero** for Retrocycles PID 25436. The DWM rows
cannot be relabelled as Retrocycles frames; their timing, presentation mode,
and drop state are not evidence of this game's display behaviour. The reason
the target's present sequence is absent is not established: the WPR GPU
profile may lack events needed by PresentMon for this OpenGL presentation
path, or the game may not have been presenting during that trace. The
metadata's alive/window checks alone cannot distinguish those cases.

Raw ETL, metadata, tracerpt outputs, PresentMon CSV and console outputs, the
verified decoder, and `analysis/SHA256SUMS.txt` are preserved under that run
directory. **Valid target presentation events: 0.** No target display-frame
interval, mean, median, p95, p99, presentation mode, dropped/discarded rate,
or GPU timing can be reported. This single trace is also insufficient for a
three-mode comparison with the earlier CPU-loop trials. Phase 3B remains
partial; Phase 4 has not started.

The minimum additional capture is a 20-second **live PresentMon console**
trace while the exact benchmark process is visibly rendering a Local Game
match. In an authorized elevated terminal, check the PID and executable
hash again, then run the verified official console binary with
`--process_id <current PID> --timed 20 --terminate_after_timed
--output_file <new CSV path>`. Do not use `--exclude_dropped` or
`--no_track_display`. Preserve the raw CSV, command, tool version, and
process metadata. A valid run must contain target PID rows with usable
display timing and mode fields; otherwise reject it and inspect tool errors
and ETW permissions. Repeat under matched graphics/game conditions for the
capture-only, replay-shadow, and probe-shadow modes before making a
comparative presentation-performance claim. PresentMon's
[console documentation](https://github.com/GameTechDev/PresentMon/blob/main/README-ConsoleApplication.md)
defines the relevant CSV fields and capture options.

### 2026-12-03 live PresentMon capture (PID 25436)

The verified Intel PresentMon 2.6.0 console subsequently captured
`artifacts/phase3b-final/presentation-raw/presentmon-live-20261203-065959-pid25436/presents.csv`.
The shell surfaced a nonfatal warning because console output was piped through
`Tee-Object`; `console.txt` records both `Started recording.` and
`Stopped recording.`. The shell did not print an exit code, so none is claimed.
The CSV is nonempty (668,739 bytes; SHA-256
`15db1e05215da70af312e8bd2fcea64e5f826fb0861be5843d77c70fa8404f0b`)
and contains 2,851 monotonically ordered rows, all for
`Retrocycles-phase3b5.exe` PID 25436. Its first-to-last `TimeInMs` span is
19,839.959 ms. All rows report `Composed: Copy with GPU GDI` presentation
mode, `PresentRuntime=Other`, and `SyncInterval=-1`. This is real ETW-derived
presentation data for the target process, unlike the earlier WPR-only trace.

`MsUntilDisplayed` is numeric in 455 rows and `NA` in 2,396. There are 454
numeric `MsBetweenDisplayChange` intervals; their sum is 19,800.719 ms,
consistent with the CSV's roughly 20-second coverage. These are the
display-change intervals, separate from the 2,851 CPU-side present-call
intervals. The CSV has no explicit `Dropped` column. The `NA` values identify
rows without confirmed display timing; they are **not** reported here as a
verified dropped-frame count. The game foreground/visibility and live match
state were not independently logged during this capture. A terminal covering
the game could affect Windows composition and explain long display gaps, but
the capture does not establish that cause.

| Metric | Count | Mean | Median | p95 | p99 | Maximum |
|---|---:|---:|---:|---:|---:|---:|
| Display-change interval (ms) | 454 | 43.614 | 16.684 | 183.586 | 533.354 | 1233.522 |
| CPU present-call interval (ms) | 2851 | 6.959 | 2.960 | 16.496 | 18.287 | 71.415 |
| GPU time per present (ms) | 2851 | 1.358 | 1.102 | 3.042 | 6.128 | 18.563 |
| GPU busy per present (ms) | 2851 | 0.802 | 0.794 | 1.145 | 1.392 | 2.449 |
| Present-to-display latency (ms) | 455 | 23.853 | 23.327 | 31.175 | 34.021 | 39.986 |

Percentiles use the nearest-rank method; the median is the conventional
midpoint median. `live-summary.json` contains machine-readable counts,
validation results, distributions, and limitations. The raw CSV, console log,
and SHA-256 checksums are preserved in the same run directory. The measured
display intervals are valid for **this one capture** but cannot be directly
compared with prior CPU-loop trials, which were different runs and did not
record foreground state. This capture alone does not complete the controlled
three-mode presentation comparison or establish an explicit dropped-frame
count. Phase 3B remains partial; Phase 4 has not started.

For a repeat, use the same executable/config and a new output directory.
PresentMon's `--delay 5` can give the operator time to return focus to the
game before `--timed 20` begins. Its `--v1_metrics` option exposes an explicit
`Dropped` field, while preserving display interval and mode fields. Record
the exact command, target PID/hash, foreground state, match duration, and
graphics settings for each trial. Collect at least three comparable runs for
each of capture-only, replay-shadow and probe-shadow before making a mode
comparison. Do not use the current single run to claim a performance effect.

### Phase 3B5 capture helper and permission check

`integration/capture_presentmon.ps1` is a separate, reversible Windows
PowerShell 5.1 helper. It verifies the exact game PID/path/hash and official
PresentMon 2.6.0 hash, uses an absolute CSV path in a new run directory,
redirects stdout and stderr separately, and validates the CSV header, rows,
target PID and at least one display-change interval. Its metadata records the
command options, tool/game hashes, timestamps, exit code, CSV size, row
counts and error. It never closes or controls Retrocycles. The existing
`integration/run_live_trial.ps1` was not changed.

The earlier reports of exit code 0 with no CSV are not evidence of a broken
binary or `--output_file` option: the same signed binary generated the valid
2,851-row PID 25436 CSV above at the requested path. PresentMon creates an
output CSV only after a matching present is processed, so an idle/wrong PID
can yield no file. The exact cause of the older Chrome PID 1512 attempt cannot
be established without its full process identity and event log. A piped
native stderr warning can also be promoted to a PowerShell 5.1 error; the
helper avoids a pipeline and stores both streams in files.

A fresh phase3b5 capture-only Local Game pilot was launched as PID 8872 with
the same executable hash and an isolated profile at
`artifacts/phase3b5-presentation-trials/p2`. It reached a live Local Game.
The helper's first attempt from a non-administrator session failed promptly:
PresentMon exited 6, and stderr reported `failed to start trace session:
access denied` plus the administrator/Performance Log Users requirement.
The helper wrote `status=failed`, `csv_bytes=0`, and the exact error to a new
metadata directory; it did not stop the game. This demonstrates that the
output location is writable but ETW permission is missing in this session.
The earlier PID 22992 pilot remains CPU-only, with its raw log preserved.
At the time of p2, no synchronized Phase 3B5 CPU/display measurement had
passed. An authorized administrator needed to run the helper where script execution was
permitted, or invoke the verified PresentMon console directly with
`--no_console_stats` and separate stdout/stderr redirection. Validate the
resulting target CSV before comparing timings. Phase 3B remains partial.

An authorized administrator then ran the same verified PresentMon binary with
`--process_id 1804 --delay 5 --timed 20 --terminate_after_timed
--no_console_stats --write_display_metadata --output_file <absolute path>`
and separate stdout/stderr redirection. Exit code 0 was reported, stdout
records start/stop, stderr was empty, and the requested CSV was created at
`artifacts/phase3b5-presentation-trials/p3/presentation/admin-20261203-084304/presents.csv`.
The CSV is 622,022 bytes (SHA-256
`9141ab9328a0f4bbdda1f8000afe6b33813c31e6d2d2b1e799549cfa26721a24`),
with 2,710 monotonically ordered rows for the exact Retrocycles PID 1804,
the required mode/display/GPU fields, and 36 numeric display-change
intervals over 19.072 seconds of CSV time. This **resolves the standalone
CSV-generation problem**: correct target PID, authorized ETW access, explicit
absolute output path, and non-piped stderr yield a real file. The helper's
CSV validator also accepted this file and rejected a missing file. Its
PowerShell 5.1 syntax parsed successfully. The helper's full capture path
has not itself been run successfully in an elevated session because script
execution is disabled there.

This p3 output is **not** a synchronized Local Game benchmark. No
`p3/var/arena-capture.txt` exists, so the game-loop measurement window and
match state were not verified for this capture. Only 36 of the 2,710 rows
have display-change timing; foreground state was not logged. The file has no
explicit `Dropped` column, and missing display timing is not labelled as
dropped frames. `validation.json` preserves these checks. The earlier p1
pilot remains CPU-only. The later p6 trial established the paired timestamp
overlap described below.

### Phase 3B5 p6 paired capture

On 4 December 2026 (India Standard Time), the isolated p6 profile ran a
capture-only Local Game on diagnostic PID 19840. The PID in `game-pid.txt`,
the metadata, and all 14,448 PresentMon rows agreed. The CSV application name
matched the diagnostic executable, whose SHA-256 matched the p6 preflight
and capture metadata
(`43E51964F531906DB2CA63E70EE96985EB15BEA9FB0F7C5C7C92D0125A8357E9`).
The elevated PowerShell session did not expose `pwsh.exe`, so the operator
invoked the verified PresentMon 2.6.0 console directly with `--process_id
19840 --timed 45 --terminate_after_timed --no_console_stats
--write_display_metadata --date_time` and an absolute output path. Exit code
was 0, stdout recorded the start and stop, and stderr contained no message.
The game was closed normally after the trace finished.

The original CSV `TimeInDateTime` values require a correction for this
PresentMon 2.6.0 real-time trace. The tool captures a UTC FILETIME alongside
its performance-counter anchor, converts that FILETIME to local time, and
adds the present's performance-counter delta before converting to local time
again. This path applies to non-system-time events such as these QPC events.
With the constant `+05:30` offset in the p6 capture metadata, subtract
`11:00` from the suffix-free CSV values to express them in UTC. This
places the first and last rows 0.197 s after the recorded trace start and
0.239 s before the recorded trace end, respectively. Applying zero or one
offset leaves the CSV timestamps hours outside the trace. The recorded CPU
UTC span differs from its monotonic duration by 0.207 ms. See
[PresentMon 2.6.0 trace clock setup](https://github.com/GameTechDev/PresentMon/blob/v2.6.0/PresentData/PresentMonTraceSession.cpp#L575-L581)
and [timestamp conversion](https://github.com/GameTechDev/PresentMon/blob/v2.6.0/PresentData/PresentMonTraceSession.cpp#L672-L683).

| Measurement | p6 result |
| --- | --- |
| PresentMon first to last row (UTC, 3 December) | 18:43:52.3720233 to 18:44:37.3277165 |
| CPU benchmark start to end (UTC, 3 December) | 18:44:01.314418 to 18:44:21.315325 |
| CPU interval covered | 20.000907 s (100%) |
| Present calls inside the CPU interval | 6,616 of 14,448 |
| Display timestamps and complete display intervals inside the CPU interval | 1,189 and 1,188 |
| Display interval mean / median / p95 / p99 / maximum | 16.807 / 16.668 / 16.820 / 17.115 / 66.742 ms |
| Presentation mode for in-window calls | Composed: Copy with GPU GDI |
| CPU capture | 235 accepted, 0 rejected, 2 generations, benchmark error 0 |

To reproduce the count, parse the CPU markers as Unix epoch microseconds,
convert CSV call times to UTC as above, and count target rows between the
inclusive CPU endpoints. For display timing, add each numeric
`MsUntilDisplayed` value to its corrected call timestamp. Include a positive
`MsBetweenDisplayChange` sample only when both endpoints of that interval
fall inside the CPU window. Percentiles use nearest rank.

The p6 paired capture and timestamp overlap are verified. This single
capture-only run supplies display timing under one configuration. The CSV
lacks an explicit dropped-frame field, and the instrumented CPU aggregates
can include samples collected before the first valid step. The run does
not establish dropped-frame counts or a display-performance comparison
across capture-only, replay-shadow, and probe-shadow.

The CPU log is under
`artifacts/phase3b5-presentation-trials/p6/var/arena-capture.txt`.
The CSV, metadata, stdout, and stderr are under
`artifacts/phase3b5-presentation-trials/p6/presentation/presentmon-direct-pid19840-20261204-001352-158/`.
CSV SHA-256 is
`DBF04424F10018F1D241BF780179F4DA0FCDF73527D99358CBC907204BC89172`.

### Three-mode paired display campaign

**Prepared.** Nine new profiles under `artifacts/phase3b-display-trials/`
use the p6 wall-clock executable, the earlier controlled `572CB627…`
configuration, and the canonical replay. Executable, configuration, replay,
PresentMon, and runtime resources are checked before each stage. The order
rotates modes between rounds: `a1 b1 c1 b2 c2 a2 c3 a3 b3`, with
`a` capture-only, `b` replay-shadow, and `c` probe-shadow. Record output is
disabled for every trial, while the replay and probe modes still run the
shadow planner. p1–p6 remain separate from this campaign.

For each trial, open normal and administrator PowerShell windows. Set the
project location and Python path in both windows:

```powershell
Set-Location 'C:\projects\retrocycles-rust-engine'
$benchPython = "$env:LOCALAPPDATA\Programs\Python\Python311\python.exe"
```

For a fresh trial, prepare an unused ID in either window:

```powershell
& $benchPython -B .\integration\phase3b_display.py prepare b13
```

In the administrator window, arm the capture first:

```powershell
& $benchPython -B .\integration\phase3b_display.py arm b13
```

Wait for `ARMED`. In the normal window, launch the game:

```powershell
& $benchPython -B .\integration\phase3b_display.py launch b13
```

Leave the game at its main menu until the administrator window prints
`READY`. Then manually enter **Play Game → Local Game** promptly and keep the
game focused at 640×480. Wait for PresentMon to finish before closing the
game normally. Each launch and capture is single use; prepare a new ID for a
rejected attempt. The elevated helper waits up to 120 seconds for launch.

After closing the game, run the read-only analysis of the raw trials:

```powershell
& $benchPython -B .\integration\phase3b_display.py analyze
```

It writes new `valid.csv`, `rejected.csv`, `comparison.csv`, and `status.json`
files to a uniquely named report directory. It requires a complete 20 ± 0.2 s
CPU window with full PresentMon overlap, checks process creation time in
addition to PID and executable identity, and checks foreground PID and
640×480 client size sampled at roughly 5 Hz. The output includes
per-trial median, p95, and p99 and the range and sample standard deviation
of those summaries across trials. CPU loop and SDL swap aggregates retain
the existing instrumentation boundaries and are reported separately.

The pinned PresentMon 2.6.0 `--v1_metrics --date_time` format was verified offline.
Its legacy `TimeInSeconds` column contains an absolute date string, which
uses the p6 correction above. The analyzer checks both trace boundaries after
correction. `Dropped=0` is tool-reported displayed, `1` is tool-reported
dropped/non-presented, and an empty or `NA` state is unknown. A missing or zero
display interval never changes a present's status. The legacy flag does not
identify why a present failed to display. Use intervals with both display
endpoints inside the CPU window for the display distribution. Live matches
can still differ by movement and round progression. Replay-shadow uses
the same recorded planner inputs every time and probe-shadow uses live
observations.

#### Rejected attempts

| Trial | Reason |
| --- | --- |
| a1 | Game launched, but no completed PresentMon capture was recorded. |
| a4 | The game lost foreground during the CPU window. Of 100 in-window samples, 22 belonged to the administrator PowerShell PID, between 15.379 and 19.588 seconds after CPU start. |

The a4 CPU and PresentMon records passed identity and timestamp comparison
for PID 7468. The capture covers the full 20.001453-second CPU window. Its
6,705 in-window calls contain 1,121 tool-reported displayed, 5,584
tool-reported dropped/non-presented, and zero unknown. Those counts describe
the interrupted capture and are excluded from the mode comparison. The raw
files are preserved.

#### Accepted attempts

Trial a5 (capture-only, PID 22028) passed executable and CSV hash checks,
foreground validation, and full coverage of the 20.003118 s CPU window.
Of 7,194 presents in that window, PresentMon reported 1,200 displayed,
5,994 dropped/non-presented, and zero unknown. The 1,198 complete display
intervals had median 16.6674 ms, p95 16.7317 ms, and p99 16.7733 ms.
This brings the campaign to one accepted capture-only trial and zero in
either shadow mode.

Trial b1 (replay-shadow, PID 23128) passed. It processed 229 canonical
planner decisions with checksum `fa1cec27bebf19f5`, zero queue drops, and
zero adapter failures. Its 7,193 in-window presents contained 1,200
displayed, 5,993 dropped/non-presented, and zero unknown. Complete display
intervals had median 16.6672 ms, p95 16.7532 ms, and p99 16.8586 ms.

Trial c1 (probe-shadow, PID 24976) passed. It accepted 235 observations,
recorded 125 probe batches, and reported zero queue drops, adapter failures,
or benchmark errors. Its 7,192 in-window presents contained 1,200 displayed,
5,992 dropped/non-presented, and zero unknown. Complete display intervals had
median 16.6667 ms, p95 16.7584 ms, and p99 16.8441 ms. Probe duration was
55.44 µs mean, 45.2 µs p95, and 58.6 µs p99, with a 4.14 ms maximum.

The campaign now has one accepted trial per mode. Six more paired captures
remain before the three-trial-per-mode gate can be evaluated. Phase 3B
remains partially complete.

Trial a2 (capture-only, PID 10760) passed. Its 7,194 in-window presents
contained 1,201 displayed, 5,993 dropped/non-presented, and zero unknown.
The 1,198 complete display intervals had median 16.6674 ms, p95 16.7412 ms,
and p99 16.8058 ms. Capture-only now has two accepted trials.

Trial a3 (capture-only, PID 6164) passed. Its 7,194 in-window presents
contained 1,200 displayed, 5,994 dropped/non-presented, and zero unknown.
The 1,198 complete display intervals had median 16.6672 ms, p95 16.7355 ms,
and p99 16.8123 ms. Capture-only now meets the three-trial requirement.

Trial b2 was rejected. The game remained outside a running match. Its CPU
log had only one accepted observation, one replay decision, and an 80.4836 s
window instead of 20 s. The capture and foreground records are preserved and
excluded from the replay-shadow comparison.

Trial b4 (replay-shadow, PID 23420) passed. It processed 229 canonical
planner decisions with checksum `fa1cec27bebf19f5`, zero queue drops, and
zero adapter failures. Its 7,192 in-window presents contained 1,201
displayed, 5,991 dropped/non-presented, and zero unknown. Complete display
intervals had median 16.6670 ms, p95 16.7342 ms, and p99 16.8526 ms.
Replay-shadow now has two accepted trials.

Trial b3 was rejected because the match did not produce the complete
canonical replay workload. It recorded one generation and 144 decisions with
checksum `b2d16adaed1661dc`, rather than 229 decisions with the required
checksum `fa1cec27bebf19f5`. Its raw CPU, PresentMon, and foreground files are
preserved. Replacement trial b5 was prepared.

Trial b5 was also rejected. It reached two generations but recorded only 203
canonical decisions and checksum `7bf7934f8ab3635b`. Its CPU window was
23.0238 s, outside the trial gate. The raw files are preserved. Replacement
trial b6 was prepared.

Trial b6 was rejected because the live match produced one generation and 173
replay decisions with checksum `955cd0803451af58`. Its raw files are
preserved. Replay-shadow remains at two accepted trials after three
replacement attempts, so the required workload must be reproduced in a later
trial before the mode can be closed.

Trial c2 was rejected because the game stayed outside a running match. It
recorded one observation, one probe, and a 49.2713 s CPU window. Its raw
capture is preserved. Replacement trial c4 was prepared.

Trial c4 (probe-shadow, PID 23428) passed. The 20.0011 s CPU/PresentMon
overlap contained 234 accepted observations across two generations and 124
native probes. Its 7,189 in-window presents contained 1,201 displayed, 5,988
dropped/non-presented, and zero unknown. The 1,198 complete display intervals
had median 16.6672 ms, p95 16.7549 ms, and p99 16.8756 ms. Probe-shadow now
has two accepted trials. Capture-only has three and replay-shadow has two;
the nine-trial gate remains open.

Trial c3 was rejected because foreground samples do not bracket its CPU
benchmark interval. The CPU window began at UTC 1796390927069185 µs, while
the first foreground sample was UTC 1796390933640010 µs, about 6.57 s later.
It logged 163 accepted observations and 104 probes over a 20.0003 s window,
but the complete interval cannot be verified as a focused game trial. The
raw CPU, PresentMon, and foreground records are preserved. Probe-shadow
remains at two accepted trials.

Trial c5 was rejected because its game process exited before an administrator
PresentMon capture could start. No completed capture metadata exists. Its
launch record is preserved.

Trial c6 (probe-shadow, PID 7228) passed. The CPU and PresentMon windows
overlapped for 20.0018 s, with 235 accepted observations across two
generations and 125 probes. Of 7,183 in-window presents, 1,201 were displayed,
5,982 were dropped/non-presented, and none were unknown. Display intervals
had median 16.6662 ms, p95 16.7778 ms, and p99 16.9653 ms. Probe-shadow now
meets its three-trial requirement. Replay-shadow still needs one accepted
trial; the nine-trial gate remains open.

Trial b7 was rejected because the live match produced one generation and 130
replay decisions with checksum `baf5b31ffe4c50fa`, instead of the required
229 decisions and checksum `fa1cec27bebf19f5`. Its 20.0006 s CPU window
and raw PresentMon files are preserved, but it is excluded from the matched
replay-shadow comparison. Replacement trial b8 was prepared. Replay-shadow
remains at two accepted trials, so the nine-trial gate remains open.

Trial b8 was rejected because its 20.002 s CPU window processed 187 replay
decisions across one generation, with checksum `ad121b0ba79c6b1e`, rather
than the complete 229-decision canonical sequence. Its raw CPU, PresentMon,
and foreground files are preserved. Replay-shadow remains at two accepted
trials.

Trial b9 was rejected because its 20.0023 s CPU window processed 126 replay
decisions across one generation, with checksum `b5ec5055aaca8170`, rather
than the complete 229-decision canonical sequence. Its raw CPU, PresentMon,
and foreground files are preserved. The two accepted replay-shadow trials
both covered two generations and 229 decisions; this trial does not reproduce
their workload. Replay-shadow remains at two accepted trials.

Trial b10 was rejected because its 20.0001 s CPU window processed 178 replay
decisions across one generation, with checksum `ded7b5562074e092`. Its raw
files are preserved. Source inspection confirms replay jobs are submitted
once per live observation, so the number reached in a fixed 20-second window
depends on native match progression. The requirement for the complete 229-job
sequence is retained; replay-shadow remains at two accepted trials.

Trial b11 was rejected because its 20.0000 s CPU window processed 180 replay
decisions across one generation, with checksum `28a3222ed8791878`. Raw CPU,
PresentMon, and foreground files are preserved. This is another incomplete
native match progression, not evidence of a planner error. Replay-shadow
remains at two accepted trials.

Trial b12 was rejected because its 20.0023 s CPU window processed 184 replay
decisions across one generation, with checksum `c6c1a9742486cb27`, rather
than the full canonical 229-decision sequence. Its raw files are preserved.
The repeated one-generation trials show that submitting one replay job per
live observation does not reliably exhaust the canonical input in 20 seconds.
The campaign has three accepted capture-only trials, two accepted replay-
shadow trials, and three accepted probe-shadow trials. The nine-trial gate
remains open. Further identical manual retries are not a controlled way to
guarantee the missing replay-shadow workload; benchmark pacing needs review
before interpreting a three-mode comparison as complete.

### Prelaunch capture helper

The updated `integration/phase3b_display.py` supports an elevated `arm`
stage. Run `prepare b13` once for a fresh trial. In administrator PowerShell,
start `arm b13` and leave it waiting. In normal PowerShell, run `launch b13`.
The arm stage accepts only a launch record and game process created after it
started, checks the current PID identity, executable path, and pinned SHA-256,
then starts PresentMon and foreground sampling. Wait for `READY` while the
game remains at its menu. Manually select Play Game → Local Game and keep the
game focused until PresentMon finishes. Close the game normally afterward.
The 20-second CPU window and 229-decision checksum gate are unchanged.

`analyze` now writes `diagnostics.csv` alongside its existing report files.
It reports replay workload, PresentMon overlap, foreground coverage, and
overall capture validity separately. Rejected trial reasons include every
independently detected failure. The earlier b12 raw files independently fail
the 229-decision, full trace coverage, and foreground coverage checks. The
prelaunch helper and diagnostics have unit tests. The first prelaunch attempt
is described below.

The first prelaunch attempt, b13, exposed a readiness race. Monitoring began
before its first round, but the helper waited for PresentMon to write a CSV
row while checking for `NEW_ROUND`. The round began during that wait and the
helper reported an error. The menu check now happens before PresentMon starts;
`READY` follows after its process remains running through a short startup
interval and foreground sampling has written two samples. The helper verifies
the CSV and its timestamps after capture. The b13
raw files and failure metadata are preserved. Its replay log contains 216
decisions, so it cannot satisfy the 229-decision gate.
Trial b14 (replay-shadow, PID 20340) passed. The 20.0029 s CPU interval was
fully inside the PresentMon trace, with 99 in-window foreground samples. It
processed all 229 canonical replay decisions with checksum
`fa1cec27bebf19f5`, zero queue drops, and zero adapter failures. The CPU
capture accepted 235 observations across two generations. All executable,
tool, configuration, replay, PID, process-start, and CSV hash checks passed.
Of 7,188 presents in the CPU interval, PresentMon marked 1,200 displayed,
5,988 dropped/non-presented, and zero unknown. The 1,198 complete display
intervals had median 16.66685 ms, p95 16.7976 ms, and p99 16.9969 ms.
The exact raw files are under `artifacts/phase3b-display-trials/b14/`.

The validated campaign summary is in
`artifacts/phase3b-display-trials/reports/20261204-195320-5f7edaed/`.
Its `status.json` records three accepted trials per mode, 16 rejected
attempts preserved, and `trial_count_gate_passed=true`.

| Mode | Accepted trials | Median CPU loop (ms) | Median displayed interval (ms) | Display p95 (ms) | Display p99 (ms) | Display p99 range across trials (ms) |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| Capture-only | a2, a3, a5 | 2.9806 | 16.6674 | 16.7355 | 16.8058 | 16.7733–16.8123 |
| Replay-shadow | b1, b4, b14 | 2.9807 | 16.66695 | 16.7532 | 16.8586 | 16.8526–16.9969 |
| Probe-shadow | c1, c4, c6 | 2.9851 | 16.6667 | 16.7584 | 16.8756 | 16.8441–16.9653 |

Each number in the summary table is the median of the three trial-level
summaries. The differences in displayed intervals are small relative to the
trial-to-trial variation in p95 and p99. This campaign does not establish a
performance speedup or a statistically meaningful presentation penalty.
The observed native matches varied in duration and round progression. SDL
swap-call timing remains distinct from PresentMon display timing. The
tool-reported `Dropped` counts are not inferred from interval gaps.

## Offline recording allocation and CPU-cycle experiment

The canonical 229-input replay was run through the release shadow worker
with recording on and off. The standalone Windows tool
`integration/bridge/src/bin/recording_cost.rs` wraps the Rust system
allocator and uses `GetProcessTimes` and `QueryThreadCycleTime`. It waits
for each decision before submitting the next, preventing queue drops. The
calling thread's cycle counter brackets `arena_shadow_finish` after worker
processing, separating output writing from planner execution. Every output
was checked for the 229-decision checksum, CSV row count, and replay file.

The primary completed dataset is the **Win32** run at
`artifacts/phase3b-recording-direct/win32-controlled-20261204/`. It contains five
alternating on/off pairs of 20 sessions per condition, raw output files,
per-batch metrics, paired deltas, binary and replay hashes. Matched on/off
output paths have the same length. The input replay
SHA-256 was `47AC91E8AFA228F0E853FC2EF102D6EAF9C983291566CDCA68E6A168294C2AF7`;
the benchmark executable SHA-256 was
`6EBE8C55071F1ECA0FA82D7BBED69F76BE11F4BB735E86DC268899D3597EE593`.
All sessions completed the canonical 229 decisions
with checksum `fa1cec27bebf19f5`.

| Recording on minus off, per 229-decision session | Median of five pairs | Pair range |
| --- | ---: | ---: |
| Rust allocation calls | 234 | 234–234 |
| Requested Rust allocation bytes | 2,337,614 | 2,337,614–2,337,614 |
| Peak live Rust allocation bytes | 2,319,417 | 2,319,417–2,319,417 |
| Calling-thread cycles during `arena_shadow_finish` | 2,261,426 | 1,246,128–2,588,390 |
| Shadow-worker cycles through 229 decisions | 201,788 | −850,304–889,239 |
| Whole-process CPU time (µs) | 0 | −7,813–4,688 |
| Whole-session wall time (µs) | −12,872 | −29,237–30,605 |

The extra Rust allocations were repeatable in these offline runs. The Win32
row-vector capacity accounts for 2,326,528 requested bytes; file buffers
and formatting contribute to the remainder. Requested and live Rust bytes
are allocator counters, not Windows committed memory. The positive cycle
difference measures calling-thread work during finalization, including
CSV/replay serialization and common shutdown. A read-only query of the
worker thread's CPU cycles includes the same planner work in both modes.
Its on/off difference changed sign across pairs, so worker-side recording
CPU cost was not resolved. Cycle counts are not time durations and should
not be converted using an assumed CPU frequency. Whole-process CPU and wall
differences also changed sign across pairs. These data do not support a
reliable estimate of full recording CPU time.

The Win32 `fixed_bytes` field matches the existing integrated game's
2,327,456-byte recording-on figure, including the 928-byte common buffer.
The standalone tool uses the Win32 MSVC target, while the integrated game
links a Win32 GNU Rust library. Matching row size supports comparison of
the fixed buffer; allocator and file-I/O calls can differ between builds.
An x64 cross-check is preserved in `controlled-20261204/`, but its larger
row layout makes its allocation count less representative of the Win32 game.
Earlier offline pilots are preserved under `artifacts/phase3b-recording-direct/`.
One rapid-polling pilot failed the canonical checksum and was rejected. The
validated run used brief worker-progress sleeps. The offline experiment did
not measure live game-loop or display presentation overhead.

Reproduce without launching the game:

```powershell
rustup target add i686-pc-windows-msvc
cargo build --release --target i686-pc-windows-msvc --offline --locked -p retrocycles-arena-bridge --bin recording_cost
python -B integration/measure_recording_cost.py artifacts/phase3b-recording-direct/unique-run --pairs 5 --repeats 20 --executable target/i686-pc-windows-msvc/release/recording_cost.exe
```

The build uses the installed Visual Studio Win32 toolchain. Use a new output
directory for every run. The runner alternates pair order,
preserves each raw log, validates full replay checksums, and writes
`metadata.json`, `metrics.csv`, and `paired-deltas.csv`.

Verification for this offline addition passed debug and release Rust workspace
tests, 21 Win32 release bridge tests, strict workspace Clippy, and the two
recording-runner unit tests. The Win32 release tool built and completed all
five primary pairs. No live game or administrator capture was started for
this experiment.

### Opt-in worker-stage investigation (4 December 2026)

The bridge now has a compile-time `recording-cpu-profile` feature, disabled in
the normal game build. It adds read-only per-job elapsed-time counters around
the normal planner call, digest/progress bookkeeping, and optional row storage.
The benchmark waits for a separate diagnostic completion count, so the final
row push has completed before the counters are read. It leaves the ordinary
processed counter and worker scheduling unchanged. The profile does not time
queue blocking or final CSV/replay serialization; the prior `finish_cycles`
measurement covers finalization separately.

The new raw dataset is
`artifacts/phase3b-recording-direct/worker-profile-20261204/`. The same
canonical 229-input replay was used for five alternating on/off pairs of 20
sessions per condition (100 sessions each). Every session had 229 processed
decisions, no drops, and the canonical decision checksum. Paired on-minus-off
differences below are **elapsed nanoseconds per session**, not CPU nanoseconds:

| Worker stage | Median paired difference | Range across five pairs |
| --- | ---: | ---: |
| Planner call | −21,275 ns | −73,640 to +59,035 ns |
| Optional row-storage branch | +131,725 ns | +108,995 to +154,420 ns |
| Digest/progress bookkeeping | −2,820 ns | −4,450 to +1,525 ns |

The row-storage timer spans the branch in both modes; the positive difference
is consistent across the five pairs and corresponds to approximately 0.58 µs
per decision. This is a diagnostic *wall-clock* attribution of the worker's
in-memory recording branch. Per-job timer calls and atomic counters perturb
both modes. Thread preemption can inflate individual samples. The planner and
bookkeeping differences change sign, so no change in those stages is resolved.
The profiled run's whole-worker cycle difference was positive but ranged from
10,946 to 498,473 cycles per session; process CPU difference ranged from
−1,562.5 to +3,906.25 µs. Those aggregates include queueing, thread startup,
and scheduler effects. They cannot isolate recording CPU from queue and
synchronization CPU reliably. The prior uninstrumented whole-worker result
also changed sign. Finalization still has separate positive caller-thread
cycles, but cycles are not a calibrated elapsed time.

**Conclusion:** recording allocations are directly measured, and worker row
storage has a repeatable diagnostic elapsed-time cost. A reliable *CPU-time*
split among recording, planning, and queue/synchronization is unavailable
under these short 229-decision sessions without instrumentation intrusive
enough to change scheduling. Phase 3B is closed with this explicit
limitation; a CPU attribution claim remains out of performance
comparisons. No manual benchmark or game launch was performed for this
investigation.

Validation: the feature-enabled debug workspace suite passed (42, 6, 7, 6,
and 22 tests by package/test target); the normal release workspace suite
passed (42, 6, 7, 6, and 21 tests); Win32 release bridge tests passed (22);
strict feature-enabled bridge Clippy passed. The standalone Win32 benchmark
binary built in release mode. The paired runner preserves its complete raw
logs and metrics under the dataset path above. The separate normal game
executable and earlier benchmark artifacts were not modified.
