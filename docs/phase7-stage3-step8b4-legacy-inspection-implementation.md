# Step 8B-4 — Legacy Inspection and Version Dispatch Implementation

**Implementation status:** Completed in the current working tree; automated checks recorded below.  
**Independent audit:** Pending. This report is not an independent audit.  
**Formal Step 8B-4 status:** **NOT ACCEPTED** until a fresh independent source-code audit passes.  
**RL training / Step 8C:** Blocked.

## Summary

The dataset inspection path now dispatches from explicit manifest version fields and
shares the existing integrity-validation pipeline. Schema 1 is read-only and returns
`UNVERIFIABLE`; its missing OUTCOMV01 event tick is represented as unavailable and is
never replaced with the transition tick. Schema 1 cannot enter `validate_dataset` or the
verified training build path. Schema 2 is parsed as the 164-byte current layout and is
reported `VERIFIED` only after sample link-digest, canonical outcome digest, event-tick,
manifest, frame, chunk, count, and checksum checks succeed.

The CLI also supports a lossless schema-2 byte-preserving copy to a new destination.
Schema-1 migration fails before creating output because this repository has no trusted
event-tick recovery interface. The command does not transform schema layouts or fabricate
fields.

The 156-byte schema fixture used by tests is synthetic policy data. No authoritative
historical fixture or legacy reader was found, so historical compatibility remains
unproven.

## Implementation details

- `integration/bridge/src/dataset/record.rs`
  - `inspect_legacy_sample` requires exactly 156 bytes and validates the approved field
    widths, source transition schema, record size, booleans, supported enums, finite
    coordinates, reserved bytes, truncation state, and designated sample-link SHA-256.
  - The decoded value preserves the original 156 bytes and source transition schema.
    `outcome_event_tick` is `None`, and the status is always `Unverifiable`; an embedded
    verified flag or structurally valid outcome fields cannot promote it.
  - Existing `TrainingSample::canonical_deserialize` remains the 164-byte reader. It
    validates source-transition schema separately from dataset schema identity, the
    stored event tick, outcome fields, event digest, and sample link digest.
- `integration/bridge/src/dataset/crash_safe.rs`
  - `inspect_dataset` and `validate_dataset` call the same
    `validate_dataset_internal` routine. The mode only controls whether schema 1 may be
    inspected; it cannot make legacy samples training-eligible.
  - Manifest fields must be complete, unique, and in canonical order. Frame version 2
    and sample schema 1 or 2 are independently checked before payload-length validation.
    Schema 1 requires 156 bytes; schema 2 requires 164 bytes. Crossed sizes are rejected;
    payload length never selects a schema.
  - Schema 1 inspection records retain source-transition schema metadata and return
    `Unverifiable`. Schema 2 is returned `Verified` only after the current decoder and
    dataset-wide integrity checks pass. The training validator rejects schema 1 and
    rejects schema-2 rows without `has_outcome=1`, `verified=1`, and `truncated=0`.
- `integration/bridge/src/dataset/cli.rs`
  - `dataset inspect <directory>` uses the shared inspection pipeline and prints each
    record's schema provenance and verification state.
  - `dataset migrate <source> <destination>` validates before copying, refuses schema 1,
    refuses existing or nested destinations, copies schema 2 into a temporary sibling,
    validates the staged output, and only then renames it to the absent destination.
    Failure cleanup removes the staging directory when the process returns normally.
- `integration/bridge/src/dataset/manifest.rs`
  - Generated manifests write `frame_format_version=2` and
    `sample_schema_version=2`; line terminators for the two new fields use `push('\n')`.
    This preserves emitted bytes and removes four Clippy diagnostics (the same two source
    lints are emitted for library and test targets).
- `integration/bridge/tests/dataset_cli.rs`
  - The executable-level integration test builds schema 2, verifies its event tick and
    inspection status, exercises byte-preserving migration, converts a temporary
    synthetic policy fixture to schema 1, checks `UNVERIFIABLE`, and verifies validation
    and migration fail for that legacy fixture. It also tests corrupted chunks,
    manifests, and serialized truncation flags.

No C++ source, TRANSL01 structure, 96-byte ABI, planner, controls, original capture, or
existing dataset was changed by this implementation. The existing `dataset` executable
target was used; the command routes were added to the existing dataset CLI module.

## Validation results

All commands below were run from `C:\projects\retrocycles-rust-engine` on 2026-12-10,
using Rust 1.99.1 (`58cf8f9c3`, host `x86_64-pc-windows-msvc`) and offline dependencies.

| Command | Result |
|---|---|
| `cargo test -p retrocycles-arena-bridge --offline dataset --no-fail-fast` | Pass: 105 unit tests and 1 CLI integration test; 0 failures. |
| `cargo test -p retrocycles-arena-bridge --offline` | Pass: 414 unit tests, 26 ignored opt-in tests, 1 CLI integration test; 0 failures. |
| `cargo test -p retrocycles-arena-bridge --release --offline` | Pass: 414 unit tests, 26 ignored opt-in tests, 1 CLI integration test; 0 failures. |
| `cargo test --workspace --offline` | Pass: workspace debug tests and doctests; 0 failures. Bridge: 414 passed, 26 ignored; dataset CLI integration: 1 passed. |
| `cargo test --workspace --release --offline` | Pass: workspace release tests and doctests; 0 failures. Bridge: 414 passed, 26 ignored; dataset CLI integration: 1 passed. |
| `cargo build --workspace --offline` | Pass. |
| `cargo build --workspace --release --offline` | Pass. |
| `cargo test -p retrocycles-arena-bridge --target i686-pc-windows-msvc --offline` | Pass: 414 unit tests, 26 ignored, 1 CLI integration test; 0 failures. |
| `cargo test -p retrocycles-arena-bridge --target i686-pc-windows-msvc --release --offline` | Pass: 414 unit tests, 26 ignored, 1 CLI integration test; 0 failures. |
| `cargo test -p retrocycles-arena-bridge --target i686-pc-windows-msvc --offline dataset --no-fail-fast` | Pass after final malformed-manifest tests: 105 dataset unit tests and 1 CLI integration test; 0 failures. |
| `cargo test -p retrocycles-arena-bridge --target i686-pc-windows-msvc --release --offline dataset --no-fail-fast` | Pass after final malformed-manifest tests: 105 dataset unit tests and 1 CLI integration test; 0 failures. |
| `cargo build -p retrocycles-arena-bridge --target i686-pc-windows-msvc --release --offline` | Pass. |
| `cargo test -p retrocycles-arena-bridge --offline transition_link_record_is_96_bytes` | Pass: 1 test; ABI size remains 96 bytes. |
| `cargo test -p retrocycles-arena-bridge --offline v1_decode` | Pass: 4 TRANSL01 v1 decoder tests. |
| `cargo test -p retrocycles-arena-bridge --offline v2_decode` | Pass: 4 TRANSL01 v2 decoder tests. |
| `cargo fmt --all -- --check` | Pass. |
| `git diff --check` | Fails on 10 trailing-whitespace lines already present in the unrelated dirty `integration/original-source.patch` (lines 164, 167, 174, 180, 188, 191, 203, 215, 228, and 232). That file was not edited in this task. `cargo fmt --all -- --check` passes. |
| `git diff --check -- . ':(exclude)integration/original-source.patch'` | Pass. The five touched Rust files also have no trailing whitespace. |
| Strict bridge Clippy (command below) | Fails on the existing 224-diagnostic baseline; no new diagnostics remain after fixing the two new manifest newline sites. |
| Canonical route-planner replay (absolute input path) | Pass: 229 records, checksum `fa1cec27bebf19f5`. |
| Canonical opponent-worker replay (absolute input path) | Pass: 229 records; disabled/enabled checksum both `fa1cec27bebf19f5`. |

Replay commands:

```powershell
$env:STAGE6_REPLAY_FILE = (Resolve-Path 'artifacts\phase3a-live-profile\var\arena-shadow.csv.replay').Path
cargo test -p retrocycles-arena-bridge --lib --release --offline canonical_planner_replay_unchanged_with_route_worker -- --ignored --nocapture
cargo test -p retrocycles-arena-bridge --lib --release --offline canonical_planner_checksum_unchanged_with_opponent_worker -- --ignored --nocapture
```

The initial replay attempt used a relative path; Cargo ran the test with a package-relative
working directory, so file open failed. Re-running with `Resolve-Path` supplied the exact
preserved replay and both tests passed. No replay artifact was modified.

Strict Clippy command:

```powershell
cargo clippy -p retrocycles-arena-bridge --all-targets --offline --message-format=json -- -D warnings
```

It exits 101. The final diagnostic capture has 224 errors promoted by `-D warnings`; lint
category counts match the documented 224 baseline: `field_reassign_with_default` 90,
`single_char_add_str` 52, `collapsible_if` 14, `clone_on_copy` 13,
`needless_borrows_for_generic_args` 11, `io_other_error` 10, `unused_imports` 9,
`unnecessary_map_or` 5, and 20 findings across the smaller categories. Before correcting
the two newly added manifest `push_str("\n")` calls, the same command reported 228. The
baseline audit describes 224 findings and the prior follow-up reports a normalized
comparison, but the raw pre-change JSON diagnostic file is absent from this checkout.
Therefore exact baseline source-location identity cannot be independently recomputed;
current diagnostics have no primary span in the newly added legacy-dispatch functions,
migration implementation, or new CLI integration-test lines. Clippy remains a failed
quality gate and is not represented as passing.

## Data preservation and limitations

- Only temporary directories created and removed by tests were used for schema generation,
  migration, and corruption cases. No historical dataset, capture, replay, or raw evidence
  was opened for writing.
- Schema-2 migration coverage proves a byte-preserving copy on synthetic temporary data;
  it is not a migration of a user dataset.
- Legacy schema 1 is always `UNVERIFIABLE`. There is no trusted external event/tick
  verification source or migration path in this repository. A well-formed OUTCOMV01 file
  is not consulted by legacy inspection and cannot promote a legacy sample.
- No authoritative 156-byte historical fixture or legacy reader implementation was found.
  Policy-format tests cannot establish historical binary compatibility.
- Safe rejection behavior of an actual legacy reader cannot be tested without its source
  or executable.
- The migration staging guard cleans up errors observable during normal process execution;
  this does not constitute power-loss testing.
- A fresh independent source-code audit has not been performed. The implementation remains
  unaccepted until that review is completed.

## Next action

Use `docs/phase7-stage3-step8b4-fresh-audit-package.md` as the independent reviewer
handoff. Do not start RL training or Step 8C before a fresh audit accepts the code.

---

## Superseded: RL training prohibition (2026-12-15)

The statement above ("do not start RL training") was written under the earlier
policy and is retained here as a historical record only. The Full ML / AI
Autonomous Engineering Mandate supersedes it: RL training is authorised, and the
native deterministic step API plus `integration/ml/` in this branch are the
implementation of that mandate. Current status and evidence live in
`docs/rl-authorization-20261215.md`.
