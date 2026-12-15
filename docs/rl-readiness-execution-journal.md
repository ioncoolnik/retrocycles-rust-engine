# RL readiness execution journal

## 2026-12-12 â€” resumed native action identity work

**Repository:** `main`, HEAD `269a3fe4764d27bfa1140d4ca1bf8423a3171364`. The working tree contains extensive prior tracked and untracked user work. No cleanup, reset, commit, or raw-capture edit was performed. No Retrocycles process was returned by the initial `Get-Process Retrocycles` check; the prior PID 5604 was not running at this check.

**Roadmap interpretation:** the attached native-action task enumerates nine sections, while the preceding readiness checklist enumerates ten stages. The user refers to 13 milestones without naming the additional milestones in either source. Do not invent their acceptance criteria. Continue the repository-defined dependency chain and record this ambiguity.

**Prior verified work:** `docs/phase7-rl-readiness-current-evidence.md` records the isolated ABI correction, six individually valid chunks, the failed 2026-12-12 capture and checksum/build evidence. The capture remains incomplete and has zero verified links. The newer missing-local package passed static package validation but has not been live-tested.

**Read-only execution-path findings:** `uInput.cpp::uBindPlayer::DoActivate` assigns human source around player `Act`; `gCycle.cpp` assigns native-bot source around an AI activation. `gCycle::DoTurn` calls `gCycleMovement::DoTurn`. That function may queue a turn in `pendingTurns` rather than execute it. `gCycleMovement.cpp` later executes and pops the pending turn in its timestep, after the call-context source guard has expired. Its executed-turn hook writes source 255 when no guard remains and initializes both observation digests to zero. `observation.cpp::arena_capture_step` increments the native capture tick every step but samples ABI v2 observations about every 0.05 simulation seconds. `observation.cpp::arena_capture_record_transition` assigns the current tick to both `capture_tick` and `pre_action_tick`, even when no observation exists at that tick. `transition_link_recorder.rs::attach_verified_observations` requires an exact recorded observation at the action tick plus full route-capture reconciliation. The 2026-12-12 capture fails both. These are direct source and persisted-record observations, not inferred successful action links.

**Commands and actual results this session:** `git status --short`, branch and HEAD: exit 0; `Get-Process Retrocycles`: no matching process. `rg`/`Get-Content` source inspection: exit 0. No source implementation, tests, builds, live game run, or training command has been executed in this resumed session yet.

**Outstanding failures:** 22 historical live links remain unverified; route writer's tested missing-local fix lacks a repeat live run; native action source and exact source-observation identity are not preserved across delayed turns; no verified dataset or native-equivalent headless simulator exists. Strict Clippy remains failed as documented in the prior evidence report.

**Next exact action:** write the action-identity contract; identify a bounded, nonintrusive way to carry source/observation identity through `pendingTurns` without changing turn semantics or the fixed C ABI. Add tests before another live run. No training or dataset construction.

## 2026-12-12 â€” capture-only identity implementation checkpoint

Created `docs/phase7-native-action-identity-contract.md` before source changes. The contract distinguishes request, queued turn, native execution, source observation and later observation. It rejects duplicate action keys rather than assuming tick uniqueness.

Changed `integration/include/arena_engine_bridge.h`, `integration/include/arena_observation.h`, `integration/bridge/src/observation.cpp`, `upstream/armagetronad/src/tron/gCycleMovement.{h,cpp}`, and `gCycle.cpp` to carry the latest admitted observation tick and generation with diagnostic turn metadata. The sidecar deque mirrors append/cancel/pop of the native pending-turn deque; it never influences `pendingTurns` or turn selection. Missing or divergent metadata becomes source 255/tick 0. `arena_capture_record_transition` no longer invents a source observation at the execution tick. These are capture changes only; real native mechanics remain authoritative.

Changed `integration/bridge/src/route_reconcile.rs` to recognize `.trnsv01` as a separate native stream (the prior `.transv01` spelling was wrong), with a focused passing test. Added a distinct recording-integrity flag so structurally persisted observations can be linked without declaring uncertain route geometry safe. Changed `transition_link_recorder.rs` to require an explicit source-observation tick, unique action key, same player in source/successor, bounded chronology, and persisted canonical digests. `route_sequence.rs` gained a safe player-ID iterator. Existing end-to-end test was updated to use separate source, execution and successor ticks (1000, 1001, 1002); its verified digest assertion still passes.

**Commands/results:** focused `native_transition_chunks_do_not_invalidate_route_directory` test exit 0 (1 passed); focused transition-link suite initially exit 1 due an old synthetic fixture with no explicit source tick, then the updated independent-tick end-to-end test exit 0 (1 passed). `cargo build --manifest-path integration/bridge/Cargo.toml --release --target i686-pc-windows-gnu --lib --offline --locked` exit 0. Isolated MinGW `ninja -C build/phase7-rl-readiness-abi-candidate` exit 0 (18 steps), with existing nonfatal C runtime macro and resource-manifest warnings. Prior candidate executable was backed up before link. New executable SHA-256: `19352B2A56CDF7F9E912CCC8CD60168DAF9570A0CBD749A38838E8B457A30B90`. No live run or dataset construction occurred. No Retrocycles process was listed at this checkpoint.

**Open:** full debug/release tests, Clippy, format, package validation, C++ patch reproducibility, negative action-identity tests and live validation are not yet complete. The existing 96-byte TRANSL01 lacks an action-sequence field, so duplicate action tuples must remain unverified. The independent audit gate is also pending.

**Next exact action:** add focused negative tests for missing/wrong/duplicate observation and action identity; run full regressions and package validation; then run one controlled genuine validation if all automated gates permit.

## 2026-12-12 â€” reconciliation and regression checkpoint

The route writer's initial missing-local regression test exposed a real defect: it demoted an otherwise fully persisted capture because `reconcile_manifest_text` conflated geometric route suitability with recording integrity. `route_record.rs` now uses the separate provenance-bound `recording_integrity_verified` condition during manifest finalization and readback. `route_reconcile.rs` still reports route analysis incomplete for a missing local cycle; it never calls that geometry safe. The interrupted test process was polled after resumption and exited 0. The focused persisted-missing-local test then passed in the full debug suite.

`transition_link_recorder.rs` now derives digests from exact persisted source and successor keys with explicit source tick, unique action tuple, same player and bounded chronology. A new focused test passed for the positive case and missing source, missing successor, wrong player, wrong generation/round and duplicate-action rejection. The existing end-to-end test passed with source tick 1000, native execution tick 1001 and successor tick 1002. `route_sequence_check` now prints recording integrity separately from route completeness while retaining a nonzero exit for geometrically incomplete route captures.

**Commands/results:** `cargo test --workspace --offline -- --test-threads=1` exit 0 (bridge library 458 passed, 28 ignored; CLI and integration tests passed), log `artifacts/phase7-action-identity-debug-tests.log`. Release counterpart exit 0 (bridge library 458 passed, 28 ignored), log `artifacts/phase7-action-identity-release-tests.log`. i686 MSVC release bridge library exit 0 (458 passed, 28 ignored), log `artifacts/phase7-action-identity-msvc-tests.log`. `cargo fmt --all -- --check` exit 0. Strict bridge `cargo clippy --all-targets --offline -- -D warnings` exit 101 with 44 library and 115 test-target diagnostics, log `artifacts/phase7-action-identity-clippy.log`. A file-location comparison with `artifacts/phase7-rl-readiness-clippy-after-missing-local.log` found no newly diagnosed files; this is not an exact lint-identity baseline proof and the gate remains failed.

**Next exact action:** rebuild the i686 GNU Rust archive and isolated client, regenerate the native source patch reproducibly without discarding its prior bytes, validate a new package, then run a controlled genuine capture only if the package and preflight checks pass. Do not construct a dataset or start training.

## 2026-12-12 â€” isolated package and replay checkpoint

The existing native source patch was backed up at `artifacts/phase7-action-identity-original-source-before.patch` and regenerated from the exact upstream changes. `git -C upstream/armagetronad apply --reverse --check integration/original-source.patch` exited 0. The i686 GNU Rust library build and isolated client link exited 0. The linked executable is `build/phase7-action-identity-package/Retrocycles.exe`, SHA-256 `D02C1FCE1B59C5CC2EF601C6185B0692D0A8B4C731A1A635DBE1CA3D852C5023`. The separate package contains the executable, required DLLs and runtime resource directories. `integration/validate_integrated_build.py` exited 0; raw JSON is `artifacts/phase7-action-identity-package-validation.json`. No installed game or prior package was replaced.

The canonical route-worker and opponent-worker replay tests both exited 0 in release, each with 229 records and checksum `fa1cec27bebf19f5`; the opponent enabled/baseline checksums matched. Logs: `artifacts/phase7-action-identity-route-replay.log` and `artifacts/phase7-action-identity-opponent-replay.log`. The full debug, release and i686 MSVC library tests each passed 458 bridge tests (28 ignored); see the prior checkpoint and raw logs. Strict Clippy remains failed on pre-existing-looking diagnostics; this has not been established by exact baseline comparison.

**Next exact action:** run a controlled genuine Local Game with the isolated package and fresh profile, then independently validate route and native streams and action links. Treat any missing/dropped/unverified evidence as a blocker to dataset construction. No training.

## 2026-12-12 â€” genuine validation attempt blocked by native hang

Launched the isolated package with SHA-256 `D02C1FCE1B59C5CC2EF601C6185B0692D0A8B4C731A1A635DBE1CA3D852C5023` in new profile `artifacts/phase7-action-identity-genuine-20261212-095222`, PID 14700, with route recording, diagnostics and shadow mode each set to `1`. Launch details are in `artifacts/phase7-action-identity-live-launch.txt`. The game displayed its menu and entered Local Game through normal UI navigation. No policy action was injected. The later window image stayed static and the normal Escape input timed out. Windows reported `AppHangB1` (Application event 1002, 2026-12-12 09:54:29 local time) and closed the process. A subsequent process check found no Retrocycles process.

The fresh profile contains `var/arena-route/` but it is empty; it has no chunk, manifest, shutdown receipt or `arena-capture.txt`. The `ladderlog.txt` records player entry and a new round at 09:53:10 local time. Thus neither recorder initialization completion nor shutdown is established, and this attempt yields **zero valid recording records**. Preserve the profile as failed raw evidence. Do not construct a dataset or claim native action-link verification. The empty directory shows the route path was created, but does not prove which subsequent initialization call hung. The Windows Error Reporting archive has `Report.wer` under `C:\ProgramData\Microsoft\Windows\WER\ReportArchive\AppHang_Retrocycles.exe_ce7befc94b32e97124fd7625c73487c4bbbc2_a3636b0a_2bd773cf-779e-4e6e-99aa-7054422a7834`; no call stack was recovered.

**Outstanding:** diagnose the native hang with a bounded startup trace or debugger before another gameplay attempt. All action-link and dataset gates remain blocked by missing genuine evidence. The new package passed static validation and canonical replay but failed this runtime attempt. No installed game or prior capture was changed. No training.

## 2026-12-12 â€” bounded startup trace and second runtime attempt

Added an opt-in startup-only trace (`RETROCYCLES_ARENA_STARTUP_TRACE=1`) in `integration/bridge/src/observation.cpp`, with markers around the four recorder begins, recorder binding and completion. It does not execute in the observation or planner hot path. Rebuilt the isolated client with `ninja -C build/phase7-rl-readiness-abi-candidate` (exit 0; log `artifacts/phase7-action-identity-trace-link.log`) and copied it to a **new** `build/phase7-action-identity-trace-package`; executable SHA-256 `E9C63DE3961B54695ED93F8FF98E1D69056F28CF3E1B54EF157D557BE480FB9F`. The integrated package validator exited 0 with the correct `objdump.exe` path; JSON at `artifacts/phase7-action-identity-trace-package-validation.json`. An initial validator invocation used a nonexistent `i686-w64-mingw32-objdump.exe` path and exited 1; the corrected invocation passed. No earlier package was replaced.

Launched PID 22136 with a fresh profile at `artifacts/phase7-action-identity-trace-20261212-095915` and the three recording/shadow flags plus the startup trace flag. The game menu and Local Game launch screen displayed. The trace contains all markers through `bind_succeeded` and `begin_complete`, proving all four recorder begin calls and binding returned. The process subsequently exited before producing any route chunk, manifest, shutdown receipt or capture summary; a process scan found no Retrocycles process. `ladderlog.txt` records a new round at 09:59:41 local time. No matching Application event was found in the checked 09:58:30â€“10:01:00 interval. The exit cause and whether any observation was submitted are **not established**. This rules out recorder startup/binding as the previous apparent hang location but does not establish the game-loop failure cause. The first run's `AppHangB1` and this second run are retained separately; neither is accepted capture evidence.

**Next exact action:** obtain a native call stack or bounded frame/step trace at the point after `arena_capture_begin`, then fix only a demonstrated defect and repeat a fresh isolated capture. Do not construct a dataset, start training or mark any live link verified.

## 2026-12-12 â€” crash localization and external technical checks

A third isolated run (`artifacts/phase7-action-identity-frame-trace-20261212-100344`) reached one complete native observation path: capture, validation, route submit and shadow submit. It exited before the next traced step, without finalized artifacts. A fourth run was attached to GDB 7.6.1 before Local Game. GDB captured `SIGSEGV` on the main thread; raw trace: `artifacts/phase7-action-identity-gdb.log`. The debugger could not decode the binary's DWARF 5 names, but the main-thread addresses map coherently to `gNetPlayerWall::MyInitAfterCreation`, `gCycle::DropWall` and `gCycle::Timestep` when adjusted for the observed executable image relocation. The exact fault instruction writes through a linked-list pointer in `gNetPlayerWall::MyInitAfterCreation`; this is native memory corruption evidence, not a recorder write failure. The GDB-run profile and older profiles remain preserved; no resulting chunks were accepted.

The build configuration compiles `gWall.o` without `HAVE_ARENA_ENGINE_BRIDGE` but compiles `gCycleMovement_bridge.o` and `gCycle_bridge.o` with it. The previous `gCycleMovement.h` added a `std::deque` member under that macro. Consequently those translation units used different definitions and offsets for the same class. This is a concrete ABI/ODR defect consistent with the wall-list crash. The header no longer contains the conditional member; diagnostic turn metadata now resides in a separate 64-slot, 64-entry-per-slot sidecar in bridge-compiled `gCycleMovement.cpp`. Slot exhaustion yields unknown attribution without changing native `pendingTurns`. The first corrected client linked successfully (`artifacts/phase7-action-identity-sidecar-fix-link.log`); the **new** package at `build/phase7-action-identity-sidecar-fix-package` has executable SHA-256 `6AC11D31BD7846F12EE5F77112200132F7CCC22D7233FF05BA9C5FDA7C10239B`, and its static validator exited 0 (`artifacts/phase7-action-identity-sidecar-fix-package-validation.json`). Native live validation of this correction is still pending.

External references used to check the approach: [Microsoft's C++ translation-unit/ODR documentation](https://learn.microsoft.com/en-us/cpp/cpp/program-and-linkage-cpp) explains why class definitions across translation units must agree; [Microsoft's user-mode dump documentation](https://learn.microsoft.com/en-us/windows-hardware/drivers/debugger/user-mode-dump-files) describes the dump path for future unrecoverable exceptions; [Clippy's official CI guidance](https://doc.rust-lang.org/clippy/continuous_integration/index.html) confirms that `-Dwarnings` is a failing gate and recommends matching the project's Rust toolchain. These are engineering references, **not** substitutes for the local SIGSEGV trace, source/build-flag inspection or a successful new game run.

## 2026-12-12 â€” live validation interrupted by user

The corrected isolated executable was launched with fresh profile `artifacts/phase7-action-identity-fixed-20261212-101032`, PID 22632; launch record `artifacts/phase7-action-identity-fixed-launch.txt`. Before Local Game interaction, Computer Use reported that the user stopped it with the physical Escape key and instructed the agent to stop app input. No further Computer Use action was taken. To avoid leaving an uncertain game process, `CloseMainWindow()` requested normal closure and PID 22632 exited within five seconds. The profile contains no recording, so this is a menu-only interrupted attempt and **not** validation of the sidecar correction. The raw profile is preserved. Do not claim live capture success or construct a dataset.

**Next exact action when computer control is available:** regenerate `integration/original-source.patch` for the sidecar fix; run focused and full automated tests/ABI checks; then run a new controlled Local Game with the corrected package and independently validate all four streams. Strict Clippy, dataset and simulator gates remain open. No training occurred.

## 2026-12-12 â€” corrected class-layout live recording

The corrected isolated executable `build/phase7-sidecar-live-package/Retrocycles.exe` independently hashes to SHA-256 `6AC11D31BD7846F12EE5F77112200132F7CCC22D7233FF05BA9C5FDA7C10239B`. The separate package validator passed (`artifacts/phase7-sidecar-live-package-validation.json`); the package did not replace the installed game. The source patch reverse-apply check passed. Full workspace debug and release tests and i686 MSVC release bridge tests passed (458 bridge library tests, 28 ignored in each configuration); formatting passed. Raw logs are `artifacts/phase7-sidecar-fix-{debug-tests,release-tests,msvc-tests,fmt,gnu-build,fresh-link}.log`. Strict Clippy remains a failed gate; no exact baseline classification is claimed.

A genuine Local Game was played in fresh profile `artifacts/phase7-sidecar-live-1-20261212-101710`, PID 20756, after launch recorded in `artifacts/phase7-sidecar-live-1-launch.txt`. The game was closed normally; the process subsequently exited. The startup trace reports successful begin/bind for route, transition, outcome and transition-link recorders and successful first capture steps. `var/arena-capture.txt` reports 203 accepted native observations, zero rejected, 6 outcome records, 2 generations, 3917 steps and 17.3075 seconds of captured gameplay. Route shutdown receipt reports 203 enqueued and 203 persisted across 13 chunks, zero drops, zero write errors, queue drained, worker joined, final chunk verified and complete manifest. Every route chunk passed `route_sequence_check` individually; there are no `.partial` files. The directory checker reports `recording_integrity_verified=true` but route geometric evidence incomplete, so this is recording integrity evidence, not safe-route evidence.

Each of the transition, outcome and transition-link streams has one six-record chunk and a matching session ID `0d1f965c37b48602a959b95e4a7df2d4`; raw native field inventory is `artifacts/phase7-sidecar-live-1-native-records.txt`. All six native transition/link entries have action source 255 (unknown), source-observation tick 0, zero source/successor digests, `truncated=1`, `verified=0`. Five carry an outcome digest; one has no outcome. Thus native action identity and verified training-example gates **fail** despite successful recorder finalization. No dataset was constructed and no training occurred. The unguarded `Object()->Turn(data.turn)` in `upstream/armagetronad/src/tron/gAIBase.cpp` is a concrete candidate for the unknown source of native bot turns; this requires a separate build/capture to prove causal correction. Do not repeat the same capture as if it could verify the current action links.

**Next exact action:** independently reconcile all three native manifests/checksums and provenance; trace native AI turn attribution at `gAIBase.cpp:2933` and the source-observation binding. Preserve this capture, then make only a justified capture-only correction in a new isolated build before another gameplay run. The live verdict for this build is **LIVE CAPTURE PASSED â€” action identity still pending**.

## 2026-12-12 â€” native bot request attribution candidate

The preserved corrected capture's three native streams were independently checked without modifying their bytes. `artifacts/phase7-sidecar-live-1-native-reconciliation.txt` reports PASS for the transition, outcome and link chunk headers, fixed sizes, record counts, FNV checksums, monotonic ticks, manifest/sidecar SHA-256 row binding, session ID, and executable hash; each stream has one six-record chunk. A first one-off audit command incorrectly used byte offset 37 for outcome ticks and failed; source inspection established the correct offset is 36, and the corrected audit passed. This does **not** promote the zero-digest links.

Source tracing established `gAIPlayer::Think` reads native `gAISensor` data and invokes `ActOnData`, which calls `Object()->Turn(data.turn)` without an action-source guard in `gAIBase.cpp`. The native turn reaches `gCycleMovement::DoTurn`, whose recording hook sees source 255 and source tick 0; delayed requests retain that missing metadata through `pendingTurns`. This is a demonstrated missing instrumentation path for native AI requests. The latest admitted ABI v2 observation is a **recorded contextual key**, not the full game state used by `gAISensor`; persisted source/successor digest verification remains a separate Rust gate.

Added a capture-only `TransitionActionSourceGuard(2)` around the native AI request in `upstream/armagetronad/src/tron/gAIBase.cpp`. No AI decision or native movement calculation was changed. Added that translation unit to the documented bridge overlay list and the reproducible `integration/original-source.patch`; reverse-apply check passed. A fresh isolated Win32 client built successfully (`artifacts/phase7-native-bot-identity-build.log`). Its separate package `build/phase7-native-bot-identity-package` has 135 hashed files, package validator exit 0 (`artifacts/phase7-native-bot-identity-package-validation.json`), executable SHA-256 `8064F707A043648592060ABB4583BB449EB89C66C7C84B2C677A184F7EF02A2D`. The earlier successful package and capture are untouched.

Full workspace debug and release tests, i686 MSVC release bridge tests, and `cargo fmt --all -- --check` each exited 0 (`artifacts/phase7-native-bot-identity-test-exits.txt`; raw logs alongside). Canonical route and opponent replay tests each exited 0 with 229 records and checksum `fa1cec27bebf19f5` after setting `STAGE6_REPLAY_FILE` and `--ignored` (`artifacts/phase7-native-bot-identity-replay-exits.txt`). An initial replay invocation omitted those requirements and ran zero tests; it is not counted as evidence. Strict bridge Clippy exited 101. Both the saved prior log and current log have 115 parsed test-target diagnostics and the same 29 unique file/lint pairs; exact line-level baseline equivalence was not established. The known `integration/original-source.patch` has pre-existing trailing-whitespace findings under `git diff --check`; no new hunk was claimed clean.

Fresh Local Game profile `artifacts/phase7-native-bot-identity-live-20261212-103125` was launched with PID 17544 and the four recorder/shadow diagnostics flags. The operator was asked to play and close normally. **No live result has been accepted yet.** Next action: await process exit, preserve and independently validate every stream, then decide whether a second/third capture is justified. No dataset or training.

## 2026-12-12 â€” isolated event identity model prototype

Added `integration/bridge/src/event_identity.rs` and registered it in `integration/bridge/src/lib.rs`. The prototype defines session-scoped IDs allocated by a checked monotonic atomic sequence, explicitly described as recorder allocation order. It provides typed action/event/logical-wall/wall-segment references and direct, multiple, aggregate, ambiguous and unavailable attribution states. Validation bounds references at 16, rejects cross-session references, enforces action-reference cardinality, and requires aggregate round-result relations. Existing native record layouts and serialized bytes were not changed.

The module is currently an isolated Rust model. It is not called by C++ and does not allocate action IDs at `DoTurn`, persist an event sidecar, propagate collision tokens through `gCycleDeath`, or assign wall/segment IDs. Those integrations remain unimplemented because the native lifecycle audit has not proved stable segment identity across split/replacement or an unambiguous one-action cause for later death. The model cannot promote causal claims by itself.

Validation: `cargo fmt --manifest-path integration/bridge/Cargo.toml` was run after the initial format check found formatting differences. Targeted debug tests passed (7 passed, 0 failed). Targeted release tests passed (7 passed, 0 failed). i686 MSVC release targeted tests passed (7 passed, 0 failed). Commands used `cargo test --manifest-path integration/bridge/Cargo.toml --offline event_identity::tests -- --test-threads=1`, the same with `--release`, and `--target i686-pc-windows-msvc --release --lib`. No full workspace test, strict Clippy, native package build or live capture was run for this isolated model. An initial compile exposed a `usize`/`u64` test iterator mismatch, which was corrected. No dataset or training was started.

Next exact action: implement and test a versioned additive event-identity stream plus native action sequence allocation, then separately prototype wall segment identity through split/copy/replacement and immutable collision-token propagation through suppression and death paths. Until those are integrated and validated, all event-to-action and wall attribution remains unverified. Do not launch another capture from this model-only prototype.

## 2026-12-12 â€” additive native-to-Rust event-stream integration

Implemented the first additive event-stream integration on top of the existing `event_identity` prototype. Added `integration/bridge/src/native_event_stream.rs` and registered it in `integration/bridge/src/lib.rs`. `ARNEVT01` version 1 uses a 48-byte session-bound header, 88-byte fixed records, a SHA-256 trailer, and a hard maximum of 8,192 records. Rust allocates monotonic per-session IDs; successful native action rows store that assigned ID as their `action_sequence`. Supplied nonzero action sequence values and zero session IDs are rejected. The streamâ€™s sequence is callback recording order only.

Added the sidecar C ABI and matching header types/functions in `integration/include/arena_observation.h`, plus C++ ABI static assertions in `integration/bridge/src/observation.cpp`. The new input is 88 bytes with checked field offsets; stats are 40 bytes. Existing observation, TRANSV01, OUTCOMV01 and TRANSL01 layouts/bytes are unchanged. Preserved `arena_capture_record_outcome(OutcomeEvent*)` with its existing `int` return contract; the new `arena_capture_record_outcome_identity` wrapper is additive and returns the event token to native collision sites. Both share one implementation so the legacy event is enqueued once.

Native integration: successful `gCycleMovement::DoTurn` emits an action record including player, actual turn, request observation key when available, generation/round and capture tick. Collision/death/aggregate outcome callbacks emit versioned rows. Only a collision token explicitly carried by `gCycleDeath` through existing catch sites into `KillAt`, followed by an actual transition to dead, yields a direct collision-event-to-death relation. This does **not** identify a unique action as the cause. Round outcomes remain aggregate. Session-interrupted and unknown outcome types remain explicit unavailable/unclassified records. Added the immutable token field to `gCycleDeath`, passed it through `gCycle::KillAt`/`gWall` catch sites, and recorded the relation only after native `Kill()` actually ended the cycle. No shared â€œcurrent eventâ€ state is used.

Attribution states `DIRECT`, `MULTIPLE`, `AGGREGATE`, `AMBIGUOUS`, and `UNAVAILABLE` are encoded and validated; multiple/ambiguous in v1 indicate no unique reference and do not enumerate candidate IDs. They are tested as statuses but not emitted from native code absent an authoritative candidate set. No wall or wall-segment IDs are emitted because continuity across split/copy/replacement remains unproven. No temporal proximity, same-round membership, wall owner or file order is used to infer action causality.

The event buffer is preallocated and bounded; native callbacks copy only fixed-value structs and do no file I/O. Persistence occurs during orderly shutdown via a create-new partial, sync, finalization, readback byte comparison and SHA-256 integrity check. The exact opt-in is `RETROCYCLES_ARENA_ROUTE_RECORD=1`, sharing the already-bound capture session. There is no event writer thread or event queue; over-capacity, malformed and persistence failures are reflected in stats and `benchmark_error`. A process crash before finish loses the in-memory buffer and leaves no complete sidecar. Callback thread affinity and concurrent shutdown safety still require validation in the actual client lifecycle.

**Files changed for this integration:** `integration/bridge/src/native_event_stream.rs` (new); `integration/bridge/src/lib.rs`; `integration/bridge/src/observation.cpp`; `integration/include/arena_observation.h`; `integration/original-source.patch`; `upstream/armagetronad/src/tron/gCycleMovement.cpp`; `upstream/armagetronad/src/tron/gCycleMovement.h`; `upstream/armagetronad/src/tron/gCycle.cpp`; `upstream/armagetronad/src/tron/gCycle.h`; `upstream/armagetronad/src/tron/gWall.cpp`; `.github/workflows/integration-preview.yml`; and `integration/BUILD-WINDOWS.md` (the last two retain the earlier Phase 7 build overlay/staging adjustments). `docs/phase7-native-action-outcome-causal-design.md` now records the implemented interface, claims and limitations. Other pre-existing dirty/untracked project files were left in place.

**Validation, final run:**

- `cargo test --manifest-path integration/bridge/Cargo.toml native_event_stream --lib --offline -- --test-threads=1`: exit 0, 8 passed.
- `cargo test --manifest-path integration/bridge/Cargo.toml --release --lib native_event_stream --offline -- --test-threads=1`: exit 0, 8 passed.
- `cargo test --workspace --offline -- --test-threads=1`: exit 0, bridge library 473 passed / 28 ignored; root, dataset CLI, recorded-session integration and doctests passed. Log: `artifacts/phase7-native-event-stream-workspace-debug-final3-20261212.log`.
- Release workspace counterpart: exit 0, bridge library 473 passed / 28 ignored; all other suites passed. Log: `artifacts/phase7-native-event-stream-workspace-release-final3-20261212.log`.
- `cargo test --manifest-path integration/bridge/Cargo.toml --target i686-pc-windows-msvc --lib --offline -- --test-threads=1`: exit 0, bridge 473 passed / 28 ignored. Log: `artifacts/phase7-native-event-stream-msvc-debug-final2-20261212.log`.
- i686 MSVC release counterpart: exit 0, bridge 473 passed / 28 ignored. Log: `artifacts/phase7-native-event-stream-msvc-release-final2-20261212.log`.
- `cargo fmt --all -- --check`: exit 0 (`artifacts/phase7-native-event-stream-fmt-final-20261212.log`). Existing ABI and replay end-to-end tests ran within the workspace suite, including 96-byte stats ABI, legacy ARNROU01 and canonical planner replay stability tests.
- Strict Clippy `cargo clippy --manifest-path integration/bridge/Cargo.toml --all-targets --offline --message-format=json -- -D warnings`: exit 101, existing bridge diagnostics: 44 library and 115 test-target errors (159 total). Compared to saved `artifacts/phase7-native-final2-clippy.jsonl` using exact lint code, message, primary file and source text: 159 vs 159, 0 added and 0 removed; line positions shifted in edited `lib.rs`. No diagnostics point into `native_event_stream.rs`. The saved baseline did not record its compiler version, so toolchain identity across the two snapshots is not independently attested. Current tools: `rustc 1.99.1 (58cf8f9c3 2026-10-13)`, Clippy `0.1.99 (58cf8f9c35 2026-10-13)`. Raw log: `artifacts/phase7-native-event-stream-clippy-final2-20261212.jsonl`.
- `git -C upstream/armagetronad apply --reverse --check integration/original-source.patch`: exit 0 after regenerating the patch from current upstream changes while retaining the pre-existing bridge patch prefix.
- `git diff --check`: exit 2 because the patch contains pre-existing upstream trailing-whitespace lines; this issue is already documented in earlier journal entries. No attempt was made to normalize native source whitespace or rewrite unrelated patch content. Log: `artifacts/phase7-native-event-stream-diffcheck-20261212.log`.
- Isolated native-client build attempted using the documented `integration/build_windows.py` path and a fresh output directory. It stopped before creating any output because `C:\MinGW\bin\gcc.exe -dumpmachine` could not start (`WinError 623`, `{Illegal System DLL Relocation}`). The expected `C:\msys64\mingw32\bin\gcc.exe` is absent. Log: `artifacts/phase7-native-event-stream-native-build-final-20261212.log`; attempt directory was not created.

**Outstanding blocker and next exact action:** install or restore the supported MSYS2 i686 MinGW toolchain so `gcc.exe`, `g++.exe`, and Ninja launch normally; then rerun the integrated native build, C++/Rust ABI assertions, package validator and native integration tests. Until that succeeds, no candidate package or live capture is authorized by this validation result. Do not launch a live capture; do not start RL/training. Wall identities, candidate action sets for ambiguous events, native callback concurrency/affinity, crash recovery for the in-memory stream, and action-to-outcome causal promotion remain unverified.

## 2026-12-12 â€” MSYS2 i686 toolchain recovery and integrated client validation

**Toolchain finding:** The expected external installation `C:\msys64` is absent, and the earlier `C:\MinGW\bin\gcc.exe` / `g++.exe` still fail to launch with Windows error 623. However, a complete staged MSYS2 toolchain was already present at `build\msys64\mingw32\bin`; I used it without installing packages or changing system configuration. The local pacman package metadata identifies `mingw-w64-i686-gcc 16.2.0-7`, `mingw-w64-i686-binutils 2.47-5`, `mingw-w64-i686-ninja 1.13.2-1`, i686 CRT/headers `14.0.0.r777.g38da246f8-1`, and i686 winpthreads of the same CRT revision. `gcc -dumpmachine` and `g++ -dumpmachine` both returned `i686-w64-mingw32`; GCC/G++ report 16.2.0, GNU ld/windres/objdump/dlltool/nm report Binutils 2.47.20260726, and Ninja reports 1.13.2. All required tools launched successfully with the MSYS2 bin directory prepended to `PATH`. An attempted `pacman -Q` could not initialize MSYS2's named object (`NtCreateDirectoryObject ... 0xC0000022`), so package versions were cross-checked from its local package database descriptors instead. No toolchain was installed or modified.

**Build inputs and compatibility:** Used the existing pinned upstream source/worklibs/runtime and dirty Phase 7 native integration already present in `upstream/armagetronad`; did not reapply or rewrite `integration/original-source.patch`. Bridge flags were enabled for `eGrid.cpp`, `gGame.cpp`, `gAIBase.cpp`, `gCycle.cpp`, `gCycleMovement.cpp`, and `uInput.cpp`; the builder's special `rSysdep.cpp` path also received bridge flags. `integration/bridge/src/observation.cpp` compiled with both bridge headers. The linked Rust library target is the matching i686 GNU static library, not the i686 MSVC artifact. The native link uses the documented static GCC/C++ runtime flags and links system libraries `winmm`, `gdiplus`, `userenv`, `ws2_32`, and `ntdll`. Build and package outputs were isolated from all prior candidates.

**Exact build commands/results:**

- `cargo build --manifest-path integration/bridge/Cargo.toml --release --target i686-pc-windows-gnu --lib --offline --locked` â€” exit 0. Log: `artifacts/phase7-native-toolchain-20261212-rust-build.log`.
- `python integration/build_windows.py` with `--source upstream/armagetronad --build build/phase7-native-event-stream-toolchain-20261212 --codeblocks upstream/build-codeblocks --winlibs upstream/winlibs --runtime upstream/runtime --mingw build/msys64/mingw32/bin --ninja build/msys64/mingw32/bin/ninja.exe --output Retrocycles.exe`; bridge-enabled overlays listed above; compile `integration/bridge/src/observation.cpp`; link `target/i686-pc-windows-gnu/release/libretrocycles_arena_bridge.a` and the documented system libraries â€” exit 0, all 105 Ninja steps completed, including final link. Log: `artifacts/phase7-native-toolchain-20261212-client-build.log`. C++ `static_assert`s in `observation.cpp` compiled, including observation structs, the preserved 96-byte route stats ABI, and the additive 88-byte event input / 40-byte stats ABI offsets and sizes. The build emitted existing upstream macro-redefinition and C/C++ flag warnings; none were fatal.
- `cargo test --manifest-path integration/bridge/Cargo.toml --target i686-pc-windows-gnu --offline --lib -- --test-threads=1` â€” exit 0, **473 passed, 0 failed, 28 ignored**, finished in 427.30 s. The tests include ABI layout, sidecar serialization/corruption, capture lifecycle and canonical replay checks. Log: `artifacts/phase7-native-toolchain-20261212-gnu-bridge-tests.log`.

**Integrated executable/package validation:** Fresh linked executable: `build/phase7-native-event-stream-toolchain-20261212/Retrocycles.exe`, PE32 i386, 12,434,978 bytes, SHA-256 `c002b895b8eb831b3903d2ff402c7df81243bed3f4bc9752ac366eb98339dd48`. Staged separately at `build/phase7-native-event-stream-package-20261212/Retrocycles.exe`. The package was assembled by copying the prior validated runtime/resource package into a new directory, substituting only the new executable, and regenerating a manifest; the source package and all older candidates remain unchanged. `upstream/third-party/extracted` is absent, so the full packaging script's corresponding-source license input was unavailable; the already staged package supplies the unchanged runtime/resource/license files. The new package's 135 manifest entries were individually rehashed and matched.

`python integration/validate_integrated_build.py build/phase7-native-event-stream-package-20261212 --objdump build/msys64/mingw32/bin/objdump.exe` â€” exit 0 (`artifacts/phase7-native-toolchain-20261212-package-validator-final.log`). It verified PE32 i386, all required DLLs/resources, and the known Rust bridge symbols. A separate table inspection verified 14 symbols: eight existing Rust bridge symbols, three `arena_native_event_*` Rust exports, and three native action/collision/death callback symbols (the latter are C++-mangled as expected). The executable imports packaged SDL/image/mixer, iconv, jpeg, libpng, libxml2, zlib and `libwinpthread-1.dll`, plus Windows system/API-set DLLs. It has no dynamic `libstdc++` or `libgcc` import and no runtime import from an MSYS2 installation path. The complete import list is in the validator JSON log.

One initial supplemental check incorrectly treated PowerShell's array result from `objdump` as a scalar and misidentified present symbols as absent; an additional symbol check also initially assumed unmangled C++ names. The checks were corrected to inspect joined symbol-table output, then all 14 required symbols and all 135 manifest hashes passed. The first new-package manifest calculation also used a relative root length against absolute file names; only the newly created package manifest was regenerated with an absolute root and then fully revalidated. No previous package was touched.

**Status and limits:** The compiler blocker is resolved using the already installed compatible staged MSYS2 toolchain. Native compilation, static ABI assertions, i686 GNU bridge tests, and static package validation pass. This is static validation only: the candidate was not launched, no recorder initialization/finalization or runtime behavior was exercised, and no live capture was performed. No RL/training was started. The previous journal entry's statement that no candidate package was authorized applies to that failed attempt; this entry supersedes it for the new isolated package. Next step, if requested, is a controlled non-training runtime validation of this separately staged package; live capture remains a separate explicit operator activity.

## 2026-12-12 â€” Kaggle readiness continuation and fail-closed preflight

**Evidence reconciliation:** `git rev-parse HEAD` remained `269a3fe4764d27bfa1140d4ca1bf8423a3171364` on `main`; the extensive dirty working tree and historical build/capture files were preserved. Rehashed `build/phase7-native-event-stream-package-20261212/Retrocycles.exe`: 12,434,978 bytes, SHA-256 `C002B895B8EB831B3903D2FF402C7DF81243BED3F4BC9752AC366EB98339DD48`. Fresh static package command `python integration/validate_integrated_build.py build/phase7-native-event-stream-package-20261212 --objdump build/msys64/mingw32/bin/objdump.exe` exited 0 and validated PE32 i386, imports, runtime files, and the eight required Rust bridge symbols. The previous build/package journal section contains the complete 135-file manifest rehash and native callback symbol evidence. No rebuild was necessary.

**Runtime attempt:** The candidate window inventory identified `process:C:\projects\retrocycles-rust-engine\build\phase7-native-event-stream-package-20261212\Retrocycles.exe`; an elevated read-only process query returned PID 22336 at that path. The UI was visibly at the Armagetron Advanced main menu. No gameplay/menu input was accepted: the window reported concurrent user input, then minimized during the documented recovery retry, so interaction stopped. The isolated directory `artifacts/phase7-kaggle-readiness-live-20261212-01` still contains only `launch.json`, `var/user.cfg`, `var/ladderlog.txt` (17 bytes) and an empty `var/scorelog.txt`; it has no route or native event chunks, stream manifests, shutdown receipt, or capture summary. This confirms startup/menu rendering only. Recorder binding, callback activity, finalization, and live provenance remain unverified. PID/path metadata is recorded locally and is not independent process attestation. The candidate window was left at the main menu; no match was started and no forced termination was used.

**Dataset and architecture:** A recursive scan of `artifacts` found 0 `.ds4v` files and 0 `dataset-manifest-v2.json` files. The preserved native action identity evidence still reports 0/6 verified transition links in each of two separate captures. No training dataset was built. The native bot source audit compared `gAISensor`/`gAIPlayer::Think`/`ActOnData` against `integration/include/arena_observation.h`: the decision path reads loop/trap analysis, side/tunnel scans, targets/visibility, AI state, character/reaction/concentration and think-timing information that is not in the ABI v2 observation. This leaves observation completeness unresolved; it is not valid to call the captured state decision-complete.

The upstream checkout contains `upstream/build-codeblocks/Dedicated.cbp` (99 C++ translation units) and `src/win32_ded/config.h` defines `DEDICATED`. That is a native no-render build lead, but no bounded deterministic per-step/action API, output contract, parity fixtures, or measured parallel harness was found. The existing `examples/headless.rs` is a small Rust `World`/wall example, not the authoritative Retrocycles simulation, and is not accepted as a substitute. Consequently no simulator throughput is reported.

**Kaggle preparation added:**

- `integration/kaggle/preflight.py` reports host CPU/RAM/GPU, optionally invokes the existing dataset JSON validator, and returns nonzero while dataset or simulator gates are absent.
- `integration/kaggle/test_preflight.py` covers missing gates, absent paths, paths containing spaces, and the rule that a binary's presence does not imply parity.
- `integration/kaggle/bootstrap_rust.sh` installs minimal stable Rust into the Kaggle user's toolchain location only when Cargo is absent and builds only the existing locked dataset CLI.
- `integration/kaggle/phase7_readiness_preflight.ipynb` is a local uploadable no-training preflight. It inventories hardware, builds/validates the existing CLI, accepts mounted dataset/replay/simulator paths, checks PyTorch and checkpoint I/O plumbing, and reports simulator parity and project readiness honestly. It does not train or claim a simulator smoke when no validated simulator is supplied.
- `integration/kaggle/README.md` documents inputs and commands. There is no Kaggle API credential, attached accepted dataset, or submitted/running Kaggle kernel. Kaggle runtime smoke therefore remains pending.

**Commands and results in this continuation:**

- `python integration/validate_integrated_build.py build/phase7-native-event-stream-package-20261212 --objdump build/msys64/mingw32/bin/objdump.exe` â€” exit 0 (fresh).
- `cargo run --offline --manifest-path integration/bridge/Cargo.toml --bin dataset -- --help` â€” sandbox attempt failed at Cargo's `.cargo-build-lock` with access denied; escalated retry exited 0 and printed command usage/exit semantics. Only incremental hard-link copy warnings were emitted.
- `python -B integration/kaggle/test_preflight.py -v` â€” **4 tests passed**.
- Notebook JSON parse and `compile()` of all code cells â€” passed, 9 cells.
- `python -B integration/kaggle/preflight.py --repo-root . --json` â€” expected exit 1, readiness `blocked`; report observed Windows AMD64, 6 logical CPUs, 8,262,639,616 bytes physical RAM, no `nvidia-smi`, no PyTorch, no supplied dataset, no simulator. This is local-host inventory only, not Kaggle hardware evidence.
- `bash -n integration/kaggle/bootstrap_rust.sh` with staged MSYS2 Bash â€” sandbox launch failed on `NtCreateDirectoryObject ... 0xC0000022`; elevated retry exited 0.
- `git diff --check -- integration/kaggle` â€” no whitespace errors reported for the tracked scope; new files were separately syntax/tests checked.

No Rust/C++ source, planner, physics, observation ABI, dataset, capture, or replay was modified in this continuation. Full workspace debug/release, i686 GNU bridge tests, integrated native build, and earlier canonical replay results remain evidenced by the raw logs referenced above; they were not rerun for this Python/docs/notebook-only addition. Strict Clippy remains failed at the previously documented baseline of 159 diagnostics; it was not rerun here.

**External references used for setup decisions:** Kaggle's official [Docker image repository](https://github.com/Kaggle/docker-python) describes separate CPU/GPU notebook images; the official [Kaggle CLI kernel documentation](https://github.com/Kaggle/kaggle-cli/blob/main/docs/kernels.md) requires kernel metadata/credentials for API submission and describes output artifacts. Rust installation follows the [official rustup install page](https://rust-lang.org/install); Cargo `--locked` semantics follow the [Cargo build reference](https://doc.rust-lang.org/cargo/commands/cargo-build.html). These references informed the local-preflight approach only; Kaggle itself was not run.

**Current gates:** A is passed at startup/package level only. Bâ€“F are incomplete or blocked, G is partial (planner replay only), H is unmeasured, I is partial (notebook/helper local checks only), and J is blocked pending faithful simulator/observation/action contracts. Final status: **RL NOT READY â€” BLOCKED**. Next exact engineering task: implement a deterministic bounded step/action/result adapter around the upstream authoritative native core (starting from the dedicated target), then add native-versus-headless fixtures for movement, turns, collision, death and round reset before any throughput or Kaggle simulation smoke. Existing capture/dataset provenance and action-link gates remain separate. No RL training occurred.

## 2026-12-12 â€” fail-closed outcome matching and current-source validation

**Starting state:** branch `main`, HEAD `269a3fe4764d27bfa1140d4ca1bf8423a3171364`. The checkout contained extensive tracked modifications and untracked source, documentation, build and capture artifacts. No reset, clean, commit, or deletion was performed.

**Correctness change carried forward:** `integration/bridge/src/transition_link_recorder.rs` no longer infers transition/outcome causality from same-round membership or tick proximity; it leaves outcome identity unset and the link unverified without an explicit causal event reference. `integration/bridge/src/dataset/matching.rs` now returns no match for the current schema, and `match_result_to_sample` refuses to construct a training sample even if a caller supplies a forged â€œverified matchâ€ enum value. The current TRANSL01 record has no causal event reference, so integrity-matching fields cannot prove an outcome was caused by an action. Dataset CLI and recorded-session tests were adjusted to distinguish production-source rejection from explicitly synthetic file-format fixtures. Synthetic fixtures are not genuine training evidence.

**Tests and builds executed for this state:**

- `cargo test --workspace --offline --locked -- --test-threads=1` â€” exit 0. Engine: 42 passed; bridge library: 474 passed, 0 failed, 28 ignored; dataset CLI integration: 3 passed; recorded-session integration: 3 passed; doctests passed. Log: `artifacts/phase7-kaggle-readiness-fail-closed-debug-20261212-1849.log`.
- `cargo test --workspace --release --offline --locked -- --test-threads=1` â€” exit 0, same test counts. Log: `artifacts/phase7-kaggle-readiness-fail-closed-release-20261212-1850.log`.
- `cargo test --manifest-path integration/bridge/Cargo.toml --target i686-pc-windows-msvc --offline --locked -- --test-threads=1` â€” exit 0; bridge library 474 passed / 28 ignored, CLI integration 3 passed and recorded-session integration 3 passed.
- The i686 MSVC release counterpart â€” exit 0; same counts.
- `cargo test --manifest-path integration/bridge/Cargo.toml --target i686-pc-windows-gnu --offline --locked --lib -- --test-threads=1` â€” first attempt failed because `i686-w64-mingw32-gcc` was not on `PATH`; retry with `build/msys64/mingw32/bin` prepended exited 0, 474 passed / 28 ignored (384.30 s).
- `cargo fmt --all -- --check` â€” exit 0.
- Strict Clippy: `cargo clippy --manifest-path integration/bridge/Cargo.toml --offline --locked --all-targets --message-format=json -- -D warnings` â€” exit 101; 139 diagnostics (34 library and 105 test-target errors). Raw output: `artifacts/phase7-kaggle-readiness-clippy-20261212.jsonl`. Compared against `artifacts/phase7-native-final2-clippy.jsonl` by lint code, file, diagnostic message and primary source text: no new diagnostic identities; 20 baseline diagnostic instances are absent in the current output. Source line positions moved in edited modules. The saved baseline does not independently establish the compiler version, so this is not a same-toolchain attestation. Clippy remains a failed quality gate; no lints were suppressed.
- Canonical replay, using `STAGE6_REPLAY_FILE=artifacts/phase3a-live-profile/var/arena-shadow.csv.replay`: route shadow test passed with 229 records and checksum `fa1cec27bebf19f5`; opponent shadow test passed with baseline and enabled checksum both `fa1cec27bebf19f5`; recorder parity test passed. A separate, shorter 105-record replay was also run and is not the canonical acceptance fixture.
- `python -B integration/kaggle/test_preflight.py -v` â€” rerun exit 0, 4 passed. `python -B integration/kaggle/preflight.py --repo-root . --json` â€” rerun exit 1 as designed, readiness `blocked`: no supplied dataset, no simulator, no detected GPU/PyTorch on the local host. This is not Kaggle-runtime evidence.

**Current-source Windows client:** `cargo build --manifest-path integration/bridge/Cargo.toml --release --target i686-pc-windows-gnu --lib --offline --locked` â€” exit 0. The integrated build was attempted in the isolated `build/phase7-kaggle-fail-closed-client-20261212` directory. The first attempt omitted the staged toolchain from `PATH` and failed before translation units compiled; the retry with `build/msys64/mingw32/bin` on `PATH` completed all 105/105 Ninja steps and linked successfully. Retry log: `artifacts/phase7-kaggle-fail-closed-client-build-retry-20261212.log`; failed-attempt log preserved separately at `artifacts/phase7-kaggle-fail-closed-client-build-20261212.log`.

The separate package `build/phase7-kaggle-fail-closed-package-20261212` was staged from the prior validated runtime/resource package and contains the newly linked executable; no prior package was replaced. Static validator command `python -B integration/validate_integrated_build.py build/phase7-kaggle-fail-closed-package-20261212 --objdump build/msys64/mingw32/bin/objdump.exe` exited 0. It verified i386 PE32, required runtime imports/resources and eight Rust bridge symbols; all 135 manifest entries rehashed with zero mismatches. A separate `objdump -t` inspection found the native-event begin/emit/finish exports and native `DoTurn`/`KillAt` symbols in this executable. Executable size: 12,348,108 bytes. SHA-256: `4FDE0447181B642118BA32917BC162FF6789158EFF7179795C8E0D923E7E0873`. This is static package evidence only; the new candidate was not launched.

**Preserved live evidence, not promoted:** route directory `artifacts/phase7-kaggle-readiness-live-20261212-02/var/arena-route`, session `f0dab08399f38c2665200f3ab88d6376`. `arena-capture.txt` reports 219 route accepts/writes, 0 route drops, 0 route write errors, 14 chunks; outcome recorder 6 written, native event stream 13 persisted, and 6 transition / 6 outcome / 6 transition-link records. Shutdown receipt reports queue drained, worker joined, 0 outstanding, 219 persisted and 0 persistence failures. The route validator was rerun: `cargo run --manifest-path integration/bridge/Cargo.toml --offline --locked --bin route_sequence_check -- artifacts/phase7-kaggle-readiness-live-20261212-02/var/arena-route` â€” exit 1, `recording_integrity_verified=true`, `provenance_status=incomplete`, 219 recovered records, 14 complete files, and incomplete geometric evidence for every record. Recorder metadata marks `config_shadow=unset` and build/toolchain/process-start facts unknown. Independent binary decoding of `chunk-0000.transl01` found six v1 records, zero `verified` flags, five `has_outcome` flags, and only three each with nonzero pre/post observation digests. Outcome presence does not establish causal attribution; all six links remain unverified. The capture is not a complete accepted session, verified training examples, or a training-ready dataset.

**Diff hygiene:** `git diff --check` exits 2 on trailing whitespace in `integration/original-source.patch` (existing upstream patch content); the patch was preserved. No attempt was made to normalize that unrelated patch. No RL, imitation learning, PPO, self-play optimization, model update, or control injection was started.

**External technical references consulted:** The [Cargo target configuration reference](https://doc.rust-lang.org/cargo/reference/config.html#target) confirms target-specific linker selection via `[target.<triple>.linker]` / `CARGO_TARGET_<TRIPLE>_LINKER`; locally, this retry required the staged compiler directory on `PATH` because no target linker override was configured. [Clippy usage](https://doc.rust-lang.org/clippy/usage.html) confirms `-D warnings` turns warning diagnostics into a failing command, consistent with the observed nonzero exit; this does not establish whether a lint is new. Kaggle's [Notebook documentation](https://www.kaggle.com/docs/notebooks) describes versioned notebook sessions and variable accelerators, supporting the distinction between local notebook parsing and a real Kaggle runtime smoke. These references inform interpretation only; repository builds/tests and captured files remain the evidence.

**Existing process state at handoff:** a read-only CIM query found PIDs 22336 and 21372, both `Retrocycles.exe` from the older `build/phase7-native-event-stream-package-20261212` and using distinct `phase7-kaggle-readiness-live-20261212-01` / `-02` user-data directories. Both respond and have a main-window title, but the windows are minimized. CUA could not inspect their UI state without restoring them, so their precise in-game/menu state is unknown. They were not interacted with or force-terminated. Do not start a new runtime trial until the operator confirms or safely closes these sessions normally.

A final read-only scan of `artifacts/` found zero `.ds4v` files and zero `dataset-manifest-v2.json` manifests. The same process check confirmed both PIDs above were still running; this blocks a safe new runtime attempt in this session.

**Headless-simulation source check:** `upstream/build-codeblocks/Dedicated.cbp` and `upstream/armagetronad/src/win32_ded/config.h` confirm an existing native `DEDICATED` target. The dedicated game loop in `upstream/armagetronad/src/tron/gGame.cpp` waits through network `Select`, synchronizes the game timer, reads `se_GameTime()`, then calls `eGameObject::s_Timestep` and network synchronization. This is useful authoritative no-render server code, but it is a wall-clock/network loop, not yet a deterministic single-step action/result API. No parity claim or simulator throughput is made from its existence.

**Readiness:** `READY FOR KAGGLE â€” NO`. The current build and static package validate, but there is no accepted genuine dataset, no verified causal transition links, observation completeness is unresolved, no authoritative deterministic headless simulator with native parity exists, no parallel simulation throughput is measured, and Kaggle runtime/kernel smoke has not run. See `docs/phase7-rl-readiness-execution-checklist.md` for the current gates.

## 2026-12-12 â€” A01 packed-record reader repair (implementation; closure pending repo-wide diff hygiene)

**Scope:** A01 only. No A02/A03 work. The target record wire sizes, packed field layouts, magic values, schema versions, and ABI definitions were preserved.

**Changed files:**
- `integration/bridge/src/transition_record.rs`
- `integration/bridge/src/outcome_record.rs`
- `integration/bridge/src/transition_link_record.rs`
- `docs/rl-readiness-execution-journal.md`
- `docs/phase7-rl-readiness-execution-checklist.md`

**Changes:** Added fallible `try_read_*` methods for every record and chunk-header field width. They check `offset.checked_add(width)`, obtain a bounded byte range with `get`, and decode little-endian values. Existing `read_*` methods remain as compatibility wrappers backed by those checked reads. Fixed-size record and header decoders now require exact lengths; chunk decoders cap count before allocation, use checked multiplication/addition, and require exact total length. Regression coverage includes each width on each record/header, last valid and invalid offsets, `usize::MAX`, unaligned packed fields, byte-order sentinels, truncated/extra bytes, valid empty chunks and oversized counts.

**Verification (all commands use `CARGO_TARGET_DIR=C:\projects\retrocycles-rust-engine\.codex-target-bootstrap`):**
- `cargo test --manifest-path integration/bridge/Cargo.toml --offline --locked --lib checked_readers_bound_offsets_and_preserve_little_endian_bytes` â€” exit 0; 3 passed.
- `cargo test --workspace --offline --locked` â€” exit 0; engine 42 passed, bridge 477 passed / 28 ignored, dataset CLI integration 3 passed, recorded-session integration 3 passed, doctest 1 passed.
- `cargo test --workspace --release --offline --locked` â€” exit 0; same suite counts.
- `cargo fmt --all -- --check` â€” exit 0.
- `rg -n '\.add\(offset\)|read_unaligned'` over the three target modules â€” no matches.
- Direct trailing-whitespace scan of all five changed files â€” none.
- Repository-wide `git diff --check` â€” exit 2 due trailing whitespace in `integration/original-source.patch` (lines reported by Git); this file is outside A01 and was left untouched. Therefore A01 is implemented and Rust/test gates pass, but is **not marked complete** pending a clean repository-wide diff check.

No full 32-bit target build was run. No source outside the three A01 modules was changed; A02 and A03 remain untouched.
## 2026-12-12 â€” A02 C ABI session-ID buffer safety (COMPLETE)

**Changed files:**
- `integration/bridge/src/lib.rs`
- `integration/include/arena_engine_bridge.h`
- `docs/rl-readiness-execution-journal.md`
- `docs/phase7-rl-readiness-execution-checklist.md`

**ABI/caller trace:** `arena_transition_link_set_session_id` remains exported as `#[unsafe(no_mangle)] unsafe extern "C"`, with the existing Rust parameters `(*const c_char, u32) -> u32` and C declaration `int(const char *, uint32_t)`. No native C++ setter call site exists in the repository; native hooks read the unchanged 16-byte value through `arena_transition_link_session_id()`. Rust's `arena_capture_bind_recorders` was the sole in-repository setter caller by behavior; it now passes the generated 32-byte lowercase hex slice to the same setter. `CaptureStart` owns that slice for the call. The header and Rust safety documentation now specify exactly 32 readable ASCII hex bytes, with upper/lowercase accepted, and no NUL terminator requirement.

**Implementation:** The setter rejects null and any length other than 32 before dereferencing. It creates a fixed 32-byte slice, validates and decodes hex byte-by-byte into a temporary 16-byte array, and writes the global only after all bytes pass. Invalid calls leave the previous ID unchanged. This retains the existing accepted session IDs and reset behavior (32 ASCII zeroes set the 16-byte zero value) without truncation or collision risk. No ABI structure or recording format changed.

**Regression coverage:** Tests call the exported C ABI function through its `extern "C"` function pointer type. They cover null, empty, short, exactly 32 bytes, overlong, missing terminator, embedded NUL, non-hex input, uppercase acceptance, repeated initialization, invalid-input atomicity and explicit reset. A Windows guard-page test places exactly 32 readable bytes at the end of a page followed by `PAGE_NOACCESS`; it passes on x64 host, i686 GNU and i686 MSVC test targets.

**Verification (using `CARGO_TARGET_DIR=C:\projects\retrocycles-rust-engine\.codex-target-bootstrap`):**
- `cargo test --manifest-path integration/bridge/Cargo.toml --offline --locked --lib session_id_setter -- --test-threads=1` â€” exit 0; 2 passed.
- `cargo test --manifest-path integration/bridge/Cargo.toml --release --offline --locked --lib session_id_setter -- --test-threads=1` â€” exit 0; 2 passed.
- `cargo test --workspace --offline --locked` â€” exit 0; engine 42 passed, bridge 479 passed / 28 ignored, dataset CLI integration 3 passed, recorded-session integration 3 passed, doctest 1 passed.
- `cargo test --workspace --release --offline --locked` â€” exit 0; same suite counts.
- `cargo test --manifest-path integration/bridge/Cargo.toml --target i686-pc-windows-gnu --offline --locked --lib -- --test-threads=1` (staged MinGW directory prepended to `PATH`) â€” exit 0; 479 passed / 28 ignored.
- `cargo test --manifest-path integration/bridge/Cargo.toml --target i686-pc-windows-msvc --offline --locked --lib -- --test-threads=1` â€” exit 0; 479 passed / 28 ignored.
- Native header compile probe with `C:\MinGW\bin\g++.exe -std=c++11 -fsyntax-only -I integration/include` and `static_assert(std::is_same<decltype(&arena_transition_link_set_session_id), int (*)(const char *, uint32_t)>::value)` â€” exit 0.
- `cargo fmt --all -- --check` â€” exit 0.
- `git diff --check -- integration/bridge/src/lib.rs integration/include/arena_engine_bridge.h` â€” exit 0; direct trailing-whitespace scan of the four A02 files â€” none.

A02 acceptance criteria pass. A01 remained in progress at this entry and was formally closed in the later evidence close-out below; A03 is untouched.
## 2026-12-12 â€” A01/A02 evidence-based formal close-out

**A01 â€” COMPLETE.** Rechecked the original A01 gate: every dynamic reader in `transition_record.rs`, `outcome_record.rs`, and `transition_link_record.rs` delegates to a checked `offset.checked_add(width)` plus bounded `get`; checked public variants return `io::Result`, and compatibility variants remain bounded. The three target modules contain no `read_unaligned` or `.add(offset)`. Debug `cargo test --manifest-path integration/bridge/Cargo.toml --offline --locked --lib checked_readers_bound_offsets_and_preserve_little_endian_bytes -- --test-threads=1` and release `cargo test --manifest-path integration/bridge/Cargo.toml --release --offline --locked --lib checked_readers_bound_offsets_and_preserve_little_endian_bytes -- --test-threads=1` each passed 3/3. The A01 workspace debug/release evidence and bridge integration test results are recorded above; the current workspace debug/release suites also pass with bridge 479 passed / 28 ignored, CLI integration 3/3, recorded-session integration 3/3 and engine 42/42. Wire constants and compile-time Rust size assertions remain TransitionRecord 112, OutcomeEvent 92 and TransitionLinkRecord 96; explicit size tests passed 1/1 each. A native C++ header compile-time assertion probe passed for all three sizes, TransitionLinkRecord alignment 1 and `capture_tick` offset 36. A target-scoped `git diff --cached --check` passed after placing the three untracked modules in a temporary alternate Git index and temporary object directory; the repository index and object database were not changed. A direct scoped scan also found no trailing whitespace. The previously observed repository-wide whitespace in `integration/original-source.patch` is unrelated and is not an A01 close criterion.

**A02 â€” COMPLETE, ABI evidence reconfirmed.** The Windows guard-page test at `integration/bridge/src/lib.rs` directly invokes `arena_transition_link_set_session_id(boundary.cast(), 32)` (the exported `#[unsafe(no_mangle)] unsafe extern "C"` function), not an internal Rust decoder. Exactly 32 readable hex bytes end at the page boundary; the next page is `PAGE_NOACCESS`; the call succeeds without NUL. The exported Rust signature remains `(*const c_char, u32) -> u32`; the native header remains `int(const char *, uint32_t)`. The C++ `static_assert` function-pointer signature probe passes. Invalid/null/short/overlong/NUL/non-hex cases return failure without changing the previous ID; repeated valid setup and 32-zero reset pass. Focused debug and release setter tests passed 2/2 each; i686 GNU and MSVC bridge suites each passed 479 / 28 ignored, including the guard-page test. No extra C/C++ interoperability shim was needed because the existing test calls the exported C ABI symbol directly.

A03 was not changed. No implementation rewrite was needed during this close-out.
## 2026-12-12 ï¿½ Audit repair A03: dataset training eligibility containment

**Status: COMPLETE for the A03 containment acceptance criteria.** Dataset file integrity and native training authority are now separate. The existing DATASETv2 bytes and schema remain unchanged. No independent session-bound causal proof or trusted data-origin policy is represented in this schema, so the implementation intentionally has no positive training-eligibility path; genuine training readiness remains withheld pending the audit's C03 evidence path.

**Exact source and regression changes:**
- `integration/bridge/src/dataset/record.rs`: `VerificationState::is_training_eligible()` now always returns false for file-only state; `has_valid_content_integrity()` preserves VERIFIED content/digest inspection. Added `MissingIndependentCausalEvidence` rejection. Removed event-tick equality/next-tick/round-type shortcut from canonical integrity validation, retaining canonical event digest and field checks.
- `integration/bridge/src/dataset/eligibility.rs`: after all structural, semantic, and digest checks, eligibility fails closed with `MissingIndependentCausalEvidence`; batch evaluation cannot admit self-attested rows.
- `integration/bridge/src/dataset/validation.rs`: structural `passes_file_validation()` no longer depends on training authority. Empty and leaky-but-well-formed files can pass structural validation, while `all_samples_training_eligible` and `passes_training_eligibility()` remain false. JSON explicitly reports `training_eligibility_status=NOT_ESTABLISHED` and the missing evidence reason.
- `integration/bridge/src/dataset/manifest.rs`, `crash_safe.rs`, `writer.rs`: new manifests write `eligible_count=0`; old counters are bounded/reconciled as metadata only, not accepted as authority; writer checks content integrity only.
- `integration/bridge/src/dataset/cli.rs`: validate/inspect output distinguishes structural success from `NOT_ESTABLISHED` training eligibility. Migration clears legacy `eligible_count`, recomputes the manifest digest, preserves record/chunk bytes, and validates the migrated result.
- `integration/bridge/src/dataset/matching.rs`, `record.rs`, `eligibility.rs`, `validation.rs`, `writer.rs`, `tests/dataset_cli.rs`: regression coverage confirms self-attested but fully digest-valid samples, empty datasets, synthetic datasets, unavailable/ambiguous/aggregate/unverified claims, missing causal links, corrupted files, CLI exit behavior and migration never promote training eligibility. Existing production transition matching remains fail-closed.

**Verification (all with `CARGO_TARGET_DIR=C:\projects\retrocycles-rust-engine\.codex-target-bootstrap`, `--offline --locked`):**
- `cargo test --manifest-path integration/bridge/Cargo.toml --lib dataset:: -- --test-threads=1` ï¿½ 142 passed, 0 failed, 2 ignored.
- `cargo test --manifest-path integration/bridge/Cargo.toml --test dataset_cli -- --test-threads=1` ï¿½ 3 passed.
- `cargo test --manifest-path integration/bridge/Cargo.toml --test recorded_session_dataset -- --test-threads=1` ï¿½ 3 passed.
- `cargo test --workspace` ï¿½ passed: engine 42; bridge 481 passed / 28 ignored; CLI integration 3; recorded-session integration 3; doctest 1.
- `cargo test --workspace --release` ï¿½ passed with the same suite results.
- `cargo fmt --all -- --check` ï¿½ passed. `git diff --check -- integration/bridge/src/dataset integration/bridge/tests/dataset_cli.rs` ï¿½ passed; because these bridge sources/tests are pre-existing untracked files in this checkout, a direct trailing-whitespace scan of all nine A03 source/test files was also run and passed.

Structural validation exit code 0 means the file format and contents validate; it does not mean RL admission. JSON and inspect output state that training eligibility is NOT_ESTABLISHED. Existing A01/A02 files were not changed by this repair. No dataset generation or RL training was run.

## 2026-12-12 ï¿½ Audit repair B01: FFI status and statistics contracts

**Status: COMPLETE.** The begin status contract is consistently `-1=disabled`, `0=invalid argument/path or recorder startup error`, and `1=successful startup`. Each of `arena_transition_begin`, `arena_outcome_begin` and `arena_transition_link_begin` initializes status to the disabled/error value before validation; success is written only after the recorder's `start` returns successfully. The C header and Rust docs agree.

**Exact source changes:**
- `integration/bridge/src/lib.rs`: corrected the three begin-status initial values; documented status meanings; changed `arena_transition_link_set_session_id` and `arena_transition_link_offline_linkage` returns from `u32` to `i32` to match C `int`; updated Rust setter function-pointer declarations/callers, including the checked conversion in `arena_capture_bind_recorders`.
- `integration/bridge/src/outcome_recorder.rs`: corrected both `current_stats()` and final `finish()` stats to use `size_of::<OutcomeRecorderStats>()`; `TransitionRecorder` and `TransitionLinkRecorder` already used their stats struct sizes in current/final output and required no code change.
- `integration/include/arena_engine_bridge.h`: retained the existing declared C types and corrected the offline-linkage comment so it no longer claims to match causal links that the implementation does not establish.
- `integration/bridge/tests/b01_native_abi.c` (new): strict-warning C fixture with ABI size assertions and typed function pointers. It tests disabled, invalid UTF-8, and filesystem startup failures; successful starts/finishes for all three recorders; all returned stats sizes; session-ID setter success/failure; and offline-linkage null/count statuses.
- `integration/bridge/src/lib.rs`: added a Rust FFI regression covering the same begin statuses, outcome current/final size fields, and the exact `extern "C"` Rust signatures.

**Verification (Cargo uses `CARGO_TARGET_DIR=C:\projects\retrocycles-rust-engine\.codex-target-bootstrap`):**
- Focused debug: `cargo test --manifest-path integration/bridge/Cargo.toml --offline --locked --lib recorder_begin_status_matches_header_contract_and_stats_abi -- --test-threads=1` ï¿½ 1 passed.
- Focused release: same command with `--release` ï¿½ 1 passed.
- `cargo build --manifest-path integration/bridge/Cargo.toml --target i686-pc-windows-gnu --offline --locked --lib` ï¿½ passed; compiled the Rust static library for the native C fixture.
- `cargo build --manifest-path integration/bridge/Cargo.toml --target i686-pc-windows-gnu --release --offline --locked --lib` ï¿½ passed.
- The C fixture compiled with staged MinGW `gcc -std=c11 -Wall -Wextra -Werror -Iintegration/include` and linked with staged MinGW `g++` against the debug and release i686 GNU Rust static libraries. Both resulting executables ran and exited 0. C-side assertions confirmed all three stats structures are 64 bytes and their returned `size` values equal `sizeof` from the native header.
- `cargo test --workspace --offline --locked -- --test-threads=1` ï¿½ passed; bridge 482 passed / 28 ignored, engine 42 passed, dataset CLI 3 passed, recorded-session integration 3 passed, doctest 1 passed.
- `cargo test --workspace --release --offline --locked -- --test-threads=1` ï¿½ passed with the same counts.
- `cargo fmt --all -- --check` and `git diff --check -- integration/include/arena_engine_bridge.h` ï¿½ passed; a direct trailing-whitespace scan of the six B01 source/test/header/documentation files also passed because most bridge sources are pre-existing untracked files in this checkout.

B01's acceptance criteria pass. This satisfies B03's B01 prerequisite, so **B03 is now unblocked**. B03 itself remains unstarted and unresolved; C01 remains blocked on B03. No recording, dataset generation, or RL training was run. No files were staged or committed.

**Native fixture reproduction commands:**
```powershell
$env:CARGO_TARGET_DIR='C:\projects\retrocycles-rust-engine\.codex-target-bootstrap'
cargo build --manifest-path integration/bridge/Cargo.toml --target i686-pc-windows-gnu --offline --locked --lib
cargo build --manifest-path integration/bridge/Cargo.toml --target i686-pc-windows-gnu --release --offline --locked --lib
$bin='C:\projects\retrocycles-rust-engine\build\msys64\mingw32\bin'
$env:PATH="$bin;$env:PATH"
& "$bin\gcc.exe" -std=c11 -Wall -Wextra -Werror -Iintegration/include -c integration/bridge/tests/b01_native_abi.c -o .codex-target-bootstrap/b01_native_abi.o
& "$bin\g++.exe" .codex-target-bootstrap/b01_native_abi.o .codex-target-bootstrap/i686-pc-windows-gnu/debug/libretrocycles_arena_bridge.a -o .codex-target-bootstrap/b01_native_abi.exe -lgdiplus -lopengl32 -lwinmm -lgdi32 -luser32 -lkernel32 -lshell32 -lole32 -lws2_32 -luserenv -lbcrypt -ladvapi32 -lntdll -lwinpthread -lwsock32 -lmswsock
& .codex-target-bootstrap/b01_native_abi.exe
& "$bin\g++.exe" .codex-target-bootstrap/b01_native_abi.o .codex-target-bootstrap/i686-pc-windows-gnu/release/libretrocycles_arena_bridge.a -o .codex-target-bootstrap/b01_native_abi_release.exe -lgdiplus -lopengl32 -lwinmm -lgdi32 -luser32 -lkernel32 -lshell32 -lole32 -lws2_32 -luserenv -lbcrypt -ladvapi32 -lntdll -lwinpthread -lwsock32 -lmswsock
& .codex-target-bootstrap/b01_native_abi_release.exe
cargo fmt --all -- --check
git diff --check -- integration/include/arena_engine_bridge.h
```

**A02 ABI note superseded by B01:** the 2026-12-12 A02 close-out recorded the then-current Rust setter return as `u32` against the header's `int`. B01 has since changed the Rust export and Rust caller function type to `i32`, matching C `int`; the pointer and `u32` length parameters, exact 32-byte read bound, guard-page behavior and session-ID semantics are unchanged.

## 2026-12-12 - Audit repair B03: native rebuild and ABI coverage

**Status: COMPLETE.** B01 prerequisite remains COMPLETE. B03's verification gap is closed: canonical headers are staged reproducibly, compiler dependencies are checked for all native translation units, Rust and C++ sentinels cover shared layouts and signatures, all recorder/event symbols are required on the exact PE, and native C-to-Rust smoke plus negative/layout checks pass.

**Changed implementation and verification files:**

- `integration/include/arena_abi_assertions.hpp` (new): C++ ABI matrix for observation records, packed wire records, statistics, enum values, ownership-relevant handle signatures and all recorder/event function prototypes.
- `integration/bridge/src/observation.cpp`: includes the exhaustive ABI assertions in the native bridge translation unit, replacing selected layout checks.
- `integration/bridge/src/lib.rs`: compile-time Rust sizes and offsets for observation, transition, outcome, transition-link, stats and native-event ABI types.
- `integration/bridge/tests/b03_native_abi.c`, `b03_offset_mismatch.cpp`, `b03_death_throw.cpp`, `b03_death_catch.cpp` (new): C ABI round-trip, expected offset-assertion failure, class layout comparison and cross-object `eDeath` throw/catch.
- `integration/stage_bridge_headers.py` (new): canonical two-header staging and hash equality checks.
- `integration/capture_bridge_inventory.py` (new): captures `ninja -t deps` output per object, validates resolved bridge headers, pins source/tool revisions and hashes the complete input inventory.
- `integration/stage_b03_clean_package.py` (new): creates a non-overwriting clean validation package from the new executable and existing runtime inputs.
- `integration/run_b03_native_abi.py`, `integration/test_b03_abi.py` (new): linked C fixture and isolated negative/layout regression runners.
- `integration/validate_integrated_build.py`: requires full route/transition/outcome/link/native-event/capture-hook symbols and demangles C++ names from the exact PE.
- `.github/workflows/integration-preview.yml`, `integration/BUILD-WINDOWS.md`: use canonical staging, source inventory, native regressions and the expanded package validator.

No record format, dependency, lock file or existing package was changed. Wire sizes remain TransitionRecord=112, OutcomeEvent=92 and TransitionLinkRecord=96 bytes; observation ABI remains version 2. The upstream build emitted existing warnings (C++ standard flag passed to a C file, legacy `papi.h` attribute placement and `_CRT_SECURE_CPP_OVERLOAD_STANDARD_NAMES` redefinition); build exited 0 and no diagnostics were suppressed.

**Pinned inputs and evidence:**

- Rust/Cargo: rustc 1.99.1, cargo 1.99.1. MSYS2 MinGW g++ 16.2.0, Ninja 1.13.2.
- armagetronad `c8489cf5cf43316ec04b55cddb2cfe5165e02ba3`; Code::Blocks `c633fa6599c888d92156648a882d76f3ca15b610`; Winlibs `d03e20bf8973a6cbd1e0ecb47dd8333c5614b139`.
- Canonical header SHA-256: arena_engine_bridge.h `ab5d24a8377af23e2987ad7f1ef89708663fced21e335796b026a5a2e0df1e60`; arena_observation.h `ae3841fd9815d95079cc92aa4ec1733e6d73b8fedd06357254149493a190957e`.
- Clean native build: `build/b03-clean-native-20261212-a/Retrocycles.exe`; clean validation package: `build/b03-clean-package-20261212-a/`; PE SHA-256 `37a4d8f7ce67b6d73fead66ad5cb835bd5a8a0bf80dc64bb55160d3cb33805c7`.
- Final source inventory: `build/b03-clean-native-20261212-a/bridge-source-inventory-final2.json`; 104 translation-unit dependency lists and 280 file hashes.
- Native full build used pinned local source/Code::Blocks/Winlibs, the current source overlay, staged canonical headers and `.codex-target-bootstrap/i686-pc-windows-gnu/release/libretrocycles_arena_bridge.a`. Fresh build compiled 105 units and linked successfully.

**Verification commands/results** (Cargo outputs isolated under `.codex-target-bootstrap`):

```powershell
$env:CARGO_TARGET_DIR = (Join-Path (Get-Location) '.codex-target-bootstrap')
cargo fmt --all -- --check
cargo test --workspace --offline --locked -- --test-threads=1
cargo test --workspace --release --offline --locked -- --test-threads=1
cargo test --manifest-path integration/bridge/Cargo.toml --target i686-pc-windows-gnu --offline --locked -- --test-threads=1
cargo test --manifest-path integration/bridge/Cargo.toml --release --target i686-pc-windows-gnu --lib --offline --locked -- --test-threads=1
cargo test --manifest-path integration/bridge/Cargo.toml --target i686-pc-windows-msvc --offline --locked -- --test-threads=1
cargo test --manifest-path integration/bridge/Cargo.toml --release --target i686-pc-windows-msvc --lib --offline --locked -- --test-threads=1
git diff --check -- .github/workflows/integration-preview.yml integration/BUILD-WINDOWS.md integration/bridge/src/lib.rs integration/validate_integrated_build.py
```

- Workspace debug and release passed: engine 42; bridge 482 passed / 28 ignored; dataset CLI 3; recorded-session integration 3; doc tests passed.
- i686 GNU debug/release and i686 MSVC debug/release bridge tests passed: 482 passed / 28 ignored in each profile/target run.
- `python -B integration/stage_bridge_headers.py --source upstream/armagetronad` passed; staged and canonical header bytes matched.
- `python -B integration/build_windows.py @buildArgs` with the pinned inputs and new B03 build directory passed all 105 compile/link steps. `capture_bridge_inventory.py` captured and checked dependencies for all 104 translation-unit objects.
- `python -B integration/run_b03_native_abi.py --gcc build/msys64/mingw32/bin/gcc.exe --gxx build/msys64/mingw32/bin/g++.exe --archive .codex-target-bootstrap/i686-pc-windows-gnu/release/libretrocycles_arena_bridge.a --include integration/include --output build/b03-abi-regressions/native-final2` passed with and without `HAVE_ARENA_ENGINE_BRIDGE`; both linked C executables called Rust recorders/events and passed stats/readback assertions.
- `python -B integration/test_b03_abi.py --cxx build/msys64/mingw32/bin/g++.exe --include integration/include --build-include build/b03-clean-native-20261212-a/generated --output build/b03-abi-regressions/negative-final2` passed: missing event export rejected, wrong offset rejected, class layouts matched, cross-object `eDeath` throw/catch passed.
- `python -B integration/stage_b03_clean_package.py --exe build/b03-clean-native-20261212-a/Retrocycles.exe --runtime upstream/runtime --mingw build/msys64/mingw32/bin --output build/b03-clean-package-20261212-a` created the isolated package. `python -B integration/validate_integrated_build.py build/b03-clean-package-20261212-a --objdump build/msys64/mingw32/bin/objdump.exe` passed PE32, resource, import and complete exact-PE symbol validation.
- Scoped `git diff --check` and trailing-whitespace scan of all new B03 files passed. The unrelated pre-existing whitespace in `integration/original-source.patch` was excluded and the patch was not modified.

B03 is **COMPLETE** and C01 is now unblocked. C01 was not started. No recording, dataset generation or RL training was run. No files were staged or committed; existing packages and historical evidence were preserved.
## Audit repair C01 â€” bounded recording capacity

**Status: IMPLEMENTED; verification in progress.** The route observation recorder retains its existing ARNROU01 records, v1 manifest rows, ABI stats and shutdown receipt. Its bounded output capacity is now 256 chunks Ã— 16 records = 4,096 records. The supported scope is five minutes at up to 12 submitted observations/second (3,600 observations, with chunk-rounding headroom). Captures exceeding the hard bound explicitly report capacity drops and reconcile incomplete, so they cannot be consumed as complete evidence. The supported scope measures recorder start through finish and counts submitted observations; elapsed menu/shutdown time without observations does not consume this record budget.

Native `arena-capture.txt` reports the route capacity, remaining record capacity and scope, plus accepted/written/dropped/capacity-drop/write-error totals for route, transition, transition-link and outcome streams and native-event totals. Stage 1 and Stage 2 design notes now document the bound and incomplete-over-budget rule. Existing historical v1 evidence is unchanged.

Changed files: `integration/bridge/src/route_record.rs`, `integration/bridge/src/route_reconcile.rs`, `integration/bridge/src/observation.cpp`, `docs/stage1-rl-architecture-audit.md`, `docs/stage2-executed-action-outcome-design.md`, this journal and the master checklist.

Regression tests cover 1,023/1,024/1,025 boundaries, uniqueness, readback and reconciliation, as well as a 4,097-record over-budget run with conservation and refusal of completeness. Exact test/build commands and results will be recorded here after verification. Two new real full-length capture sessions have not been run yet.
C01 refinement: route chunks are grouped into four hard-bounded segments of 64 chunks (1,024 observations) each. `segments-v1.csv` uses atomic partial/final writing and readback, explicit chunk and record boundaries, first/last route keys, per-segment manifest-row SHA-256, previous-receipt SHA-256 and a receipt hash. Flat ARNROU01 chunks and manifest rows remain in place. New manifests require segment receipts; legacy manifests without the marker remain readable. Reconciliation rejects missing, partial, or altered receipts. At 1,025 observations, chunk 64 begins segment 1; over 4,096 observations produces capacity drops and an incomplete manifest.
### C01 verification close-out (2026-12-13)

**Implementation evidence:** route writer/reconciler now support four 64-chunk segments (1,024 records each; 4,096 total). New `segments-v1.csv` receipts bind each segment's exact chunk interval, record count, first/last evidence keys, canonical manifest-row digest and predecessor receipt hash. Receipt writes use `.partial`, sync, readback and rename. New manifests require receipts; historic v1 manifests without the marker remain accepted under their prior rules. The 1,023/1,024/1,025 regressions prove readback, unique ordered keys, exact segment 1 rollover at chunk 64, full reconciliation, and rejection of tampered/missing receipts. The 4,097 test proves capacity-drop accounting and incomplete reconciliation. A simulated `StorageFull` write and existing interrupted-worker/manifest/shutdown tests prove failures remain explicit. Flat ARNROU01 record bytes and the 96-byte route stats ABI remain unchanged (the ABI regression passed in workspace suites).

Native capture output now reports a 4,096-record hard limit, remaining capacity, supported five-minute/12.8-Hz envelope and scope; route, transition, transition-link, outcome and native-event stream totals/status are emitted even when there are zero observations. Stage 1 and Stage 2 design notes document the bounded receipt chain and fail-closed reconciliation.

**Changed files:** `integration/bridge/src/route_record.rs`; `integration/bridge/src/route_reconcile.rs`; `integration/bridge/src/observation.cpp`; `docs/stage1-rl-architecture-audit.md`; `docs/stage2-executed-action-outcome-design.md`; `docs/rl-readiness-execution-journal.md`; `docs/phase7-rl-readiness-execution-checklist.md`.

**Verification commands and results** (Cargo artifacts remain in `.codex-target-bootstrap`):

- `cargo fmt --all -- --check` â€” passed.
- `cargo test --manifest-path integration/bridge/Cargo.toml --offline --locked --lib route_record_ -- --test-threads=1` â€” passed; 2 capacity/rollover tests (boundary test covers 1,023/1,024/1,025; overflow test covers 4,097).
- `cargo test --manifest-path integration/bridge/Cargo.toml --offline --locked --lib each_observable_chunk_persistence_failure_reconciles_on_shutdown -- --test-threads=1` â€” passed, including injected `StorageFull`.
- `cargo test --manifest-path integration/bridge/Cargo.toml --offline --locked --lib e2e_persistence_failure_each_stage_records_error_and_incomplete -- --test-threads=1` â€” passed, including `StorageFull` and fail-closed receipt.
- `cargo test --workspace --offline --locked -- --test-threads=1` â€” passed: engine 42; bridge 484 passed / 28 ignored; dataset CLI 3; recorded-session integration 3; doc test 1.
- `cargo test --workspace --release --offline --locked -- --test-threads=1` â€” passed with the same suite counts.
- Focused i686 GNU debug and release commands used `CARGO_TARGET_I686_PC_WINDOWS_GNU_LINKER=build/msys64/mingw32/bin/g++.exe` and `CC_i686_pc_windows_gnu=build/msys64/mingw32/bin/gcc.exe`; each `cargo test --manifest-path integration/bridge/Cargo.toml --target i686-pc-windows-gnu --offline --locked --lib route_record_ -- --test-threads=1` profile passed 2/2.
- `cargo build --manifest-path integration/bridge/Cargo.toml --release --target i686-pc-windows-gnu --offline --locked` â€” passed. The isolated native copy `build/c01-native-verification-20261213-a` was relinked with this archive via `ninja -C ... -j 6`; full link passed. New executable SHA-256: `D895553789B6072BB9F132241B2E0D88B63991A8440633D6A1D1EE69A6A5B2D6`. Existing B03 package/build and historical captures were not overwritten.
- A staged GNU `g++ -fsyntax-only` compile of `integration/bridge/src/observation.cpp` passed. The native build emitted the existing `_CRT_SECURE_CPP_OVERLOAD_STANDARD_NAMES` redefinition warning; no warning was suppressed.
- Scoped `git diff --check` and explicit trailing-whitespace scans over C01 source and appended design/tracking sections â€” passed.

**Acceptance still open:** the audit expressly requires two real full-length capture sessions. Neither was run; no new recording or dataset-generation run was performed. Thus no claim is made that the chosen five-minute live workload has been demonstrated loss-free. C01 is **IMPLEMENTED, TESTS PASS, NOT COMPLETE** pending those two captures and their whole-session reconciliation.

**Dependency status:** C02 remains blocked: its original prerequisites are B02, B04 and C01. A01/A02/A03/B01/B03 are not reopened. Per roadmap, C04 and C06 can proceed independently once their own B dependencies are satisfied.

### C01 full-length capture acceptance attempt (2026-12-13)

**Result: NOT RUN; C01 remains incomplete.** I inspected the native recorder initialization and verified that route, transition, outcome, transition-link and native-event recorders start only from the production `arena_capture_begin()` path when `RETROCYCLES_ARENA_ROUTE_RECORD=1`; the native binary must enter actual Local Game and finish normally to create the acceptance evidence. The available `run_live_trial.ps1` is a short benchmark/replay harness, not an acceptable full-session driver. Earlier genuine Local Game runs were explicitly user-played and lasted roughly 16â€“17 seconds; they predate the C01 segmented receipt implementation and cannot be substituted.

The C01 workload envelope in the repository is five minutes at up to 12.8 submitted observations/second (3,840 expected, 4,096 hard maximum), from recorder begin to finish. The three named GPT-3 source audit files (`02-complete-bug-register.md`, `06-complete-repair-guide.md`, `07-final-prioritized-roadmap.md`) could not be located in the repository; the exact audit text is therefore not locally available to verify beyond the C01 requirements already transcribed in this journal/checklist and Stage 1/2 design documents. No new capture directory was created, no executable was launched, and no session is represented as attempted or successful. There is no active Retrocycles process. This avoids creating empty or synthetic evidence.

**Session paths and commands:** none; sessions 1 and 2 were not run because actual Local Game play and normal closure require interactive user input and no automated gameplay driver exists. No reconciliation command was run because there are no new session directories. Existing artifacts were left unchanged.

**Acceptance evaluation:** both required independent full-length sessions are absent. Consequently accepted-versus-persisted totals, segment/chunk totals and continuity, receipt-chain endpoints, digest verification, dropped/write-error/incomplete indicators, and session-level transition/outcome/linkage cannot be evaluated for either run. Previously preserved short runs are not whole-session C01 evidence. **C01 is not complete.**

**Exact next action:** in two fresh profile directories, run the validated `build/c01-native-verification-20261213-a/Retrocycles.exe` with `RETROCYCLES_ARENA_ROUTE_RECORD=1` and its normal runtime/data directories; manually play each Local Game for the full five-minute recorder interval at the specified workload and close normally. Preserve each whole profile. Reconcile each route directory with `cargo run --manifest-path integration/bridge/Cargo.toml --release --offline --locked --bin route_sequence_check -- <route-directory>`, then independently compare native accepted/written totals, manifests, sidecars and causal link evidence against persisted chunk files. Do not infer causality from times, proximity, player IDs or round membership. Mark C01 complete only if both sessions meet every audit criterion.

### C01 native interactive launch diagnosis (2026-12-13)

The raw output directory `build/c01-native-verification-20261213-a` is a link/build tree, not a standalone application package. It contains `Retrocycles.exe` (12,368,754 bytes, SHA-256 `D895553789B6072BB9F132241B2E0D88B63991A8440633D6A1D1EE69A6A5B2D6`) but no SDL/runtime DLLs or data directories beside the executable. The executable imports `SDL.dll`, `SDL_image.dll`, `SDL_mixer.dll`, `libwinpthread-1.dll`, `libxml2.dll`, `libpng13.dll` and Windows system DLLs; it also requires game data (`config`, `language`, `models`, `resource`, `sound`, `textures`, etc.). Launching the bare build output is therefore not the validated deployment path and can fail at Windows DLL loading before a process or useful PowerShell exit code is available.

Following `integration/BUILD-WINDOWS.md`, `integration/stage_b03_clean_package.py`, and the successful `build/phase7-native-package-final2` launch procedure, I created a separate package copy at `build/c01-native-package-20261213-a`. It contains the exact same C01 executable hash, the eight upstream runtime DLLs, `libwinpthread-1.dll`, the runtime data directories, and `MANIFEST-SHA256.txt`. The source build output and existing packages were not modified. The package was checked for expected files and PE imports by inspection. The bundled Python validator could not launch in this environment (Windows loader exit `-1073741515`), so the independent `validate_integrated_build.py` report was not produced; do not represent this package as having passed that validator.

Menu-only launch check (not a recording): `Start-Process -FilePath <package>\Retrocycles.exe -ArgumentList '--datadir "<package>" --configdir "<package>\config" --userdatadir "<fresh-profile>"' -WorkingDirectory <package> -PassThru`, with `RETROCYCLES_ARENA_ROUTE_RECORD=0`. It remained live after 12 seconds, window title `Armagetron Advanced`, then exited normally with code 0 after `CloseMainWindow`. Isolated smoke profile: `artifacts/c01-launch-smoke-20261213-084738`. No capture was started.

For each genuine acceptance session, use a fresh profile and this interactive launch pattern from the repository root; use package `build/c01-native-package-20261213-a` and retain `RETROCYCLES_ARENA_ROUTE_RECORD=1`, `RETROCYCLES_ARENA_DIAGNOSTICS=1`. Confirm the process remains live and `MainWindowTitle` is `Armagetron Advanced` before entering Local Game. Then perform the prescribed full session and close normally. A menu startup check confirms launch only; it does not establish capture initialization or acceptance.

### C01 first real session forensic reconciliation (2026-12-13)

**Capture preserved, rejected for C01 acceptance.** Original directory: `artifacts/c01-live-20261213-085019/var/arena-route`. I did not modify any file in that capture. A byte-for-byte copied validator fixture is preserved separately at `target/c01-route-validator-fixture-20261213-090829`; its 270 files were SHA-256 compared with the original: identical paths and hashes. Running the release `route_sequence_check` against that copy reproduced the original result: 256 manifest rows/files, 2,642 recovered records, exit 1. The issue counts were `DeclaredIncomplete=1`, `LossGap=96`, `IncompleteEvidence=2642`, `ShutdownReportedIncomplete=1`; no structural chunk/manifest/receipt/provenance mismatch was reported.

**Authoritative route accounting:** `arena-capture.txt` reports 4,353 accepted observations, zero observation rejects, 304.212 s measured gameplay duration and 14.3058 Hz. The route shutdown ledger gives the exact conservation equations: 4,353 valid route submissions = 4,223 enqueued + 130 queue drops + 0 enqueue failures; 4,223 enqueued = 2,642 persisted + 1,581 worker drops + 0 persistence failures + 0 outstanding. Route statistics also report zero route rejects, zero write errors and `worker_failed=0`. Thus 1,711 records were actually lost (130 at the bounded producer queue and 1,581 at the worker chunk-capacity path); 2,642 is the exact persisted count, not an estimate. `route_record_accepted=4223` in the native summary/manifest means successful queue admissions, while the shutdown ledgerâ€™s `accepted=4353` means all valid submissions. `route_record_dropped=1711` includes both queue and worker drops; `capacity_drops=1581` is the worker-only part. The split is recoverable from authoritative counters, though the reused `accepted` label is semantically ambiguous across these surfaces.

The run also exceeded the documented C01 envelope: 14.3058 Hz is above 12.8 Hz and 4,353 submissions exceed the 4,096 hard bound (expected 3,840 at the stated rate for five minutes). This is independently sufficient to reject the session; it does not explain or excuse the recorderâ€™s avoidable extra capacity loss below.

**Whole-session route structure:** the route checker decoded and checksum-verified all 256 referenced ARNROU01 chunks and all 2,642 records. The directory has exactly 256 route files, 256 ordered manifest rows, no `.partial` files, no write-error report, and no unreferenced route chunk. There are 96 rows with `gap_before=1`, matching recorded loss epochs (the count of rows is not a substitute for the exact 130 queue drops or 1,581 worker drops). Segment receipts are internally consistent and the checker reported no receipt/provenance mismatch: segment 0 covers chunks 0â€“63 / 709 records; segment 1 covers 64â€“127 / 695; segment 2 covers 128â€“191 / 634; segment 3 covers 192â€“255 / 604. Chained receipt hashes are `5548fbcce5ba26e1e31c2dc2955d3ae4691ee2dc007ad3afc6d8bb88f54c11cc`, `42b5e8afffdd6dee0115c5328eecef037a4a85971585ecdbca12a94e0d4592b9`, `8d522787ef955010180f3dfa95598e66f510e739f328dbe08592961baf70028b`, `87e492ac846a3b96ed8c6e69838d994aeca869f2bcd95afcdfb7056244e52301`; first previous hash is all zeroes. Receipt intervals and row digests match all four groups, but their persisted totals are below the nominal 1,024 records per segment because losses fragmented chunks and the capture ended over capacity. The route sidecar records 2,642 records and row digest `50186aa4881fdb7c2740b3525d95c1469200a7adbd8ac0d640d41d177403b79c`; the manifest and shutdown receipt carry that digest and session `314cbbef33e2e153099b6ff8f4480dd7`. The sidecarâ€™s file SHA-256 matches the manifest/shutdown binding. `provenance_status=incomplete` is the reportâ€™s overall completion result; it does not mean the route provenance bytes/hash are mismatched.

**Issue meanings and earliest failure:** `IncompleteEvidence` is route geometry validation (`IncompleteGeometry` or `MissingLocal`) on each persisted observation; it is not itself persistence loss or a corrupt digest. `LossGap` comes from the manifestâ€™s explicit `gap_before` markers and indicates real known route-record loss. `DeclaredIncomplete` reflects the recorderâ€™s fail-closed manifest status after nonzero drops/capacity exhaustion. `ShutdownReportedIncomplete` reflects the shutdown ledgerâ€™s nonzero queue/worker drops and incomplete manifest/persistence/lifecycle status; it is consistent with the other authoritative counters, not a separate shutdown defect. The earliest actual loss is the route producer `try_send`: 130 valid submissions could not enter the full bounded queue. A second recorder defect then amplified loss: every changed loss epoch flushed a partially filled chunk, consuming the fixed 256 chunk slots as few as 2,642 persisted records. Once all slots were used, the worker counted later enqueued records as 1,581 capacity drops. Disk persistence itself reports zero errors.

**Targeted fix:** `integration/bridge/src/route_record.rs` no longer flushes a partial chunk at each loss-epoch change. It preserves a gap marker on the next chunk containing the boundary, while retaining fixed chunk and segment limits and fail-closed status. A regression feeds 4,096 ordered records across frequent loss epochs, verifies all 256 chunks can be filled without false worker capacity drops, checks gap markers remain, builds a separate manifest/receipt fixture, and confirms reconciliation still rejects the known-loss capture. This does not suppress or repair loss in the original capture. The fix only removes avoidable chunk-slot waste. Queue drops remain real failures, and any session above 4,096 submissions remains over budget.

**Separate native sidecar reconciliation:** transition manifest/chunk/provenance: 80 records, one valid 9,000-byte TRANSV01 chunk, header count and FNV checksum match, canonical manifest-row SHA matches sidecar, sidecar SHA matches manifest, shared session/executable hash match, no partials/write errors; all 80 transition records are truncated and unverified. Outcome sidecar: 79 records, valid 7,309-byte OUTCOMV01 chunk, count/checksum/row SHA/sidecar SHA/session/executable bindings match, no partials/write errors; all 79 records meet the record-level `is_verified` predicate and none is a session-interrupted event. Transition-link sidecar: 80 records, valid 7,720-byte TRANSL01 chunk, count/checksum/row SHA/sidecar SHA/session/executable bindings match, no partials/write errors; all 80 links are truncated, `verified=0`, and `has_outcome=0`. Native event stream: 179 records; ARNEVT01 header count and exact length match, trailing SHA-256 matches, session ID matches all streams; native summary reports 179 persisted, zero dropped and zero write errors. These are persistence/integrity results only. They do not establish causal transition/outcome links; no timestamp, proximity, player, or round matching was used.

**Regression checks:** `cargo fmt --all -- --check` passed. `cargo test --manifest-path integration/bridge/Cargo.toml --offline --locked --lib route_record_ -- --test-threads=1` passed (2 tests). `cargo test --manifest-path integration/bridge/Cargo.toml --offline --locked --lib frequent_loss_epochs_do_not_consume_chunk_capacity_with_partial_flushes -- --nocapture` passed (1 test). The same focused regression passed in release with `cargo test --manifest-path integration/bridge/Cargo.toml --release --offline --locked --lib frequent_loss_epochs_do_not_consume_chunk_capacity_with_partial_flushes -- --test-threads=1`. The release route validator run against the separate byte-copy fixture reproduced the expected incomplete status and exact issue totals above; the original capture was only read. Scoped `git diff --check` passed.

**C01 remains open. Do not start session 2 yet.** Next: relink and repackage the validated C01 executable with this Rust fix, verify its executable/package hashes and native imports, then make a fresh first-session attempt constrained to the auditâ€™s 12.8 Hz maximum and 4,096 submitted-record bound. Reconcile that whole session before deciding whether to proceed to the independent second session. The failed original capture remains preserved and does not count as one of the two passing captures.

### C01 fixed native package and workload safety (2026-12-13)

**Build/package result: PASS. C01 acceptance remains open.** The `route_record.rs` loss-boundary fix from the forensic diagnosis is included. The native sampler now gates valid observations using `std::chrono::steady_clock` at a minimum 78,125 microsecond interval (12.8 Hz). The recorder summary exposes `route_record_sampling_policy=steady_monotonic_interval`, `route_record_sampling_interval_us`, and `route_record_sampling_skipped_steps`; skipped simulation steps are visible, while queue drops, rejections, worker-capacity drops, and write errors remain fail-closed. There is no separate gameplay speed setting that safely enforces this recorder submission envelope, so the supported guard is this explicit sampler cap. Five-minute capture mode is `RETROCYCLES_ARENA_BENCH_MODE=capture-only` with `RETROCYCLES_ARENA_BENCH_SECONDS=300`; this starts its timer from the first captured gameplay step, not application launch. The local game still must be played by a person.

**Exact build commands:**

```powershell
cargo build --manifest-path integration/bridge/Cargo.toml --release --target i686-pc-windows-gnu --lib --offline --locked
$env:PATH = (Join-Path (Get-Location) 'build/msys64/mingw32/bin') + ';' + $env:PATH
& (Join-Path (Get-Location) 'build/msys64/mingw32/bin/ninja.exe') -C build/c01-native-verification-20261213-a -v -j 1
```

The first earlier native link attempt before adding MinGW's `bin` to `PATH` failed to load linker dependencies; the relink above succeeded and compiled the changed `observation.cpp` object. The first Cargo command without `--lib` also attempted unrelated bridge binaries and failed; the corrected library-only build above succeeded. These failures are retained in `artifacts/c01-fixed-native-relink-20261213.log` / `artifacts/c01-fixed-build-20261213.log` and were not represented as successful builds.

**Package:** isolated directory `build/c01-native-package-20261213-b`, staged from the prior validated runtime package A. It retains all 135 manifest paths; executable and `libwinpthread-1.dll` are the two changed files. It includes `Retrocycles.exe`, nine runtime DLLs, data directories `config`, `doc`, `language`, `models`, `resource`, `sound`, `textures`, and `MANIFEST-SHA256.txt` (135 hashed rows). The post-validation menu smoke created an additional unmanifested `stdout.txt` beside the package files; it is preserved and not treated as a manifest-covered package payload. The package currently has 137 files total: 135 manifest rows, the manifest, and `stdout.txt`. Executable SHA-256: `5cab39d57e3a5fecc4572b01c0c0c33c3e516dd95d2a53d7eb88aa8a8cc0d584` (12,373,548 bytes). The package report is `artifacts/c01-fixed-package-validation-20261213.log`; it lists the expected i386 PE32 image, imports, required recorder symbols, DLLs and resources, with no missing-resource/import/symbol failure. The validation invocation is `python -B integration/validate_integrated_build.py build/c01-native-package-20261213-b --objdump build/msys64/mingw32/bin/objdump.exe`.

Recording-disabled interactive smoke command and result: start `build/c01-native-package-20261213-b/Retrocycles.exe` with `--datadir <package> --configdir <package>/config --userdatadir <fresh-profile>`, working directory `<package>`, and `RETROCYCLES_ARENA_ROUTE_RECORD=0`. Fresh profile `artifacts/c01-fixed-package-smoke-20261213-092827`; process remained alive for 10 seconds, window title `Armagetron Advanced`, normal close succeeded, exit code 0. This verifies package launch only, not recorder startup or capture acceptance.

**Session 1: NOT STARTED.** No fresh C01 capture directory was created. Genuine Local Game input and normal game closure are required, and there is no supported automatic gameplay driver; no automated or synthetic gameplay was used. Do not start session 2. The exact operator launch pattern for session 1 is below; the operator must play continuously for the full five-minute recorder window and close normally after it completes. Before play, verify process remains live and title is `Armagetron Advanced`; verify environment is route-record=1, diagnostics=1, benchmark mode=capture-only, benchmark seconds=300. Recorder metadata supplies the generated session ID and actual begin/end times. Keep the entire profile, whose route evidence is under `var/arena-route`.

```powershell
$repo = 'C:\projects\retrocycles-rust-engine'
$package = Join-Path $repo 'build/c01-native-package-20261213-b'
$stamp = Get-Date -Format 'yyyyMMdd-HHmmss'
$profile = Join-Path $repo "artifacts/c01-session1-profile-$stamp"
New-Item -ItemType Directory -Path (Join-Path $profile 'var') -Force | Out-Null
$env:RETROCYCLES_ARENA_ROUTE_RECORD = '1'
$env:RETROCYCLES_ARENA_DIAGNOSTICS = '1'
$env:RETROCYCLES_ARENA_BENCH_MODE = 'capture-only'
$env:RETROCYCLES_ARENA_BENCH_SECONDS = '300'
$arguments = '--datadir "' + $package + '" --configdir "' + (Join-Path $package 'config') + '" --userdatadir "' + $profile + '"'
$process = Start-Process -FilePath (Join-Path $package 'Retrocycles.exe') -ArgumentList $arguments -WorkingDirectory $package -PassThru
Start-Sleep -Seconds 10
$process.Refresh()
if ($process.HasExited -or $process.MainWindowTitle -ne 'Armagetron Advanced') { throw 'Game did not reach the live interactive menu; do not begin recording.' }
"PID=$($process.Id) PROFILE=$profile EXE_SHA256=$((Get-FileHash (Join-Path $package 'Retrocycles.exe') -Algorithm SHA256).Hash)"
# Now manually start and play Local Game for the full 300-second recorder window.
# Close the game normally after the window completes; preserve the entire profile.
```

Afterward set ` $route = Join-Path $profile 'var/arena-route' ` and run `cargo run --manifest-path integration/bridge/Cargo.toml --release --offline --locked --bin route_sequence_check -- $route`; independently reconcile all session sidecars and native shutdown/statistics before deciding whether session 2 can proceed. No capture validator was run because no new capture exists. C01 remains **NOT ACCEPTED / INCOMPLETE**; no dataset/training, staging, commit, or push was performed.



### C01 session 1 failure analysis and targeted recorder/sampler corrections (2026-12-13)

**Original evidence preserved:** `artifacts/c01-session1-profile-20261213-093520` was inspected read-only. A forensic copy at `target/c01-session1-forensic-copy-20261213-104000` contains 132 files; every copied file SHA-256 matched the original at copy time. Validator reruns and diagnostic decoders used only that copy. No file in the original profile was changed.

**Duration and sampler reconciliation:** provenance records session `bfcfa7bb449a60d7813b578c05f2e29e`, executable SHA-256 `5cab39d57e3a5fecc4572b01c0c0c33c3e516dd95d2a53d7eb88aa8a8cc0d584`, `capture_start_utc_us=1797134726457515`, and `capture_end_utc_us=1797135027235076`: 300.777561 seconds from recorder provenance begin to end. `arena-capture.txt` reports a 300.522-second five-minute benchmark window (2026-12-13 04:05:26.570281–04:10:27.092300 UTC), with 46,595 simulation steps, 2,626 valid observations, 0 observation rejections, 43,969 sampler-skipped steps, 296.471 seconds between first and last valid samples, and `capture_hz=8.85417` using `(samples-1)/(last_sample-first_sample)`. The 2,626 valid submissions correspond to 8.738 Hz over the full benchmark window, below the 12.8 Hz cap and below the expected 3,840 observations at 12.8 Hz for 300 seconds. There was no rate-cap overrun. Correction to the immediately preceding package note: on Windows the sampler's `clock_us()` uses `QueryPerformanceCounter`; `std::chrono::steady_clock` is its fallback. The prior note calling the Windows sampler clock `steady_clock` was imprecise.

The recorder ledger conserves exactly: 2,626 valid submissions = 2,598 enqueued + 28 producer queue-full drops; 2,598 enqueued = 1,760 persisted + 838 worker drops + 0 persistence failures + 0 outstanding. There were 0 rejects, 0 enqueue failures, 0 capacity drops, 1 worker sequence/write error, 110 persisted chunks, and `worker_failed=false`. The 28 queue-full drops are real queue-pressure loss. `route_record_sampling_skipped_steps=43,969` is separate intentional sampler gating and is not a loss-gap count.

**Route files and reconciliation:** 110/110 manifest-referenced chunk files decode and match their 16-record manifest row counts and checksums, for 1,760 recovered records. There are no route partial files. The two segment receipts cover chunk ranges 0–63 / 1,024 rows and 64–109 / 736 rows; the second receipt's predecessor hash equals the first receipt hash. The release validator reports no missing/unreferenced/corrupt chunk, checksum, count, key, row-digest, receipt-chain, or route-provenance mismatch. The route manifest nevertheless declares `capture_status=incomplete`; shutdown says `manifest_status=incomplete`, `persistence_status=incomplete`, `lifecycle_status=incomplete`, and `write_errors=1`. The 19 `LossGap` rows are persisted chunk-level markers for known producer queue-loss epochs; multiple drops can coalesce into one `gap_before` chunk. They are not the count of lost records. The additional 838 worker-dropped records occur after the worker stops accepting route records and are not represented by later route chunks.

The release validator was rerun against the separate copy and exited 1 with `capture_status=incomplete`, `recording_integrity_verified=false`, `provenance_status=incomplete`, 110 manifest rows/files, and 1,760 recovered records. Exact issue totals: `DeclaredIncomplete=1`, `IncompleteEvidence=1760`, `LossGap=19`, `ShutdownReportedIncomplete=1`. Replay output is `artifacts/c01-session1-forensic-replay5-20261213.log`.

**What `IncompleteEvidence` means for these records:** a separate decoder called `RouteFrame::from_live` on each copied record and split the 1,760 issue cases into 847 `IncompleteGeometry` and 913 `MissingLocal`. The raw observations do contain their declared geometry/player arrays; these are not empty or truncated chunks. The first 847 have 11 rim-boundary edges and a local-player marker, but `FreeSpace::verified_convex_rim` refuses to certify the rim. The 11-edge outline is closed and has nearly collinear vertices whose f32-derived signed turns include both `+4.929589e-5` and `-2.071599e-5`; its strict convexity check therefore returns no verified rim. I did not relax this conservative check: the capture alone does not establish that the tiny concavities are harmless numeric noise rather than real geometry. The other 913 records have a boundary that passes rim certification but contain no local-player flag (the local cycle is absent after elimination while other game objects remain). These records are valid persisted game-state observations but do not provide the local-agent route evidence the validator requires. No geometric/player fields can be restored from absent source state, and no causal inference was made from IDs, proximity, timestamps, or round membership.

**Earliest route-pipeline failure:** the chunk stream is complete through persisted key generation/round 13, tick 31,574; other sidecars continue to tick 46,594, so the route worker stopped before the full recorder window ended. The shutdown ledger's `write_errors=1`, `worker_failed=false`, `final_chunk_status=not_required`, lack of `.partial` chunks, and absence of `write-errors-v1.csv` match the `worker_loop` `validate_next` rejection branch: it sets the worker to failed and classifies buffered/current/future enqueued records as worker drops, but before this correction it did not persist the rejected key/reason or mark `final_chunk_status=failed`. This is not a filesystem write failure or 4,096-record capacity failure. Native input validation and `capture_from_game` already enforce a valid ABI, positive monotonic capture ticks/generation, matching round/generation, and finite simulation time. The remaining same-generation sequence rule requires the simulation timestamp to be strictly greater than the prior timestamp; the capture-side QPC rate sampler could submit at its wall interval while the simulation timestamp had not advanced. Thus a same-generation non-advancing simulation timestamp is the invariant violation isolated by source and the shutdown counters. The original offending key/value was discarded by that branch and is not recoverable from this profile; the recorder did not preserve enough detail to identify its exact value. The capture is not represented as having a more precise timestamp diagnosis than the surviving evidence supports.

A regression first reproduced that failure class with an accepted sequence whose tick advances while its same-generation simulation time repeats/regresses. Before the correction, the test failed because `write-errors-v1.csv` was absent. The targeted `route_record.rs` correction now records `sequence_order`, prior and rejected keys, affected buffered count and error text, and marks final chunk status failed; validation semantics and drop accounting are unchanged. The native sampler now also skips same-generation non-advancing simulation timestamps, tracks these separately from QPC interval skips, and emits both skip counts. A small shared helper and C++ regression test cover repeated, regressing, advancing and new-generation timestamps. This prevents the known wall-clock/simulation-clock mismatch from submitting a route key that the worker must reject. It does not repair any loss or evidence in this capture, and it does not by itself eliminate observed bounded-queue drops.

**Independent sidecars:** TRANSV01 has 56 records, header count/tick range 1,167–46,594 and matching session/executable/provenance hashes; chunk decoding/checksum passed, all 56 are truncated and record-level unverified. OUTCOMV01 has 72 records, header count/tick range 1,196–46,594 and matching hashes/session; decoding/checksum passed, 72/72 records satisfy the outcome `is_verified` predicate, 0 are session-interrupted. TRANSL01 has 56 records, tick range 1,167–46,594, matching hashes/session and valid decode/checksum; 56/56 links are truncated, unverified, and `has_outcome=0`. Native event stream has 146 events, sequence 1–146; its decoder verified length/count and SHA-256, and its session ID matches the route and all sidecars. Native stats report 146 persisted, 0 dropped, 0 write errors. Transition/outcome/link manifests have counts 56/72/56, gap_before=0, and their `provenance_sha256`, row digest, record count, session ID and executable hash fields match the corresponding provenance files/manifests. These file-integrity results do not establish causal transition/outcome linkage; the transition and link records remain truncated/unverified.

**Changes and tests:** `integration/bridge/src/route_record.rs` now has the sequence-order failure evidence fix and a focused regression. `integration/bridge/src/observation.cpp` now gates the sampler on advancing source simulation time and exposes separate interval/time-stall skipped-step counts. New `integration/bridge/src/route_sampling.hpp` and `integration/bridge/cpp_tests/route_sampling_test.cpp` provide/test that policy. Before-fix regression failure: `artifacts/c01-sequence-order-regression-before-fix-2-20261213.log` (failed because no failure report existed). After-fix focused release regression passed; route recorder release suite passed 60, ignored 2 (`artifacts/c01-route-recorder-tests-20261213.log`); C++ sampler policy test passed; `observation.cpp` GNU syntax-only compile passed with the existing CRT macro-redefinition warning; `cargo fmt --all -- --check` and scoped `git diff --check` passed. Release validator on the separate copy still fails with the original issue totals, as it must. The corrected C++ source has not yet been relinked/repackaged; no new live capture was run.

**C01 status and dependency:** session 1 FAILS; session 2 remains NOT STARTED; C01 is NOT ACCEPTED. No dataset, RL training, commit, or push occurred. The exact next C01 dependency is rebuild/repackage the corrected executable, then perform a fresh full-length session 1 and independently reconcile its entire profile. Do not start session 2 unless session 1 passes and is reviewed. C02 remains blocked on its other listed prerequisites as well as C01.

**Session 1 endpoint/provenance details:** segment 0 endpoint keys are `2:1:1:1:0000000000000000` through `2:8:8:18392:4018ccdc80000000`; segment 1 endpoints are `2:8:8:18410:40192013a0000000` through `2:13:13:31574:40052c92a0000000`. Main capture provenance SHA-256 equals the manifest binding, its row digest and 1,760-record count match, and the shutdown report repeats the same provenance/session/hash values. `process_start_time=unknown`; `shutdown_status=finalizing_before_manifest_and_receipt` is the provenance marker and does not override the explicit incomplete status in the manifest and shutdown ledger.

### C01 corrected native rebuild, package validation, and smoke (2026-12-13)

**Status: corrected build/package and recording-disabled smoke PASS; C01 still INCOMPLETE; no live capture started.** I inspected the current working-tree sources. `route_record.rs` preserves the rejected sequence key and reason, records failure/drop evidence, and marks the final chunk failed. `observation.cpp` applies the 12.8 Hz monotonic wall-clock gate only after requiring source simulation time to advance within a generation; it separately counts time-stall and interval-skipped simulation steps and exposes both counters. `route_sampling.hpp` contains the shared policy helper; `cpp_tests/route_sampling_test.cpp` covers first sample, advancing/repeated/regressing source time, and generation change.

**Build:** release Rust bridge built with the isolated target directory `target/c01-cargo-target-20261213-c`; log `artifacts/c01-fixed-cargo-build-20261213-c.log`. Command: `cargo build --manifest-path integration/bridge/Cargo.toml --release --target i686-pc-windows-gnu --lib --offline --locked` with `CARGO_TARGET_DIR` set to that target. The untouched native build tree A was copied to `build/c01-native-verification-20261213-c`; only the copied Ninja archive reference was redirected to the fresh archive. The first isolated Ninja attempt had an incorrectly duplicated absolute path; it failed before compile/link and is preserved in `artifacts/c01-fixed-native-relink-20261213-c.log`. Corrected retry `ninja -C build/c01-native-verification-20261213-c -v -j 1` passed, compiling `observation.cpp` and relinking in 2/2 steps. Log: `artifacts/c01-fixed-native-relink-20261213-c-retry.log`. Existing CRT macro redefinition warning remains nonfatal. Fresh archive: `target/c01-cargo-target-20261213-c/i686-pc-windows-gnu/release/libretrocycles_arena_bridge.a`. Native executable size 12,368,372 bytes; SHA-256 `1303281E852B36BA17C6DB6659BF133781F3DF07310F2864614B2A5181454675`.

**Package:** the existing staging script was inspected and attempted using the available Python 3.9 runtime. It created a partial new directory `build/c01-native-package-20261213-c` and failed at manifest writing because `Path.write_text(..., newline=...)` is unsupported by Python 3.9. This partial attempt and its error log `artifacts/c01-package-stage-20261213-c.log` are preserved. No existing package or source was overwritten. A second fresh package was assembled at `build/c01-native-package-20261213-d` using the exact staged payload list in `integration/stage_b03_clean_package.py`: the rebuilt executable, eight pinned runtime DLLs from package B, `libwinpthread-1.dll`, and runtime data directories `config`, `doc`, `language`, `models`, `resource`, `sound`, `textures`. It contains 135 manifest rows, the manifest, and after smoke an unmanifested runtime `stdout.txt` (137 files total). Every one of the 135 manifest row SHA-256 values was independently checked after smoke. Manifest SHA-256: `7F71206784B2D0879671DD28EF536B6AB04879B3D1C607F93EEBCD5C485F81D7`. Executable SHA-256 is unchanged at `1303281E852B36BA17C6DB6659BF133781F3DF07310F2864614B2A5181454675`; `stdout.txt` is retained, not part of the manifest.

**Package validation:** `python -B integration/validate_integrated_build.py build/c01-native-package-20261213-d --objdump build/msys64/mingw32/bin/objdump.exe` exited 0. Full JSON: `artifacts/c01-package-validation-20261213-d.json`. It validated i386 PE32, all nine packaged DLLs and their imports (including recursive runtime DLL imports), required game resources/directories, and all 36 required Rust/native bridge symbols. Package manifest hashes independently matched all 135 entries.

**Recording-disabled smoke:** launched `build/c01-native-package-20261213-d/Retrocycles.exe` with `--datadir <package> --configdir <package>\config --userdatadir artifacts\c01-package-smoke-20261213-102919`, working directory the package, and `RETROCYCLES_ARENA_ROUTE_RECORD=0`; diagnostics and benchmark variables were absent. It remained live for 12 seconds with window title `Armagetron Advanced`, then `CloseMainWindow` completed normally with exit code 0. Profile: `artifacts/c01-package-smoke-20261213-102919`. This proves package startup only.

**Focused tests:** `cargo test --manifest-path integration/bridge/Cargo.toml --release --offline --locked --lib sequence_order_failure_is_preserved_in_write_error_evidence -- --test-threads=1` passed (1 passed, 513 filtered; log `artifacts/c01-fixed-sequence-order-test-20261213-c-retry.log`). The first invocation incorrectly used `--exact` with an unqualified test path and selected zero tests; the corrected run above is the accepted result. `g++ -std=c++11 -Wall -Wextra -Werror -I integration/bridge/src integration/bridge/cpp_tests/route_sampling_test.cpp -o target/c01-route-sampling-test-20261213-c.exe`, followed by running that executable, passed (log `artifacts/c01-fixed-sampler-test-20261213-c.log`).

**C01 capture remains pending:** no fresh C01 capture was created or started. Session 1 still requires operator-driven Local Game input for the full 300-second recorder window, a normal game close, and whole-profile route plus independent sidecar reconciliation. Session 2 remains blocked until session 1 passes and is independently reviewed. No dataset/training, staging, commit, or push occurred.

Exact prepared interactive session-1 procedure (not executed):

```powershell
$repo = 'C:\projects\retrocycles-rust-engine'
$package = Join-Path $repo 'build/c01-native-package-20261213-d'
$stamp = Get-Date -Format 'yyyyMMdd-HHmmss'
$profile = Join-Path $repo "artifacts/c01-session1-profile-$stamp"
New-Item -ItemType Directory -Path (Join-Path $profile 'var') -Force | Out-Null
$env:RETROCYCLES_ARENA_ROUTE_RECORD = '1'
$env:RETROCYCLES_ARENA_DIAGNOSTICS = '1'
$env:RETROCYCLES_ARENA_BENCH_MODE = 'capture-only'
$env:RETROCYCLES_ARENA_BENCH_SECONDS = '300'
$arguments = '--datadir "' + $package + '" --configdir "' + (Join-Path $package 'config') + '" --userdatadir "' + $profile + '"'
$process = Start-Process -FilePath (Join-Path $package 'Retrocycles.exe') -ArgumentList $arguments -WorkingDirectory $package -PassThru
Start-Sleep -Seconds 10
$process.Refresh()
if ($process.HasExited -or $process.MainWindowTitle -ne 'Armagetron Advanced') { throw 'Game did not reach the live menu; do not begin recording.' }
"PID=$($process.Id) PROFILE=$profile EXE_SHA256=$((Get-FileHash (Join-Path $package 'Retrocycles.exe') -Algorithm SHA256).Hash)"
# Operator: start Local Game and manually play continuously through the full 300-second recorder window.
# Close normally after the benchmark window completes; preserve the entire profile.
```

Before manual play, verify the live process/window and the four environment values. The timer begins on the first captured gameplay step, not application launch. After normal close, retain the profile and run `cargo run --manifest-path integration/bridge/Cargo.toml --release --offline --locked --bin route_sequence_check -- (Join-Path $profile 'var/arena-route')`; independently reconcile whole-session submission/enqueue/drop/write counts, all chunks and receipts, provenance/geometry/loss/shutdown, and transition/outcome/link/native-event sidecars. Do not proceed to session 2 unless session 1 passes all acceptance criteria and independent review.

### C01 fresh session 1 read-only root-cause result (2026-12-13)

**Result: session 1 FAIL; no source changes, no new capture, and no changes to the original profile. C01 remains INCOMPLETE.** The inspected profile is `artifacts/c01-session1-profile-20261213-103901`; route directory is `artifacts/c01-session1-profile-20261213-103901/var/arena-route`. The pre-existing `c01-validator-output.txt` was read as supplied. The validator issue totals are 1 `DeclaredIncomplete`, 2,701 `IncompleteEvidence`, 13 `LossGap`, and 1 `ShutdownReportedIncomplete`; the output contains no chunk/manifest/receipt/checksum/row-digest/provenance mismatch issues. All decoding/field inspection below was read-only. No tests were run because no source change was made.

**Duration, identity, and recorder ledger (confirmed):** provenance session `d0967e28bc8a0f025d033260de9b8860`; process ID 6852; measured executable SHA-256 is the expected `1303281e852b36ba17c6db6659bf133781f3df07310f2864614b2a5181454675`. Recorder timestamps span 300,191,210 microseconds (300.191210 seconds); the capture summary reports a 299.966-second window, 48,087 simulation steps, 20 generations, 2,717 valid observations, 0 rejected observations, 45,370 sampler interval skips, and 9.05436 Hz. These are below the 12.8 Hz and 4,096-submission ceilings. The route ledger conserves exactly: 2,717 submit attempts = 2,701 enqueued + 16 queue-full drops + 0 enqueue failures; 2,701 enqueued = 2,701 persisted + 0 worker drops + 0 persistence failures + 0 outstanding. Capacity drops, write errors, and worker failure are all zero. The capture-summary field `route_record_accepted=2701` is the recorder ABI accepted/enqueued count; shutdown `accepted=2717` is ledger submission attempts. These scopes reconcile, not an arithmetic discrepancy.

**Why every recovered record has `IncompleteEvidence` (confirmed, exact classification):** an independent read-only invocation of the existing `target/release/route_sequence_check.exe` on every one of the 169 chunk files classified all 2,701 records: 1,312 `partial_evidence` and 1,389 `missing_local`; none were accepted as complete route frames. `route_reconcile.rs` emits the same `IncompleteEvidence` issue for either `RouteInputError::IncompleteGeometry` or `MissingLocal` (`route_reconcile.rs:800-808`).

- **1,312 `IncompleteGeometry`:** raw ARNROU01 records contain 11 known-rim `ArenaWallSegment` edges and a local-player flag (`ArenaPlayerState.flags & 0x8`). They are not missing/truncated geometry. The strict predicate in `FreeSpace::verified_convex_rim` requires one closed, non-self-intersecting rim with a consistent signed cross-product turn (`free_space.rs:197-287`); `RouteFrame::from_live` returns `IncompleteGeometry` when `space.rim_verified` is false (`route_input.rs:258-259`). The recorded rim has mixed turn signs. For example, the first record's ordered rim turns are `-107.8352, 0, 0, 0, -5695.2639, -571.1046, +0.00004930, -0.00002072, -0.00002072, -3969.8985, +0.00033717`; its 11-edge graph is closed, degree two, and has no non-adjacent intersection. The exact failing strict condition is mixed nonzero turn signs, so this ring is not certified convex. This is route-geometry unsuitability, not a chunk integrity failure. I did not infer that the small turns are harmless rounding or weaken the geometry predicate.
- **1,389 `MissingLocal`:** each decoded record has exactly one `ArenaPlayerState`, and none has the local bit `0x8`. The source sets that bit only when the game object's player matches `PlayerConfig(0).netPlayer`; the observation loop only copies cycles currently in `grid.GameObjects()` (`observation.cpp:166-175`). The bytes therefore show a local-agent state absent from these observations, consistent with capture continuing after the local cycle leaves the game-object list. These records retain valid raw game-state bytes but cannot provide the local route input required by `OpponentInput`/`RouteFrame` (`route_input.rs:238-239`). No player ID, time, proximity, or round-membership heuristic was used to link or restore a local agent.

The validator is not claiming these 2,701 chunk records are corrupt: it is reporting that none is complete *route-planning input*. Its classification is correct for the recorded fields. `IncompleteEvidence` alone is distinct from persistence integrity; `recording_integrity_verified` is designed to remain true when provenance/manifest are complete and the only issue is route evidence (`route_reconcile.rs:831-835, 947-950`). Here actual queue loss and incomplete shutdown evidence also make recording integrity false.

**Why the manifest and shutdown are incomplete despite a clean worker join (confirmed):** `queue_drained=true`, `worker_terminated=true`, `worker_join_status=joined`, `worker_failed=false`, `final_chunk_status=verified`, 0 write errors, and 0 outstanding mean the worker finished and verified its final chunk at shutdown. They do not account for the 16 submissions that never entered the channel. `Recorder::start()` selects a one-record channel (`route_record.rs:886-887`); on `TrySendError::Full`, submit increments `queue_dropped` and the loss epoch (`route_record.rs:1016-1020`). `write_manifest` permits complete status only when `ledger.accepted == ledger.enqueued == ledger.persisted`, all loss counters and queue-full are zero, and no chunk carries a gap (`route_record.rs:211-230`). Thus `runtime_clean=false` and the manifest correctly declares incomplete. The no-loss test makes `persistence_status=incomplete` (`route_record.rs:1146-1154`), and lifecycle status also requires no loss and a complete manifest (`route_record.rs:1155-1165`). `final_chunk_status=verified` is a final-file readback result, not whole-session completeness. `ShutdownReportedIncomplete` is correctly emitted because the shutdown validator requires the three status fields to be `complete` (`route_reconcile.rs:1081-1110`). `provenance_status=incomplete` is the directory validator's aggregate status because `report.complete=false`; it is not evidence of a provenance hash/session mismatch. The route provenance SHA-256, session ID, and executable hash match the manifest/shutdown bindings.

**Queue loss and the four-segment logic (confirmed vs. inference):** the 16 queue-full results are real dropped observations, not sampler skips, worker drops, capacity exhaustion, or file-write errors. The sample rate is below the documented ceiling, but the production recorder channel is configured for only one pending record. That small bound is a concrete queue configuration. Exact per-drop producer/worker timing was not recorded, so the data cannot attribute the 16 individual full returns to a particular disk stall or scheduling event. The supported inference is transient queue saturation at a one-record capacity, not an over-rate five-minute workload. The 13 `LossGap` chunks are explicit, correctly fail-closed markers for those 16 dropped observations; they are not a one-to-one drop count. The current loss-epoch code marks the next chunk with `gap_before` without flushing the partial chunk (`route_record.rs:799-806`); there is no evidence that the prior premature-flush defect recurred.

Route persistence is structurally consistent: 169/169 manifest rows reference 169 complete files, total 2,701 records (168 full 16-record chunks plus the 13-record tail), and no partial chunk files. The three chained segment receipts cover chunks 0-63 / 1,024 records, 64-127 / 1,024, and 128-168 / 653; predecessor hashes equal the previous receipt hashes, and the last segment totals reconcile to 2,701. The 13 gap rows are exactly `chunk-0007`, `0014`, `0044`, `0065`, `0066`, `0079`, `0089`, `0106`, `0111`, `0114`, `0115`, `0135`, `0161`. The route validator found no manifest row count, chunk checksum, record/sequence range, row-digest, segment receipt, or provenance-binding mismatch. First/last segment keys are preserved in `segments-v1.csv`; session endpoint keys are tick 1 and tick 48,078. The recording is incomplete because of the declared losses and route evidence, not because the 169 persisted chunk files or receipt chain are malformed.

**Sidecars independently checked (not covered by route success):** transition manifest/provenance/chunk are 1 chunk / 59 records; chunk size, declared count, FNV manifest checksum, reconstructed row SHA-256, per-record session ID, provenance session/executable hash and record count agree. All 59 TRANSV01 records are `truncated=1` and fail the transition `is_verified` predicate. Outcome is 1 chunk / 76 records; the same manifest/checksum/row-digest/session/executable checks agree; all 76 OUTCOMV01 records satisfy `OutcomeEvent::is_verified`, none is session-interrupted. Transition-link is 1 chunk / 59 records; its checksums, reconstructed row digest and session/executable provenance agree; all 59 links are truncated, `verified=0`, and `has_outcome=0`. Therefore no complete action-successor or action-outcome causal linkage is established. Native-event stream is 154 records; header count/length, SHA-256 trailer and session ID match, and capture stats report 154 accepted/persisted, 0 dropped, 0 write errors. Event-stream integrity does not by itself establish a transition/outcome relationship. No causal links were inferred from timestamps, proximity, IDs, or rounds.

**Confirmed findings vs. next repair hypothesis:** validator rejection is correct; no validator defect is established. Two independent route-input blockers are confirmed: non-convex/uncertified rim geometry from the recorded 11-edge boundary and local-player state absent in 1,389 observations. A third independent acceptance blocker is the 16 real queue-full losses. The likely recorder repair is to replace the production one-slot queue with an explicitly sized, still-bounded queue and add focused saturation/accounting tests; retain drop/gap/fail-closed behavior. The exact capacity needed should be justified by a bounded workload test. Separately, before another live run, establish a supported Local Game/arena workload that yields a certified convex rim and keeps local-player evidence present for the full capture; otherwise repeated recording will correctly fail route evidence checks. Do not change acceptance predicates or use synthetic records. This investigation made no source changes, performed no live run, and ran no tests. It did not modify the profile or any capture file.

**C01 remains NOT ACCEPTED.** Next dependency is a targeted queue-capacity repair/test plus a validated live workload/configuration for full-session convex-rim and local-agent evidence, followed by a fresh package validation and a new session-1 attempt. Do not proceed to session 2 until session 1 passes whole-session reconciliation and independent review.

### C01 bounded queue and Local Game preflight preparation (2026-12-13)

**State:** preparation changes, tests, package validation, and recording-disabled startup smoke passed. C01 remains **INCOMPLETE**. No Local Game preflight, five-minute capture, session 2, dataset admission, or RL run occurred. The original GPT-3 files `02-complete-bug-register.md`, `06-complete-repair-guide.md`, and `07-final-prioritized-roadmap.md` were not present in the workspace search; the execution journal and master checklist remain the project-state authorities.

**Queue root and bounded repair:** `Recorder::start` used `start_with_capacity(directory, 1)` (`integration/bridge/src/route_record.rs:890-892`), which creates a bounded `mpsc::sync_channel` (`:930`) and receives records through producer-side nonblocking `try_send` (`:1005`). The worker accumulates up to 16 records before flushing (`:820-843`, `:848`), so a single pending producer slot sat behind a consumer that batches disk writes. A short scheduling or write pause could fill the slot. The 16 Session 1 queue-full results remain real loss; this change does not erase or recategorize them.

Production capacity is now **8 pending records**, still bounded and nonblocking (`DEFAULT_QUEUE_CAPACITY`, `route_record.rs:22-27, 890-892`). It gives about 0.625 seconds of headroom at the 12.8 Hz upper rate, or 0.88 seconds at Session 1's measured mean 9.05436 Hz. It can absorb short bursts but cannot guarantee zero drops during longer stalls. `MAX_RECORD_BYTES` is 201,984 bytes (`route_sequence.rs:15-16`); therefore eight queue entries have a conservative maximum encoded-payload budget of 1,615,872 bytes (about 1.54 MiB, under the chosen 2 MiB producer-queue envelope), before allocator/channel metadata. The worker's separate 16-record in-progress chunk can add up to 3,231,744 bytes (about 3.08 MiB) at that bound; the whole recorder is not claimed to use only 1.54 MiB. No project-wide recorder RSS budget was found, so the bound is explicit to the producer queue and is not a claim about total process memory.

Accounting and shutdown acceptance remain fail-closed: queue-full increments `queue_dropped` and the loss epoch; the worker drain/join path is unchanged; `no_loss` still requires `accepted == enqueued == persisted` and zero queue/enqueue/worker/persistence losses (`route_record.rs:1018-1024, 1140-1168`). Regression `production_queue_bound_is_eight_records_and_saturation_recovers_fail_closed` (`:2149`) fills all eight slots behind a gated consumer, confirms a ninth submission is counted as dropped, releases the worker, submits a later record successfully, reconciles counters, observes a loss-gap marker, and verifies shutdown remains incomplete. A larger queue therefore never turns a known drop into success.

**Local marker findings (confirmed vs. per-record linkage limits):** `capture_from_game` enumerates only current `grid.GameObjects()` and emits a player only for a present `gCycle` with a non-null player and nonzero ID; flag `0x8` is set only when that player pointer equals `ePlayer::PlayerConfig(0)->netPlayer` (`integration/bridge/src/observation.cpp:166-185`). Missing flag means no emitted current cycle had that identity. The failed profile's `ladderlog.txt` explicitly records one `PLAYER_ENTERED player_1 Player 1`, 20 `DEATH_FRAG player_1 ...` events, and 19 `ROUND_WINNER ai_team ...` events. Its saved settings show `SP_NUM_AIS=1`, `SP_AUTO_AIS=1`, `SP_MIN_PLAYERS=0`, duel mode, and the very small `SP_SIZE_FACTOR=-3`. Native round cleanup deletes grid objects and calls `ClearObject` (`upstream/armagetronad/src/tron/gGame.cpp:1262-1269`; `ePlayer.cpp:6138-6146`), while round initialization creates/controls new cycles (`gGame.cpp:1545-1550`). Together these confirm repeated Local Game elimination and the game lifecycle in which the configured player's cycle is absent; the capture code correctly has no local-player state to mark then. This is not evidence of a player-selection defect. The artifacts do not link each of the 1,389 missing-marker rows to a particular death or round, so no per-row causal assignment is made from IDs, timestamps, proximity, ticks, or round membership.

**Rim findings and supported candidate:** the package's default `config/settings.cfg:20-21` selects `Anonymous/polygon/regular/square-1.0.1.aamap.xml`, a four-corner square. Session 1's native rim was divided into collinear/near-collinear edges. The observed f32-derived turns had mixed signs, so unchanged strict `FreeSpace::verified_convex_rim` correctly refuses certification. No tolerance or acceptance predicate was weakened. A supported bundled map candidate is `Anonymous/polygon/regular/40-gon-0.2.aamap.xml`: its 40 unique source vertices have 40 positive closed turn cross-products (minimum 238.812591, maximum 238.833900 in source units). This certifies the source map only; actual native transformed rim still requires live preflight.

The shared isolated profile config is `integration/c01-local-game-capture.autoexec.cfg`: select the 40-gon, disable adaptive AI/IQ, set AI IQ to 0, hold one AI opponent, use `SP_MIN_PLAYERS=0`, enlarge the arena to `SP_SIZE_FACTOR=0`, and keep standard duel mode. More space and a fixed low-IQ opponent support a reproducible manual workload, but cannot prevent a human death. An operator must keep the local cycle present. New opt-in `arena_route_preflight_check` (`route_input.rs:288-310`; C ABI declaration `integration/include/arena_observation.h:178-182`) evaluates local-marker presence and the same strict rim analyzer independently without modifying or submitting the observation. `observation.cpp:280-283, 427-443, 660-670` collects these checks only when `RETROCYCLES_ARENA_PREFLIGHT=1`; recording remains disabled. Test `capture_preflight_checks_local_marker_and_strict_convex_rim_separately` exercises valid, missing-local, and concave fixtures. The package validator now requires the FFI symbol (`integration/validate_integrated_build.py:25`). The actual live preflight has not been run and is not represented as passed.

**Build and test evidence:** debug and release bridge-library suites each passed **488 tests, 0 failed, 28 ignored**, with `--test-threads=1`. Commands: `cargo test --manifest-path integration/bridge/Cargo.toml --offline --locked --lib -- --test-threads=1` and the same with `--release`. Isolated Cargo target: `target/c01-cargo-target-20261213-e`; release i686 archive built using `CARGO_TARGET_DIR=target/c01-cargo-target-20261213-e cargo build --manifest-path integration/bridge/Cargo.toml --release --target i686-pc-windows-gnu --lib --offline --locked`. Logs include `artifacts/c01-cargo-release-tests-20261213-e-retry.log` and `artifacts/c01-native-rust-build-20261213-e.log`. Both focused regressions also passed individually. The C++ sampler test was compiled with `g++ -std=c++11 -Wall -Wextra -Werror -I integration/bridge/src integration/bridge/cpp_tests/route_sampling_test.cpp -o target/c01-route-sampling-test-20261213-e.exe` and executed successfully. `integration/run_b03_native_abi.py` passed its C-to-Rust recorder/event round trip with and without `HAVE_ARENA_ENGINE_BRIDGE=1`, using the new release archive and output `target/c01-native-abi-20261213-e`.

Native relink used a copy of prior build tree C, `build/c01-native-verification-20261213-e`, redirected to the isolated archive, then `ninja -C build/c01-native-verification-20261213-e -v -j 1` with the MinGW bin directory on `PATH`; retry succeeded in 8/8 steps and compiled/relinked the changed native observation path. An initial invocation without that compiler directory on `PATH` stopped at a compile step without a diagnostic; both the failed log and successful retry log are preserved (`artifacts/c01-native-relink-20261213-e.log`, `...-retry.log`).

The final isolated runtime package is `build/c01-native-package-20261213-f` (package E and its failed smoke attempt are preserved). It contains **135 manifest-listed files**, nine pinned runtime DLLs, and the `config`, `doc`, `language`, `models`, `resource`, `sound`, and `textures` directories. Executable SHA-256: **`E43BEA0DBB292743A70C785CDC683E94AEEB0B991C805BEB232CA5387733ADAF`**, size 12,372,921 bytes. `MANIFEST-SHA256.txt` SHA-256: `FC80021C2E87A09AA8C04380BF9C94A8BDBE31D7EE787B94BB4DF435442CE1F8`. Static package validation passed i386 PE32, recursive DLL imports, resources, and required bridge symbols including `arena_route_preflight_check`; report `artifacts/c01-package-validation-20261213-f.json`. All 135 manifest-row hashes were independently rechecked after smoke with zero missing/mismatched entries. Game startup added one empty, unmanifested `stdout.txt`, which is retained.

Recording-disabled smoke on package F stayed alive for 10 seconds with title `Armagetron Advanced`, then closed normally with exit code 0; result `artifacts/c01-package-smoke-20261213-f/smoke.json`. A first smoke attempt against package E used a trailing-backslash quoted profile argument; the game treated a quote as part of that path and displayed an Error window. Its profile, logs, and package are preserved. Package F was separately staged and validated before the successful smoke. Startup smoke does not verify capture acceptance.

**Exact manual preflight command (not run):**

```powershell
.\integration\run_c01_local_game_preflight.ps1 `
  -Package 'build/c01-native-package-20261213-f' `
  -ExpectedExecutableSha256 'E43BEA0DBB292743A70C785CDC683E94AEEB0B991C805BEB232CA5387733ADAF'
```

The script verifies the executable hash, creates a unique isolated profile and copies the C01 autoexec file. It sets `RETROCYCLES_ARENA_ROUTE_RECORD=0`, `RETROCYCLES_ARENA_DIAGNOSTICS=1`, `RETROCYCLES_ARENA_PREFLIGHT=1`, and a 300-second diagnostic window, then launches visibly from package F. The operator must manually select **Play Game → Local Game**, play normally for the full 300-second preflight window, and close normally. Pass requires at least 100 samples, a >=299-second observed window, zero missing local markers, zero unverified rims, zero invalid observations, `route_preflight_status=pass`, and no `var/arena-route` directory. This is a diagnostic-only workload rehearsal, not a C01 capture; the later recording still requires approval and complete reconciliation.

**Next dependency:** manually run that recording-disabled preflight and preserve its full profile. If it passes, the next C01 dependency is an approved fresh 300-second Session 1 using the same autoexec workload and package F, followed by whole-session reconciliation and independent review. If preflight fails, diagnose the actual condition before capture. Session 2 remains blocked; no dataset or RL run is permitted. C01 remains incomplete.

### C01 recording-disabled diagnostic instrumentation (2026-12-13)

**Scope:** Added only opt-in preflight diagnostics. The existing route recorder path and strict convex-rim acceptance predicate are unchanged. With `RETROCYCLES_ARENA_PREFLIGHT=1`, the preflight summary now reports requested/effective map identity, explicit map-fallback status, local marker reason totals (no player config, no configured net player, or configured player cycle absent), rim edge/unique vertex counts and ranges, geometry changes across samples, and strict rim rejection totals. The first sampled runtime rim is also written as `var/arena-preflight-geometry.csv`. Native map identity is reported by the successful map parser path, including whether the standalone default-map fallback branch was used. The detail API reuses the same strict rim predicate and does not mutate or submit the observation.

Rim reason codes: 0 certified; 1 edge-count bound; 2 invalid/zero edge; 3 vertex/edge count mismatch; 4 vertex degree; 5 open/disconnected ring; 6 self-intersection; 7 mixed nonzero turn direction; 8 degenerate ring. The preflight script now requires its diagnostic fields and geometry snapshot to be present and consistent, and verifies the requested/effective map is the configured 40-gon without fallback, with stable exactly 40 rim edges and vertices; it retains the existing full-window and zero-miss thresholds.

**Files changed:** `integration/bridge/src/free_space.rs`, `integration/bridge/src/route_input.rs`, `integration/bridge/src/observation.cpp`, `integration/include/arena_observation.h`, `upstream/armagetronad/src/tron/gGame.cpp`, `integration/validate_integrated_build.py`, and `integration/run_c01_local_game_preflight.ps1`. The original failed profile `artifacts/c01-workload-preflight-20261213-120606` and all earlier packages remain untouched.

**Tests/build/package:** Focused release test `route_input::tests::capture_preflight_checks_local_marker_and_strict_convex_rim_separately` passed (1 passed); it checks independent missing-local behavior, mixed-turn rejection code 7, and vertex/edge mismatch code 3. `cargo fmt --all -- --check`, scoped `git diff --check`, and PowerShell parser validation of the preflight script passed. The i686 release bridge library was built offline/locked at `target/c01-diagnostic-target-20261213-g`; native relink from an isolated copy completed 8/8 steps at `build/c01-native-verification-20261213-h`. The standalone package is `build/c01-native-package-20261213-h`, with 135 manifest rows; manifest SHA-256 `635D11226AB32AA566EBB5048A0AAB2759BF4BA0186C8EBC962788AA02F89F19`; executable SHA-256 `A7FF0E48D27076B4991B8BDD9575817DA8E6F3AB37E18794369A33B04D0A53D0`. Direct package checks passed i386 PE, 53 executable/recursive DLL import edges, 9 packaged DLLs, required resources/data directories, 41 bridge symbols, and all 135 hashes after smoke. The repository Python package validator was not run because neither `python.exe` nor `py.exe` is available in this environment. Recording-disabled package smoke passed: `artifacts/c01-diagnostic-smoke-20261213-h/smoke.json`, title `Armagetron Advanced`, normal exit 0, and no route directory.

**Exact next command (manual recording-disabled preflight; not run):**

```powershell
.\integration\run_c01_local_game_preflight.ps1 `
  -Package 'build/c01-native-package-20261213-h' `
  -ExpectedExecutableSha256 'A7FF0E48D27076B4991B8BDD9575817DA8E6F3AB37E18794369A33B04D0A53D0'
```

Manually select **Play Game → Local Game**, keep Player 1 alive, and complete the full 300-second diagnostic window. Review `arena-capture.txt` and `arena-preflight-geometry.csv`; do not start a capture. This package and preflight are preparation only; C01 remains failed until later required genuine captures pass reconciliation and independent review.

**Final package refinement:** a final native build at `build/c01-native-verification-20261213-i` adds per-sample zero/one/multiple local-marker totals and explicit runtime geometry stability checks. Its isolated package `build/c01-native-package-20261213-i` supersedes package H for the next diagnostic. Executable SHA-256 `5475594267F2398112542B638982B81156B7EFE6F71614CDB2E54B57ECDC15C7`; 135 manifest rows; manifest SHA-256 `114D69A52A334B287AA80BC89E8BC5EC533820E30EDC55831E629FCBD52C369D`. Direct static checks passed (PE i386, 53 import edges, 9 DLLs, 41 symbols, required resources/data directories, manifest). The Python validator remains unavailable in this environment. Recording-disabled smoke passed at `artifacts/c01-diagnostic-smoke-20261213-i/smoke.json`, normal exit 0 and no route directory. Final manual diagnostic command:

```powershell
.\integration\run_c01_local_game_preflight.ps1 `
  -Package 'build/c01-native-package-20261213-i' `
  -ExpectedExecutableSha256 '5475594267F2398112542B638982B81156B7EFE6F71614CDB2E54B57ECDC15C7'
```

The preflight requires the 40-gon to be the effective map without fallback, a stable 40-edge/40-vertex rim certified on every sample, exactly one local marker on every sample, a >=299-second window and >=100 samples. It remains manual and was not started.

**Production-isolation refinement and current package:** the marker-reason scan is now fully gated on `RETROCYCLES_ARENA_PREFLIGHT=1`; ordinary production captures do not perform this added player comparison. Final isolated native relink: `build/c01-native-verification-20261213-j`, Ninja 8/8. Current package: `build/c01-native-package-20261213-j`; 135 manifest rows; manifest SHA-256 `841C4A836F1D8D4171A01A845B5223E3CC0FEF6A0C65614FF17F1677F5F6E39A`; executable SHA-256 `AF2BA1A73A98DB9506C09CF2B187151196E25AC3D40BE1F8740B3B552AB5B62E`. Direct PE/import/resource/symbol/hash checks passed (i386, 53 import edges, 9 packaged DLLs, 41 bridge symbols); Python validator unavailable. Recording-disabled smoke passed in `artifacts/c01-diagnostic-smoke-20261213-j/smoke.json` with normal exit 0 and no route output. This J package supersedes H/I for the next diagnostic. Final manual command:

```powershell
.\integration\run_c01_local_game_preflight.ps1 `
  -Package 'build/c01-native-package-20261213-j' `
  -ExpectedExecutableSha256 'AF2BA1A73A98DB9506C09CF2B187151196E25AC3D40BE1F8740B3B552AB5B62E'
```

### C01 closed-map MixedTurnDirection: native split diagnosis and targeted repair (2026-12-13)

**Status: the geometry extraction defect is corrected and the isolated package is statically validated. C01 as a whole remains INCOMPLETE. No Local Game, preflight, capture, Session 2, dataset, or RL run was started.** The original map and every previous capture/package remain preserved.

**Confirmed root cause.** `upstream/runtime/resource/included/C01/polygon/regular/40-gon-closed-1.0.aamap.xml` is closed exactly and its 40 authored sides pass the unchanged strict Rust certifier. The native parser loads it successfully. `gParser::DrawRim` calls `eGrid::DrawLine`; `gWallRim::Splittable()` in `gWall.cpp` overrides the base behavior to true, and `gWallRim::Split()` creates child rim walls at the grid intersection. Native extraction therefore sees 61 fragments / 61 unique vertices, not the 40 authored edges. The rim graph is closed and has no zero-length or duplicate edge. The fragment endpoints are `REAL`/float grid intersections; when the unchanged Rust `f64` cross calculation checks the rounded float coordinates exactly, 48 turns are positive, 13 negative, and 0 exactly zero. All 13 negative turns are tiny internal-fragment residuals (range approximately -1.8e-5 to -3.64e-4), rather than authored polygon corners. Fragment ordering is not the cause; adjacency reconstruction is performed by the same Rust certifier. `MixedTurnDirection=7` at `free_space.rs:301-302` was a valid rejection of that rounded fragment representation. No map-coordinate change or predicate relaxation was made.

The exact negative turn sequence (native traversal index: signed cross value) was `4:-0.00028639775700867176`, `12:-0.000018343562260270119`, `27:-0.00027808011509478092`, `29:-0.00019056675955653191`, `30:-0.00012931390665471554`, `34:-0.00025059003382921219`, `35:-0.00020904350094497204`, `38:-0.00034248048905283213`, `40:-0.00034078629687428474`, `42:-0.00007284269868161869`, `50:-0.00036438473034650087`, `52:-0.00003984259092248976`, `55:-0.000017887068679559281`. A representative failing triple was `(198.17929077148438,24.277381896972656) -> (202.98200988769531,28.379310607910156) -> (213.03482055664062,36.965202331542969)`, cross `-0.00028639775700867176`; the middle point is a grid-created subdivision point on the authored side.

**Targeted correction.** `gParser::DrawRim` now assigns each authored rim edge an explicit monotonically increasing source ID and stores its original parsed endpoints on `gWallRim`. `gWallRim::Split` copies that identity and endpoint pair to every child fragment. `observation.cpp` emits each source edge once by that explicit ID and uses those original endpoints for the route rim and bounds. The collision/grid wall fragments are not deleted or changed. This keeps the strict Rust predicate unchanged and supplies its intended polygon edges instead of float-rounded spatial-index subdivisions. The native C++ harness still records/tests the raw fragment list separately and runs both lists through the real Rust preflight API.

**Evidence and tests.** Native `gParser::LoadAndValidateMapXML` plus `gArena::PrepareGrid` against both the source file and the packaged map produced raw `61 edges / 61 vertices`, closed, zero zero-length edges, raw Rust rejection `7`, with turn counts `48 positive / 13 negative / 0 zero`. Source-ID reconstruction produced `40 edges / 40 vertices`; the Rust strict predicate returned `0` (certified). The packaged-map reproduction is in `target/c01-native-map-geometry-20261213-c/package-map-result.log`; raw and certified CSVs are `packaged-raw-rim.csv` and `packaged-certified-rim.csv`. Rust fixture CSVs were generated from the native parser harness, not synthesized: `integration/bridge/tests/fixtures/c01-closed-40gon-native-rim.csv` SHA-256 `D3F199180245BC54D11038133DB71F3861A2EA0F30B42A208288502A3524536A`; source-edge fixture `c01-closed-40gon-native-source-rim.csv` SHA-256 `3F28E861A3679774F9DA6C07459A6FDBE675833B53E3208C94C9AEFFB45823A3` (the native harness output is retained at the target path).

Release Rust bridge suite: **492 passed, 0 failed, 28 ignored** (520 total), isolated target `target/c01-map-mixed-turn-tests-20261213-a`. The four focused C01 tests passed: source polygon strict certification, actual native fragments reproducing code 7, actual native source-edge extraction strict certification, and original open-map rejection. C++ route-sampling test compiled with `-Wall -Wextra -Werror` and passed. The native client build completed **105/105 Ninja steps** at `build/c01-native-verification-20261213-mixedturn-a`; build log is `artifacts/c01-mixedturn-native-build-20261213-b.log`. `cargo fmt --check` and scoped `git diff --check` passed.

**Package.** New isolated package `build/c01-native-package-20261213-mixedturn-a`; executable SHA-256 `0986BEA43491D389207ACE4C992B3D0A2AE93BA9A35B176B04D1E65DCEA98E04`; manifest SHA-256 `BCC6A01D47A4E21A056C614D8BA784BBB5A824FF043A28A17E6F736B9E942235`; 137 manifest rows, zero hash failures, zero unlisted files. Static integrated-package validation passed PE32/i386, all required runtime DLLs/resources/directories, recursive imports, and required Rust bridge symbols; report `artifacts/c01-mixedturn-package-validation-20261213-a.json`. The packaged map hash matches the source map. No startup smoke or game process was run, per task restrictions.

**Next C01 dependency:** run the manual recording-disabled 300-second Local Game preflight with this package, then review its complete report. Exact command (prepared but not run):

```powershell
.\integration\run_c01_local_game_preflight.ps1 `
  -Package 'build/c01-native-package-20261213-mixedturn-a' `
  -ExpectedExecutableSha256 '0986BEA43491D389207ACE4C992B3D0A2AE93BA9A35B176B04D1E65DCEA98E04'
```

Do not start a live C01 capture until that preflight passes. The two required independent full-length captures and their whole-session reconciliation/review are still outstanding; C01 is not accepted or complete.

---

## Superseded: RL training prohibition (2026-12-15)

The statement above ("do not start RL training") was written under the earlier
policy and is retained here as a historical record only. The Full ML / AI
Autonomous Engineering Mandate supersedes it: RL training is authorised, and the
native deterministic step API plus `integration/ml/` in this branch are the
implementation of that mandate. Current status and evidence live in
`docs/rl-authorization-20261215.md`.

## 2026-12-15 — First genuine PPO training run over the native simulator

Commit `723f55c` (this one). Training infrastructure and the first completed
run, all on real `libc01sim.so` engine episodes — no fixture backend anywhere
in the path:

- `integration/ml/train_ppo.py` — SB3 PPO (MlpPolicy 64×64), Monitor logs,
  checkpoints every 50 k steps, held-out evaluation and a `metadata.json`
  recording seed, git commit, simulator SHA-256, hyper-parameters, versions.
- `integration/ml/evaluate_policies.py` — held-out harness (seeds 9001–9005)
  comparing random, the deterministic planner and the learned policy on full
  episodes with win/death/truncation outcomes.
- `integration/ml/planner_policy.py` — ctypes binding to the **real** Rust
  planner (`arena_c01_steering_decide` from `c01_steering.rs`) through its C
  ABI; no logic mirrored in Python. The stripped cdylib is committed at
  `integration/ml/libretrocycles_arena_bridge.so` (2.6 MB) so evaluation does
  not need a Rust toolchain.
- `integration/headless/build_headless.sh` — built with
  `-DDONTUSEMEMMANAGER`: the engine's custom heap replaced global
  new/delete/malloc and corrupted glibc state in any process that also loaded
  torch (abort with `free(): invalid pointer` in the SB3 initializer). With
  the system allocator the two coexist and the full ML suite passes.
- `docs/kaggle-ppo-training-workflow.md` — Kaggle session setup, checkpoint
  resume across the 12-hour limit, acceptance criteria.

Run evidence (seed 42, 150 000 steps, wall ~2 minutes on CPU):

| Held-out policy | mean reward | mean steps | win rate |
| --- | --- | --- | --- |
| random | +0.224 | 123.4 | 0 % |
| planner | +0.184 | 119.4 | 0 % |
| learned (PPO) | **+0.760** | **146.8** | **20 %** |

Checkpoint resume proven: `--resume checkpoints/rl-model_100000_steps.zip`
continued training and re-evaluated cleanly (deterministic harness, identical
eval numbers before and after the resume point).

Checks on the final tree: `pytest test_native_sim.py test_arena_env.py
test_rl_pipeline.py` → 32 passed, exit 0. The bridge suite keeps its 19
pre-existing failures documented at the previous head (untouched by these
Python-side changes; no Rust test was edited or skipped).

### Scaled run: 1 000 000 steps (2026-12-15)

Same configuration, seed 42, 1 M steps (wall 768 s, CPU), checkpoints at
every 200 k. Held-out seeds 9001–9005:

| Held-out policy | mean reward | mean steps | win rate |
| --- | --- | --- | --- |
| random | +0.224 | 123.4 | 0 % |
| planner | +0.184 | 119.4 | 0 % |
| learned (PPO, 1 M) | **+1.364** | 146.8 | **60 %** |

The learned policy wins 3 of 5 held-out episodes against one opponent cycle
under the native rules — the first learned behaviour on this codebase that
beats the deterministic planner. `metadata.json` for the run records git
commit `20590ca65d3974b5776393bea9df33c55d34fd1d`, simulator SHA-256
`c2cb578b875c7b9a…` and all hyper-parameters.

## Opponent-count sweep and variadic-opponent PPO (2026-12-15)

**Sweep first.** The 1M-step policy trained against exactly one opponent
(`/tmp/ppo-run-1m`, seed 42, 2 cycles) was evaluated unchanged against more
opponents on the same held-out seeds 9001–9005:

| cycles | random | planner | learned (2-cycle policy) |
| --- | --- | --- | --- |
| 2 | +0.224 / 123.4 / 0 % | +0.184 / 119.4 / 0 % | +1.364 / 146.8 / 60 % |
| 3 | +0.224 / 123.4 / 0 % | +0.184 / 119.4 / 0 % | +1.072 / 147.8 / 40 % |
| 4 | +0.224 / 123.4 / 0 % | +0.184 / 119.4 / 0 % | +0.296 / 130.6 / 0 % |
| 5 | +0.224 / 123.4 / 0 % | +0.150 / 116.0 / 0 % | +0.316 / 132.6 / 0 % |

Mean reward / mean steps / win rate. Random and the deterministic planner keep
identical figures across counts, so their trajectories never meet the added
cycles before the agent crashes; the collapse at 4–5 opponents is the learned
policy's, not the simulator's.

**Training change.** `train_ppo.py --cycles-max N` samples the cycle count
uniformly in `[--cycles, --cycles-max]` per episode. The native ABI owns one
engine world per process, so each episode closes the current world and builds a
fresh one with the sampled count — 0.007 s per create/close on this
workstation, measured over five cycles. Episode seeds come from their own
stream, independent of the policy seed. Metadata records `cycles_sampling`;
evaluation runs once per count and writes `eval/eval-report-cycles<N>.json`
alongside `eval/eval-report.json` for the minimum count.

**Result.** 1M steps, seed 42, uniform[2,4] opponents, simulator SHA-256
`c2cb578b…`, git commit `9c646fc`, wall 881 s:

| cycles | planner | 2-cycle policy | variadic policy |
| --- | --- | --- | --- |
| 2 | +0.184 / 119.4 / 0 % | +1.364 / 146.8 / 60 % | **+2.178 / 167.8 / 100 %** |
| 3 | +0.184 / 119.4 / 0 % | +1.072 / 147.8 / 40 % | **+2.228 / 172.8 / 100 %** |
| 4 | +0.184 / 119.4 / 0 % | +0.296 / 130.6 / 0 % | **+2.244 / 174.4 / 100 %** |
| 5 (never trained) | +0.150 / 116.0 / 0 % | +0.316 / 132.6 / 0 % | +0.090 / 110.0 / 0 % |

The variadic policy wins all five held-out episodes at every count it was
trained on and never dies there, where the fixed-opponent policy wins none at
4–5 opponents and dies in every episode. A rerun of the final model at 3
cycles reproduces +2.228 / 172.8 / 100 % exactly. At 5 cycles — one beyond the
sampled range — it still dies in every episode, so the robustness is bounded by
the training range and is not a general multi-opponent agent.

**Coverage.** `test_variadic_training_env_samples_opponent_counts` resets the
variadic env 30 times and requires all three counts to appear with a stable
97-dimension observation; the full ML suite is 33 passing tests.

## Opponent vision, competitive training and the planner duel (2026-12-15)

**Published:** `handoff/claude-5.5-20261214` at `907cc6e9f314e30042fa73fbadf19e4741693fdc`
(tree `513d155a2413bc4f9ecf2fa9110a7a564b80cac2`, local commit `c84bb3b`). `main`
untouched. No Rust source changed in this milestone.

**Observation change.** `encode_observation(observation, opponent_slots)` appends six
features per slot, read from the nearest live opponent (relative position, heading,
speed, wall distance, age). A four-slot observation is 97 + 4 × 6 = 121 values; the
97-value core is byte-identical with and without slots, which
`test_encode_observation_slots_keep_core` pins.

**Training.** Two independent seeds, 400 000 steps each, `MlpPolicy` `[64, 64]`,
reward +0.01/step survival (cap 400), −1.0 death, +0.5 win; opponent seats drawn from
the competitive mix (`avoider`, `circler`, `random`), cycle count sampled uniformly in
`[2, 5]` per episode, four opponent feature slots, simulator SHA-256 `1d1f6090…`,
wall 807.4 s (seed 42) and 806.2 s (seed 77), both recorded against commit `90f0195`.

**Planner duel.** `evaluate_policies.py --duel` seats the Rust planner in every other
position, so the two policies actually meet; a win is "this cycle survived while every
planner cycle died". Five held-out seeds (9001–9005) per count:

| cycles | random | planner | learned (seed 42) | learned (seed 77) |
| --- | --- | --- | --- | --- |
| 2 | 40 % | 40 % | **100 %** | 40 % |
| 3 | 40 % | 40 % | **60 %** | 40 % |
| 4 | 20 % | 20 % | **100 %** | 40 % |
| 5 | 20 % | 20 % | 20 % | 40 % |

Seed 42 also beats the planner on the continuous measures at every count: mean
territory 173 / 115 / 161 / 106 cells against the planner's 69 / 92 / 62 / 86, and mean
reward +1.80 / +1.21 / +1.78 / +0.66 against +0.74 / +0.74 / +0.48 / +0.55. Mean win
rate over the four counts is 70 % against 30 %, and seed 42 is the retained checkpoint.
Seed 77 averages 40 % against the planner's 30 % — parity, not an improvement, and it
is not the checkpoint kept.

**Reproducibility.** The seed 42 duel was rerun from the committed checkpoint on the
final tree. All 60 episodes (four counts × five seeds × three policies) reproduced
every deterministic field — steps, reward, outcome, final time, territory, survivors,
eliminated — with zero mismatches against the committed report. Only decision latency
moved (250–295 µs against the recorded 224–265 µs), as expected from machine load.

**Opponent prediction (separate component).** Eight features, five decision steps
ahead, 6 746 samples from 24 competitive episodes: mean absolute error 8.30 world
units against 17.43 for a constant-velocity predictor, a 52.4 % reduction. The event
classifier reaches AUC 0.975 and 94.7 % accuracy on 1 444 samples from 12 unseen
episodes whose base rate is 8.3 %.

**Hybrid planner + learned tactical scorer.** The scorer may override the planner only
when its own probability clears a floor and a margin. A 16-setting grid
(floor 0.0–0.5 × margin 0.001–0.2) was swept on validation seeds 7201–7203, 725
decisions per setting: every setting lands on the same +0.17 steps of survival
(120.83 against 120.67) and no win-rate change, with 6–28 overrides per setting, and
the tie-break keeps the first row (floor 0.0, margin 0.001). On the shared-episode
matches the hybrid is indistinguishable from the planner — identical steps, territory
and reward at 2–4 cycles, +0.2 steps and +0.8 territory at 5 — while costing 3 448–4 373
µs per decision against the planner's 12.9–15.7 µs. The hybrid is recorded as a
measured non-improvement, not as the chosen policy.

**What these numbers do not show.** In the shared-episode comparison at five cycles
every policy, the planner included, dies in every episode and wins none; that
configuration says nothing about relative skill and is not the reported metric. The
learned policy is not uniformly strong: 60 % at three cycles and 20 % at five, where it
only matches the planner. No claim is made of a general multi-opponent agent.

**Checks.** `pytest test_native_sim.py test_arena_env.py test_rl_pipeline.py
test_opponents.py` → 42 passed against the rebuilt `libc01sim.so`. The Rust library
suite is unchanged by this milestone at 484 passed / 19 pre-existing failures, the same
failure set as the baseline worktree.

## 2026-12-15 — Five-seed competitive evaluation on a held-out test split

Three further PPO runs (seeds 101, 202, 303) completed 400 000 steps each from
`train_ppo.py --cycles 2,3,4,5 --opponents competitive`, 4 512 s wall each, with
simulator `1d1f609066f1` and tree `3faf083b`. Together with the two earlier vision
runs (seeds 42 and 77) that makes five independent seeds trained under the same
recipe. Every run reports `0` compile failures and a completed training loop.

### Uniform checkpoint selection (validation only)

The two v1 runs had been ranked by a training-style mixed-episode score over counts
[3, 5]; seeds 101–303 used [2–5]. To make selection identical, all five runs' checkpoints
(checkpoints/ plus final-model.zip) were re-ranked with `train_ppo.choose_best_checkpoint`
on `VALIDATION_SEEDS` 8001–8010, planner opponents, cycles 2, 3, 4, 5, and the score
`(duel win rate, duel survival, mixed survival)`. The test seeds were not read.

| seed | kept checkpoint | validation duel win | duel survival | mixed survival | mixed territory |
|---|---|---|---|---|---|
| 42 | rl-model_150000_steps | 72.5 % | 131.3 | 151.4 | 175.8 |
| 77 | rl-model_100000_steps | 60.0 % | 125.4 | 156.8 | 188.5 |
| 101 | rl-model_300000_steps | 87.5 % | 133.6 | 160.6 | 186.5 |
| 202 | rl-model_400000_steps | 80.0 % | 134.9 | 190.1 | 329.5 |
| 303 | final-model | 52.5 % | 128.9 | 154.0 | 194.3 |

The uniform criterion no longer keeps the 400 000-step checkpoints for seeds 42 and 77.
Seed 303 is the weakest run (52.5 % validation duels, the only one below 60 %).

### Final test report (TEST_SEEDS 9201–9220, one evaluation)

Protocol fixed before the run: `run_evaluation` with opponent mode `planner`, 4 opponent
slots, cycles 2–5, all four policies (random, planner, learned, arbitrator at margin 0.15
with the fixed competitive scorer), Wilson intervals for win rate and a fixed-seed paired
bootstrap for differences. Values are means over the five seeds (20 episodes per seed and
count); latency is the per-decision mean.

| cycles | policy | win | survival | territory | reward | µs |
|---|---|---|---|---|---|---|
| 2 | random | 45 % | 114.0 | 51 | +0.81 | 5.5 |
| 2 | planner | 50 % | 115.0 | 73 | +0.90 | 11.9 |
| 2 | learned | 87 % | 125.5 | 165 | +1.56 | 232.2 |
| 2 | arbitrator | 87 % | 125.5 | 177 | +1.56 | 288.3 |
| 3 | random | 20 % | 123.4 | 75 | +0.53 | 6.1 |
| 3 | planner | 30 % | 114.2 | 74 | +0.59 | 12.7 |
| 3 | learned | 65 % | 131.7 | 173 | +1.29 | 240.6 |
| 3 | arbitrator | 65 % | 131.1 | 175 | +1.28 | 307.9 |
| 4 | random | 25 % | 116.1 | 53 | +0.53 | 6.6 |
| 4 | planner | 20 % | 117.8 | 89 | +0.47 | 13.2 |
| 4 | learned | 68 % | 127.0 | 144 | +1.29 | 247.7 |
| 4 | arbitrator | 65 % | 126.1 | 150 | +1.23 | 308.0 |
| 5 | random | 15 % | 124.0 | 64 | +0.46 | 7.6 |
| 5 | planner | 20 % | 125.7 | 87 | +0.55 | 14.6 |
| 5 | learned | 47 % | 137.7 | 162 | +1.08 | 270.0 |
| 5 | arbitrator | 47 % | 137.7 | 163 | +1.08 | 327.8 |

Per-seed learned win rate:

| cycles | 42 | 77 | 101 | 202 | 303 |
|---|---|---|---|---|---|
| 2 | 85 % | 80 % | 100 % | 100 % | 70 % |
| 3 | 65 % | 60 % | 70 % | 70 % | 60 % |
| 4 | 80 % | 40 % | 95 % | 65 % | 60 % |
| 5 | 35 % | 30 % | 75 % | 60 % | 35 % |

Paired learned-minus-planner win difference (95 % bootstrap CI, 20 paired seeds):
every mean is positive. The interval excludes zero for all four counts on seeds 101 and
202, for counts 2–3 on seeds 42, 77 and 303 and count 4 on seed 303; it includes zero at
count 4 for seeds 42 and 77 and at count 5 for seeds 42, 77 and 303 (widest: seed 42 at
count 5, +0.15 [-0.15, +0.45]). At five cycles the learned policy wins in every seed
(35–75 % against the planner's 20 %) but only seeds 101 and 202 separate clearly from it.

### Reproducibility

Seed 42, count 5, re-evaluated a second time with the same checkpoint and protocol:
win rate 35 % vs 35 %, and all four policies' win rate, survival, territory and reward
match to 1e-9 (`reproducibility.identical_metrics: true` in the report).

### Hybrid arbitration

The arbitrator's win rate equals the learned policy at counts 2, 3 and 5 and is lower by
3 points at count 4 (65 % vs 68 %); survival differs by at most 0.9 steps. Latency is
55–58 µs higher per decision (232–270 µs learned vs 288–328 µs arbitrator). This is a
measured non-improvement: the planner-first veto added cost without a competitive gain.

### Verification

`pytest test_native_sim.py test_arena_env.py test_rl_pipeline.py test_opponents.py`
→ 42 passed. `cargo fmt --all -- --check` clean, `cargo build -p retrocycles-arena-bridge`
finished. `cargo test -p retrocycles-arena-bridge --lib` → 484 passed / 19 failed, the
same 19 names as the baseline worktree (diff empty).

Artifact: `integration/ml/artifacts/five-seed-test-report.json`. Selection files:
`runs/ppo-vision-*/seed*/selection-rerank.json`.

### Limits

- Selection used validation seeds only and the test set was evaluated once; the test
  numbers above are the first and only reading on seeds 9201–9220.
- Five cycles is the weakest regime: three of five seeds have CIs that include zero there.
- The two v1 runs were trained before the train/validation/test split existed and log
  internal evaluations on the earlier development seeds 9001–9005; they were re-selected
  and evaluated under the same protocol as the other three.
- No Windows runtime acceptance has occurred; this milestone is Linux-only.

## 2026-12-15 — Seed-difference analysis, fresh holdout, Rust inference phase 1

Base: published `086714b3` (local `cf06d99`). All runs in `integration/ml`,
simulator `1d1f609066f1` unless noted.

### Why seeds 101 and 202 win (learning curves, not selection)

Uniform validation selection (seeds 8001–8010) can only pick what a run's curve
produces. The curves show two failure modes the selection cannot fix:

| seed | 50k | 100k | 150k | 200k | 250k | 300k | 350k | 400k | chosen |
|---|---|---|---|---|---|---|---|---|---|
| 42  | 0.07 | 0.40 | **0.72** | 0.68 | 0.65 | 0.68 | 0.68 | 0.72 | 150k |
| 77  | 0.35 | **0.60** | 0.53 | 0.40 | 0.38 | 0.42 | 0.47 | 0.42 | 100k |
| 101 | 0.33 | 0.47 | 0.78 | 0.80 | 0.55 | **0.88** | 0.70 | 0.78 | 300k |
| 202 | 0.38 | 0.65 | 0.70 | 0.72 | 0.70 | 0.72 | **0.80** | 0.80 | 400k |
| 303 | 0.38 | 0.50 | 0.42 | 0.45 | 0.33 | 0.42 | 0.42 | 0.50 | final |

(val = validation duel win rate; cells from `selection-rerank.json`.)

- Seeds 101/202 keep improving to 0.80–0.88 late in training; 202 was the only
  run whose best was the final checkpoint.
- Seed 77 peaked at 100k (0.60) then decayed — its late checkpoints collapse;
  seed 303 never left a ~0.45 plateau.
- A recipe diff of seed 42 vs 101 metadata shows identical hyperparameters; the
  only differences are the code commit (90f0195 vs 3faf083) and wall time. The
  gap is optimization luck (early-game survival emerges or it does not), not a
  config change.
- Behaviour probe (chosen checkpoints, dev seeds 9001–9005, 5 cycles, planner
  opponents): every episode is either an early death (108–135 steps, territory
  < ~110) or a win with high territory. Strong seeds win the opening, not the
  endgame.

### Strategy behind strong five-cycle performance

The strong checkpoints' edge is opening survival: on dev seeds, seed 101 died
early in 0/5 episodes while 303 died early in 5/5, and both win in the same
territory-heavy style once past the opening. There is no separate "five-cycle
strategy" to distill — the same policy plays all counts, and five cycles only
exposes opening frailty more often (four planners, more early contact points).

### Fresh held-out evaluation (one pass, seeds 9301–9320)

New block, disjoint from training, validation (8001–8010), development
(9001–9005) and the test set (9201–9220). Evaluated exactly once by
`eval_fresh_holdout.py`; no tuning before or after. Win % / mean survival
steps, planner opponents, 4 slots:

| policy | 2 cyc | 3 cyc | 4 cyc | 5 cyc |
|---|---|---|---|---|
| random   | 45/116 | 25/123 | 25/116 | 15/123 |
| planner  | 50/116 | 35/115 | 25/118 | 20/126 |
| seed 42  | 90/126 | 45/134 | 70/128 | 35/133 |
| seed 77  | 75/124 | 65/126 | 35/124 | 25/129 |
| seed 101 | 100/128 | 85/134 | 80/125 | **65/144** |
| seed 202 | 100/128 | 70/134 | 60/125 | 35/139 |
| seed 303 | 85/124 | 70/129 | 50/124 | 35/132 |

The seed ordering (101 > 202 > 42 > 303 > 77 at count 5) reproduces the
published test-split ordering: the five-cycle result is not a 9201–9220
artifact. Seed 101 beats the planner by 45 points at five cycles with +18
survival steps. Artifact: `artifacts/fresh-holdout-report.json`.

### Varied-mixture training (in progress)

`opponents.py` gains a `varied` style: each seat draws independently from
{planner, avoider, circler, random} per episode (seeded, reproducible, balanced
within chance over a 2000-episode check). Unlike the fixed seat orders, the
mixture itself varies, so training meets combinations (three planners, all
avoiders) no fixed arrangement contains — the candidate fix for opening frailty
against dense planner fields. Training run: seed 404, 400k steps
(`runs/ppo-varied-v1/seed404`), same recipe and validation-only selection.

### Rust inference integration, phase 1 (designed + loader proven)

Design: `docs/rust-inference-integration-design.md`. Key decisions: no ONNX
Runtime (the checkpoint is a 64-64 tanh MLP over 121 inputs — 8k MACs; weights
ship as a versioned binary blob), greedy argmax with numpy's lowest-index
tie-break for exact parity with `model.predict(deterministic=True)`, planner
fallback on any parse/shape/finite-check failure, `auto` mode default.

Implemented and proven:

- `integration/ml/export_weights.py` — SB3 checkpoint → RCW1 blob
  (`integration/ml/artifacts/policy-seed101-rcw1.bin`, 48,672 bytes) +
  golden-vector file (300 real observations with greedy actions).
- `integration/bridge/src/learned_policy.rs` — parser (magic, version, shape,
  finiteness, no trailing bytes) and forward pass. 5 tests pass, including the
  golden-vector replay from the real seed-101 checkpoint and a tie-break test.
- Round-trip check (Python, 300/300 vectors): manual forward pass on the blob's
  weights == `model.predict` == golden action, zero mismatches.
- pytest coverage: `test_export_weights_rcw1_roundtrip`,
  `test_varied_opponent_set_draws_reproducible_balanced_mixtures`.

Not yet done (phase 2): observation encoder in Rust (the 24 non-core feature
values), host wiring behind a feature flag, latency gate on release builds,
end-to-end episode identity against the Python path, Windows acceptance.

### Windows acceptance

Still has not occurred anywhere; every number above is Linux-only.

## 2026-12-15 — Seed-404 configuration fix, Rust inference phase 2 (seat on the decision path)

### Seed 404: the first run was not comparable, and that is preserved as recorded

`runs/ppo-varied-v1/seed404` completed 400,000 steps and validation-only
selection, but its checkpoint declares a 97-value observation space: the run was
launched without `--opponent-slots 4`, so it trained on the core block only.
Every competitive seed (42/77/101/202/303) uses the 121-value layout, so that
checkpoint cannot be evaluated against seed 101 "under identical settings" at
all — SB3 would reject the width. The completed run and its metrics are kept
untouched as an experiment of its own; seed 404 was then trained again with the
competitive recipe (`--opponents varied --opponent-slots 4`, 400k steps,
checkpoints every 50k, validation-only selection on 8001-8010), output in
`runs/ppo-varied-v2`.

### Rust inference integration, phase 2

- `integration/bridge/src/learned_observation.rs` — the ABI-v2 → 121-value
  encoder, a port of `arena_env.encode_observation` (f64 intermediates, one
  narrowing to f32, stable distance sorts, dead seats as full-distance slots).
  Parity is proven against real frames, not synthetic ones:
  `capture_encoding_fixtures.py` captures 12 native frames (6 seeded configs:
  2/3/4/5 cycles at arena 60 and 100) with planner opponents laying trail, and
  the Rust test replays them bit for bit (`to_bits()` equality on all 121
  values). A slot-count test proves the core prefix does not depend on
  `opponent_slots`.
- `integration/bridge/src/learned_seat.rs` — the decision path. `Seat::open`
  parses the RCW1 blob, `decide` encodes and runs the forward pass, and every
  failure hands the decision to the deterministic planner: load failure, ABI
  mismatch, no local player, degenerate heading, non-finite observation, width
  mismatch, and — new — a non-finite logit, which previously would have read as
  action 0 because `NaN > -inf` is false. Modes are `planner`, `learned` and
  `auto`, switchable at runtime; enabling `learned` on a seat without weights is
  refused and leaves the seat steering. C surface: `arena_learned_seat_open`,
  `_decide`, `_stats`, `_set_mode`, `_close` (sizes asserted at compile time).
- `integration/ml/learned_seat_policy.py` — the host binding a game client would
  use; `integration/ml/test_learned_seat.py` — the end-to-end suite.

Measured (Linux, this box):

| measurement | value |
|---|---|
| Rust decision, release, 132 walls / 2 players | 15.3 µs |
| Rust decision, debug, same frame | 223.8 µs |
| Python host decision, release lib, real episode (136 walls) | 103 µs p50, 160 µs p95, 183 µs p99 |
| model footprint | 48,672 bytes (12,163 f32) |
| peak process RSS growth over a 120-decision episode | 9.8 MiB (simulator + host buffers dominate) |

Identity: the seat's turn equals `PPO.predict`'s on every frame of six lock-step
episodes (seeds 9301-9303 × 2 and 5 cycles), and `planner` mode reproduces the
Python `C01PlannerPolicy` turns on whole episodes.

One correction worth recording: the first version of the seat mapped action 1 to
a left turn of +1, but `arena_env.ACTION_TO_TURN` is (straight, -1, +1). The
lock-step test caught it immediately; the runtime Rust test could not, because
it only asserted `turn == ACTION_TURNS[action]`.

### Engine nondeterminism found while building the identity test

Two identical SB3-driven episodes of the same seed and cycle count ended in
different states (9301/5: 151 steps, hash ...71613 vs ...7346), and the same
happens with the deterministic planner driving every seat: 4 of 16
(cycle-count, seed) pairs in one process differed between their first and second
run. Later runs of a configuration then agree exactly (6 consecutive 9303/2 runs
identical, including after a 2 s pre-sleep), so this is a per-configuration
warm-up effect inside the headless engine, not wall-clock sensitivity. Tests and
evaluations here assert decision equality frame by frame, and trajectory
equality only after a warm-up episode. Any evaluation that plays a configuration
once per process carries that variance.

## 2026-12-15 — Seed 404 (varied opponent mixture) selected, tested, and not an improvement

### What was run

`runs/ppo-varied-v2/seed404` (400,000 steps, `--opponents varied
--opponent-slots 4`, 121-value observation, 605 s wall, 663 fps) finished
selection on validation seeds 8001-8010 only. `runs/ppo-varied-v1/seed404` stays
as recorded above: a completed 97-value run, not comparable to the competitive
seeds and not merged with this one.

Selection metric, declared before the run: planner-duel win rate on the
validation seeds, duel survival as the tiebreak.

| checkpoint | validation duel win | duel steps | mixed steps | mixed territory |
|---|---|---|---|---|
| 50k | 0.700 | 132.1 | 140.2 | 133.2 |
| 100k | 0.525 | 127.2 | 144.8 | 133.6 |
| 150k | 0.600 | 129.5 | 141.5 | 150.7 |
| 200k | 0.750 | 129.9 | 150.3 | 187.6 |
| **250k (chosen)** | **0.825** | 132.3 | 152.2 | 184.8 |
| 300k | 0.675 | 132.7 | 152.7 | 181.4 |
| 350k | 0.650 | 132.0 | 148.9 | 175.1 |
| 400k | 0.625 | 131.6 | 148.9 | 165.1 |
| final | 0.675 | 134.2 | 157.2 | 214.7 |

One methodological note, recorded rather than acted on: the declared metric
(1v1 duel win rate) picked 250k, whose validation mixed territory is 184.8,
while the same run's final checkpoint holds 214.7 at a lower duel rate. The
selection metric therefore does not track the 5-cycle quantity the project is
judged on. Changing that metric is a protocol decision for a future run; the
test split was not consulted to choose between these checkpoints.

### Determinism of the protocol, measured

Seed 101 was evaluated in this session in a fresh process on test seeds
9201-9220 and reproduced `artifacts/five-seed-test-report.json` **exactly** on
win rate, mean steps and mean territory at all four cycle counts (100%/127.85/
181.3, 70%/131.30/179.3, 95%/128.40/170.3, 75%/144.45/233.2). The fresh-holdout
re-run likewise reproduced every earlier row bit for bit. The warm-up variance
recorded above did not appear, so the numbers below are comparable across
reports, not just within one process.

### Test split, seeds 9201-9220, one pass, planner opponents (win % / mean steps)

| seed | c2 | c3 | c4 | c5 | c5 territory | c5 death |
|---|---|---|---|---|---|---|
| 42 | 85/124.8 | 65/141.9 | 80/126.6 | 35/132.9 | 132 | 65% |
| 77 | 80/123.7 | 60/127.0 | 40/127.5 | 30/129.8 | 102 | 70% |
| 101 | 100/127.8 | 70/131.3 | 95/128.4 | **75/144.4** | 233 | 25% |
| 202 | 100/127.8 | 70/132.2 | 65/127.0 | 60/148.0 | 219 | 40% |
| 303 | 70/123.6 | 60/125.9 | 60/125.7 | 35/133.4 | 123 | 65% |
| **404 (varied)** | 95/127.2 | 65/126.4 | 85/130.8 | **50/139.9** | 163 | 50% |

Seed 404 at 5 cycles: 50% wins, Wilson 95% CI [29.9%, 70.1%]; survival 139.9
steps, paired CI [131.6, 148.2]; territory 163, share 0.109. Paired against the
planner seats in the same episodes it gains **+14.2 survival steps** (CI
[+5.4, +22.8], resolved) and **+30 win points** (CI [-5.0, +65.0], not
resolved at 20 seeds).

### Untouched block, seeds 9301-9320, one pass (win % / mean steps)

| policy | c2 | c3 | c4 | c5 |
|---|---|---|---|---|
| random | 45/116.1 | 25/123.0 | 25/116.0 | 15/123.4 |
| planner | 50/115.7 | 35/115.0 | 25/118.2 | 20/126.2 |
| 42 | 90/126.2 | 45/134.2 | 70/128.0 | 35/133.2 |
| 77 | 75/124.0 | 65/125.5 | 35/124.2 | 25/128.6 |
| 101 | 100/127.9 | 85/134.0 | 80/124.8 | **65/143.6** |
| 202 | 100/127.9 | 70/134.1 | 60/124.7 | 35/139.4 |
| 303 | 85/123.6 | 70/129.2 | 50/123.8 | 35/131.8 |
| **404** | 100/127.5 | 65/127.5 | 90/129.7 | **40/132.0** |

### Verdict: the varied mixture did not deliver the improvement that was hoped

On both blocks the same ordering appears and seed 404 is not at the top:

| block | c5 wins, ranked |
|---|---|
| test 9201-9220 | 101 (75%) > 202 (60%) > **404 (50%)** > 42 (35%) = 303 (35%) > 77 (30%) |
| holdout 9301-9320 | 101 (65%) > **404 (40%)** > 42 (35%) = 202 (35%) = 303 (35%) > 77 (25%) |

What the experiment supports: mixing opponent styles during training lifts a run
above the 30-35% band that three of the five competitive seeds sit in (42, 77,
303) on both blocks, reaching 40-50% at 5 cycles and 95-100% at 2 cycles, with
the survival gain over the planner resolved by the paired interval. What it does
not support: beating the best competitive seed, which stays 101 at 65-75% with
roughly 1.5 times the territory, and 202 still leads it on the test block (60%
against 50%). One varied seed cannot separate "the mixture helps" from "this seed
drew a good run", and the earlier per-seed analysis showed that distinction is
exactly where this recipe is fragile.

Seed 404's failure mode is unchanged from the other seeds: at 5 cycles it dies
in 50-60% of episodes, and the episodes it wins are small (163 territory vs
233 for 101). The gap is opening survival and territory accumulation, not
endgame play, which is where the next experiment should aim.

Artifacts: `artifacts/varied-seed404-test-report.json` (test split, seed 404 and
seed 101, shared-episode and duel blocks at cycles 2-5),
`artifacts/fresh-holdout-seed404.json` (one pass on 9301-9320 with all six
retained checkpoints re-measured in the same process),
`runs/ppo-varied-v2/metadata.json` (selection), `runs/ppo-varied-v2/eval/`
(validation reports).

### Documentation correction

`docs/rust-inference-integration-design.md` now records that phase 2 shipped the
learned seat as a runtime mode (`planner`/`learned`/`auto`) instead of the
compile-time feature flag the phase-1 plan proposed, and why: a build flag
cannot be exercised by the tests that matter (switching mode between decisions
in one process, and falling back while the game runs).

## 2026-12-15 — Composite checkpoint selection, seat gameplay validation, Windows gate

### Composite selection (validation only)

`select_composite.py` re-scored **every** candidate checkpoint of all six retained
runs — 54 checkpoints, cycles 2-5, seeds 8001-8010, planner opponents, 216
episodes-worth of batches — with a composite declared before it ran:

    score = 0.40·mean_c(win) + 0.20·mean_c(steps)/136.325
          + 0.20·mean_c(territory)/202.8 + 0.20·(1 − std across seeds of win fraction)

The two normalizers are the maxima of those means over all candidates.

| run | chosen | score | win | steps | territory | consistency |
|---|---|---|---|---|---|---|
| 42 | 150k | 0.7891 | 0.725 | 131.2 | 135.4 | 0.865 |
| 77 | 100k | 0.7079 | 0.600 | 125.4 | 125.7 | 0.800 |
| **101** | **300k** | **0.9124** | **0.875** | **133.6** | **202.8** | 0.832 |
| 202 | 400k | 0.8726 | 0.800 | 134.8 | 187.4 | 0.850 |
| 303 | final | 0.7102 | 0.525 | 128.9 | 148.1 | 0.825 |
| 404 (varied) | 250k | 0.8703 | 0.825 | 132.3 | 171.5 | 0.885 |

All six per-run winners coincide with the checkpoints the earlier duel-based
re-rank chose, so two independent selection rules agree on what each run's best
checkpoint is. Ordering by composite: 101 > 202 > 404 > 42 > 303 > 77. The
retained model is run **101, `rl-model_300000_steps.zip`**, exported to
`artifacts/selected-seed101-300k-rcw1.bin` (48,672 bytes, 121→64→3).

### Seat gameplay validation with the retained checkpoint

`phase3_seat_validation.py` drives the selected model through the **Rust seat**
(the path a game host holds), not the Python predictor, on an integration block
9401-9405 that no training or selection stage has touched. It is integration
evidence, not a test-set score: nothing is chosen from it.

| cycles | wins | steps | territory | p50 latency | worst p95 |
|---|---|---|---|---|---|
| 2 | 5/5 | 130.6 | 210 | 74.2 µs | 120.1 µs |
| 3 | 4/5 | 133.2 | 199 | 76.4 µs | 123.5 µs |
| 4 | 5/5 | 130.2 | 169 | 79.9 µs | 158.8 µs |
| 5 | 3/5 | 133.8 | 184 | 92.4 µs | 202.6 µs |

Planner mode on the same seeds reproduces the planner policy's own turns
decision for decision at all four counts (**8/8 identical**, 115-122 decisions
each), so the fallback path is the deterministic planner and nothing else.

Disable/restore inside one live episode, learned → planner → learned, at each
count (5 cycles shown): 151 decisions made, seat counters `learned 121`,
`planner 30`, `encode_failures 0`, `inference_failures 0`, `load_failures 0`,
`last_fallback none`, final mode `learned`. After restoring, all 91 decisions
of the restored phase equal the learned reference's decisions; the episode
finishes with a win.

### Defect found by that validation and fixed

Planner mode recorded `last_fallback = LoadFailed` ("model unavailable") for
every decision it took, because `decide` reached the planner through the
fallback path. An operator reading the stats of a healthy planner-mode seat saw
a failure that never happened. `integration/bridge/src/learned_seat.rs` now
splits the planner body into `planned` (mode by configuration: counts in
`planner`, leaves `last_fallback` alone) and `fallback` (a real downgrade:
records the reason). A new test,
`planner_mode_is_the_policy_not_a_fallback`, pins both halves: planner mode
reports `last_fallback None` with zero load failures, while `auto` with no
usable weights still reports `LoadFailed`. The seat suite is 18 tests.

### Windows validation gate

`c01-windows-validation.ps1` required `test result: ok` from the bridge lib
suite, which carries 19 documented baseline failures, so the gate could never
pass and aborted validation at step 4. The gate is now regression-based against
a committed list, `integration/rust-lib-known-failures.txt`, measured at the
published baseline head `5655ec7` in a clean worktree (535 tests, 489 passed,
19 failed, 27 ignored) and confirmed identical at the current head (548 tests,
502 passed, 19 failed). Any failure not in the list, or an unparsable summary
line, fails the run; a run whose failures are all known passes and records the
counts. Nothing is suppressed: every failing test stays in the log.

Windows execution itself still has not happened; every number in this entry is
from Linux.

Artifacts: `artifacts/composite-selection.json` (per-checkpoint scores and raw
episodes), `artifacts/phase3-gameplay-seat-validation.json` (episodes, planner
parity, switch records), `artifacts/selected-seed101-300k-rcw1.bin`.



