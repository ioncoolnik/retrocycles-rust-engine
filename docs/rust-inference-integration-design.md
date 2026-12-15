# Rust inference integration design (learned policy inside the game)

Status: design, phase 1 not yet implemented. Nothing here changes game behaviour
until the integration lands behind a build feature.

## Goal

Run the best validated PPO checkpoint inside the actual game process with:

- no Python and no onnxruntime dependency,
- decision latency at or below the deterministic planner's (~14 µs measured),
- a guaranteed fallback to the deterministic planner on any failure,
- byte-identical action selection with the Python evaluation path.

## Why pure Rust, not ONNX Runtime

The selected policies are fixed-shape MLPs: 64-64 tanh hidden layers over a
121-value observation (97 ABI core + 4 slots x 6 opponent features), 3 logits
out (`arena_env.py:38-44`, PPO `net_arch=[64,64]`). A forward pass is two
matrix multiplies and tanh — roughly 8k multiply-adds, a few microseconds in
Rust. Embedding the weights avoids:

- the Windows onnxruntime DLL ship and version pin,
- nondeterministic kernel selection between CPU backends,
- a new C dependency in the attested game build.

Parity is enforced by a golden-vector test instead of a shared runtime.

## Contract with the Python side

- Evaluation selects actions with `model.predict(obs, deterministic=True)`
  (`evaluate_policies.py:173`) — greedy argmax over logits. Rust must implement
  exactly that, including tie-breaking: numpy argmax takes the lowest index on
  ties, so Rust does the same.
- Observation layout: `OBSERVATION_DIM + opponent_slots * OPPONENT_FEATURES`
  floats (121 with four slots), core first, zero-padded slots when fewer cycles
  are nearby (`arena_env.py:226`). The exporter must freeze `opponent_slots = 4`, the
  configuration every competitive model trained and was selected under.
- The 97-value core is already ABI-stable (`arena_env.py:14`).

## Model loading

1. Exporter (`export_weights.py`, new, in `integration/ml/`): reads a checkpoint
   zip with SB3, extracts `policy.mlp_extractor` + `action_net` weights, applies
   the standard SB3 flattening (shared body if `net_arch` is shared — the
   selected checkpoints use the default shared 64-64 body), writes a
   versioned binary blob:

   ```
   magic  "RCW1"
   u32    format_version = 1
   u32    observation_dim  (121)
   u32    hidden_dim       (64)
   u32    actions          (3)
   f32[]  w1 (137x64), b1 (64), w2 (64x64), b2 (64), w3 (64x3), b3 (3)
   ```

   Weights are the exact float32 tensors SB3 holds — no quantization in phase 1.
2. Loader (`integration/bridge/src/learned_policy.rs`): parses the blob, rejects
   wrong magic/version/dims, rejects non-finite weights, validates the full
   shape against the constants above. Parse failure is not recoverable at
   runtime: the policy falls back to the planner (below), never guesses.
3. The blob ships beside the game binary and is read once at startup, not per
   decision. Loading happens before the first cycle spawns; a load failure
   downgrades the seat to planner-only for the whole match (logged once).

## Action selection per decision cycle

1. Encode the ABI-v2 observation into 121 floats exactly as
   `arena_env.encode_observation` does (the Rust side already builds the 97-core
   in `observation.rs`; the opponent-feature block ports
   `arena_env.py:38-92` — same order, same normalization, zero-padded slots).
2. Forward pass: `h1 = tanh(w1 x + b1)`, `h2 = tanh(w2 h1 + b2)`,
   `logits = w3 h2 + b3`, `action = argmax(logits)`.
3. No sampling, no exploration, no value head use at inference.

## Latency limits

- Budget: the planner decides in ~14 µs (`evaluate_policies` report, planner
  latency column). The learned forward pass must stay under 25 µs per decision
  at 121x64x64x3 on the target hardware, leaving the encoding cost shared with
  the existing planner path.
- Gate: a Rust benchmark (`cargo bench`-style test with a wall-clock budget)
  fails the build if the median exceeds the budget. Encoding cost is measured
  separately because the planner shares it.
- If a decision cannot complete (it cannot block in practice — the forward pass
  is bounded), the fallback path below applies.

## Fallback behavior

The deterministic Rust planner stays the shipped safety net:

1. Blob missing or corrupt at startup -> planner-only seat.
2. Any non-finite value in the observation encoding -> planner for that decision
   (per-decision, logged at most once per second to avoid log spam).
3. Observation outside the trained envelope (opponent slots requested but not
   provisioned, i.e. dim mismatch) -> planner-only seat for the match.
4. No runtime preference switching: the operator chooses the mode at startup
   (`learned`, `planner`, `auto` = learned with automatic planner fallback);
   `auto` is the default.

## Parity and acceptance tests

1. Golden vectors: the exporter also emits a set of (observation, action) pairs
   from the real checkpoint across dev episodes; a Rust test asserts the same
   argmax actions on the same inputs, bit-for-bit observations.
2. End-to-end: the headless host drives the Rust-learned seat through full
   episodes against planner opponents; win/survival/territory must match the
   Python-reported numbers on the same seeds within episode-level identity
   (deterministic simulation: same seeds, same actions, identical trajectories).
3. Only after (2) passes on Linux **and** Windows does the integration count as
   production-validated; until then the planner remains the default seat policy.

## Latency and decision-quality roles

Phase 1 ships the learned seat as an alternative, not a replacement: the
hybrid/arbitration layer stays out until component profiling shows a win (the
current hybrid veto adds 55-58 µs and no measured wins). The planner remains
available as the zero-dependency fallback forever.
