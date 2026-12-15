# Phase 7 â€” RL/Kaggle readiness checklist

Updated: 2026-12-12. This checklist reflects direct repository, test, build, and capture evidence. It is not an independent acceptance audit. No RL training or model update has been run.

| Gate | Status | Evidence and remaining work |
|---|---|---|
| A. Integrated Windows client builds and runs | **INCOMPLETE** | Current-source i686 GNU client linked in 105/105 steps. New isolated package passed static PE/import/resource/bridge-symbol validation. Executable: `build/phase7-kaggle-fail-closed-package-20261212/Retrocycles.exe`, SHA-256 `4FDE0447181B642118BA32917BC162FF6789158EFF7179795C8E0D923E7E0873`. This new candidate has not been launched; prior menu/runtime tests do not validate it. |
| B. Native action/event recording | **INCOMPLETE** | Native event stream is integrated and tests pass. The preserved live run has 13 native events and six transitions/outcomes/links, but no verified action-to-outcome links. Current transition schema has no causal event reference; matching now fails closed. |
| C. Fresh trustworthy complete captures | **INCOMPLETE** | The preserved run records session and process-measured executable hash, zero drops/write errors, 219 persisted route observations, and a clean recorder receipt. Independent route reconciliation returns incomplete geometric evidence for all 219 records; metadata has unknown build/toolchain/process-start facts and shadow flags unset. Process-reported provenance is not attestation. |
| D. Observation completeness | **INCOMPLETE** | Native bot/planner decision paths read information not represented in the current observation contract. No evidence establishes decision-complete observations. |
| E. Dataset validation and acceptance | **BLOCKED** | No genuine `.ds4v` / `dataset-manifest-v2.json` dataset is present. Production generation rejects transitions without causal references; synthetic format fixtures are test-only and not accepted evidence. No verified training samples exist. |
| F. Faithful headless simulator | **BLOCKED** | A native `Dedicated.cbp` target and `DEDICATED` code path exist, but `gGame.cpp` advances via network `Select`, real-time `se_GameTime()`, and `eGameObject::s_Timestep`; no deterministic per-step action/result harness or native-parity fixture suite has been established. `examples/headless.rs` is not the authoritative simulation core. |
| G. Deterministic replay and parallel simulation | **PARTIAL** | Canonical planner replay passes for 229 records at checksum `fa1cec27bebf19f5`; route, opponent and recorder isolation regressions pass. Parallel headless match simulation is not implemented or verified. |
| H. Actual simulation throughput | **BLOCKED** | No accepted headless simulator exists to benchmark. No matches/sec, simulation ticks/sec, worker scaling, or match-complexity distribution is reported. |
| I. Kaggle notebook and scripts | **PARTIAL** | Local preflight tests pass (4 tests), notebook parses/compiles, and preflight intentionally exits blocked without dataset/simulator. No authenticated Kaggle kernel, Kaggle runtime smoke, dataset mount, or simulator smoke has been demonstrated. |
| J. RL configuration and evaluation pipeline | **INCOMPLETE** | Planning documentation exists, but data, simulator, episode/action contract, and evaluation prerequisites are not satisfied. No PPO, imitation, self-play training, optimizer step, or model-weight update has run. |

## Current validation snapshot

- Workspace debug: exit 0; engine 42 passed; bridge library 474 passed / 28 ignored; dataset CLI integration 3 passed; recorded-session integration 3 passed.
- Workspace release: same counts, exit 0.
- i686 MSVC bridge debug and release: each 474 passed / 28 ignored; CLI and recorded-session integrations 3 passed each.
- i686 GNU bridge debug: 474 passed / 28 ignored after adding staged MinGW to `PATH`.
- Current-source integrated i686 GNU client: 105/105 build steps; package validator exit 0; 135 manifest files verified.
- Formatting: `cargo fmt --all -- --check` exit 0.
- Strict bridge Clippy: exit 101; 139 current diagnostics. Compared with the saved 159-diagnostic baseline by code/file/message/source text, no new identities were found; baseline toolchain identity is unrecorded. Clippy remains failing.
- Canonical 229-record route/opponent replay and recorder isolation tests pass; route and opponent checksums remain `fa1cec27bebf19f5`.

## Exact blockers / next actions

1. Extend the native transition identity stream with a verifiable causal reference to native event identity where the engine can support it; keep aggregate, multiple, ambiguous, and unavailable outcomes unpromoted. Then prove the full source-observation/action/event chain on fresh captures.
2. Resolve route observation completeness / conservative rim classification with native evidence; do not relabel the preserved incomplete capture.
3. Audit native bot/planner state reads and either capture the complete information set under an approved versioned contract or explicitly redesign the future learning target around captured, verified inputs.
4. Reuse the authoritative native dedicated core if practical, but add a deterministic per-step action/result API rather than treating the current real-time network loop as a simulator. Add parity fixtures for movement, turns, collision, death, and round transitions, then benchmark real parallel matches.
5. Two older candidate processes (PIDs 22336 and 21372) remain responsive but minimized; their precise UI state is unknown and they were left untouched. Do not start another runtime trial until they are closed normally or the operator confirms their state. Then run the new candidate after static checks and capture/reconcile all required streams, including process/build provenance and shutdown.
6. Supply a genuine verified dataset and run train/validation/test leakage checks before any training authorization.
7. Complete Kaggle kernel/runtime smoke after a valid simulator and dataset are available; report credential requirements without exposing secrets.
8. Investigate and resolve or formally disposition strict Clippy diagnostics; do not suppress warnings to make the gate green.

**Final gate:** `READY FOR KAGGLE — NO`.

**Superseded constraint (2026-12-15).** This checklist was written while
training was explicitly prohibited by the active task constraints; the sentence
that recorded that gate has been removed. The Full ML / AI Autonomous
Engineering Mandate supersedes it: reinforcement learning, dataset generation
and training runs are authorized, and `docs/rl-authorization-20261215.md` is the
current policy. The prohibition is kept as a historical record only. The gate
itself does not move: training starts only once the blockers above are closed,
in particular a genuine verified dataset with leakage checks. Blocker 4 (a
deterministic per-step simulator) now has a working implementation — see
`docs/rl-authorization-20261215.md` and `integration/headless/` — but the
dataset and Kaggle blockers are open.

## Audit repair A01 â€” packed-record safe readers

**Status: COMPLETE.** All public offset-reader APIs in the transition, outcome and transition-link record/header pairs now use checked offsets and bounded byte slices. Regression tests cover every field width, valid and invalid boundary offsets, `usize::MAX`, unaligned packed fields, and endian sentinels. Fixed records reject non-exact lengths; chunk arithmetic is checked before allocation. Wire sizes/layouts remain 112, 92 and 96 bytes.

Debug and release A01 regressions pass (3 passed in each profile); workspace debug/release and bridge CLI/recorded-session integration tests pass. Native C++ ABI assertions confirm the three wire sizes and transition-link alignment/offsets. The target-scoped `git diff --cached --check` passed using a temporary alternate Git index/object directory for the three untracked modules; the repository index and object database were unchanged. The unrelated `integration/original-source.patch` whitespace does not affect this scoped gate. Details and commands are in `docs/rl-readiness-execution-journal.md`.
## Audit repair A02 â€” C ABI session-ID buffer safety

**Status: COMPLETE.** The exported `#[unsafe(no_mangle)] unsafe extern "C"` setter keeps its existing ABI signature and session-ID semantics. It rejects null or non-32 lengths before reading, consumes exactly 32 readable ASCII hex bytes without requiring NUL, decodes into temporary storage, and commits only after complete validation. The guard-page regression directly calls the exported setter with the 32-byte span ending at `PAGE_NOACCESS`; malformed input leaves the current ID unchanged. The C header declaration was checked against the function-pointer signature with a native C++ `static_assert`; Rust recorder binding now uses the same setter. Workspace debug/release, i686 GNU/MSVC bridge, integration, formatting and scoped whitespace checks pass. Exact evidence is in the journal. A03 remains untouched.
## Audit repair A03 ï¿½ dataset training eligibility

**Status: COMPLETE (containment).** Structural validity and content integrity are separate from training eligibility. DATASETv2 file/manifest/hash validity cannot establish native training authority. Current schema lacks the independent session-bound causal proof and origin policy required for a positive result, so every file-only path withholds eligibility. Production transition matching remains fail-closed.

- New manifests use `eligible_count=0`; legacy manifest counters are treated as bounded metadata and never as proof. Migration clears legacy eligibility claims and recomputes the digest while preserving sample/chunk bytes.
- Validator and CLI report structural validity independently; JSON and inspect output explicitly say `NOT_ESTABLISHED`. Structural validation's success exit code does not authorize training.
- Direct regressions cover fully self-verified synthetic samples, missing/unverified/ambiguous/aggregate/unavailable causal claims, empty and corrupted files, CLI exit codes, and migration normalization.
- Debug and release workspace suites pass; focused dataset tests 142 passed / 2 ignored; dataset CLI 3/3; recorded-session integration 3/3; formatting and scoped whitespace checks pass. Exact commands and results are in the execution journal.

Training/data readiness gate E remains **BLOCKED** until independently established causal references, genuine provenance and a qualifying dataset exist. No A01/A02 rework, dataset generation or training was performed here.

## Audit repair B01 ï¿½ FFI statuses and stats contracts

**Status: COMPLETE.** Transition, outcome and transition-link begin calls now report `-1` disabled, `0` invalid/startup error, and `1` only after successful startup. Outcome current and final stats report `sizeof(OutcomeRecorderStats)`. Rust signed return types now match the C `int` declarations for the session-ID setter and offline-linkage function; callers and ABI documentation are aligned.

The linked i686 GNU native C fixture verifies disabled/error/success states, stats sizes through C output pointers, setter/offline-linkage return signatures and values. It compiles with `-Wall -Wextra -Werror`; debug and release linked executables both pass. Focused debug/release tests, workspace debug/release tests, formatting and scoped whitespace checks pass. Exact commands and suite counts are in the execution journal.

**B03 is now unblocked** because its B01 prerequisite is satisfied. B03 and C01 have not been changed or started; C01 remains dependent on B03.

B01 supersedes the A02 journal's earlier signedness observation: the setter keeps its pointer and `uint32_t` length parameters, and its Rust return is now `i32` to match the C `int` declaration. A02's bounded 32-byte read contract and tests remain unchanged.

## Audit repair B03 - native rebuild and ABI coverage

**Status: COMPLETE.** The B01 prerequisite is satisfied. Canonical headers are staged and hash-checked by `integration/stage_bridge_headers.py`; C++ field/width/size/alignment/enum/function-signature assertions are in `integration/include/arena_abi_assertions.hpp`; Rust compile-time layout sentinels cover the shared records, observation structures and stats. The compiler dependency inventory checks all translation units and exact header resolution. The integrated PE validator now requires transition, outcome, transition-link, route, native-event and native capture-hook symbols.

New regressions include the strict C-to-Rust recorder/event round trip under both bridge-flag settings, missing-event-export and offset-mismatch negative checks, and class layout plus cross-object `eDeath` throw/catch checks. A fresh 105-unit GNU native client was packaged and validated from the pinned local inputs. Its executable SHA-256 is `37a4d8f7ce67b6d73fead66ad5cb835bd5a8a0bf80dc64bb55160d3cb33805c7`; inventory is `build/b03-clean-native-20261212-a/bridge-source-inventory-final2.json` (104 TU dependency lists, 280 file hashes).

Host workspace debug/release passed (engine 42, bridge 482 passed / 28 ignored, dataset CLI 3, recorded-session integration 3). i686 GNU and MSVC bridge debug/release runs each passed (482 passed / 28 ignored). Native fixture, negative tests, exact-package PE/import/resource/symbol validation, formatting and scoped diff checks passed. Exact commands, pinned source revisions, changed-file inventory and compiler warnings are recorded in `docs/rl-readiness-execution-journal.md`.

**C01 is unblocked and remains not started.** No recording, dataset generation or RL training was performed. No staging or commit was performed.
## Audit repair C01 â€” bounded recording capacity

**Status: IMPLEMENTED; verification in progress.** Route capture capacity is bounded at 4,096 observations: five minutes at up to 12.8 observations/second (3,840 expected), with a hard incomplete status beyond capacity. Existing v1 record encoding and ABI remain unchanged. Native summaries now expose remaining route capacity and totals for all recording streams. Stage 1 and Stage 2 designs are updated. Boundary/readback/conservation and over-budget refusal regressions are added. See the execution journal for exact commands/results; full-length live capture acceptance remains outstanding.
C01 refinement: route chunks are grouped into four hard-bounded segments of 64 chunks (1,024 observations) each. `segments-v1.csv` uses atomic partial/final writing and readback, explicit chunk and record boundaries, first/last route keys, per-segment manifest-row SHA-256, previous-receipt SHA-256 and a receipt hash. Flat ARNROU01 chunks and manifest rows remain in place. New manifests require segment receipts; legacy manifests without the marker remain readable. Reconciliation rejects missing, partial, or altered receipts. At 1,025 observations, chunk 64 begins segment 1; over 4,096 observations produces capacity drops and an incomplete manifest.
### C01 verification status (2026-12-13)

**IMPLEMENTED; automated acceptance checks PASS; finding remains OPEN.** The route recorder has four 1,024-record receipt segments, 4,096 hard capacity, unchanged ARNROU01 bytes and 96-byte stats ABI, with fail-closed over-budget handling. Host debug/release workspace, focused rollover/overflow/failure tests, focused i686 GNU debug/release tests, native GNU relink, formatting and scoped whitespace checks passed. Exact commands and executable hash are recorded in the journal. The audit requires two real full-length capture sessions; neither has been performed, so C01 is not marked COMPLETE. C02 remains blocked on B02, B04 and C01.

### C01 full-length capture acceptance attempt (2026-12-13)

**Status: NOT COMPLETE â€” both required sessions were not run.** The repository documents the workload as five minutes at up to 12.8 submitted observations/second (3,840 expected; 4,096 hard capacity). The production capture path requires actual Local Game play and normal shutdown; no noninteractive gameplay driver is available. The benchmark script and prior ~16â€“17-second live sessions are not substitutes. No new capture directories or artifacts were created, and no reconciliation command was run.

| Session | New capture path | Command / run | Reconciliation | Result |
|---|---|---|---|---|
| 1 | None | Not run; requires manual Local Game play | Not run; no new evidence | Not evaluated; no pass |
| 2 | None | Not run; requires manual Local Game play | Not run; no new evidence | Not evaluated; no pass |

The exact GPT-3 source files `02-complete-bug-register.md`, `06-complete-repair-guide.md`, and `07-final-prioritized-roadmap.md` are absent from this workspace, so the full original audit text was unavailable; the requirements already copied into the C01 entry and Stage 1/2 documents specify the five-minute envelope. Required next action and reconciliation command are recorded in the execution journal. Keep C01 open until two independent, whole-session reconciliations pass all route receipt/count/digest/conservation checks and audit-required transition/outcome/linkage evidence checks.

**Launch procedure diagnosis:** `build/c01-native-verification-20261213-a` is an un-staged build tree, not standalone; it lacks required DLLs and game data. A separate runtime package copy now exists at `build/c01-native-package-20261213-a`, preserving the C01 executable hash, with required DLLs/data and isolated user profiles. Menu-only check passed (12 seconds live, title `Armagetron Advanced`, normal exit 0), with recording disabled. The independent Python package validator could not launch due loader exit `-1073741515`, so its validation is not claimed. See journal for the full PowerShell launch command and smoke profile. No capture was started; this resolves launch setup only and does not change C01 acceptance status.

### C01 first real session forensic result (2026-12-13)

**Session 1: FAIL; preserve as raw evidence.** `artifacts/c01-live-20261213-085019/var/arena-route` remains untouched. The shutdown ledger proves 4,353 valid submissions = 4,223 enqueued + 130 queue drops; 4,223 enqueued = 2,642 persisted + 1,581 worker capacity drops, with 0 rejects, enqueue failures, persistence failures, outstanding records, write errors, or worker failure. The run sampled at 14.3058 Hz over 304.212 seconds, above the 12.8 Hz requirement and 4,096 hard cap. The manifest references 256 checked route files/2,642 records; all four 64-row segment receipt ranges and hash links are consistent, with no receipt mismatch. Ninety-six rows carry loss gaps. The release validator on an untouched byte-copy fixture reproduced exit 1, 256 rows/files and 2,642 records: 1 `DeclaredIncomplete`, 96 `LossGap`, 2,642 `IncompleteEvidence`, 1 `ShutdownReportedIncomplete`.

`IncompleteEvidence` is geometric evidence incompleteness, while `LossGap` is known record loss. `DeclaredIncomplete` and `ShutdownReportedIncomplete` correctly reflect fail-closed recorder state. Root recorder defect: each loss-epoch boundary flushed a partial chunk and exhausted the fixed 256 chunk slots early; the worker then dropped 1,581 more enqueued records. A targeted fix in `route_record.rs` keeps partial chunks open across loss epochs and marks their gap, without weakening fail-closed checks. Debug/release regression tests confirm 4,096 records across frequent gaps fill the 256 chunks without capacity waste and still reconcile incomplete. Transition/outcome/link/native event sidecars were separately checked: 80/79/80/179 records respectively; hashes, headers, lengths and session bindings match, with zero sidecar write/drop errors. All transitions and links remain truncated/unverified; all 79 outcomes pass the record-level verification predicate. Exact detail and test commands are in the execution journal.

**Next action:** do not start session 2. Relink/repackage and verify the fixed C01 build, then perform a fresh first-session attempt within the 12.8 Hz / 4,096-record envelope and reconcile it. Only after that session passes should session 2 proceed. C01 remains **INCOMPLETE**; the failed session does not count toward the two passing captures.

### C01 rebuilt package and pre-capture status (2026-12-13)

**Build/package PASS; live capture not started; C01 remains INCOMPLETE.** Rebuilt the fixed C01 native executable and staged isolated runtime package `build/c01-native-package-20261213-b`. Executable SHA-256 is `5cab39d57e3a5fecc4572b01c0c0c33c3e516dd95d2a53d7eb88aa8a8cc0d584`; package contains 135 manifest rows plus manifest, required nine DLLs, and all runtime data directories. Static integrated-package validation report: `artifacts/c01-fixed-package-validation-20261213.log`; recording-disabled interactive smoke passed with a live `Armagetron Advanced` window and exit 0 at `artifacts/c01-fixed-package-smoke-20261213-092827`.

The native sampler now explicitly limits submissions to 12.8 Hz using a monotonic clock and reports skipped simulation steps. Full five-minute capture uses `RETROCYCLES_ARENA_BENCH_MODE=capture-only`, `RETROCYCLES_ARENA_BENCH_SECONDS=300`, route recording and diagnostics enabled. This does not hide loss: queue drops, worker drops, invalid observations, write failures, and incomplete shutdown remain rejection conditions. A genuine Local Game operator is still required. Session 1 has not started; no fresh capture path exists and no session 2 may start.

| Session | Capture path | Result |
|---|---|---|
| 1 | Not created | Awaiting operator-run full five-minute Local Game capture; no reconciliation yet |
| 2 | Not created | Blocked until session 1 passes whole-session reconciliation |

Exact build commands, package/validator record, smoke results, and the full interactive PowerShell launch procedure are in the latest C01 section of the execution journal. After the operator completes session 1, preserve the whole profile and independently reconcile route totals/receipts/provenance/geometry/loss/shutdown and transition, outcome, transition-link, and native-event sidecars. **C01 is not accepted.**

Package note: the post-validation smoke launch generated `build/c01-native-package-20261213-b/stdout.txt`, which is retained as runtime output and is not listed in the 135-row package manifest. Current directory count is 137 files including manifest and stdout; the executable hash is unchanged.


### C01 session 1 forensic result (2026-12-13)

**Session 1 FAIL; session 2 remains blocked; C01 NOT ACCEPTED.** Original profile `artifacts/c01-session1-profile-20261213-093520` was read only. A 132-file copy at `target/c01-session1-forensic-copy-20261213-104000` was hash-compared to the original and used for validator/decoder diagnostics.

Recorder-measured duration: provenance 300.777561 seconds, benchmark window 300.522 seconds. Sampling summary: 46,595 steps, 2,626 valid observations, 0 rejections, 43,969 skipped steps, 8.85417 Hz over first-to-last samples (8.738 Hz across the full window). This is below the 12.8 Hz maximum. Ledger: 2,626 submissions = 2,598 enqueued + 28 queue drops; 2,598 enqueued = 1,760 persisted + 838 worker drops; 0 persistence failures/outstanding, 1 sequence/write error. Chunks: 110/110 valid, 16 each; two chained receipts cover 1,024 + 736 records. No chunk/checksum/row-digest/receipt/provenance mismatch was reported. There are 19 `LossGap` chunk markers for real producer queue pressure.

Validator replay on the copied profile exited 1: 1 `DeclaredIncomplete`, 1,760 `IncompleteEvidence`, 19 `LossGap`, 1 `ShutdownReportedIncomplete`. Decoder classification: 847 records have a present 11-edge rim and local player but fail strict convex-rim verification because nearly collinear f32-derived turns have tiny mixed signs; 913 records have no local-player state after elimination. The geometry is not absent; the validator cannot certify the first group. Transition/outcome/link/native-event sidecars independently decode and match the same session: 56 transitions (all truncated/unverified), 72 outcomes (all verified), 56 links (all truncated/unverified, no outcome links), 146 native events (integrity valid, no drops/errors). Sidecar integrity is not causal linkage.

Route worker stopped before the route stream reached the capture-window end: persisted data ends at generation 13/tick 31,574 while sidecars extend through tick 46,594. The shutdown tuple and source isolate the `validate_next` sequence-order rejection branch. Native validation already checks ABI/key fields and finite times; within one generation the remaining rejected invariant is non-advancing simulation time. The captured offending key was not persisted, so its exact value cannot be reconstructed. A regression reproducing a same-generation timestamp regression failed before the fix because the writer emitted no `write-errors-v1.csv`; it passes after the targeted fix records the rejected/prior keys and marks the final chunk failed. The sampler also now skips non-advancing source times and accounts for these separately. No validation rule or loss indicator was weakened.

Tests: route recorder release suite 60 passed / 2 ignored; C++ sampler helper regression passed; native source syntax-only compile passed (existing CRT macro warning); formatting and scoped diff checks passed. The corrected native executable has not been relinked/repackaged. The detailed reconciliation and exact commands are in the latest C01 journal section. The original profile remains untouched.

**Next dependency:** rebuild/repackage the corrected executable, then run a fresh full-length session 1 and reconcile it. Session 2 stays blocked until session 1 passes and is independently reviewed. C01 remains incomplete; C02 continues to require its other roadmap prerequisites plus C01.

Session 1 segment endpoint keys and provenance cross-check: segment 0 `2:1:1:1:0000000000000000`–`2:8:8:18392:4018ccdc80000000`; segment 1 `2:8:8:18410:40192013a0000000`–`2:13:13:31574:40052c92a0000000`. Main provenance digest matches its manifest binding; process start time is unknown, and the provenance finalizing marker does not mean clean shutdown.

### C01 corrected native package and smoke verification (2026-12-13)

**Build/package/static validation/recording-disabled startup smoke PASS. C01 remains INCOMPLETE; live session 1 has not started.** Fresh isolated release target and native build tree are `target/c01-cargo-target-20261213-c` and `build/c01-native-verification-20261213-c`. The relink compiled the corrected `observation.cpp` and passed Ninja 2/2; executable SHA-256 is `1303281E852B36BA17C6DB6659BF133781F3DF07310F2864614B2A5181454675` (12,368,372 bytes). Fresh package: `build/c01-native-package-20261213-d`; 135 manifest rows, all independently hash-verified; manifest SHA-256 `7F71206784B2D0879671DD28EF536B6AB04879B3D1C607F93EEBCD5C485F81D7`. Static validator passed PE32/imports/nine DLLs/resources/bridge symbols (`artifacts/c01-package-validation-20261213-d.json`). Recording-disabled smoke passed: live `Armagetron Advanced` window for 12 seconds and normal exit 0 (`artifacts/c01-package-smoke-20261213-102919`); package runtime `stdout.txt` is retained, unmanifested.

Focused recorder regression passed 1/1 and C++ sampler policy test passed. Build/relink logs and details, including a preserved failed Python 3.9 staging attempt caused by `Path.write_text(newline=...)` incompatibility, are in the execution journal. No live capture was launched.

**Next dependency:** operator manually runs the prepared fresh full 300-second C01 session 1 with `RETROCYCLES_ARENA_ROUTE_RECORD=1`, diagnostics enabled, `capture-only`, 300 seconds, and the fresh isolated profile; verifies the game window before play, closes normally, and submits the complete profile for route and independent sidecar reconciliation. Do not start session 2 until session 1 passes and receives independent review. C01 is not accepted.

### C01 fresh session 1 failure: read-only diagnosis (2026-12-13)

**FAIL; C01 remains INCOMPLETE; session 2 is blocked.** Profile `artifacts/c01-session1-profile-20261213-103901` was inspected read-only. The existing validator output reports 169 manifest rows/files, 2,701 recovered records, 2,701 `IncompleteEvidence`, 13 `LossGap`, one `DeclaredIncomplete`, and one `ShutdownReportedIncomplete`; no chunk/checksum/receipt/row-digest/provenance mismatch was reported.

Confirmed reasons for `IncompleteEvidence`: 1,312 records have a local-player flag and 11 known-rim edges but fail the strict convex-rim test on mixed signed turns; 1,389 records contain one player and no local-player flag. The validator correctly identifies incomplete route input, not corrupt persisted bytes. The 16 queue-full losses are separate real recording loss: 2,717 submissions = 2,701 enqueued + 16 drops; all 2,701 enqueued records persisted, with zero worker, capacity, or persistence failures. Although measured duration was 300.191210 seconds and mean capture rate 9.05436 Hz, the production recorder queue is configured for one pending record, and those 16 full returns invalidate the fail-closed session.

The 169 chunks total 2,701 records and 3 receipt segments reconcile (1,024 + 1,024 + 653). Thirteen `gap_before` chunks represent loss boundaries, not the number dropped; no evidence indicates premature partial-chunk flushing recurred. Sidecars: 59 transitions (all truncated/unverified), 76 outcomes (all record-level verified), 59 transition links (all truncated/unverified, `has_outcome=0`), and 154 native events (length/SHA/session valid; 0 drops/write errors). Sidecar integrity does not prove causal linkage.

**Next dependency:** make a focused, bounded production queue-capacity repair with accounting/drop regression coverage, then establish a supported full-session workload with certified convex rim geometry and local-player evidence throughout. Rebuild/revalidate before a fresh session-1 capture. Do not start session 2; C01 is not accepted. Detailed source references and confirmed-vs-inferred findings are in the execution journal.

### Latest C01 preparation status (2026-12-13)

| Gate | Result | Evidence |
| --- | --- | --- |
| Production queue bound | PASS | `Recorder::start` now selects 8 pending records; queue remains bounded/nonblocking and any drop still marks loss and incomplete shutdown. Worst-case queue payload bound: 8 × 201,984 = 1,615,872 bytes (~1.54 MiB), excluding allocator/channel metadata; worker chunk memory is additional. |
| Queue regressions | PASS | Eight slots saturate, one drop is accounted, accepted submissions recover after drain, conservation holds, loss gap remains visible, shutdown stays incomplete. |
| Local marker source diagnosis | ROOT CAUSE CONFIRMED; PER-ROW LINKAGE ABSENT | Ladderlog explicitly records Player 1 entering, 20 `DEATH_FRAG player_1` events, and 19 AI-team round wins. Native round cleanup clears the player's grid cycle; the sampler only marks a matching current cycle. The capture does not causally link each of the 1,389 rows to an individual death. |
| Strict rim workload candidate | SOURCE CHECK PASS / LIVE CHECK PENDING | Default package selects a square map with collinear rim subdivisions; candidate bundled 40-gon source map has 40 positive closed turns. Native transformed geometry is checked by the new opt-in preflight. Strict acceptance unchanged. |
| Preflight implementation | CODE/TEST PASS; LIVE NOT RUN | New diagnostic evaluates local marker and strict rim independently; recording is forced off. Requires manual Local Game play for the full 300-second window, >=299 seconds observed, and >=100 samples. |
| Bridge and native tests | PASS | Debug/release bridge suites: 488 passed, 0 failed, 28 ignored each; C++ sampler test and C-to-Rust ABI roundtrip with/without bridge flag passed. |
| Native build/package | PASS | New package `build/c01-native-package-20261213-f`; executable SHA-256 `E43BEA0DBB292743A70C785CDC683E94AEEB0B991C805BEB232CA5387733ADAF`; static PE/import/resource/symbol validation passed; 135 manifest hashes rechecked. |
| Recording-disabled smoke | PASS | `artifacts/c01-package-smoke-20261213-f`: live `Armagetron Advanced` menu for 10 seconds, normal close, exit 0. |
| Fresh five-minute Session1 | NOT STARTED | Await manual preflight and explicit approval. Session2, dataset admission, and RL remain blocked. |

**Exact preflight command:**

```powershell
.\integration\run_c01_local_game_preflight.ps1 `
  -Package 'build/c01-native-package-20261213-f' `
  -ExpectedExecutableSha256 'E43BEA0DBB292743A70C785CDC683E94AEEB0B991C805BEB232CA5387733ADAF'
```

It starts a unique profile with `integration/c01-local-game-capture.autoexec.cfg` (40-gon map, one AI at IQ 0, larger arena, adaptive AI off), sets `RETROCYCLES_ARENA_ROUTE_RECORD=0`, and checks the full 300-second diagnostic window. It only passes with >=100 valid samples, >=299 seconds, zero local-marker misses, zero strict-rim failures, zero invalid observations, and no route directory. The operator must manually select **Play Game → Local Game**, play through the full window, and close normally. This recording-disabled preflight has not yet been run. If it passes, seek approval before a new five-minute Session1 capture; if it fails, diagnose before capture. C01 is **NOT ACCEPTED**.

### C01 diagnostic instrumentation package (2026-12-13)

| Gate | Result | Evidence |
| --- | --- | --- |
| Recording-disabled diagnostic detail | CODE/TEST PASS | Opt-in output reports requested/effective map and fallback, local-cycle absence reason, strict rim rejection code, edge/vertex counts and geometry stability; a first-sample endpoint CSV is separate from recording. Preflight requires a stable 40-edge/40-vertex runtime ring. Strict rim acceptance is unchanged. |
| Focused regression, formatting and diff | PASS | Focused release route preflight test passed; `cargo fmt --all -- --check`, scoped `git diff --check`, and PowerShell script parse passed. |
| Isolated native build/package | PASS WITH VALIDATOR LIMITATION | Package `build/c01-native-package-20261213-h`; executable SHA-256 `A7FF0E48D27076B4991B8BDD9575817DA8E6F3AB37E18794369A33B04D0A53D0`; 135 manifest hashes verified. Direct PE/import/resource/41-symbol checks passed. The Python validator was unavailable (`python.exe` and `py.exe` absent). |
| Recording-disabled startup smoke | PASS | `artifacts/c01-diagnostic-smoke-20261213-h/smoke.json`: live game window, normal exit 0, no `arena-route`. |
| New full-length diagnostic preflight | NOT RUN | Manual only; no diagnostic preflight or capture was started. |
| C01 acceptance | FAILED / INCOMPLETE | No session is authorized until the diagnostic preflight passes and the required review/approval is obtained. |

**Exact next command:**

```powershell
.\integration\run_c01_local_game_preflight.ps1 `
  -Package 'build/c01-native-package-20261213-h' `
  -ExpectedExecutableSha256 'A7FF0E48D27076B4991B8BDD9575817DA8E6F3AB37E18794369A33B04D0A53D0'
```

Manually play Local Game for the complete 300-second window and keep Player 1 alive. This diagnostic is recording-disabled. Inspect map identity/fallback, local reason totals, strict rim rejection totals and `arena-preflight-geometry.csv`. Do not start either C01 capture until the preflight passes.

### Final diagnostic package (supersedes package H)

Package `build/c01-native-package-20261213-i` includes the final zero/one/multiple local marker counters and per-window geometry stability checks. Executable SHA-256: `5475594267F2398112542B638982B81156B7EFE6F71614CDB2E54B57ECDC15C7`; 135 manifest rows and direct static validation passed. Recording-disabled smoke passed at `artifacts/c01-diagnostic-smoke-20261213-i/smoke.json`. The Python package validator could not be run because no Python interpreter is available; PE/import/resource/symbol and hash checks passed directly.

```powershell
.\integration\run_c01_local_game_preflight.ps1 `
  -Package 'build/c01-native-package-20261213-i' `
  -ExpectedExecutableSha256 '5475594267F2398112542B638982B81156B7EFE6F71614CDB2E54B57ECDC15C7'
```

Preflight requires the effective non-fallback 40-gon, stable 40-edge/40-vertex geometry, one local marker per observation, and all prior duration/sample/zero-failure conditions. No live preflight or capture has been run; C01 remains incomplete.

### Current package after production-isolation refinement

The added local-player diagnostic scan runs only when `RETROCYCLES_ARENA_PREFLIGHT=1`. Current isolated package: `build/c01-native-package-20261213-j`; executable SHA-256 `AF2BA1A73A98DB9506C09CF2B187151196E25AC3D40BE1F8740B3B552AB5B62E`; manifest has 135 verified rows, SHA-256 `841C4A836F1D8D4171A01A845B5223E3CC0FEF6A0C65614FF17F1677F5F6E39A`. Direct static checks and recording-disabled smoke passed. Python package validator unavailable; see journal for details. This J package supersedes earlier G/H/I diagnostics.

```powershell
.\integration\run_c01_local_game_preflight.ps1 `
  -Package 'build/c01-native-package-20261213-j' `
  -ExpectedExecutableSha256 'AF2BA1A73A98DB9506C09CF2B187151196E25AC3D40BE1F8740B3B552AB5B62E'
```

The full-length diagnostic remains a manual next step. C01 is still failed and no session capture should start before it passes.

### C01 native closed-map MixedTurn repair and package (2026-12-13)

**Geometry extraction repair: PASS. C01 acceptance: INCOMPLETE.** The closed source 40-gon passes the unchanged Rust strict predicate. Native parser/grid processing yields 61 closed fragments; exact checking of float-rounded internal split points reports 48 positive and 13 negative turns and correctly returns `MixedTurnDirection=7`. The failure is from native subdivision precision, not an open/concave source polygon or edge ordering. No map geometry or strict predicate was changed.

`gParser::DrawRim` now assigns source edge identity/endpoints, `gWallRim::Split` propagates them to child fragments, and the route observation sampler emits each authored edge once using this explicit identity. Raw collision/grid fragments remain untouched. The actual native parser/grid harness sends both raw fragments and source-edge geometry through the Rust preflight API: raw = 61/61, closed, strict rejection 7; source edges = 40/40, strict rejection 0. The original open-map rejection regression remains in the focused C01 test set.

Release bridge tests: 492 passed, 0 failed, 28 ignored. C++ sampler regression passed; native Windows build completed 105/105. New package `build/c01-native-package-20261213-mixedturn-a`, executable SHA-256 `0986BEA43491D389207ACE4C992B3D0A2AE93BA9A35B176B04D1E65DCEA98E04`; manifest SHA-256 `BCC6A01D47A4E21A056C614D8BA784BBB5A824FF043A28A17E6F736B9E942235`, all 137 rows verified. Static package validation passed. No game, preflight, or capture was launched.

**Next dependency:** manually run the recording-disabled 300-second preflight using the exact command in the latest journal entry. Do not start Session 1 until the complete preflight passes. Both five-minute captures, independent review, and full reconciliation remain required; C01 is not complete.
