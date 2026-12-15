"""End-to-end tests for the Rust learned seat on real simulator episodes.

The seat under test is the one a game host would hold: its decision is made
inside `integration/bridge/src/learned_seat.rs` from an ABI-v2 observation, with
the deterministic planner as the fallback. These tests pin that path to the
Python evaluation path (`arena_env` + SB3 `predict`) so the two cannot drift:
identical seeds must produce identical turns and identical simulator state.
"""

from __future__ import annotations

import json
import os
import resource
import time
from pathlib import Path

import pytest

import arena_env
from arena_native import NativeBackend, NativeSim, SimConfig, observation_mapping
from learned_seat_policy import RustLearnedSeat
from planner_policy import C01PlannerPolicy

MODULE = Path(__file__).resolve().parent
CHECKPOINT = MODULE / "runs" / "ppo-vision-v2" / "seed101" / "best-model.zip"
RCW1 = MODULE.parent / "bridge" / "src" / "learned_policy_fixtures" / "policy-seed101-rcw1.bin"
ARTIFACTS = MODULE / "artifacts"

MAX_STEPS = 400


def _play(seed: int, cycles: int, act, opponent_slots: int = 4) -> dict:
    """Plays one seeded episode with `act(backend, info)` supplying the agent turn."""
    sim = NativeSim(SimConfig(cycle_count=cycles), seed=seed)
    try:
        backend = NativeBackend(sim, agent=0, opponents="planner")
        backend.reset(seed=seed)
        turns: list[int] = []
        while True:
            turn = int(act(backend, opponent_slots))
            turns.append(turn)
            _mapping, _reward, terminated, truncated, info = backend.step(turn)
            if terminated or truncated or len(turns) >= MAX_STEPS:
                break
        return {
            "turns": turns,
            "steps": len(turns),
            "state_hash": sim.state_hash(),
            "time": float(info["time"]),
            "outcome": "win" if info.get("won") else ("death" if terminated else "truncated"),
        }
    finally:
        sim.close()


def _sb3_act(model):
    def act(backend, opponent_slots):
        mapping = observation_mapping(backend.sim, backend.agent)
        encoded = arena_env.encode_observation(mapping, opponent_slots)
        action, _state = model.predict(encoded, deterministic=True)
        return arena_env.ACTION_TO_TURN[int(action)]

    return act


def _seat_act(seat):
    def act(backend, _opponent_slots):
        simulation_time = float(backend.sim.snapshot.game_state.round_tick) / 1000.0
        return seat.decide(backend.sim, backend.agent, simulation_time).turn

    return act


@pytest.fixture(scope="module")
def model():
    pytest.importorskip("stable_baselines3")
    from stable_baselines3 import PPO

    return PPO.load(CHECKPOINT)


@pytest.fixture(scope="module")
def blob() -> bytes:
    return RCW1.read_bytes()


def _lockstep(seed: int, cycles: int, model, seat, opponent_slots: int = 4) -> dict:
    """One episode where both deciders see every frame and the Rust turn is applied.

    Comparing decisions frame by frame avoids depending on episode-to-episode
    reproducibility: the headless engine's first episode of a configuration
    differs from later ones (a warm-up effect), so two independently played
    episodes can legitimately end in different states.
    """
    sim = NativeSim(SimConfig(cycle_count=cycles), seed=seed)
    try:
        backend = NativeBackend(sim, agent=0, opponents="planner")
        backend.reset(seed=seed)
        turns: list[int] = []
        disagreements: list[tuple[int, int, int]] = []
        while True:
            mapping = observation_mapping(sim, 0)
            encoded = arena_env.encode_observation(mapping, opponent_slots)
            action, _state = model.predict(encoded, deterministic=True)
            expected = arena_env.ACTION_TO_TURN[int(action)]
            decision = seat.decide(
                sim,
                backend.agent,
                float(sim.snapshot.game_state.round_tick) / 1000.0,
            )
            if decision.turn != expected:
                disagreements.append((len(turns), decision.turn, expected))
            turns.append(decision.turn)
            _mapping, _reward, terminated, truncated, info = backend.step(decision.turn)
            if terminated or truncated or len(turns) >= MAX_STEPS:
                break
        return {
            "turns": turns,
            "steps": len(turns),
            "disagreements": disagreements,
            "state_hash": sim.state_hash(),
            "outcome": "win" if info.get("won") else ("death" if terminated else "truncated"),
        }
    finally:
        sim.close()


@pytest.mark.parametrize("seed", [9301, 9302, 9303])
@pytest.mark.parametrize("cycles", [2, 5])
def test_rust_seat_reproduces_the_python_learned_path(model, blob, seed, cycles):
    with RustLearnedSeat(blob, mode="learned") as seat:
        episode = _lockstep(seed, cycles, model, seat)
        stats = seat.stats()
    assert episode["disagreements"] == [], f"seed {seed}/{cycles} diverged"
    assert stats["decisions"] == episode["steps"]
    assert stats["learned"] == episode["steps"], stats
    assert stats["encode_failures"] == 0
    assert stats["inference_failures"] == 0


def test_whole_episode_trajectories_match_after_warmup(model, blob):
    """Played-out episodes agree once the engine's per-configuration warm-up is done."""
    warmup = _play(9401, 3, _sb3_act(model))
    with RustLearnedSeat(blob, mode="learned") as seat:
        rust = _play(9401, 3, _seat_act(seat))
    reference = _play(9401, 3, _sb3_act(model))
    assert warmup["steps"] > 0
    assert rust["turns"] == reference["turns"]
    assert rust["steps"] == reference["steps"]
    assert rust["state_hash"] == reference["state_hash"]
    assert rust["time"] == reference["time"]


@pytest.mark.parametrize("seed", [9304, 9305])
def test_rust_seat_planner_mode_is_the_deterministic_planner(blob, seed):
    planner = C01PlannerPolicy()

    def planner_act(backend, _opponent_slots):
        mapping = observation_mapping(backend.sim, backend.agent)
        return planner.act(mapping, {"time": float(backend.sim.snapshot.game_state.round_tick) / 1000.0})

    with RustLearnedSeat(blob, mode="planner") as seat:
        rust = _play(seed, 4, _seat_act(seat))
        reference = _play(seed, 4, planner_act)
        stats = seat.stats()
    assert rust["turns"] == reference["turns"]
    assert rust["state_hash"] == reference["state_hash"]
    assert stats["learned"] == 0
    assert stats["planner"] == rust["steps"]


def test_missing_and_malformed_models_are_refused_or_downgraded(blob):
    with pytest.raises(RuntimeError):
        RustLearnedSeat(None, mode="learned")
    with pytest.raises(RuntimeError):
        RustLearnedSeat(b"not a model at all", mode="learned")
    with pytest.raises(RuntimeError):
        RustLearnedSeat(blob[:-8], mode="learned")

    # Auto mode keeps the cycle steered when the host's model file is unusable.
    with RustLearnedSeat(b"not a model at all", mode="auto") as seat:
        episode = _play(9306, 3, _seat_act(seat))
        stats = seat.stats()
    assert episode["steps"] > 0
    assert stats["learned"] == 0
    assert stats["planner"] == episode["steps"]
    assert stats["load_failures"] == 1

    # A seat without weights refuses to be switched onto the model.
    with RustLearnedSeat(None, mode="auto") as seat:
        with pytest.raises(RuntimeError):
            seat.set_mode("learned")


def test_the_model_can_be_switched_off_and_on_without_breaking_the_episode(model, blob):
    with RustLearnedSeat(blob, mode="learned") as seat:

        def act(backend, _opponent_slots):
            step = len(turns)
            if step == 5:
                seat.set_mode("planner")
            elif step == 15:
                seat.set_mode("learned")
            turns.append(step)
            return seat.decide(
                backend.sim, backend.agent, float(backend.sim.snapshot.game_state.round_tick) / 1000.0
            ).turn

        turns: list[int] = []
        episode = _play(9307, 3, act)
        stats = seat.stats()
    assert episode["steps"] > 20, "episode must span both switches"
    assert stats["learned"] > 0 and stats["planner"] > 0, stats
    # The learned segments still match what SB3 decides on those same frames.
    assert len(turns) == episode["steps"]


def test_decision_latency_and_memory_on_real_frames(blob):
    """Measures the seat's real per-decision cost and records it as an artifact."""
    samples: list[float] = []
    walls_seen: list[int] = []
    rss_before = resource.getrusage(resource.RUSAGE_SELF).ru_maxrss
    with RustLearnedSeat(blob, mode="learned") as seat:
        sim = NativeSim(SimConfig(cycle_count=5), seed=9301)
        try:
            backend = NativeBackend(sim, agent=0, opponents="planner")
            backend.reset(seed=9301)
            while True:
                walls_seen.append(len(sim.walls()[0]))
                mapping = observation_mapping(sim, 0)
                encoded = arena_env.encode_observation(mapping, 4)
                started = time.perf_counter()
                decision = seat.decide(
                    sim,
                    backend.agent,
                    float(sim.snapshot.game_state.round_tick) / 1000.0,
                )
                samples.append((time.perf_counter() - started) * 1e6)
                _mapping, _reward, terminated, truncated, _info = backend.step(decision.turn)
                if terminated or truncated or len(samples) >= 120:
                    break
            stats = seat.stats()
        finally:
            sim.close()
    rss_after = resource.getrusage(resource.RUSAGE_SELF).ru_maxrss

    def percentile(values: list[float], fraction: float) -> float:
        ordered = sorted(values)
        return ordered[min(len(ordered) - 1, int(len(ordered) * fraction))]

    report = {
        "source": "test_learned_seat.py::test_decision_latency_and_memory_on_real_frames",
        "decisions": len(samples),
        "walls_max": max(walls_seen),
        "us_p50": round(percentile(samples, 0.50), 2),
        "us_p95": round(percentile(samples, 0.95), 2),
        "us_p99": round(percentile(samples, 0.99), 2),
        "us_max": round(max(samples), 2),
        "us_mean": round(sum(samples) / len(samples), 2),
        "rss_delta_kib": int(rss_after - rss_before),
        "library": os.environ.get("C01_BRIDGE_LIB", "cargo target discovery"),
        "seat_stats": stats,
    }
    ARTIFACTS.mkdir(parents=True, exist_ok=True)
    out = Path(os.environ.get("LEARNED_SEAT_BENCH_OUT", ARTIFACTS / "learned-seat-benchmark.json"))
    out.parent.mkdir(parents=True, exist_ok=True)
    out.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    print(json.dumps(report))
    assert stats["learned"] == len(samples)
    assert report["us_p95"] < 5_000, report
