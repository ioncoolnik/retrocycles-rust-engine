"""Validate matched Phase 3B recording trials without altering prior results."""

import csv
import json
from pathlib import Path
from statistics import mean

from summarize_phase3b import fields, fields_from_line, write_csv

ROOT = Path(__file__).resolve().parent.parent / "artifacts/phase3b-final"
METRICS = ("game_loop_mean_us", "game_loop_median_us", "game_loop_p95_us",
           "game_loop_p99_us", "game_loop_max_us", "swap_interval_mean_us",
           "swap_interval_median_us", "swap_interval_p95_us",
           "swap_interval_p99_us", "swap_interval_max_us", "swap_call_mean_us",
           "swap_call_median_us", "swap_call_p95_us", "swap_call_p99_us",
           "swap_call_max_us", "shadow_finish_us")


def main():
    valid, rejected = [], []
    identity = None
    checksum = None
    for folder in sorted((ROOT / "raw").iterdir()):
        if not folder.is_dir():
            continue
        reasons = []
        try:
            meta = json.loads((folder / "trial.json").read_text(encoding="utf-8"))
            data = fields(folder / "var/arena-capture.txt")
            shadow_file = folder / "var/arena-shadow.csv"
            with shadow_file.open(encoding="utf-8", newline="") as handle:
                header = fields_from_line(next(handle))
                records = list(csv.DictReader(handle))
            memory = list(csv.DictReader((folder / "memory.csv").open(encoding="utf-8", newline="")))
            private = [int(row["private_bytes"]) for row in memory if int(row["private_bytes"]) > 10_000_000]
            current_identity = tuple(meta[key] for key in ("executable_sha256", "config_sha256", "replay_sha256"))
            if identity is None:
                identity = current_identity
            if checksum is None:
                checksum = header["decision_checksum"]
            recording = int(meta["recording"])
            if current_identity != identity:
                reasons.append("executable/config/replay hash mismatch")
            if not meta["log_complete"] or data.get("benchmark_error") != "0" or data.get("benchmark_mode") != "1":
                reasons.append("incomplete or wrong benchmark mode")
            if abs(float(data.get("benchmark_window_s", 0)) - 20) > 0.2:
                reasons.append("window differs from 20 seconds")
            if data.get("rejected") != "0" or int(data.get("accepted", 0)) < 200 or data.get("generations") != "2":
                reasons.append("capture failure or mismatched round")
            if data.get("probe_samples") != "0" or int(data.get("swap_calls", 0)) < 100:
                reasons.append("probes active or swap instrumentation inactive")
            if int(header["recording"]) != recording or int(header["processed"]) != 229 or header["decision_checksum"] != checksum:
                reasons.append("recording/planner decision mismatch")
            if header["dropped"] != "0" or header["adapter_failures"] != "0":
                reasons.append("queue drop or adapter failure")
            replay = folder / "var/arena-shadow.csv.replay"
            if len(records) != (229 if recording else 0) or replay.exists() != bool(recording):
                reasons.append("record count or replay file mismatch")
            if len(private) < 20:
                reasons.append("insufficient steady-state private-memory samples")
            if reasons:
                raise ValueError("; ".join(reasons))
            valid.append(dict(trial=folder.name, recording=recording,
                              log=str(folder / "var/arena-capture.txt"),
                              accepted=data["accepted"], processed=header["processed"],
                              decision_checksum=header["decision_checksum"],
                              records=len(records), replay_bytes=replay.stat().st_size if recording else 0,
                              shadow_csv_bytes=shadow_file.stat().st_size,
                              fixed_bytes=header["fixed_bytes"],
                              private_mean_bytes=round(mean(private)),
                              private_peak_bytes=max(private),
                              private_median_bytes=sorted(private)[len(private)//2],
                              **{key: data[key] for key in METRICS}))
        except (OSError, ValueError, KeyError, StopIteration) as error:
            rejected.append(dict(trial=folder.name, reason=str(error), log=str(folder / "var/arena-capture.txt")))
    if valid:
        write_csv(ROOT / "recording-valid.csv", valid)
    write_csv(ROOT / "recording-rejected.csv", rejected or [dict(trial="", reason="none", log="")])
    print(f"valid={len(valid)} rejected={len(rejected)}")
    for recording in (0, 1):
        rows = [row for row in valid if row["recording"] == recording]
        if rows:
            print(f"recording={recording} trials={len(rows)} loop_mean_us={mean(float(r['game_loop_mean_us']) for r in rows):.2f} private_mean_bytes={mean(r['private_mean_bytes'] for r in rows):.0f}")
    if len(valid) != 6 or rejected:
        raise SystemExit("Expected six valid matched trials")


if __name__ == "__main__":
    main()
