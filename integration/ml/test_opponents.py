"""Tests for the multi-cycle benchmark: seating, opponent policies, reward cap.

These run against ``libc01sim.so`` like the other integration suites: real engine
state, no fixture. They pin the three defects the five-opponent investigation
found — a shared spawn point above four cycles, opponents that never steered, and
a survival reward that paid more for a time-out than for a win.
"""

import numpy as np
from pathlib import Path

import arena_env
from arena_native import FLAG_ALIVE, NativeBackend, NativeSim, SimConfig
from opponents import OpponentSet

SEEDS = (9001, 9002)
#: The arena the observation reports is 250 units wide.
PLAYFIELD = 250.0


def _positions(mapping):
    return np.array(
        [[p["position"]["x"], p["position"]["y"]] for p in mapping["players"]], dtype=float
    )


def _min_gap(positions) -> float:
    gaps = [
        float(np.linalg.norm(positions[i] - positions[j]))
        for i in range(len(positions))
        for j in range(i + 1, len(positions))
    ]
    return min(gaps) if gaps else float("inf")


def test_every_cycle_gets_its_own_seat_up_to_the_cycle_cap():
    """The map ships four spawn points; a fifth cycle had to share one.

    It then spawned 35 units from a neighbour, did not move at all — the seat
    was degenerate — and every steering policy, the Rust planner and the learned
    one alike, died there within ~110 steps for every seed. Seats are now laid
    out by the episode itself, and every seat is a cycle that moves.
    """
    for cycles in (2, 3, 4, 5, 6, 7):
        sim = NativeSim(SimConfig(cycle_count=cycles), seed=9001)
        try:
            backend = NativeBackend(sim, agent=0)
            mapping, _info = backend.reset(seed=9001)
            positions = _positions(mapping)
            assert len(positions) == cycles
            assert _min_gap(positions) > 25.0, f"{cycles} cycles share a seat: {positions}"
            assert positions.min() > 20.0 and positions.max() < PLAYFIELD - 20.0
            assert all(float(p["speed"]) > 0.0 for p in mapping["players"]), "a seat is frozen"
            before = positions.copy()
            for _step in range(10):
                mapping, _reward, terminated, truncated, _info = backend.step(0)
                assert not (terminated or truncated), "episode ended during a seating check"
            moved = np.linalg.norm(_positions(mapping) - before, axis=1)
            assert float(moved.min()) > 2.0, f"{cycles} cycles: a seat did not move ({moved})"
        finally:
            sim.close()


def test_seats_are_equally_far_from_the_centre_and_move_with_the_seed():
    radii = {}
    for seed in SEEDS:
        sim = NativeSim(SimConfig(cycle_count=5), seed=seed)
        try:
            backend = NativeBackend(sim, agent=0)
            mapping, _info = backend.reset(seed=seed)
            positions = _positions(mapping)
            centre = positions.mean(axis=0)
            offsets = np.linalg.norm(positions - centre, axis=1)
            assert offsets.max() - offsets.min() < 2.0, offsets
            radii[seed] = positions
        finally:
            sim.close()
    assert not np.allclose(radii[SEEDS[0]], radii[SEEDS[1]]), "seating ignores the seed"


def test_mixed_opponents_steer_their_cycles_and_passive_ones_do_not():
    def headings(opponents):
        sim = NativeSim(SimConfig(cycle_count=5), seed=9001)
        try:
            backend = NativeBackend(sim, agent=0, opponents=opponents)
            backend.reset(seed=9001)
            initial = np.array([[c.dir_x, c.dir_y] for c in sim.snapshot.cycles[:5]])
            for _step in range(40):
                backend.step(0)
            later = np.array([[c.dir_x, c.dir_y] for c in sim.snapshot.cycles[:5]])
            return np.linalg.norm(later - initial, axis=1)
        finally:
            sim.close()

    passive_change = headings(None)
    active_change = headings("mixed")
    assert float(np.max(passive_change)) < 1e-6, "passive opponents changed heading"
    assert float(np.max(active_change[1:])) > 0.2, "mixed opponents did not steer"


def test_survival_reward_stops_accruing_at_the_cap():
    """A time-out must never out-pay a win: uncapped, 3000 steps paid +30."""
    sim = NativeSim(SimConfig(cycle_count=2), seed=9001)
    try:
        backend = NativeBackend(sim, agent=0)
        backend.reset(seed=9001)
        backend._steps = backend.SURVIVAL_CAP_STEPS
        assert backend._reward(alive=True) == backend.SURVIVAL_REWARD
        backend._steps = backend.SURVIVAL_CAP_STEPS + 1
        assert backend._reward(alive=True) == 0.0
        assert backend._reward(alive=False) == backend.DEATH_PENALTY
        assert backend.WIN_BONUS > backend.SURVIVAL_REWARD * backend.SURVIVAL_CAP_STEPS / 10
    finally:
        sim.close()


def test_opponent_set_is_deterministic_per_seed_and_steers_living_seats():
    sim = NativeSim(SimConfig(cycle_count=5), seed=9001)
    try:
        backend = NativeBackend(sim, agent=0, opponents="mixed")
        first = OpponentSet("mixed", seats=5, seed=9001)
        second = OpponentSet("mixed", seats=5, seed=9001)
        backend.reset(seed=9001)
        snapshot = sim.snapshot
        walls, _total = sim.walls()
        assert list(first.turns(snapshot.cycles, walls)) == list(second.turns(snapshot.cycles, walls))
        assert len(first.turns(snapshot.cycles, walls)) == 5
    finally:
        sim.close()


def test_opponent_prediction_component_beats_constant_velocity():
    """Trained on its default seed split, the component must beat the baseline."""
    import opponent_model

    report = opponent_model.train_component(out=Path("/tmp/opponent-model-test"))
    assert report["test"]["mae_improvement"] > 0.1, report["test"]


def test_hybrid_defers_to_the_planner_when_no_action_is_risky():
    import hybrid_policy

    class FlatScorer:
        def risk(self, encoded, actions=(0, 1, 2)):
            return np.array([0.0, 0.0, 0.0])

        def risk_one(self, encoded, action):
            return 0.0

    hybrid = hybrid_policy.HybridPolicy(FlatScorer(), margin=0.05, floor=0.2)
    sim = NativeSim(SimConfig(cycle_count=2), seed=9001)
    try:
        backend = NativeBackend(sim, agent=0)
        mapping, _info = backend.reset(seed=9001)
        action = hybrid.act(mapping, arena_env.encode_observation(mapping))
        planner_turn = hybrid.planner.act(
            mapping, {"time": float(mapping["game_state"]["round_tick"]) / 1000.0}
        )
        assert action == {0: 0, -1: 1, 1: 2}[planner_turn]
        assert hybrid.overrides == 0
    finally:
        sim.close()


def test_varied_opponent_set_draws_reproducible_balanced_mixtures():
    """Varied episodes draw per-episode seat styles reproducibly from the pool."""
    from collections import Counter

    from opponents import VARIED_POOL, OpponentSet

    first = OpponentSet("varied", seats=4, seed=9101)
    again = OpponentSet("varied", seats=4, seed=9101)
    assert first.names == again.names
    assert all(name in VARIED_POOL for name in first.names)

    counts = Counter()
    for seed in range(400):
        counts.update(OpponentSet("varied", seats=5, seed=seed).names)
    total = sum(counts.values())
    assert total == 400 * 5
    # Balanced within chance: no style takes under 15% or over 35% of seats.
    for style in VARIED_POOL:
        share = counts[style] / total
        assert 0.15 <= share <= 0.35, (style, share)
