"""Capture encoder fixtures from real native frames for the Rust port.

Reads real ABI-v2 snapshots out of the headless simulator, encodes each one with
:func:`arena_env.encode_observation` and writes the raw frame plus the expected
vector as hex float32 bit patterns. ``integration/bridge/src/learned_observation.rs``
replays the same frames through its own encoder and asserts bit equality, so a
drift between the two implementations fails a unit test instead of silently
decoding the learned policy's input differently in the game.

The frames are not invented: every one comes from a seeded native episode that
has a planner opponent laying trails, which is what fills the wall block.

Usage::

    C01_SIM_LIB=build/headless/libc01sim.so python capture_encoding_fixtures.py
"""

from __future__ import annotations

import argparse
import struct
from pathlib import Path

import numpy as np

import arena_env
from arena_native import NativeBackend, NativeSim, SimConfig, observation_mapping
from opponents import OpponentSet

#: (seed, cycle_count, arena_size) triples the fixture is drawn from.
CONFIGS = (
    (9101, 2, 100),
    (9102, 3, 100),
    (9201, 5, 100),
    (9202, 2, 60),
    (9301, 4, 100),
    (9302, 3, 60),
)
#: Decision steps at which a frame is captured from each episode.
CAPTURE_STEPS = (4, 12)


def hex_bits(value: float) -> str:
    """Little-endian float32 bit pattern as hex, so Rust can rebuild the value."""
    return f"{struct.unpack('<I', struct.pack('<f', float(value)))[0]:08x}"


def encode_fixture_block(observation: dict) -> list[str]:
    vector = arena_env.encode_observation(observation, arena_env.OPPONENT_SLOTS)
    lines = [
        f"bounds {' '.join(hex_bits(v) for v in (observation['bounds']['min']['x'], observation['bounds']['min']['y'], observation['bounds']['max']['x'], observation['bounds']['max']['y']))}",
        "game {round_number} {round_tick} {game_mode} {alive_players} {total_players} {area}".format(
            area=hex_bits(observation["game_state"]["arena_area"]),
            **{
                key: int(observation["game_state"][key])
                for key in (
                    "round_number",
                    "round_tick",
                    "game_mode",
                    "alive_players",
                    "total_players",
                )
            },
        ),
    ]
    for player in observation["players"]:
        fields = [
            f"player {int(player['player_id'])} {int(player['team_id'])}",
            hex_bits(player["position"]["x"]),
            hex_bits(player["position"]["y"]),
            hex_bits(player["direction"]["x"]),
            hex_bits(player["direction"]["y"]),
            hex_bits(player["speed"]),
            str(int(player["flags"])),
        ]
        lines.append(" ".join(fields))
    for wall in observation["walls"]:
        fields = [
            "wall",
            hex_bits(wall["start"]["x"]),
            hex_bits(wall["start"]["y"]),
            hex_bits(wall["end"]["x"]),
            hex_bits(wall["end"]["y"]),
            hex_bits(wall["height"]),
            str(int(wall["owner_id"])),
        ]
        lines.append(" ".join(fields))
    lines.append("expect " + " ".join(f"{value:08x}" for value in vector.view(np.uint32)))
    return lines


def capture(path: Path) -> int:
    blocks: list[str] = [
        "# Encoder fixtures: real ABI-v2 frames and the vector arena_env produces.",
        "# Captured by integration/ml/capture_encoding_fixtures.py; floats are hex",
        "# float32 bit patterns. Do not edit by hand.",
    ]
    case = 0
    for seed, cycle_count, arena_size in CONFIGS:
        sim = NativeSim(SimConfig(cycle_count=cycle_count, arena_size=arena_size), seed=seed)
        try:
            backend = NativeBackend(sim, agent=0, opponents=None)
            backend.reset(seed=seed)
            opponents = OpponentSet("planner", seats=cycle_count, seed=seed)
            for step in range(max(CAPTURE_STEPS) + 1):
                if step in CAPTURE_STEPS:
                    case += 1
                    observation = observation_mapping(sim, 0)
                    blocks.append(f"# seed {seed} cycles {cycle_count} arena {arena_size} step {step}")
                    blocks.append(f"CASE {case}")
                    blocks.extend(encode_fixture_block(observation))
                snap = sim.snapshot
                if int(snap.cycle_count) == 0 or not snap.cycles[0].alive:
                    break
                walls, _ = sim.walls()
                turns = opponents.turns(snap.cycles, walls, sim)
                sim.step([int(turn) for turn in turns])
        finally:
            sim.close()
    if case == 0:
        raise SystemExit("no frames captured")
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text("\n".join(blocks) + "\n", encoding="utf-8")
    return case


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--out",
        type=Path,
        default=Path(__file__).resolve().parent.parent
        / "bridge"
        / "src"
        / "learned_policy_fixtures"
        / "encoding-seed101.txt",
    )
    arguments = parser.parse_args()
    count = capture(arguments.out)
    print(f"wrote {count} cases to {arguments.out}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
