"""Held-out evaluation harness for policies over the native simulator.

Runs complete episodes on genuine ``libc01sim.so`` simulator state (never the
test fixture) and reports, per policy and per configuration: win rate, survival
(decision steps), territory (trail length the cycle owns), episode reward and
decision latency, each as its own number — a policy that survives longer is not
credited with a win it did not earn.

Policies compared:

* ``random``  — uniform turns from a seeded generator.
* ``planner`` — the deterministic Rust c01 steering planner (real decision
  logic, called through its C ABI; see :mod:`planner_policy`).
* ``learned`` — a trained PPO model (``stable_baselines3`` PPO, ``.zip``).
* ``hybrid``  — the planner with learned tactical overrides (see
  :mod:`hybrid_policy`).

Opponents are the seeded per-seat policies of :mod:`opponents`. Every policy
faces the same opponent seats for a given ``(cycles, seed)``, so the comparison
is paired. ``DEFAULT_EVAL_SEEDS`` are the seeds the training runs never touch;
``HELDOUT_CONFIGS`` adds configurations (neighbour counts and opponent styles)
that no training run sampled.

The harness is also a library: ``train_ppo`` calls :func:`run_evaluation` with
the freshly trained model so every training run ships its own held-out numbers.
"""

from __future__ import annotations

import json
import time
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

#: Test seeds: no training run and no selection step reads them. Only numbers
#: measured here are reported as results.
TEST_SEEDS: tuple[int, ...] = tuple(range(9201, 9221))
#: Validation seeds: the only seeds a checkpoint choice or a threshold sweep may
#: look at. Disjoint from both the training stream and :data:`TEST_SEEDS`.
VALIDATION_SEEDS: tuple[int, ...] = tuple(range(8001, 8011))
#: Development seeds used while tuning the 2026-12-15 milestone. Reports still
#: carry them for continuity, but a number from this set is not a test result.
DEFAULT_EVAL_SEEDS: tuple[int, ...] = (9001, 9002, 9003, 9004, 9005)
DEFAULT_MAX_DECISION_STEPS = 3_000  # arena_env.EnvConfig.max_decision_steps
DEFAULT_OPPONENTS = "mixed"

#: Configurations no training run covers, so a report says how a policy behaves
#: outside the distribution it was shaped on.
HELDOUT_CONFIGS: tuple[dict, ...] = (
    {"cycles": 6, "opponents": "mixed"},
    {"cycles": 7, "opponents": "mixed"},
    {"cycles": 5, "opponents": "avoider"},
    {"cycles": 4, "opponents": "circler"},
)
#: Extra seeds for those configurations (never used in training).
HELDOUT_EXTRA_SEEDS: tuple[int, ...] = (9101, 9102, 9103)


def _trail_owner(mapping: dict) -> tuple[float, float]:
    """Length of trail the local cycle owns and its share of all trail."""
    local = [p for p in mapping["players"] if p["flags"] & 0x8]
    if not local:
        return 0.0, 0.0
    owner_id = local[0]["player_id"]
    total = 0.0
    mine = 0.0
    for wall in mapping["walls"]:
        length = float(
            np.hypot(
                wall["end"]["x"] - wall["start"]["x"],
                wall["end"]["y"] - wall["start"]["y"],
            )
        )
        total += length
        if wall["owner_id"] == owner_id:
            mine += length
    return mine, (mine / total if total > 0 else 0.0)


def _run_episode(
    cycles: int,
    seed: int,
    act: Callable[[dict, np.ndarray | None], int],
    max_decision_steps: int = DEFAULT_MAX_DECISION_STEPS,
    opponents: str | None = DEFAULT_OPPONENTS,
    opponent_slots: int = 0,
) -> dict:
    """Plays one full episode on the native simulator with a fixed seed."""
    sim = NativeSim(SimConfig(cycle_count=cycles), seed=seed)
    try:
        backend = NativeBackend(sim, agent=0, opponents=opponents)
        mapping, _info = backend.reset(seed=seed)
        initial_players = len([p for p in mapping["players"] if p["flags"] & 0x1])
        total_reward = 0.0
        steps = 0
        outcome = "truncated"
        won = False
        decision_s = 0.0
        while True:
            encoded = arena_env.encode_observation(mapping, opponent_slots)
            started = time.perf_counter()
            turn = arena_env.ACTION_TO_TURN[act(mapping, encoded)]
            decision_s += time.perf_counter() - started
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
        trail, share = _trail_owner(mapping)
        alive = int(info.get("alive_count", 0))
        return {
            "seed": seed,
            "cycles": cycles,
            "opponents": opponents,
            "steps": steps,
            "reward": round(total_reward, 6),
            "outcome": outcome,
            "final_time": round(float(info["time"]), 6),
            "territory": round(trail, 1),
            "territory_share": round(share, 4),
            "decision_us": round(decision_s / steps * 1e6, 2),
            "survivors": alive,
            "eliminated": max(0, initial_players - alive),
        }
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


def _average(episodes: list[dict], key: str) -> float:
    return float(np.mean([episode[key] for episode in episodes]))


def wilson_interval(successes: int, trials: int, z: float = 1.959963984540054) -> list[float]:
    """95 % Wilson score interval for a proportion.

    Wilson rather than the normal approximation because a win rate of 0/20 is a
    real outcome in this arena and the textbook interval collapses to a point
    there, which would read as "certainly zero".
    """
    if trials <= 0:
        return [float("nan"), float("nan")]
    p = successes / trials
    denominator = 1.0 + z * z / trials
    centre = (p + z * z / (2.0 * trials)) / denominator
    spread = z * np.sqrt(p * (1.0 - p) / trials + z * z / (4.0 * trials * trials)) / denominator
    return [round(max(0.0, centre - spread), 4), round(min(1.0, centre + spread), 4)]


def bootstrap_mean_interval(
    values: list[float], draws: int = 4000, seed: int = 20261215
) -> list[float]:
    """95 % percentile bootstrap interval for a mean.

    Fixed generator seed so a report reproduces exactly; resampling the observed
    episodes makes no assumption about their distribution, which matters for
    survival steps, where a few long truncated episodes skew the mean.
    """
    if not values:
        return [float("nan"), float("nan")]
    sample = np.asarray(values, dtype=np.float64)
    rng = np.random.default_rng(seed)
    means = rng.choice(sample, size=(draws, sample.size), replace=True).mean(axis=1)
    return [round(float(np.percentile(means, 2.5)), 3), round(float(np.percentile(means, 97.5)), 3)]


def paired_interval(
    a: list[float], b: list[float], draws: int = 4000, seed: int = 20261215
) -> dict:
    """Mean paired difference ``a - b`` with a 95 % percentile bootstrap interval.

    Paired because every policy meets the same opponents on the same seed, so the
    seed-to-seed variation that dominates these episodes cancels in the
    difference. An interval that straddles zero means the two policies are not
    distinguishable on this data, whatever their mean difference says.
    """
    if len(a) != len(b) or not a:
        raise ValueError("paired_interval needs two equal-length, non-empty samples")
    deltas = np.asarray(a, dtype=np.float64) - np.asarray(b, dtype=np.float64)
    rng = np.random.default_rng(seed)
    means = rng.choice(deltas, size=(draws, deltas.size), replace=True).mean(axis=1)
    return {
        "mean": round(float(deltas.mean()), 3),
        "ci": [round(float(np.percentile(means, 2.5)), 3), round(float(np.percentile(means, 97.5)), 3)],
        "seeds": int(deltas.size),
    }


def aggregate(episodes: list[dict]) -> dict:
    """Per-policy numbers: every metric kept apart, none folded into reward."""
    counts = {"win": 0, "death": 0, "truncated": 0}
    for episode in episodes:
        counts[episode["outcome"]] += 1
    steps = [episode["steps"] for episode in episodes]
    return {
        "episodes": episodes,
        "mean_reward": round(_average(episodes, "reward"), 6),
        "mean_steps": round(_average(episodes, "steps"), 3),
        "mean_territory": round(_average(episodes, "territory"), 1),
        "mean_territory_share": round(_average(episodes, "territory_share"), 4),
        "mean_decision_us": round(_average(episodes, "decision_us"), 2),
        "mean_eliminated": round(_average(episodes, "eliminated"), 2),
        "win_rate": counts["win"] / len(episodes),
        "death_rate": counts["death"] / len(episodes),
        "truncation_rate": counts["truncated"] / len(episodes),
        "win_rate_ci": wilson_interval(counts["win"], len(episodes)),
        "mean_steps_ci": bootstrap_mean_interval(steps),
    }


def run_evaluation(
    model=None,
    seeds: tuple[int, ...] | list[int] = DEFAULT_EVAL_SEEDS,
    cycles: int = 2,
    random_seed: int = 1234,
    opponents: str | None = DEFAULT_OPPONENTS,
    policies: dict[str, Callable[[dict, np.ndarray | None], int]] | None = None,
    heldout_configs: tuple[dict, ...] | None = None,
    opponent_slots: int = 0,
) -> dict:
    """Evaluates the baseline policies, the model and any extra ``policies``.

    ``policies`` takes ``{name: act}`` so a caller can add the hybrid or a
    supervised component without this module importing it.
    """
    results: dict = {
        "seeds": list(seeds),
        "cycles": cycles,
        "opponents": opponents,
        "policies": {},
        "heldout": {},
    }
    acts: dict[str, Callable[[dict, np.ndarray | None], int]] = {
        "random": _uniform_random(np.random.default_rng(random_seed)),
        "planner": _planner(),
    }
    if model is not None:
        acts["learned"] = _learned(model)
    if policies:
        acts.update(policies)

    for name, act in acts.items():
        episodes = [
            _run_episode(cycles, seed, act, opponents=opponents, opponent_slots=opponent_slots)
            for seed in seeds
        ]
        results["policies"][name] = aggregate(episodes)

    for config in heldout_configs if heldout_configs is not None else HELDOUT_CONFIGS:
        key = f"cycles{config['cycles']}-{config['opponents']}"
        block: dict = {}
        for name, act in acts.items():
            episodes = [
                _run_episode(
                    config["cycles"],
                    seed,
                    act,
                    opponents=config["opponents"],
                    opponent_slots=opponent_slots,
                )
                for seed in HELDOUT_EXTRA_SEEDS
            ]
            block[name] = aggregate(episodes)
        results["heldout"][key] = block
    return results


#: Cycle counts used for head-to-head duels against planner-driven opponents.
DUEL_COUNTS: tuple[int, ...] = (2, 3, 4)


def run_duels(
    model=None,
    seeds: tuple[int, ...] | list[int] = DEFAULT_EVAL_SEEDS,
    policies: dict[str, Callable[[dict, np.ndarray | None], int]] | None = None,
    counts: tuple[int, ...] = DUEL_COUNTS,
    opponent_slots: int = 0,
) -> dict:
    """Head-to-head matches: every opponent seat is driven by the Rust planner.

    This is the only measurement where the planner can actually be beaten in
    play — in a shared-episode comparison the two policies never meet, so a win
    rate of zero for both says nothing about which is better. Here the win rate
    is "the policy survived while every planner cycle died".
    """
    return {
        f"cycles{count}": run_evaluation(
            model=model,
            seeds=seeds,
            cycles=count,
            opponents="planner",
            policies=policies,
            heldout_configs=(),
            opponent_slots=opponent_slots,
        )
        for count in counts
    }


def summarise(results: dict) -> str:
    def row(name: str, stats: dict) -> str:
        low, high = stats.get("win_rate_ci", [float("nan"), float("nan")])
        steps_low, steps_high = stats.get("mean_steps_ci", [float("nan"), float("nan")])
        return (
            f"{name:>8}: win {stats['win_rate']:4.0%} [{low:4.0%}-{high:4.0%}]  "
            f"surv {stats['mean_steps']:7.1f} [{steps_low:6.1f}-{steps_high:6.1f}] steps  "
            f"terr {stats['mean_territory']:6.0f} ({stats['mean_territory_share']:4.1%})  "
            f"reward {stats['mean_reward']:+7.2f}  killed {stats['mean_eliminated']:.1f}  "
            f"death {stats['death_rate']:4.0%}  trunc {stats['truncation_rate']:4.0%}  "
            f"latency {stats['mean_decision_us']:6.1f}us"
        )

    lines = [f"cycles={results['cycles']} opponents={results['opponents']}"]
    for name, stats in results["policies"].items():
        lines.append(row(name, stats))
    for key, block in results.get("heldout", {}).items():
        lines.append(f"held-out {key} (seeds {list(HELDOUT_EXTRA_SEEDS)})")
        for name, stats in block.items():
            lines.append("  " + row(name, stats))
    return "\n".join(lines)


def main() -> int:
    import argparse

    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--model", type=Path, default=None, help="trained PPO .zip to evaluate")
    parser.add_argument("--cycles", type=int, default=2)
    parser.add_argument("--seeds", type=int, nargs="*", default=list(DEFAULT_EVAL_SEEDS))
    parser.add_argument("--opponents", default=DEFAULT_OPPONENTS, help="opponent style, or 'passive'")
    parser.add_argument("--opponent-slots", type=int, default=0,
                        help="encode observations with this many opponent feature slots "
                             "(must match the trained model's --opponent-slots)")
    parser.add_argument("--no-heldout", action="store_true", help="skip the unseen configurations")
    parser.add_argument("--duel", action="store_true",
                        help="head-to-head against planner-driven opponents instead of a "
                             "shared-episode comparison")
    parser.add_argument("--out", type=Path, default=None, help="write the JSON report here")
    parser.add_argument("--arbitrate", type=Path, default=None,
                        help="risk-scorer .pt to arbitrate the learned policy and the planner "
                             "with; adds an 'arbitrator' policy to the report")
    args = parser.parse_args()

    model = None
    if args.model is not None:
        from stable_baselines3 import PPO

        model = PPO.load(args.model)
    policies = None
    pin = []
    if args.arbitrate is not None and model is not None:
        from hybrid_policy import ArbitratingHybrid, RiskScorer

        arbitrator = ArbitratingHybrid(_learned(model), RiskScorer.load(args.arbitrate))
        policies = {"arbitrator": arbitrator.act}
        pin.append(arbitrator)
    opponents = None if args.opponents in ("passive", "none", "straight") else args.opponents
    if args.duel:
        from evaluate_policies import run_duels

        results = run_duels(
            model=model, seeds=tuple(args.seeds), opponent_slots=args.opponent_slots
        )
    else:
        results = run_evaluation(
            model=model,
            seeds=tuple(args.seeds),
            cycles=args.cycles,
            opponents=opponents,
            heldout_configs=() if args.no_heldout else None,
            opponent_slots=args.opponent_slots,
            policies=policies,
        )
        for arbitrator in pin:
            results.setdefault("arbitration", {}).update(
                {"replacements": arbitrator.replacements, "decisions": arbitrator.decisions}
            )
            arbitrator.replacements = 0
            arbitrator.decisions = 0
    report = json.dumps(results, indent=2)
    if args.out is not None:
        args.out.write_text(report)
        print(f"wrote {args.out}")
    if args.duel:
        for key in sorted(results):
            print(summarise(results[key]))
    else:
        print(summarise(results))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
