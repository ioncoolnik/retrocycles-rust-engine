"""Opponent policies: they decide the cycles the agent does not control.

The simulator only steers the agent — ``NativeBackend`` passes a turn for every
cycle and the host passed straight ahead for all of them. "Opponents" were
therefore passive dummies that flew into the rim after ~120 decision steps, so a
reported win rate measured survival against the arena wall rather than against
another player, and a fifth cycle changed nothing about the game except the
number of trails on the floor.

An :class:`OpponentSet` gives every seat a policy drawn from a seeded mixture, so
one seed reproduces an episode and the seats differ in style. Policies use only
what a player could see — the seat's own cycle, the walls and the other cycles —
and never read the agent's action.
"""

from __future__ import annotations

import numpy as np

TURN_STRAIGHT = 0
TURN_LEFT = -1
TURN_RIGHT = 1

#: Distances in observation units (the playfield is 250 wide).
AHEAD = 18.0
DIAGONAL = 13.0
DIAGONAL_ANGLE = 0.72  # radians, ~41 degrees off the nose
DANGER = 10.0

#: Seat styles a ``mixed`` episode draws from, in order (cycle_period 4 so a
#: short episode still meets every style).
MIXED_STYLES = ("avoider", "circler", "avoider", "random", "avoider", "circler")

#: Seat styles for a mixed episode that includes the deterministic Rust planner
#: itself among the opponents — the strongest available adversary. Used by
#: ``--opponents competitive`` so training samples real planner behaviour.
COMPETITIVE_STYLES = ("planner", "avoider", "circler", "planner", "random", "avoider")

#: Pool each seat draws its style from in a ``varied`` episode. Unlike the fixed
#: seat orders above, the per-episode draw changes the opponent mixture itself,
#: so training meets combinations (three planners, all avoiders, ...) that no
#: single arrangement contains.
VARIED_POOL = ("planner", "avoider", "circler", "random")

_NAMED = ("straight", "random", "circler", "avoider", "mixed", "competitive", "planner",
          "varied")


class OpponentSet:
    """Per-seat opponent policies for one episode.

    ``style`` is one of ``straight``, ``random``, ``circler``, ``avoider``,
    ``planner`` or ``mixed``; ``seats`` is the episode's cycle count (the agent
    occupies one seat and gets turn ``0`` here — the caller overwrites it).
    ``planner`` seats are driven by the same deterministic Rust planner the
    evaluation compares against, which is how a policy gets a head-to-head duel
    with it instead of a comparison across episodes.
    """

    def __init__(self, style: str = "mixed", seats: int = 1, seed: int = 0):
        if style not in _NAMED:
            raise ValueError(f"unknown opponent style {style!r}; expected one of {_NAMED}")
        self.style = style
        self.seats = max(1, int(seats))
        if style == "mixed":
            self.names = tuple(MIXED_STYLES[i % len(MIXED_STYLES)] for i in range(self.seats))
        elif style == "competitive":
            self.names = tuple(
                COMPETITIVE_STYLES[i % len(COMPETITIVE_STYLES)] for i in range(self.seats)
            )
        elif style == "varied":
            # Placeholder until reset() draws the per-episode mixture from the
            # seed; kept non-empty so a half-built set never indexes out of range.
            self.names = tuple("avoider" for _ in range(self.seats))
            self.reset(seed)
            return
        else:
            self.names = tuple([style] * self.seats)
        self.reset(seed)

    def reset(self, seed: int) -> None:
        self.seed = int(seed)
        if self.style == "varied":
            pool_rng = np.random.default_rng(self.seed * 104729 + 11)
            self.names = tuple(
                VARIED_POOL[int(pool_rng.integers(len(VARIED_POOL)))] for _ in range(self.seats)
            )
        rngs = [np.random.default_rng(self.seed * 7919 + index) for index in range(self.seats)]
        self._rng = rngs
        self._period = [int(r.integers(8, 22)) for r in rngs]
        # Alternate circulation direction so circling seats do not stack up.
        self._sign = [TURN_LEFT if index % 2 == 0 else TURN_RIGHT for index in range(self.seats)]
        self._turn_rate = [0.10 + 0.10 * float(r.random()) for r in rngs]
        self._clock = np.zeros(self.seats, dtype=np.int64)
        self._since_turn = np.zeros(self.seats, dtype=np.int64)
        self._planners: dict[int, object] = {}
        if "planner" in self.names:
            from planner_policy import C01PlannerPolicy

            self._planners = {
                index: C01PlannerPolicy()
                for index, name in enumerate(self.names)
                if name == "planner"
            }

    @property
    def needs_sim(self) -> bool:
        """True when a seat needs its own observation mapping (planner seats)."""
        return bool(self._planners)

    def turns(self, cycles, walls, sim=None) -> np.ndarray:
        """Returns one turn per live cycle index, ignoring which seat is the agent.

        The snapshot always carries ``C01_SIM_MAX_CYCLES`` slots, so the live
        count comes from this set, never from the array length. ``sim`` is
        required only for ``planner`` seats, which need their own observation.
        """
        count = min(self.seats, int(len(cycles)))
        out = np.zeros(count, dtype=np.int32)
        self._clock[:count] += 1

        if self._planners:
            if sim is None:
                raise ValueError("planner opponent seats need the simulator handle")
            from arena_native import observation_mapping

            for index, planner in self._planners.items():
                if index >= count or not cycles[index].alive:
                    continue
                mapping = observation_mapping(sim, index)
                turn = planner.act(
                    mapping, {"time": float(mapping["game_state"]["round_tick"]) / 1000.0}
                )
                out[index] = int(turn)

        avoiders = [i for i in range(count) if self.names[i] == "avoider" and cycles[i].alive]
        if avoiders:
            out[avoiders] = self._avoid(cycles, walls, avoiders, count)

        for index in range(count):
            if not cycles[index].alive:
                out[index] = TURN_STRAIGHT
                continue
            style = self.names[index]
            if style == "circler":
                if self._clock[index] % self._period[index] == 0:
                    out[index] = self._sign[index]
            elif style == "random":
                if float(self._rng[index].random()) < self._turn_rate[index]:
                    out[index] = TURN_LEFT if float(self._rng[index].random()) < 0.5 else TURN_RIGHT
        return out

    def _avoid(self, cycles, walls, seats, count) -> np.ndarray:
        """Steers each seat away from whatever is closest ahead of it."""
        positions = np.empty((len(seats), 2), dtype=np.float64)
        headings = np.empty((len(seats), 2), dtype=np.float64)
        for slot, seat in enumerate(seats):
            cycle = cycles[seat]
            positions[slot] = (float(cycle.x), float(cycle.y))
            norm = float(np.hypot(cycle.dir_x, cycle.dir_y)) or 1.0
            headings[slot] = (float(cycle.dir_x) / norm, float(cycle.dir_y) / norm)

        # Obstacles: the walls, plus every other live cycle as a point obstacle.
        seg_a_x = np.asarray(walls["start"]["x"], dtype=np.float64)
        seg_a_y = np.asarray(walls["start"]["y"], dtype=np.float64)
        seg_b_x = np.asarray(walls["end"]["x"], dtype=np.float64)
        seg_b_y = np.asarray(walls["end"]["y"], dtype=np.float64)
        others = np.array(
            [(float(cycles[i].x), float(cycles[i].y)) for i in range(count) if cycles[i].alive],
            dtype=np.float64,
        ).reshape(-1, 2)
        seg_a_x = np.concatenate([seg_a_x, others[:, 0]])
        seg_a_y = np.concatenate([seg_a_y, others[:, 1]])
        seg_b_x = np.concatenate([seg_b_x, others[:, 0]])
        seg_b_y = np.concatenate([seg_b_y, others[:, 1]])
        if seg_a_x.size == 0:
            return np.zeros(len(seats), dtype=np.int32)

        forward = positions + headings * AHEAD
        cos_a, sin_a = np.cos(DIAGONAL_ANGLE), np.sin(DIAGONAL_ANGLE)
        left_dir = np.stack(
            [headings[:, 0] * cos_a - headings[:, 1] * sin_a,
             headings[:, 0] * sin_a + headings[:, 1] * cos_a],
            axis=1,
        )
        right_dir = np.stack(
            [headings[:, 0] * cos_a + headings[:, 1] * sin_a,
             -headings[:, 0] * sin_a + headings[:, 1] * cos_a],
            axis=1,
        )
        ahead = _clearance(forward, seg_a_x, seg_a_y, seg_b_x, seg_b_y)
        left = _clearance(positions + left_dir * DIAGONAL, seg_a_x, seg_a_y, seg_b_x, seg_b_y)
        right = _clearance(positions + right_dir * DIAGONAL, seg_a_x, seg_a_y, seg_b_x, seg_b_y)

        turns = np.zeros(len(seats), dtype=np.int32)
        for slot in range(len(seats)):
            if ahead[slot] > DANGER:
                continue
            turns[slot] = TURN_LEFT if left[slot] >= right[slot] else TURN_RIGHT
        return turns


def _clearance(points, seg_a_x, seg_a_y, seg_b_x, seg_b_y) -> np.ndarray:
    """Shortest distance from each point to any segment (points: ``(S, 2)``)."""
    ab_x = seg_b_x - seg_a_x
    ab_y = seg_b_y - seg_a_y
    ab2 = ab_x * ab_x + ab_y * ab_y + 1e-9
    ap_x = points[:, 0:1] - seg_a_x[None, :]
    ap_y = points[:, 1:2] - seg_a_y[None, :]
    t = (ap_x * ab_x[None, :] + ap_y * ab_y[None, :]) / ab2[None, :]
    np.clip(t, 0.0, 1.0, out=t)
    dx = ap_x - t * ab_x[None, :]
    dy = ap_y - t * ab_y[None, :]
    return np.sqrt(dx * dx + dy * dy).min(axis=1)
