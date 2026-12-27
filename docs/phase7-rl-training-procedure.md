# Phase 7 — exact RL training procedure (historical snapshot, 2026-12-13)

**Historical snapshot note:** This procedure records the gated accepted-dataset workflow as of 2026-12-13. Later commits added `integration/ml/train_ppo.py` and saved PPO experiments. Those experiments do not by themselves satisfy the capture, dataset acceptance, or simulator-parity gates described here. Preserve this document as the original gated procedure; use `integration/ml/README.md` for the later ML implementation overview.

This is the procedure that was proposed to follow *after* authorisation. Following it now would
violate `Master-Execution-Prompt.txt` (SHA-256
`502806608e810a2abb8e1e42b54490362ab8b351f479d64a010f1c3e8bc3f539`), which
requires: do not start RL, do not create a trained model, stop immediately before
training begins, and do not put a neural network in the live decision loop.

Every command below is written so it can be reviewed now. Steps 0-3 are
verifiable today and were verified today; steps 4-8 are the part that must not
run.

## 0. Preconditions

- [ ] Written waiver naming which of the three prohibitions is lifted, and
      whether inference may enter the live loop (offline training only, or not).
- [ ] Gate E: an accepted bundle - `dataset validate <dir>` exits 0.
- [ ] Gate F: deterministic step API plus a parity fixture suite.
- [ ] Gate D: decision-complete observations.
- [ ] A GPU session with the pinned stack installed (step 1).

## 1. Environment (verified 2026-12-13)

```bash
python3 -m venv /kaggle/working/venv        # or any host venv
. /kaggle/working/venv/bin/activate
pip install -r integration/ml/requirements.txt
python -c 'import numpy, gymnasium, stable_baselines3, torch; print(numpy.__version__, gymnasium.__version__, stable_baselines3.__version__, torch.__version__)'
```

Verified result on Linux/Python 3.11 (measured this pass): numpy `1.26.4`,
gymnasium `1.0.0`, stable-baselines3 `2.4.0`, torch `2.5.1+cu124` (CPU host;
`numpy 1.26.4` because `stable-baselines3==2.4.0` declares `numpy<2`).

## 2. Interface checks (verified 2026-12-13 - safe, no training)

```bash
cd integration/ml
pytest -q test_arena_env.py     # 6 passed
python smoke_test.py            # checks_passed 3, checks_failed 0, training_performed false
python export_onnx.py           # parity_pass true, max_abs_diff 3.725e-08, untrained
```

If any of these fails, stop: the interface is broken and training would produce
uninterpretable numbers.

## 3. Bundle intake

```bash
# build the validator once, then accept or reject the bundle
cargo build --locked -p retrocycles-arena-bridge --bin dataset
target/debug/dataset validate /path/to/bundle --json
```

Requirements for acceptance: exit 0, manifest SHA-256 matches, per-chunk hashes
match, drop/write-error counters zero, executable provenance fields present,
eligibility flags set. Record the bundle's own SHA-256 and the validator JSON
next to the run - a bundle is refused, never warned about.

## 4. Parity check (must exist before step 5; does not today)

```bash
target/debug/dataset replay-check /path/to/bundle --simulator build/headless/bin/armagetronad-dedicated
```

Expected: every episode replays to the recorded observation stream inside the
parity tolerance. Divergent episodes are dropped and counted, and a bundle with
any divergence is not used for training. The deterministic step API this depends
on does not exist yet (`integration/headless/README.md`).

## 5. Training (DO NOT RUN)

The driver `integration/ml/train_ppo.py` does not exist by design. When it is
written, the run is:

```bash
python integration/ml/train_ppo.py \
  --dataset-dir /kaggle/input/<accepted-slug> \
  --backend native \
  --seed 0 \
  --decisions 1000000 \
  --checkpoint-every 20000 \
  --out /kaggle/working/checkpoints/seed0
```

Configuration and decision rule: `docs/phase7-rl-experiment-spec.md`. Five seeds
(0-4), one run each, reported per seed.

## 6. Checkpointing and resume

- Write to `/kaggle/working/checkpoints/<run>/step-<n>.zip` every 20,000
  decisions; `/kaggle/working` is the only persistent Kaggle path
  (`/kaggle/temp` is discarded).
- Resume with `--resume /kaggle/working/checkpoints/<run>/step-<n>.zip`; a resume
  must reproduce the same next action for the same observation, or the run is
  discarded.
- Keep `metrics.jsonl` (one line per update: step, loss, entropy, episode
  returns) so a killed session can be diagnosed instead of restarted blindly.

## 7. Artifacts and evidence to keep

| Artifact | Why |
|---|---|
| `model.zip` + `config.json` + `metrics.jsonl` | the run itself |
| `policy.onnx` + parity JSON from `export_onnx.py` | deployability, with the same weights |
| `smoke-*.json`, `onnx-parity-*.json` from `integration/ml/metrics/` | which code produced the numbers |
| bundle SHA-256 + validator JSON | which data the run used |
| git commit `718a719c8a68ab0605c16834aea9f3aae87aa9b9` plus the applied patch hashes | reproducibility |
| training log, seeds file | audit trail |

## 8. Failure handling

- Divergence in parity, non-finite loss, or entropy collapse to zero before
  100k decisions: stop the run, keep the artifacts, report it. Do not tune your
  way out of it in the same session.
- OOM: halve `n_steps` first; change one thing per attempt.
- Never re-use the test split for model selection, and never report a run that
  did not finish as a result.

## 9. The stop line

This document stops before step 5. Steps 0-3 have been executed and are
reported with their real results; step 4 does not exist yet; steps 5-8 are
blocked by that and by the missing authorisation. The remaining authorisation is
a written instruction that names which prohibition is waived, for which scope
(offline training versus live-loop inference), together with a GPU budget and an
accepted bundle.
