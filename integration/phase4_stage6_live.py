"""Manual three-mode Stage 6 Win32 capture using Phase 3B's validated monitors."""
import argparse
import csv
from datetime import datetime, timezone
import json
import os
from pathlib import Path
import re
import shutil
import statistics
import subprocess
import sys
import uuid

import phase3b_display as base

ROOT = Path(__file__).resolve().parents[1]
STAGE = ROOT / "artifacts/phase4-stage6-validation-msvcrt"
RUNTIME = STAGE / "runtime"
EXE = RUNTIME / "Retrocycles-stage6.exe"
TRIALS = STAGE / "trials"
MODES = {"a": ("disabled", "0", "0"),
         "b": ("spatial", "1", "0"),
         "c": ("territory", "1", "1")}


def configure():
    identity = json.loads((STAGE / "build-identity.json").read_text(encoding="utf-8"))
    expected = identity["executable_sha256"]
    base.require(base.digest(EXE) == expected, "Stage 6 executable hash changed")
    base.OUTPUT = TRIALS
    base.DATA = RUNTIME
    base.EXE = EXE
    base.PINNED = {EXE: expected, base.SEED: base.PINNED[base.SEED],
                   base.REPLAY: base.PINNED[base.REPLAY],
                   base.TOOL: base.PINNED[base.TOOL]}
    base.MODES = {letter: "probe-shadow" for letter in MODES}
    base.MODE_IDS = {"probe-shadow": 2}
    base.RECORDING_EXPECTED = 1
    base.campaign()


def prepare(name, smoke=False):
    base.require(re.fullmatch(r"[abc][1-9]\d*", name), "Use a1, b1, or c1 style ID")
    trial = TRIALS / name
    trial.mkdir(exist_ok=False)
    (trial / "var").mkdir()
    shutil.copyfile(base.SEED, trial / "var/user.cfg")
    base.check_settings(trial / "var/user.cfg")
    label, spatial, territory = MODES[name[0]]
    base.save_json(trial / "trial.json", {
        "trial": name, "mode": "probe-shadow", "condition": label,
        "spatial_shadow": spatial, "spatial_territory": territory,
        "seconds": 20, "recording": 1, "smoke": smoke, "executable": str(EXE),
        "executable_sha256": base.PINNED[EXE],
        "config_sha256": base.PINNED[base.SEED],
        "replay_sha256": base.PINNED[base.REPLAY],
    })
    print(trial)


def launch(trial):
    base.require(not (trial / "launch-start.json").exists(), "Trial already launched; use a fresh ID")
    base.require(not base.ctypes.windll.shell32.IsUserAnAdmin(), "Launch from normal PowerShell")
    settings = base.read_json(trial / "trial.json")
    base.require(base.digest(trial / "var/user.cfg") == base.PINNED[base.SEED], "Settings changed")
    base.save_json(trial / "launch-start.json", {"started": datetime.now(timezone.utc).isoformat()})
    env = {key: value for key, value in os.environ.items()
           if not key.upper().startswith("RETROCYCLES_ARENA_")}
    env.update(SDL_AUDIODRIVER="dummy", RETROCYCLES_ARENA_DIAGNOSTICS="1",
               RETROCYCLES_ARENA_BENCH_MODE="probe-shadow",
               RETROCYCLES_ARENA_BENCH_SECONDS="20",
               RETROCYCLES_ARENA_REPLAY_FILE=str(base.REPLAY),
               RETROCYCLES_ARENA_RECORD="1",
               RETROCYCLES_ARENA_SPATIAL_SHADOW=settings["spatial_shadow"],
               RETROCYCLES_ARENA_SPATIAL_TERRITORY=settings["spatial_territory"])
    command = [str(EXE), "--datadir", str(RUNTIME), "--configdir", str(RUNTIME / "config"),
               "--userdatadir", str(trial)]
    game = subprocess.Popen(command, cwd=RUNTIME, env=env)
    info = base.process_identity(game.pid)
    base.require(str(trial).casefold() in info["CommandLine"].casefold(), "Wrong profile")
    base.save_json(trial / "launch.json", {"process": info, "command": command, **settings})
    if settings.get("smoke"):
        print(f"Game PID {game.pid}. Start Play Game > Local Game NOW; run at least 25 seconds, then close normally. No READY prompt is used for smoke checks.")
    else:
        print(f"Game PID {game.pid}. DO NOT START LOCAL GAME. Return to administrator PowerShell and wait for READY; only then start the match.")


def spatial_metrics(trial):
    path = trial / "var/arena-shadow.csv.spatial.csv"
    enabled = MODES[trial.name[0]][1] == "1"
    base.require(path.exists() == enabled, "Spatial log presence disagrees with condition")
    if not enabled:
        return {"spatial_rows": 0, "spatial_drops": 0}
    with path.open(encoding="utf-8", newline="") as source:
        head = source.readline()
        rows = list(csv.DictReader(source))
    base.require(head.startswith("# spatial_shadow=1 dropped="), "Invalid spatial log header")
    drops = int(re.search(r"dropped=(\d+)", head).group(1))
    completed = [r for r in rows if r["allocation_measured"] == "1"]
    base.require(completed,
                 "Allocation profiler missing or no worker results")
    metrics = {"spatial_rows": len(completed), "spatial_drops": drops,
               "spatial_statuses": dict(base.Counter(r["status"] for r in completed)),
               "submission_statuses": dict(base.Counter(r["status"] for r in rows if r["allocation_measured"] == "0")),
               "territory_statuses": dict(base.Counter(r["territory"] for r in completed))}
    for field in ("copy_us", "enqueue_us"):
        values = [float(r[field]) for r in rows if r["status"] == "queued"]
        base.require(values, f"No {field} samples")
        metrics[f"{field}_median"] = statistics.median(values)
    for field in ("worker_us", "age_us", "allocations", "allocated_bytes", "peak_live_bytes"):
        values = [float(r[field]) for r in completed]
        metrics[f"{field}_median"] = statistics.median(values)
        metrics[f"{field}_p95"] = base.percentiles(values)["p95"]
    return metrics


def analyze():
    results = []
    pending = []
    for trial in sorted(TRIALS.iterdir()):
        if not trial.is_dir() or not re.fullmatch(r"[abc][1-9]\d*", trial.name):
            continue
        if not (trial / "launch-start.json").exists():
            pending.append(trial.name)
            continue
        settings = base.read_json(trial / "trial.json")
        if settings.get("smoke"):
            try:
                cpu = base.fields(trial / "var/arena-capture.txt")
                with (trial / "var/arena-shadow.csv").open(encoding="utf-8") as source:
                    shadow = base.fields_from_line(source.readline())
                base.require(cpu["benchmark_mode"] == "2" and cpu["benchmark_error"] == "0"
                             and int(cpu["accepted"]) > 0 and float(cpu["benchmark_window_s"]) >= 19.8
                             and int(shadow["processed"]) > 0 and shadow["dropped"] == "0",
                             "Incomplete smoke match or planner work")
                row = {"trial": trial.name, "condition": "smoke", "status": "pass",
                       "planner_checksum": shadow["decision_checksum"],
                       "accepted": int(cpu["accepted"])}
            except (OSError, ValueError, KeyError, TypeError) as error:
                row = {"trial": trial.name, "condition": "smoke", "status": f"fail: {error}"}
            results.append(row)
            continue
        try:
            meta_path = trial / "presentmon/metadata.json"
            if meta_path.exists():
                meta = base.read_json(meta_path)
                base.require(not meta.get("error"), f"Capture failed: {meta['error']}")
            row = base.analyze_trial(trial)
            row.update(spatial_metrics(trial))
            with (trial / "var/arena-shadow.csv").open(encoding="utf-8") as source:
                shadow = base.fields_from_line(source.readline())
                planner_rows = list(csv.DictReader(source))
            plan_times = [float(item["plan_us"]) for item in planner_rows]
            base.require(plan_times and len(plan_times) == int(shadow["processed"]),
                         "Planner timing rows do not match processed count")
            row.update(condition=MODES[trial.name[0]][0],
                       planner_checksum=shadow["decision_checksum"],
                       planner_processed=int(shadow["processed"]),
                       planner_plan_us_median=base.percentiles(plan_times)["median"],
                       planner_plan_us_p95=base.percentiles(plan_times)["p95"],
                       planner_plan_us_p99=base.percentiles(plan_times)["p99"],
                       status="pass")
        except (OSError, ValueError, KeyError, TypeError, ArithmeticError, csv.Error) as error:
            row = {"trial": trial.name, "condition": MODES[trial.name[0]][0],
                   "status": f"fail: {error}"}
        results.append(row)
    report = STAGE / "reports" / (datetime.now().strftime("%Y%m%d-%H%M%S")
                                    + "-" + uuid.uuid4().hex[:8])
    report.mkdir(parents=True, exist_ok=False)
    base.save_json(report / "trials.json", results)
    print(report)
    print(json.dumps({"accepted": dict(base.Counter(r["condition"] for r in results if r["status"] == "pass")),
                      "rejected": [r["trial"] for r in results if r["status"] != "pass"],
                      "pending": pending}))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("stage", choices=("prepare", "arm", "launch", "analyze"))
    parser.add_argument("trial", nargs="?")
    parser.add_argument("--smoke", action="store_true", help="Prepare an uncaptured match smoke check")
    args = parser.parse_args()
    configure()
    if args.stage == "analyze":
        analyze()
        return
    base.require(args.trial is not None, "Trial ID required")
    base.require(not args.smoke or args.stage == "prepare", "--smoke applies only to prepare")
    base.require(re.fullmatch(r"[abc][1-9]\d*", args.trial), "Invalid trial ID")
    trial = TRIALS / args.trial
    if args.stage == "prepare": prepare(args.trial, smoke=args.smoke)
    elif args.stage == "arm": base.capture(trial, prelaunch=True)
    else: launch(trial)


if __name__ == "__main__":
    try: main()
    except (OSError, ValueError, KeyError) as error: sys.exit(str(error))
