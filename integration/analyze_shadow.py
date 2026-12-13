"""Summarize shadow plans and compare native game-loop intervals."""

import argparse
from collections import Counter
import csv
import math
from pathlib import Path
from statistics import mean, median


def describe(values):
    values = sorted(values)
    if not values:
        return {}
    return dict(mean=mean(values), median=median(values),
                p95=values[math.ceil(len(values) * .95) - 1],
                p99=values[math.ceil(len(values) * .99) - 1],
                maximum=values[-1])


def fields(line):
    return dict(part.split("=", 1) for part in line.split())


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("shadow", type=Path, help="profile var directory with shadow enabled")
    parser.add_argument("baseline", type=Path, help="capture-only profile var directory")
    args = parser.parse_args()
    with (args.shadow / "arena-shadow.csv").open(newline="", encoding="utf-8") as stream:
        meta = fields(next(stream).removeprefix("# "))
        rows = list(csv.DictReader(stream))
    stats = Counter(row["status"] for row in rows)
    turns = Counter(row["turn"] for row in rows if row["status"] == "ok")
    print("Statuses:", dict(stats))
    print("Proposed turns:", dict(turns))
    accepted = [row for row in rows if row["status"] == "ok"]
    illegal = sum(row["turn"] not in ("-1", "0", "1") or
                  (row["turn"] == "-1" and not int(row["legal_mask"]) & 1) or
                  (row["turn"] == "1" and not int(row["legal_mask"]) & 2)
                  for row in accepted)
    print("Illegal proposals:", illegal, "/", len(accepted))
    print("Decision failures:", len(rows) - len(accepted), "/", len(rows))
    print("Native probe zero clearance (candidate only):",
          sum(float(row[{"0": "front", "-1": "left", "1": "right"}[row["turn"]]]) == 0
              for row in accepted), "/", len(accepted))
    print("Immediate collision and future safety: unknown without native turn execution")
    print("Planning latency (µs):", describe(float(row["plan_us"]) for row in rows
                                                  if row["status"] != "stale"))
    print("Conversion latency (µs):", describe(float(row["conversion_us"]) for row in rows))
    print("End-to-end worker age (µs):", describe(float(row["age_us"]) for row in rows))
    print("Proposals per match wall-clock second:", stats["ok"] / float(meta["duration_s"]))
    print("Queue, adapter and fixed-buffer metadata:", meta)
    for mode, path in (("capture only", args.baseline), ("shadow", args.shadow)):
        capture = fields((path / "arena-capture.txt").read_text().splitlines()[0])
        print(mode, {k: capture[k] for k in ("duration_s", "stale", "probe_mean_us",
                                              "game_loop_mean_us", "game_loop_intervals")})


if __name__ == "__main__":
    main()
