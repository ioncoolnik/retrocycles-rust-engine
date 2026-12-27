# Kaggle GPU training and checkpoint-resume workflow

PPO baseline for Retrocycles: compact MLP over the native deterministic
simulator (`libc01sim.so`). This file is the runbook for executing a real
training run on Kaggle (GPU or CPU) and resuming it across the 12-hour
session limit. The cloud workstation used for development has no GPU; the
training script itself is hardware-agnostic (the MLP baseline does not need
a GPU, but Kaggle's 2×T4/2×P100 sessions allow larger sweeps in one sitting).

## 1. What runs where

| Step | Environment | Why |
|---|---|---|
| Build `libc01sim.so` | Linux (cloud, Kaggle, WSL2) | C++ engine, glibc |
| PPO training (`train_ppo.py`) | Linux/Kaggle | SB3 PPO, CPU or GPU |
| Deterministic evaluation (`evaluate_policies.py`) | Linux/Kaggle | episode runner |
| Windows runtime validation | Windows machine | DPAPI, Job Objects, real launcher |

## 2. Session setup on Kaggle

Enable Internet in the notebook settings (Settings → Internet → On), then:

```python
# Cell 1 — fetch the repository at the training branch
import subprocess
subprocess.run([
    "git", "clone",
    "--branch", "publication/rust-engine-20261221",
    "https://github.com/BadrigariNikhilReddy/retrocycles-rust-engine",
    "repo",
], check=True)
```

```python
# Cell 2 — build the native simulator (about 10 minutes, 4 vCPU)
import subprocess
subprocess.run(["bash", "repo/integration/headless/build_headless.sh"],
               cwd="repo", check=True)
```

```python
# Cell 3 — Python dependencies (numpy/gymnasium/torch preinstalled on Kaggle)
import subprocess
subprocess.run([
    "pip", "install", "stable-baselines3==2.4.0", "gymnasium==1.0.0",
], check=True)
```

## 3. Launch a training run

```python
# Cell 4 — train, checkpointing every 50k steps under /kaggle/working
import os, subprocess
env = dict(os.environ,
           C01_SIM_LIB="/kaggle/working/repo/build/headless/libc01sim.so",
           C01_BRIDGE_LIB="",  # planner eval builds its own cdylib, step 2b below
           )
subprocess.run(
    ["/opt/conda/bin/python", "integration/ml/train_ppo.py",
     "--total-steps", "1_000_000",
     "--checkpoint-freq", "50_000",
     "--out", "/kaggle/working/runs/ppo-arena",
     "--seed", "42"],
    cwd="/kaggle/working/repo", env=env, check=True,
)
```

The run writes under `--out`:

* `checkpoints/rl-model_<steps>_steps.zip` — resume points;
* `final-model.zip` — the finished policy;
* `best-model.zip` — the checkpoint with the best validation standing
  (`--select-checkpoint best`, the default), copied out for the report;
* `monitor.csv` — per-episode reward/length curve;
* `eval/eval-report.json` — validation seeds (`VALIDATION_SEEDS`, 8001–8010),
  random vs planner vs learned; these are the seeds a choice may read;
* `eval/eval-report-cycles<N>.json` — the same report at each opponent count
  above the minimum when `--cycles-max` was used;
* `metadata.json` — seed, git commit, simulator SHA-256, hyper-parameters,
  library and Python versions, wall time, and the per-checkpoint validation
  scores the selection used.

Seeds are split three ways and the split is enforced by the code, not by
convention: training episodes come from the run's own seed stream, every choice
(checkpoint, threshold, configuration) reads `VALIDATION_SEEDS`, and only
`TEST_SEEDS` (9201–9220) is reported as a test result. The 9001–9005 set used in
earlier milestones is kept as a development set for continuity and is not a test
result.

### Training against a varying number of opponents

A policy trained against exactly one opponent degrades as opponents are
added. `--cycles-max` samples the cycle count uniformly per episode, so one
policy meets 2..N opponents:

```python
subprocess.run(
    ["/opt/conda/bin/python", "integration/ml/train_ppo.py",
     "--total-steps", "1_000_000",
     "--cycles", "2", "--cycles-max", "4",
     "--checkpoint-freq", "50_000",
     "--out", "/kaggle/working/runs/ppo-arena-var",
     "--seed", "42"],
    cwd="/kaggle/working/repo", env=env, check=True,
)
```

Each episode closes the previous engine world and builds a fresh one with the
sampled count (the ABI owns one world per process), which costs about 7 ms per
episode on the development workstation. Episode seeds come from their own
stream, independent of the policy seed, and `metadata.json` records
`cycles_sampling`. Evaluation then runs once per count in
`[--cycles, --cycles-max]` and writes one report per count.

## 4. Resume after the 12-hour limit

A Kaggle session ends after 12 hours. `train_ppo.py --resume` continues from
the last checkpoint:

```python
# Cell 5 (fresh session, after re-attaching /kaggle/working as a dataset)
subprocess.run(
    ["/opt/conda/bin/python", "integration/ml/train_ppo.py",
     "--total-steps", "1_000_000",
     "--resume", "/kaggle/working/runs/ppo-arena/checkpoints/rl-model_950000_steps.zip",
     "--out", "/kaggle/working/runs/ppo-arena",
     "--seed", "42"],
    cwd="/kaggle/working/repo", env=env, check=True,
)
```

`--resume` reloads optimizer state and recreates the training env with the
same seed; because the simulator is bit-reproducible for a given seed
(cross-process hash-equality tests in `integration/ml/test_native_sim.py`),
a resumed run continues the same episode distribution.

## 5. Evaluate and compare

```bash
python integration/ml/evaluate_policies.py \
    --model runs/ppo-arena/final-model.zip \
    --seeds 9001 9002 9003 9004 9005 \
    --out runs/ppo-arena/eval/eval-report.json
```

Acceptance for "the learned policy beats the planner": the learned mean
reward and win rate on the held-out seeds must exceed the planner's, with the
full per-episode JSON in `eval/eval-report.json` as the evidence. Until a
completed run shows that, the baseline is training infrastructure, not a
trained agent.

## 6. Reproducibility contract

Every artifact in a run directory is reproducible from `metadata.json`:
same repo commit + simulator binary digest + seed + hyper-parameters ⇒ the
same episode stream (the simulator is deterministic; see
`test_same_seed_and_actions_reproduce_exactly` in
`integration/ml/test_native_sim.py`, which replays across separate processes).
torch/SB3 seeds are fixed through `set_random_seed` at the start of training;
`--resume` re-seeds identically before loading the checkpoint.

## 7. Single-world ABI note

One process holds one engine world (engine globals are per-process, pinned by
`test_world_takeover_*` in `test_native_sim.py`). Training therefore uses a
single `Monitor`-wrapped env and SB3's `DummyVecEnv` default; do not pass
`n_envs > 1` with `SubprocVecEnv` on this ABI. Parallelism at scale = several
single-env processes (Kaggle: one per GPU session; scale-out via seeds).
