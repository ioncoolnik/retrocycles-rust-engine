import csv
from datetime import datetime, timedelta, timezone
from pathlib import Path
import json
import tempfile
import unittest
from unittest.mock import Mock, patch

import phase3b_display as benchmark


class PairedPresentationTest(unittest.TestCase):
    def setUp(self):
        self.started = datetime.fromisoformat("2026-12-04T00:13:52+05:30")
        self.ended = self.started + timedelta(seconds=45)
        self.start_ns = benchmark.utc_ns(self.started + timedelta(seconds=5))
        self.end_ns = self.start_ns + 20 * benchmark.NS

    def row(self, elapsed, status="0", latency="2", interval="16.67", pid="42"):
        # The real PresentMon 2.6.0 v1 schema calls this absolute value
        # TimeInSeconds, and the tool's clock applies the +05:30 offset twice.
        raw = self.started.replace(tzinfo=None) + timedelta(hours=5, minutes=30, seconds=elapsed)
        return {
            "Application": "game.exe", "ProcessID": pid, "SwapChainAddress": "0x0",
            "TimeInSeconds": raw.strftime("%Y-%m-%d %H:%M:%S.%f") + "000",
            "Dropped": status, "PresentMode": "Composed: Copy with GPU GDI",
            "msUntilDisplayed": latency, "msBetweenDisplayChange": interval,
        }

    def analyze(self, rows):
        return benchmark.analyze_presents(rows, 42, "game.exe", self.started, self.ended,
                                          self.start_ns, self.end_ns)

    def test_full_overlap_and_explicit_drop_status(self):
        counts = self.analyze([
            self.row(1), self.row(5, "0", "0", "0"), self.row(6, "1", "0", "0"),
            self.row(7, "NA", "NA", "NA"), self.row(8, interval="32"),
            self.row(9, interval="16"), self.row(10, "1", "9", "9999"), self.row(44),
        ])
        self.assertEqual((counts["displayed"], counts["dropped"], counts["unknown"]), (3, 2, 1))
        self.assertEqual(counts["presents_inside"], 6)
        self.assertEqual(counts["display_timestamps_inside"], 2)
        self.assertEqual(counts["display_median_ms"], 24)
        self.assertEqual(counts["display_p95_ms"], 32)
        self.assertEqual(counts["display_p99_ms"], 32)

    def test_partial_overlap_rejected(self):
        with self.assertRaisesRegex(ValueError, "full CPU window"):
            benchmark.analyze_presents([self.row(1), self.row(8), self.row(44)], 42, "game.exe",
                                       self.started, self.ended, self.start_ns,
                                       self.start_ns + 40 * benchmark.NS)

    def test_wrong_pid_and_relative_or_unsorted_time_rejected(self):
        for sample, error in [
            (self.row(8, pid="7"), "PID"),
            ({**self.row(8), "TimeInSeconds": "5.34"}, "absolute timestamp"),
            (self.row(0), "out of timestamp order"),
        ]:
            with self.subTest(error=error), self.assertRaisesRegex(ValueError, error):
                self.analyze([self.row(1), sample, self.row(44)])

    def test_no_legacy_drop_field_rejected(self):
        row = self.row(1)
        del row["Dropped"]
        with self.assertRaisesRegex(ValueError, "drop/display columns"):
            self.analyze([row, self.row(8), self.row(44)])

    def test_clock_offset_must_match_metadata(self):
        with self.assertRaisesRegex(ValueError, "offset"):
            benchmark.analyze_presents([self.row(1), self.row(44)], 42, "game.exe",
                                       self.started, self.ended.astimezone(benchmark.timezone.utc),
                                       self.start_ns, self.end_ns)

    def test_display_interval_cannot_cross_window_boundary(self):
        counts = self.analyze([self.row(1), self.row(5, latency="4", interval="16"),
                               self.row(8, interval="18"), self.row(44)])
        self.assertEqual(counts["display_timestamps_inside"], 2)
        self.assertEqual(counts["display_intervals"], 1)
        self.assertEqual(counts["display_median_ms"], 18)

    def test_foreground_must_cover_window_without_game_losing_focus(self):
        with tempfile.TemporaryDirectory() as temp:
            path = Path(temp) / "foreground.csv"
            entries = [(self.start_ns + i * 200_000_000, 42, 640, 480) for i in range(-1, 102)]

            def write(items):
                with path.open("w", newline="", encoding="utf-8") as out:
                    writer = csv.writer(out)
                    writer.writerow(("utc_ns", "pid", "width", "height"))
                    writer.writerows(items)

            write(entries)
            self.assertEqual(benchmark.validate_foreground(path, self.start_ns, self.end_ns, 42), 101)
            write(entries[:20] + [(entries[20][0], 41, 640, 480)] + entries[21:])
            with self.assertRaisesRegex(ValueError, "lost foreground"):
                benchmark.validate_foreground(path, self.start_ns, self.end_ns, 42)
            write(entries[:20] + entries[25:])
            with self.assertRaisesRegex(ValueError, "sampling gap"):
                benchmark.validate_foreground(path, self.start_ns, self.end_ns, 42)

    def test_prepare_refuses_to_replace_existing_trial(self):
        with tempfile.TemporaryDirectory() as temp, patch.object(benchmark, "OUTPUT", Path(temp)):
            trial = benchmark.prepare("b1")
            self.assertEqual(benchmark.read_json(trial / "trial.json")["mode"], "replay-shadow")
            with self.assertRaises(FileExistsError):
                benchmark.prepare("b1")
            self.assertEqual(benchmark.digest(trial / "var/user.cfg"), benchmark.PINNED[benchmark.SEED])

    def test_used_launch_attempt_requires_capture_or_fresh_id(self):
        with tempfile.TemporaryDirectory() as temp, patch.object(benchmark, "OUTPUT", Path(temp)):
            trial = benchmark.prepare("a1")
            marker = trial / "launch-start.json"
            marker.write_text('{}', encoding="utf-8")
            with self.assertRaisesRegex(ValueError, "capture a1.*unused a trial ID"):
                benchmark.launch(trial)
            self.assertEqual(marker.read_text(encoding="utf-8"), '{}')

    def test_prelaunch_detects_fresh_process_and_rejects_stale_or_reused_pid(self):
        with tempfile.TemporaryDirectory() as temp:
            trial = Path(temp)
            armed = datetime.now(timezone.utc)
            process = {"ProcessId": 42, "Created": (armed + timedelta(seconds=1)).isoformat(),
                       "ExecutablePath": str(benchmark.EXE), "CommandLine": "game"}
            launch = {"process": process, "executable_sha256": benchmark.PINNED[benchmark.EXE],
                      "trial": trial.name}
            (trial / "launch-start.json").write_text(json.dumps({
                "started": (armed + timedelta(milliseconds=100)).isoformat()}), encoding="utf-8")
            (trial / "launch.json").write_text(json.dumps(launch), encoding="utf-8")
            with patch.object(benchmark, "process_identity", return_value=process), \
                 patch.object(benchmark, "digest", return_value=benchmark.PINNED[benchmark.EXE]):
                self.assertEqual(benchmark.wait_for_launch(trial, armed)["process"], process)
                stale_process = {**process, "Created": (armed - timedelta(seconds=1)).isoformat()}
                (trial / "launch.json").write_text(json.dumps({**launch, "process": stale_process}),
                                                   encoding="utf-8")
                with self.assertRaisesRegex(ValueError, "process predates"):
                    benchmark.wait_for_launch(trial, armed)
                (trial / "launch.json").write_text(json.dumps(launch), encoding="utf-8")
            with patch.object(benchmark, "process_identity", return_value={**process, "ProcessId": 43}):
                with self.assertRaisesRegex(ValueError, "PID was reused"):
                    benchmark.wait_for_launch(trial, armed)
            (trial / "launch-start.json").write_text(json.dumps({
                "started": (armed - timedelta(seconds=1)).isoformat()}), encoding="utf-8")
            with self.assertRaisesRegex(ValueError, "Stale launch"):
                benchmark.wait_for_launch(trial, armed)
            with self.assertRaisesRegex(TimeoutError, "Timed out"):
                benchmark.wait_for_launch(Path(temp) / "missing", armed, timeout=0)

    def test_prelaunch_waits_for_launch_record(self):
        with tempfile.TemporaryDirectory() as temp:
            trial = Path(temp)
            armed = datetime.now(timezone.utc)
            process = {"ProcessId": 42, "Created": (armed + timedelta(seconds=1)).isoformat(),
                       "ExecutablePath": str(benchmark.EXE)}
            def publish(_):
                (trial / "launch-start.json").write_text(json.dumps({"started": armed.isoformat()}),
                                                           encoding="utf-8")
                (trial / "launch.json").write_text(json.dumps({"process": process,
                    "executable_sha256": benchmark.PINNED[benchmark.EXE], "trial": trial.name}),
                    encoding="utf-8")
            with patch.object(benchmark.time, "sleep", side_effect=publish), \
                 patch.object(benchmark, "process_identity", return_value=process), \
                 patch.object(benchmark, "digest", return_value=benchmark.PINNED[benchmark.EXE]):
                self.assertEqual(benchmark.wait_for_launch(trial, armed, timeout=10)["process"], process)

    def test_prelaunch_rejects_wrong_executable_and_monitor_failure(self):
        with tempfile.TemporaryDirectory() as temp:
            trial = Path(temp)
            armed = datetime.now(timezone.utc)
            process = {"ProcessId": 42, "Created": (armed + timedelta(seconds=1)).isoformat(),
                       "ExecutablePath": str(benchmark.EXE)}
            (trial / "launch-start.json").write_text(json.dumps({"started": armed.isoformat()}),
                                                       encoding="utf-8")
            (trial / "launch.json").write_text(json.dumps({"process": process,
                "executable_sha256": benchmark.PINNED[benchmark.EXE], "trial": trial.name}),
                encoding="utf-8")
            with patch.object(benchmark, "process_identity", return_value=process), \
                 patch.object(benchmark, "digest", return_value="wrong"):
                with self.assertRaisesRegex(ValueError, "SHA-256"):
                    benchmark.wait_for_launch(trial, armed)
            (trial / "var").mkdir()
            with self.assertRaisesRegex(ValueError, "PresentMon exited"):
                benchmark.ensure_monitor_started(Mock(poll=Mock(return_value=1)), Mock())
            benchmark.require_game_menu(trial)
            sample = Mock()
            benchmark.ensure_monitor_started(Mock(poll=Mock(return_value=None)), sample)
            self.assertEqual(sample.call_count, 2)
            (trial / "var/ladderlog.txt").write_text("NEW_ROUND\n", encoding="utf-8")
            with self.assertRaisesRegex(ValueError, "Gameplay started"):
                benchmark.require_game_menu(trial)
            benchmark.ensure_monitor_started(Mock(poll=Mock(return_value=None)), Mock())

    def test_independent_gate_failures_are_all_reported(self):
        with tempfile.TemporaryDirectory() as temp:
            trial = Path(temp) / "b12"
            (trial / "var").mkdir(parents=True)
            (trial / "var/arena-shadow.csv").write_text(
                "# dropped=0 adapter_failures=0 processed=184 decision_checksum=partial\n",
                encoding="utf-8")
            cpu = {"benchmark_start_utc_us": "1000000", "benchmark_end_utc_us": "21000000"}
            meta = {"process": {"ProcessId": 42}, "started": self.started.isoformat(),
                    "ended": self.ended.isoformat()}
            with patch.object(benchmark, "fields", return_value=cpu), \
                 patch.object(benchmark, "read_json", return_value=meta), \
                 patch.object(benchmark, "read_csv", return_value=[]), \
                 patch.object(benchmark, "analyze_presents", side_effect=ValueError("partial trace")), \
                 patch.object(benchmark, "validate_foreground", side_effect=ValueError("lost focus")):
                checks = benchmark.independent_checks(trial)
            self.assertIn("184", checks["replay_workload"])
            self.assertTrue(checks["capture_validity"].startswith("fail:"))
            self.assertIn("partial trace", checks["timestamp_overlap"])
            self.assertIn("lost focus", checks["foreground_coverage"])


if __name__ == "__main__":
    unittest.main()
