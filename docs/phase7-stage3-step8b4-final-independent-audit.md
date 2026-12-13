# Step 8B-4 Final Independent Audit

**Decision: ACCEPTED**

**Audited tree:** `C:\projects\retrocycles-rust-engine`, as present on 2026-12-10. This was a read-only source audit except for the report itself and normal ignored Cargo `target/` outputs produced by the requested checks.

## Findings

| Area | Severity | Result |
|---|---|---|
| DS4V reserved frame bytes 12–15 | None | Fixed and verified. |
| `Verified` / `Unverifiable` / `Invalid` state handling | None | Readable integrity failures remain `INVALID`; only verified records can enter verified training or migration. |
| Migration validation and publication | None for the requested no-overwrite properties | Full source and staged validation, synced staging files, no-replace publication, cleanup, and tested race handling. Windows race behavior was executed; Linux code was cross-compiled but not runtime-tested. |
| Strict Clippy | Low, non-functional | The fresh all-target strict Clippy command fails; this is recorded below and is not evidence of a defect in the three requested runtime behaviors. |

### 1. DS4V frame reserved bytes

`FrameHeader::decode` first rejects a short header, reads the defined fields at bytes 0–11, then checks `bytes[12..16] == [0; 4]` before returning a decoded header. A nonzero reserved byte therefore cannot proceed as an accepted frame header. The frame reader uses this decoder before inspecting/accepting the sample payload. See [`serialize.rs`](../integration/bridge/src/dataset/serialize.rs#L58-L102) and the per-offset unit tests at [`serialize.rs`](../integration/bridge/src/dataset/serialize.rs#L193-L227). The dataset inspection test also changes a stored frame byte and checks for a reserved-byte error before a checksum error: [`crash_safe.rs`](../integration/bridge/src/dataset/crash_safe.rs#L1282-L1294).

Reproduction passed for each offset independently: 12, 13, 14, and 15. The zero-filled header is accepted; each individual nonzero byte is rejected with `InvalidData` and a reserved-byte message.

### 2. Verification-state behavior

The state enum makes only `Verified` training-eligible: [`record.rs`](../integration/bridge/src/dataset/record.rs#L50-L63). Current fixed-size sample inspection decodes fields first, then reports a readable integrity or status failure as `Invalid`; only wrong record length fails the decode step: [`record.rs`](../integration/bridge/src/dataset/record.rs#L543-L565) and [`record.rs`](../integration/bridge/src/dataset/record.rs#L566-L658). Integrity checks cover schema and field ranges, reserved fields, provenance, sample-link digest, and canonical matched-outcome digest: [`record.rs`](../integration/bridge/src/dataset/record.rs#L661-L753). `verification_state()` likewise has no path that downgrades a current integrity failure to `Unverifiable`: [`record.rs`](../integration/bridge/src/dataset/record.rs#L756-L765).

The read-only schema-1 inspection path returns `Unverifiable` only when its available checks pass, because the event tick needed to authenticate the outcome is absent. Any collected issue—including a digest mismatch—returns `Invalid`: [`record.rs`](../integration/bridge/src/dataset/record.rs#L99-L220). This report makes **no claim of historical 156-byte format compatibility**; it describes only the code's explicit current sample-schema-1 inspection policy.

At dataset level, `inspect_dataset` exposes those statuses; `validate_dataset` rejects non-eligible current samples and refuses schema 1 for training: [`crash_safe.rs`](../integration/bridge/src/dataset/crash_safe.rs#L141-L160), [`crash_safe.rs`](../integration/bridge/src/dataset/crash_safe.rs#L437-L498). Build eligibility calls `verification_state().is_training_eligible()`: [`eligibility.rs`](../integration/bridge/src/dataset/eligibility.rs#L95-L126). The CLI prints `VERIFIED`, `UNVERIFIABLE`, or `INVALID` per row: [`cli.rs`](../integration/bridge/src/dataset/cli.rs#L152-L191). Migration rejects schema 1 and runs strict dataset validation before staging: [`cli.rs`](../integration/bridge/src/dataset/cli.rs#L338-L356).

The distinction is borne out by tests: correctly sized but integrity-invalid payloads inspect as `Invalid`; wrong-size records, malformed manifests, and malformed frame headers return errors from their parsing/validation paths. A fixed-size legacy payload with malformed semantic flags is inspectable as `Invalid`, rather than being mistaken for a clean `Unverifiable` record.

### 3. Migration validation and no-replace publication

Migration first inspects the source, refuses schema 1/unsupported sample schemas, then runs `validate_dataset` before creating staging. It canonicalizes source and destination parent, rejects nested/equal paths and existing destinations, reserves a fresh staging directory, copies regular files using `create_new`, writes and flushes each file, calls `sync_all`, validates the staged dataset, and only then publishes: [`cli.rs`](../integration/bridge/src/dataset/cli.rs#L338-L454). Non-file source entries fail. Failed writes/publication attempt staging cleanup; if cleanup fails, the returned message includes the canonicalized leftover staging path (falling back to the candidate path): [`cli.rs`](../integration/bridge/src/dataset/cli.rs#L418-L448).

Publication uses `MoveFileExW` without `MOVEFILE_REPLACE_EXISTING` on Windows, `renameat_with(..., NOREPLACE)` on Linux, and an explicit `Unsupported` error elsewhere: [`cli.rs`](../integration/bridge/src/dataset/cli.rs#L286-L335). The preflight existence check is not relied upon for race safety; the atomic publication primitive is used after it.

The injected race test creates an empty destination after the preflight check. On this Windows host (`x86_64-pc-windows-msvc`), it passed through the actual `MoveFileExW` branch. It asserts `AlreadyExists`, that the raced-in destination remains empty, that the source chunk is unchanged, and that no migration staging directory remains: [`cli.rs`](../integration/bridge/src/dataset/cli.rs#L1331-L1361). Existing-destination refusal, successful byte-copy/source preservation, schema-1 refusal, invalid-sample refusal, injected staging/write/flush/sync/publication failures, and cleanup-leftover reporting are covered in [`cli.rs`](../integration/bridge/src/dataset/cli.rs#L1158-L1395). The exact-leftover test parses the returned path and asserts that it is absolute, exists, and contains the remaining staged file.

**Durability limit:** each staged file is flushed and synchronized, but the code does not sync the staging directory or destination parent, and the Windows call does not request `MOVEFILE_WRITE_THROUGH`. The audit verifies atomic no-replace publication and file sync calls; it does not establish survival of a sudden power loss after publication returns.

### 96-byte TRANSL01 compatibility check

The transition-link record constant and compile-time layout assertion are 96 bytes. Its decoder uses the chunk schema version: v1 derives `has_outcome` from the digest and ignores the historical padding byte at offset 95; v2 reads the explicit byte at offset 95 and rejects values above 1. The dataset input loader uses the chunk-header version and exact 96-byte slices: [`transition_link_record.rs`](../integration/bridge/src/transition_link_record.rs#L19-L25), [`transition_link_record.rs`](../integration/bridge/src/transition_link_record.rs#L233-L300), and [`cli.rs`](../integration/bridge/src/dataset/cli.rs#L697-L780). All 21 transition-link unit tests passed, including the 96-byte assertion and v1/v2 cases.

## Independent checks

All commands used `--locked` where applicable. Exit codes are recorded as observed.

| Command | Exit | Result |
|---|---:|---|
| `cargo test --locked -p retrocycles-arena-bridge --lib dataset:: -- --nocapture` | 0 | 123 passed, 0 failed (debug). |
| `cargo test --locked -p retrocycles-arena-bridge --lib --release dataset:: -- --nocapture` | 0 | 123 passed, 0 failed (release). |
| `cargo test --locked -p retrocycles-arena-bridge --test dataset_cli -- --nocapture` | 0 | 1 passed (debug CLI integration). |
| `cargo test --locked -p retrocycles-arena-bridge --test dataset_cli --release -- --nocapture` | 0 | 1 passed (release CLI integration). |
| `cargo test --locked -p retrocycles-arena-bridge --lib frame_header_rejects_reserved_byte_ -- --nocapture` | 0 | Four individual offset tests passed. |
| `cargo test --locked -p retrocycles-arena-bridge --lib nonzero_frame_reserved_byte_is_rejected_before_sample_acceptance -- --nocapture` | 0 | 1 passed. |
| `cargo test --locked -p retrocycles-arena-bridge --lib current_inspection_requires_integrity_and_verified_outcome_for_training -- --nocapture` | 0 | 1 passed. |
| `cargo test --locked -p retrocycles-arena-bridge --lib legacy_without_event_tick_is_unverifiable_but_integrity_failure_is_invalid -- --nocapture` | 0 | 1 passed. |
| `cargo test --locked -p retrocycles-arena-bridge --lib legacy_wrong_size_is_undecodable_but_malformed_flags_are_invalid -- --nocapture` | 0 | 1 passed. |
| `cargo test --locked -p retrocycles-arena-bridge --lib migration_publication_race_does_not_replace_new_empty_destination -- --nocapture` | 0 | 1 passed on Windows. |
| `cargo test --locked -p retrocycles-arena-bridge --lib migration_reports_exact_leftover_path_when_cleanup_fails -- --nocapture` | 0 | 1 passed. |
| `cargo test --locked -p retrocycles-arena-bridge --lib transition_link_record::tests -- --nocapture` | 0 | 21 passed. |
| `cargo check --locked --target x86_64-unknown-linux-gnu -p retrocycles-arena-bridge --bin dataset` | 0 | Linux `NOREPLACE` code compiled; no Linux runtime test was possible on this Windows host. |
| `cargo clippy --locked -p retrocycles-arena-bridge --all-targets --message-format=short -- -D warnings` | 1 | Failed: Cargo reported 126 prior errors under denied warnings. |

## Strict Clippy evidence and limits

The fresh strict Clippy run is **not clean**. It reports denied lints in both dataset code and other bridge modules; examples in audited code include a cast in `dataset/chunk.rs`, needless `let` return / `io::Error` construction / single-character `push_str` calls in `dataset/manifest.rs`, and unnecessary clones in `dataset/matching.rs`. Build warnings also include unused imports in `transition_link_recorder.rs`. The all-target command spans library, binary, and test targets, so it does not isolate the three requested runtime properties. Clippy is static lint evidence; a failed lint run does not negate the passing behavior tests, and passing behavior tests do not make this lint run pass. No clean strict-Clippy claim is made.

## Preservation

The starting worktree already contained extensive modified and untracked files. No source, capture, replay, or existing artifact was edited by this audit. Cargo commands wrote only ignored build outputs under the already-present `target/` directory; test fixtures used temporary directories. The only new repository file is this report. No cleanup or normalization of the pre-existing worktree was attempted.

## Decision

**ACCEPTED** for the three requested Step 8B-4 correctness findings: the reserved-byte decoder behavior, verification-state/training/migration gating, and migration no-overwrite/source-preservation behavior are supported by current source inspection and the listed independent tests. Strict Clippy remains failing as a separate, non-functional code-quality item; Linux no-replace behavior was compile-checked but not runtime-exercised here.
