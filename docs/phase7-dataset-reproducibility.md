# Phase 7 dataset reproducibility and evidence gate

The [normative DATASET specification](phase7-stage3-step8b5-dataset-format-normative-spec.md) defines the frame and sample layouts. The [CLI reference](phase7-stage3-step8e-dataset-cli.md) defines commands and exit codes. This guide records the reproducible path from **genuine** recorder outputs to an offline training eligibility decision. Synthetic fixtures exercise codecs and validation, but cannot establish gameplay provenance or class coverage.

1. Preserve the original recording directory. Inventory its `.transl01`, `.outcomv01`, manifest, provenance and shutdown diagnostics, including any `.partial` files. Record the exact executable hash and recorder configuration from independent launch evidence. A path name alone does not prove provenance.
2. Validate recording completeness before conversion: reconcile chunks and counters, reject interrupted or partial capture, establish session identity, and verify each outcome against its recorded canonical digest. Confirm the executed turn was observed after the native `DoTurn` application point and that its successor observation belongs to the same episode. Unknown native legality stays unknown.
3. From the repository root, build the existing CLI and convert into a **new** destination:

   ```powershell
   cargo build -p retrocycles-arena-bridge --release --bin dataset
   .\target\release\dataset.exe build "C:\path\to\preserved-capture" "C:\path\to\new-dataset" --seed 24229 --validate
   .\target\release\dataset.exe inspect "C:\path\to\new-dataset"
   .\target\release\dataset.exe validate "C:\path\to\new-dataset" --json --min-class-samples 101
   ```

4. Retain the source recording, CLI stdout/stderr, exit codes, seed, manifest and chunk hashes, version identifiers, and JSON validation output. Rebuild to a second new destination with the same source and seed; compare chunk bytes and semantic manifest fields. The manifest digest includes the output directory, so distinct destination paths need not have equal manifest digests. Timestamps also differ.
5. Only VERIFIED samples qualify for verified training. Legacy UNVERIFIABLE and INVALID samples are excluded. The JSON class-coverage result is separate from file validity. Require at least 101 VERIFIED samples in every required class, plus genuine provenance, independently checked session separation, and native action evidence before offline training.

The current writer orders train, validation and test samples contiguously and stores their counts in the manifest. The file inspector checks that one session never crosses those declared boundaries. This is **within-file** isolation. It does not establish separation across different datasets, prove the source session identities are genuine, or prove that validation/test rows were excluded from parameter updates. Those require an experiment-level ledger and a genuine recording set.

The recorded-session integration tests use synthetic inputs encoded with the production codecs. As of 2026-12-11, no genuine `.transl01`, `.outcomv01` or `.ds4v` files were found in this checkout outside build outputs. No real class counts, RL training result, or native action-legality pass can be reported from the available files.

The current native capture path also cannot yet establish verified training
transitions. `arena_capture_begin()` starts the route, transition, outcome, and
transition-link recorders separately; it does not bind their independently
generated session identities. The native turn hook currently writes zero
pre/post observation digests and `verified = 0`. The transition-link session ID
is not set at startup. Shutdown finishes outcome and transition-link recorders
without supplying outcome events to the offline linker. These are source-level
prerequisites to resolve and test before attempting a genuine eligible dataset.
Do not infer identity or verification from file proximity or a successful build.
