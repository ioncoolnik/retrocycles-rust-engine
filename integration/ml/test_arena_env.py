"""Tests for the RL environment contract. No training, no simulator claims."""

from __future__ import annotations

import re
from pathlib import Path

import numpy as np
import pytest

import arena_env
from fixtures import FixtureBackend

BRIDGE_SRC = Path(__file__).resolve().parent.parent / "bridge" / "src"


def _rust_constants() -> dict[str, float]:
    text = (BRIDGE_SRC / "c01_steering.rs").read_text(encoding="utf-8")
    found = {}
    for name in ("TURN_LEFT", "TURN_STRAIGHT", "TURN_RIGHT", "DECISION_PERIOD_S"):
        match = re.search(rf"pub const {name}: \w+ = (-?[0-9.eE+-]+);", text)
        assert match, f"{name} missing from c01_steering.rs"
        found[name] = float(match.group(1))
    return found


def test_action_mapping_matches_rust_steering_constants():
    rust = _rust_constants()
    assert arena_env.TURN_LEFT == rust["TURN_LEFT"]
    assert arena_env.TURN_STRAIGHT == rust["TURN_STRAIGHT"]
    assert arena_env.TURN_RIGHT == rust["TURN_RIGHT"]
    assert arena_env.DECISION_PERIOD_S == rust["DECISION_PERIOD_S"]
    assert arena_env.ACTION_TO_TURN == (0, -1, 1)


def test_env_refuses_to_build_without_a_backend():
    with pytest.raises(ValueError, match="requires a simulator backend"):
        arena_env.ArenaCyclesEnv(None)


def test_encode_observation_shape_bounds_and_determinism():
    backend = FixtureBackend()
    observation, _ = backend.reset(seed=0)
    vector = arena_env.encode_observation(observation)
    assert vector.shape == (arena_env.OBSERVATION_DIM,)
    assert vector.dtype == np.float32
    assert np.all(np.isfinite(vector))
    assert vector.min() >= -1.0 and vector.max() <= 1.0
    assert np.array_equal(vector, arena_env.encode_observation(observation))


def test_encoder_orders_segments_by_distance_and_pads():
    backend = FixtureBackend()
    observation, _ = backend.reset(seed=0)
    vector = arena_env.encode_observation(observation)
    distances = vector[17::5]
    present = distances[distances > 0]
    assert present.size == 4  # four rim segments, rest zero-padded
    assert np.all(np.diff(present) >= 0)


def test_encoder_rejects_bad_abi_and_degenerate_heading():
    backend = FixtureBackend()
    observation, _ = backend.reset(seed=0)
    bad_abi = dict(observation, abi_version=1)
    with pytest.raises(ValueError, match="ABI version"):
        arena_env.encode_observation(bad_abi)
    degenerate = dict(observation)
    degenerate["players"] = [dict(observation["players"][0], direction={"x": 0.0, "y": 0.0})]
    with pytest.raises(ValueError, match="degenerate"):
        arena_env.encode_observation(degenerate)


def test_env_contract_with_fixture_backend():
    env = arena_env.ArenaCyclesEnv(FixtureBackend(), arena_env.EnvConfig(max_decision_steps=5))
    assert env.action_space.n == 3
    assert env.observation_space.shape == (arena_env.OBSERVATION_DIM,)
    first, info = env.reset(seed=3)
    assert info["source"] == "test_fixture"
    assert env.observation_space.contains(first)
    replay, _ = env.reset(seed=3)
    assert np.array_equal(first, replay), "reset(seed) must be deterministic"
    terminated = truncated = False
    steps = 0
    while not (terminated or truncated):
        observation, reward, terminated, truncated, info = env.step(0)
        assert np.isfinite(reward)
        assert env.observation_space.contains(observation)
        steps += 1
        assert steps <= 5
    assert truncated and steps == 5
    with pytest.raises(ValueError, match="invalid action"):
        env.step(3)
    env.close()


def test_encode_observation_opponent_slots():
    fixture = FixtureBackend()
    mapping, _info = fixture.reset(seed=11)
    base = arena_env.encode_observation(mapping)
    with_slots = arena_env.encode_observation(mapping, 4)
    assert with_slots.shape == (
        arena_env.OBSERVATION_DIM + 4 * arena_env.OPPONENT_FEATURES,
    )
    assert np.array_equal(base, with_slots[: arena_env.OBSERVATION_DIM]), (
        "the 97-value ABI core must not change when slots are appended"
    )
    assert np.isfinite(with_slots).all()

    # Distances ordered nearest first within the slot block.
    distances = with_slots[arena_env.OBSERVATION_DIM :: arena_env.OPPONENT_FEATURES]
    filled = [d for d in distances if d > 0.0]
    assert filled == sorted(filled), f"slots not nearest-first: {filled}"
    for value in with_slots[arena_env.OBSERVATION_DIM :]:
        assert -1.0 <= value <= 1.0

    # Fewer opponents than slots: trailing slots are zero-padded.
    few = arena_env.encode_observation(mapping, 8)
    assert few.shape == (arena_env.OBSERVATION_DIM + 8 * arena_env.OPPONENT_FEATURES,)
    assert few[arena_env.OBSERVATION_DIM + 4 * arena_env.OPPONENT_FEATURES :].sum() == 0.0

    # Negative slots are rejected; a 0-slot env keeps the ABI encoding.
    env = arena_env.ArenaCyclesEnv(fixture, opponent_slots=2)
    assert env.observation_space.shape == (
        arena_env.OBSERVATION_DIM + 2 * arena_env.OPPONENT_FEATURES,
    )
    observation, _info = env.reset(seed=11)
    assert env.observation_space.contains(observation)
    env.close()
    with pytest.raises(ValueError, match="opponent_slots"):
        arena_env.ArenaCyclesEnv(FixtureBackend(), opponent_slots=-1)


def test_encode_observation_slots_keep_core():
    """The 97-value ABI core must be identical with and without slots."""
    backend = FixtureBackend()
    mapping, _info = backend.reset(seed=3)
    base = arena_env.encode_observation(mapping)
    for slots in (1, 2, 4, 8):
        with_slots = arena_env.encode_observation(mapping, slots)
        assert np.array_equal(
            base, with_slots[: arena_env.OBSERVATION_DIM]
        ), f"core changed with {slots} slots"
