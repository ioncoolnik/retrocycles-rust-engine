"""ctypes binding for the native deterministic step API (``libc01sim.so``).

The library is built by ``integration/headless/build_headless.sh`` and is the
only simulator in this project: every observation this module returns comes
from the authoritative engine, and every action goes through the engine's own
turn path. There is no fallback — if the library is missing, construction fails.

The C contract lives in ``integration/headless/c01_sim.h``; the observation
mapping assembled here mirrors the ABI-v2 structures in
``integration/include/arena_observation.h`` so :func:`arena_env.encode_observation`
can stay unchanged.
"""

from __future__ import annotations

import ctypes
import os
from pathlib import Path
from typing import Any, Mapping, Sequence

import numpy as np

from opponents import OpponentSet

C01_SIM_ABI_VERSION = 1
C01_SIM_MAX_CYCLES = 8
C01_SIM_MAX_WALLS = 2048
ARENA_OBSERVATION_ABI_VERSION = 2

C01_SIM_OK = 0
C01_SIM_E_ARGUMENT = -1
C01_SIM_E_STATE = -2
C01_SIM_E_ENGINE = -3
C01_SIM_E_CAPACITY = -4
C01_SIM_E_DATA = -5
C01_SIM_E_INTERNAL = -6

#: Player flag bits, mirroring ``ArenaPlayerState`` in observation.rs.
FLAG_ALIVE = 0x1
FLAG_ACTIVE = 0x2
FLAG_HUMAN = 0x4
FLAG_LOCAL = 0x8


class _ArenaCoord(ctypes.Structure):
    _fields_ = [("x", ctypes.c_float), ("y", ctypes.c_float)]


class _ArenaBounds(ctypes.Structure):
    _fields_ = [("min", _ArenaCoord), ("max", _ArenaCoord)]


class _ArenaGameState(ctypes.Structure):
    _fields_ = [
        ("round_number", ctypes.c_uint32),
        ("round_tick", ctypes.c_uint64),
        ("game_mode", ctypes.c_uint32),
        ("alive_players", ctypes.c_uint32),
        ("total_players", ctypes.c_uint32),
        ("arena_area", ctypes.c_float),
        ("reserved", ctypes.c_uint64 * 4),
    ]


class _ArenaWallSegment(ctypes.Structure):
    _fields_ = [
        ("start", _ArenaCoord),
        ("end", _ArenaCoord),
        ("height", ctypes.c_float),
        ("obstacle", ctypes.c_uint32),
        ("owner_id", ctypes.c_uint32),
        ("team_id", ctypes.c_uint32),
        ("creation_tick", ctypes.c_uint64),
        ("segment_id", ctypes.c_uint64),
    ]


class _SimConfig(ctypes.Structure):
    _fields_ = [
        ("abi_version", ctypes.c_uint32),
        ("cycle_count", ctypes.c_uint32),
        ("arena_size", ctypes.c_uint32),
        ("action_repeat", ctypes.c_uint32),
        ("timestep", ctypes.c_float),
        ("max_episode_frames", ctypes.c_uint32),
        ("game_mode", ctypes.c_uint32),
        ("reserved0", ctypes.c_uint32),
        ("reserved", ctypes.c_uint64 * 2),
    ]


class _SimCycle(ctypes.Structure):
    _fields_ = [
        ("player_id", ctypes.c_uint32),
        ("alive", ctypes.c_uint32),
        ("x", ctypes.c_float),
        ("y", ctypes.c_float),
        ("dir_x", ctypes.c_float),
        ("dir_y", ctypes.c_float),
        ("speed", ctypes.c_float),
        ("last_turn_time", ctypes.c_float),
        ("can_turn_left", ctypes.c_uint32),
        ("can_turn_right", ctypes.c_uint32),
        ("last_turn", ctypes.c_int32),
        ("reserved0", ctypes.c_uint32),
    ]


class _SimSnapshot(ctypes.Structure):
    _fields_ = [
        ("abi_version", ctypes.c_uint32),
        ("observation_abi_version", ctypes.c_uint32),
        ("generation", ctypes.c_uint64),
        ("frame", ctypes.c_uint64),
        ("time", ctypes.c_float),
        ("cycle_count", ctypes.c_uint32),
        ("alive_count", ctypes.c_uint32),
        ("round_over", ctypes.c_uint32),
        ("step_limit_reached", ctypes.c_uint32),
        ("bounds", _ArenaBounds),
        ("game_state", _ArenaGameState),
        ("cycles", _SimCycle * C01_SIM_MAX_CYCLES),
        ("wall_total", ctypes.c_uint32),
        ("reserved0", ctypes.c_uint32),
        ("reserved", ctypes.c_uint64 * 3),
    ]


def library_path() -> Path | None:
    """Locates ``libc01sim.so``: ``C01_SIM_LIB`` first, then the build tree."""
    override = os.environ.get("C01_SIM_LIB")
    if override:
        path = Path(override)
        return path if path.is_file() else None
    repo_root = Path(__file__).resolve().parents[2]
    candidate = repo_root / "build" / "headless" / "libc01sim.so"
    return candidate if candidate.is_file() else None


class NativeSimError(RuntimeError):
    """Raised when the native simulator reports a failure."""


def load_library(path: Path | None = None) -> ctypes.CDLL:
    resolved = path or library_path()
    if resolved is None:
        raise NativeSimError(
            "libc01sim.so not found; build it with "
            "integration/headless/build_headless.sh or set C01_SIM_LIB"
        )
    lib = ctypes.CDLL(str(resolved))

    lib.c01_sim_abi_version.restype = ctypes.c_uint32
    lib.c01_sim_abi_version.argtypes = []

    lib.c01_sim_create.restype = ctypes.c_int
    lib.c01_sim_create.argtypes = [
        ctypes.POINTER(ctypes.c_void_p),
        ctypes.POINTER(_SimConfig),
        ctypes.c_uint64,
        ctypes.c_char_p,
    ]
    lib.c01_sim_reset.restype = ctypes.c_int
    lib.c01_sim_reset.argtypes = [ctypes.c_void_p, ctypes.c_uint64]
    lib.c01_sim_step.restype = ctypes.c_int
    lib.c01_sim_step.argtypes = [
        ctypes.c_void_p,
        ctypes.POINTER(ctypes.c_int8),
        ctypes.c_uint32,
    ]
    lib.c01_sim_observe.restype = ctypes.c_int
    lib.c01_sim_observe.argtypes = [ctypes.c_void_p, ctypes.POINTER(_SimSnapshot)]
    lib.c01_sim_read_walls.restype = ctypes.c_int
    lib.c01_sim_read_walls.argtypes = [
        ctypes.c_void_p,
        ctypes.POINTER(_ArenaWallSegment),
        ctypes.c_uint32,
        ctypes.POINTER(ctypes.c_uint32),
    ]
    lib.c01_sim_state_hash.restype = ctypes.c_uint64
    lib.c01_sim_state_hash.argtypes = [ctypes.c_void_p]
    lib.c01_sim_last_error.restype = ctypes.c_char_p
    lib.c01_sim_last_error.argtypes = [ctypes.c_void_p]
    lib.c01_sim_close.restype = ctypes.c_int
    lib.c01_sim_close.argtypes = [ctypes.c_void_p]

    version = int(lib.c01_sim_abi_version())
    if version != C01_SIM_ABI_VERSION:
        raise NativeSimError(
            f"libc01sim ABI {version} does not match this binding ({C01_SIM_ABI_VERSION})"
        )
    return lib


class SimConfig:
    """Python-side view of ``c01_sim_config`` with the defaults the trainer uses."""

    def __init__(
        self,
        cycle_count: int = 2,
        arena_size: int = 100,
        timestep: float = 0.05,
        action_repeat: int = 2,
        max_episode_frames: int = 3000,
        game_mode: int = 1,
    ):
        if not 1 <= cycle_count <= C01_SIM_MAX_CYCLES:
            raise ValueError(f"cycle_count {cycle_count} outside 1..{C01_SIM_MAX_CYCLES}")
        if timestep <= 0.0:
            raise ValueError("timestep must be positive")
        if action_repeat < 1:
            raise ValueError("action_repeat must be at least 1")
        self.cycle_count = int(cycle_count)
        self.arena_size = int(arena_size)
        self.timestep = float(timestep)
        self.action_repeat = int(action_repeat)
        self.max_episode_frames = int(max_episode_frames)
        self.game_mode = int(game_mode)

    def as_c(self) -> _SimConfig:
        return _SimConfig(
            abi_version=C01_SIM_ABI_VERSION,
            cycle_count=self.cycle_count,
            arena_size=self.arena_size,
            action_repeat=self.action_repeat,
            timestep=self.timestep,
            max_episode_frames=self.max_episode_frames,
            game_mode=self.game_mode,
            reserved0=0,
        )


class NativeSim:
    """Owns one native session and exposes flat, array-based state."""

    def __init__(self, config: SimConfig | None = None, seed: int = 0, library: ctypes.CDLL | None = None):
        self.config = config or SimConfig()
        self._lib = library or load_library()
        handle = ctypes.c_void_p()
        status = self._lib.c01_sim_create(
            ctypes.byref(handle), ctypes.byref(self.config.as_c()), int(seed), None
        )
        if status != C01_SIM_OK or not handle:
            raise NativeSimError(f"c01_sim_create failed: {status}")
        self._handle = handle
        self._snapshot = _SimSnapshot()
        self._wall_buffer = (_ArenaWallSegment * C01_SIM_MAX_WALLS)()
        self._closed = False

    # -- lifecycle ---------------------------------------------------------
    def reset(self, seed: int) -> int:
        return self._check(self._lib.c01_sim_reset(self._handle, int(seed)), "reset")

    def step(self, actions: Sequence[int]) -> None:
        values = (ctypes.c_int8 * len(actions))(*[int(a) for a in actions])
        self._check(self._lib.c01_sim_step(self._handle, values, len(actions)), "step")

    def close(self) -> None:
        if not self._closed and self._handle:
            self._lib.c01_sim_close(self._handle)
            self._closed = True
            self._handle = None

    def __enter__(self) -> "NativeSim":
        return self

    def __exit__(self, *exc_info) -> None:
        self.close()

    # -- reads -------------------------------------------------------------
    @property
    def snapshot(self) -> _SimSnapshot:
        self._check(self._lib.c01_sim_observe(self._handle, ctypes.byref(self._snapshot)), "observe")
        return self._snapshot

    def walls(self) -> tuple[np.ndarray, int]:
        total = ctypes.c_uint32()
        status = self._lib.c01_sim_read_walls(
            self._handle, self._wall_buffer, C01_SIM_MAX_WALLS, ctypes.byref(total)
        )
        if status not in (C01_SIM_OK, C01_SIM_E_CAPACITY):
            self._check(status, "read_walls")
        count = min(int(total.value), C01_SIM_MAX_WALLS)
        return np.ctypeslib.as_array(self._wall_buffer)[:count], int(total.value)

    def wall_pointer(self) -> int:
        """Address of the wall buffer filled by the last :meth:`walls` call.

        The buffer is a contiguous ``ArenaWallSegment`` array, which is exactly
        the pointer an ``ArenaObservation`` carries.
        """
        return ctypes.addressof(self._wall_buffer)

    def state_hash(self) -> int:
        return int(self._lib.c01_sim_state_hash(self._handle))

    def _check(self, status: int, what: str) -> int:
        if status != C01_SIM_OK:
            message = self._lib.c01_sim_last_error(self._handle)
            text = message.decode("utf-8", "replace") if message else "no detail"
            raise NativeSimError(f"{what} failed ({status}): {text}")
        return status


def observation_mapping(sim: NativeSim, agent: int = 0) -> dict[str, Any]:
    """Builds an ABI-v2 observation mapping from the current native frame.

    ``agent`` selects which cycle carries the local-player flag; the encoder in
    :mod:`arena_env` therefore produces that agent's 97-value vector.
    """
    snap = sim.snapshot
    walls, _total = sim.walls()

    players = []
    for index in range(int(snap.cycle_count)):
        cycle = snap.cycles[index]
        flags = 0
        if cycle.alive:
            flags |= FLAG_ALIVE | FLAG_ACTIVE
        if index == agent:
            flags |= FLAG_LOCAL
        players.append(
            {
                "player_id": int(cycle.player_id),
                "team_id": 0,
                "position": {"x": float(cycle.x), "y": float(cycle.y)},
                "direction": {"x": float(cycle.dir_x), "y": float(cycle.dir_y)},
                "speed": float(cycle.speed),
                "face_index": 0,
                "flags": flags,
                "round_number": int(snap.game_state.round_number),
                "last_turn_tick": int(round(float(cycle.last_turn_time) * 1000.0)),
            }
        )

    # Rows of a structured array arrive as numpy.void, which does not expose the
    # fields as attributes; index them by name instead.
    wall_records = [
        {
            "start": {"x": float(wall["start"]["x"]), "y": float(wall["start"]["y"])},
            "end": {"x": float(wall["end"]["x"]), "y": float(wall["end"]["y"])},
            "height": float(wall["height"]),
            "obstacle": int(wall["obstacle"]),
            "owner_id": int(wall["owner_id"]),
            "team_id": int(wall["team_id"]),
            "creation_tick": int(wall["creation_tick"]),
            "segment_id": int(wall["segment_id"]),
        }
        for wall in walls
    ]

    return {
        "abi_version": ARENA_OBSERVATION_ABI_VERSION,
        "generation": int(snap.generation),
        "capture_tick": int(snap.frame),
        "bounds": {
            "min": {"x": float(snap.bounds.min.x), "y": float(snap.bounds.min.y)},
            "max": {"x": float(snap.bounds.max.x), "y": float(snap.bounds.max.y)},
        },
        "game_state": {
            "round_number": int(snap.game_state.round_number),
            "round_tick": int(snap.game_state.round_tick),
            "game_mode": int(snap.game_state.game_mode),
            "alive_players": int(snap.game_state.alive_players),
            "total_players": int(snap.game_state.total_players),
            "arena_area": float(snap.game_state.arena_area),
        },
        "players": players,
        "walls": wall_records,
    }


class NativeBackend:
    """Single-agent backend over :class:`NativeSim` for :class:`arena_env.ArenaCyclesEnv`.

    Reward (the backend owns shaping): ``+0.01`` for every step survived,
    ``-1.0`` on the step where the agent dies, ``+0.5`` once if the episode ends
    with the agent alive and every opponent dead. Episode terminates on agent
    death, and — when the config has opponents — when at most one cycle remains;
    truncation comes from the env's decision-step budget or the native frame
    budget.
    """

    SURVIVAL_REWARD = 0.01
    DEATH_PENALTY = -1.0
    WIN_BONUS = 0.5
    #: Dense survival reward stops accruing after this many decision steps.
    #: Without the cap a time-out (3000 steps, +30) pays 60 times a win (+0.5),
    #: so with opponents that can actually be outlived the learner's best move is
    #: to circle and never fight. The cap leaves the win the best outcome.
    SURVIVAL_CAP_STEPS = 400

    def __init__(self, sim: NativeSim, agent: int = 0, opponents: str | None = None):
        if not 0 <= agent < sim.config.cycle_count:
            raise ValueError(f"agent {agent} outside 0..{sim.config.cycle_count - 1}")
        self.sim = sim
        self.agent = agent
        # None keeps the historical behaviour (every other cycle straight ahead);
        # anything else is an opponent style from :mod:`opponents`.
        self.opponents = opponents
        self._opponent_set = None
        self._steps = 0
        self._was_alive = True
        self._won = False

    def reset(self, seed: int | None = None):
        seed_value = 0 if seed is None else int(seed)
        self.sim.reset(seed_value)
        if self.opponents is not None:
            self._opponent_set = OpponentSet(
                self.opponents, seats=self.sim.config.cycle_count, seed=seed_value
            )
        self._steps = 0
        observation = observation_mapping(self.sim, self.agent)
        self._was_alive = bool(observation["players"][self.agent]["flags"] & FLAG_ALIVE)
        self._won = False
        info = {
            "seed": seed_value,
            "generation": observation["generation"],
            "cycle_count": self.sim.config.cycle_count,
            "opponents": self.opponents,
        }
        return observation, info

    def step(self, turn: int):
        actions = [0] * self.sim.config.cycle_count
        if self._opponent_set is not None:
            snap = self.sim.snapshot
            walls, _total = self.sim.walls()
            turns = self._opponent_set.turns(
                snap.cycles, walls, self.sim if self._opponent_set.needs_sim else None
            )
            for index, opponent_turn in enumerate(turns):
                actions[index] = int(opponent_turn)
        actions[self.agent] = int(turn)
        self.sim.step(actions)
        observation = observation_mapping(self.sim, self.agent)
        snap = self.sim.snapshot

        self._steps += 1
        alive = bool(observation["players"][self.agent]["flags"] & FLAG_ALIVE)
        reward = self._reward(alive)
        terminated = False
        if self._was_alive and not alive:
            terminated = True
        # "One cycle left" only means the round is over when the episode started
        # with opponents; a solo episode would otherwise end on its first step.
        if self.sim.config.cycle_count > 1 and int(snap.alive_count) <= 1:
            terminated = True
            if alive and not self._others_alive(observation):
                reward += self.WIN_BONUS
                self._won = True
        truncated = bool(snap.step_limit_reached)
        self._was_alive = alive

        info = {
            "frame": int(snap.frame),
            "time": float(snap.time),
            "alive_count": int(snap.alive_count),
            "state_hash": self.sim.state_hash(),
            "won": self._won,
        }
        return observation, float(reward), terminated, truncated, info

    def _reward(self, alive: bool) -> float:
        """Dense survival reward, capped; the terminal bonuses are added by ``step``."""
        if not alive:
            return self.DEATH_PENALTY
        if self._steps > self.SURVIVAL_CAP_STEPS:
            return 0.0
        return self.SURVIVAL_REWARD

    def _others_alive(self, observation: Mapping[str, Any]) -> bool:
        others = [
            player
            for index, player in enumerate(observation["players"])
            if index != self.agent
        ]
        return any(int(player["flags"]) & FLAG_ALIVE for player in others)

    def close(self) -> None:
        self.sim.close()


def make_env(
    config: SimConfig | None = None,
    agent: int = 0,
    seed: int = 0,
    opponents: str | None = None,
    **env_kwargs,
):
    """Builds a ready-to-step :class:`arena_env.ArenaCyclesEnv` over the native sim."""
    from arena_env import ArenaCyclesEnv, EnvConfig

    sim = NativeSim(config, seed=seed)
    backend = NativeBackend(sim, agent=agent, opponents=opponents)
    env = ArenaCyclesEnv(backend, env_kwargs.pop("env_config", None) or EnvConfig(**env_kwargs))
    env.reset(seed=seed)
    return env
