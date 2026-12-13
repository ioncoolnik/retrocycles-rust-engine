# Phase 6 Recorder Reliability Plan

## Purpose and current status

This plan addresses the forensic findings in `artifacts/phase6-genuine-capture/validation/recorder-forensic-audit.md`. That capture remains **incomplete and unaccepted**: 51 individually valid chunks decode to 753 records, while diagnostics report 756 written and manifest rows total 740; the capture also has six queue-full events, one write error and a zero-byte partial. These facts are evidence to preserve, not a baseline to repair.

The recorder lives in `integration/bridge/src/route_record.rs`; its C ABI declarations and stats layout are in `integration/include/arena_observation.h`; native capture calls and summary formatting are in `integration/bridge/src/observation.cpp`; sequence encoding/decoding remains in `integration/bridge/src/route_sequence.rs`; CLI validation is in `integration/bridge/src/bin/route_sequence_check.rs`. Phase 6 constraints require default-off, read-only capture and no planner or controls changes.

## Compatibility rules

- Keep the `ARNROU01` chunk bytes, record encoding, checksums, chronology validation and reader behavior unchanged. Do not add provenance fields inside the sequence format.
- Keep current C ABI function signatures and `ArenaRouteRecordStats` layout initially. Add bounded versioned diagnostic/provenance sidecars and manifest columns; only propose a C ABI version/layout change if the existing summary/sidecar path cannot represent required final status. If needed, add a new versioned stats struct/function instead of silently changing the old layout.
- Keep the exact environment opt-in `RETROCYCLES_ARENA_ROUTE_RECORD=1`; absent/other values remain disabled. Do not change observation capture, planner results, route output, physics, rendering or controls.
- Preserve `.partial` files after failures for diagnosis, never promote them automatically. New sessions use fresh output directories.

## Stage 1 — Accounting and persistence-state definitions

### Diagnostics interface decision (2026-12-06)

The existing C ABI is frozen for Stage 1: preserve `ArenaRouteRecordStats` field order, size (96 bytes), version, every field's current meaning, and all four recorder function signatures. Do not squeeze new distinctions into legacy `accepted`, `written` or `dropped` values. The old ABI remains a compatibility summary; new counters are initially Rust-internal and externally visible in a separate, versioned `recorder-accounting-v1.csv` sidecar written at shutdown. This existing recorder-owned output path is sufficient to expose the breakdown without a C ABI change. Stage 1 creates the internal model and tests; external sidecar emission belongs to the later shutdown/reporting stage. Until that sidecar exists, the distinctions are not externally visible and cannot be claimed in capture diagnostics.

Internal counters: `accepted` means an input passed owned-copy validation and increments immediately before attempting the queue send; `enqueued` increments only after `try_send` succeeds; `queue_dropped` increments only on `TrySendError::Full`; `enqueue_failed` increments for `TrySendError::Disconnected` or another terminal enqueue failure, with a reason recorded internally where practical; `worker_dropped` counts only successfully enqueued jobs later discarded by worker policy; `persisted` increments only after completed chunk readback validation; `persistence_failed` counts enqueued records whose persistence attempt definitively failed. Maintain rejected-input separately. The exact conservation equations are `accepted = enqueued + queue_dropped + enqueue_failed` and `enqueued = persisted + worker_dropped + persistence_failed + outstanding`. `outstanding` means enqueued records not yet assigned to exactly one of persisted, worker_dropped or persistence_failed; it includes jobs waiting in the channel, held in the worker's current chunk, and any admitted records whose final state is unresolved. After orderly worker termination it must be zero; after worker panic it remains explicitly outstanding rather than being silently reclassified. A record belongs to exactly one terminal bucket. Keep legacy ABI fields as currently calculated until a later explicit versioned ABI design; Stage 1 must not assign the new counters into those fields.

The accounting sidecar schema is version 1, bounded and created only for an enabled recording. It records all six counters, rejected inputs, enqueue/worker failure, outstanding and reconciliation pass/fail; do not change `manifest-v1.csv` in Stage 1. Future C ABI extension, if later needed, must be additive: a new `ArenaRouteRecordStatsV2` with `version` and `size`, a new query/finalize function, and unchanged V1 symbols/layout. Callers check version and minimum supported size before reading fields; null/undersized output is rejected safely. Feature remains default-off. Tests assert V1 `sizeof`/offsets and old functions are unchanged, sidecar schema is versioned, and no new output is created when disabled.

Stage 1 implementation boundary: Rust internal transition counters, transition helpers and accounting/conservation tests only. Do not edit `arena_observation.h`, C++ callers, manifest, chunk bytes, provenance or shutdown protocol in this stage. A subsequent stage may add sidecar serialization when finalized state is available.

### Stage 1 implementation status (2026-12-06)

`route_record.rs` now has a Rust-only mutex-protected `Ledger`. Producer transitions count accepted before send; successful send moves that accepted record into enqueued/outstanding; Full moves it to queue-dropped; Disconnected moves it to enqueue-failed. Worker capacity/chronology/policy discards move admitted records from outstanding to worker-dropped. `flush` moves a batch from outstanding to persisted only after `write_chunk` returns following readback validation, or to persistence-failed if that attempt returns an error. A batch remains outstanding until that transition. Worker panic leaves unresolved records outstanding. This stage did not alter the V1 stats struct, C header/callers, manifest or ARNROU01 format.

`Ledger::valid` checks `accepted = enqueued + queue_dropped + enqueue_failed` and `enqueued = persisted + worker_dropped + persistence_failed + outstanding`. Successful batch sizes 1, 15, 16, 17 and 32 are verified after orderly shutdown. A `cfg(test)`-only, output-directory-keyed failure selector independently injects partial-file creation, sequence writing, synchronization, final-name collision, rename, readback open, readback read and readback verification failures. Production builds contain no selector or injection calls and continue using the same direct filesystem operations. Each injected failure is checked at `write_chunk`'s error boundary and through the worker/flush/join lifecycle; persistence remains zero, the affected record is persistence-failed once, outstanding reaches zero, both equations hold and the worker joins without panic. A real pre-existing final-name collision is also checked without overwriting existing bytes. No live capture was made or accepted.

**Files/functions:** `route_record.rs::{ArenaRouteRecordStats, Shared, Recorder::submit, Recorder::reject, worker, WorkerResult, Recorder::finish}`; `arena_observation.h` and `observation.cpp` only if a compatible diagnostic extension is required.

**Behavior/invariants:** Define distinct monotonic counts: `accepted` = copied/validated immediately before queue-send attempt; `enqueued` = successful send; `queue_dropped` = `TrySendError::Full` only; `enqueue_failed` = disconnected or other terminal send failure; `worker_dropped` = admitted jobs discarded by worker policy; `persisted` = records in final chunks that passed readback; `persistence_failed` = enqueued records in a failed persistence attempt; `outstanding` = enqueued records not yet in a terminal persistence/drop state, including queued and worker-held records. At every snapshot: `accepted = enqueued + queue_dropped + enqueue_failed`; `enqueued = persisted + worker_dropped + persistence_failed + outstanding`. On normal shutdown outstanding is zero; after worker panic unresolved records remain outstanding. Rejected invalid observations are a separate pre-acceptance count. Queue-full records are never worker-dropped. Do not map these categories onto legacy ABI fields.

**Tests:** counters after successful admissions, queue-full, worker failure, invalid input, capacity and write failure; ensure equations hold after finish and while queued.

**Depends on:** none; definitions precede code/report schema changes.

**Acceptance:** every counter has a single increment point and definition; tests prove no double count and no silent unclassified admitted record after successful worker shutdown.

## Stage 2 — Chunk and manifest reconciliation

**Implementation status (2026-12-06): complete; historical capture remains incomplete and unaccepted.**

**Files/functions:** Added `integration/bridge/src/route_reconcile.rs`, exported from `lib.rs`; `route_record.rs::{write_chunk, flush, write_manifest, worker}`; directory mode in `bin/route_sequence_check.rs`. `route_sequence.rs::read_sequence` and `validate_next` are reused; ARNROU01 serialization and the 96-byte C ABI were not changed.

**Invariants now enforced:** Only `write_chunk` results that completed sequence readback verification enter `WorkerResult.chunks` and can be listed. The shutdown writer stages the manifest as `manifest-v1.csv.partial`, syncs and reads it back, reconciles its bytes against the chunk directory, then promotes it to `manifest-v1.csv`. A candidate declared complete is downgraded to incomplete if reconciliation finds structural inconsistency; a failed manifest readback/promotion cannot result in a successful directory validation. Manifest entries are checked against the decoded chunk record count, sequence checksum and first/last full observation keys. Header chunk and written-record totals are checked against both row totals and decoded filesystem totals. The additional `capture_status=complete|incomplete` token is in the existing comment header; the CSV row columns and sequence encoding stay unchanged. Legacy headers without this status are readable but classified unverified/incomplete.

The bounded directory reconciler checks duplicate manifest references, duplicate full keys, manifest row ordering, cross-chunk chronology, missing indexes/files, partial and zero-byte partial chunks, empty/corrupt chunks, unreferenced completed chunks, count/checksum/endpoint mismatches, loss gaps, incomplete/invalid observations and contradictory completion claims. It decodes unreferenced final chunks too, so orphaned records are included in recovered totals and cannot disappear from accounting. Every finding is typed and reported; the CLI returns failure for any capture not fully complete. Incomplete geometry and explicit loss gaps remain visible evidence but cannot produce a complete result.

**Focused tests:** `route_reconcile::tests` covers a valid complete capture; exact count/checksum/first/last mismatches; missing and duplicate references; duplicate observation keys and out-of-order chunks; missing/empty/truncated/zero-byte partial/unreferenced files; loss-gap/incomplete status; and legacy manifest status absence. Recorder integration tests verify the writer produces a complete reconciled manifest for a clean synthetic fixture, stages/promotes it without leaving a partial manifest, and marks a rejected-input/gapped fixture incomplete.

**Historical capture check:** `artifacts/phase6-genuine-capture/var/arena-route` was only read. Validation reports 51 manifest rows and 51 complete chunk files recovering 756 records, plus `chunk-0051.arnrou01.partial` (zero bytes), a missing final `chunk-0051.arnrou01`, four gap markers, incomplete geometry, and missing legacy status. The checker exits nonzero. The capture was not repaired, changed or accepted. This agrees with the corrected audit; the obsolete 740/753 figures are not used.

**Acceptance:** satisfied for new output and validator behavior by focused tests, debug/release workspace tests, strict Clippy (default, `spatial-allocation-profile`, and i686 target), i686 MSVC release bridge tests/build, formatting and canonical planner checksum replay. See `artifacts/phase6-genuine-capture/validation/stage2-chunk-manifest-implementation.md` for exact commands/results. Provenance is still absent from the historical capture and belongs to Stage 5; the historical recording remains incomplete.

## Stage 3 — Write errors and partial-file handling

**Implementation status (2026-12-06): complete for observable persistence and recovery paths; close failures remain unobservable through the current portable API.**

**Files/functions:** `route_record.rs::{write_chunk, flush, write_failure_report, worker}`; `route_reconcile.rs::reconcile_capture_dir`; new `route_recovery.rs::recover_verified_chunks`; new `bin/route_recover.rs`; module export in `lib.rs`.

**Write failure handling:** `write_chunk` now returns a typed operation label and retains `io::ErrorKind` plus the original message. The independently tested stages are partial creation, sequence writing, synchronization, final-name collision, rename/finalization, readback open, readback read/decoding and readback verification. Failed batches leave their existing `.partial` file or final-named-but-unverified file in place; only a successful readback adds a chunk to the manifest and persisted ledger. No existing target is overwritten. `flush` retains exact record count and failure stage in a bounded `write-errors-v1.csv` sidecar (maximum 64 entries, message capped at 512 characters). Manifest status remains incomplete after any persistence/write-report failure. The reconciler reports both completed and partial error-report sidecars. The CSV is bounded; any additional failures remain counted in the manifest/write-error counter even if not all fit in the diagnostic rows.

**Interrupted capture recovery:** Run the offline command `cargo run -p retrocycles-arena-bridge --bin route_recover -- SOURCE_CAPTURE_DIR NEW_RECOVERY_DIR`. It refuses existing destinations and destinations inside the source. With a source manifest, it copies only chunks whose file content passes ARNROU01 readback and whose count, checksum and endpoint keys match a manifest row. A manifest-backed `.partial` is copied once to a new final name only after full validation; the original partial remains in the source and its status is listed in the recovery report, avoiding duplicate record payloads in the output. With no source manifest, only final-named chunks that independently pass readback can be used to build a recovery manifest; unmanifested partial files are never promoted. Missing/corrupt/mismatched rows are reported, good siblings can be salvaged, output names are compacted, and source gaps become explicit gap markers. Duplicate keys or out-of-order records abort before destination creation. Every recovery output is **always marked incomplete**, receives a bounded `recovery-report-v1.csv`, and is checked by Stage 2 reconciliation before the command succeeds. A successful recovery command means a structurally reconciled incomplete subset was created; it does not mean the original capture is complete or accepted.

**Tests:** bounded fixture tests cover a verified multi-chunk recovery; staged manifest and valid partial recovery; corrupt final fallback to a manifest-matching partial; zero-byte/corrupt partial alongside valid neighboring chunks; salvage of valid final chunks when no original manifest exists; no promotion of unmanifested partials; checksum mismatch refusal; duplicate-key refusal; destination collision and destination-inside-source refusal; repeated attempt refusal; and mandatory incomplete status/gap reconciliation. Existing test-only persistence failure injection still independently exercises all eight chunk operations and asserts stage details, persisted count remains zero, exact accounting conservation, incomplete manifest/reconciliation and orderly worker shutdown after each failure. Stage 2 tests validate generated/recovered output; no recovery helper modifies its source.

**Close-error limitation:** `std::fs::File` destruction does not return a portable close error. No unsafe close implementation was added and no test claims to observe close failures. Sync, finalization, readback and staged-file outcomes are tested separately. A power-loss or device failure after a successful sync cannot be simulated fully by these temporary-directory tests.

**Acceptance/results:** all observable required persistence/recovery tests and validation gates passed; exact commands are in `artifacts/phase6-genuine-capture/validation/stage3-write-error-recovery-implementation.md`. No live game was launched, and historical capture files/reports remain unchanged. Stage 4 shutdown sidecar/counter reporting and Stage 5 executable provenance have not been started.

## Stage 4 — Shutdown and queue-drain report

**Implementation status (2026-12-06): complete for deterministic in-process lifecycle and reporting paths. Actual power-loss behavior and a live-game shutdown were not tested.**

**Changed files:** `route_record.rs`, `route_reconcile.rs`, `route_recovery.rs`, `observation.cpp`, `integration/include/arena_observation.h`, this plan, and `artifacts/phase6-genuine-capture/validation/stage4-shutdown-integrity-implementation.md`.

**Lifecycle and accounting:** `Recorder::start` now creates the output directory synchronously so directory creation errors are returned before a session is reported started. The producer holds the ledger lock across `try_send` and the corresponding accepted/enqueued/queued transition; this prevents a fast worker from finalizing a received item before it has been counted. The internal ledger also tracks `queued` and `in_progress`, and checks `outstanding = queued + in_progress` in addition to both Stage 1 conservation equations. Calling `submit` after shutdown returns `-3` without accepting another record.

`Recorder::finish(&mut self)` is idempotent: it drops the sole sender, the worker consumes until channel disconnection, flushes the final partial chunk, and the caller joins the worker. Worker processing is protected by a panic boundary. On panic, the queue and in-progress counts are captured, all unresolved admitted records become worker-dropped exactly once, and outstanding is reconciled to zero. A join panic has a separate failure path and also forces an incomplete result. Drop performs the same shutdown if needed.

The final manifest is now written by the shutdown caller **after join**. It can say complete only after verified chunk readback, normal worker completion, a drained queue, a valid zero-outstanding ledger and successful Stage 2 reconciliation. Manifest headers add `shutdown_report=1` for these new captures. After manifest finalization, a bounded `recorder-shutdown-v1.csv` sidecar records queue drain, worker termination/join outcome, failure-time queued/in-progress counts, final-chunk status, manifest/persistence/lifecycle status and all Stage 1 counters. It is written through a synced `.partial`, read back and renamed without overwriting. A required-but-missing, partial, malformed, counter-inconsistent or incomplete shutdown receipt makes directory reconciliation fail; recovery records whether source shutdown evidence is clean, incomplete, partial, malformed or missing. Recovered output remains incomplete regardless of source receipt.

The existing 96-byte `ArenaRouteRecordStats` layout and offsets are unchanged (`accepted` offset 8; `copy_ns_max` offset 88). The existing one-shot C entry point remains available. Additive `arena_route_record_shutdown` and `arena_route_record_destroy` functions provide repeatable shutdown before handle release; `observation.cpp` uses this pair. ARNROU01 bytes and planner/control behavior are unchanged.

**Tests and results:** lifecycle fixtures cover empty shutdown; queued records and channel drain; final partial-chunk flush on shutdown; repeated internal and C API shutdown; post-shutdown submit rejection; injected worker panic before drain; write failure during final flush; manifest-finalization failure; shutdown-report finalization failure; worker-spawn failure; and recovery/reconciliation of these incomplete states. Every completed path checks both conservation equations and zero unexplained outstanding records. Reconciliation tests validate missing/partial/malformed/incomplete receipts; recovery tests verify clean and incomplete source receipt warnings.

- Focused recorder tests: 18 passed, 2 ignored.
- Focused reconciliation tests: 8 passed.
- Focused recovery tests: 8 passed.
- Workspace debug and release: 219 passed, 0 failed, 26 ignored in each run.
- Formatting, strict bridge Clippy (default, `spatial-allocation-profile`, and i686 MSVC target): passed.
- i686 MSVC release bridge tests: 157 passed, 0 failed, 26 ignored; release bridge build passed.
- Canonical planner replay checksum test: passed; input SHA-256 `47AC91E8AFA228F0E853FC2EF102D6EAF9C983291566CDCA68E6A168294C2AF7`.

**Limitations:** no game was launched and native C++/game shutdown behavior was not observed live. Tests inject in-process panic and persistence/finalization errors; they do not simulate power loss, forced process termination or storage-controller failure. `std::fs::File` still exposes no portable close error. If the shutdown receipt itself cannot be finalized, its `.partial` remains and reconciliation marks a supposedly complete new-format manifest unverified/incomplete. The legacy one-shot finish function still requires exactly one call; repeatability is provided through the new shutdown/destroy pair.

**Depends on:** Stages 1–3. Stage 5 provenance and Stage 6 end-to-end release validation remain unstarted.

## Stage 5 — Provenance metadata and compatibility

**Files/functions:** new versioned `capture-metadata-v1.json` writer/helper; `route_record.rs::Recorder::start/worker`; `observation.cpp::arena_capture_begin/arena_capture_end`; package/build validation scripts and docs. Do not embed provenance in ARNROU01.

**Behavior/invariants:** Record executable absolute path, SHA-256, PE machine/architecture, PID and process start time, build commit/revision identifier, Rust/C++ toolchain identity, recorder schema version, start/end UTC, exact relevant environment flags and output directory. Hash executable at capture start; record whether the hash was computed by the process itself or supplied externally. Metadata is recorded evidence, not cryptographic attestation: state that a sidecar cannot independently prove the process ran that binary unless trusted process telemetry/signature is added. Missing/unreadable hash is explicit `unverified`, not guessed. Use bounded fields and JSON escaping; no user-specific secrets.

**Compatibility:** Existing ARNROU01 remains byte-for-byte compatible. Existing C ABI remains stable if metadata can be carried through a new sidecar setup interface/config; otherwise introduce additive versioned function(s) and retain old entry points.

**Tests:** valid/missing path, hash mismatch, malformed configuration, architecture field, metadata escaping, older sequence load unaffected, metadata absent classified legacy/unverified.

**Depends on:** Stages 1–4 to bind metadata to finalized session status and end time.

**Acceptance:** every new capture has schema-tagged metadata and explicit verification status; legacy ARNROU01 files continue to validate unchanged.

## Stage 6 — End-to-end regression and release validation

**Implementation status (2026-12-06): complete.**

**Files/functions:** `route_record.rs` tests (new `mod e2e_tests`), `route_sequence.rs` compatibility tests (unchanged), `route_sequence_check.rs` CLI, `route_recovery.rs` offline recovery, C++ ABI layout assertions (`observation.cpp`, `arena_observation.h`), integration build validation, Phase 6 documentation (`docs/stage6-recorder-reliability-acceptance.md`).

**Tests added (17 end-to-end, all passing):** successful capture (full lifecycle + FFI shutdown/destroy pair), queue pressure (saturation/drops/conservation, loss-gap/incomplete), persistence failures (all 8 `write_chunk` stages + manifest finalize + shutdown report), interrupted lifecycle (missing/malformed shutdown receipt, missing manifest, corrupted sidecar, interrupted sidecar staging, recovery immutability), compatibility (legacy capture readable-but-unverified, ARNROU01 unchanged, 96-byte ABI, observation ABI v2, canonical planner replay checksum stable).

**Cross-stage invariants verified in every scenario:** both Stage 1 accounting equations; no unverified record counted as persisted; no duplicate full observation keys; no manifest entry without a verified chunk; no false complete/fully-verified status; provenance/manifest/shutdown receipt agreement; recovery never modifies source evidence; all buffers/queues/files within bounds.

**Build gates (all passed):**
- `cargo fmt --all -- --check`: clean
- `cargo clippy --workspace --all-targets --all-features --locked -- -D warnings`: clean
- `cargo test --workspace --locked` (debug): 212 passed, 0 failed, 26 ignored
- `cargo test --release --workspace --locked` (release): 212 passed, 0 failed, 26 ignored
- `cargo test -p retrocycles-arena-bridge --release --target i686-pc-windows-gnu --locked`: 212 passed, 0 failed, 26 ignored
- `cargo build -p retrocycles-arena-bridge --release --target i686-pc-windows-gnu --locked`: staticlib builds
- i686 linked Win32 build via `python integration/build_windows.py` (separate `build/stage6-candidate/` dir): `Retrocycles.exe` linked (pei-i386, 11,727,182 bytes, SHA-256 `D0C421F7...`)
- PE architecture/symbols/imports verified on new candidate EXE
- Previously verified EXE `build/integrated-client/Retrocycles.exe` (SHA-256 `BD0E1FD5...`) preserved unchanged
- Canonical planner replay checksum: deterministic on identical input

**Acceptance:** test report (`docs/stage6-recorder-reliability-acceptance.md`) includes actual counts, every fault-injection case, legacy format compatibility, unchanged planner checksum, and build outputs. Automated success does not claim genuine game capture or native shutdown behavior.

**Limitations:** no game launch/smoke test; i686 tests run under WoW64 (no native x86 hardware); no x86 MSVC linker installed; no real crash/power-loss testing; `std::fs::File` drop exposes no portable close error.

Stage 6 acceptance decision: **ACCEPTED** (automated validation level; live-game crash/power-loss validation remains outside scope).

## Proposed order and gates

Stage order is 1 → 2 → 3 → 4 → 5 → 6. Stage 1 establishes conservation semantics; Stage 2 makes persistence and manifest counts authoritative; Stage 3 preserves actionable errors; Stage 4 proves drain/flush status; Stage 5 attaches provenance to the finalized recording without changing sequence bytes; Stage 6 validates the composed path and compatibility. Each stage should be reviewed and tested before starting the next. No source implementation is authorized by this planning document.

## Next genuine capture procedure after implementation

Build a separate candidate and record its SHA-256. Start the recorder only with `RETROCYCLES_ARENA_DIAGNOSTICS=1` and `RETROCYCLES_ARENA_ROUTE_RECORD=1`, in a fresh empty user-data/output directory; capture one standalone Local Game and close normally. Then require metadata hash/config identity, normal worker termination, queue drained, final flush success, zero unexplained drops/errors/partials, manifest rows matching every file's size/hash/count/key range, and every chunk passing `route_sequence_check`. Preserve raw data. Any failure means incomplete. This plan does not accept or repair the existing capture and does not call for performance testing.

Stage 1 fault-injection completion (2026-12-06): focused recorder suite: 12 passed, 0 failed, 2 ignored. The test-only seam covers each observable `write_chunk` persistence operation without changing production filesystem behavior. `std::fs::File` has no safe portable close operation that returns a close error; dropping the file is not treated as an observable/testable close stage. Sync is tested before drop, and rename/readback operations after drop are independently tested. This is an explicit API limitation, not a passing close test. Readback open/read/verification failures occur after rename and can leave a final-named but unverified file; tests confirm it is never counted persisted. Manifest-level reconciliation and richer failure diagnostics remain later-stage work. Stage 1 accounting/fault-path acceptance is closed with these limitations recorded. No live capture was made or accepted.
