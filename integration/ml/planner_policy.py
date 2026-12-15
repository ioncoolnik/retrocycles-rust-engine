"""ctypes binding for the deterministic Rust planner (``c01_steering``).

The planner used at evaluation time is the real Rust decision logic from
``integration/bridge/src/c01_steering.rs`` compiled as a cdylib and called
through its C ABI (``arena_c01_steering_decide``). Nothing in this module
mirrors or re-implements that logic: if the library is missing, construction
fails.

Build the cdylib from the repository root::

    cargo rustc -p retrocycles-arena-bridge --lib --crate-type cdylib

The binding searches ``$C01_BRIDGE_LIB`` first, then the cargo target
directories of the repository checkout.
"""

from __future__ import annotations

import ctypes
import os
from pathlib import Path
from typing import NamedTuple

TURN_LEFT = -1
TURN_STRAIGHT = 0
TURN_RIGHT = 1


class SteeringDecision(NamedTuple):
    turn: int
    reason: int
    next_decision_time: float


class _SteeringInput(ctypes.Structure):
    _fields_ = [
        ("position", ctypes.c_double * 2),
        ("direction", ctypes.c_double * 2),
        ("centre", ctypes.c_double * 2),
        ("speed", ctypes.c_double),
        ("previous_turn", ctypes.c_int8),
        ("simulation_time", ctypes.c_double),
        ("last_decision_time", ctypes.c_double),
    ]


class _SteeringDecision(ctypes.Structure):
    _fields_ = [
        ("turn", ctypes.c_int8),
        ("reason", ctypes.c_uint32),
        ("next_decision_time", ctypes.c_double),
    ]


assert ctypes.sizeof(_SteeringInput) == 80
assert ctypes.sizeof(_SteeringDecision) == 16

_REASON_NAMES = {
    1: "Unavailable",
    2: "Cadence",
    3: "Centred",
    4: "Deadband",
    5: "HysteresisHold",
    6: "TurnLeft",
    7: "TurnRight",
    8: "ReverseLeft",
    9: "ReverseRight",
}


def library_path() -> Path | None:
    """Locates the bridge cdylib: ``$C01_BRIDGE_LIB``, then cargo targets."""
    override = os.environ.get("C01_BRIDGE_LIB")
    if override:
        path = Path(override)
        return path if path.is_file() else None
    repo_root = Path(__file__).resolve().parents[2]
    target_dirs = [
        repo_root / "integration" / "bridge" / "target",
        repo_root / "target",
    ]
    cargo_target_dir = os.environ.get("CARGO_TARGET_DIR")
    if cargo_target_dir:
        target_dirs.append(Path(cargo_target_dir))
    candidates = [
        target_dir / profile / "libretrocycles_arena_bridge.so"
        for target_dir in target_dirs
        for profile in ("debug", "release")
    ]
    # `make install`-style location next to the module, for packaged builds.
    candidates.append(Path(__file__).resolve().parent / "libretrocycles_arena_bridge.so")
    for candidate in candidates:
        if candidate.is_file():
            return candidate
    return None


class C01PlannerPolicy:
    """The deterministic c01 steering planner over the C ABI.

    The policy steers the local cycle toward a fixed target (the arena centre
    by default) through the same pure decision function the engine call site
    uses. No state is kept beyond the hysteresis inputs the ABI requires.
    """

    def __init__(self, library: ctypes.CDLL | None = None, target: tuple[float, float] | None = None):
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
        self._lib.arena_c01_steering_decide.restype = ctypes.c_uint32
        self._lib.arena_c01_steering_decide.argtypes = [
            ctypes.POINTER(_SteeringInput),
            ctypes.POINTER(_SteeringDecision),
        ]
        self._target = target
        self.previous_turn = TURN_STRAIGHT
        self.last_decision_time = -1.0

    def reset(self) -> None:
        self.previous_turn = TURN_STRAIGHT
        self.last_decision_time = -1.0

    def decide(
        self,
        position: tuple[float, float],
        direction: tuple[float, float],
        speed: float,
        simulation_time: float,
        centre: tuple[float, float] | None = None,
    ) -> SteeringDecision:
        target = self._target if centre is None else centre
        raw = _SteeringInput(
            position=(ctypes.c_double * 2)(*position),
            direction=(ctypes.c_double * 2)(*direction),
            centre=(ctypes.c_double * 2)(*target),
            speed=ctypes.c_double(speed),
            previous_turn=ctypes.c_int8(self.previous_turn),
            simulation_time=ctypes.c_double(simulation_time),
            last_decision_time=ctypes.c_double(self.last_decision_time),
        )
        decision = _SteeringDecision()
        status = int(self._lib.arena_c01_steering_decide(ctypes.byref(raw), ctypes.byref(decision)))
        if status != 0:
            raise RuntimeError(f"arena_c01_steering_decide returned {status}")
        return SteeringDecision(
            turn=int(decision.turn),
            reason=int(decision.reason),
            next_decision_time=float(decision.next_decision_time),
        )

    # -- policy adapter ----------------------------------------------------
    def act(self, observation: dict, info: dict) -> int:
        """Chooses the turn for one decision step of an episode.

        ``observation`` is an ABI-v2 mapping (``arena_native.observation_mapping``)
        and ``info`` the backend's step info carrying the simulation time.
        """
        players = observation["players"]
        local = next(
            (player for player in players if int(player["flags"]) & 0x8),
            None,
        )
        if local is None:
            raise RuntimeError("observation has no local player")
        bounds = observation["bounds"]
        centre = self._target or (
            0.5 * (float(bounds["min"]["x"]) + float(bounds["max"]["x"])),
            0.5 * (float(bounds["min"]["y"]) + float(bounds["max"]["y"])),
        )
        direction = local["direction"]
        heading = (float(direction["x"]) ** 2 + float(direction["y"]) ** 2) ** 0.5
        if heading <= 0.0:
            self.previous_turn = TURN_STRAIGHT
            return TURN_STRAIGHT
        decision = self.decide(
            position=(float(local["position"]["x"]), float(local["position"]["y"])),
            direction=(float(direction["x"]) / heading, float(direction["y"]) / heading),
            speed=float(local["speed"]),
            simulation_time=float(info["time"]),
            centre=centre,
        )
        self.previous_turn = decision.turn
        self.last_decision_time = decision.next_decision_time
        return decision.turn


def reason_name(code: int) -> str:
    return _REASON_NAMES.get(int(code), "Unknown")
