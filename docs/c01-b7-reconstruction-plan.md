# C01 B7 reconstruction plan

Status: **reconstruction**, 2026-12-13. The original `c01-b7-implementation.patch` is absent from the
source transfer and is not recoverable. Nothing here claims to reproduce its bytes; this is an
independent implementation of the documented B7 requirements, kept additive and opt-in so every
existing recorder, ABI layout and dataset rule is unchanged.

## Documented requirements and where each lands

| Requirement | Implementation |
| --- | --- |
| Deterministic steering of the real local cycle toward the arena centre at 10 Hz | `integration/bridge/src/c01_steering.rs` (pure decision, unit-tested) called through `arena_c01_steering_decide` |
| Genuine native game actions, not fabricated observations | `observation.cpp` applies the decision through `gCycleMovement::Turn`, with the existing action-source attribution (`3 = policy`) and the current observation identity |
| Left/right with hysteresis, reverse when heading away | Deadband 0.12 rad, release 0.25 rad, reverse branch keeps turning until the centre is ahead |
| Measurement window starts only after the first valid `marker_one` sample | `observation.cpp` window start is gated on the first preflight sample whose local marker count is exactly one |
| Negative control reproducing the original failure | `RETROCYCLES_ARENA_STEERING=negative-control` disables steering while still requiring the window, so the run must fail with local markers missing |
| Failure logging, never blocking gameplay | Decisions that cannot be applied increment counters; no exception, no early return from capture |

Update 2026-12-13 (this run): the `arena_c01_steering_decide` C ABI export,
its C declarations, the header/Rust layout asserts, and the native
measurement-window + steering action wiring in `observation.cpp` are
implemented and verified as far as this Linux host allows. Native compilation,
relink and live capture require the Windows machine; see
`docs/provenance-status-20261213.md` and the two `patches/c01-*.patch` files.
| Optional geometry tracing | `RETROCYCLES_ARENA_TRACE_GEOMETRY=1` keeps the existing preflight geometry snapshot per changed sample and counts the rows |
| Fresh `build/` before a B7 preflight | PowerShell preflight clears `build/` artifacts it owns before launching |

## Verification split

Available on this Linux host: Rust unit tests for every steering rule, `cargo fmt`/`clippy`, the full
workspace suite, and a `g++` probe that compiles the public header and asserts the new struct sizes.

Windows only: the game build, the native call site, the preflight run and the negative control. Those
are handed off as commands, not claimed as executed.
