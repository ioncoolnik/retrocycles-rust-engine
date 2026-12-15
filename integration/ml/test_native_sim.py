"""Integration tests for the native deterministic step API.

These tests run against ``libc01sim.so``: a real engine, real physics, real
cycle deaths. They fail (they do not skip) when the library is missing, except
where a test explicitly asserts the build is absent from a source checkout.
"""

from __future__ import annotations

import json
import os
import subprocess
import sys

import numpy as np
import pytest

import arena_env
from arena_native import (
    FLAG_ALIVE,
    NativeBackend,
    NativeSim,
    NativeSimError,
    SimConfig,
    observation_mapping,
)


def _sim(cycles: int = 2, **kwargs) -> NativeSim:
    return NativeSim(SimConfig(cycle_count=cycles, **kwargs), seed=1)


def _actions(cycles: int, value: int = 0) -> list[int]:
    return [value] * cycles


def _positions(sim: NativeSim) -> np.ndarray:
    snap = sim.snapshot
    return np.array([[snap.cycles[i].x, snap.cycles[i].y] for i in range(snap.cycle_count)])


def _hash_series(sim: NativeSim, steps: int, actions=None) -> list[int]:
    series = []
    for step in range(steps):
        action = 0 if actions is None else actions(step)
        sim.step(_actions(sim.config.cycle_count, action))
        series.append(sim.state_hash())
    return series


_EPISODE_SCRIPT = """
import json
import arena_env
from arena_native import NativeSim, SimConfig

sim = NativeSim(SimConfig(cycle_count=%(cycles)d), seed=%(seed)d)
series = []
with sim:
    for step in range(%(steps)d):
        action = arena_env.TURN_LEFT if step %% 3 == 0 else 0
        sim.step([action] * sim.config.cycle_count)
        series.append(sim.state_hash())
    time = sim.snapshot.time
print("EPISODE " + json.dumps({"hashes": series, "time": time}))
"""


def _hash_series_in_a_fresh_process(steps: int, cycles: int, seed: int) -> dict:
    """Runs one whole episode in its own process and returns its hash series."""
    script = _EPISODE_SCRIPT % {"steps": steps, "cycles": cycles, "seed": seed}
    completed = subprocess.run(
        [sys.executable, "-c", script],
        cwd=os.path.dirname(os.path.abspath(__file__)),
        capture_output=True,
        text=True,
        check=True,
    )
    report = [line for line in completed.stdout.splitlines() if line.startswith("EPISODE ")]
    assert report, completed.stdout + completed.stderr
    return json.loads(report[-1][len("EPISODE "):])


# --- lifecycle and creation ------------------------------------------------


def test_create_spawns_the_configured_cycles_alive_and_distinct():
    with _sim(cycles=4) as sim:
        snap = sim.snapshot
        assert snap.abi_version == 1
        assert snap.observation_abi_version == 2
        assert snap.cycle_count == 4
        assert snap.alive_count == 4
        assert snap.round_over == 0
        positions = _positions(sim)
        assert np.isfinite(positions).all()
        distances = [
            np.linalg.norm(positions[i] - positions[j])
            for i in range(4)
            for j in range(i + 1, 4)
        ]
        assert min(distances) > 1.0, "cycles must not spawn on top of each other"
        for index in range(4):
            assert snap.cycles[index].player_id != 0
            assert snap.cycles[index].alive == 1


def test_repeated_reset_restores_a_fresh_episode():
    with _sim(cycles=2) as sim:
        first = _hash_series(sim, steps=5)
        sim.reset(seed=1)
        second = _hash_series(sim, steps=5)
        assert first == second, "reset must rewind time and state exactly"


def test_reset_rejects_use_after_close():
    sim = _sim(cycles=2)
    sim.close()
    with pytest.raises(NativeSimError):
        sim.reset(seed=1)


def test_close_is_idempotent():
    sim = _sim(cycles=2)
    sim.close()
    sim.close()


def test_a_second_simulator_takes_over_the_process_world():
    """The ABI keeps one engine world per process; a newer simulator owns it."""
    first = _sim(cycles=2)
    second = _sim(cycles=2)
    try:
        with pytest.raises(NativeSimError, match="taken over"):
            first.step(_actions(2))
        second.step(_actions(2))
        assert second.snapshot.frame == 1
    finally:
        second.close()
        first.close()


def test_invalid_configuration_is_rejected():
    with pytest.raises(ValueError):
        SimConfig(cycle_count=0)
    with pytest.raises(ValueError):
        SimConfig(cycle_count=9)
    with pytest.raises(ValueError):
        SimConfig(timestep=0.0)


# --- motion and time -------------------------------------------------------


def test_stepping_advances_time_and_moves_cycles():
    with _sim(cycles=2, timestep=0.05, action_repeat=2) as sim:
        before = _positions(sim)
        time_before = sim.snapshot.time
        for _ in range(10):
            sim.step(_actions(2))
        after = _positions(sim)
        snap = sim.snapshot
        assert snap.frame == 10
        assert snap.time == pytest.approx(time_before + 10 * 0.05 * 2, rel=1e-4)
        assert np.abs(after - before).max() > 0.0, "cycles must actually move"


def test_observations_change_between_steps():
    with _sim(cycles=2) as sim:
        first = observation_mapping(sim, agent=0)
        for _ in range(5):
            sim.step(_actions(2))
        later = observation_mapping(sim, agent=0)
        a = arena_env.encode_observation(first)
        b = arena_env.encode_observation(later)
        assert a.shape == (arena_env.OBSERVATION_DIM,)
        assert np.isfinite(b).all()
        assert not np.array_equal(a, b), "the observation must describe the new frame"


def test_walls_accumulate_as_cycles_drive():
    with _sim(cycles=2) as sim:
        start = sim.snapshot.wall_total
        for _ in range(40):
            sim.step(_actions(2))
        later = sim.snapshot.wall_total
        assert later > start, "driving cycles must extend trails on the grid"


# --- actions ---------------------------------------------------------------


def test_actions_change_gameplay():
    """Same seed, same steps: a left turn must produce a different trajectory."""
    # One engine world per process: the two runs are sequential, not parallel.
    with _sim(cycles=1) as straight_sim:
        for _ in range(6):
            straight_sim.step(_actions(1, arena_env.TURN_STRAIGHT))
        straight = _positions(straight_sim)[0]
        straight_hash = straight_sim.state_hash()
    with _sim(cycles=1) as turning_sim:
        for _ in range(6):
            turning_sim.step(_actions(1, arena_env.TURN_LEFT))
        turning = _positions(turning_sim)[0]
        turning_hash = turning_sim.state_hash()
    assert np.linalg.norm(straight - turning) > 0.5
    assert straight_hash != turning_hash


def test_turn_legality_is_reported_and_respected():
    with _sim(cycles=2) as sim:
        snap = sim.snapshot
        # A fresh cycle can always turn either way.
        assert snap.cycles[0].can_turn_left == 1
        assert snap.cycles[0].can_turn_right == 1
        sim.step(_actions(2, arena_env.TURN_LEFT))
        after = sim.snapshot
        assert after.cycles[0].last_turn == arena_env.TURN_LEFT
        assert after.cycles[1].last_turn == arena_env.TURN_LEFT


def test_turning_into_a_dead_end_kills_the_cycle():
    """A cycle that turns immediately dies on its own trail."""
    with _sim(cycles=1, timestep=0.05, action_repeat=10) as sim:
        died = False
        for _ in range(40):
            sim.step(_actions(1, arena_env.TURN_LEFT))
            if sim.snapshot.alive_count == 0:
                died = True
                break
        assert died, "turning hard into the trail must end the cycle"
        assert sim.snapshot.round_over == 1


# --- determinism -----------------------------------------------------------


def test_same_seed_and_actions_reproduce_exactly():
    """The same seed and actions replay identically in two independent runs.

    The ABI holds one engine world per process (the team registry and the rim
    wall list are engine globals), so the two runs happen in separate processes.
    """
    first = _hash_series_in_a_fresh_process(steps=12, cycles=2, seed=1)
    second = _hash_series_in_a_fresh_process(steps=12, cycles=2, seed=1)
    assert first["hashes"] == second["hashes"]
    assert first["time"] == pytest.approx(second["time"])


def test_seeds_reproduce_their_episode():
    """A seed pins its episode: the same seed twice gives the same hash series.

    The world has no stochastic element beyond the seat order today, so two
    different seeds may legitimately coincide; what must hold is that each seed
    reproduces itself exactly.
    """
    with _sim(cycles=2) as sim:
        sim.reset(seed=11)
        first = _hash_series(sim, steps=8)
        sim.reset(seed=11)
        again = _hash_series(sim, steps=8)
    assert first == again


def test_reset_with_a_new_seed_starts_a_new_episode():
    with _sim(cycles=2) as sim:
        sim.reset(seed=3)
        one = _hash_series(sim, steps=6)
        sim.reset(seed=3)
        two = _hash_series(sim, steps=6)
        sim.reset(seed=4)
        three = _hash_series(sim, steps=6)
        assert one == two
        assert one != three


# --- environment integration ----------------------------------------------


def test_env_runs_a_native_episode():
    sim = _sim(cycles=2)
    backend = NativeBackend(sim, agent=0)
    env = arena_env.ArenaCyclesEnv(backend)
    try:
        observation, info = env.reset(seed=7)
        assert observation.shape == (arena_env.OBSERVATION_DIM,)
        assert observation.dtype == np.float32
        assert np.isfinite(observation).all()
        assert (np.abs(observation) <= 1.0).all()
        assert info["cycle_count"] == 2

        seen_hashes = set()
        terminated = False
        steps = 0
        while steps < 200 and not terminated:
            action = steps % 3  # straight, left, right
            observation, reward, terminated, truncated, info = env.step(action)
            assert observation.shape == (arena_env.OBSERVATION_DIM,)
            assert np.isfinite(reward)
            seen_hashes.add(info["state_hash"])
            steps += 1
        assert steps > 1
        assert len(seen_hashes) > 1, "the env must expose genuinely changing state"
    finally:
        env.close()


def test_env_terminates_when_the_agent_dies():
    sim = _sim(cycles=1, timestep=0.05, action_repeat=10)
    backend = NativeBackend(sim, agent=0)
    env = arena_env.ArenaCyclesEnv(backend)
    try:
        env.reset(seed=5)
        terminated = False
        for _ in range(40):
            _, reward, terminated, truncated, _ = env.step(1)  # always left
            if terminated:
                assert reward <= NativeBackend.DEATH_PENALTY + NativeBackend.SURVIVAL_REWARD
                break
        assert terminated
    finally:
        env.close()


def test_env_rejects_invalid_actions():
    sim = _sim(cycles=2)
    env = arena_env.ArenaCyclesEnv(NativeBackend(sim, agent=0))
    try:
        env.reset(seed=1)
        with pytest.raises(ValueError):
            env.step(3)
    finally:
        env.close()
