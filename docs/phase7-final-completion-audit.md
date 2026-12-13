# Phase 7 evidence and implementation audit — 2026-12-11

## Decision

**Phase 7 is not complete; offline RL training was not started.** Step 8B-4
remains accepted under its prior independent audit. Step 8C serialization is
functionally tested. Step 8D's genuine dataset acceptance gates remain pending.
Step 8E CLI and Step 8F synthetic recorded-session integration are implemented;
genuine recorded-session validation remains pending. No new roadmap milestone
was assigned.

## Evidence inventory and source defects

An inventory outside build targets found no genuine `.transl01`, `.outcomv01`,
or `.ds4v` files. The older genuine `.arnrou01` route sequence is not a training
source. Consequently genuine per-class counts, provenance, native action
legality, cross-session split isolation and an RL result are **NOT EVALUATED**.
Synthetic fixture results are not substituted for those measurements.

The native capture path is not yet a VERIFIED training source. In
`integration/bridge/src/observation.cpp`, startup creates route, transition,
outcome and transition-link recorders separately. The recorders create separate
`CaptureStart` session identifiers. Startup does not call
`arena_transition_link_set_session_id`; the native transition-link hook copies
the unset global session identifier. `gCycleMovement.cpp` emits zero pre/post
observation digests and `verified = 0`. Outcome events are not supplied to
`arena_transition_link_offline_linkage` before shutdown. These fields cannot be
fabricated from the existing route capture. The source does not retain a
verified native legal-turn mask in TRANSL01. Fixing these identity and evidence
links and then obtaining a genuine match are prerequisites for training.

## Work completed in this continuation

- `integration/bridge/src/dataset/splitter.rs`: deterministic nonleaky
  three-way session partitioning where at least three sessions exist; reject
  missing or duplicate sample/session identities; validate exact split
  membership, counts and cross-split separation.
- `integration/bridge/src/dataset/cli.rs`: invoke split validation before
  dataset publication.
- `integration/bridge/src/dataset/crash_safe.rs`: independently check that
  manifest-declared contiguous train/validation/test segments do not share a
  session; test with an actual file and tampered manifest.
- `integration/bridge/src/dataset/validation.rs`: report file-boundary split
  evidence distinctly from a leaky or invalid dataset.
- `integration/include/arena_engine_bridge.h` and
  `integration/include/arena_observation.h`: restore original collision bridge
  declarations, complete the existing transition-link C ABI declaration, and
  share capture handles/action-source guard for native instrumentation.
- `integration/bridge/src/observation.cpp`: avoid destroying recorder handles
  after consuming `finish`, make shared handles unambiguous, and retain the
  existing read-only capture lifecycle.
- Native checkout (`upstream/armagetronad/src/tron/gCycle.cpp`,
  `gCycleMovement.cpp`, `gGame.cpp`): align capture-only player ID calls with
  `nNetObject::ID()`, remove assignments to fields absent from the 96-byte
  transition-link record, and correct capture-only conditional compilation.
  Gameplay physics and input application were not edited.
- `integration/BUILD-WINDOWS.md`, `ROADMAP.md` and
  `docs/phase7-dataset-reproducibility.md`: document the tested native overlay
  requirements and outstanding evidence gates.

The unrelated dirty working tree and all earlier capture artifacts were
preserved. The two temporarily staged native headers were restored to their
saved hashes after each isolated build. The Phase 7 native source checkout is
still dirty beyond `integration/original-source.patch`; that patch alone is
not a reproducible capture build.

## Executed validation

| Check | Result |
| --- | --- |
| `cargo test --workspace --offline -- --test-threads=1` | Passed: bridge 449, 28 ignored; other unit suites 42/6/7/6; CLI integration 3; recorded-session integration 3; doc test 1. Log `artifacts/phase7-final-workspace-debug-final.log`. |
| `cargo test --workspace --release --offline -- --test-threads=1` | Same passing counts. Log `artifacts/phase7-final-workspace-release-final.log`. |
| i686 MSVC bridge debug/release tests | Passed: 449 unit, 28 ignored, 3 CLI and 3 recorded-session integration tests in each configuration. Logs `artifacts/phase7-final-i686-debug.log` and `phase7-final-i686-release.log`. |
| Workspace debug/release and i686 MSVC debug/release builds | Passed. Logs `artifacts/phase7-final-build-*.log` and `phase7-final-i686-build-*.log`. |
| i686 GNU release static library and isolated native client | Passed with the bundled MinGW toolchain. The fully overlaid client is `build/phase7-final-native-check3/Retrocycles.exe`, 12,384,150 bytes, SHA-256 `D55F0BDBE1F64C802C2010E653BC17CDA7E4DA8A9B4DFF64C7905BBEC91D9349`. Native log `artifacts/phase7-final-native-build-seventh.log`. Rust recorder/bridge and input-attribution symbols are present. The linker emitted a nonfatal `.rsrc merge failure: multiple non-default manifests` diagnostic; packaging and runtime were not validated. |
| Canonical route and opponent replay regressions | Passed, 229 records and checksum `fa1cec27bebf19f5` in both worker modes. Logs `artifacts/phase7-final-route-replay.log` and `phase7-final-opponent-replay.log`. |
| Strict bridge all-target Clippy (`-D warnings`) | Failed, exit 101. Exact lint/message/primary-source-text comparison against Step 8E baseline: 176 baseline, 168 current, 0 added, 8 removed. Current log `artifacts/phase7-final-clippy.log`; comparison script `artifacts/phase7-final-compare-clippy.py`. The baseline diagnostics remain unresolved. |
| Rust formatting and `git diff --check` (excluding pre-existing dirty `integration/original-source.patch`) | Passed after the final formatting correction. |

The Win32 result is compilation and linking evidence only. No game launch,
native recorder shutdown test, package validation, genuine capture, genuine
dataset, class-coverage measurement or training run occurred. Linux atomic
no-replace behavior remains runtime untested because this host has no WSL
distribution or Linux container runtime; Windows tests do not establish it.

## Required next work before offline training

1. Bind the capture recorders to one verifiable session/round identity and
   carry actual successor observation digests and outcome event ticks into
   transition links. Prove that native action and outcome records refer to the
   same executed turn without weakening VERIFIED eligibility.
2. Build a reproducible separate package from the corrected source and validate
   its imports/resources. Obtain and independently validate a genuine match
   recording, including complete shutdown and provenance.
3. Construct a verified dataset in a new destination, measure every required
   class, prove native action legality and experiment-level session split
   isolation, then reassess the 101-per-class gate. Preserve the originals.
4. Test Linux atomic no-replace on Linux CI or a Linux runtime and resolve the
   documented strict Clippy baseline as its own quality gate.

These are evidence and implementation gaps, not inferred failures of existing
gameplay. No RL training or control injection is authorized by this report.

## Native capture follow-up (2026-12-11)

The repository-resolvable native session binding, action/outcome pairing, route-observation evidence checks, and stream manifest publication corrections are described in [the native capture evidence report](phase7-native-capture-evidence-report.md). An isolated package built and passed static validation, and a menu-only startup smoke exited normally. This does **not** establish a genuine gameplay recording or a verified training dataset. The final native evidence gate remains open until a normally completed live session produces independently reconciled route, transition, outcome, and link streams and the dataset validator accepts eligible records.
