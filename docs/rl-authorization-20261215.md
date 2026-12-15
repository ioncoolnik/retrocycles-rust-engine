# RL authorisation and the native step API (2026-12-15)

## Policy

The Full ML / AI Autonomous Engineering Mandate supersedes every earlier
instruction that prohibited RL training. The prohibitions in
`docs/phase7-stage3-step8b3-independent-reaudit.md`,
`docs/phase7-stage3-step8b4-legacy-inspection-implementation.md` and
`docs/rl-readiness-execution-journal.md` are kept in place and marked superseded;
they are historical records, not current policy.

## What exists in this branch

- `integration/headless/c01_sim.h` — versioned C ABI (`C01_SIM_ABI_VERSION 1`):
  `c01_sim_create/reset/step/observe/read_walls/state_hash/last_error/close`,
  config, cycle and snapshot structs, error codes `C01_SIM_E_*`.
- `integration/headless/c01_sim.cpp` — headless host: boots the engine, builds
  the live grid with `gGame::SetupGrid()`, spawns cycles through the engine's own
  `init_game_objects()` (one team per policy player), advances the world with a
  fixed timestep over an injected clock, and extracts ABI-v2 observations.
- `integration/headless/upstream-sim-seam.patch` — the seven engine files the
  host needs (`tSysTime`, `tRandom`, `gGame.{h,cpp}`, `gCycle.cpp`). Apply with
  `patch -p1 --fuzz=0` inside the tree that contains `upstream/armagetronad`.
- `integration/ml/arena_native.py` — ctypes binding (`NativeSim`, `NativeBackend`,
  `make_env`, `observation_mapping`).
- `integration/ml/arena_env.py` — `ArenaCyclesEnv`, a gymnasium environment that
  now runs genuine native episodes.
- `integration/ml/test_native_sim.py`, `integration/ml/test_arena_env.py`.

## Build

```
bash integration/headless/build_headless.sh     # writes build/headless/libc01sim.so
C01_SIM_LIB=$PWD/build/headless/libc01sim.so python -m pytest integration/ml -q
```

The library must be linked with `-Wl,-Bsymbolic`: the engine's static
initialisers rely on their own copies of its globals, and a host that `dlopen`s
the library interposes them otherwise, crashing during init.

## Constraints

- One simulator per process: the engine has a single current game and a single
  global grid, so a second `c01_sim_create` returns `C01_SIM_E_STATE`.
- The seed pins the episode; the world has no stochastic element beyond the
  spawn seat order today.
- Linux x86-64 only so far. Windows and any other platform are unbuilt and
  untested.
