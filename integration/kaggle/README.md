# Kaggle execution package

Status: **prepared, partially verified.** The ML stack and the environment
contract are verified on Linux (see `integration/ml/metrics/`), and the three
notebooks are executed locally with auditable evidence in
`integration/kaggle/evidence/` (summary JSON plus an executed copy of each
notebook). Kaggle-side execution itself is **not verified**: no authenticated
kernel, no runtime smoke, no dataset mount. The native
simulator cannot yet be packaged for Kaggle because the deterministic step API
does not exist; nothing here fabricates training data, and the training notebook
is disabled by construction.

Every input must be uploaded or attached explicitly. Nothing may rely on the
author's Windows machine.

## 1. Dataset ingestion

1. Upload the accepted recording bundle as a private Kaggle Dataset, one
   directory per capture, each with its `manifest.json`, chunk files and sidecar.
2. Attach it to the notebook with *Add Data → Your Datasets*.
3. In the notebook, resolve the path from `/kaggle/input/<dataset-slug>/`.

No dataset is currently accepted (see `docs/phase7-rl-readiness-execution-checklist.md`,
gate E), so evaluation refuses to run rather than compute numbers from
unaccepted data.

## 2. Dataset verification

`integration/kaggle/preflight.py` is the gate that runs before any use, and it
fails closed:

```bash
python integration/kaggle/preflight.py \
  --repo-root <source tree> \
  --dataset-dir /kaggle/input/<slug> \
  --json
```

- `--dataset-dir` defaults to `$RETROCYCLES_DATASET_DIR`; `--simulator` defaults
  to `$RETROCYCLES_NATIVE_SIMULATOR`.
- **Hash checking is not done in Python.** Preflight runs the Rust dataset CLI
  (`target/{release,debug}/dataset validate <dir> --json`) and reports
  `status: valid` only when that binary exits 0, embedding its JSON report.
  If the CLI is not built, the status is `not_run` and the bundle is **not**
  accepted; a missing directory is `missing`, a non-zero exit is `invalid`, and
  an unparseable report is kept as raw `stdout` for review.
- `readiness` is `blocked` while any blocker is reported, and
  `pending_parity_and_runtime_gates` otherwise. The process exits non-zero
  unless `readiness == "ready"`.
- `ready` is currently unreachable by construction: `simulator.parity` is
  hard-coded `not_established` because no parity fixture suite exists yet. Treat
  that as the honest state, not as a bug to paper over — it opens when gate F
  (deterministic step API) and the parity fixtures land.

A bundle that fails any check is rejected; it is never silently downgraded to
"warning".

## 3. Environment setup

```bash
python -m venv /kaggle/working/venv
. /kaggle/working/venv/bin/activate
pip install -r integration/ml/requirements.txt
```

Kaggle images preinstall torch and gymnasium. Installing the requirements file
reproduces the verified set exactly (numpy 1.26.4 is required because
stable-baselines3 2.4.0 declares `numpy<2`).

## 4. Dependency installation (Rust bridge, optional on Kaggle)

`integration/kaggle/bootstrap_rust.sh` installs a pinned Rust toolchain and
builds the bridge crates for dataset validation in a Kaggle session. It is not
needed for the notebook smoke test.

## 5. Simulator build or package

The authoritative native core builds headless on Linux without autotools:

```bash
cd integration/headless && ./build_headless.sh
```

This produces `build/headless/bin/armagetronad-dedicated`. It starts, idles and
records, and is **not** a step-level simulator: no deterministic step API exists
yet (`integration/headless/README.md` documents the exact missing seam). Do not
present it as one, and do not record training data with it.

## 6. Notebooks

- `smoke_notebook.ipynb` — environment contract, encoder invariants, untrained
  policy forward pass. No training.
- `evaluation.ipynb` — fail-closed evaluation over an accepted bundle.
- `training_NOT_TO_RUN.ipynb` — future training notebook; every training cell is
  disabled and the notebook raises on execution.

## 7. Checkpoint and artifact export

When training is eventually authorised, write checkpoints to
`/kaggle/working/checkpoints/` (survives the session), never to
`/kaggle/temp/` (discarded), and export:

- `model.zip` (SB3) plus `config.json`, `metrics.json`, `requirements.txt`;
- `policy.onnx` from the same weights, verified for parity with
  `integration/ml/export_onnx.py` before it is treated as deployable.

Kaggle ends a session after 9 h of interactive use or 12 h of a batch run;
commit and save versions often, because `/kaggle/working` is the only persistent
path.

## 8. Resource and session limits

- CPU-only sessions are sufficient for the interface checks.
- A single GPU session (16 GB) is the assumed target for future training; memory
  estimate and run command live in `docs/phase7-rl-experiment-spec.md`.
- Long jobs must checkpoint every N updates and resume from the latest
  checkpoint instead of restarting.

## 9. Reproducibility metadata

`smoke_test.py` and `export_onnx.py` write JSON next to their metrics with:
generated_at, versions, source hashes, git commit, seeds, and explicit
`training_performed: false`. Attach that JSON to any Kaggle run so a reviewer can
tell which code produced which numbers.

## 10. What is still missing before this package can produce a policy

1. Deterministic native step API (time-source seam) — `integration/headless/README.md`.
2. Accepted dataset (gate E) for evaluation and for imitation baselines.
3. Authorisation to train, which the authoritative prompt forbids.
