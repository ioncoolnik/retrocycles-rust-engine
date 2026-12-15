"""Supervised opponent prediction — a separate component, not a policy.

Task: from what the agent can see at one decision step, predict where a given
opponent will be a few decision steps later, in the agent's frame. It is scored
on its own — mean absolute position error against the constant-velocity baseline
(assume the opponent keeps its heading and speed) — so whether it earns its place
is a number, not an impression.

Why this task: a first attempt predicted "this opponent dies within twelve
steps" and the label was degenerate — zero such events in 9,495 training samples,
because the mixed seats rarely die that fast, so nothing could be learned and the
held-out AUC came out at 0.38. Predicting the trajectory instead is dense (every
live seat at every step is a sample), has a natural baseline, and is what a
tactical scorer actually needs: where the walls are going to be.

Labels come from genuine simulator episodes of :mod:`opponents` seats.

Training: ``python opponent_model.py --out artifacts/opponent-prediction``. The
module is also a library (``OpponentModel``).
"""

from __future__ import annotations

import argparse
import json
from pathlib import Path

import numpy as np

from arena_native import NativeBackend, NativeSim, SimConfig
from opponents import _clearance

#: Decision steps ahead the prediction covers.
HORIZON = 5
#: Seconds per decision step (arena_env.DECISION_PERIOD_S).
STEP_SECONDS = 0.1
#: Features per opponent seat (see :func:`features`).
FEATURES = 8


def _segments(walls):
    return (
        np.asarray(walls["start"]["x"], dtype=np.float64),
        np.asarray(walls["start"]["y"], dtype=np.float64),
        np.asarray(walls["end"]["x"], dtype=np.float64),
        np.asarray(walls["end"]["y"], dtype=np.float64),
    )


def features(snapshot, walls, seat: int, agent: int) -> np.ndarray:
    """One opponent's observable situation, in arena-normalised units."""
    cycle = snapshot.cycles[seat]
    me = snapshot.cycles[agent]
    dx = float(cycle.x) - float(me.x)
    dy = float(cycle.y) - float(me.y)
    distance = float(np.hypot(dx, dy))
    norm = float(np.hypot(cycle.dir_x, cycle.dir_y)) or 1.0
    heading = np.array([float(cycle.dir_x) / norm, float(cycle.dir_y) / norm])

    ax, ay, bx, by = _segments(walls)
    nose = np.array([[float(cycle.x) + heading[0] * 18.0, float(cycle.y) + heading[1] * 18.0]])
    ahead = float(_clearance(nose, ax, ay, bx, by)[0]) if ax.size else 250.0
    here = np.array([[float(cycle.x), float(cycle.y)]])
    near = float(_clearance(here, ax, ay, bx, by)[0]) if ax.size else 250.0

    to_agent = np.array([-dx, -dy])
    to_norm = float(np.hypot(*to_agent)) or 1.0
    facing = float(np.dot(heading, to_agent / to_norm))
    mine = np.array([float(me.dir_x), float(me.dir_y)])
    mine_norm = float(np.hypot(*mine)) or 1.0
    closing = float(np.dot(mine / mine_norm, to_agent / to_norm))

    return np.array(
        [
            dx / 250.0,
            dy / 250.0,
            distance / 250.0,
            facing,
            closing,
            float(cycle.speed) / 30.0,
            min(ahead, 250.0) / 50.0,
            min(near, 250.0) / 50.0,
        ],
        dtype=np.float32,
    )


def _relative(snapshot, seat: int, agent: int) -> tuple[float, float]:
    return (
        float(snapshot.cycles[seat].x) - float(snapshot.cycles[agent].x),
        float(snapshot.cycles[seat].y) - float(snapshot.cycles[agent].y),
    )


def collect(
    seeds: list[int],
    cycles_list: list[int],
    horizon: int = HORIZON,
    opponents: str = "mixed",
    max_steps: int = 600,
) -> tuple[np.ndarray, np.ndarray, np.ndarray, dict]:
    """Plays episodes with a random agent and pairs each step with the future.

    Returns ``(features, targets, baseline)``: the target is the opponent's
    position ``horizon`` steps later relative to the agent, and the baseline is
    the constant-velocity guess from the same state, so both are scored on
    exactly the same pairs.
    """
    rows: list[np.ndarray] = []
    targets: list[np.ndarray] = []
    baseline: list[np.ndarray] = []
    episodes = 0
    rng = np.random.default_rng(20261215)
    for cycles in cycles_list:
        for seed in seeds:
            sim = NativeSim(SimConfig(cycle_count=cycles), seed=seed)
            try:
                backend = NativeBackend(sim, agent=0, opponents=opponents)
                backend.reset(seed=seed)
                snapshot = sim.snapshot
                walls, _total = sim.walls()
                states: list[dict] = []
                steps = 0
                while steps < max_steps:
                    states.append(
                        {
                            "features": {
                                seat: features(snapshot, walls, seat, 0) for seat in range(1, cycles)
                            },
                            "relative": {
                                seat: _relative(snapshot, seat, 0) for seat in range(1, cycles)
                            },
                            "velocity": {
                                seat: (
                                    float(snapshot.cycles[seat].dir_x)
                                    * float(snapshot.cycles[seat].speed)
                                    * STEP_SECONDS,
                                    float(snapshot.cycles[seat].dir_y)
                                    * float(snapshot.cycles[seat].speed)
                                    * STEP_SECONDS,
                                )
                                for seat in range(1, cycles)
                            },
                            "agent_velocity": (
                                float(snapshot.cycles[0].dir_x)
                                * float(snapshot.cycles[0].speed)
                                * STEP_SECONDS,
                                float(snapshot.cycles[0].dir_y)
                                * float(snapshot.cycles[0].speed)
                                * STEP_SECONDS,
                            ),
                            "alive": {
                                seat: bool(snapshot.cycles[seat].alive)
                                for seat in range(1, cycles)
                            },
                        }
                    )
                    _mapping, _reward, terminated, truncated, _info = backend.step(
                        int(rng.integers(-1, 2))
                    )
                    steps += 1
                    snapshot = sim.snapshot
                    walls, _total = sim.walls()
                    if terminated or truncated:
                        break
                for index, state in enumerate(states):
                    later = index + horizon
                    if later >= len(states):
                        break
                    for seat, vector in state["features"].items():
                        if not state["alive"][seat] or not states[later]["alive"][seat]:
                            continue
                        now = state["relative"][seat]
                        future = states[later]["relative"][seat]
                        vx, vy = state["velocity"][seat]
                        ax, ay = state["agent_velocity"]
                        guess = (
                            now[0] + (vx - ax) * horizon,
                            now[1] + (vy - ay) * horizon,
                        )
                        rows.append(vector)
                        targets.append(np.array(future, dtype=np.float32))
                        baseline.append(np.array(guess, dtype=np.float32))
                episodes += 1
            finally:
                sim.close()
    meta = {"episodes": episodes, "samples": len(rows), "horizon_steps": horizon}
    if not rows:
        return (
            np.zeros((0, FEATURES), dtype=np.float32),
            np.zeros((0, 2), dtype=np.float32),
            np.zeros((0, 2), dtype=np.float32),
            meta,
        )
    return np.vstack(rows), np.vstack(targets), np.vstack(baseline), meta


class OpponentModel:
    """Torch MLP over one opponent's situation, predicting its future offset."""

    def __init__(self, net=None):
        self.net = net

    def fit(self, x: np.ndarray, y: np.ndarray, epochs: int = 400, lr: float = 3e-3, seed: int = 7):
        import torch
        from torch import nn

        torch.manual_seed(seed)
        self._mean = x.mean(axis=0)
        self._std = x.std(axis=0) + 1e-6
        self._y_mean = y.mean(axis=0)
        self._y_std = y.std(axis=0) + 1e-6
        xt = torch.from_numpy((x - self._mean) / self._std)
        yt = torch.from_numpy((y - self._y_mean) / self._y_std)
        net = nn.Sequential(
            nn.Linear(FEATURES, 64), nn.ReLU(), nn.Linear(64, 64), nn.ReLU(), nn.Linear(64, 2)
        )
        opt = torch.optim.Adam(net.parameters(), lr=lr)
        loss_fn = nn.MSELoss()
        for _epoch in range(epochs):
            opt.zero_grad()
            loss = loss_fn(net(xt), yt)
            loss.backward()
            opt.step()
        self.net = net
        predicted = self.predict(x)
        return {
            "train_samples": int(len(y)),
            "train_mae": round(float(np.abs(predicted - y).mean()), 4),
            "loss": round(float(loss.item()), 6),
        }

    def predict(self, x: np.ndarray) -> np.ndarray:
        import torch

        with torch.no_grad():
            out = self.net(torch.from_numpy((x - self._mean) / self._std)).numpy()
        return out * self._y_std + self._y_mean

    def save(self, path: Path, report: dict) -> None:
        import torch

        path.parent.mkdir(parents=True, exist_ok=True)
        torch.save(
            {
                "state_dict": self.net.state_dict(),
                "mean": self._mean,
                "std": self._std,
                "y_mean": self._y_mean,
                "y_std": self._y_std,
                "report": report,
            },
            path,
        )

    @classmethod
    def load(cls, path: Path) -> "OpponentModel":
        import torch
        from torch import nn

        blob = torch.load(path, weights_only=False)
        net = nn.Sequential(
            nn.Linear(FEATURES, 64), nn.ReLU(), nn.Linear(64, 64), nn.ReLU(), nn.Linear(64, 2)
        )
        net.load_state_dict(blob["state_dict"])
        net.eval()
        model = cls(net)
        model._mean, model._std = blob["mean"], blob["std"]
        model._y_mean, model._y_std = blob["y_mean"], blob["y_std"]
        model.report = blob.get("report", {})
        return model


def _errors(predicted: np.ndarray, actual: np.ndarray) -> dict:
    distance = np.linalg.norm(predicted - actual, axis=1)
    return {
        "mae_units": round(float(distance.mean()), 4),
        "median_units": round(float(np.median(distance)), 4),
        "within_5_units": round(float((distance <= 5.0).mean()), 4),
        "within_10_units": round(float((distance <= 10.0).mean()), 4),
    }


def train_component(
    out: Path,
    train_seeds: list[int] | None = None,
    test_seeds: list[int] | None = None,
    cycles_list: list[int] | None = None,
    opponents: str = "mixed",
) -> dict:
    """Trains on one seed set and reports on seeds it never saw."""
    train_seeds = train_seeds or list(range(7001, 7007))
    test_seeds = test_seeds or [8001, 8002, 8003]
    cycles_list = cycles_list or [2, 3, 4, 5]

    x_train, y_train, base_train, meta_train = collect(
        train_seeds, cycles_list, opponents=opponents
    )
    x_test, y_test, base_test, meta_test = collect(
        test_seeds, cycles_list, opponents=opponents
    )
    model = OpponentModel()
    train_report = model.fit(x_train, y_train)
    predicted = model.predict(x_test)
    report = {
        "task": f"predict an opponent's position {HORIZON} decision steps ahead",
        "features": FEATURES,
        "opponents": opponents,
        "train": {
            **meta_train,
            **train_report,
            "constant_velocity": _errors(base_train, y_train),
        },
        "test": {
            **meta_test,
            "seeds": test_seeds,
            "learned": _errors(predicted, y_test),
            "constant_velocity": _errors(base_test, y_test),
        },
    }
    learned = report["test"]["learned"]["mae_units"]
    baseline = report["test"]["constant_velocity"]["mae_units"]
    report["test"]["mae_improvement"] = round((baseline - learned) / baseline, 4) if baseline else 0.0
    model.save(out / "opponent-prediction.pt", report)
    (out / "report.json").write_text(json.dumps(report, indent=2))
    return report


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out", type=Path, default=Path("artifacts/opponent-prediction"))
    parser.add_argument("--opponents", default="mixed",
                        help="opponent style the episodes are collected from; 'competitive' "
                             "includes planner-driven seats, the adversary that matters")
    args = parser.parse_args()
    print(json.dumps(train_component(args.out, opponents=args.opponents), indent=2))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
