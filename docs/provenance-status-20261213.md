# Provenance validation status — 2026-12-13

Status of `integration/bridge/src/route_provenance.rs` after the accepted
executable-machine change, and the Phase 7 readiness statements in force.

## What changed

`executable_machine()` decodes executable headers natively (PE, ELF both
endiannesses, Mach-O both byte orders; fat Mach-O and unknown machine types
resolve to `unknown`) instead of returning `pe_machine` from PE-only input.
`architecture_pair_matches()` is the only token-comparison point, mapping
x86→i386, x86_64→amd64, arm→arm, aarch64→arm64; schema=1 sidecar fields are
unchanged. Carried by `patches/provenance-executable-machine.patch` and
`patches/provenance-header-tests.patch` (11 synthetic-header tests).

## Test results (final code, this platform)

- Bridge lib: 511 passed, 0 failed, 27 ignored at the time of that measurement
  (`TMPDIR=/dev/shm cargo test -p retrocycles-arena-bridge --lib`); 514 once the C01 ABI and
  window tests landed (re-measured 15:05 UTC).
- Untouched baseline (`orig/` tree): 483 passed, 17 failed; all 17 stem from
  `pe_machine="unknown"` under Linux. Zero new failures versus baseline.
- `cargo fmt --check`: one pre-existing diff in `c01_steering.rs:91,98`,
  untouched by this change.
- `cargo clippy`: clean (exit 0) at crate settings; 34 crate-wide warnings
  (lib.rs, outcome_record.rs and others) predate this change.

## Baseline matrix (newly classified tests)

Recorded in the transfer workspace `baseline-matrix.log`. Summary:

- 11 new `route_provenance::tests::*` tests: absent from baseline (526 vs 537
  filtered), all pass on current; deterministic.
- `transition_link_recorder::tests::complete_route_and_outcome_without_causal_reference_remain_unlinked`:
  failed on baseline at `transition_link_recorder.rs:1058`, passes now.
  Root cause (proven by revert): baseline `executable_machine()` returned
  `unknown` for ELF recorders; `route_reconcile.rs:488` sets
  `provenance_valid` only when the sidecar validates and
  `route_provenance.rs:597-600` rejects `pe_machine="unknown"`, so
  `fully_verified` stayed false. Classified: pre-existing failure, fixed.
- `route_provenance::tests::provenance_sidecar_validates_and_binds_manifest_rows_and_session`:
  failed on baseline, passes now; same root cause. Classified: pre-existing
  failure, fixed.

## Patch and source integrity

- Both patches applied to the pristine `orig/route_provenance.rs` reproduce the
  current file byte for byte.
- Source ZIP SHA-256 `a0d6b369504dc70efed590e28b3f1090da1200b143700d277c0b317e89554db4`,
  master prompt `502806608e810a2abb8e1e42b54490362ab8b351f479d64a010f1c3e8bc3f539`,
  manifest `3c4adef4052b2dff367bcf62206d067dac9741f1d7b7b2fa5eccf988cbc4e224` —
  all three match the transfer's published values.

## Standing limitations (do not overclaim)

- No Windows build or live capture ran here. Windows PE provenance rests on
  synthetic PE images only; **no Windows provenance validation is claimed**.
- Linux/macOS captures can now reach `capture_status=complete`;
  **`capture_status=complete` is not dataset acceptance**.
- The B7 change set is a labelled reconstruction; the original
  `c01-b7-implementation.patch` remains absent.
- **RL is NOT READY** — no genuine dataset acceptance has occurred.

## C ABI export for steering (added this run)

`arena_c01_steering_decide` (integration/bridge/src/c01_steering.rs) exposes the
pure `decide` function across the C ABI with `#[repr(C)]` structs
`ArenaSteeringInput` (80 bytes) and `ArenaSteeringDecision` (16 bytes),
declared in `integration/include/arena_engine_bridge.h` and gated by
`ARENA_ABI_SIZE` asserts in `integration/include/arena_abi_assertions.hpp`.
Rust-side `offset_of!`/`size_of` const asserts pin the same layout.
Preserved as `patches/c01-steering-abi.patch` (applies to the pre-FFI
reconstruction state plus the ZIP-pristine headers, reproduces all three
files byte for byte).

Verified: 12/12 `c01_steering::` tests (incl. FFI parity, null-rejection and
stable reason codes); g++ probe compiles the public header with the assertion
gate, links against `libretrocycles_arena_bridge.a`, calls the export and
gets turn=-1 reason=6 (TurnLeft) for a centre-left input — exit 0. Full
bridge lib suite on the finished code: 514 passed, 0 failed, 27 ignored.
`cargo fmt --check` clean (the two long-standing c01_steering diffs at lines
91/98 were also cleared by this run); `cargo clippy` clean at crate settings.

Not verified here: no Windows build, and the `observation.cpp`
measurement-window work was still open at that point (it is implemented in the
next section, without native compilation).

## Native measurement window and steering integration (2026-12-13)

`integration/bridge/src/observation.cpp` now:

- Opens `arena_c01::MeasurementWindow` on the first observation of the current
  round whose `ArenaRoutePreflightDetail.local_marker_count == 1` (valid
  marker_one). Invalid, marker_zero and marker_multiple samples never open it;
  the window resets on `arena_capture_begin` and each round enter.
- Calls `arena_c01_steering_decide` only while the window is open and
  `RETROCYCLES_ARENA_STEERING` is enabled. Inputs come from the live local
  cycle (`Position`, `Direction`, `Speed`) and the observation's arena bounds.
- Applies fresh turns (reason codes 6-9) through the genuine native call site
  `gCycle::Act(&eGameObject::se_turnLeft/Right, 1)` under
  `TransitionActionSourceGuard(3)` (Policy). `Act` snapshots source +
  observation generation/tick into `PendingTurnEvidence`, which the definitive
  `gCycleMovement::DoTurn` consumes, so transition records carry the executed
  turn and the observation identity. Hysteresis holds (5) and cadence (2) never
  act, so a held turn is not double-applied.
- Negative control: `RETROCYCLES_ARENA_STEERING=negative-control` disables acts
  while still requiring and opening the window.
- Diagnostics: `arena_c01_steering_mode_value`, `arena_c01_measurement_window_open`,
  `arena_c01_measurement_window_tick`, `arena_c01_decisions_taken`,
  `arena_c01_turns_issued` (declared in `integration/include/arena_observation.h`).

Preserved as `patches/c01-measurement-window.patch` (reproduces all four changed
files byte for byte from the ZIP-pristine sources).

Verified: cpp window/gate tests (`cpp_tests/c01_measurement_window_test.cpp`,
g++ -Wall -Wextra -Werror) pass — positive marker_one opens, invalid/multiple
never open, parsing of all modes, negative control opens the window but never
acts; steering ABI probe still links and calls the export through the real
staticlib (turn=-1, reason=6, exit 0), with the new header declarations parsed;
bridge lib suite 514 passed, 0 failed, 27 ignored; `cargo fmt --check` clean.

**Not verified here (Windows-only, requires the operator's machine):** native
compilation of `observation.cpp` and the client link. This host has no Windows
toolchain (no MinGW, `sudo` unavailable), and the Win32 target needs
`windows.h`, SDL and GL headers from the Windows build environment. Therefore
no live capture, no measurement-window evidence and no steering action in a
real game are claimed. Relink/repackage and the session-1 re-attempt from
`docs/phase7-rl-readiness-execution-checklist.md` remain operator steps.

## Phase 7 readiness — next task

The remaining dependency-order step is operator-bound. `docs/c01-windows-validation-handoff.md`
now specifies it exactly: file and patch hashes, the two-command build, the environment variables
for the positive, negative and regression controls, the expected counter values, the logs to keep,
and the pass/fail criteria. Relink/repackage the fixed C01 client on Windows, run those three
recording-disabled preflights, then the fresh first-session capture and whole-session
reconciliation from `docs/phase7-rl-readiness-execution-checklist.md`.

Re-measured on 2026-12-13 on the final code (Linux host, not native evidence): bridge lib 514
passed / 0 failed / 27 ignored; workspace 581 passed / 0 failed / 27 ignored across 15 result
blocks (the `running 0 tests` blocks are the six bridge `src/bin` helpers and the bridge
doc-test, which hold no tests; per-target counts are listed in
`docs/phase7-rl-readiness-execution-checklist.md`); `cargo fmt --check` clean; `cargo clippy
--workspace --all-targets` exit 0 with 111 diagnostics (116 lines matching `^warning` once the five
per-crate "generated N warnings" summaries are counted), duplicates across profiles included, and
zero pointing at `c01_steering.rs`, `observation.cpp` or `route_provenance.rs`; C++ window/gate
test passes under `-Wall -Wextra -Werror`; host ABI probe links the real staticlib with the
declared 80/16-byte layouts and returns left/right/cadence/centred decisions. All seven retained
patches (`provenance-executable-machine`, `provenance-header-tests`, `c01-steering-module`,
`c01-steering-abi`, `c01-measurement-window`, `c01-docs`, `phase7-headless-and-ml`) apply to a
fresh extraction of the archive in that order and reproduce the final tree byte for byte; see the
dated section at the end of this document for the measurements.

**Independent, non-Windows Phase 7 work is now done as far as this workspace allows**
(re-measured 2026-12-13 after the headless and ML-stack pass): the authoritative core builds and
runs headless on Linux without autotools, the RL environment interface is verified against the
labelled fixture, the three Kaggle notebooks exist and were executed locally, and the experiment
specification and training procedure are written. What is left is dependency-bound: the
time-source seam (`tron/gGame.cpp:3325` reads `se_GameTime()`), then the parity fixture suite,
then a genuine accepted bundle, then the native Windows C01 run. The causal-event reference
(blocker 1), capture completeness (2), bot/planner state (3), the deterministic simulator (4)
and dataset acceptance (5) all need native runs or a genuine dataset. C01 stays INCOMPLETE and
RL NOT READY, and no training has been started or authorised.

## 2026-12-13 Linux headless build and ML-stack evidence

Measured on this Linux host; none of it is native Windows or simulator-parity evidence.

- `integration/headless/build_headless.sh` from an empty `build/headless`:
  `compile_failures=0`, `link_exit=0`; binary 2,328,952 bytes, SHA-256
  `609e0d32cbd9b56e124d6b690df9b8f311f711d304663c7878943e41de067014` (identical to the
  earlier build).
- Headless run, 30 s, no display: exit 124 (timeout while idling), zero fatal / map-load /
  internal / segmentation lines, `.aarec` written (53,071 bytes, header `VERSION
  L0.4.1-headless` / `DEDICATED 1`). Recording bytes are run-specific (two identical 8 s runs:
  51,183 vs 51,184 bytes, first difference at byte ~50,416), so the recording hash is not a
  reproduction check and `integration/headless/README.md` no longer presents it as one.
- `integration/ml`: `pytest -q test_arena_env.py` 6 passed; `smoke_test.py` 3/3 checks pass,
  `training_performed: false`; `export_onnx.py` `parity_pass: true`, `max_abs_diff 3.725e-08`,
  4,291 untrained parameters.
- `integration/kaggle`: `pytest -q test_preflight.py` 4 passed; with no bundle
  `readiness: blocked` and `dataset status: not_supplied`. `readiness: ready` is unreachable
  while `simulator.parity` is hard-coded `not_established` - that is fail-closed by design.
- Notebooks executed locally with nbclient: `smoke_notebook.ipynb` clean (5 cells, no error);
  `evaluation.ipynb` stops with `RuntimeError: evaluation blocked; no numbers produced`;
  `training_NOT_TO_RUN.ipynb` refuses in all five training cells.
- Corrected documentation defects: `integration/kaggle/README.md` §2 named a `--bundle` flag
  that does not exist and claimed Python-side manifest/chunk hashing that is delegated to the
  Rust dataset CLI.
- New documents: `docs/phase7-rl-experiment-spec.md` (Stage 9 design and decision rule) and
  `docs/phase7-rl-training-procedure.md` (exact procedure, stop line before the first
  optimizer step).

## 2026-12-13 15:05 UTC — handoff correction, provenance of patches, headless episode check

Every number below was measured in this run on the final tree; none of it is Windows or
simulator-parity evidence.

**Verdict classes.** *Verified* = Linux checks that ran and passed. *Pending* = requires the
operator's Windows machine. *Blocked* = cannot be produced here at all. *Reconstructed* =
derived artefact whose original is still absent.

### Verified — final tree checks

- `cargo test --workspace --no-fail-fast` exit 0; 581 passed, 0 failed, 27 ignored over 15 result
  blocks. Per-target counts are in `docs/phase7-rl-readiness-execution-checklist.md`; tapping the
  tail of the log lands on `src/bin` helper and doc-test targets that hold no tests, so count with
  the per-target table, not with the last block.
- Bridge lib alone: 514 passed, 0 failed, 27 ignored.
- `cargo fmt --all -- --check` exit 0.
- `cargo clippy --workspace --all-targets` exit 0, 111 diagnostics (34 unique in the bridge lib,
  repeated per profile); none in `c01_steering.rs`, `observation.cpp` or `route_provenance.rs`.
- `g++ -std=c++11 -Wall -Wextra -Werror` on `cpp_tests/c01_measurement_window_test.cpp`: passes.
- Doctests ran through `.cargo/config.toml` → `scripts/rustdoc-exec-tmp.sh`, an audit-host shim
  because `/dev/shm` is `noexec`. It is not part of any patch and does not touch test code.

### Verified — patch set and reproducibility (corrects the handoff)

- The Windows handoff listed four patches and omitted `c01-steering-module`, without which
  `lib.rs` never declares `mod c01_steering` and `arena_c01_steering_decide` is never exported.
  It now lists all seven patches, pins rows 1-5 by hash, marks rows 1-5 as build-required, and
  states that the module patch must precede the ABI patch (the ABI patch's first hunk edits the
  file the module patch creates). Rows 6-7 are unpinned on purpose: `c01-docs.patch` contains the
  handoff and `phase7-headless-and-ml.patch` contains this document, so a digest written into
  either patch would be wrong as soon as it was written; both are verified by the nine file hashes
  they produce instead.
- Reproduced from a fresh extraction of the archive
  (`a0d6b369504dc70efed590e28b3f1090da1200b143700d277c0b317e89554db4`), applying all seven with
  `patch -p1` (`rc=0` each) and again with `git apply` (`rc=0` each): the result equals the final
  tree except `build/headless` (build output), `integration/ml/artifacts` (generated ONNX probe),
  and the two audit-host shims. Those are the only differences; `diff -rq` reports nothing else.
- Extraction note for Linux only: the ZIP stores Windows separators and no directory modes, so
  `unzip` mangles paths or drops the directory execute bit. Extract with the separators normalised
  (a Python `zipfile` loop replacing `\` with `/`) before patching.
- The headless binary hash is build-root dependent: the same sources built under
  `/tmp/xfer2/final` and `/tmp/xfer2/source` give identical 2,328,952-byte binaries with different
  SHA-256 (`2f9d31ab…` vs `609e0d32…`) because 53 embedded absolute source paths differ.

### Blocked — native multi-episode run (headless simulator)

The headless build works; a match cannot be produced on this host.

- Build from the reproduced tree: `integration/headless/build_headless.sh`,
  `compile_failures=0`, `link_exit=0`.
- Three sequential 12 s runs wrote `rec1.aarec` 51,521 B, `rec2.aarec` 51,519 B, `rec3.aarec`
  51,524 B, each with header `VERSION L0.4.1-headless`; content is the settings/random preamble
  and nothing else - no cycle, no round, no transition.
- `PLAYERS` reports `Listed 0 players` before and after `START_NEW_MATCH`; `NUM_AIS 2`,
  `SP_NUM_AIS 2` and `AI_IQ 60` are accepted and `aiplayers.cfg` is installed, yet no AI player
  appears. The dedicated server has no player source: it needs a connecting client, and this host
  has no client build (SDL/GL) and no display.
- `--playback rec1.aarec` re-enters server mode and idles (exit 124); the recording carries no
  gameplay to replay.
- The step API that would let a harness drive cycles directly is still absent
  (`integration/headless/README.md` states the build is its prerequisite, not its implementation).

Consequence: **zero completed episodes, zero observed transitions**. This is reported as a blocker,
not as a pass; a multi-episode run stays unreachable until a real recording arrives or a step API
is implemented.

### Verified — observation/action/transition/outcome linkage (contract level)

Re-run on the final code, all exit 0: `transition_link` 46 passed, `event_identity` 7,
`native_event_stream` 8, `dataset::` 142 passed with 2 ignored (both `#[ignore = "synthetic …"]`
benchmarks), `observation` 22. The negative controls that matter here are explicit in those names -
event references require a matching collision identity, forged action identities are rejected, a
zero session identity is refused, aggregate round events are not reported as single actions, and a
persistence failure cannot claim success.

Limit: this is contract-level. No dataset has been built from a native session, so end-to-end
observation→action→transition→outcome linkage over real play remains **blocked** with the native
capture above, and `capture_status=complete` is still not dataset acceptance.

### Not started

No RL run, no optimizer step, no trained model. `training_NOT_TO_RUN` remains unexecuted.

## 2026-12-13 15:13 UTC — document mirror and patch regeneration

The corrected documents now live in the repository at their own paths, and both documentation
patches were regenerated from the archive instead of being hand-edited. Linux only; nothing here is
Windows, simulator-parity or dataset-acceptance evidence.

- Mirrored, byte-identical to the validated working tree:
  `docs/c01-windows-validation-handoff.md` (`e4551aa6…`), `docs/phase7-rl-readiness-execution-checklist.md`
  (`a3c1f478…`), `integration/headless/README.md` (`6b2eaf1a…`), and this file.
- Regenerated with `diff -ruN a b` against a fresh extraction of `a0d6b369…54db4`, carrying the
  same file lists as before: `patches/c01-docs.patch` (2 files, 22,263 bytes, SHA-256
  `006470f4b91fa596e7ece60ec578d927e1f54ecc6bd74266c8cd1f0026042d27`) and
  `patches/phase7-headless-and-ml.patch` (19 files). Neither the size nor the digest of the phase 7
  patch is stated anywhere: this document is inside it, so both would change as soon as they were
  written. Verify it by applying it and comparing the resulting files.
- Re-applied the whole set in the section 1 order to two fresh extractions: `patch -p1` `rc=0` for
  all seven (32 `patching file` operations over 30 distinct files, no fuzz, no rejected hunk) and
  `git apply` `rc=0` for all seven. Both resulting trees are identical to each other, and all 30
  patch-touched files hash-match the validated tree.
- Unrelated files: none. `diff -rq` from the fresh extraction to the patched tree lists exactly the
  30 files the patches declare and nothing else.
- Handoff rows 6-7 no longer carry a digest, since each of those patches contains a document that
  would have to state it; rows 1-5 keep their hashes and all five still match their files.
- Correction (15:35 UTC): the two file hashes quoted in this section are superseded for
  `docs/phase7-rl-readiness-execution-checklist.md` and `integration/headless/README.md` by the
  audit corrections recorded below. The seven patch digests are unchanged.

## 2026-12-13 15:35 UTC — audit corrections F1-F3 and the E402 cleanup

Independent audit findings F1 (reproducibility overclaim), F2 (unverifiable notebook-execution
claim), F3 (BOM and mojibake) and the E402 report-suppression note are closed. Nothing here is a
gate change: no dataset accepted, no provenance or transition check relaxed, no training run, and
`training_NOT_TO_RUN.ipynb` still refuses in every cell.

- F1 - `integration/headless/README.md` (`9185a2ee…`) and
  `docs/phase7-rl-readiness-execution-checklist.md` (`e000bd20…`) no longer call the headless
  binary reproducible. Both now scope the recorded hash to the same build root and configuration
  and say a different root is not byte-identical.
- F2 - the three notebooks were executed cell by cell in a controlled local run (Python 3.11,
  `nbclient` 0.11.0, CPU, 15:24 UTC) with the evidence kept in the tree:
  `integration/kaggle/evidence/notebook-execution-20261213T1524Z.json` (`5c7c2409…`: per-cell
  `execution_count`, errors and stdout, source and executed-copy SHA-256, runner versions),
  `smoke_notebook.executed.ipynb` (`1f69b908…`, 3/3 code cells, 0 errors),
  `evaluation.executed.ipynb` (`289badf5…`, 3/3 cells, gate raises `RuntimeError` naming each
  blocker), `training_NOT_TO_RUN.executed.ipynb` (`53985470…`, 5/5 cells, each raises
  `RuntimeError: REFUSED: ...`), and `integration/ml/metrics/notebook-smoke.json` (`d46a2f4b…`)
  from the notebook's own run. Gate I now splits verified local execution from what remains
  **NOT VERIFIED**: Kaggle kernel, Kaggle runtime smoke, dataset mount, GPU, simulator smoke.
  `integration/kaggle/README.md` (`e2e70e54…`) points at the same evidence.
- F3 - the BOM is stripped from the checklist and its mojibake repaired: 6 double-encoded em dashes
  and 1 double-encoded en dash to `—` and `–`, and 2 U+FFFD replacement characters resolved to `—`
  by the sibling-heading pattern. Normalising the original with the same mapping reproduces the
  file byte for byte, so no wording changed. Two further documents carry the same inherited defect
  and were left untouched as out of scope: `docs/phase7-rl-self-play-plan.md` and
  `docs/rl-readiness-execution-journal.md`.
- E402 - `integration/ml/smoke_test.py` (`74c4de1e…`) drops the `sys.path.insert` shim, both
  `# noqa: E402` markers and the then-unused `import sys`. Re-measured on the final tree:
  `smoke_test.py` exit 0 (`checks_passed: 3`, `training_performed: false`) and
  `test_arena_env.py` 6 passed run from `integration/ml` and from the repository root; the smoke
  notebook imports the module without the shim.
- Regression check - `integration/docs/test_doc_claims.py` (`009294f7…`), 9 tests, pins every
  claim above. Dropped into the pre-correction tree the same file reports 9 failed; on this tree 9
  passed.
- Delivery - `patches/c01-audit-corrections.patch`, applied after the seven. The seven patch files
  are byte-identical to their earlier copies (`006470f4…` for `c01-docs`, `db929d31…` for
  `phase7-headless-and-ml`, and rows 1-5 as recorded in the handoff), so every published digest
  stays valid. This document is inside the new patch, so the patch carries no digest of itself;
  verify it by applying it to a fresh extraction and comparing file hashes.

## 2026-12-13 15:45 UTC — eight-patch chain re-verified; Windows validation script prepared

Verified this run on a fresh extraction of the original archive
(`a0d6b369504dc70efed590e28b3f1090da1200b143700d277c0b317e89554db4`): all eight patches
(the seven retained plus `c01-audit-corrections`, `7f556573…`) apply with `patch -p1` 8/8 rc=0 and
`git apply` 8/8 rc=0, both trees identical, and the nine build-critical file hashes of the handoff
match. The C++ measurement-window/gate test compiled with `-Werror` and passed (exit 0). The
delivered eight patch digests were re-read from the files this run; the seven earlier digests are
unchanged.

New: `integration/c01-windows-validation.ps1` (delivered in the incremental patch
`patches/c01-windows-validation-script.patch`) automates the whole handoff — tool check, archive
hash gate, fresh extraction, eight-patch chain, nine-file hash gate, Rust tests and release build,
C++ test, native build with executable/source provenance, bridge inventory, ABI symbol check,
packaging, positive and negative controls, artifact preservation, and a `validation-summary.json`
limited to PASS/FAIL/BLOCKED/NOT TESTED with non-zero exit on any FAIL. It never retries a failed
step. Static checks of the script pass. States: Linux-side verification PASS; script execution on
PowerShell, the native Windows compile/link, packaging and both live capture controls NOT TESTED
(no Windows host here). No capture data, action identities, observations or transition links were
created or simulated; no training ran; nothing was committed or published.

## 2026-12-13 17:20 UTC — native integration reconstructed; nine-patch flow

The staged flow described above is now nine patches: the eight root patches applied to the
extraction, plus `patches/c01-native-integration-reconstructed.patch`, which is verified by reverse
check because the archive already carries it inside `upstream/armagetronad`.

- **Row 9 provenance is explicit.** The patch was rebuilt from pristine upstream
  `c8489cf5cf43316ec04b55cddb2cfe5165e02ba3` to reproduce the native integration the archive
  contains. It is named *reconstructed* and is not presented as the recovered original. 69,979
  bytes, SHA-256 `a328edf4f1c86f307c75f05dbd68a70afca8f9fa1925ae087ead7beeb7e071b2`, 17 files,
  +1120/-25.
- **What the reverse check proves, and what it does not.** A clean
  `git apply -R --ignore-whitespace --check` proves the archived native source matches pristine
  `c8489cf5` plus that patch in every non-whitespace detail of the declared hunks; it cannot prove
  anything about whitespace inside those hunks, which is why the archive's CRLF storage passes. It
  also says nothing about files the patch does not declare.
- **The archive's upstream tree is CRLF.** Diffing it against pristine-plus-patch shows 592 files
  differing by line endings only; with `--strip-trailing-cr` the trees are equal apart from
  `.devcontainer` and `.flow`, which the archive does not carry. Reproducibility claims therefore
  hold for identical extraction and line-ending configuration, not across arbitrary checkouts.
- **`integration/original-source.patch` is stale and no longer part of the flow.** It ships inside
  the archive already applied, cannot be forward-applied, and does not reproduce the preflight call
  at `src/tron/gGame.cpp:2960`. The handoff now verifies the native state with row 9 instead.
- **The validation script was corrected, not weakened.** It finds MSYS2 at `$env:MSYS2_ROOT`,
  `<cwd>\build\msys64`, then `C:\msys64`, requires ninja/gcc/g++/objdump, records the resolved root,
  and fails closed otherwise. 382 lines, 22,191 bytes, SHA-256
  `474da28309dc6b81e2263bc747d9541958c210d0a6d2f4d497337ab75c454032`.
- **Row 8 was regenerated** to carry this section, the handoff's nine-patch flow and the checklist
  entry below. It is unpinnable by design, since it carries these documents: its earlier revision
  was `7f556573…` and the current one differs only in those four documents, whose eight other files
  are byte-identical, and it still applies with `patch -p1 --fuzz=0` and `git apply` (rc=0 each)
  after rows 1-7. Pin it by the nine build-critical file hashes, as the handoff's section 1 does.
- **Verified on this workspace:** 8/8 `patch -p1` and 8/8 `git apply` with identical trees; 36/36
  declared files equal; nine file hashes match; `cargo fmt --all -- --check` rc=0; bridge lib suite
  514 passed, 0 failed, 27 ignored; C++ window test passed; doc-claim tests 9 passed; PS 7.7.1
  parse of the script with 0 errors and no PS 7-only constructs. **Not verified:** Windows
  PowerShell execution, native compile/link, packaging, live capture. No training ran and nothing
  was committed or published.

## 2026-12-14 — Windows runtime acceptance at 194de69 (operator run); checkpoint corrected

- **Phase 2A Windows runtime acceptance has happened.** The operator fast-forwarded the Windows
  checkout to `194de69bb2abce525c948502663b0eb667c2e675` and ran the deterministic test-child
  acceptance suite there. Operator-reported results: launcher exit code 0; the authenticated
  START → READY → CHILD_FINAL exchange completed; DPAPI provider
  `dpapi-current-user-session-v1` was used; evidence schema v2 decoded and the launcher receipt
  verified; the native event artifact decoded; the verifier returned status VERIFIED with zero
  findings; and the Windows test suites passed (38 launcher tests, 57 verifier tests).
- **Remaining Phase 2A gap (narrowed):** genuine Job Object kill-on-close / orphan-process
  runtime proof. The containment code exists
  (`integration/bridge/src/capture_attestation/launcher/windows/job.rs` sets
  `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`); no test has yet killed the launcher and observed the
  child die. A scripted Windows check for exactly this is in the handoff.
- **Environment scope clarified.** This Linux cloud workspace has no Windows and no GPU; that is
  a limitation of this workspace only. The operator's Windows machine and Kaggle are available
  and are the execution environments for the remaining native, capture and training gates.
- **Stale anchors replaced.** Earlier entries' "not yet performed" status for Phase 2A Windows
  runtime acceptance, and any reference to `C:\rc-handoff-73fe` being at `73fe060`, are
  superseded by this entry. Branch head at writing:
  `handoff/claude-5.5-20261214` = `194de69bb2abce525c948502663b0eb667c2e675` (tree
  `064a3e0c723e79b288577994d2e36e988022571f`); `main` untouched.

## 2026-12-14 — Phase 2B child-side recorder session and C ABI (Linux-verified, Windows not run)

- **New `integration/bridge/src/capture_attestation/recorder_session.rs`.** The state machine the
  real recorder runs in place of the deterministic test child: it opens the session with the grant
  (receipt key, session ID, challenge), verifies the authenticated `START` against that session ID
  and challenge, emits `READY`, polls for `CAPTURE_CHUNK`/`SHUTDOWN_REQUEST`, and finishes by
  emitting `CHILD_FINAL` with accounting and artifact rows. The link is a trait, so the state
  machine is exercised without an inherited pipe.
- **New `integration/bridge/src/capture_attestation/recorder_ffi.rs` and
  `integration/include/c01_recorder_session.h`.** Five C entry points —
  `c01_recorder_session_begin`, `_poll`, `_wait_for_shutdown`, `_finish`, `_free` — let the game
  process drive the session through pointer-free handles. The header's callback typedefs
  (`c01_recv_cb`, `c01_send_cb`) match the Rust aliases, which keep C snake case under
  `#[allow(non_camel_case_types)]`.
- **New `integration/bridge/tests/recorder_session.rs`** (10 tests, Linux): grant and START
  acceptance and rejection, an unsorted or unknown recorder set, a repeated recorder in the set,
  shutdown-only-on-request, accounting that loses records, finish idempotence, and a C ABI smoke
  test through the five entry points.
- **New `integration/bridge/tests/capture_launcher.rs` job-containment test** (Windows only): the
  child is started suspended, assigned to a job with `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`, resumed
  while blocked on an inherited pipe with no grant, the job handle is dropped, and the child must
  die instead of exiting on its own. This is the scripted proof of the Phase 2A containment gap;
  it has not been executed on Windows.
- **Frozen material unchanged:** the three protocol vectors, evidence schema v2, receipt MAC
  domain, DPAPI entropy binding, the deterministic planner and the historical captures are
  untouched by this phase.
- **Not run on Windows.** No recorder session, C ABI call or containment test has executed on
  Windows; Phase 2A Windows runtime acceptance (operator run at `194de69`) stands as recorded
  above, and Phase 2B adds nothing to it until the commands in the handoff are run there.
