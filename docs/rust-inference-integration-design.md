# Rust inference integration design (learned policy inside the game)

Status: phases 1 and 2 are implemented. `learned_observation.rs` encodes an
ABI-v2 frame into the 121-value vector, `learned_policy.rs` runs the RCW1
forward pass, and `learned_seat.rs` exposes the seat a host steers a cycle
with (`arena_learned_*`). A seat defaults to the deterministic planner; nothing
changes game behaviour unless a host opens one in `learned` or `auto` mode, so
the planner-only path stays exactly as it was.

## Implemented surface (phase 2)

- `arena_learned_seat_open(blob, len, config, &seat)` — `config.mode` is
  `0 planner`, `1 learned`, `2 auto`. `learned` refuses to open without usable
  weights (`ARENA_LEARNED_NO_MODEL`); `auto` opens and steers with the planner
  until a valid blob is supplied.
- `arena_learned_seat_decide(seat, observation, simulation_time, &decision)` —
  one turn per call. `decision.source` says whether the learned policy (2) or
  the planner (1) produced it and `decision.reason` carries the fallback code.
- `arena_learned_seat_stats(seat, &stats)` — decisions, learned, planner,
  encode/inference/load failures and the last fallback reason.
- `arena_learned_seat_set_mode(seat, mode)` — runtime switch. Flipping a live
  seat between modes is allowed (`learned` is refused when the seat holds no
  weights, leaving the mode unchanged).
- `arena_learned_seat_close(seat)`.

Measured on this Linux box (release cdylib unless stated): a decision costs
15.3 µs of Rust at 132 walls / 2 players (debug build: 224 µs), which is inside
the 25 µs budget above. The Python host pays 103 µs p50 / 160 µs p95 because it
marshals the frame through ctypes first; the engine calls the ABI directly and
does not pay that. The model itself is 48,672 bytes (12,163 `f32` weights); the
measured peak process RSS growth over a 120-decision episode was 9.8 MiB,
dominated by the simulator and host buffers rather than the weights.

Identity: the Rust encoder reproduces `arena_env.encode_observation` bit for
bit on 12 captured native frames, and the Rust seat returns the same turn as
`PPO.predict` on every frame of six lock-step episodes (seeds 9301-9303 at 2
and 5 cycles). `planner` mode returns the same turns as the Python
`C01PlannerPolicy` binding on whole episodes.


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

1. Blob missing or corrupt at startup -> planner-only seat in `auto`, refused in
   `learned`.
2. Any non-finite value in the observation encoding -> planner for that decision
   (counted in `encode_failures`).
3. A forward pass that produces a non-finite logit -> planner for that decision
   (counted in `inference_failures`); it must not silently read as action 0.
4. Observation width mismatch for these weights -> planner for that decision.
5. Mode switching at runtime is allowed (a host may enable or disable the model
   between decisions); enabling `learned` on a seat without weights is refused
   and leaves the seat steering.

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

The phase-1 plan put the host wiring behind a compile-time feature flag. Phase 2
does not do that: the choice is a runtime mode on the seat (`planner`, `learned`,
`auto`, `arena_learned_seat_set_mode`), because a build feature cannot be
exercised by the tests that matter here — enabling and disabling the policy
between decisions inside one process, and failing back to the planner while the
game keeps running. The learning path is compiled in unconditionally, its cost
is the parse at `open` plus a few microseconds per decision, and an
un-built-against host still gets identical behaviour because `planner` is the
default mode.

## Known limits (what is not done)

- No in-engine call site yet. The Armagetron AI hook (`arena_ai_decide`) carries
  a small sensor snapshot (self position, three sensors, nearby players), not an
  ABI-v2 frame, so the learned seat cannot be fed from it as it stands. The seat
  is exercised through the host loop the headless simulator provides
  (`learned_seat_policy.py` calls the same ABI the engine would). Handing the
  engine's ABI-v2 observation to the seat is a C++ change in the engine seam
  that has not been made.
- Engine warm-up: the first episode of a given configuration inside a process
  does not reproduce later runs of the same configuration, even with the
  deterministic planner driving every seat (observed on seeds 9301-9304 at 2-5
  cycles; later runs of the same configuration then agree exactly). Decision
  identity is therefore asserted frame by frame, and trajectory identity after
  one warm-up episode. Any evaluation that plays a configuration once per
  process inherits that variance.
- Windows runtime acceptance has still not happened; every number here is from
  Linux.

