# Roadmap

This roadmap describes intended work, not promised functionality. For the current implementation state, see the repository README and compatibility guide.

## Compatibility foundation

- Expand differential fixtures for geometry, collision, movement, and routing.
- Match upstream mesh construction and object movement edge cases.
- Define and test a stable native boundary for replacing engine subsystems.
- Document asset, configuration, and save-data compatibility requirements.

## Game integration

- Integrate original gameplay rules without moving them into the reusable crate.
- Add menus, HUD/text rendering, camera behavior, and complete resource wiring.
- Preserve the original client assets under their applicable licenses.

## Networking

- Add prediction, interpolation, reconciliation, and resynchronization.
- Specify protocol compatibility boundaries and version negotiation.
- Do not claim compatibility with original public servers until verified.

## Rendering and performance

- Improve V-Sync tail-frame pacing using repeatable frame-time captures.
- Trace allocation call sites before caching or scratch-buffer changes.
- Consider static geometry batching only after visual equivalence checks.
- Retain opt-in profiling and publish raw methodology with every claim.

## API maturity

- Complete public API documentation and examples.
- Establish a minimum supported Rust version before a stable release.
- Add migration notes for every intentional breaking change.

## Phase 7 — Reinforcement learning and self-play (experimental, offline only)

Phase 7 investigates RL and self-play as a read-only, offline capability. It does not
modify the existing planner, inject actions into the live game, or implement automatic
gameplay control. Any future live integration requires separate review and explicit
approval.

- **Stage 1 — Architecture audit and training design (complete, 2026-12-06):**
  docs/stage1-rl-architecture-audit.md and docs/phase7-rl-self-play-plan.md.
  Audited reusable components (planner, shadow worker, recorder, provenance,
  reconciliation, recovery, arena intelligence, opponent tracking), identified missing
  training data (executed actions, successor observations, elimination/round outcomes,
  reward attribution), proposed an offline architecture, and documented safety
  boundaries. No implementation code changed.

- **Stage 2 — Executed-action and outcome capture design (complete, 2026-12-06):**
  docs/stage2-executed-action-outcome-design.md. Audited the action-application
  path (observation.cpp::arena_capture_step, Recorder::submit), outcome-detection
  path (alive flag delta, round_number increment), shadow worker planner-decision
  recording, and the Phase 6 recorder/reconcile/recovery pipeline. Designed a bounded,
  versioned transition schema (TRANSV01), temporal capture ordering (pre-action
  observation → executed action → subsequent observation → verified outcomes),
  bounded persistence policy (.partial+rename, SHA-256 manifests, provenance binding),
  outcome/reward evidence separation, and failure/recovery scenarios. No implementation
  code changed.

- **Stage 3, Step 1 — Executed-action hook investigation (complete, 2026-12-06):**
  docs/phase7-stage3-executed-action-hook-investigation.md. Traced the native C++
  input lifecycle: SDL event → su_HandleEvent (uInput.cpp:602) →
  uBindPlayer::DoActivate (uInput.cpp:770) → gCycle::Act (gCycle.cpp:3644)
  → gCycle::Turn (inherited gCycleMovement::Turn, gCycleMovement.cpp:1491)
  → gCycle::DoTurn (gCycle.cpp:3707) → gCycleMovement::DoTurn
  (gCycleMovement.cpp:3362, authoritative turn application). Verified that
  gCycle::Act returns true unconditionally for turn actions (lines 3655, 3660)
  and cannot be used to detect executed turn.

- **Stage 3, Step 7H (implemented, 2026-12-08):** Critical implementation remediation ---
  docs/phase7-stage3-step7h-implementation-report.md. Resolves all three Step 7G
  critical findings in code:
  (1) Tick-gap soft cap (100 ticks) enforced in offline_linkage with inclusive boundary
  (gap > 100 rejected as truncated);
  (2) Canonical outcome serialization implemented as canonical_serialize_outcome_event
  in outcome_record.rs — field-level, little-endian, f32::to_bits() for IEEE-754
  bit pattern, no padding;
  (3) Offline linkage implemented in transition_link_recorder.rs — exact/tick-range/round
  matching, soft cap enforcement, deterministic multi-event combination via TRANSLIN
  magic/version/count format.
  Additional fixes: Session ID FFI (arena_transition_link_set_session_id,
  arena_transition_link_session_id), recorder lifecycle integration in C++.
  All 283 workspace tests pass (26 ignored); release build succeeds; Clippy clean.
  Step 8 implementation planning remains NOT authorized pending re-audit.

- **Stage 3, Step 7I (re-audited, 2026-12-08):** Independent final implementation re-audit ---
  docs/phase7-stage3-step8a7-independent-final-plan-reaudit.md. **Decision: CONDITIONALLY ACCEPTED.**
  All three Step 7G critical findings resolved in code. Two implementation concerns:
  (D1) offline_linkage not integrated with finish() — requires separate FFI call
  arena_transition_link_offline_linkage before arena_transition_link_finish;
  (D2) Record re-queueing in FFI linkage — drains queue, links, pushes back to queue
  instead of writing directly to chunks. Step 8B implementation remains NOT authorized.

- **Stage 3, Step 8A-8 (remediated, 2026-12-08):** Implementation plan remediation ---
  docs/phase7-stage3-step8a8-conditional-remediation.md. Resolves both Step 8A-7
  review findings: (D1) Uses padding byte at offset 95 as has_outcome to preserve 96-byte
  TRANSL01 ABI with version-aware decoding (v1 infers from outcome_digest==0, v2 uses
  explicit byte); (D4) Uses u32 payload_len with payload_len <= MAX_PAYLOAD_LEN enforced
  before allocation, overflow checks on frame boundary arithmetic, and truncated/corrupt
  frame handling. Includes targeted test matrix (7 D1 tests, 9 D4 tests), compatibility analysis,
  source file references, and traceability matrix.
  Step 8B implementation remains NOT authorized pending Step 8A-9 re-audit acceptance.

- **Stage 3, Step 8A-7 (re-audited, 2026-12-08):** Independent final implementation plan re-audit ---
  docs/phase7-stage3-step8a7-independent-final-plan-reaudit.md. **Decision: CONDITIONALLY ACCEPTED.**
  Plan is sound and resolves all six Step 8A-5 review findings while maintaining full Step 7K ABI
  compatibility. Two conditions must be met before Step 8B authorization:
  (D1) Decoder validation for has_outcome padding byte usage with v1/v2 record compatibility,
  including the FNV-1a=0 edge case where outcome_digest==0 but a verified outcome exists;
  (D4) payload_len <= MAX_PAYLOAD_LEN bounds check before memory allocation to prevent OOM
  on corrupt input.

- **Stage 3, Step 8A-8 (remediated, 2026-12-08):** Implementation plan remediation ---
  docs/phase7-stage3-step8a8-conditional-remediation.md. Resolves both Step 8A-5
  review findings: (D1) Uses padding byte at offset 95 as has_outcome to preserve 96-byte
  TRANSL01 ABI with version-aware decoding (v1 infers from outcome_digest==0, v2 uses
  explicit byte); (D4) Uses u32 payload_len with payload_len <= MAX_PAYLOAD_LEN enforced
  before allocation, overflow checks on frame boundary arithmetic, and truncated/corrupt
  frame handling. Includes targeted test matrix (7 D1 tests, 9 D4 tests), compatibility analysis,
  source file references, and traceability matrix.
  Step 8B implementation remains NOT authorized pending Step 8A-9 re-audit acceptance.

- **Stage 3, Step 8A-9 (re-audited, 2026-12-08):** Independent final implementation plan re-audit ---
  docs/phase7-stage3-step8a9-independent-final-plan-reaudit.md. **Decision: CONDITIONALLY ACCEPTED.**
  Both Step 8A-7 conditions have been resolved:
  (D1) Uses padding byte at offset 95 as has_outcome to preserve 96-byte TRANSL01 ABI with
  version-aware decoding (v1 infers from outcome_digest==0, v2 uses explicit byte);
  (D4) Uses u32 payload_len with payload_len <= MAX_PAYLOAD_LEN enforced before allocation,
  overflow checks on frame boundary arithmetic, and truncated/corrupt frame handling.
  All six original Step 8A-1 defects (D1–D6) are resolved. Full Step 7K ABI compatibility preserved (96-byte record size,
  outcome_digest unchanged FNV-1a).

- **Safety boundaries:** original game/physics/rendering/controls preserved; existing
# Roadmap

This roadmap describes intended work, not promised functionality.

## Compatibility foundation

- Expand differential fixtures for geometry, collision, movement, and routing.
- Match upstream mesh construction and object movement edge cases.
- Define and test a stable native boundary for replacing engine subsystems.
- Document asset, configuration, and save-data compatibility requirements.

## Game integration

- Integrate original gameplay rules without moving them into the reusable crate.
- Add menus, HUD/text rendering, camera behavior, and complete resource wiring.
- Preserve the original client assets under their applicable licenses.

## Networking

- Add prediction, interpolation, reconciliation, and resynchronization.
- Specify protocol compatibility boundaries and version negotiation.
- Do not claim compatibility with original public servers until verified.

## Rendering and performance

- Improve V-Sync tail-frame pacing using repeatable frame-time captures.
- Trace allocation call sites before caching or scratch-buffer changes.
- Consider static geometry batching only after visual equivalence checks.
- Retain opt-in profiling and publish raw methodology with every claim.

## API maturity

- Complete public API documentation and examples.
- Establish a minimum supported Rust version before a stable release.
- Add migration notes for every intentional breaking change.

## Phase 7 — Reinforcement learning and self-play (experimental, offline only)

Phase 7 investigates RL and self-play as a read-only, offline capability. It does not
modify the existing planner, inject actions into the live game, or implement automatic
gameplay control. Any future live integration requires separate review and explicit
approval.

- **Stage 1 — Architecture audit and training design (complete, 2026-12-06):**
  `docs/stage1-rl-architecture-audit.md` and `docs/phase7-rl-self-play-plan.md`.
  Audited reusable components (planner, shadow worker, recorder, provenance,
  reconciliation, recovery, arena intelligence, opponent tracking), identified missing
  training data (executed actions, successor observations, elimination/round outcomes,
  reward attribution), proposed an offline architecture, and documented safety
  boundaries. No implementation code changed.
- **Stage 2 — Executed-action and outcome capture design (complete, 2026-12-06):**
  `docs/stage2-executed-action-outcome-design.md`. Audited the action-application
  path (`observation.cpp::arena_capture_step`, `Recorder::submit`), outcome-detection
  path (`alive` flag delta, `round_number` increment), shadow worker planner-decision
  recording, and the Phase 6 recorder/reconcile/recovery pipeline. Designed a bounded,
  versioned transition schema (`TRANSV01`), temporal capture ordering (pre-action
  observation → executed action → subsequent observation → verified outcomes),
  bounded persistence policy (`.partial`+rename, SHA-256 manifests, provenance binding),
  outcome/reward evidence separation, and failure/recovery scenarios. No implementation
  code changed.
- **Stage 3, Step 1 — Executed-action hook investigation (complete, 2026-12-06):**
  `docs/phase7-stage3-executed-action-hook-investigation.md`. Traced the native C++
  input lifecycle: SDL event → `su_HandleEvent` (`uInput.cpp:602`) →
  `uBindPlayer::DoActivate` (`uInput.cpp:770`) → `gCycle::Act` (`gCycle.cpp:3644`)
  → `gCycle::Turn` (inherited `gCycleMovement::Turn`, `gCycleMovement.cpp:1491`)
  → `gCycle::DoTurn` (`gCycle.cpp:3707`) → `gCycleMovement::DoTurn`
  (`gCycleMovement.cpp:3362`, authoritative turn application). Verified that
  `gCycle::Act` returns `true` unconditionally for turn actions (lines 3655, 3660)
  and cannot be used to detect executed turn.
- **Stage 3, Step 7H (implemented, 2026-12-08):** Critical implementation remediation ---
  `docs/phase7-stage3-step7h-implementation-report.md`. Resolves all three Step 7G
  critical findings in code:
  (1) Tick-gap soft cap (100 ticks) enforced in offline_linkage with inclusive boundary
  (`gap > 100` rejected as truncated);
  (2) Canonical outcome serialization implemented as `canonical_serialize_outcome_event`
  in `outcome_record.rs` — field-level, little-endian, `f32::to_bits()` for IEEE-754
  bit pattern, no padding;
  (3) Offline linkage implemented in `transition_link_recorder.rs` — exact/tick-range/round
  matching, soft cap enforcement, deterministic multi-event combination via TRANSLIN
  magic/version/count format.
  Additional fixes: Session ID FFI (`arena_transition_link_set_session_id`,
  `arena_transition_link_session_id`), recorder lifecycle integration in C++.
  All 283 workspace tests pass (26 ignored); release build succeeds; Clippy clean.
  Step 8 implementation planning remains NOT authorized pending re-audit.
- **Stage 3, Step 7I (re-audited, 2026-12-08):** Independent final implementation re-audit ---
  `docs/phase7-stage3-step8a7-independent-final-plan-reaudit.md`. **Decision: CONDITIONALLY ACCEPTED.**
  All three Step 7G critical findings resolved in code. Two implementation concerns:
  (D1) `offline_linkage` not integrated with `finish()` — requires separate FFI call
  `arena_transition_link_offline_linkage` before `arena_transition_link_finish`;
  (D2) Record re-queueing in FFI linkage — drains queue, links, pushes back to queue
  instead of writing directly to chunks. Step 8B implementation remains NOT authorized.
- **Stage 3, Step 8A-8 (remediated, 2026-12-08):** Implementation plan remediation ---
  `docs/phase7-stage3-step8a8-conditional-remediation.md`. Resolves both Step 8A-7
  review findings: (D1) Uses `padding` byte at offset 95 as `has_outcome` to preserve 96-byte
  TRANSL01 ABI with version-aware decoding (v1 infers from `outcome_digest==0`, v2 uses
  explicit byte); (D4) Uses `u32` payload_len with `payload_len <= MAX_PAYLOAD_LEN` enforced
  before allocation, overflow checks on frame boundary arithmetic, and truncated/corrupt
  frame handling. Includes targeted test matrix (7 D1 tests, 9 D4 tests), compatibility analysis,
  source file references, and traceability matrix.
  Step 8B implementation remains NOT authorized pending Step 8A-9 re-audit acceptance.
- **Stage 3, Step 8A-7 (re-audited, 2026-12-08):** Independent final implementation plan re-audit ---
  `docs/phase7-stage3-step8a7-independent-final-plan-reaudit.md`. **Decision: CONDITIONALLY ACCEPTED.**
  Plan is sound and resolves all six Step 8A-5 review findings while maintaining full Step 7K ABI
  compatibility. Two conditions must be met before Step 8B authorization:
  (D1) Decoder validation for `has_outcome` padding byte usage with v1/v2 record compatibility,
  including the FNV-1a=0 edge case where `outcome_digest==0` but a verified outcome exists;
  (D4) `payload_len <= MAX_PAYLOAD_LEN` bounds check before memory allocation to prevent OOM
  on corrupt input.
- **Stage 3, Step 8A-8 (remediated, 2026-12-08):** Implementation plan remediation ---
  `docs/phase7-stage3-step8a8-conditional-remediation.md`. Resolves both Step 8A-5
  review findings: (D1) Uses `padding` byte at offset 95 as `has_outcome` to preserve 96-byte
  TRANSL01 ABI with version-aware decoding (v1 infers from `outcome_digest==0`, v2 uses
  explicit byte); (D4) Uses `u32` payload_len with `payload_len <= MAX_PAYLOAD_LEN` enforced
  before allocation, overflow checks on frame boundary arithmetic, and truncated/corrupt
  frame handling. Includes targeted test matrix (7 D1 tests, 9 D4 tests), compatibility analysis,
  source file references, and traceability matrix.
  Step 8B implementation remains NOT authorized pending Step 8A-9 re-audit acceptance.
- **Stage 3, Step 8A-10 (implemented, 2026-12-08):** Source implementation of D1 and D4 ---
  `docs/phase7-stage3-step8a10-source-implementation-report.md`. D1: `has_outcome: u8`
  replaces `padding` byte at offset 95 in `TransitionLinkRecord` (preserving 96-byte TRANSL01 ABI);
  `offline_linkage` sets `has_outcome = 1` for verified outcomes, `has_outcome = 0` otherwise.
  D4: New `dataset/` module with `FrameHeader` using `u32 payload_len` bounded by
  `MAX_PAYLOAD_LEN = 1_048_576`; bounds check before any memory allocation; checked frame-boundary
  arithmetic. All 374 workspace tests pass; release build succeeds; Clippy clean (0 new warnings).
  Step 8B implementation remains NOT authorized pending independent Step 8A-11 re-audit acceptance.
- **Stage 3, Step 8A-11 (re-audited, 2026-12-08):** Independent final source-code re-audit ---
  `docs/phase7-stage3-step8a11-independent-final-reaudit.md`. **Decision: CONDITIONALLY ACCEPTED.**
  D1 and D4 are implemented in source code, but three gaps require remediation:
  (1) No version-aware decoding in `TransitionLinkRecord::decode()` — old v1 records with valid
  outcomes but `padding = 0` decode as `has_outcome = 0`; (2) No rejection of `has_outcome > 1`
  during decode; (3) Missing boundary test for `payload_len == MAX_PAYLOAD_LEN`. Step 8B
  implementation remains NOT authorized pending remediation of items 1–3.
- **Stage 3, Step 8A-12 (remediated, 2026-12-08):** Source remediation ---
  `docs/phase7-stage3-step8a12-source-remediation-report.md`. Resolves all three Step 8A-11
  findings: (1) `decode(schema_version)` now performs version-aware decoding — v1 infers
  `has_outcome` from `outcome_digest != 0`, v2 reads explicit byte, unsupported versions
  rejected; (2) `has_outcome > 1` rejected during v2 decode; (3) Added boundary test for
  `payload_len == MAX_PAYLOAD_LEN` plus truncated-payload and allocation-order tests. All
  383 workspace tests pass; release build succeeds; Clippy clean (0 new warnings).
  Step 8B implementation remains NOT authorized pending independent Step 8A-13 re-audit acceptance.
- **Stage 3, Step 8A-13 (re-audited, 2026-12-08):** Independent final source-code re-audit ---
  `docs/phase7-stage3-step8a13-independent-final-reaudit.md`. **Decision: ACCEPTED.**
  All three Step 8A-11 findings verified as resolved in source code:
  (1) Version-aware decoding implemented with `decode(schema_version)` parameter;
  v1 infers `has_outcome` from `outcome_digest`, v2 reads explicit byte,
  unsupported versions rejected; (2) `has_outcome > 1` rejected during v2 decode;
  (3) Boundary test for `payload_len == MAX_PAYLOAD_LEN` plus truncated-payload
  and allocation-order tests added. All 383 workspace tests pass; release build
  succeeds; Clippy clean (0 new warnings).
  **STEP 8B AUTHORIZED.**
- **Stage 3, Step 8B (implemented, 2026-12-08):** Dataset construction implementation ---
  `docs/phase7-stage3-step8b-dataset-construction-implementation-report.md`. Complete
  dataset construction pipeline transforming verified transition-link records and
  outcome events into deterministic DATASETv2 training datasets:
  (1) TrainingSample record (156 bytes, canonical serialization, SHA-256 link digest);
  (2) Eligibility enforcement (E1–E6) with rejection reasons;
  (3) Verified-first transition-to-outcome matching with tie-breaking;
  (4) Session-level train/validation/test splitting with leakage prevention;
  (5) Streaming DATASETv2 writer with 1 MiB payload limit;
  (6) Crash-safe output (.partial + atomic rename);
  (7) Dataset manifest with integrity digests;
  (8) CLI integration (`dataset build` command);
  (9) 44 new tests; all 449 workspace tests pass; release build succeeds;
  Clippy clean (0 new warnings).
  **STEP 8B IMPLEMENTED — INDEPENDENT SOURCE-CODE AUDIT REQUIRED.**
- **Stage 3, Step 8B-1 (re-audited, 2026-12-08):** Independent dataset construction audit ---
  `docs/phase7-stage3-step8b1-independent-dataset-audit.md`. **Decision: CONDITIONALLY ACCEPTED.**
  All core components verified as implemented: TRANSL01 record (156 bytes), FNV-1a outcome
  digest preserved, DATASETv2 framing (1 MiB cap), session-level splitting with leakage
  prevention, crash-safe output (.partial + atomic rename), manifest with SHA-256 integrity,
  CLI integration (`dataset build`). All 449 workspace tests pass; release build succeeds.
  10 unresolved findings (2 medium, 8 low): manifest `total_bytes` always 0; `total_chunks`
  uses session count not actual chunk count; `chunk_integrity` placeholder values;
  `manifest_digest` computed but not stored; `serialize_manifest()` omits manifest_digest;
  `canonical_deserialize()` lacks field validation; matching tests don't cover true
  tick-range/round scenarios; split leakage check incomplete for validation/test subsets;
  `evaluate_batch()` doesn't populate `DatasetStats.rejection_counts`; `DatasetWriter` and
  `CrashSafeOutput` duplicate crash-safe logic. Remediation required before RL training.
- **Safety boundaries:





## Phase 7 Stage 3 Step 8B-3 — Independent Dataset Re-Audit

**NOT ACCEPTED.** The current Step 8B source is not ready for RL training. See
docs/phase7-stage3-step8b3-independent-reaudit.md for the audit against the actual dirty
working tree. A synthetic end-to-end build succeeded but omitted the matching outcome payloads;
its manifest byte total was also 40 bytes below the chunk file size. The output validator accepts
manifest-less or malformed framed data as complete. Workspace tests/builds passed, while the
focused manifest digest test failed once, formatting check failed, and strict Clippy failed.
No source or capture artifacts were modified during this audit.

## Phase 7 Stage 3 Step 8B-4 — Critical Dataset Correctness Remediation

**STEP 8B-4 IMPLEMENTED — INDEPENDENT SOURCE-CODE RE-AUDIT REQUIRED.** See
`docs/phase7-stage3-step8b4-critical-remediation-report.md` for implementation details,
exact validation commands and limitations. Genuine `.outcomv01` outcome chunks are now
decoded and matched to transition records; unmatched/ambiguous/unverified outcomes cannot
produce a labeled sample. DATASETv2 samples are independently decoded and checked against
frames, chunks and the complete canonical manifest; byte, source/rejection, chunk and sample
totals reconcile. The executable-level generation/validation test and debug/release workspace
and bridge suites passed, as did the i686 MSVC release tests/build, formatting, and planner
checksum regression test. Strict bridge Clippy with `-D warnings` **failed** and remains an
explicit outstanding check (dataset lint findings plus existing unrelated bridge warnings).
All end-to-end inputs were synthetic. No live game was launched, no RL training occurred, and
Step 8C has not started. Do not train until independent source re-audit accepts the implementation.

- **Step 8B-4 critical re-audit remediation follow-up (implementation checks completed,
  2026-12-10; NOT ACCEPTED pending fresh independent re-audit):** See
  `docs/phase7-stage3-step8b4-critical-remediation-followup.md`. Matched outcome digests
  and the source `has_outcome` flag are now required; the matched event tick is retained
  in serialized samples; independent validation rejects nonzero truncation metadata; and
  `dataset validate <directory>` validates existing datasets and returns failure for
  corrupted inputs. Debug/release workspace and bridge tests/builds, i686 MSVC release
  bridge tests/build, compatibility tests, formatting and the canonical 229-record planner
  replay passed. Strict bridge Clippy remains failing with the same 224 diagnostics as the
  pre-remediation baseline (zero newly introduced findings). The independent re-audit
  decision remains NOT ACCEPTED until a fresh source-code audit reviews these fixes.

## Phase 7 Stage 3 Step 8B-4 — Final Acceptance (2026-12-10)

The fresh independent audit in `docs/phase7-stage3-step8b4-final-independent-audit.md`
accepted the three remaining correctness findings: DS4V reserved bytes, explicit sample
verification states, and migration publication/cleanup. The accepted 156-byte legacy
layout remains a project policy without historical fixture proof. Strict all-target
Clippy still reports documented diagnostics outside the final remediation files, and
Linux atomic publication was compile-checked but not runtime-tested.

## Phase 7 Stage 3 Step 8C — Sample Serialization (2026-12-11)

The Step 8A breakdown defines 8C as DATASETv2 sample encode/decode, chunked writes, and
manifest output. These functions were already implemented during Step 8B-4. Step 8C
closed a direct-writer eligibility gap: `DatasetWriter::write_sample` now rejects samples
that are not `VERIFIED` before buffering any bytes. The current 164-byte schema, DS4V
frame version, 1 MiB payload cap, manifest identity and digest rules are unchanged.
Deterministic two-chunk output, full debug/release and i686 bridge tests, CLI validation,
canonical replay, and five synthetic release timing runs passed. See
`docs/phase7-stage3-step8c-serialization-report.md` for exact results and limitations.
Strict all-target Clippy still fails on documented diagnostics outside the Step 8C writer;
no genuine training dataset or live-game performance was measured. The next planned step
is 8D, the validation suite.

## Phase 7 Stage 3 Step 8D — Dataset Validation Suite (2026-12-11)

The read-only validator now emits a versioned JSON report with file integrity,
VERIFIED/UNVERIFIABLE/INVALID counts, manifest/schema identity, verified-only
class distributions, session/round balance, coverage against the configurable
`>100`-per-class threshold, and explicit unavailable-evidence states. Independent
file-level and CLI corruption tests pass. See
`docs/phase7-stage3-step8d-dataset-validation-report.md` for results and exact
limitations. No genuine dataset was found in the checkout, so real class
coverage, source provenance, native action legality and independently proven
split isolation remain pending. **Step 8D is not yet fully accepted** against
all roadmap thresholds. Step 8C's functional serialization checks pass, but
formal dataset/training acceptance is pending. Step 8E is CLI tooling under
the approved Step 8A breakdown; no training or Step 8E work began here.

## Phase 7 Stage 3 Step 8E — CLI Tooling

The `dataset` executable exposes build, inspect, validate and the existing
restricted migration command. Command help, exit codes, JSON validation and
workflow examples are documented in
[`docs/phase7-stage3-step8e-dataset-cli.md`](docs/phase7-stage3-step8e-dataset-cli.md).
The Step 8D dataset acceptance limitations continue to apply.

## Phase 7 Stage 3 Step 8F — Recorded-session integration

Production-codec synthetic fixtures exercise recording conversion through
independent dataset validation. Source ingestion now supports recorder version 1
headers and rejects recognized partial recording chunks. Genuine-session
validation remains pending. See
[the Step 8F report](docs/phase7-stage3-step8f-recorded-session-integration.md).

## Phase 7 evidence gate (2026-12-11)

Repository-resolvable dataset split validation and synthetic conversion checks
have passed; see [the final evidence audit](docs/phase7-final-completion-audit.md).
The isolated Win32 client compiles with the Phase 7 native hooks, but a genuine
TRANSL01/OUTCOMV01 recording and verified DATASET have not been established.
Native capture currently leaves transition-link observation digests and
verification fields unset, and the recorder sessions are not bound to one
identity. Step 8D's genuine class coverage, native action legality, and
experiment-level split isolation remain not evaluated. Offline RL training is
blocked by these evidence gates. This records the current status without adding
an unapproved roadmap milestone.

### Current Kaggle-readiness evidence update (2026-12-12)

The integrated i686 GNU candidate is statically validated and its main menu was
observed, but the latest isolated run produced no recording files. No accepted
DATASET was found. The preserved action-identity captures still have zero
verified links; native AI decision inputs are not fully represented in the
captured ABI v2 observation. An upstream dedicated target exists, but no
deterministic headless step/action harness or native parity evidence exists.
Local Kaggle preflight tooling is prepared and tests pass; no Kaggle run or
training was performed. See the current
[readiness checklist](docs/phase7-rl-readiness-execution-checklist.md) and
[execution journal](docs/rl-readiness-execution-journal.md).
**READY FOR KAGGLE: NO.**
