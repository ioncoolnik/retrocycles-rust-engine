# Machine-learning research and evaluation

This directory contains the repository's experimental reinforcement-learning
code, policy evaluation tools, opponent models, hybrid arbitration, model
exports, test suites, and recorded experiment artifacts.

It is research infrastructure, not a claim that the full Retrocycles game has
been replaced in Rust or that an AI has been deployed to an external multiplayer
server.

## Implementation map

| Component | Responsibility |
| --- | --- |
| `arena_env.py` | Gymnasium environment contract, observation encoding, action mapping, and reward interface. |
| `arena_native.py` | ctypes interface to the native C01 simulator ABI. The compatible native simulator library must be supplied separately. |
| `train_ppo.py` | Stable-Baselines3 PPO training driver with checkpoints and run metadata. |
| `evaluate_policies.py` | Paired episode evaluation for random, planner, learned, and hybrid policies. |
| `opponents.py` | Seeded opponent styles and mixed/competitive opponent sets. |
| `planner_policy.py` | Deterministic Rust planner interface used as a baseline. |
| `hybrid_policy.py` | Planner policy with learned tactical overrides. |
| `opponent_model.py` | Experimental prediction model for opponent behaviour. |
| `learned_seat_policy.py` | Runtime binding for the exported learned policy and planner fallback. |
| `export_weights.py`, `export_onnx.py` | Model export and inference-parity checks. |
| `select_composite.py` | Checkpoint selection using documented validation metrics. |

The C ABI and native observation structures are defined in
`../bridge/src/` and `../include/`. Keep the Python mirror aligned with those
contracts; the test suite contains checks against the Rust definitions.

## Environment contract

The current Python environment source defines:

- **Core observation:** 97 finite float32 values.
- **Optional opponent context:** up to four opponent slots, six features per
  slot. When all slots are enabled, this adds 24 values to the core vector.
- **Action space:** three discrete choices mapped to left, straight, and right
  turns; the native turn values are -1, 0, and 1.
- **Decision cadence:** 0.1 seconds of simulation time (10 decisions per
  simulation second).
- **Backend:** a native simulator implementation. The environment does not
  silently substitute synthetic or fixture transitions when the native backend
  is missing.

The simulator ABI version and observation ABI version are defined in
`arena_native.py`. Check those constants and the native library digest in each
run's metadata before attempting to reproduce an experiment.

## Training and evaluation

The training driver uses Stable-Baselines3 PPO. Run metadata records the seed,
simulator digest, hyperparameters, opponent configuration, validation seeds,
software versions, and checkpoint-selection decision.

For example, the tracked `ppo-vision-v2/seed101/metadata.json` records a
400,000-step PPO run with an MLP policy using hidden layers [64, 64], four
opponent feature slots, and episodes sampling between two and five cycles.
The selected checkpoint is recorded separately from the final checkpoint.
This is one experiment configuration, not a universal setting for every run.

The evaluation harness distinguishes validation seeds from held-out test seeds
and reports win rate, survival steps, territory, reward, and decision latency
as separate measures. Consult the JSON report and matching run metadata before
quoting any number. Do not compare runs that use different observation layouts,
simulator builds, opponents, or evaluation splits as though they were identical.

Typical local entry points:

```bash
python -m pip install -r integration/ml/requirements.txt
python integration/ml/train_ppo.py --help
python integration/ml/evaluate_policies.py --help
```

Training requires a compatible native simulator library and the pinned Python
environment. The committed `libretrocycles_arena_bridge.so` is the Rust bridge
library; it is not interchangeable with the `libc01sim.so` simulator expected
by `arena_native.py`.

## Artifact layout

- `runs/` — experiment-specific checkpoints, selected models, metadata,
  monitor logs, and evaluation reports.
- `artifacts/` — selected policy exports, benchmark reports, opponent-model
  weights, and other derived outputs.
- `test_*.py` — environment, simulator, opponent, policy, and packaging tests.
- `*.ipynb` — Kaggle preparation and evaluation notebooks live in
  `../kaggle/`.

Checkpoints are retained to make past experiments auditable. Do not remove or
consolidate them solely because their filenames or sizes look similar. Verify
hashes, metadata, selection reports, and code references first.

## Status and limitations

The repository contains PPO training code and saved experiment artifacts.
That fact is separate from the evidence gates for the native capture-to-dataset
pipeline, deterministic simulator parity, and live game integration. The
Kaggle guide and Phase 7 reports document those gates and their dated status.

Before claiming a new experiment is reproducible:

1. Build or obtain the exact compatible simulator library.
2. Verify its ABI version and SHA-256 against the run metadata.
3. Install the pinned requirements in an isolated Python environment.
4. Run the relevant environment and native-simulator tests.
5. Re-run evaluation using the recorded seeds and opponent configuration.
6. Preserve the resulting reports and distinguish validation from test results.

No model artifact alone proves live multiplayer deployment, full game
compatibility, or general superiority over the deterministic planner.
