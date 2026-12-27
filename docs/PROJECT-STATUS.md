# Project status

This page summarizes the repository using source code and recorded test or
validation evidence. A design document alone is not treated as proof of a
working feature.

| Area | Accomplishment | Evidence | Status |
| --- | --- | --- | --- |
| Rust engine | Arena geometry, collision queries, dynamic grids, navigation, replay, input, resources, meshes, networking and Windows adapters | `src/`, `tests/`, [architecture](architecture.md), [testing](testing.md) | Implemented; compatibility remains experimental |
| Native bridge | Rust/C ABI bridge, observation handling and recorder infrastructure | `integration/bridge/`, [native capture evidence](phase7-native-capture-evidence-report.md) | Implemented; live/native gates remain documented separately |
| Recording | Bounded route, transition, outcome, provenance and reconciliation tooling | `integration/bridge/src/route_*.rs`, Phase 6 reports | Tested offline; historical live captures are not automatically training-ready |
| Dataset tooling | DATASET construction, independent validation, eligibility and CLI tests | `integration/bridge/src/dataset/`, `tests/dataset_cli.rs` | Implemented and fail-closed |
| PPO | Training script, Gymnasium environment and export helpers | `integration/ml/train_ppo.py`, `arena_env.py`, `export_onnx.py` | Implemented infrastructure; training quality is experiment-specific |
| PPO experiments | Checkpoints and evaluation artifacts are retained where present | `integration/ml/`, experiment reports | Historical evidence; independently verified results must be read from each report |
| Learned policy | Runtime policy and hybrid arbitration modules exist | `integration/ml/learned_seat_policy.py`, `hybrid_policy.py`, Rust bridge learned-seat code | Experimental |
| Planner | Deterministic spatial planner and replay regressions | `src/`, `integration/bridge/src/ai/`, planner tests | Implemented and regression-tested |
| Multiplayer | Bounded input networking primitives exist | `src/net.rs`, networking tests | Engine networking is not claimed to be compatible with original servers |

## Current blockers

- The project is not a complete standalone Retrocycles replacement.
- Full native Windows gameplay validation remains operator-bound where noted in
  the integration handoff.
- A passing unit or simulator test does not establish multiplayer superiority,
  live-server compatibility or a verified training dataset.
- Strict Clippy has existing project-wide diagnostics documented in the
  release and validation reports.

## Reading guide

- [Architecture](architecture.md)
- [Development](development.md)
- [Testing](testing.md)
- [Kaggle/PPO workflow](kaggle-ppo-training-workflow.md)
- [Roadmap](../ROADMAP.md)
