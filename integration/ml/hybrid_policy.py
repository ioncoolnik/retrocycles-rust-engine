"""Hybrid policy: the Rust planner, vetoed by a learned tactical scorer.

The planner is a deterministic rule — it steers towards the arena centre — so it
walks into situations it never evaluates: a wall two units off its nose, an
opponent's trail closing from the side. The scorer here learns one narrow
judgement that the rule cannot express: *given this state and this action, will
the cycle crash within the next* ``HORIZON`` *decision steps?* It is trained by
supervised learning on simulator episodes (off-policy: the data comes from an
exploring agent, the label is what happened after the action that was taken).

The hybrid keeps the planner's decision unless the scorer rates the planner's
action as risky and a different action is clearly safer — the planner still
decides what to do, the scorer only decides when not to.

``python hybrid_policy.py --out artifacts/hybrid`` trains the scorer and reports
planner against hybrid on held-out seeds. The module is also a library:
``HybridPolicy.act`` matches the ``(mapping, encoded)`` shape the evaluation
harness expects.
"""

from __future__ import annotations

import argparse
import json
from pathlib import Path

import numpy as np

import arena_env
from arena_native import NativeBackend, NativeSim, SimConfig
from evaluate_policies import _mapping_time
from planner_policy import C01PlannerPolicy

HORIZON = 10
ACTIONS = 3
FEATURES = arena_env.OBSERVATION_DIM + ACTIONS


def collect_risk_data(
    seeds: list[int],
    cycles_list: list[int],
    horizon: int = HORIZON,
    opponents: str = "mixed",
    behaviours: tuple[str, ...] = ("random", "planner", "circler"),
) -> tuple[np.ndarray, np.ndarray, dict]:
    """Episodes labelled by whether the cycle died within ``horizon`` steps.

    The exploring behaviour is rotated over ``behaviours`` because the scorer has
    to judge *the planner's* states: a first version collected random-walk
    episodes only, and it then rated every planner state as risk 0.00 — the
    planner's long smooth lines were outside its training distribution.
    """
    rows: list[np.ndarray] = []
    labels: list[int] = []
    episode_count = 0
    per_behaviour: dict[str, int] = {}
    rng = np.random.default_rng(424242)
    planner = C01PlannerPolicy()
    for cycles in cycles_list:
        for seed in seeds:
            sim = NativeSim(SimConfig(cycle_count=cycles), seed=seed)
            try:
                backend = NativeBackend(sim, agent=0, opponents=opponents)
                mapping, _info = backend.reset(seed=seed)
                behaviour = behaviours[episode_count % len(behaviours)]
                per_behaviour[behaviour] = per_behaviour.get(behaviour, 0) + 1
                observations: list[np.ndarray] = []
                actions: list[int] = []
                death_step = None
                steps = 0
                clock = 0
                while steps < 1200:
                    encoded = arena_env.encode_observation(mapping)
                    if behaviour == "planner":
                        turn = planner.act(mapping, {"time": _mapping_time(mapping)})
                        action = {0: 0, -1: 1, 1: 2}[turn]
                    elif behaviour == "circler":
                        action = 1 if (steps // 10) % 2 == 0 else 2
                    else:
                        action = int(rng.integers(0, ACTIONS))
                    observations.append(encoded)
                    actions.append(action)
                    mapping, _reward, terminated, truncated, _info = backend.step(
                        arena_env.ACTION_TO_TURN[action]
                    )
                    steps += 1
                    clock += 1
                    if terminated or truncated:
                        if terminated:
                            death_step = steps
                        break
                for index, (encoded, action) in enumerate(zip(observations, actions)):
                    label = int(death_step is not None and death_step - index <= horizon)
                    onehot = np.zeros(ACTIONS, dtype=np.float32)
                    onehot[action] = 1.0
                    rows.append(np.concatenate([encoded.astype(np.float32), onehot]))
                    labels.append(label)
                episode_count += 1
            finally:
                sim.close()
    return (
        np.vstack(rows) if rows else np.zeros((0, FEATURES), dtype=np.float32),
        np.asarray(labels, dtype=np.float32),
        {"episodes": episode_count, "samples": len(labels), "horizon": horizon,
         "behaviours": per_behaviour},
    )


def _auc(scores: np.ndarray, labels: np.ndarray) -> float:
    order = np.argsort(scores, kind="mergesort")
    ranks = np.empty(len(scores), dtype=np.float64)
    ranks[order] = np.arange(1, len(scores) + 1, dtype=np.float64)
    positive = labels == 1
    n_pos = int(positive.sum())
    n_neg = int(len(labels) - n_pos)
    if n_pos == 0 or n_neg == 0:
        return float("nan")
    return float((ranks[positive].sum() - n_pos * (n_pos + 1) / 2.0) / (n_pos * n_neg))


class RiskScorer:
    """P(crash within HORIZON steps | observation, action)."""

    def __init__(self, net=None):
        self.net = net

    def fit(self, x: np.ndarray, y: np.ndarray, epochs: int = 300, lr: float = 3e-3, seed: int = 11):
        import torch
        from torch import nn

        torch.manual_seed(seed)
        self._mean = x.mean(axis=0)
        self._std = x.std(axis=0) + 1e-6
        xt = torch.from_numpy((x - self._mean) / self._std)
        yt = torch.from_numpy(y).reshape(-1, 1)
        net = nn.Sequential(
            nn.Linear(FEATURES, 64), nn.ReLU(), nn.Linear(64, 32), nn.ReLU(), nn.Linear(32, 1)
        )
        positive = float(y.sum())
        loss_fn = nn.BCEWithLogitsLoss(
            pos_weight=torch.tensor([(len(y) - positive) / max(positive, 1.0)])
        )
        opt = torch.optim.Adam(net.parameters(), lr=lr)
        for _epoch in range(epochs):
            opt.zero_grad()
            loss = loss_fn(net(xt), yt)
            loss.backward()
            opt.step()
        self.net = net
        with torch.no_grad():
            scores = torch.sigmoid(net(xt)).numpy().ravel()
        predicted = (scores >= 0.5).astype(np.float32)
        return {
            "train_samples": int(len(y)),
            "base_rate": round(float(y.mean()), 4),
            "accuracy": round(float((predicted == y).mean()), 4),
            "auc": round(_auc(scores, y), 4),
            "loss": round(float(loss.item()), 4),
        }

    def risk(self, encoded: np.ndarray, actions: tuple[int, ...] = (0, 1, 2)) -> np.ndarray:
        """Risk of each candidate action from one observation."""
        import torch

        rows = np.zeros((len(actions), FEATURES), dtype=np.float32)
        for slot, action in enumerate(actions):
            rows[slot, : arena_env.OBSERVATION_DIM] = encoded.astype(np.float32)
            rows[slot, arena_env.OBSERVATION_DIM + action] = 1.0
        with torch.no_grad():
            logits = self.net(torch.from_numpy((rows - self._mean) / self._std))
            return torch.sigmoid(logits).numpy().ravel()

    def risk_many(self, encoded: np.ndarray, actions: np.ndarray) -> np.ndarray:
        """Risk of one chosen action per observation row, in a single batch."""
        import torch

        count = len(encoded)
        rows = np.zeros((count, FEATURES), dtype=np.float32)
        rows[:, : arena_env.OBSERVATION_DIM] = np.asarray(encoded, dtype=np.float32)
        rows[np.arange(count), arena_env.OBSERVATION_DIM + np.asarray(actions)] = 1.0
        with torch.no_grad():
            logits = self.net(torch.from_numpy((rows - self._mean) / self._std))
            return torch.sigmoid(logits).numpy().ravel()

    def save(self, path: Path, report: dict) -> None:
        import torch

        path.parent.mkdir(parents=True, exist_ok=True)
        torch.save(
            {"state_dict": self.net.state_dict(), "mean": self._mean, "std": self._std,
             "report": report},
            path,
        )

    @classmethod
    def load(cls, path: Path) -> "RiskScorer":
        import torch
        from torch import nn

        blob = torch.load(path, weights_only=False)
        net = nn.Sequential(
            nn.Linear(FEATURES, 64), nn.ReLU(), nn.Linear(64, 32), nn.ReLU(),
            nn.Linear(32, 1),
        )
        net.load_state_dict(blob["state_dict"])
        net.eval()
        scorer = cls(net)
        scorer._mean, scorer._std = blob["mean"], blob["std"]
        scorer.report = blob.get("report", {})
        return scorer


class HybridPolicy:
    """Planner decisions, overridden when the scorer finds a clearly safer move."""

    def __init__(self, scorer: RiskScorer, margin: float = 0.25, floor: float = 0.5):
        self.planner = C01PlannerPolicy()
        self.scorer = scorer
        self.margin = margin
        self.floor = floor
        self.overrides = 0
        self.decisions = 0

    def act(self, mapping: dict, encoded: np.ndarray | None) -> int:
        turn = self.planner.act(mapping, {"time": _mapping_time(mapping)})
        planned = {0: 0, -1: 1, 1: 2}[turn]
        self.decisions += 1
        if encoded is None:
            return planned
        risks = self.scorer.risk(encoded)
        planned_risk = float(risks[planned])
        safest = int(np.argmin(risks))
        if planned_risk >= self.floor and float(risks[safest]) <= planned_risk - self.margin:
            self.overrides += 1
            return safest
        return planned


def _mean_survival(scorer: RiskScorer, floor: float, margin: float, seeds: list[int],
                   cycles_list: list[int], opponents: str = "mixed") -> dict:
    """Planner and hybrid survival on a seed set, for choosing the veto threshold."""
    import evaluate_policies

    hybrid = HybridPolicy(scorer, margin=margin, floor=floor)
    planner_steps = []
    hybrid_steps = []
    for cycles in cycles_list:
        result = evaluate_policies.run_evaluation(
            seeds=seeds, cycles=cycles, opponents=opponents,
            policies={"hybrid": hybrid.act}, heldout_configs=(),
        )
        planner_steps.append(result["policies"]["planner"]["mean_steps"])
        hybrid_steps.append(result["policies"]["hybrid"]["mean_steps"])
    return {
        "planner_steps": round(float(np.mean(planner_steps)), 2),
        "hybrid_steps": round(float(np.mean(hybrid_steps)), 2),
        "gain_steps": round(float(np.mean(hybrid_steps) - np.mean(planner_steps)), 2),
        "overrides": hybrid.overrides,
        "decisions": hybrid.decisions,
    }


def train_and_report(out: Path, threshold: dict | None = None, opponents: str = "mixed") -> dict:
    """Trains the scorer, picks the veto threshold on validation seeds, then
    compares planner, hybrid and random on seeds no choice ever touched."""
    import evaluate_policies

    train_seeds = list(range(7001, 7007))
    # Threshold choice happens here, never on the reported seeds.
    validation_seeds = [7201, 7202, 7203]
    heldout_scoring_seeds = [8101, 8102, 8103]
    report_seeds = [9001, 9002, 9003, 9004, 9005]

    x, y, meta = collect_risk_data(train_seeds, [2, 3, 4, 5], opponents=opponents)
    scorer = RiskScorer()
    train_report = scorer.fit(x, y)

    heldout_x, heldout_y, heldout_meta = collect_risk_data(
        heldout_scoring_seeds, [2, 3, 4, 5], opponents=opponents
    )
    if len(heldout_y):
        chosen = np.argmax(heldout_x[:, arena_env.OBSERVATION_DIM :], axis=1)
        scores = scorer.risk_many(heldout_x[:, : arena_env.OBSERVATION_DIM], chosen)
        scorer_quality = {
            **heldout_meta,
            "seeds": heldout_scoring_seeds,
            "base_rate": round(float(heldout_y.mean()), 4),
            "accuracy": round(float(((scores >= 0.5) == heldout_y).mean()), 4),
            "auc": round(_auc(scores, heldout_y), 4),
        }
    else:
        scorer_quality = {"samples": 0}

    sweep = []
    for floor in (0.0, 0.2, 0.3, 0.5):
        for margin in (0.001, 0.05, 0.1, 0.2):
            row = _mean_survival(scorer, floor, margin, validation_seeds, [3, 5], opponents)
            row.update({"floor": floor, "margin": margin})
            sweep.append(row)
    best = max(sweep, key=lambda row: (row["gain_steps"], row["hybrid_steps"]))
    chosen_threshold = {"floor": best["floor"], "margin": best["margin"]}

    report = {
        "horizon": HORIZON,
        "train": {**meta, **train_report},
        "scorer_heldout": scorer_quality,
        "threshold_sweep": {
            "validation_seeds": validation_seeds,
            "settings": sweep,
            "chosen": chosen_threshold,
            "rule": "highest survival gain over the planner on the validation seeds",
        },
    }
    scorer.save(out / "risk-scorer.pt", report)

    hybrid = HybridPolicy(scorer, **chosen_threshold)
    results = {}
    matches = {}
    for cycles in (2, 3, 4, 5):
        results[f"cycles{cycles}"] = evaluate_policies.run_evaluation(
            seeds=report_seeds,
            cycles=cycles,
            opponents=opponents,
            policies={"hybrid": hybrid.act},
            heldout_configs=(),
        )
        matches[f"cycles{cycles}"] = {
            "overrides": hybrid.overrides,
            "decisions": hybrid.decisions,
        }
        hybrid.overrides = 0
        hybrid.decisions = 0
    report["matches"] = {
        key: {
            name: {
                field: stats[field]
                for field in (
                    "win_rate", "mean_steps", "mean_territory", "mean_reward",
                    "mean_decision_us", "death_rate", "truncation_rate",
                )
            }
            for name, stats in block.items()
        }
        for key, block in ((k, v["policies"]) for k, v in results.items())
    }
    report["hybrid"] = {**chosen_threshold, "reported_seeds": report_seeds,
                        "override_use": matches}
    (out / "report.json").write_text(json.dumps({**report, "reports": results}, indent=2))
    return report


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out", type=Path, default=Path("artifacts/hybrid"))
    parser.add_argument("--opponents", default="mixed",
                        help="opponent style for data collection and the survival report; "
                             "'competitive' trains and scores the scorer on planner duels")
    args = parser.parse_args()
    report = train_and_report(args.out, opponents=args.opponents)
    print(json.dumps({k: v for k, v in report.items() if k != "reports"}, indent=2))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
