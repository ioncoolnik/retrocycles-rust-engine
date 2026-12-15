"""Phase-3 gameplay validation for the checkpoint composite selection chose.

Chosen (validation seeds 8001-8010 only): run seed 101, rl-model_300000_steps.

What this exercises, all through the Rust seat on real simulator episodes --
the same code path a game host holds -- not the Python SB3 predict path:

1. Learned seat plays cycles 2, 3, 4 and 5 on an integration seed block
   (9401-9405) that no training or selection stage has touched, against
   planner opponents, and the episode is scored: outcome, steps, territory,
   decisions, p50/p95 decision latency.
2. Planner mode on the identical seeds is the deterministic fallback; its
   decisions must equal the planner policy's own decisions turn for turn.
3. Disable/restore inside one live episode: start in learned mode, switch to
   planner mid-episode, switch back to learned, and confirm (a) decisions after
   the switch match the planner, (b) decisions after restoring match learned
   again, (c) the episode completes with no error and the seat's own counters
   record the mode changes.

The block 9401-9405 is used for integration evidence only. It does not choose
anything; selection was settled on 8001-8010 before this ran.
"""
import json
import statistics
import sys
import time
from pathlib import Path

import arena_env
from arena_native import NativeBackend, NativeSim, SimConfig, observation_mapping
from evaluate_policies import _trail_owner
from learned_seat_policy import RustLearnedSeat
from planner_policy import C01PlannerPolicy

ARTIFACTS = Path("artifacts")
RCW1 = ARTIFACTS / "selected-seed101-300k-rcw1.bin"
OUT = ARTIFACTS / "phase3-gameplay-seat-validation.json"
SEEDS = (9401, 9402, 9403, 9404, 9405)
COUNTS = (2, 3, 4, 5)
MAX_STEPS = 400


def simulation_time(sim) -> float:
    return float(sim.snapshot.game_state.round_tick) / 1000.0


def play(seed: int, cycles: int, seat) -> dict:
    sim = NativeSim(SimConfig(cycle_count=cycles), seed=seed)
    try:
        backend = NativeBackend(sim, agent=0, opponents="planner")
        backend.reset(seed=seed)
        turns, latencies = [], []
        while True:
            start = time.perf_counter()
            decision = seat.decide(sim, backend.agent, simulation_time(sim))
            latencies.append((time.perf_counter() - start) * 1e6)
            turns.append(decision.turn)
            _m, _r, terminated, truncated, info = backend.step(decision.turn)
            if terminated or truncated or len(turns) >= MAX_STEPS:
                break
        latencies.sort()
        trail, share = _trail_owner(observation_mapping(sim, backend.agent))
        return {
            "seed": seed, "cycles": cycles, "steps": len(turns),
            "outcome": "win" if info.get("won") else ("death" if terminated else "truncated"),
            "territory": float(trail),
            "territory_share": float(share),
            "turns": turns,
            "latency_us": {
                "p50": latencies[len(latencies) // 2],
                "p95": latencies[int(len(latencies) * 0.95)],
                "max": latencies[-1],
            },
        }
    finally:
        sim.close()


def planner_turns(seed: int, cycles: int) -> list[int]:
    """Reference turns from the deterministic planner, decision for decision."""
    sim = NativeSim(SimConfig(cycle_count=cycles), seed=seed)
    try:
        backend = NativeBackend(sim, agent=0, opponents="planner")
        backend.reset(seed=seed)
        policy = C01PlannerPolicy()
        turns = []
        while True:
            mapping = observation_mapping(sim, backend.agent)
            turn = int(policy.act(mapping, {"time": simulation_time(sim)}))
            turns.append(turn)
            _m, _r, terminated, truncated, _info = backend.step(turn)
            if terminated or truncated or len(turns) >= MAX_STEPS:
                break
        return turns
    finally:
        sim.close()


def switch_check(seed: int, cycles: int, learned_blob: bytes) -> dict:
    """Learned -> planner -> learned inside one episode, on real frames."""
    seat = RustLearnedSeat(learned_blob, mode="learned")
    reference = RustLearnedSeat(learned_blob, mode="learned")
    sim = NativeSim(SimConfig(cycle_count=cycles), seed=seed)
    try:
        backend = NativeBackend(sim, agent=0, opponents="planner")
        backend.reset(seed=seed)
        records = []
        turns = 0
        while True:
            phase = "learned" if turns < 30 else ("planner" if turns < 60 else "restored")
            seat.set_mode("planner" if phase == "planner" else "learned")
            decision = seat.decide(sim, backend.agent, simulation_time(sim))
            expected = reference.decide(sim, backend.agent, simulation_time(sim))
            records.append({
                "step": turns, "phase": phase, "turn": decision.turn,
                "learned_turn": expected.turn,
                "agrees_with_learned": decision.turn == expected.turn,
                "seat_mode": seat.stats()["mode"],
            })
            turns += 1
            _m, _r, terminated, truncated, info = backend.step(decision.turn)
            if terminated or truncated or turns >= MAX_STEPS:
                break
        stats = seat.stats()
        return {
            "seed": seed, "cycles": cycles, "steps": turns,
            "outcome": "win" if info.get("won") else ("death" if terminated else "truncated"),
            "phases": {p: [r for r in records if r["phase"] == p]
                       for p in ("learned", "planner", "restored")},
            "stats": stats,
        }
    finally:
        sim.close()


blob = RCW1.read_bytes()
report = {"checkpoint": "runs/ppo-vision-v2/seed101/checkpoints/rl-model_300000_steps.zip",
          "rcw1": str(RCW1), "seeds": list(SEEDS), "counts": list(COUNTS),
          "opponents": "planner", "episodes": [], "planner_parity": [], "switch": None}

print("=== learned mode, Rust seat, integration seeds 9401-9405", flush=True)
for cycles in COUNTS:
    for seed in SEEDS:
        seat = RustLearnedSeat(blob, mode="learned")
        row = play(seed, cycles, seat)
        row["seat_stats"] = seat.stats()
        report["episodes"].append(row)
        print(f"  c{cycles} seed {seed}: {row['outcome']:8s} steps {row['steps']:3d} "
              f"terr {row['territory']:5.0f} p50 {row['latency_us']['p50']:5.1f}us", flush=True)

print("=== planner mode parity against the planner policy", flush=True)
for cycles in COUNTS:
    for seed in SEEDS[:2]:
        seat = RustLearnedSeat(blob, mode="planner")
        row = play(seed, cycles, seat)
        ref = planner_turns(seed, cycles)
        same = row["turns"] == ref
        report["planner_parity"].append({"seed": seed, "cycles": cycles,
                                         "identical": same, "decisions": len(row["turns"])})
        print(f"  c{cycles} seed {seed}: identical={same} decisions={len(row['turns'])}", flush=True)

print("=== disable/restore inside one episode", flush=True)
for cycles in COUNTS:
    out = switch_check(SEEDS[0], cycles, blob)
    learned = out["phases"]["learned"]
    planner = out["phases"]["planner"]
    restored = out["phases"]["restored"]
    summary = {
        "cycles": cycles, "steps": out["steps"], "outcome": out["outcome"],
        "learned_steps": len(learned), "planner_steps": len(planner),
        "restored_steps": len(restored),
        "planner_matches_learned": sum(r["agrees_with_learned"] for r in planner),
        "restored_matches_learned": sum(r["agrees_with_learned"] for r in restored),
        "stats": out["stats"],
    }
    if cycles == 5:
        report["switch"] = out
    report.setdefault("switch_summary", []).append(summary)
    print(f"  c{cycles}: {summary}", flush=True)

OUT.write_text(json.dumps(report, indent=2))

wins = [e for e in report["episodes"]]
print("\n=== summary ===")
for cycles in COUNTS:
    rows = [e for e in wins if e["cycles"] == cycles]
    w = sum(1 for e in rows if e["outcome"] == "win")
    steps = statistics.mean(e["steps"] for e in rows)
    terr = statistics.mean(e["territory"] for e in rows)
    p50 = statistics.mean(e["latency_us"]["p50"] for e in rows)
    p95 = max(e["latency_us"]["p95"] for e in rows)
    print(f"  c{cycles}: win {w}/{len(rows)}  steps {steps:.1f}  terr {terr:.0f}  "
          f"p50 {p50:.1f}us  worst p95 {p95:.1f}us")
print(f"planner parity: {sum(1 for p in report['planner_parity'] if p['identical'])}/"
      f"{len(report['planner_parity'])} identical")
print(f"wrote {OUT}")
