# Live capture status

The pinned original game owns simulation and controls. The Rust library has
geometry, collision, routing, and a separate experimental v1 arena index. This
checkout's new v2 diagnostic bridge runs alongside the two geometry exports.
The installed autoplay build comes from a separate checkout.

In the initial draft, the C++ capture used unavailable grid methods and synthetic
round counters, defined the validation symbol twice, and did not reach Rust.
The Rust implementations attempted to return pointers backed by dropped vectors.
The v2 path borrows bounded C++ buffers synchronously and returns a pointer-free
summary. The experimental v1 index is separate and has no live consumer.

## Run the capture check

The loose `artifacts/live-capture/Retrocycles-phase3b5.exe` needs original
runtime data beside the executable for direct launch. Run
`./integration/stage_live_capture_runtime.ps1` once, then
`./integration/stage_live_capture_runtime.ps1 -VerifyOnly` to check every
staged file against `upstream/runtime`. The Win32 data-path initializer checks
the executable directory for `language/english_base.txt`; without it,
`languages.txt` is not loaded and British English cannot register. The script
does not replace the executable, DLLs, user configuration, or installed game.

Build using the native Windows build guide. Launch the test executable with
`RETROCYCLES_ARENA_DIAGNOSTICS=1` and an isolated `--userdatadir`. Enter
**Play Game → Local Game**, let cycles move and leave trails, then select
**Leave Grid**. The game writes `var/arena-capture.txt` once after leaving.
Use a fresh profile to distinguish the new report from prior matches.

The hook runs after original game-object stepping in `s_Timestep`. Sampling
uses a 50 ms simulation-time gate and fixed buffers of 4,096 wall spans and
64 player records. Round generations advance at native round initialization
and step IDs are counters from the post-step hook. An over-capacity snapshot is
rejected instead of silently truncated. The bridge checks matching generation
and step, array bounds and alignment, finite geometry, player identity, and
live-player timestamps. It rejects live player ages over 250 ms.

Bounds are the measured axis-aligned extent of native rim segments. Trail
records are raw spans incl. live trails and carry native player/team IDs when
available. They do not encode holes, expiry, or collision side effects. The
player records have native pose, speed, alive status, legal turns and timestamps.
They do not contain a collision/death event stream. Native ladder logs can
identify outcomes separately. The diagnostic bridge does not send controls.

The report measures capture and Rust validation latency separately and
includes wall-clock sampling frequency and maximum age of accepted live
players. These metrics are not inference latency, frame-time impact, or win
rate. The next work is to feed a validated view into the existing bounded
autoplay planner in shadow mode, using native collision probes for hazards
that raw trail spans cannot represent.

## Verified Win32 run

The local standalone match accepted 381 snapshots across two round
generations with zero rejects. Rust observed up to two players and five
owned trail spans. The reported bounds were `(0, 0)` to
`(176.777, 176.777)`. Over 27.51 wall-clock seconds, including game-phase
pauses, the run averaged 13.81 captures per second. Mean C++ capture was
7.78 µs and mean Rust validation was 1.41 µs. The maximum live-player age
was zero at the precision of the native simulation clock in this run.

Checks run from this checkout included `cargo test --workspace --locked`,
the release equivalent, strict bridge Clippy, patch application checks
against the pinned source, a Win32 Rust static-library build, and a
native MinGW/Ninja link. The playable diagnostic build was tested with the
verified preview's runtime files and a separate profile.

## Phase 2 shadow planner

Set both `RETROCYCLES_ARENA_DIAGNOSTICS=1` and
`RETROCYCLES_ARENA_SHADOW=1` for a standalone test. Keep only the first
flag for a capture-only baseline. Use the same game build, profile settings,
map and input conditions for both runs. Leave the grid to finish the logs.

After v2 validation, C++ samples the existing autoplay planner's native
clearance probes. A Rust adapter copies the local cycle and up to eight
nearest living opponents into an owned request. The game thread uses a
one-slot nonblocking queue. The worker rejects old generations and requests
older than 100 ms, and suppresses results that exceed 2 ms. This last check
discards late results; it does not interrupt the bounded planner mid-call.
Joining the worker and CSV writing happen after the match. Raw trail spans
are not used as solid collision geometry.

`arena-shadow.csv` records legal masks, native clearances, proposed turns,
heuristic score margins (not probabilities), status, age, and timing.
Future shadow runs also write `arena-shadow.csv.replay`, containing the exact
bounded planner observation and lookahead for each processed snapshot. Run
`cargo run --release -p retrocycles-arena-bridge --bin shadow_replay --
<profile>/var/arena-shadow.csv.replay` twice; matching record counts and
checksums verify repeated decisions. The old CSV cannot be exactly replayed:
it lacks headings, continuation probes, and opponent states. The replay file
uses the current little-endian, fixed-width planner ABI and must not be used
with a different bridge version. It is written only after leaving the grid.

The native `gSensor` probes are snapshots of immediate ray clearance, not
proof of a safe future turn. Native `gCycleMovement::EdgeIsDangerous` consults
`gPlayerWall::IsDangerous(alpha,time)` for holes and wall expiry; neither is
represented by raw trail spans. The analyser therefore reports unknown
future collision outcomes rather than inferring deaths from probe distance.
Actual presented-frame intervals require a presentation tracer (for example
PresentMon on the SDL OpenGL swap path); `game_loop_mean_us` is CPU-side only.
`python integration/analyze_shadow.py <shadow-var> <baseline-var>` summarizes
results and game-loop intervals. Game-loop intervals are a CPU-side proxy,
not presented-frame timings. The buffer estimate excludes OS thread and
allocator overhead. Neither the worker nor adapter returns any action to
the game.

## Phase 3A live replay

An isolated Win32 standalone match used the newly linked diagnostic executable
with capture and shadow enabled and no autonomous controls. It accepted 432
ABI v2 snapshots, rejected zero, and recorded 229 planner inputs and decisions
over 70.37 seconds of session time. The replay file contains a versioned
header, declared record count, exact planner inputs, status, turn, and score
margin. Its 102,604 bytes equal the 12-byte header plus 229 fixed 448-byte
records. Five release-mode CLI runs all returned
`records=229 decision_checksum=c95d4a0d564e7ec5`. File SHA-256:
`47AC91E8AFA228F0E853FC2EF102D6EAF9C983291566CDCA68E6A168294C2AF7`.
Live-file mutations for truncation, duplicate data, invalid count, unknown
version, and corrupt input all returned failure. The match had zero queue
drops and adapter failures. Fixed buffering reserved 2,294,672 bytes; native
clearance probes averaged 173.14 µs per sample. File writing happens after
leaving the grid. Its elapsed write cost and incremental frame impact were
not isolated in this run.

## Phase 3B measurement boundary

`shadow_bench <phase3a replay> 100` repeats the same 229 recorded planner
inputs without file I/O in the timed region. Its baseline touches those inputs
without planning; the second pass runs the planner. This is a CPU-only replay
benchmark, not a game-loop or rendering comparison. Native probes cannot be
recreated from the replay file, because they inspect the current C++ grid.
Passing placeholder clearances to a live planner would give invalid game-state
information, so a live no-probe mode is not represented as a valid planning
mode.

The integrated client accepts `RETROCYCLES_ARENA_BENCH_MODE=capture-only`,
`replay-shadow`, or `probe-shadow` with diagnostics enabled. Replay shadow
requires `RETROCYCLES_ARENA_REPLAY_FILE` pointing to the verified Phase 3A
file. It sends successive recorded inputs to the bounded worker and performs
no native `gSensor` casts. Those decisions describe the recorded match, not
the current match. Probe shadow uses current native state and retains the
existing `RETROCYCLES_ARENA_SHADOW=1` behavior. All three paths leave game
controls untouched. The capture summary includes `benchmark_mode` (0, 1, 2)
and `benchmark_error`; a nonzero error invalidates the trial.

The diagnostic C++ bridge now records fixed-buffer per-probe, swap-invocation
interval, and swap-call duration summaries after leaving the grid. The SDL 1
OpenGL path uses `SDL_GL_SwapBuffers`. These are CPU timestamps around the
call, not actual monitor presentation timestamps. Native probe access stays
on the game thread because `gSensor` reads game-owned grid and wall objects;
thread safety and lifetime guarantees have not been established.
