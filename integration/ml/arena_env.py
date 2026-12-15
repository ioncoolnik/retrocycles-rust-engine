"""Arena RL environment interface for Retrocycles.

This module defines the environment contract only. It contains no simulator:
an :class:`ArenaCyclesEnv` refuses to build without a backend that produces
observations in the authoritative ABI layout (``integration/bridge/src/
observation.rs``, ``ARENA_OBSERVATION_ABI_VERSION = 2``) and applies actions
through the native turn path.

Action mapping follows ``integration/bridge/src/c01_steering.rs``:
``TURN_LEFT = -1``, ``TURN_STRAIGHT = 0``, ``TURN_RIGHT = 1``, decisions at
``DECISION_PERIOD_S = 0.1`` of simulation time.

Observation encoding is fixed and documented in :func:`encode_observation`:
97 float32 values, every one finite and inside ``[-1, 1]``.
"""

from __future__ import annotations

from dataclasses import dataclass
from typing import Any, Mapping, Protocol, Sequence

import gymnasium as gym
import numpy as np

# --- Contract constants (mirrored from the Rust sources; a test asserts the
# --- mirror stays byte-identical with c01_steering.rs).
TURN_LEFT = -1
TURN_STRAIGHT = 0
TURN_RIGHT = 1
DECISION_PERIOD_S = 0.1
ACTION_TO_TURN = (TURN_STRAIGHT, TURN_LEFT, TURN_RIGHT)

OBSERVATION_DIM = 97
NEAREST_SEGMENTS = 16
SEGMENT_FEATURES = 5
_HEADER_FEATURES = 17

#: Scale used to normalise positions and distances. The native arena coordinate
#: space is not fixed, so values are divided by this and clipped to [-1, 1].
POSITION_SCALE = 200.0
SPEED_SCALE = 30.0
HEIGHT_SCALE = 10.0
ROUND_TICK_SCALE = 10_000.0


class ArenaBackend(Protocol):
    """Simulator backend contract.

    Implementations wrap the native simulation (see
    ``integration/headless/README.md`` for what is still missing). ``reset``
    returns an observation mapping in ABI v2 layout; ``step`` takes a turn
    (``-1``, ``0`` or ``1``) and returns ``(observation, reward, terminated,
    truncated, info)``. The backend, not this module, owns reward shaping.
    """

    def reset(self, seed: int | None = None) -> tuple[Mapping[str, Any], dict]:
        ...

    def step(self, turn: int) -> tuple[Mapping[str, Any], float, bool, bool, dict]:
        ...

    def close(self) -> None:
        ...


def _clip(value: float) -> float:
    if not np.isfinite(value):
        raise ValueError("observation contains a non-finite value")
    return float(min(1.0, max(-1.0, value)))


def _player(observation: Mapping[str, Any], local: bool = True) -> Mapping[str, Any] | None:
    players: Sequence[Mapping[str, Any]] = observation.get("players", ())
    for player in players:
        is_local = bool(int(player.get("flags", 0)) & 0x8)
        if is_local == local:
            return player
    return None


def encode_observation(observation: Mapping[str, Any]) -> np.ndarray:
    """Encode an ABI-v2 observation into the fixed 97-value vector.

    Layout: bounds (4), local cycle state (7), game state (6),
    then ``NEAREST_SEGMENTS`` nearest wall/trail segments (5 values each:
    normalised distance, sin and cos of bearing in the cycle frame, normalised
    height, and whether the segment is a player trail).
    """
    if int(observation.get("abi_version", 0)) != 2:
        raise ValueError("unsupported observation ABI version")

    bounds = observation["bounds"]
    local = _player(observation)
    if local is None:
        raise ValueError("observation has no local player")

    px = float(local["position"]["x"])
    py = float(local["position"]["y"])
    dx = float(local["direction"]["x"])
    dy = float(local["direction"]["y"])
    heading = np.hypot(dx, dy)
    if heading <= 0.0:
        raise ValueError("local player direction is degenerate")
    dx, dy = dx / heading, dy / heading

    game = observation["game_state"]
    features = [
        _clip(float(bounds["min"]["x"]) / POSITION_SCALE),
        _clip(float(bounds["min"]["y"]) / POSITION_SCALE),
        _clip(float(bounds["max"]["x"]) / POSITION_SCALE),
        _clip(float(bounds["max"]["y"]) / POSITION_SCALE),
        _clip(px / POSITION_SCALE),
        _clip(py / POSITION_SCALE),
        _clip(dx),
        _clip(dy),
        _clip(float(local["speed"]) / SPEED_SCALE),
        1.0 if int(local.get("flags", 0)) & 0x1 else 0.0,
        1.0 if int(local.get("flags", 0)) & 0x2 else 0.0,
        _clip(float(game.get("round_number", 0)) / 100.0),
        _clip(float(game.get("round_tick", 0)) / ROUND_TICK_SCALE),
        _clip(float(game.get("game_mode", 0)) / 10.0),
        _clip(float(game.get("alive_players", 0)) / 64.0),
        _clip(float(game.get("total_players", 0)) / 64.0),
        _clip(float(game.get("arena_area", 0.0)) / (POSITION_SCALE * POSITION_SCALE)),
    ]

    segments = []
    for segment in observation.get("walls", ()):
        sx = float(segment["start"]["x"])
        sy = float(segment["start"]["y"])
        ex = float(segment["end"]["x"])
        ey = float(segment["end"]["y"])
        cx = 0.5 * (sx + ex) - px
        cy = 0.5 * (sy + ey) - py
        dist = float(np.hypot(cx, cy))
        # Bearing in the cycle frame: forward is (dx, dy).
        forward = cx * dx + cy * dy
        lateral = cx * -dy + cy * dx
        norm = dist if dist > 0.0 else 1.0
        segments.append(
            (
                dist,
                lateral / norm,
                forward / norm,
                float(segment.get("height", 0.0)),
                1.0 if int(segment.get("owner_id", 0)) != 0 else 0.0,
            )
        )
    segments.sort(key=lambda s: s[0])
    for dist, lateral, forward, height, is_trail in segments[:NEAREST_SEGMENTS]:
        features.extend(
            (
                _clip(dist / POSITION_SCALE),
                _clip(lateral),
                _clip(forward),
                _clip(height / HEIGHT_SCALE),
                is_trail,
            )
        )
    missing = NEAREST_SEGMENTS - min(len(segments), NEAREST_SEGMENTS)
    features.extend([0.0] * (missing * SEGMENT_FEATURES))

    vector = np.asarray(features, dtype=np.float32)
    if vector.shape != (OBSERVATION_DIM,):
        raise ValueError(f"encoded observation has shape {vector.shape}")
    return vector


@dataclass(frozen=True)
class EnvConfig:
    """Episode limits and derived space definitions."""

    max_decision_steps: int = 3_000
    decision_period_s: float = DECISION_PERIOD_S


class ArenaCyclesEnv(gym.Env):
    """Gymnasium environment over an authoritative native backend.

    The backend must supply real simulator state; this class never synthesises
    observations, rewards or transitions.
    """

    metadata = {"render_modes": []}

    def __init__(self, backend: ArenaBackend | None, config: EnvConfig | None = None):
        if backend is None:
            raise ValueError(
                "ArenaCyclesEnv requires a simulator backend; none is bundled "
                "because the deterministic native step API does not exist yet "
                "(see integration/headless/README.md)"
            )
        self._backend = backend
        self._config = config or EnvConfig()
        self.observation_space = gym.spaces.Box(
            low=-1.0, high=1.0, shape=(OBSERVATION_DIM,), dtype=np.float32
        )
        self.action_space = gym.spaces.Discrete(len(ACTION_TO_TURN))
        self._steps = 0

    def reset(self, *, seed: int | None = None, options: dict | None = None):
        super().reset(seed=seed)
        observation, info = self._backend.reset(seed=seed)
        self._steps = 0
        return encode_observation(observation), dict(info)

    def step(self, action):
        index = int(action)
        if not self.action_space.contains(index):
            raise ValueError(f"invalid action {action!r}")
        turn = ACTION_TO_TURN[index]
        observation, reward, terminated, truncated, info = self._backend.step(turn)
        if not np.isfinite(reward):
            raise ValueError("backend returned a non-finite reward")
        self._steps += 1
        if self._steps >= self._config.max_decision_steps:
            truncated = True
        return encode_observation(observation), float(reward), bool(terminated), bool(truncated), dict(info)

    def close(self):
        self._backend.close()
