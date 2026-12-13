"""Validate timed Phase 3B logs and emit traceable trial/comparison CSVs."""

import csv
import json
from pathlib import Path
from statistics import mean, stdev


ROOT = Path(__file__).resolve().parent.parent
TRIALS = ROOT / "artifacts/phase3b-trials"
EXPECTED = {"capture-only": 0, "replay-shadow": 1, "probe-shadow": 2}
FIELDS = (
    "accepted", "rejected", "generations", "steps", "duration_s", "capture_mean_us",
    "validation_mean_us", "game_loop_mean_us", "game_loop_median_us",
    "game_loop_p95_us", "game_loop_p99_us", "game_loop_max_us", "game_loop_intervals",
    "swap_calls", "swap_intervals", "swap_interval_mean_us", "swap_interval_median_us",
    "swap_interval_p95_us", "swap_interval_p99_us", "swap_interval_max_us",
    "swap_call_mean_us", "swap_call_median_us", "swap_call_p95_us", "swap_call_p99_us",
    "swap_call_max_us", "probe_samples", "probe_mean_us", "probe_median_us",
    "probe_p95_us", "probe_p99_us", "probe_max_us", "shadow_finish_us",
    "benchmark_window_s", "benchmark_mode", "benchmark_error",
)


def fields(path):
    data = {}
    for line in path.read_text(encoding="utf-8").splitlines():
        for token in line.split():
            if "=" in token:
                key, value = token.split("=", 1)
                data[key] = value
    return data


def write_csv(path, rows):
    with path.open("w", newline="", encoding="utf-8") as handle:
        writer = csv.DictWriter(handle, fieldnames=rows[0].keys())
        writer.writeheader()
        writer.writerows(rows)


def main():
    valid, rejected = [], []
    reference = None
    for folder in sorted(TRIALS.iterdir()):
        if not folder.is_dir():
            continue
        trial = folder.name
        if trial == "a1":
            continue
        meta_file = folder / "trial.json"
        log_file = folder / "var/arena-capture.txt"
        if not meta_file.exists() or not log_file.exists():
            rejected.append(dict(trial=trial, reason="missing timed trial metadata or log", log=str(log_file)))
            continue
        meta = json.loads(meta_file.read_text(encoding="utf-8"))
        data = fields(log_file)
        reasons = []
        identity = (meta["executable_sha256"], meta["config_sha256"], meta["replay_sha256"])
        if reference is None:
            reference = identity
        if identity != reference:
            reasons.append("executable/config/replay hash mismatch")
        if not meta["log_complete"] or data.get("benchmark_error") != "0":
            reasons.append("incomplete log or benchmark error")
        if int(data.get("benchmark_mode", -1)) != EXPECTED[meta["mode"]]:
            reasons.append("mode mismatch")
        if abs(float(data.get("benchmark_window_s", 0)) - meta["requested_seconds"]) > 0.2:
            reasons.append("measurement window mismatch")
        if int(data.get("rejected", -1)) or int(data.get("accepted", 0)) < 50:
            reasons.append("snapshot failure or insufficient observations")
        if int(data.get("swap_calls", 0)) < 100:
            reasons.append("swap instrumentation inactive")
        probes = int(data.get("probe_samples", -1))
        if (meta["mode"] == "probe-shadow") != (probes > 0):
            reasons.append("probe count inconsistent with mode")
        shadow = folder / "var/arena-shadow.csv"
        record_count = 0
        dropped = 0
        if meta["mode"] != "capture-only":
            if not shadow.exists():
                reasons.append("missing shadow log")
            else:
                with shadow.open(newline="", encoding="utf-8") as handle:
                    header = fields_from_line(next(handle))
                    records = list(csv.DictReader(handle))
                record_count = len(records)
                dropped = int(header.get("dropped", -1))
                if record_count < 50 or dropped < 0:
                    reasons.append("incomplete shadow records")
        if reasons:
            rejected.append(dict(trial=trial, reason="; ".join(reasons), log=str(log_file)))
            continue
        memory = list(csv.DictReader((folder / "memory.csv").open(newline="", encoding="utf-8")))
        private = [int(row["private_bytes"]) for row in memory]
        valid.append(dict(trial=trial, mode=meta["mode"], log=str(log_file),
                          executable_sha256=identity[0], config_sha256=identity[1],
                          replay_sha256=identity[2], shadow_records=record_count,
                          dropped=dropped, private_peak_bytes=max(private),
                          private_mean_bytes=round(mean(private)),
                          probe_total_us=round(probes * float(data["probe_mean_us"]), 3),
                          **{key: data.get(key, "") for key in FIELDS}))
    # These were diagnostic/long runs predating the fixed 20-second window.
    for name, reason in (("a1", "220-second interrupted run; unmatched duration"),
                         ("a1-window", "93.7-second run; swap hook compiled out")):
        old_log = (ROOT / "artifacts/phase3b-a1-window/var/arena-capture.txt"
                   if name == "a1-window" else TRIALS / name / "var/arena-capture.txt")
        rejected.append(dict(trial=name, reason=reason,
                             log=str(old_log)))
    if not valid:
        raise SystemExit("No valid trials")
    write_csv(TRIALS / "valid.csv", valid)
    write_csv(TRIALS / "rejected.csv", rejected)
    comparison = []
    summary_fields = ("game_loop_mean_us", "game_loop_p99_us", "swap_interval_mean_us",
                      "swap_interval_p99_us", "swap_call_mean_us", "swap_call_p99_us",
                      "probe_mean_us", "probe_total_us", "private_peak_bytes")
    for mode in EXPECTED:
        rows = [row for row in valid if row["mode"] == mode]
        entry = dict(mode=mode, trials=len(rows), trial_ids=" ".join(row["trial"] for row in rows))
        for key in summary_fields:
            values = [float(row[key]) for row in rows]
            entry[key + "_mean"] = round(mean(values), 3)
            entry[key + "_min"] = round(min(values), 3)
            entry[key + "_max"] = round(max(values), 3)
            entry[key + "_stdev"] = round(stdev(values), 3) if len(values) > 1 else 0
        comparison.append(entry)
    write_csv(TRIALS / "comparison.csv", comparison)
    print(f"valid={len(valid)} rejected={len(rejected)}")
    for row in comparison:
        print(row["mode"], row["trials"], "loop_us", row["game_loop_mean_us_mean"],
              "swap_interval_us", row["swap_interval_mean_us_mean"],
              "probe_total_us", row["probe_total_us_mean"])


def fields_from_line(line):
    return dict(token.split("=", 1) for token in line.removeprefix("# ").split() if "=" in token)


if __name__ == "__main__":
    main()
