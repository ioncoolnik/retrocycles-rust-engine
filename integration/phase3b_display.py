"""Prepare, manually run, and audit Phase 3B paired Windows display trials."""
import argparse
from collections import Counter
import csv
import ctypes
from ctypes import wintypes
from datetime import datetime, timezone
from decimal import Decimal
import hashlib
import json
import math
import os
from pathlib import Path
import re
import shutil
import statistics
import subprocess
import sys
import time
import uuid

from summarize_phase3b import fields, fields_from_line

ROOT = Path(__file__).resolve().parents[1]
OUTPUT = ROOT / "artifacts/phase3b-display-trials"
DATA = ROOT / "artifacts/live-capture"
EXE = DATA / "Retrocycles-phase3b5-wallclock.exe"
SEED = ROOT / "artifacts/phase3b-trials/a2/var/user.cfg"
REPLAY = ROOT / "artifacts/phase3a-live-profile/var/arena-shadow.csv.replay"
TOOL = ROOT / ("artifacts/phase3b-final/presentation-raw/"
               "wpr-gpu-20261203-064950-pid25436/analysis/PresentMon-2.6.0-x64.exe")
PINNED = {
    EXE: "43E51964F531906DB2CA63E70EE96985EB15BEA9FB0F7C5C7C92D0125A8357E9",
    SEED: "572CB627ED79E38E1B84278F09B7ED613B2C7D8410A0E8DD1AECA917041A6ADF",
    REPLAY: "47AC91E8AFA228F0E853FC2EF102D6EAF9C983291566CDCA68E6A168294C2AF7",
    TOOL: "B2A706BC6AD475749E3B7E3409263AA1E6906D45BDCF993F6DBC0F660188F1AF",
}
MODES = {"a": "capture-only", "b": "replay-shadow", "c": "probe-shadow"}
MODE_IDS = {mode: i for i, mode in enumerate(MODES.values())}
RECORDING_EXPECTED = 0
ORDER = "a1 b1 c1 b2 c2 a2 c3 a3 b3".split()
PRESENTMON_OPTIONS = [
    "--timed", "45", "--terminate_after_timed", "--no_console_stats",
    "--v1_metrics", "--date_time",
]
SETTINGS = {
    "ARMAGETRON_WINDOWSIZE_W": "640", "ARMAGETRON_WINDOWSIZE_H": "480",
    "ARMAGETRON_VSYNC": "1", "FULLSCREEN": "0", "SWAP_MODE": "1",
    "MAX_FPS": "360", "KEEP_WINDOW_ACTIVE": "1",
}
EPOCH = datetime(1970, 1, 1, tzinfo=timezone.utc)
NS = 1_000_000_000


def require(condition, message):
    if not condition:
        raise ValueError(message)


def digest(path):
    with path.open("rb") as source:
        return hashlib.file_digest(source, "sha256").hexdigest().upper()


def read_json(path):
    return json.loads(path.read_text(encoding="utf-8-sig"))


def save_json(path, value):
    with path.open("x", encoding="utf-8") as output:
        json.dump(value, output, indent=2)
        output.write("\n")


def read_csv(path):
    with path.open(encoding="utf-8-sig", newline="") as source:
        return list(csv.DictReader(source))


def save_csv(path, rows, columns):
    with path.open("x", encoding="utf-8", newline="") as output:
        writer = csv.DictWriter(output, fieldnames=columns)
        writer.writeheader()
        writer.writerows(rows)


def runtime_hashes():
    paths = list(DATA.glob("*.dll"))
    for name in ("config", "language", "models", "resource", "resources", "sound", "textures"):
        files = sorted(p for p in (DATA / name).rglob("*") if p.is_file())
        require(files, f"Missing runtime folder or files: {name}")
        paths.extend(files)
    require(all((DATA / name).is_file() for name in
                ("SDL.dll", "SDL_image.dll", "SDL_mixer.dll", "libxml2.dll", "libpng13.dll",
                 "jpeg.dll", "zlib1.dll", "iconv.dll")), "Missing required runtime DLL")
    return {p.relative_to(DATA).as_posix(): digest(p) for p in sorted(paths)}


def campaign():
    for path, expected in PINNED.items():
        require(digest(path) == expected, f"SHA-256 mismatch: {path}")
    inputs = {str(path): value for path, value in PINNED.items()}
    inputs["runtime_files"] = runtime_hashes()
    path = OUTPUT / "inputs.json"
    if path.exists():
        require(read_json(path) == inputs, "Campaign runtime or inputs changed")
    else:
        OUTPUT.mkdir(parents=True, exist_ok=True)
        save_json(path, inputs)
    return inputs


def check_settings(path):
    setting = {}
    for line in path.read_text(encoding="utf-8-sig").splitlines():
        pairs = line.split(maxsplit=1)
        if len(pairs) == 2:
            setting[pairs[0]] = pairs[1]
    for key, expected in SETTINGS.items():
        require(setting.get(key) == expected, f"Settings mismatch: {key}={setting.get(key)}")


def prepare(trial_id):
    require(re.fullmatch(r"[abc][1-9]\d*", trial_id), "Trial ID must be a1, b1, c1, etc.")
    trial = OUTPUT / trial_id
    trial.mkdir(exist_ok=False)
    (trial / "var").mkdir()
    shutil.copyfile(SEED, trial / "var/user.cfg")
    check_settings(trial / "var/user.cfg")
    save_json(trial / "trial.json", {
        "trial": trial_id, "mode": MODES[trial_id[0]], "seconds": 20,
        "recording": 0, "executable": str(EXE), "executable_sha256": PINNED[EXE],
        "config_sha256": PINNED[SEED], "replay_sha256": PINNED[REPLAY],
    })
    return trial


def process_identity(pid):
    require(isinstance(pid, int) and pid > 0, "Invalid process ID")
    query = (f"Get-CimInstance Win32_Process -Filter 'ProcessId={pid}' | "
             "Select-Object ProcessId,ExecutablePath,CommandLine,"
             "@{n='Created';e={$_.CreationDate.ToUniversalTime().ToString('o')}} | "
             "ConvertTo-Json -Compress")
    result = subprocess.run(["powershell.exe", "-NoProfile", "-Command", query],
                            check=True, capture_output=True, text=True)
    require(bool(result.stdout.strip()), f"Game PID {pid} is not running")
    info = json.loads(result.stdout)
    require(info["ProcessId"] == pid and bool(info["ExecutablePath"])
            and Path(info["ExecutablePath"]).resolve() == EXE.resolve(),
            f"PID {pid} does not match the expected executable")
    return info


def wait_for_launch(trial, armed_at, timeout=120, interval=0.2):
    deadline = time.monotonic() + timeout
    marker = trial / "launch.json"
    while time.monotonic() < deadline:
        if marker.exists():
            try:
                info = read_json(marker)
            except json.JSONDecodeError:
                time.sleep(interval)
                continue
            require(datetime.fromisoformat(read_json(trial / "launch-start.json")["started"]) >= armed_at,
                    "Stale launch record predates capture arming")
            process = info["process"]
            require(datetime.fromisoformat(process["Created"]) >= armed_at,
                    "Game process predates capture arming")
            require(process_identity(process["ProcessId"]) == process,
                    "Game PID was reused or process identity changed")
            require(Path(process["ExecutablePath"]).resolve() == EXE.resolve()
                    and digest(EXE) == PINNED[EXE], "Diagnostic executable path or SHA-256 changed")
            require(info["executable_sha256"] == PINNED[EXE]
                    and info["trial"] == trial.name, "Launch record identity mismatch")
            return info
        time.sleep(interval)
    raise TimeoutError("Timed out waiting for a fresh game launch")


def launch(trial):
    # This command is invoked manually by the operator in a normal console.
    require(not (trial / "launch-start.json").exists(),
            f"Trial {trial.name} already has a launch attempt. If its original game is still at "
            f"the menu, run capture {trial.name}; otherwise prepare and launch an unused "
            f"{trial.name[0]} trial ID.")
    require(not ctypes.windll.shell32.IsUserAnAdmin(), "Launch from a normal console")
    settings = read_json(trial / "trial.json")
    cfg = trial / "var/user.cfg"
    require(digest(cfg) == PINNED[SEED], "Prepared game configuration changed")
    require(not (trial / "var/arena-capture.txt").exists(), "Trial already contains a CPU log")
    save_json(trial / "launch-start.json", {"started": datetime.now(timezone.utc).isoformat()})
    env = {key: value for key, value in os.environ.items()
           if not key.upper().startswith("RETROCYCLES_ARENA_")}
    env.update(SDL_AUDIODRIVER="dummy", RETROCYCLES_ARENA_DIAGNOSTICS="1",
               RETROCYCLES_ARENA_BENCH_MODE=settings["mode"], RETROCYCLES_ARENA_BENCH_SECONDS="20",
               RETROCYCLES_ARENA_REPLAY_FILE=str(REPLAY), RETROCYCLES_ARENA_RECORD="0")
    command = [str(EXE), "--datadir", str(DATA), "--configdir", str(DATA / "config"),
               "--userdatadir", str(trial)]
    game = subprocess.Popen(command, cwd=DATA, env=env)
    info = process_identity(game.pid)
    require(str(trial).casefold() in info["CommandLine"].casefold(), "Game profile not on command line")
    save_json(trial / "launch.json", {"process": info, "command": command, **settings})
    print(f"Game PID {game.pid}. Open Play Game and leave Local Game selected without starting it.")


def foreground_capture():
    ui = ctypes.windll.user32
    ui.SetProcessDPIAware()
    ui.GetForegroundWindow.restype = wintypes.HWND
    ui.GetWindowThreadProcessId.argtypes = [wintypes.HWND, ctypes.POINTER(wintypes.DWORD)]
    ui.GetClientRect.argtypes = [wintypes.HWND, ctypes.POINTER(wintypes.RECT)]

    def sample():
        window = ui.GetForegroundWindow()
        pid = wintypes.DWORD()
        rect = wintypes.RECT()
        if window:
            ui.GetWindowThreadProcessId(window, ctypes.byref(pid))
            ui.GetClientRect(window, ctypes.byref(rect))
        return time.time_ns(), pid.value, rect.right - rect.left, rect.bottom - rect.top

    return sample


def require_game_menu(trial):
    require(not (trial / "var/arena-capture.txt").exists(),
            "Benchmark ended before monitoring started")
    ladder = trial / "var/ladderlog.txt"
    if ladder.exists():
        require("NEW_ROUND" not in ladder.read_text(encoding="latin1"),
                "Gameplay started before monitoring started")


def ensure_monitor_started(monitor, record_foreground):
    record_foreground()
    time.sleep(0.2)
    record_foreground()
    require(monitor.poll() is None, "PresentMon exited during startup")


def capture(trial, prelaunch=False):
    # This command is invoked manually by the operator in an elevated console.
    require(ctypes.windll.shell32.IsUserAnAdmin(), "Run capture from administrator PowerShell")
    if prelaunch:
        require(not (trial / "launch-start.json").exists()
                and not (trial / "launch.json").exists(),
                "Prelaunch capture requires an unused trial")
    armed_at = datetime.now(timezone.utc)
    if prelaunch:
        print("ARMED - launch the prepared trial from normal PowerShell.", flush=True)
    launch_info = (wait_for_launch(trial, armed_at) if prelaunch
                   else read_json(trial / "launch.json"))
    pid = launch_info["process"]["ProcessId"]
    require(process_identity(pid) == launch_info["process"], "Game process identity changed")
    require(digest(EXE) == PINNED[EXE], "Diagnostic executable SHA-256 changed")
    require(not (trial / "var/arena-capture.txt").exists(), "CPU benchmark already wrote a log")
    require_game_menu(trial)
    run = trial / "presentmon"
    run.mkdir(exist_ok=False)
    target_csv = run / "presents.csv"
    command = [str(TOOL), "--process_id", str(pid), *PRESENTMON_OPTIONS,
               "--output_file", str(target_csv)]
    sample = foreground_capture()
    meta = {"process": launch_info["process"], "executable_sha256": digest(EXE),
            "presentmon_sha256": digest(TOOL), "presentmon_version": "2.6.0", "command": command}
    try:
        with (run / "stdout.txt").open("xb") as stdout, (run / "stderr.txt").open("xb") as stderr, \
                (run / "foreground.csv").open("x", encoding="utf-8", newline="") as foreground:
            writer = csv.writer(foreground)
            writer.writerow(("utc_ns", "pid", "width", "height"))
            def record_foreground():
                writer.writerow(sample())
                foreground.flush()
            record_foreground()
            meta["started"] = datetime.now().astimezone().isoformat()
            with subprocess.Popen(command, cwd=run, stdout=stdout, stderr=stderr,
                                  creationflags=subprocess.CREATE_NO_WINDOW) as pm:
                ensure_monitor_started(pm, record_foreground)
                print("READY - manually select Play Game > Local Game and keep the game focused.",
                      flush=True)
                while pm.poll() is None:
                    record_foreground()
                    time.sleep(0.20)
                record_foreground()
                meta["exit_code"] = pm.returncode
        meta["ended"] = datetime.now().astimezone().isoformat()
        meta["process_at_end"] = process_identity(pid)
        require(meta["exit_code"] == 0, f"PresentMon exited {meta['exit_code']}; see stderr")
        require(target_csv.is_file() and target_csv.stat().st_size > 0, "PresentMon CSV missing or empty")
        meta["csv_sha256"] = digest(target_csv)
    except (OSError, ValueError, subprocess.CalledProcessError) as error:
        meta["error"] = str(error)
        raise
    finally:
        save_json(run / "metadata.json", meta)
    print(f"PresentMon finished for {trial.name}. Close Retrocycles normally now.")


def utc_ns(instant):
    delta = instant.astimezone(timezone.utc) - EPOCH
    return (delta.days * 86400 + delta.seconds) * NS + delta.microseconds * 1000


def csv_utc_ns(value, offset_ns):
    require(re.fullmatch(r"\d{4}-\d{1,2}-\d{1,2} \d{1,2}:\d{2}:\d{2}\.\d{1,9}", value),
            "PresentMon absolute timestamp missing or malformed")
    prefix, fraction = value.split(".")
    calendar = datetime.strptime(prefix, "%Y-%m-%d %H:%M:%S").replace(tzinfo=timezone.utc)
    # The pinned PresentMon double-localizes this QPC-based timestamp, even
    # though its legacy CSV labels the date string "TimeInSeconds".
    return utc_ns(calendar) + int(fraction.ljust(9, "0")) - 2 * offset_ns


def numeric_ms(value):
    if value in ("", "NA", None):
        return None
    result = Decimal(value)
    require(result.is_finite(), "Non-finite display timing")
    return result


def percentiles(samples):
    ordered = sorted(samples)
    require(bool(ordered), "No complete display intervals in the CPU window")
    return {"median": float(statistics.median(ordered)),
            "p95": float(ordered[math.ceil(0.95 * len(ordered)) - 1]),
            "p99": float(ordered[math.ceil(0.99 * len(ordered)) - 1])}


def validate_foreground(path, cpu_start, cpu_end, pid):
    samples = read_csv(path)
    times = [int(row["utc_ns"]) for row in samples]
    require(times and times == sorted(times) and times[0] <= cpu_start < cpu_end <= times[-1],
            "Foreground samples do not bracket the CPU interval")
    in_window = []
    for row, at in zip(samples, times):
        if cpu_start <= at <= cpu_end:
            require(int(row["pid"]) == pid, "Game lost foreground during CPU interval")
            require((row["width"], row["height"]) == ("640", "480"), "Game client area was not 640x480")
            in_window.append(at)
    covered = [cpu_start, *in_window, cpu_end]
    require(max(b - a for a, b in zip(covered, covered[1:])) <= 750_000_000,
            "Foreground sampling gap exceeded 750 ms")
    return len(in_window)


def analyze_presents(rows, pid, exe_name, started, ended, cpu_start, cpu_end):
    require(started.utcoffset() is not None and started.utcoffset() == ended.utcoffset(),
            "Capture time-zone offset is missing or changed")
    expected = {"Application", "ProcessID", "TimeInSeconds", "Dropped", "PresentMode",
                "SwapChainAddress", "msUntilDisplayed", "msBetweenDisplayChange"}
    require(rows and expected <= rows[0].keys(), "Missing PresentMon v1 absolute/drop/display columns")
    offset_ns = int(started.utcoffset().total_seconds()) * NS
    timestamps = []
    intervals = []
    status = Counter({"displayed": 0, "dropped": 0, "unknown": 0})
    modes = Counter()
    chains = set()
    display_timestamps = 0
    for row in rows:
        require(None not in row and all(value is not None for value in row.values()), "Malformed CSV row")
        require(row["ProcessID"] == str(pid) and row["Application"].casefold() == exe_name.casefold(),
                "PresentMon PID or application mismatch")
        call = csv_utc_ns(row["TimeInSeconds"], offset_ns)
        require(not timestamps or call >= timestamps[-1], "PresentMon rows are out of timestamp order")
        timestamps.append(call)
        dropped = row["Dropped"]
        require(dropped in ("0", "1", "", "NA"), "Unrecognized PresentMon Dropped value")
        label = {"0": "displayed", "1": "dropped"}.get(dropped, "unknown")
        if cpu_start <= call <= cpu_end:
            status[label] += 1
            modes[row["PresentMode"]] += 1
            chains.add(row["SwapChainAddress"])
        # Legacy metrics can emit zero timing on rows lacking a sample.
        # Classify status exclusively from Dropped, independently of timing.
        latency = numeric_ms(row["msUntilDisplayed"])
        interval = numeric_ms(row["msBetweenDisplayChange"])
        if label == "displayed" and latency is not None and latency > 0:
            screen = call + latency * 1_000_000
            if cpu_start <= screen <= cpu_end:
                display_timestamps += 1
                if interval is not None and interval > 0 and screen - interval * 1_000_000 >= cpu_start:
                    intervals.append(interval)
    begin = utc_ns(started)
    finish = utc_ns(ended)
    require(begin <= timestamps[0] < timestamps[-1] <= finish
            and timestamps[0] - begin <= 5 * NS and finish - timestamps[-1] <= 5 * NS,
            "Corrected PresentMon timestamps do not match capture boundaries")
    require(timestamps[0] <= cpu_start < cpu_end <= timestamps[-1],
            "PresentMon trace does not cover the full CPU window")
    require(sum(status.values()) > 0 and len(chains) == 1 and intervals,
            "Insufficient target/display samples or multiple swap chains")
    return {"total_presents": len(rows), "presents_inside": sum(status.values()), **status,
            "display_timestamps_inside": display_timestamps, "display_intervals": len(intervals),
            **{f"display_{key}_ms": value for key, value in percentiles(intervals).items()},
            "presentation_modes": json.dumps(modes, sort_keys=True),
            "trace_lead_s": (cpu_start - timestamps[0]) / NS,
            "trace_tail_s": (timestamps[-1] - cpu_end) / NS}


def analyze_trial(trial):
    settings = read_json(trial / "trial.json")
    mode = MODES[trial.name[0]]
    launch_info = read_json(trial / "launch.json")
    run = trial / "presentmon"
    require((run / "metadata.json").is_file(), "Game launched but no completed PresentMon capture metadata exists")
    meta = read_json(run / "metadata.json")
    process = launch_info["process"]
    pid = process["ProcessId"]
    require(settings["trial"] == trial.name and settings["mode"] == mode
            and settings["seconds"] == 20 and settings["recording"] == RECORDING_EXPECTED
            and all(settings.get(key) == launch_info.get(key) for key in settings),
            "Trial and launch configuration mismatch")
    require(settings["config_sha256"] == PINNED[SEED] and settings["replay_sha256"] == PINNED[REPLAY],
            "Unexpected seed or replay hash")
    require(Path(process["ExecutablePath"]).resolve() == EXE.resolve()
            and Path(settings["executable"]).resolve() == EXE.resolve()
            and str(trial).casefold() in process["CommandLine"].casefold()
            and launch_info["command"] == [str(EXE), "--datadir", str(DATA), "--configdir",
                                           str(DATA / "config"), "--userdatadir", str(trial)]
            and process == meta["process"] == meta.get("process_at_end"),
            "Launch/capture process, executable path, creation time, or profile mismatch")
    require(meta["executable_sha256"] == settings["executable_sha256"] == PINNED[EXE]
            and meta["presentmon_sha256"] == PINNED[TOOL] and meta["presentmon_version"] == "2.6.0",
            "Executable or PresentMon identity mismatch")
    require(meta.get("exit_code") == 0 and not meta.get("error"),
            f"PresentMon failed: {meta.get('error') or meta.get('exit_code')}")
    csv_path = run / "presents.csv"
    require(meta["command"] == [str(TOOL), "--process_id", str(pid), *PRESENTMON_OPTIONS,
                                "--output_file", str(csv_path)]
            and meta["csv_sha256"] == digest(csv_path), "Capture command or CSV digest mismatch")
    check_settings(trial / "var/user.cfg")
    cpu_path = trial / "var/arena-capture.txt"
    cpu = fields(cpu_path)
    require(cpu["benchmark_mode"] == str(MODE_IDS[mode]) and cpu["benchmark_error"] == "0"
            and "bounds" in cpu and cpu["rejected"] == "0" and int(cpu["accepted"]) >= 50
            and float(cpu["duration_s"]) >= 18 and int(cpu["swap_calls"]) >= 100,
            "Incomplete CPU capture, unusable match duration, or incorrect benchmark mode")
    probes = int(cpu["probe_samples"])
    require((probes > 0) == (mode == "probe-shadow"), "Native probe counts disagree with mode")
    shadow_path = trial / "var/arena-shadow.csv"
    require(shadow_path.is_file() == (mode != "capture-only"), "Shadow log disagrees with mode")
    if mode != "capture-only":
        with shadow_path.open(encoding="utf-8") as shadow_source:
            shadow = fields_from_line(shadow_source.readline())
            require(shadow["recording"] == str(RECORDING_EXPECTED) and shadow["dropped"] == "0"
                    and shadow["adapter_failures"] == "0" and int(shadow["processed"]) > 0,
                    "Shadow planner log contains recording, failed work or dropped inputs")
        if mode == "replay-shadow":
            require(shadow["processed"] == "229" and shadow["decision_checksum"] == "fa1cec27bebf19f5",
                    "Canonical replay decision count or checksum changed")
    start, end = (int(cpu[f"benchmark_{part}_utc_us"]) * 1000 for part in ("start", "end"))
    window = float(cpu["benchmark_window_s"])
    require(abs((end - start) / NS - 20) <= 0.2 and abs(window - (end - start) / NS) <= 0.05,
            "CPU duration outside 20 ± 0.2 seconds or UTC and monotonic clocks disagree")
    started, ended = (datetime.fromisoformat(meta[part]) for part in ("started", "ended"))
    require(started.tzinfo is not None and ended.tzinfo is not None,
            "Capture metadata lacks absolute times")
    created = datetime.fromisoformat(process["Created"])
    require(created <= started and (ended - started).total_seconds() >= 44.5,
            "Process creation or capture duration disagrees with capture metadata")
    fg_count = validate_foreground(run / "foreground.csv", start, end, pid)
    displayed = analyze_presents(read_csv(csv_path), pid, EXE.name, started, ended, start, end)
    return {"trial": trial.name, "mode": mode, "pid": pid, "cpu_start_utc_ns": start,
            "cpu_end_utc_ns": end, "overlap_s": (end - start) / NS,
            "clock_offset_seconds": int(started.utcoffset().total_seconds()),
            "cpu_window_s": window, "accepted": int(cpu["accepted"]), "generations": int(cpu["generations"]),
            "probe_samples": probes, "foreground_samples": fg_count,
            "cpu_sha256": digest(cpu_path), "presentmon_csv_sha256": meta["csv_sha256"],
            **{f"{family}_{stat}_us": float(cpu[f"{family}_{stat}_us"])
               for family in ("game_loop", "swap_interval", "swap_call") for stat in ("median", "p95", "p99")},
            **displayed}


def independent_checks(trial):
    """Evaluate the three trial gates even when an earlier gate fails."""
    results = {}
    cpu = fields(trial / "var/arena-capture.txt")
    start, end = (int(cpu[f"benchmark_{part}_utc_us"]) * 1000 for part in ("start", "end"))
    meta = read_json(trial / "presentmon/metadata.json")
    pid = meta["process"]["ProcessId"]
    checks = {}
    def capture_validity():
        require(meta["exit_code"] == 0 and not meta.get("error"),
                "PresentMon did not finish cleanly")
        require(meta["process"] == meta["process_at_end"] == read_json(trial / "launch.json")["process"],
                "Captured process identity changed")
        require(Path(meta["process"]["ExecutablePath"]).resolve() == EXE.resolve()
                and meta["executable_sha256"] == PINNED[EXE],
                "Captured diagnostic executable identity changed")
        require(meta["csv_sha256"] == digest(trial / "presentmon/presents.csv"),
                "PresentMon CSV hash mismatch")
        require(cpu["benchmark_error"] == "0" and cpu["rejected"] == "0"
                and abs((end - start) / NS - 20) <= 0.2,
                "CPU capture mode, observations, or 20-second window invalid")
    checks["capture_validity"] = capture_validity
    if trial.name.startswith("b"):
        def workload():
            with (trial / "var/arena-shadow.csv").open(encoding="utf-8") as source:
                shadow = fields_from_line(source.readline())
            require(shadow["dropped"] == "0" and shadow["adapter_failures"] == "0",
                    "Replay queue drops or adapter failures")
            require(shadow["processed"] == "229" and
                    shadow["decision_checksum"] == "fa1cec27bebf19f5",
                    f"Replay processed {shadow['processed']} jobs with checksum "
                    f"{shadow['decision_checksum']}; expected 229/fa1cec27bebf19f5")
        checks["replay_workload"] = workload
    else:
        results["replay_workload"] = "not applicable"

    def overlap():
        started, ended = (datetime.fromisoformat(meta[k]) for k in ("started", "ended"))
        rows = read_csv(trial / "presentmon/presents.csv")
        analyze_presents(rows, pid, EXE.name, started, ended, start, end)
    checks["timestamp_overlap"] = overlap
    checks["foreground_coverage"] = lambda: validate_foreground(
        trial / "presentmon/foreground.csv", start, end, pid)
    for name, check in checks.items():
        try:
            check()
            results[name] = "pass"
        except (OSError, ValueError, KeyError, TypeError, ArithmeticError, csv.Error) as error:
            results[name] = f"fail: {error}"
    return results


def report():
    valid, rejected, pending, diagnostics = [], [], [], []
    for trial in sorted(OUTPUT.iterdir()):
        if not trial.is_dir() or not re.fullmatch(r"[abc][1-9]\d*", trial.name):
            continue
        if not (trial / "launch-start.json").exists():
            pending.append(trial.name)
            continue
        try:
            valid.append(analyze_trial(trial))
            overall = "pass"
        except (OSError, ValueError, KeyError, TypeError, ArithmeticError, csv.Error) as error:
            overall = f"fail: {error}"
        try:
            checks = independent_checks(trial)
        except (OSError, ValueError, KeyError, TypeError, ArithmeticError, csv.Error) as error:
            checks = {name: f"unavailable: {error}" for name in
                      ("capture_validity", "replay_workload", "timestamp_overlap", "foreground_coverage")}
        diagnostics.append({"trial": trial.name, "mode": MODES[trial.name[0]],
                            "overall_validity": overall, **checks})
        reasons = [overall.removeprefix("fail: ")] if overall.startswith("fail:") else []
        reasons.extend(value.removeprefix("fail: ") for value in checks.values()
                       if value.startswith("fail:") and value.removeprefix("fail: ") not in reasons)
        if reasons:
            rejected.append({"trial": trial.name, "mode": MODES[trial.name[0]],
                             "reason": " | ".join(reasons)})
            valid[:] = [row for row in valid if row["trial"] != trial.name]
    summary = []
    for mode in MODES.values():
        trials = [row for row in valid if row["mode"] == mode]
        keys = [key for key in trials[0] if re.search(r"_(median|p95|p99)_(ms|us)$", key)] if trials else []
        for key in keys:
            values = [row[key] for row in trials]
            summary.append({"mode": mode, "trials": len(trials), "metric": key,
                            "median_of_trials": statistics.median(values),
                            "min": min(values), "max": max(values),
                            "stdev": statistics.stdev(values) if len(values) > 1 else None})
    out = OUTPUT / "reports" / f"{datetime.now():%Y%m%d-%H%M%S}-{uuid.uuid4().hex[:8]}"
    out.mkdir(parents=True, exist_ok=False)
    save_csv(out / "valid.csv", valid, list(valid[0]) if valid else ["trial", "mode"])
    save_csv(out / "rejected.csv", rejected, ["trial", "mode", "reason"])
    save_csv(out / "diagnostics.csv", diagnostics,
             ["trial", "mode", "overall_validity", "capture_validity", "replay_workload",
              "timestamp_overlap", "foreground_coverage"])
    save_csv(out / "comparison.csv", summary, ["mode", "trials", "metric", "median_of_trials", "min", "max", "stdev"])
    counts = {mode: sum(row["mode"] == mode for row in valid) for mode in MODES.values()}
    result = {"valid_counts": counts, "rejected_count": len(rejected), "pending": pending,
              "trial_count_gate_passed": all(count >= 3 for count in counts.values())}
    save_json(out / "status.json", result)
    print(json.dumps(result))
    print(out)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("stage", choices=("prepare", "launch", "capture", "arm", "analyze"))
    parser.add_argument("trial", nargs="?")
    args = parser.parse_args()
    try:
        if args.trial is not None:
            require(re.fullmatch(r"[abc][1-9]\d*", args.trial), "Use a valid trial ID, such as a1")
        require(args.stage in ("prepare", "analyze") or args.trial is not None, "Trial ID required")
        require(args.stage != "analyze" or args.trial is None, "Analyze takes no trial ID")
        campaign()
        if args.stage == "prepare":
            trials = [args.trial] if args.trial else ORDER
            require(not any((OUTPUT / name).exists() for name in trials),
                    "A requested trial already exists; use an unused trial ID")
            for name in trials:
                print(prepare(name))
        elif args.stage == "launch":
            launch(OUTPUT / args.trial)
        elif args.stage == "capture":
            capture(OUTPUT / args.trial)
        elif args.stage == "arm":
            capture(OUTPUT / args.trial, prelaunch=True)
        else:
            report()
    except (OSError, ValueError, KeyError, subprocess.CalledProcessError) as error:
        parser.exit(1, f"{error}\n")


if __name__ == "__main__":
    main()
