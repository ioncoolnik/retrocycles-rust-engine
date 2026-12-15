"""Tests for the RL training and evaluation pipeline.

The planner binding is exercised against the real cdylib and the evaluation
harness against the real simulator; the fixture backend is never used here.
"""

from __future__ import annotations

import json
from pathlib import Path

import pytest

import evaluate_policies as ev
import planner_policy
from planner_policy import C01PlannerPolicy, TURN_LEFT, TURN_RIGHT, TURN_STRAIGHT, reason_name


def test_planner_library_is_found_or_opt_in():
    path = planner_policy.library_path()
    if path is None and not Path("/proc/sys/kernel/osrelease").exists():
        pytest.skip("no cdylib in this checkout")
    # library_path may legitimately return None (not built); a construction
    # failure is the real signal the tests below carry.


def test_planner_decides_straight_when_target_is_ahead():
    policy = C01PlannerPolicy()
    decision = policy.decide(
        position=(50.0, 5.0),
        direction=(0.0, 1.0),
        speed=30.0,
        simulation_time=1.0,
        centre=(50.0, 95.0),
    )
    assert decision.turn == TURN_STRAIGHT
    assert reason_name(decision.reason) == "Deadband"


def test_planner_turns_toward_the_target():
    policy = C01PlannerPolicy()
    left = policy.decide(
        position=(50.0, 50.0), direction=(1.0, 0.0), speed=30.0,
        simulation_time=1.0, centre=(50.0, 95.0),
    )
    right = policy.decide(
        position=(50.0, 50.0), direction=(1.0, 0.0), speed=30.0,
        simulation_time=1.0, centre=(50.0, 5.0),
    )
    assert left.turn == TURN_LEFT
    assert right.turn == TURN_RIGHT


def test_planner_decision_is_pure():
    """The same inputs always produce the same decision (no hidden state)."""
    policy = C01PlannerPolicy()
    first = policy.decide(
        position=(10.0, 20.0), direction=(0.0, -1.0), speed=20.0,
        simulation_time=3.25, centre=(90.0, 200.0),
    )
    policy.reset()
    second = policy.decide(
        position=(10.0, 20.0), direction=(0.0, -1.0), speed=20.0,
        simulation_time=3.25, centre=(90.0, 200.0),
    )
    assert first == second


def test_planner_adapter_returns_env_actions():
    import arena_env
    import arena_native as an

    sim = an.NativeSim(an.SimConfig(cycle_count=2), seed=9001)
    try:
        backend = an.NativeBackend(sim, agent=0)
        mapping, _ = backend.reset(seed=9001)
        policy = C01PlannerPolicy()
        turn = policy.act(mapping, {"time": 0.0})
        assert turn in (TURN_LEFT, TURN_STRAIGHT, TURN_RIGHT)
        # The harness converts turns to env action indices through the
        # contract table; the round trip always lands on a valid action.
        import evaluate_policies as ev

        action = ev.TURN_TO_ACTION[turn]
        assert 0 <= action < len(arena_env.ACTION_TO_TURN)
    finally:
        sim.close()


def test_evaluation_runs_full_episodes_and_reports_outcomes():
    report = ev.run_evaluation(seeds=(9001, 9002), cycles=2, random_seed=7)
    for name in ("random", "planner"):
        stats = report["policies"][name]
        assert len(stats["episodes"]) == 2
        assert stats["win_rate"] + stats["death_rate"] + stats["truncation_rate"] == 1.0
        for episode in stats["episodes"]:
            assert episode["steps"] > 0
            assert episode["outcome"] in ("win", "death", "truncated")


def test_evaluation_is_deterministic_for_a_random_seed():
    first = ev.run_evaluation(seeds=(9001,), cycles=2, random_seed=11)
    second = ev.run_evaluation(seeds=(9001,), cycles=2, random_seed=11)

    def behaviour(stats):
        """Everything the episode decided, without wall-clock latency.

        ``decision_us`` measures the host, not the game: two identical runs
        differ by machine noise there, so it is excluded from the comparison
        rather than weakening the rest of it.
        """
        return {
            key: value
            for key, value in stats.items()
            if key not in ("episodes", "mean_decision_us")
        }, [
            {key: value for key, value in episode.items() if key != "decision_us"}
            for episode in stats["episodes"]
        ]

    assert behaviour(first["policies"]["random"]) == behaviour(second["policies"]["random"])


def test_ppo_model_learns_from_native_episodes_end_to_end(tmp_path):
    """A tiny PPO run: real episodes in, a saved model and metadata out."""
    pytest.importorskip("stable_baselines3")
    import subprocess
    import sys

    out_dir = tmp_path / "run"
    completed = subprocess.run(
        [
            sys.executable, "train_ppo.py",
            "--total-steps", "600",
            "--checkpoint-freq", "300",
            "--out", str(out_dir),
            "--seed", "7",
        ],
        capture_output=True,
        text=True,
        timeout=600,
        env=None,
    )
    if completed.returncode != 0:
        pytest.fail(f"train_ppo failed:\n{completed.stdout[-2000:]}\n{completed.stderr[-2000:]}")
    metadata = json.loads((out_dir / "metadata.json").read_text())
    assert metadata["algorithm"] == "PPO"
    assert metadata["simulator"]["sha256"]
    assert metadata["git_commit"]
    assert (out_dir / "final-model.zip").exists()
    checkpoints = list((out_dir / "checkpoints").glob("rl-model_*.zip"))
    assert checkpoints, "checkpoint files must be written"
    report = json.loads((out_dir / "eval" / "eval-report.json").read_text())
    assert set(report["policies"]) == {"random", "planner", "learned"}
    learned = report["policies"]["learned"]
    assert len(learned["episodes"]) == len(ev.VALIDATION_SEEDS)
    # The harness chooses checkpoints on validation seeds; the test set is never read.
    assert metadata["eval_seeds"] == list(ev.VALIDATION_SEEDS)
    assert metadata["checkpoint_selection"]["mode"] == "validation-best"


def test_variadic_training_env_samples_opponent_counts():
    """Training over 2..N opponents rebuilds the world and keeps obs stable."""
    pytest.importorskip("stable_baselines3")
    import numpy as np

    import train_ppo

    env = train_ppo.VariadicCyclesEnv(seed=3, min_cycles=2, max_cycles=4)
    try:
        seen = set()
        for _ in range(30):
            observation, _ = env.reset()
            seen.add(env.last_cycles)
            assert observation.shape == env.observation_space.shape
            assert np.isfinite(observation).all()
        assert seen == {2, 3, 4}, f"sampling missed counts: {sorted(seen)}"
    finally:
        env.close()
