"""Run Stage 6 offline validation without launching or controlling Retrocycles."""
import argparse
import csv
from datetime import datetime
import hashlib
import json
import os
from pathlib import Path
import re
import statistics
import subprocess
import sys
import uuid

ROOT = Path(__file__).resolve().parents[1]
OUTPUT = ROOT / "artifacts/phase4-stage6-automated"
REPLAY = ROOT / "artifacts/phase3a-live-profile/var/arena-shadow.csv.replay"
EXPECTED_REPLAY_SHA256 = "47AC91E8AFA228F0E853FC2EF102D6EAF9C983291566CDCA68E6A168294C2AF7"
EXPECTED_DECISION = "fa1cec27bebf19f5"
BRIDGE = "retrocycles-arena-bridge"


def digest(path):
    with path.open("rb") as source:
        return hashlib.file_digest(source, "sha256").hexdigest().upper()


def command(run, label, args, env):
    result = subprocess.run(args, cwd=ROOT, env=env, text=True,
                            stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
    (run / "raw" / f"{label}.txt").write_text(result.stdout, encoding="utf-8")
    return {"gate": label, "status": "pass" if result.returncode == 0 else "fail",
            "exit_code": result.returncode, "command": args}


def parse_metric(output, kind):
    match = re.search(rf"(?m)^STAGE6_{kind} (.+)$", output)
    if match is None:
        raise ValueError(f"Missing Stage 6 {kind} result")
    return dict(re.findall(r"([a-z0-9_]+)=([^\s]+)", match.group(1)))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--repeats", type=int, default=5)
    args = parser.parse_args()
    if not 1 <= args.repeats <= 20:
        parser.error("--repeats must be 1..20")
    if not REPLAY.is_file() or digest(REPLAY) != EXPECTED_REPLAY_SHA256:
        parser.error("Canonical replay is missing or changed")
    run = OUTPUT / (datetime.now().strftime("%Y%m%d-%H%M%S") + "-" + uuid.uuid4().hex[:8])
    (run / "raw").mkdir(parents=True, exist_ok=False)
    env = os.environ.copy()
    env["STAGE6_REPLAY_FILE"] = str(REPLAY)
    rust = ["cargo"]
    gates = []
    gate_commands = [
        ("format", rust + ["fmt", "--all", "--check"]),
        ("workspace_debug", rust + ["test", "--workspace", "--offline", "--locked", "-q"]),
        ("workspace_release", rust + ["test", "--workspace", "--release", "--offline", "--locked", "-q"]),
        ("bridge_profile_release", rust + ["test", "-p", BRIDGE, "--release", "--offline", "--locked",
                                             "--features", "spatial-allocation-profile", "--lib", "-q"]),
        ("clippy_default", rust + ["clippy", "-p", BRIDGE, "--all-targets", "--offline", "--locked",
                                    "--", "-D", "warnings"]),
        ("clippy_profile", rust + ["clippy", "-p", BRIDGE, "--all-targets", "--offline", "--locked",
                                    "--features", "spatial-allocation-profile", "--", "-D", "warnings"]),
        ("win32_msvc_tests", rust + ["test", "-p", BRIDGE, "--release", "--target", "i686-pc-windows-msvc",
                                       "--offline", "--locked", "--features", "spatial-allocation-profile", "--lib", "-q"]),
        ("win32_msvc_build", rust + ["build", "-p", BRIDGE, "--lib", "--release", "--target", "i686-pc-windows-msvc",
                                       "--offline", "--locked", "--features", "spatial-allocation-profile", "-q"]),
    ]
    for label, argv in gate_commands:
        gate = command(run, label, argv, env)
        gates.append(gate)
        print(f"{label}: {gate['status']}", flush=True)
        if gate["status"] != "pass":
            break
    if all(g["status"] == "pass" for g in gates):
        patch = (ROOT / "integration/original-source.patch").resolve()
        gate = command(run, "source_patch", ["git", "-C", str(ROOT / "upstream/armagetronad"),
                                                "apply", "--reverse", "--check", str(patch)], env)
        gates.append(gate)
        print(f"source_patch: {gate['status']}", flush=True)
    mingw = ROOT / "artifacts/phase4-stage6-validation/toolchain-msvcrt/mingw32/bin"
    if mingw.joinpath("gcc.exe").is_file() and all(g["status"] == "pass" for g in gates):
        gnu_env = env.copy()
        gnu_env["PATH"] = str(mingw) + os.pathsep + gnu_env.get("PATH", "")
        gnu_env["CARGO_TARGET_I686_PC_WINDOWS_GNU_LINKER"] = str(mingw / "gcc.exe")
        for label, argv in [
            ("win32_gnu_tests", rust + ["test", "-p", BRIDGE, "--release", "--target", "i686-pc-windows-gnu",
                                          "--offline", "--locked", "--features", "spatial-allocation-profile", "--lib", "-q"]),
            ("win32_gnu_build", rust + ["build", "-p", BRIDGE, "--lib", "--release", "--target", "i686-pc-windows-gnu",
                                          "--offline", "--locked", "--features", "spatial-allocation-profile", "-q"]),
        ]:
            gate = command(run, label, argv, gnu_env)
            gates.append(gate)
            print(f"{label}: {gate['status']}", flush=True)
            if gate["status"] != "pass":
                break
    samples = []
    if all(g["status"] == "pass" for g in gates):
        for repeat in range(1, args.repeats + 1):
            for kind, test in [
                ("COPY_ENQUEUE", "synthetic_copy_enqueue_baseline"),
                ("WORKER", "synthetic_worker_profile"),
                ("REPLAY", "canonical_replay_checksum_unchanged_with_spatial_analysis"),
            ]:
                label = f"{kind.lower()}_{repeat}"
                argv = rust + ["test", "-p", BRIDGE, "--release", "--offline", "--locked",
                               "--features", "spatial-allocation-profile", "--lib", test,
                               "--", "--ignored", "--nocapture", "--test-threads=1"]
                gate = command(run, label, argv, env)
                gates.append(gate)
                if gate["status"] != "pass":
                    break
                output = (run / "raw" / f"{label}.txt").read_text(encoding="utf-8")
                values = parse_metric(output, kind)
                if kind == "REPLAY" and not (values.get("records") == "229"
                        and values.get("baseline_checksum") == EXPECTED_DECISION
                        and values.get("spatial_checksum") == EXPECTED_DECISION):
                    gate["status"] = "fail"
                    gate["reason"] = "Canonical decision checksum mismatch"
                    break
                samples.append({"repeat": repeat, "kind": kind, **values})
            print(f"synthetic repeat {repeat}: {gates[-1]['status']}", flush=True)
            if gates[-1]["status"] != "pass":
                break
    columns = sorted({key for row in samples for key in row}) or ["repeat", "kind"]
    with (run / "measurements.csv").open("x", encoding="utf-8", newline="") as target:
        writer = csv.DictWriter(target, fieldnames=columns)
        writer.writeheader()
        writer.writerows(samples)
    summary = {"status": "pass" if gates and all(g["status"] == "pass" for g in gates)
               and len(samples) == args.repeats * 3 else "fail",
               "repeats_requested": args.repeats, "samples": len(samples),
               "replay_sha256": digest(REPLAY), "canonical_decision_checksum": EXPECTED_DECISION,
               "gates": gates, "live_gameplay": "pending", "live_presentation": "pending"}
    for kind in ("COPY_ENQUEUE", "WORKER"):
        rows = [row for row in samples if row["kind"] == kind]
        if rows:
            summary[kind.lower()] = {
                field: {"median": statistics.median(float(r[field]) for r in rows),
                        "min": min(float(r[field]) for r in rows),
                        "max": max(float(r[field]) for r in rows)}
                for field in rows[0] if field.endswith("_us") or field.endswith("_median")
                or field.endswith("_cycles")}
    (run / "summary.json").write_text(json.dumps(summary, indent=2) + "\n", encoding="utf-8")
    lines = ["# Phase 4 Stage 6 automated validation", "",
             f"Status: **{summary['status']}** for offline gates; live gameplay and display impact **pending**.", "",
             f"Canonical replay: {REPLAY} (SHA-256 `{summary['replay_sha256']}`).",
             "Spatial analysis was interleaved with identical planner inputs for every recorded decision; checksums must remain `fa1cec27bebf19f5`.", "",
             "## Gates", ""]
    lines += [f"- {gate['gate']}: {gate['status']}" for gate in gates]
    lines += ["", "## Synthetic measurements", "",
              "`measurements.csv` and `raw/` contain every run. These are release-test timings on synthetic geometry, not live Win32 frame results. Windows thread CPU time uses a coarse clock; interpret short-run values accordingly.", ""]
    for kind in ("copy_enqueue", "worker"):
        lines.append(f"### {kind}")
        lines.append("")
        for key, values in summary.get(kind, {}).items():
            lines.append(f"- {key}: median {values['median']:.3f}, range {values['min']:.3f}–{values['max']:.3f}")
        lines.append("")
    lines += ["## Limits", "",
              "The allocation counter observes Rust allocations on the spatial analysis thread only; it excludes C++/SDL and the fixed snapshot buffer allocated at session start. Peak live bytes are scoped to each analysis call, not process private bytes.",
              "The replay file contains planner inputs but no live trail geometry. Spatial analysis uses a deterministic synthetic snapshot; equal replay checksums prove planner-output isolation for those inputs, not live gameplay equivalence.",
              "No game was launched or controlled by this runner. Matched CPU-loop, queue-drop, result-age and PresentMon display comparisons remain pending live evidence.", ""]
    (run / "report.md").write_text("\n".join(lines), encoding="utf-8")
    print(run)
    return 0 if summary["status"] == "pass" else 1


if __name__ == "__main__":
    sys.exit(main())
