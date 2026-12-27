# Machine-learning integration

This directory contains experimental PPO, simulator, dataset and evaluation
infrastructure. It is not a claim that a production policy or accepted training
dataset is available.

## Architecture

The Python environment consumes observations from the native simulator and can
compare learned policies with the deterministic Rust planner. Dataset readers
and validators remain fail-closed: structurally readable, unverifiable or
synthetic records are not automatically eligible for verified training.

## Reproducibility

Use the pinned dependency and workflow documentation before running an
experiment. Record the simulator revision, configuration, seed, observation
shape, action space, model hash and evaluation trace hash with every run.

## Current limitations

- Native Windows and live-capture gates remain operator-bound where documented.
- Historical checkpoints and experiments are evidence, not an automatic
  endorsement of their training quality.
- Do not start long training runs until simulator, provenance and dataset
  eligibility checks pass independently.

See [the Kaggle workflow](../../docs/kaggle-ppo-training-workflow.md) and the
phase-specific reports in `docs/` for exact commands and known blockers.
