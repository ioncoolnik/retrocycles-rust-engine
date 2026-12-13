"""Summarize fixed-size offline route traces; never infer live-game performance."""
import csv
import pathlib
import re
import sys

TOP = [
    "snapshot_validation_ns", "opponent_tracking_ns", "candidate_generation_ns",
    "escape_analysis_ns", "route_scoring_ns", "ranking_ns", "csv_serialization_ns",
]
DETAIL = [
    "spatial_input_ns", "spatial_index_ns", "free_space_ns", "reachability_ns",
    "territory_ns", "opponent_motion_ns", "opponent_prediction_ns",
    "opponent_threat_ns", "escape_revalidation_ns",
]


def quantile(values, percent):
    return sorted(values)[min(len(values) - 1, len(values) * percent // 100)]


def main(root):
    root = pathlib.Path(root)
    summaries = []
    slow = []
    for path in sorted(root.glob("*-run*.stdout.txt")):
        if not re.fullmatch(r"(?:x64|i686)-run[0-9]+\.stdout\.txt", path.name):
            continue
        text = path.read_text(encoding="utf-8")
        lines = text.splitlines()
        head = next((i for i, line in enumerate(lines) if line.startswith("index,construct_ns,")), None)
        if head is None:
            raise ValueError(f"missing trace header: {path}")
        records = list(csv.DictReader([lines[head], *[line for line in lines[head + 1:] if line[:1].isdigit()]]))
        if len(records) != 2000:
            raise ValueError(f"expected 2000 bounded records: {path} ({len(records)})")
        if [int(row["index"]) for row in records] != list(range(2000)):
            raise ValueError(f"missing or reordered trace index: {path}")
        if len({row["checksum"] for row in records}) != 1:
            raise ValueError(f"decision checksum changed: {path}")
        for row in records:
            row["residual_ns"] = str(max(0, int(row["total_ns"]) - sum(int(row[key]) for key in TOP)))
            if "thread_cpu_ns" in row:
                row["wall_minus_thread_cpu_ns"] = str(max(0, int(row["total_ns"]) - int(row["thread_cpu_ns"])))
        totals = [int(row["total_ns"]) for row in records]
        top_slowest = sorted(records, key=lambda row: int(row["total_ns"]), reverse=True)[:16]
        arch = path.name.split("-")[0]
        name = path.name.removesuffix(".stdout.txt")
        summaries.append({
            "run": name, "arch": arch, "samples": len(records),
            "p50_ns": quantile(totals, 50), "p95_ns": quantile(totals, 95),
            "p99_ns": quantile(totals, 99), "max_ns": max(totals),
            "over_10000us": sum(value > 10_000_000 for value in totals),
            "checksum": records[0]["checksum"],
            "largest_median_top_stage": max(TOP, key=lambda key: quantile([int(row[key]) for row in records], 50)),
        })
        for row in top_slowest:
            data = {"run": name, "arch": arch, "index": row["index"],
                    "total_ns": row["total_ns"], "residual_ns": row["residual_ns"],
                    "largest_top_stage": max(TOP, key=lambda key: int(row[key]))}
            if "thread_cpu_ns" in row:
                data["thread_cpu_ns"] = row["thread_cpu_ns"]
                data["wall_minus_thread_cpu_ns"] = row["wall_minus_thread_cpu_ns"]
            if "thread_cycles" in row:
                data["thread_cycles"] = row["thread_cycles"]
            for key in ("free_space_max_wall_ns", "free_space_max_cpu_ns", "free_space_max_cycles",
                        "reachability_max_wall_ns", "reachability_max_cpu_ns", "reachability_max_cycles"):
                if key in row:
                    data[key] = row[key]
            data.update({key: row[key] for key in TOP + DETAIL})
            data.update({key: row[key] for key in ("construct_ns", "copy_ns", "alloc_calls", "allocated_bytes", "peak_live_bytes")})
            slow.append(data)
    if not summaries:
        raise ValueError("no trace files")
    for filename, rows in (("summary.csv", summaries), ("slow.csv", slow)):
        with (root / filename).open("w", newline="", encoding="utf-8") as out:
            writer = csv.DictWriter(out, fieldnames=list(rows[0]))
            writer.writeheader()
            writer.writerows(rows)
    print(f"validated {len(summaries)} traces; wrote summary.csv and slow.csv")


if __name__ == "__main__":
    if len(sys.argv) != 2:
        raise SystemExit("usage: analyze_route_tail.py TRACE_DIRECTORY")
    main(sys.argv[1])
