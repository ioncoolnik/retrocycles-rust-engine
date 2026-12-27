# Phase 7 / Stage 9 — RL experiment specification (2026-12-13 snapshot)

**Historical snapshot note:** This specification records the gated dataset-based experiment plan as of 2026-12-13. Later repository state includes `integration/ml/train_ppo.py` and PPO experiment artifacts. Those later experiments must not be conflated with this specific accepted-recording/parity-gated pipeline. The original scope and gates below are preserved as written for historical traceability.

Status at the time of this document: **design only. Nothing in this specification had been executed, and this gated procedure was not authorized.** `Master-Execution-Prompt.txt`
(SHA-256 `502806608e810a2abb8e1e42b54490362ab8b351f479d64a010f1c3e8bc3f539`)
forbids starting RL or creating a trained model, and requires stopping
immediately before training begins. Every number below is either a measured
fact with its source or an explicitly labelled proposal.

## 1. Question

Given a *decision-complete* observation contract and an accepted recording
bundle, can a small PPO policy outperform the shipped scripted planner on
held-out captures at equal decision cadence, without using any information the
native planner does not have?

This is a falsifiable question with a negative outcome that counts: if no policy
beats the scripted baseline, the pipeline still reports a valid result.

## 2. Entry conditions (all must hold before the run is legal or meaningful)

| Condition | Gate | State on 2026-12-13 |
|---|---|---|
| Authorisation to train, in writing, naming which prohibition is waived | - | **absent** |
| Accepted dataset bundle | E | **not met** - no genuine `.ds4v` / `dataset-manifest-v2.json` present |
| Deterministic step API on the authoritative core | F | **not met** - `tron/gGame.cpp:3325` uses `se_GameTime()` |
| Parity fixture suite (replay equals recording) | F | **not met** |
| Decision-complete observations | D | **not met** |
| Environment interface verified | - | **met** - `integration/ml/`, 6 pytest tests |

A run that starts with any of the first five unmet produces numbers that cannot
be interpreted. The pipeline refuses instead (see `integration/ml/arena_env.py`,
which will not construct without a real backend).

## 3. Contracts (fixed by the repository, not by this document)

- Observation: 97 float32 - a 17-field header plus 16 five-field segment slots
  (`integration/bridge/src/observation.rs`; mirrored and drift-tested in
  `integration/ml/arena_env.py`).
- Actions: 3 discrete - `TURN_LEFT`, `TURN_STRAIGHT`, `TURN_RIGHT`
  (`integration/bridge/src/c01_steering.rs`).
- Decision cadence: `DECISION_PERIOD_S = 0.1` (10 Hz).
- Episodes end on cycle death, match end, or a horizon; truncation is reported
  separately from termination and is never counted as survival.

## 4. Arms

| Arm | Definition | Purpose |
|---|---|---|
| `scripted` | Shipped planner, canonical replay checksum `fa1cec27bebf19f5` | Baseline to beat |
| `uniform` | Uniform random over 3 actions, seeded | Leakage / degenerate check |
| `noop` | Always `TURN_STRAIGHT` | Trivial floor |
| `ppo` | PPO, seed-averaged | Treatment |

All four arms run on **identical** episode sets with identical seeding.

## 5. Proposed PPO configuration (unvalidated proposal)

| Item | Proposal | Note |
|---|---|---|
| Library | `stable-baselines3==2.4.0`, PPO | pinned in `integration/ml/requirements.txt` |
| Policy | `MlpPolicy`, hidden `[64, 64]`, `tanh` | 4,291 parameters at 97->64->64->3; small on purpose |
| `n_steps` | 2048 | ~3.4 min of decisions per update at 10 Hz |
| `batch_size` | 256 | divides 2048 |
| `gamma` / `gae_lambda` | 0.99 / 0.95 | horizon ~100 decisions |
| `learning_rate` | 3e-4, linear decay | |
| `clip_range` | 0.2 | |
| `ent_coef` | 0.01 | keep exploration while reward may be sparse |
| Seeds | 0, 1, 2, 3, 4 | five runs per arm, results per seed reported |
| Budget | 1e6 environment decisions per seed | ~27.8 h of game time at 10 Hz before parallelism |

Memory: the policy and rollout buffer are negligible (4,291 parameters; 2048 x
97 float32 buffer is about 0.8 MB). The binding cost is simulator throughput,
which is unmeasured (gate H) - the 16 GB single-GPU Kaggle target is assumed to
be sufficient for the policy and not to be the constraint.

Driver: **`integration/ml/train_ppo.py` does not exist and must not be created
under the current authority.** When training is authorised it will take
`--dataset-dir`, `--backend`, `--seed`, `--decisions`, `--out`, and refuse any
run whose bundle has not passed `dataset validate`.

## 6. Evaluation protocol

- Splits by capture, fixed before the first training run: 60 % train, 20 %
  validation (model selection only), 20 % test (touched once, reported as is).
  A capture never appears in two splits, so route memorisation is measurable.
- Primary metric: mean route progress per episode, with a bootstrap 95 %
  interval over episodes. Reported per seed and pooled.
- Secondary: crash rate, per-decision latency, action entropy.
- Comparisons: `ppo` vs `scripted` on the test split, paired by episode.
- Invalid episodes (replay divergence, dropped frames, recorder errors) are
  excluded and counted, never silently averaged in.

## 7. What would count as success

A pre-registered decision rule, so the result cannot be read backwards:

1. `ppo` beats `scripted` on the test split with a 95 % interval excluding zero
   improvement, on at least three of five seeds; and
2. `ppo` beats `uniform` and `noop` on the same split, so the gain is behaviour
   and not luck; and
3. replay parity holds on every evaluated episode.

Anything else is reported as a negative or inconclusive result. There is no
"almost good enough" outcome.

## 8. Risks and controls

- **Observation leakage** - the contract may encode future or privileged state.
  Control: gate D evidence plus an ablation that zeroes each feature group and
  measures the drop.
- **Fixture contamination** - fixtures must never reach training. Control:
  `arena_env.ArenaCyclesEnv` accepts an injected backend; the training driver
  rejects any backend whose `source` matches the fixture label.
- **Wall-clock coupling** - until the time-source seam lands, any RL timing
  measurement is meaningless. Gate F blocks this spec.
- **Overfitting to one capture** - split by capture, not by timestep.

## 9. Stop line

The run stops immediately before the first optimizer step. Producing this
document, the environment, the smoke test, the ONNX export check and the
notebooks is preparation; it is not training, and it is where this phase ends.
