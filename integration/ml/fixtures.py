"""Deterministic backend used only by tests and the pipeline smoke test.

This is a **test fixture, not a simulator**. It moves a single point at constant
speed so the environment contract (spaces, encoding, termination, seeding) can
be exercised without a native simulator. It must never be used to produce
training data, rewards or evaluation numbers; ``source`` in every info dict
says ``test_fixture`` so downstream code can refuse it.
"""

from __future__ import annotations

import math
from typing import Any

FIXTURE_SOURCE = "test_fixture"


def _segment(sx, sy, ex, ey, owner=0, height=0.0):
    return {
        "start": {"x": sx, "y": sy},
        "end": {"x": ex, "y": ey},
        "height": height,
        "obstacle": 1,
        "owner_id": owner,
        "team_id": 0,
        "creation_tick": 0,
        "segment_id": 0,
    }


class FixtureBackend:
    """Line-following point mass with a fixed rim. Deterministic per seed."""

    def __init__(self, rim_half: float = 100.0, speed: float = 20.0, dt: float = 0.01):
        self._rim = rim_half
        self._speed = speed
        self._dt = dt
        self._tick = 0
        self._x = 0.0
        self._y = 0.0
        self._heading = 0.0
        self._seed = 0

    def _observation(self) -> dict[str, Any]:
        rim = self._rim
        walls = [
            _segment(-rim, -rim, rim, -rim, height=1.0),
            _segment(rim, -rim, rim, rim, height=1.0),
            _segment(rim, rim, -rim, rim, height=1.0),
            _segment(-rim, rim, -rim, -rim, height=1.0),
        ]
        return {
            "abi_version": 2,
            "generation": self._tick,
            "capture_tick": self._tick,
            "bounds": {"min": {"x": -rim, "y": -rim}, "max": {"x": rim, "y": rim}},
            "game_state": {
                "round_number": 1,
                "round_tick": self._tick,
                "game_mode": 0,
                "alive_players": 1,
                "total_players": 1,
                "arena_area": (2 * rim) ** 2,
            },
            "walls": walls,
            "players": [
                {
                    "player_id": 1,
                    "team_id": 0,
                    "position": {"x": self._x, "y": self._y},
                    "direction": {"x": math.cos(self._heading), "y": math.sin(self._heading)},
                    "speed": self._speed,
                    "face_index": 0,
                    "flags": 0x1 | 0x2 | 0x4 | 0x8,
                    "round_number": 1,
                    "last_turn_tick": 0,
                }
            ],
        }

    def reset(self, seed: int | None = None):
        self._seed = 0 if seed is None else int(seed)
        self._tick = 0
        # Seed-dependent but deterministic start offset.
        self._x = 0.0
        self._y = 0.0
        self._heading = (self._seed % 4) * (math.pi / 2.0)
        return self._observation(), {"source": FIXTURE_SOURCE, "seed": self._seed}

    def step(self, turn: int):
        if turn not in (-1, 0, 1):
            raise ValueError(f"invalid turn {turn!r}")
        self._heading += turn * 0.1 * self._dt
        self._x += self._speed * math.cos(self._heading) * self._dt
        self._y += self._speed * math.sin(self._heading) * self._dt
        self._tick += 1
        inside = abs(self._x) < self._rim and abs(self._y) < self._rim
        reward = -1.0 if not inside else 0.0
        info = {"source": FIXTURE_SOURCE, "tick": self._tick}
        return self._observation(), reward, not inside, False, info

    def close(self):
        return None
