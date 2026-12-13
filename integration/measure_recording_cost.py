"""Run paired, offline recording-cost batches against the canonical replay."""
import argparse
import csv
from datetime import datetime, timezone
import hashlib
import json
from pathlib import Path
import statistics
import subprocess

ROOT = Path(__file__).resolve().parents[1]
DEFAULT_EXE = ROOT / "target/release/recording_cost.exe"
DEFAULT_REPLAY = ROOT / "artifacts/phase3a-live-profile/var/arena-shadow.csv.replay"


def sha256(path):
    with path.open("rb") as source:
        return hashlib.file_digest(source, "sha256").hexdigest().upper()


def parse_metrics(line, mode, repeats):
    values = dict(part.split("=", 1) for part in line.strip().replace("\n", ",").split(","))
    if values["mode"] != mode or int(values["repeats"]) != repeats:
        raise ValueError("benchmark mode or repeat count changed")
    for key in ("repeats", "cpu_us", "wall_us", "finish_cycles", "worker_cycles",
                "allocations", "allocated_bytes",
                "deallocations", "deallocated_bytes", "peak_extra_live_bytes", "log_bytes"):
        values[key] = int(values[key])
        if values[key] < 0:
            raise ValueError(f"negative metric: {key}")
    for key in ("profile_plan_ns", "profile_store_ns", "profile_bookkeeping_ns"):
        if key in values:
            values[key] = int(values[key])
            if values[key] < 0:
                raise ValueError(f"negative metric: {key}")
    return values


def summarize(rows, pairs):
    deltas = []
    for pair in range(pairs):
        matched = {row["mode"]: row for row in rows if row["pair"] == pair}
        if set(matched) != {"off", "on"}:
            raise ValueError(f"incomplete pair {pair}")
        deltas.append({"pair": pair, **{
            key: (matched["on"][key] - matched["off"][key]) / matched["on"]["repeats"]
            for key in ("cpu_us", "wall_us", "finish_cycles", "worker_cycles",
                        "allocations", "allocated_bytes")},
            **{key: (matched["on"][key] - matched["off"][key]) / matched["on"]["repeats"]
               for key in ("profile_plan_ns", "profile_store_ns", "profile_bookkeeping_ns")
               if key in matched["on"] and key in matched["off"]},
            "peak_extra_live_bytes": matched["on"]["peak_extra_live_bytes"]
                                     - matched["off"]["peak_extra_live_bytes"]})
    return deltas


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path, help="new output directory")
    parser.add_argument("--pairs", type=int, default=5)
    parser.add_argument("--repeats", type=int, default=100)
    parser.add_argument("--executable", type=Path, default=DEFAULT_EXE)
    parser.add_argument("--replay", type=Path, default=DEFAULT_REPLAY)
    args = parser.parse_args()
    if args.pairs < 3 or not 1 <= args.repeats <= 100:
        parser.error("require at least three pairs and 1–100 repeats")
    executable, replay = args.executable.resolve(), args.replay.resolve()
    if not executable.is_file() or not replay.is_file():
        parser.error("benchmark executable or replay file is missing")
    if sha256(replay) != "47AC91E8AFA228F0E853FC2EF102D6EAF9C983291566CDCA68E6A168294C2AF7":
        parser.error("canonical replay SHA-256 changed")
    args.output.mkdir(parents=True, exist_ok=False)
    metadata = {"created_utc": datetime.now(timezone.utc).isoformat(),
                "executable": str(executable), "executable_sha256": sha256(executable),
                "replay": str(replay), "replay_sha256": sha256(replay),
                "pairs": args.pairs, "repeats_per_batch": args.repeats}
    (args.output / "metadata.json").write_text(json.dumps(metadata, indent=2) + "\n", encoding="utf-8")
    rows = []
    for pair in range(args.pairs):
        for mode in (("off", "on") if pair % 2 == 0 else ("on", "off")):
            # Equal-length paths avoid counting path formatting differences.
            label = f"p{pair + 1}-{'onx' if mode == 'on' else 'off'}"
            command = [str(executable), str(replay), mode,
                       str((args.output / f"{label}.csv").resolve()), str(args.repeats)]
            result = subprocess.run(command, capture_output=True, text=True)
            (args.output / f"{label}.stdout.txt").write_text(result.stdout, encoding="utf-8")
            (args.output / f"{label}.stderr.txt").write_text(result.stderr, encoding="utf-8")
            if result.returncode:
                raise RuntimeError(f"{label} failed with exit {result.returncode}: {result.stderr}")
            if sha256(executable) != metadata["executable_sha256"] or sha256(replay) != metadata["replay_sha256"]:
                raise RuntimeError(f"{label} executable or replay changed during the run")
            rows.append({"pair": pair, "label": label,
                         **parse_metrics(result.stdout, mode, args.repeats)})
    with (args.output / "metrics.csv").open("x", encoding="utf-8", newline="") as target:
        writer = csv.DictWriter(target, rows[0].keys())
        writer.writeheader()
        writer.writerows(rows)
    deltas = summarize(rows, args.pairs)
    with (args.output / "paired-deltas.csv").open("x", encoding="utf-8", newline="") as target:
        writer = csv.DictWriter(target, deltas[0].keys())
        writer.writeheader()
        writer.writerows(deltas)
    print(json.dumps({key: {"median": statistics.median(row[key] for row in deltas),
                            "min": min(row[key] for row in deltas),
                            "max": max(row[key] for row in deltas)}
                      for key in deltas[0] if key != "pair"}, indent=2))
    print(args.output.resolve())


if __name__ == "__main__":
    main()
