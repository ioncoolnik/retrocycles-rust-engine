# Phase 7 — Stage 3 — Step 8B-3 Independent Source-Code Re-Audit

**Date:** 2026-12-09  
**Audited revision:** `269a3fe4764d27bfa1140d4ca1bf8423a3171364` plus the current uncommitted working-tree source  
**Scope:** Read-only audit of Phase 7 Stage 3 Step 8B dataset construction  
**Decision:** **NOT ACCEPTED — dataset construction and validation are not safe for RL training**

## Scope and repository state

The repository was accessible at `C:\projects\retrocycles-rust-engine`. The working tree was already substantially modified, and `integration/bridge/src/dataset/` was untracked. The source audit therefore describes the current working tree, not only the recorded HEAD commit. No source code or capture data was changed by this audit. Only this report, the Phase 7 plan, and `ROADMAP.md` were updated.

Inspected the dataset CLI, record model, eligibility, matching, split, chunk, writer, manifest and crash-safe modules; the transition-link and outcome record formats; the Step 8B-1 audit and Step 8B-2 remediation report; module/bin registration; and the current tests.

## Finding summary

| Prior finding | Re-audit result |
|---|---|
| Manifest `total_bytes` | **Not resolved.** Writer stats omit each 40-byte chunk header. A generated one-chunk fixture reported 516 bytes while the file was 556 bytes. |
| Manifest `total_chunks` | **Resolved for non-empty writer output.** It uses `DatasetWriterStats.total_chunks`; empty output/status behavior remains weak. |
| Chunk integrity entries | **Partially resolved.** The CLI hashes each generated file and copies header fields, but does not decode/reconcile the DATASETv2 frames before treating them as valid. |
| Manifest digest storage/serialization | **Partially resolved.** The digest is stored and serialized, but does not bind all manifest fields and is not recomputed by the output validator. |
| Record deserialization | **Not resolved.** Several structural and semantic fields are unchecked, exact length is not enforced, and the embedded SHA-256 link digest is not verified. |
| Tick-range/round matching tests | **Test gap resolved.** Current tests exercise non-exact tick-range and round cases. Matching outcomes are still dropped or mishandled by the pipeline in other ways below. |
| Session leakage validation | **Partially resolved.** It checks all three subsets, but returns true for a sample with no membership entry. |
| Rejection counts | **Not resolved.** The CLI computes a local eligibility histogram, but the manifest hardcodes zero rejected records and empty reasons; unmatched and ambiguous outcomes are not counted. |
| Writer/crash-safe responsibilities | **Not resolved as an integrated safety boundary.** The CLI writes with `DatasetWriter`, while `CrashSafeOutput` performs a separate shallow scan and recovery; the scan is not a dataset integrity validator. |
| Complete pipeline/CLI execution | **Not resolved.** No executable or other production caller invokes `dataset::cli::execute_command`; additionally, the loader never reads outcome chunks. |

## Blocking data-label defect: outcome chunks are not loaded or required

`dataset/cli.rs::build_dataset` creates `outcome_events = Vec::new()` and passes it to `load_source_records` (`cli.rs:138–145`). `load_source_records` only handles paths whose extension is `transl01` (`cli.rs:274–315`); it never checks the `.outcomv01` extension, calls `OutcomeChunkHeader::decode`, or calls `outcome_record::decode_chunk`. The `outcome_events` argument is unused, which is also reported by the compiler.

More critically, `matching::match_result_to_sample` maps `NoMatch` and `Ambiguous` to `None` as the optional event, then still calls `TrainingSample::from_link_record` (`matching.rs:226–235`). `from_link_record` copies `link.has_outcome` into the sample even when no event was supplied and fills event fields with zeros (`record.rs:175–256`). Eligibility checks `has_outcome`, but does not require a matched event or `verified == 1` (`eligibility.rs:28–103`). Consequently an unmatched transition marked `has_outcome=1` can be treated as an eligible labeled sample without its outcome event.

### End-to-end reproduction (synthetic only)

A temporary external Rust harness invoked the public `parse_args`/`execute_command` API against three valid synthetic `.transl01` chunks and three matching valid `.outcomv01` chunks. The command used `--validate`. It returned success and reported 3 eligible samples, 0 rejected, 2 train, 0 validation, 1 test, and one chunk. This is not genuine game data and is not evidence of useful RL labels.

Independent inspection of the emitted chunk found three valid DATASETv2 frames, but every sample had `has_outcome=1` with `outcome_event_type=0`, `outcome_event_source=0`, `opponent_id=0`, and `validity_flags=0`, despite corresponding populated synthetic outcome events in the input. The outcome files were ignored. The output passed the current `--validate` path because that path only calls `CrashSafeOutput::check_status`.

The generated chunk SHA-256 did match its manifest row (`7ff51a206f10d5a6664fdd357ba4353676399fd36dd67501605e240d8dd7221d`), and an independent frame walk found 3 frames with no trailing bytes. This confirms those specific bytes and frame boundaries, but not the dataset's label correctness or manifest validity.

## Manifest and file-integrity findings

`DatasetWriter::write_sample` adds `FRAME_HEADER_SIZE + payload_len` to `total_bytes` (`writer.rs:120`); `flush_chunk` separately writes a 40-byte chunk header (`writer.rs:157–168`). Thus `total_bytes` undercounts by 40 bytes per emitted chunk. In the reproduction the manifest said 516 bytes while the actual sole chunk was 556 bytes.

`compute_manifest_digest` (`manifest.rs:93–115`) hashes a selected set of fields and chunk filename/hash pairs, not the complete manifest. It omits split configuration, source-session list, eligibility/rejection totals and reasons, and per-chunk count/tick fields. Variable-length fields are concatenated without canonical delimiters. Although `cli.rs` computes the digest before assigning it (so it avoids circular self-inclusion), `check_status` never parses or validates the manifest digest.

`validate_chunk_integrity` (`manifest.rs:118–134`) only hashes listed files and compares SHA-256. It does not check the manifest digest, exact file set, duplicate references, frame structure, exact size, counts, tick ranges, extra/unreferenced chunks, or path traversal in manifest filenames. It is not called by `build_dataset`'s `--validate` branch.

The crash-safe status test itself demonstrates a false positive: `crash_safe.rs::tests::check_status_complete` writes a chunk header plus 156 zero bytes (no 16-byte frame header) and expects `Complete`. `check_status` (`crash_safe.rs:59–104`) checks only a minimum size of `40 + record_count * 156`, validates the chunk header, and ignores DATASETv2 frames, exact trailing bytes, and manifest presence. The test creates no manifest. Therefore a chunk-only directory and malformed/truncated framed records can be reported complete. `validate_all_chunks` has similarly shallow header/length checks. Read-directory entry errors are discarded with `filter_map(|e| e.ok())`.

`build_dataset` calls `recover_interrupted` before reading inputs (`cli.rs:126–136`); `recover_interrupted` deletes every `.partial` file (`crash_safe.rs:180–203`). This can erase diagnostic/incomplete prior output rather than preserving or classifying it. `DatasetWriter::flush_chunk` opens `.partial` using create+truncate and renames to a final name without a pre-existing-file policy (`writer.rs:169–185`). Replacement behavior differs by platform.

## Record, matching, split, and rejection findings

- `TrainingSample::canonical_deserialize` (`record.rs:319–426`) accepts buffers longer than 156 bytes, reads but does not validate `record_size`, does not constrain `truncated` or `verified` to 0/1, does not validate the event/wall enums or reserved bytes, and does not recompute/compare `link_digest`. The function is only exercised by a round-trip test in the current source search; the crash-safe validator does not call it.
- `evaluate_eligibility` does not require `sample.verified == 1`; the outcome flag is not proof that the event payload was loaded/matched. `MissingOutcomeEvent` and `AmbiguousOutcome` rejection reasons exist but the CLI does not produce them from the match results.
- `build_dataset` only records rejections returned by `evaluate_batch` over samples that already survived `match_result_to_sample` (`cli.rs:147–162`). The manifest constructor sets `rejected_count: 0` and `rejection_reasons: Vec::new()` unconditionally (`manifest.rs:59–84`); the CLI histogram is printed but never passed to the manifest.
- `split_by_session` uses 70/15/15 rounded counts. In the end-to-end run with the minimum three sessions, the result was 2 train, 0 validation, 1 test. The current test checks only total preservation and no leakage, not a usable nonempty validation set. HashMap keys are sorted by the derived 64-bit hash alone; collision ties have no session-ID tie-breaker.
- `validate_no_session_leakage` checks all subsets but only compares samples when it finds a membership (`splitter.rs:164–207`). A sample missing from all memberships is silently accepted by this validator.
- `match_transition_to_outcome` constructs its indexes anew for each transition through `match_batch`; its ambiguity/tie behavior is deterministic for the implemented keys but needs outcome-level fixtures that assert the emitted label and ambiguous/no-match rejection. The current end-to-end test does not cover this path.

## CLI integration

`rg` found `execute_command` only at its definition in `dataset/cli.rs`; no binary or application entry point calls `parse_args`/`execute_command`. The parser and command type are public, but no repository executable exposes the claimed `dataset build` command. The end-to-end harness invoked the library function directly and therefore proves that API path only, not a user-facing CLI.

## Validation actually run

| Command / activity | Result |
|---|---|
| `cargo test -p retrocycles-arena-bridge --lib dataset:: --offline` | **Failed:** 81 passed, 1 failed. `manifest_digest_is_deterministic` compared two manifests generated with different millisecond timestamps; the digest includes `timestamp`. |
| `cargo test --workspace --offline --quiet` | **Passed:** 42 + 6 + 7 + 6 + 391 tests across test targets (452 passed), bridge reported 26 ignored; one doctest passed. |
| `cargo test --workspace --release --offline` | **Passed:** same suite; 391 bridge tests passed, 26 ignored; doctest passed. |
| `cargo build --workspace --offline` | **Passed**, with current bridge unused-import/variable warnings. |
| `cargo build --workspace --release --offline` | **Passed**, with current bridge unused-import/variable warnings. |
| `cargo fmt --all -- --check` | **Failed:** formatter reported diffs across the pre-existing untracked dataset modules and other dirty files. No formatting was applied. |
| `cargo clippy -p retrocycles-arena-bridge --all-targets --offline -- -D warnings` | **Failed:** warnings promoted to errors; Cargo reported 183 previous errors, including unused imports/variables, dead test helpers and style lints. |
| Temporary synthetic API-level end-to-end build with `--validate` | **Returned success but rejected as semantically invalid:** outcome files ignored and emitted outcome payload empty; manifest byte total was 40 bytes low. Independent chunk SHA and frame walk passed for this one output only. No repository source or artifacts were used/modified. |

The focused digest failure and later passing full suites are consistent with the test's millisecond timestamp dependence: two consecutive calls sometimes share a timestamp and sometimes do not. This is a reproducibility defect, not evidence that the digest covers the full manifest.

## Decision

**NOT ACCEPTED. Do not start RL training.** The generated dataset can contain an outcome-present flag without the actual matched outcome payload; validation can call malformed or manifest-less output complete; byte totals and rejection metadata are inaccurate; and the advertised CLI is not registered in an executable. Passing workspace tests do not cover these failures, and the dataset unit smoke test discards the build result.

## Required remediation order before re-audit

1. Load and strictly decode both `.transl01` and `.outcomv01` chunks; reject malformed, incomplete, duplicate, or unrecognized inputs rather than silently skipping them.
2. Make `NoMatch` and `Ambiguous` explicit non-sample outcomes; require verified transition and corresponding outcome evidence before E1 eligibility. Record all match/eligibility rejections in stats and manifest.
3. Define a canonical manifest encoding/digest over every field other than the digest itself; parse and verify it, validate exact chunk set/counts/bytes/frames/hashes, and reject path escapes.
4. Make the DATASETv2 validator parse every frame and exact file length. Require a valid manifest; preserve partials for inspection or quarantine them rather than deleting them automatically.
5. Correct byte totals to equal actual emitted dataset bytes and assert it against filesystem sizes.
6. Tighten canonical sample validation (exact length/record size, flags/enums/reserved values, semantic linkage, and recomputed link digest); make the splitter validator reject unassigned samples and define non-empty split requirements for evaluation.
7. Register the command in a real CLI entry point or remove the claim that the CLI is wired; add end-to-end tests that inspect emitted sample labels, manifests, and rejections.
8. Repair the focused timestamp-dependent digest test, format the touched source, and run strict Clippy before another acceptance decision.

All future remediation must retain the existing 96-byte TRANSL01 ABI, v1/v2 decode compatibility, and source capture contracts. This audit did not change any such source or format.

---

## Superseded: RL training prohibition (2026-12-15)

The statement above ("do not start RL training") was written under the earlier
policy and is retained here as a historical record only. The Full ML / AI
Autonomous Engineering Mandate supersedes it: RL training is authorised, and the
native deterministic step API plus `integration/ml/` in this branch are the
implementation of that mandate. Current status and evidence live in
`docs/rl-authorization-20261215.md`.
