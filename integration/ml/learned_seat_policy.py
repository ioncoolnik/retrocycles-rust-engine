"""ctypes binding for the Rust learned-policy seat (``learned_seat``).

A game host steers one cycle through this binding: it hands the seat an ABI-v2
observation and gets a turn back. The decision is made entirely in Rust —
observation encoding, RCW1 forward pass and the deterministic-planner fallback
are all inside ``integration/bridge/src/learned_seat.rs`` — so an evaluation
that runs through here exercises the same code path the engine would call, not
a Python reimplementation of it.

Build the cdylib from the repository root::

    cargo rustc -p retrocycles-arena-bridge --lib --crate-type cdylib

The binding searches ``$C01_BRIDGE_LIB`` first, then the cargo target
directories of the checkout (see :func:`planner_policy.library_path`).
"""

from __future__ import annotations

import ctypes
from pathlib import Path
from typing import NamedTuple

import numpy as np

from arena_native import (
    C01_SIM_MAX_CYCLES,
    FLAG_ACTIVE,
    FLAG_ALIVE,
    FLAG_LOCAL,
    NativeSim,
    _ArenaBounds,
    _ArenaCoord,
    _ArenaGameState,
    _ArenaWallSegment,
)
from planner_policy import library_path

MODE_PLANNER = 0
MODE_LEARNED = 1
MODE_AUTO = 2

MODE_CODES = {"planner": MODE_PLANNER, "learned": MODE_LEARNED, "auto": MODE_AUTO}

SOURCE_PLANNER = 1
SOURCE_LEARNED = 2

OK = 0
BAD_ARGUMENT = 1
BAD_CONFIG = 2
NO_MODEL = 3

STATUS_TEXT = {
    BAD_ARGUMENT: "bad argument",
    BAD_CONFIG: "bad seat configuration",
    NO_MODEL: "model could not be loaded",
}

FALLBACK_TEXT = {
    0: "none",
    1: "model unavailable",
    2: "observation ABI mismatch",
    3: "no local player",
    4: "degenerate heading",
    5: "non-finite observation",
    6: "wrong observation width",
    7: "non-finite forward pass",
    8: "planner unavailable",
}


class _ArenaObservationPlayer(ctypes.Structure):
    _fields_ = [
        ("player_id", ctypes.c_uint32),
        ("team_id", ctypes.c_uint32),
        ("position", _ArenaCoord),
        ("direction", _ArenaCoord),
        ("speed", ctypes.c_float),
        ("face_index", ctypes.c_uint32),
        ("flags", ctypes.c_uint32),
        ("round_number", ctypes.c_uint32),
        ("last_turn_tick", ctypes.c_uint64),
        ("reserved", ctypes.c_uint64 * 3),
    ]


class _ArenaObservation(ctypes.Structure):
    _fields_ = [
        ("abi_version", ctypes.c_uint32),
        ("generation", ctypes.c_uint64),
        ("capture_tick", ctypes.c_uint64),
        ("bounds", _ArenaBounds),
        ("game_state", _ArenaGameState),
        ("walls", ctypes.POINTER(_ArenaWallSegment)),
        ("wall_count", ctypes.c_size_t),
        ("players", ctypes.POINTER(_ArenaObservationPlayer)),
        ("player_count", ctypes.c_size_t),
        ("reserved", ctypes.c_uint64 * 4),
    ]


class _SeatConfig(ctypes.Structure):
    _fields_ = [
        ("version", ctypes.c_uint32),
        ("size", ctypes.c_uint32),
        ("mode", ctypes.c_uint32),
        ("reserved", ctypes.c_uint32),
    ]


class _SeatDecision(ctypes.Structure):
    _fields_ = [
        ("turn", ctypes.c_int8),
        ("source", ctypes.c_uint8),
        ("action", ctypes.c_uint8),
        ("has_action", ctypes.c_uint8),
        ("reason", ctypes.c_uint32),
        ("next_decision_time", ctypes.c_double),
    ]


class _SeatStats(ctypes.Structure):
    _fields_ = [
        ("decisions", ctypes.c_uint64),
        ("learned", ctypes.c_uint64),
        ("planner", ctypes.c_uint64),
        ("encode_failures", ctypes.c_uint64),
        ("inference_failures", ctypes.c_uint64),
        ("load_failures", ctypes.c_uint64),
        ("last_fallback", ctypes.c_uint32),
        ("mode", ctypes.c_uint32),
    ]


assert ctypes.sizeof(_SeatConfig) == 16
assert ctypes.sizeof(_SeatDecision) == 16
assert ctypes.sizeof(_SeatStats) == 56


class SeatDecision(NamedTuple):
    turn: int
    source: int
    action: int | None
    fallback: str
    next_decision_time: float

    @property
    def learned(self) -> bool:
        return self.source == SOURCE_LEARNED


class RustLearnedSeat:
    """One steered cycle whose decision is made by the Rust seat ABI."""

    def __init__(
        self,
        model: bytes | str | Path | None,
        mode: str = "learned",
        library: ctypes.CDLL | None = None,
    ):
        if isinstance(model, (str, Path)):
            model = Path(model).read_bytes()
        if mode not in MODE_CODES:
            raise ValueError(f"unknown mode {mode!r}; use one of {sorted(MODE_CODES)}")
        path = library_path()
        if library is None:
            if path is None:
                raise RuntimeError(
                    "libretrocycles_arena_bridge.so not found; build it with "
                    "cargo rustc -p retrocycles-arena-bridge --lib "
                    "--crate-type cdylib or set C01_BRIDGE_LIB"
                )
            library = ctypes.CDLL(str(path))
        self._lib = library
        self._lib.arena_learned_seat_open.restype = ctypes.c_uint32
        self._lib.arena_learned_seat_open.argtypes = [
            ctypes.POINTER(ctypes.c_uint8),
            ctypes.c_size_t,
            ctypes.POINTER(_SeatConfig),
            ctypes.POINTER(ctypes.c_void_p),
        ]
        self._lib.arena_learned_seat_decide.restype = ctypes.c_uint32
        self._lib.arena_learned_seat_decide.argtypes = [
            ctypes.c_void_p,
            ctypes.POINTER(_ArenaObservation),
            ctypes.c_double,
            ctypes.POINTER(_SeatDecision),
        ]
        self._lib.arena_learned_seat_stats.restype = ctypes.c_uint32
        self._lib.arena_learned_seat_stats.argtypes = [
            ctypes.c_void_p,
            ctypes.POINTER(_SeatStats),
        ]
        self._lib.arena_learned_seat_set_mode.restype = ctypes.c_uint32
        self._lib.arena_learned_seat_set_mode.argtypes = [ctypes.c_void_p, ctypes.c_uint32]
        self._lib.arena_learned_seat_close.restype = None
        self._lib.arena_learned_seat_close.argtypes = [ctypes.c_void_p]

        self._blob = None
        if model:
            self._blob = (ctypes.c_uint8 * len(model)).from_buffer_copy(model)
        config = _SeatConfig(
            version=1,
            size=ctypes.sizeof(_SeatConfig),
            mode=MODE_CODES[mode],
            reserved=0,
        )
        handle = ctypes.c_void_p()
        status = self._lib.arena_learned_seat_open(
            self._blob if self._blob is not None else None,
            len(model) if model else 0,
            ctypes.byref(config),
            ctypes.byref(handle),
        )
        if status != OK:
            raise RuntimeError(
                f"arena_learned_seat_open failed ({status}): "
                f"{STATUS_TEXT.get(status, 'unknown')}"
            )
        self._handle = handle
        self._players = (_ArenaObservationPlayer * C01_SIM_MAX_CYCLES)()
        self._observation = _ArenaObservation()
        self._decision = _SeatDecision()

    def __enter__(self) -> "RustLearnedSeat":
        return self

    def __exit__(self, *exc_info) -> None:
        self.close()

    def set_mode(self, mode: str) -> None:
        status = self._lib.arena_learned_seat_set_mode(self._handle, MODE_CODES[mode])
        if status != OK:
            raise RuntimeError(
                f"arena_learned_seat_set_mode failed ({status}): "
                f"{STATUS_TEXT.get(status, 'unknown')}"
            )

    def stats(self) -> dict:
        stats = _SeatStats()
        status = self._lib.arena_learned_seat_stats(self._handle, ctypes.byref(stats))
        if status != OK:
            raise RuntimeError(f"arena_learned_seat_stats failed ({status})")
        return {
            "decisions": int(stats.decisions),
            "learned": int(stats.learned),
            "planner": int(stats.planner),
            "encode_failures": int(stats.encode_failures),
            "inference_failures": int(stats.inference_failures),
            "load_failures": int(stats.load_failures),
            "last_fallback": FALLBACK_TEXT.get(int(stats.last_fallback), "unknown"),
            "mode": int(stats.mode),
        }

    def _fill(self, sim: NativeSim, agent: int) -> None:
        snap = sim.snapshot
        walls, total = sim.walls()
        self._observation.abi_version = 2
        self._observation.generation = int(snap.generation)
        self._observation.capture_tick = int(snap.frame)
        self._observation.bounds = snap.bounds
        self._observation.game_state = snap.game_state
        self._observation.walls = ctypes.cast(
            sim.wall_pointer(), ctypes.POINTER(_ArenaWallSegment)
        )
        self._observation.wall_count = len(walls)
        count = int(snap.cycle_count)
        for index in range(count):
            cycle = snap.cycles[index]
            flags = 0
            if cycle.alive:
                flags |= FLAG_ALIVE | FLAG_ACTIVE
            if index == agent:
                flags |= FLAG_LOCAL
            player = self._players[index]
            player.player_id = int(cycle.player_id)
            player.team_id = 0
            player.position = _ArenaCoord(x=float(cycle.x), y=float(cycle.y))
            player.direction = _ArenaCoord(x=float(cycle.dir_x), y=float(cycle.dir_y))
            player.speed = float(cycle.speed)
            player.face_index = 0
            player.flags = flags
            player.round_number = int(snap.game_state.round_number)
            player.last_turn_tick = int(round(float(cycle.last_turn_time) * 1000.0))
        self._observation.players = ctypes.cast(
            self._players, ctypes.POINTER(_ArenaObservationPlayer)
        )
        self._observation.player_count = count

    def decide(self, sim: NativeSim, agent: int, simulation_time: float) -> SeatDecision:
        """Steers `agent`'s cycle from the current native frame."""
        self._fill(sim, agent)
        status = self._lib.arena_learned_seat_decide(
            self._handle,
            ctypes.byref(self._observation),
            float(simulation_time),
            ctypes.byref(self._decision),
        )
        if status != OK:
            raise RuntimeError(
                f"arena_learned_seat_decide failed ({status}): "
                f"{STATUS_TEXT.get(status, 'unknown')}"
            )
        decision = self._decision
        action = int(decision.action) if decision.has_action else None
        return SeatDecision(
            turn=int(decision.turn),
            source=int(decision.source),
            action=action,
            fallback=FALLBACK_TEXT.get(int(decision.reason), "unknown"),
            next_decision_time=float(decision.next_decision_time),
        )

    def close(self) -> None:
        if getattr(self, "_handle", None):
            self._lib.arena_learned_seat_close(self._handle)
            self._handle = None
