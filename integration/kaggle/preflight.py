#!/usr/bin/env python3
"""Read-only Kaggle readiness checks; never trains or creates datasets."""

from __future__ import annotations

import argparse
import importlib.util
import json
import os
from pathlib import Path
import platform
import shutil
import subprocess
import sys
from typing import Any


def memory_bytes() -> int | None:
    """Best-effort physical RAM total, without optional packages."""
    if sys.platform.startswith("linux"):
        try:
            for line in Path("/proc/meminfo").read_text().splitlines():
                if line.startswith("MemTotal:"):
                    return int(line.split()[1]) * 1024
        except (OSError, ValueError, IndexError):
            return None
    if os.name == "nt":
        try:
            import ctypes

            class MemoryStatus(ctypes.Structure):
                _fields_ = [
                    ("length", ctypes.c_ulong),
                    ("memory_load", ctypes.c_ulong),
                    ("total_phys", ctypes.c_ulonglong),
                    ("avail_phys", ctypes.c_ulonglong),
                    ("total_page_file", ctypes.c_ulonglong),
                    ("avail_page_file", ctypes.c_ulonglong),
                    ("total_virtual", ctypes.c_ulonglong),
                    ("avail_virtual", ctypes.c_ulonglong),
                    ("avail_extended_virtual", ctypes.c_ulonglong),
                ]

            status = MemoryStatus()
            status.length = ctypes.sizeof(status)
            if ctypes.windll.kernel32.GlobalMemoryStatusEx(ctypes.byref(status)):
                return int(status.total_phys)
        except (AttributeError, OSError):
            return None
    return None


def gpu_inventory() -> dict[str, Any]:
    nvidia_smi = shutil.which("nvidia-smi")
    if not nvidia_smi:
        return {"status": "not_detected", "devices": []}
    result = subprocess.run(
        [nvidia_smi, "--query-gpu=name,memory.total", "--format=csv,noheader"],
        capture_output=True,
        text=True,
        check=False,
        timeout=10,
    )
    if result.returncode:
        return {"status": "query_failed", "exit_code": result.returncode, "devices": []}
    devices = [line.strip() for line in result.stdout.splitlines() if line.strip()]
    return {"status": "detected" if devices else "not_detected", "devices": devices}


def find_dataset_cli(root: Path) -> Path | None:
    candidates = [
        root / "target" / "release" / ("dataset.exe" if os.name == "nt" else "dataset"),
        root / "target" / "debug" / ("dataset.exe" if os.name == "nt" else "dataset"),
    ]
    return next((candidate for candidate in candidates if candidate.is_file()), None)


def validate_dataset(root: Path, dataset_dir: Path | None) -> dict[str, Any]:
    if dataset_dir is None:
        return {"status": "not_supplied", "path": None}
    directory = dataset_dir.expanduser().resolve()
    if not directory.is_dir():
        return {"status": "missing", "path": str(directory)}
    cli = find_dataset_cli(root)
    if cli is None:
        return {"status": "not_run", "path": str(directory), "reason": "dataset CLI is not built"}
    try:
        result = subprocess.run(
            [str(cli), "validate", str(directory), "--json"],
            cwd=root,
            capture_output=True,
            text=True,
            check=False,
            timeout=300,
        )
    except (OSError, subprocess.TimeoutExpired) as error:
        return {"status": "validator_error", "path": str(directory), "error": str(error)}
    try:
        report = json.loads(result.stdout)
    except json.JSONDecodeError:
        report = None
    return {
        "status": "valid" if result.returncode == 0 else "invalid",
        "path": str(directory),
        "exit_code": result.returncode,
        "report": report,
        "stdout": result.stdout if report is None else None,
        "stderr": result.stderr,
    }


def build_report(root: Path, dataset_dir: Path | None, simulator: Path | None) -> dict[str, Any]:
    root = root.resolve()
    cpu_count = os.cpu_count()
    cargo = shutil.which("cargo")
    simulator_path = simulator.expanduser().resolve() if simulator else None
    blockers: list[str] = []
    dataset = validate_dataset(root, dataset_dir)
    if dataset["status"] != "valid":
        blockers.append(f"dataset status: {dataset['status']}")
    if simulator_path is None or not simulator_path.is_file():
        blockers.append("native Retrocycles simulator is absent or not supplied")
    return {
        "report_version": 1,
        "mode": "preflight_only_no_training",
        "host": {
            "os": platform.platform(),
            "machine": platform.machine(),
            "python": platform.python_version(),
            "logical_cpu_count": cpu_count,
            "physical_memory_bytes": memory_bytes(),
            "gpu": gpu_inventory(),
            "pytorch_available": importlib.util.find_spec("torch") is not None,
        },
        "repository": {
            "path": str(root),
            "cargo_available": cargo is not None,
            "dataset_cli": str(find_dataset_cli(root)) if find_dataset_cli(root) else None,
        },
        "dataset": dataset,
        "simulator": {
            "status": "available_unvalidated" if simulator_path and simulator_path.is_file() else "missing",
            "path": str(simulator_path) if simulator_path else None,
            "parity": "not_established",
        },
        "checkpoint_io_smoke": "not_run_by_preflight",
        "training_started": False,
        "readiness": "blocked" if blockers else "pending_parity_and_runtime_gates",
        "blockers": blockers,
    }


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--repo-root", type=Path, default=Path(__file__).resolve().parents[2])
    parser.add_argument("--dataset-dir", type=Path, default=os.environ.get("RETROCYCLES_DATASET_DIR"))
    parser.add_argument("--simulator", type=Path, default=os.environ.get("RETROCYCLES_NATIVE_SIMULATOR"))
    parser.add_argument("--json", action="store_true", help="emit machine-readable JSON")
    args = parser.parse_args()
    report = build_report(args.repo_root, args.dataset_dir, args.simulator)
    if args.json:
        print(json.dumps(report, sort_keys=True, separators=(",", ":")))
    else:
        print(json.dumps(report, indent=2, sort_keys=True))
    # This is an acceptance preflight, so incomplete gates are a nonzero result.
    return 0 if report["readiness"] == "ready" else 1


if __name__ == "__main__":
    raise SystemExit(main())
