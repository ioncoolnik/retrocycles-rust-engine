"""One-pass held-out evaluation on seeds that no earlier stage ever touched.

The five-seed test report used seeds 9201-9220; training used its own stream and
validation used 8001-8010. This script evaluates the retained checkpoints on a
fresh block, 9301-9320, exactly once, with no re-running and no tuning against
it: the numbers it prints are the reported result whatever they turn out to be.

Usage:
    C01_SIM_LIB=... python eval_fresh_holdout.py [--out artifacts/fresh-holdout-report.json]
"""

from __future__ import annotations

import argparse
import json
from pathlib import Path

from stable_baselines3 import PPO

import evaluate_policies as ep

#: Disjoint from the training stream, VALIDATION_SEEDS and TEST_SEEDS.
FRESH_SEEDS: tuple[int, ...] = tuple(range(9301, 9321))

#: Retained checkpoints from the uniform selection criterion (validation only).
RETAINED = {
    42: "runs/ppo-vision-v1/seed42/best-model.zip",
    77: "runs/ppo-vision-v1/seed77/best-model.zip",
    101: "runs/ppo-vision-v2/seed101/best-model.zip",
    202: "runs/ppo-vision-v2/seed202/best-model.zip",
    303: "runs/ppo-vision-v2/seed303/best-model.zip",
    404: "runs/ppo-varied-v2/best-model.zip",
}


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out", default="artifacts/fresh-holdout-report.json")
    parser.add_argument("--counts", default="2,3,4,5")
    args = parser.parse_args()

    counts = [int(c) for c in args.counts.split(",")]
    report: dict = {
        "seeds": list(FRESH_SEEDS),
        "counts": counts,
        "opponents": "planner",
        "opponent_slots": 4,
        "note": "one-pass held-out evaluation; seeds 9301-9320 never used before",
        "policies": {},
    }

    for cycles in counts:
        block: dict = {}
        # Baselines first: they are model-free, so their numbers do not depend
        # on which checkpoints load.
        baseline = ep.run_evaluation(seeds=FRESH_SEEDS, cycles=cycles, opponents="planner",
                                     opponent_slots=4)
        for name in ("random", "planner"):
            block[name] = baseline["policies"][name]
        for seed, path in sorted(RETAINED.items()):
            model = PPO.load(path)
            episodes = [
                ep._run_episode(cycles, s, ep._learned(model), opponents="planner",
                                opponent_slots=4)
                for s in FRESH_SEEDS
            ]
            block[f"seed{seed}"] = ep.aggregate(episodes)
        report["policies"][f"cycles{cycles}"] = block
        print(f"cycles={cycles} done", flush=True)

    out = Path(args.out)
    out.parent.mkdir(parents=True, exist_ok=True)
    out.write_text(json.dumps(report, indent=1) + "\n")
    print(f"wrote {out}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
