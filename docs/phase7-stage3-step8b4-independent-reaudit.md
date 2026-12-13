# Phase 7 Stage 3 Step 8B-4 — Independent Source-Code Re-Audit

**Date:** 2026-12-10  
**Baseline commit:** `269a3fe4764d27bfa1140d4ca1bf8423a3171364`  
**Decision:** **NOT ACCEPTED**  
**RL training / Step 8C:** Not authorized or started.

## Scope and method

I read the Step 8B-4 remediation report, the complete dataset modules under `integration/bridge/src/dataset/`, the dataset executable and integration test, the production OUTCOMV01 writer/decoder, TRANSL01 record/decoder, and current dirty-tree state. The repository has extensive unrelated modifications and untracked files. No source code, capture, artifact, or unrelated user change was edited during this audit. The only file created is this audit report.

The audit independently ran focused tests, ABI/version tests, CLI probes, and strict Clippy. It also used a temporary external Rust harness (under `%TEMP%`, outside the repository) to exercise two matcher cases that have no regression tests.

## Findings

| # | Area | Severity | Finding |
|---|---|---|---|
| 1 | Production OUTCOMV01 discovery/decoding | Pass | `.outcomv01` discovery uses the production `OutcomeChunkHeader`/`decode_chunk` implementation. The loader additionally checks exact 41-byte-header + 92-byte-record sizing, version, count bound, reserved/gap fields, tick range, record identity, finite positions, enums/flags and duplicate canonical records. The production writer uses the same header and `encode_chunk`. |
| 2 | Outcome matching/provenance | **Critical** | The selected event is not checked against the transition’s `outcome_digest`, and a transition whose v2 `has_outcome` is zero can still be turned into a labeled sample if a matching event is present. See F-1 and reproduction below. |
| 3 | Sample outcome presence | Partial | The narrow invariant “sample has outcome flag ⇒ an attached valid event was supplied” is implemented. However, that does not establish that the event is the event the transition record linked; F-1 remains blocking. |
| 4 | Outcome payload preservation | **Critical** | DATASETv2 stores the transition tick as `capture_tick`, but has no separate field for the matched outcome’s own tick. Tick-range/round matches can differ from the transition tick, so the original event cannot be reconstructed or its canonical FNV digest verified from the sample. Other event linkage metadata is also not serialized independently. |
| 5 | Independent validator semantics | **Critical** | The validator reads real chunk/frame/sample bytes and checks their checksums, framing and key totals. It does not re-run eligibility or require `truncated == 0`. A sample can pass `canonical_deserialize` with `truncated == 1`, `has_outcome == 1`, `verified == 1`, valid event fields, and a recomputed sample digest; `validate_dataset` checks only the latter two flags at `crash_safe.rs:373`, not E2. Thus it can certify a dataset containing a sample the builder’s eligibility policy rejects. It also does not recompute the source outcome digest. |
| 6 | Manifest digest | Pass, with integrity limit | `compute_manifest_digest` and the validator use the same canonical serialized fields, excluding timestamp and the digest field itself. The digest detects accidental/tampered changes unless the unkeyed SHA-256 and chunk hashes are all recomputed; this is integrity checking, not authenticity. |
| 7 | Byte totals | Pass for chunks; scope should be explicit | The writer/build path includes the 40-byte chunk header and frame bytes, and validation sums actual `.ds4v` file lengths. The metric excludes the manifest file itself (otherwise self-inclusion is circular) and any unrelated files. If “all actual file bytes” means every directory entry including the manifest, the current metric does not satisfy that interpretation. |
| 8 | Chunk/sample/integrity reconciliation | Pass for listed dataset chunks | Validator reconciles manifest row count, chunk count, sample count, actual chunk sizes, chunk hashes, tick ranges, split totals and sample identities. It rejects duplicate/missing/unreferenced `.ds4v` chunks and partial files. Non-chunk arbitrary files are not included in the exact-file-set check. |
| 9 | Rejection accounting | Pass for decoded transitions; partial for malformed source | For loaded transitions, the builder assigns an eligibility or matching result and verifies accepted + rejected equals source transitions; manifest histogram totals are checked. Malformed source chunks fail the build as an input error rather than yielding a rejection dataset. The contradictory `has_outcome=0` case is incorrectly accepted as eligible (F-1), so the current accounting can be internally consistent while semantically wrong. |
| 10 | CLI build / validation | **High** | `dataset build ... --validate` works for freshly generated output, but there is no standalone `dataset validate` command. The parser only accepts `build` (`cli.rs:47–100`); it refuses a pre-existing output directory before building, so the executable cannot validate a deliberately corrupted existing dataset. The public Rust validator can, but that is not the CLI requirement. |
| 11 | TRANSL01 ABI/version compatibility | Pass | `RECORD_SIZE` remains 96, with a compile-time size assertion. Existing focused tests confirm v1 inference/padding behavior and v2 explicit `has_outcome` behavior. Dataset changes do not alter the record layout. |
| 12 | DATASETv2 framing and 1 MiB limit | Pass | `FrameHeader::decode` rejects lengths above 1,048,576; writer chunks are bounded by that payload limit; validator parses each frame and requires the fixed sample length and exact file end. |

### F-1 — Outcome provenance is not bound to the matched payload (critical)

At `integration/bridge/src/dataset/matching.rs:241–261`, `match_result_to_sample` validates event identity and acceptable tick/round proximity, then calls `TrainingSample::from_link_record`; it never checks `record.has_outcome` or compares the event’s canonical digest with `record.outcome_digest`. `record.rs:234` copies the source digest into the sample, but no dataset production path verifies it against the selected event. Production linkage computes this field from canonical outcome bytes in `transition_link_recorder.rs:383–405`.

I compiled and ran a temporary external harness against the current bridge library. With a valid exact-matching event:

```text
link_has_outcome_zero_produces_labeled_sample=true
wrong_transition_outcome_digest_is_accepted=true
round_fallback_sample_has_event_tick_field=false
transition_tick=1000; matched_outcome_tick=5000 (not serialized separately)
```

The harness did not modify the repository. The first two outputs reproduce the two source-provenance failures; the third demonstrates the missing event tick on a fallback match.

### F-2 — Independent validation can certify ineligible samples (critical)

`TrainingSample::canonical_deserialize` validates that `truncated` is a boolean, but does not require it to be zero. `validate_dataset` (`crash_safe.rs:373`) requires `has_outcome == 1` and `verified == 1`, then continues without calling `evaluate_eligibility` or checking E2 (`eligibility.rs:55–61`). A validly framed sample with `truncated=1`, valid outcome fields, a recomputed sample digest, chunk hash and manifest digest can therefore pass the validator even though eligibility rejects it. The existing tamper tests flip bytes or change a manifest count without recomputing integrity values; they do not cover a self-consistent but semantically ineligible dataset.

### F-3 — CLI cannot independently validate an existing dataset (high)

The actual executable probe `cargo run -p retrocycles-arena-bridge --bin dataset --offline -- validate C:\temp\nonexistent-dataset` exited **2** and printed `unknown command: validate`. Only `build` is parsed. The passing integration test exercises `dataset build ... --validate`, which validates newly written output in-process. It does not run the CLI validator against an existing generated dataset or a deliberately corrupted dataset. Unit tests do call `validate_dataset` directly on tampered files, so library-level corruption detection exists, but executable-level validation does not.

## Source locations reviewed

- OUTCOMV01 production layout/writer: `integration/bridge/src/outcome_record.rs:152–310`; writer chunk construction/write: `integration/bridge/src/outcome_recorder.rs:148–173`.
- Input discovery and strict chunk checks: `integration/bridge/src/dataset/cli.rs:344–554`.
- Matching candidate rules and sample conversion: `integration/bridge/src/dataset/matching.rs:48–263`.
- Sample layout, constructor and outcome flag: `integration/bridge/src/dataset/record.rs:143–267`; serialization/deserialization: `record.rs:300–505`.
- Eligibility E1/E2 and validation fields: `integration/bridge/src/dataset/eligibility.rs:26–117`.
- Dataset validator: `integration/bridge/src/dataset/crash_safe.rs:112–610`; sample outcome check at 373; byte reconciliation at 447; source/rejection count reconciliation at 558.
- Writer/header byte counting: `integration/bridge/src/dataset/writer.rs:61–181`; 40-byte header in `dataset/chunk.rs:23–45`.
- Manifest digest and serialization: `integration/bridge/src/dataset/manifest.rs:102–250`.
- CLI command parser: `integration/bridge/src/dataset/cli.rs:47–100`; post-build validation at 309.
- TRANSL01 size and version logic: `integration/bridge/src/transition_link_record.rs:24`, `300`, `249–299`; v1/v2 tests at `873–966`.
- DATASETv2 frame cap: `integration/bridge/src/dataset/serialize.rs:17–20`, `61–91`.

## Tests and probes independently run

| Command/probe | Result |
|---|---|
| `cargo test -p retrocycles-arena-bridge dataset --offline` | **Pass:** 87 passed, 0 failed. |
| `cargo test -p retrocycles-arena-bridge --test dataset_cli --offline` | **Pass:** 1 passed. This covers generated output and in-process post-write validation, not CLI validation of existing/corrupt output. |
| `cargo test -p retrocycles-arena-bridge --lib transition_link_record::tests::transition_link_record_is_96_bytes --offline` | **Pass:** 1 passed. |
| `cargo test -p retrocycles-arena-bridge --lib transition_link_record::tests::v1_decode --offline` | **Pass:** 4 passed. |
| `cargo test -p retrocycles-arena-bridge --lib transition_link_record::tests::v2_decode --offline` | **Pass:** 4 passed. |
| `cargo clippy -p retrocycles-arena-bridge --all-targets --offline -- -D warnings` | **Fail:** exit 101; 62 library and 162 test-target errors promoted from lints. Breakdown below. |
| `cargo run -p retrocycles-arena-bridge --bin dataset --offline -- validate C:\temp\nonexistent-dataset` | **Fail by design of current parser:** exit 2, `unknown command: validate`. |
| Temporary external matcher harness | **Failure reproduced:** contradictory flag accepted; mismatching outcome digest accepted; fallback sample has no outcome timestamp field. |

The previous Step 8B-4 implementation report records full workspace debug/release tests/builds, i686 MSVC bridge tests/build, formatting, and planner replay regression as passing. They were not repeated for this independent audit; this audit independently repeated the focused tests and ABI/version checks listed above.

## Clippy findings: 62 library + 162 test-target

The JSON diagnostic run produced 224 errors total. Primary source locations grouped as follows:

| Location group | Count | Classification |
|---|---:|---|
| `integration/bridge/src/dataset/*` | 137 | Dataset implementation/test lints. The dataset tree is untracked in the supplied dirty tree and absent from baseline HEAD, so these are new relative to the clean commit. The audit cannot establish which individual findings originated in the earlier partial implementation versus Step 8B-4 because no pre-remediation source snapshot exists. |
| Other bridge files (`transition_link_*`, `outcome_*`, queues/recorders, `lib.rs`) | 87 | Outside the dataset implementation scope and already part of the dirty working tree at audit start. They are unrelated to the dataset source changes, though some are upstream format/recorder modules. |

Dominant lint categories across all 224 errors: `field_reassign_with_default` 90, `single_char_add_str` 52, `collapsible_if` 14, `clone_on_copy` 13, `needless_borrows_for_generic_args` 11, `io_other_error` 10, `unused_imports` 9, `unnecessary_map_or` 5, and smaller style/documentation groups (20 combined). These are lint-quality findings, not ABI or compiler errors. The compiler was Rust 1.99.1, host `x86_64-pc-windows-msvc`; the run does not establish which lints would have fired under an earlier Clippy version. No lint was suppressed or fixed during this audit.

## Remaining risks and required remediation

1. Bind each accepted outcome to the transition’s recorded outcome provenance: honor the source `has_outcome` state and verify the appropriate canonical event/aggregate digest according to exact, tick-range, and round-match contracts. Reject inconsistent evidence.
2. Preserve sufficient outcome identity (including the matched outcome tick) in DATASETv2 or otherwise define a lossless, verifiable payload representation for fallback matches. Keep schema changes versioned.
3. Make independent validation enforce the same required sample eligibility invariants, especially `truncated == 0`, and add a self-consistent tampered-sample test with all hashes recomputed.
4. Add a CLI validation command for existing datasets and run it against both generated and corrupted outputs. Keep the build-time `--validate` option if useful.
5. Review the 224 Clippy findings in a separate focused cleanup; do not suppress them or modify unrelated code as part of this audit.
6. Clarify whether manifest `total_bytes` means chunk bytes only (current behavior) or all directory bytes. Current sum includes the 40-byte chunk headers and frames but excludes the manifest itself.

## Final decision

**NOT ACCEPTED.** The implementation has meaningful improvements and most structural checks pass, but critical outcome provenance and validator semantic gaps remain, and the requested executable validation of corrupted datasets is unavailable. Do not use the generated dataset for RL training. Do not begin Step 8C until these findings are corrected and a new independent re-audit accepts the source.
