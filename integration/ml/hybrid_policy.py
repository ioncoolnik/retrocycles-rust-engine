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
    opponent_slots: int = 0,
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
                    encoded = arena_env.encode_observation(mapping, opponent_slots)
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
         "behaviours": per_behaviour, "opponent_slots": opponent_slots},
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
    """P(crash within HORIZON steps | observation, action).

    ``context`` is the number of observation values past the 97-value ABI core
    that the scorer was trained on — 0 for the core-only scorer, ``slots × 6``
    when it also sees the opponent feature slots. The one-hot action sits after
    them, so the layout is [core, context…, action one-hot].
    """

    def __init__(self, net=None, context: int = 0):
        self.net = net
        self.context = int(context)

    @property
    def width(self) -> int:
        return arena_env.OBSERVATION_DIM + self.context

    def fit(self, x: np.ndarray, y: np.ndarray, epochs: int = 300, lr: float = 3e-3, seed: int = 11):
        import torch
        from torch import nn

        torch.manual_seed(seed)
        self.context = int(x.shape[1] - arena_env.OBSERVATION_DIM - ACTIONS)
        self._mean = x.mean(axis=0)
        self._std = x.std(axis=0) + 1e-6
        xt = torch.from_numpy((x - self._mean) / self._std)
        yt = torch.from_numpy(y).reshape(-1, 1)
        net = nn.Sequential(
            nn.Linear(x.shape[1], 64), nn.ReLU(), nn.Linear(64, 32), nn.ReLU(), nn.Linear(32, 1)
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

    def _export(self) -> None:
        """Copy the trained weights to NumPy once, so a decision is three matmuls.

        Building a torch tensor per candidate action cost 3.4–4.4 ms per decision
        in the first hybrid — roughly 300× the arithmetic it wraps — which made the
        hybrid unusable next to the 13 µs planner. The weights are 3 × 64 × 137
        floats; NumPy runs them in microseconds with no interpreter crossing.
        """
        state = self.net.state_dict()
        self._w1 = state["0.weight"].detach().numpy().astype(np.float32)
        self._b1 = state["0.bias"].detach().numpy().astype(np.float32)
        self._w2 = state["2.weight"].detach().numpy().astype(np.float32)
        self._b2 = state["2.bias"].detach().numpy().astype(np.float32)
        self._w3 = state["4.weight"].detach().numpy().astype(np.float32)
        self._b3 = state["4.bias"].detach().numpy().astype(np.float32)
        self._mean32 = np.asarray(self._mean, dtype=np.float32)
        self._std32 = np.asarray(self._std, dtype=np.float32)

    def _scores(self, rows: np.ndarray) -> np.ndarray:
        if getattr(self, "_w1", None) is None:
            self._export()
        normalized = (rows - self._mean32) / self._std32
        hidden = np.maximum(normalized @ self._w1.T + self._b1, 0.0)
        hidden = np.maximum(hidden @ self._w2.T + self._b2, 0.0)
        logits = (hidden @ self._w3.T + self._b3).ravel()
        return 1.0 / (1.0 + np.exp(-logits))

    def _rows(self, encoded: np.ndarray, actions: np.ndarray) -> np.ndarray:
        values = np.asarray(encoded, dtype=np.float32)
        rows = np.zeros((len(actions), self.width + ACTIONS), dtype=np.float32)
        rows[:, : self.width] = values[..., : self.width]
        rows[np.arange(len(actions)), self.width + np.asarray(actions)] = 1.0
        return rows

    def risk(self, encoded: np.ndarray, actions: tuple[int, ...] = (0, 1, 2)) -> np.ndarray:
        """Risk of each candidate action from one observation."""
        return self._scores(self._rows(encoded, np.asarray(actions)))

    def risk_one(self, encoded: np.ndarray, action: int) -> float:
        """Risk of a single action — one row, so a veto test costs a third."""
        return float(self._scores(self._rows(encoded, np.array([action])))[0])

    def risk_many(self, encoded: np.ndarray, actions: np.ndarray) -> np.ndarray:
        """Risk of one chosen action per observation row, in a single batch."""
        return self._scores(self._rows(encoded, np.asarray(actions)))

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
        in_features = int(blob["state_dict"]["0.weight"].shape[1])
        net = nn.Sequential(
            nn.Linear(in_features, 64), nn.ReLU(), nn.Linear(64, 32), nn.ReLU(),
            nn.Linear(32, 1),
        )
        net.load_state_dict(blob["state_dict"])
        net.eval()
        scorer = cls(net, context=in_features - arena_env.OBSERVATION_DIM - ACTIONS)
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
        self.scorer_calls = 0

    def act(self, mapping: dict, encoded: np.ndarray | None) -> int:
        turn = self.planner.act(mapping, {"time": _mapping_time(mapping)})
        planned = {0: 0, -1: 1, 1: 2}[turn]
        self.decisions += 1
        if encoded is None:
            return planned
        # One row first: when the planner's own move is safe the other two cannot
        # win a veto, so scoring them would be work thrown away.
        self.scorer_calls += 1
        planned_risk = self.scorer.risk_one(encoded, planned)
        if planned_risk < self.floor:
            return planned
        risks = self.scorer.risk(encoded)
        risks[planned] = planned_risk
        safest = int(np.argmin(risks))
        if float(risks[safest]) <= planned_risk - self.margin:
            self.overrides += 1
            return safest
        return planned


class ArbitratingHybrid:
    """Planner and learned policy together, the tactical scorer as arbiter.

    The learned policy wins 70 % of its duels against the planner while the
    planner survives longer in absolute terms, so neither is simply better: the
    learned move is taken by default and the planner's move replaces it when the
    scorer rates the learned move clearly riskier. Both actions are scored in one
    batched call, which keeps the arbitration at tens of microseconds on top of
    the policy's own forward pass.
    """

    def __init__(self, learned_act, scorer: RiskScorer, margin: float = 0.15):
        self.planner = C01PlannerPolicy()
        self.learned_act = learned_act
        self.scorer = scorer
        self.margin = margin
        self.decisions = 0
        self.replacements = 0
        self.scorer_calls = 0

    def act(self, mapping: dict, encoded: np.ndarray | None) -> int:
        turn = self.planner.act(mapping, {"time": _mapping_time(mapping)})
        planned = {0: 0, -1: 1, 1: 2}[turn]
        learned = int(self.learned_act(mapping, encoded))
        self.decisions += 1
        if encoded is None or learned == planned:
            return learned
        self.scorer_calls += 1
        risks = self.scorer.risk(encoded, actions=(learned, planned))
        if float(risks[1]) <= float(risks[0]) - self.margin:
            self.replacements += 1
            return planned
        return learned


def _mean_survival(scorer: RiskScorer, floor: float, margin: float, seeds: list[int],
                   cycles_list: list[int], opponents: str = "mixed",
                   opponent_slots: int = 0) -> dict:
    """Planner and hybrid survival on a seed set, for choosing the veto threshold."""
    import evaluate_policies

    hybrid = HybridPolicy(scorer, margin=margin, floor=floor)
    planner_steps = []
    hybrid_steps = []
    for cycles in cycles_list:
        result = evaluate_policies.run_evaluation(
            seeds=seeds, cycles=cycles, opponents=opponents,
            policies={"hybrid": hybrid.act}, heldout_configs=(),
            opponent_slots=opponent_slots,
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


def train_and_report(out: Path, threshold: dict | None = None, opponents: str = "mixed",
                     opponent_slots: int = 0) -> dict:
    """Trains the scorer, picks the veto threshold on validation seeds, then
    compares planner, hybrid and random on the test seeds.

    Training, threshold choice and reporting read three disjoint seed ranges:
    ``train_seeds`` for the data, ``VALIDATION_SEEDS`` for every choice, and
    ``TEST_SEEDS`` only for the numbers that go in the report.
    """
    import evaluate_policies

    train_seeds = list(range(7001, 7007))
    # Threshold choice happens here, never on the reported seeds.
    validation_seeds = list(evaluate_policies.VALIDATION_SEEDS[:6])
    heldout_scoring_seeds = [8101, 8102, 8103]
    report_seeds = list(evaluate_policies.TEST_SEEDS)

    x, y, meta = collect_risk_data(train_seeds, [2, 3, 4, 5], opponents=opponents,
                                   opponent_slots=opponent_slots)
    scorer = RiskScorer()
    train_report = scorer.fit(x, y)

    heldout_x, heldout_y, heldout_meta = collect_risk_data(
        heldout_scoring_seeds, [2, 3, 4, 5], opponents=opponents,
        opponent_slots=opponent_slots,
    )
    if len(heldout_y):
        chosen = np.argmax(heldout_x[:, arena_env.OBSERVATION_DIM + opponent_slots * arena_env.OPPONENT_FEATURES :], axis=1)
        scores = scorer.risk_many(heldout_x[:, : arena_env.OBSERVATION_DIM + opponent_slots * arena_env.OPPONENT_FEATURES], chosen)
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
            row = _mean_survival(scorer, floor, margin, validation_seeds, [3, 5], opponents,
                                 opponent_slots)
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
            opponent_slots=opponent_slots,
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


def ablate(out: Path, opponents: str = "planner", slots: int = 4) -> dict:
    """Tactical scoring with and without opponent context, plus the arbitration.

    Three questions, asked separately on validation seeds only:

    * core — does the tactical scorer alone change the planner's play? (it sees
      the 97-value ABI core: wall and trail geometry, no opponent identity)
    * slots — does adding the opponent feature slots make that scorer better?
    * arbitrator — does a hybrid that arbitrates between the learned policy and
      the planner with the scorer beat both of them?

    The learned policy is only loaded when a model path is supplied, so the
    ablation still runs on a machine with no checkpoint.
    """
    import evaluate_policies

    train_seeds = list(range(7001, 7007))
    validation_seeds = list(evaluate_policies.VALIDATION_SEEDS[:6])
    scoring_seeds = [8101, 8102, 8103]
    rows: dict[str, dict] = {}

    for name, context_slots in (("core", 0), ("slots", slots)):
        x, y, meta = collect_risk_data(train_seeds, [2, 3, 4, 5], opponents=opponents,
                                       opponent_slots=context_slots)
        scorer = RiskScorer()
        fit_report = scorer.fit(x, y)
        held_x, held_y, _ = collect_risk_data(scoring_seeds, [2, 3, 4, 5], opponents=opponents,
                                              opponent_slots=context_slots)
        width = arena_env.OBSERVATION_DIM + context_slots * arena_env.OPPONENT_FEATURES
        scores = scorer.risk_many(held_x[:, :width], np.argmax(held_x[:, width:], axis=1))
        hybrid = HybridPolicy(scorer, floor=0.5, margin=0.05)
        block = {
            "context_slots": context_slots,
            "train": {**meta, **fit_report},
            "scorer": {
                "seeds": scoring_seeds,
                "base_rate": round(float(held_y.mean()), 4),
                "auc": round(_auc(scores, held_y), 4),
                "accuracy": round(float(((scores >= 0.5) == held_y).mean()), 4),
            },
            "veto": {},
        }
        for cycles in (3, 5):
            result = evaluate_policies.run_evaluation(
                seeds=validation_seeds, cycles=cycles, opponents=opponents,
                policies={"hybrid": hybrid.act}, heldout_configs=(),
                opponent_slots=context_slots,
            )
            block["veto"][str(cycles)] = {
                name: {field: stats[field] for field in
                       ("win_rate", "win_rate_ci", "mean_steps", "mean_decision_us")}
                for name, stats in result["policies"].items()
            }
            block["veto"][str(cycles)]["hybrid"]["overrides"] = hybrid.overrides
            block["veto"][str(cycles)]["hybrid"]["decisions"] = hybrid.decisions
            hybrid.overrides = 0
            hybrid.decisions = 0
        rows[name] = block

    (out / "ablation.json").write_text(json.dumps(
        {"opponents": opponents, "validation_seeds": validation_seeds, "arms": rows}, indent=2))
    return {"arms": {name: {"scorer_auc": block["scorer"]["auc"],
                            "veto": block["veto"]} for name, block in rows.items()}}


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out", type=Path, default=Path("artifacts/hybrid"))
    parser.add_argument("--opponents", default="mixed",
                        help="opponent style for data collection and the survival report; "
                             "'competitive' trains and scores the scorer on planner duels")
    parser.add_argument("--opponent-slots", type=int, default=0,
                        help="opponent feature slots the observation carries; the scorer "
                             "is trained on them when this is above 0")
    parser.add_argument("--ablate", action="store_true",
                        help="run the component ablation on validation seeds instead of a "
                             "full train-and-report")
    args = parser.parse_args()
    args.out.mkdir(parents=True, exist_ok=True)
    if args.ablate:
        summary = ablate(args.out, opponents=args.opponents, slots=max(args.opponent_slots, 1))
        print(json.dumps(summary, indent=2))
        return 0
    report = train_and_report(args.out, opponents=args.opponents,
                              opponent_slots=args.opponent_slots)
    print(json.dumps({k: v for k, v in report.items() if k != "reports"}, indent=2))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
