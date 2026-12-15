"""Composite checkpoint selection across all six retained runs.

Declared before running, and validation-only: every number this script reads
comes from seeds 8001-8010 (VALIDATION_SEEDS). The test blocks (9201-9220,
9301-9320) are not touched.

For every candidate checkpoint of every run it plays the 10 validation seeds
against planner opponents at cycle counts 2, 3, 4 and 5, then scores:

    score = 0.40 * mean_c(win_rate_c)                      strength
          + 0.20 * mean_c(steps_c) / S*                    survival (ratio, cap 1)
          + 0.20 * mean_c(territory_c) / T*                territory (ratio, cap 1)
          + 0.20 * (1 - std_i(p_i))                        consistency across seeds

where S* and T* are the maxima of the two mean values over all candidates of
all runs, and p_i is seed i's win fraction across the four counts. Weights were
fixed before the run. The chosen checkpoint per run and overall is the argmax.

Run from integration/ml with C01_SIM_LIB pointing at a built libc01sim.so; the
result is artifacts/composite-selection.json.
"""
import json
import sys
from pathlib import Path

import numpy as np

sys.path.insert(0, str(Path(__file__).resolve().parent))

from stable_baselines3 import PPO

import evaluate_policies as ep

RUNS = {
    42: Path("runs/ppo-vision-v1/seed42"),
    77: Path("runs/ppo-vision-v1/seed77"),
    101: Path("runs/ppo-vision-v2/seed101"),
    202: Path("runs/ppo-vision-v2/seed202"),
    303: Path("runs/ppo-vision-v2/seed303"),
    404: Path("runs/ppo-varied-v2"),
}
COUNTS = (2, 3, 4, 5)
WEIGHTS = {"win": 0.40, "steps": 0.20, "territory": 0.20, "consistency": 0.20}
OUT = Path("artifacts/composite-selection.json")


def candidates(run: Path) -> list[Path]:
    found = sorted(run.glob("checkpoints/rl-model_*.zip")) + [run / "final-model.zip"]
    assert found, f"no checkpoints under {run}"
    return found


def one_batch(model, cycles: int) -> dict:
    result = ep.run_evaluation(
        model=model, seeds=ep.VALIDATION_SEEDS, cycles=cycles,
        opponents="planner", policies=None, opponent_slots=4,
    )
    learned = result["policies"]["learned"]
    return {"episodes": [
        {"seed": e["seed"], "win": 1.0 if e["outcome"] == "win" else 0.0,
         "steps": e["steps"], "territory": e["territory"]}
        for e in learned["episodes"]
    ]}


def score_all(raw: dict) -> tuple[dict, float, float]:
    means = {}
    for run, cands in raw.items():
        for cand, counts in cands.items():
            eps = [e for c in counts.values() for e in c["episodes"]]
            per_seed = {}
            for e in eps:
                per_seed.setdefault(e["seed"], []).append(e["win"])
            p = np.array([np.mean(v) for v in per_seed.values()])
            means[(run, cand)] = {
                "win": float(np.mean([e["win"] for e in eps])),
                "steps": float(np.mean([e["steps"] for e in eps])),
                "territory": float(np.mean([e["territory"] for e in eps])),
                "consistency": float(1.0 - np.std(p)),
            }
    s_star = max(m["steps"] for m in means.values())
    t_star = max(m["territory"] for m in means.values())
    for m in means.values():
        m["score"] = (WEIGHTS["win"] * m["win"]
                      + WEIGHTS["steps"] * min(m["steps"] / s_star, 1.0)
                      + WEIGHTS["territory"] * min(m["territory"] / t_star, 1.0)
                      + WEIGHTS["consistency"] * m["consistency"])
    return means, s_star, t_star


def main() -> int:
    raw = {}
    for seed, run in sorted(RUNS.items()):
        cands = candidates(run)
        print(f"=== run seed {seed}: {len(cands)} candidates", flush=True)
        raw[seed] = {}
        for cand in cands:
            model = PPO.load(cand, device="cpu")
            entry = {}
            for cycles in COUNTS:
                entry[str(cycles)] = one_batch(model, cycles)
                wins = [e["win"] for e in entry[str(cycles)]["episodes"]]
                print(f"  {cand.name} c{cycles} win {np.mean(wins):.2f}", flush=True)
            raw[seed][str(cand.relative_to(run))] = entry

    means, s_star, t_star = score_all(raw)
    report = {
        "seeds": list(ep.VALIDATION_SEEDS), "counts": list(COUNTS),
        "opponents": "planner", "opponent_slots": 4,
        "weights": WEIGHTS, "normalizers": {"steps": s_star, "territory": t_star},
        "runs": {str(s): {c: {cy: v["episodes"] for cy, v in counts.items()}
                          for c, counts in cands.items()}
                 for s, cands in raw.items()},
        "scores": {f"{s}:{c}": m for (s, c), m in means.items()},
        "chosen_per_run": {},
    }
    for s in raw:
        best = max((m["score"], c) for (rs, c), m in means.items() if rs == s)
        report["chosen_per_run"][str(s)] = {"checkpoint": best[1], "score": best[0]}
    overall = max(means.items(), key=lambda kv: kv[1]["score"])
    report["chosen_overall"] = {"run": str(overall[0][0]),
                                "checkpoint": overall[0][1],
                                "score": overall[1]["score"]}
    OUT.write_text(json.dumps(report, indent=2))

    print("\n=== per-run best (validation only) ===")
    for s, ch in report["chosen_per_run"].items():
        print(f"seed {s}: {ch['checkpoint']}  score {ch['score']:.4f}")
    print(f"\nOVERALL: run {report['chosen_overall']['run']} "
          f"{report['chosen_overall']['checkpoint']} score {overall[1]['score']:.4f}")
    print(f"wrote {OUT}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
