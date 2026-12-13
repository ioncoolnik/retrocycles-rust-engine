from pathlib import Path
import subprocess
import tempfile
import unittest
from unittest.mock import patch

import preflight


class PreflightTests(unittest.TestCase):
    def test_missing_dataset_and_simulator_fail_closed(self):
        with patch.object(preflight, "memory_bytes", return_value=1), patch.object(
            preflight, "gpu_inventory", return_value={"status": "not_detected", "devices": []}
        ):
            report = preflight.build_report(Path.cwd(), None, None)
        self.assertEqual(report["readiness"], "blocked")
        self.assertEqual(report["dataset"]["status"], "not_supplied")
        self.assertEqual(report["simulator"]["status"], "missing")
        self.assertFalse(report["training_started"])

    def test_missing_dataset_path_is_not_treated_as_empty_valid_dataset(self):
        with tempfile.TemporaryDirectory() as temp:
            path = Path(temp) / "missing data"
            result = preflight.validate_dataset(Path(temp), path)
        self.assertEqual(result, {"status": "missing", "path": str(path.resolve())})

    def test_validation_path_with_spaces_is_passed_as_one_argument(self):
        with tempfile.TemporaryDirectory(prefix="dataset with spaces ") as temp:
            directory = Path(temp)
            cli = directory / "dataset-cli"
            cli.touch()
            dataset = directory / "accepted dataset"
            dataset.mkdir()
            completed = subprocess.CompletedProcess(
                args=[], returncode=0, stdout='{"validation":"pass"}', stderr=""
            )
            with patch.object(preflight, "find_dataset_cli", return_value=cli), patch.object(
                preflight.subprocess, "run", return_value=completed
            ) as run:
                result = preflight.validate_dataset(directory, dataset)
        self.assertEqual(result["status"], "valid")
        self.assertEqual(run.call_args.args[0][2], str(dataset.resolve()))
        self.assertEqual(result["report"], {"validation": "pass"})

    def test_present_binary_does_not_claim_parity_or_ready(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            simulator = root / "simulator"
            simulator.touch()
            dataset = root / "dataset"
            dataset.mkdir()
            with patch.object(
                preflight,
                "validate_dataset",
                return_value={"status": "valid", "path": str(dataset)},
            ), patch.object(preflight, "memory_bytes", return_value=1), patch.object(
                preflight, "gpu_inventory", return_value={"status": "not_detected", "devices": []}
            ):
                report = preflight.build_report(root, dataset, simulator)
        self.assertEqual(report["simulator"]["status"], "available_unvalidated")
        self.assertEqual(report["simulator"]["parity"], "not_established")
        self.assertEqual(report["readiness"], "pending_parity_and_runtime_gates")
        self.assertFalse(report["training_started"])


if __name__ == "__main__":
    unittest.main()
