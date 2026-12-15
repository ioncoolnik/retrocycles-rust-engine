"""Held-out evaluation harness for policies over the native simulator.

Runs complete episodes on genuine ``libc01sim.so`` simulator state (never the
test fixture) and reports, per policy: mean episode reward, mean survival
steps, and win/death/truncation rates over a fixed list of held-out seeds.

Policies compared:

* ``random``  — uniform turns from a seeded generator.
* ``planner`` — the deterministic Rust c01 steering planner (real decision
  logic, called through its C ABI; see :mod:`planner_policy`).
* ``learned`` — a trained PPO model (``stable_baselines3`` PPO, ``.zip``).

The harness is also a library: ``train_ppo`` calls :func:`run_evaluation`
with the freshly trained model so every training run ships with its own
held-out numbers.
"""

from __future__ import annotations

import json
from pathlib import Path
from typing import Callable

import numpy as np

import arena_env
from arena_native import NativeBackend, NativeSim, SimConfig
from planner_policy import C01PlannerPolicy

# Policies speak action indices; the episode runner converts them to turns
# through the env contract's own table.
TURN_TO_ACTION = {turn: index for index, turn in enumerate(arena_env.ACTION_TO_TURN)}
assert TURN_TO_ACTION == {0: 0, -1: 1, 1: 2}

DEFAULT_EVAL_SEEDS: tuple[int, ...] = (9001, 9002, 9003, 9004, 9005)
DEFAULT_MAX_DECISION_STEPS = 3_000  # arena_env.EnvConfig.max_decision_steps


class _EpisodeResult(dict):
    pass


def _run_episode(
    cycles: int,
    seed: int,
    act: Callable[[dict, np.ndarray | None], int],
    max_decision_steps: int = DEFAULT_MAX_DECISION_STEPS,
) -> _EpisodeResult:
    """Plays one full episode on the native simulator with a fixed seed."""
    sim = NativeSim(SimConfig(cycle_count=cycles), seed=seed)
    try:
        backend = NativeBackend(sim, agent=0)
        mapping, _info = backend.reset(seed=seed)
        total_reward = 0.0
        steps = 0
        outcome = "truncated"
        won = False
        while True:
            encoded = arena_env.encode_observation(mapping)
            turn = arena_env.ACTION_TO_TURN[act(mapping, encoded)]
            mapping, reward, terminated, truncated, info = backend.step(turn)
            total_reward += float(reward)
            steps += 1
            if info.get("won"):
                won = True
            if terminated or truncated or steps >= max_decision_steps:
                if won:
                    outcome = "win"
                elif terminated:
                    outcome = "death"
                else:
                    outcome = "truncated"
                break
        return _EpisodeResult(
            seed=seed,
            steps=steps,
            reward=round(total_reward, 6),
            outcome=outcome,
            final_time=round(float(info["time"]), 6),
        )
    finally:
        sim.close()


def _uniform_random(rng: np.random.Generator) -> Callable[[dict, np.ndarray | None], int]:
    def act(_mapping: dict, _encoded: np.ndarray | None) -> int:
        return int(rng.integers(0, 3))

    return act


def _planner() -> Callable[[dict, np.ndarray | None], int]:
    policy = C01PlannerPolicy()

    def act(mapping: dict, _encoded: np.ndarray | None) -> int:
        turn = policy.act(mapping, {"time": _mapping_time(mapping)})
        return TURN_TO_ACTION[turn]

    return act


def _mapping_time(mapping: dict) -> float:
    # The backend's info carries the simulation time; the planner only needs a
    # monotone simulation clock, which the round tick provides at ms scale.
    return float(mapping["game_state"]["round_tick"]) / 1000.0


def _learned(model) -> Callable[[dict, np.ndarray | None], int]:
    def act(_mapping: dict, encoded: np.ndarray | None) -> int:
        action, _states = model.predict(encoded, deterministic=True)
        return int(action)

    return act


def run_evaluation(
    model=None,
    seeds: tuple[int, ...] | list[int] = DEFAULT_EVAL_SEEDS,
    cycles: int = 2,
    random_seed: int = 1234,
) -> dict:
    """Evaluates random, planner and (when given) the learned policy."""
    results: dict = {"seeds": list(seeds), "cycles": cycles, "policies": {}}
    policies: dict[str, Callable[[dict, np.ndarray | None], int]] = {
        "random": _uniform_random(np.random.default_rng(random_seed)),
        "planner": _planner(),
    }
    if model is not None:
        policies["learned"] = _learned(model)

    for name, act in policies.items():
        episodes = [_run_episode(cycles, seed, act) for seed in seeds]
        counts = {"win": 0, "death": 0, "truncated": 0}
        for episode in episodes:
            counts[episode["outcome"]] += 1
        results["policies"][name] = {
            "episodes": episodes,
            "mean_reward": round(float(np.mean([e["reward"] for e in episodes])), 6),
            "mean_steps": round(float(np.mean([e["steps"] for e in episodes])), 3),
            "win_rate": counts["win"] / len(episodes),
            "death_rate": counts["death"] / len(episodes),
            "truncation_rate": counts["truncated"] / len(episodes),
        }
    return results


def summarise(results: dict) -> str:
    lines = []
    for name, stats in results["policies"].items():
        lines.append(
            f"{name:>8}: reward {stats['mean_reward']:+.3f}  steps {stats['mean_steps']:8.1f}  "
            f"win {stats['win_rate']:.0%}  death {stats['death_rate']:.0%}  "
            f"trunc {stats['truncation_rate']:.0%}"
        )
    return "\n".join(lines)


def main() -> int:
    import argparse

    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--model", type=Path, default=None, help="trained PPO .zip to evaluate")
    parser.add_argument("--cycles", type=int, default=2)
    parser.add_argument("--seeds", type=int, nargs="*", default=list(DEFAULT_EVAL_SEEDS))
    parser.add_argument("--out", type=Path, default=None, help="write the JSON report here")
    args = parser.parse_args()

    model = None
    if args.model is not None:
        from stable_baselines3 import PPO

        model = PPO.load(args.model)
    results = run_evaluation(model=model, seeds=tuple(args.seeds), cycles=args.cycles)
    report = json.dumps(results, indent=2)
    if args.out is not None:
        args.out.write_text(report)
        print(f"wrote {args.out}")
    print(summarise(results))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
