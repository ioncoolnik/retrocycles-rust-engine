"""Offline checks for Stage 6 spatial-log validation; never launches a game."""
import tempfile
from pathlib import Path
import unittest

import phase4_stage6_live as stage


HEADER = ("tick,generation,status,territory,regions,available,unknown,copy_us,"
          "enqueue_us,worker_us,age_us,checksum,allocation_measured,allocations,"
          "allocated_bytes,deallocations,deallocated_bytes,peak_live_bytes\n")
QUEUED = "7,2,queued,disabled,0,0,0,3,1,0,0,0,0,0,0,0,0,0\n"
WORKED = "7,2,ok,disabled,1,4,0,3,0,20,8,abcd,1,5,100,5,100,80\n"


class SpatialMetricsTests(unittest.TestCase):
    def test_disabled_requires_no_spatial_log(self):
        with tempfile.TemporaryDirectory() as temp:
            self.assertEqual(stage.spatial_metrics(Path(temp) / "a1")["spatial_rows"], 0)

    def test_enabled_separates_submission_and_worker_metrics(self):
        with tempfile.TemporaryDirectory() as temp:
            trial = Path(temp) / "b1" / "var"
            trial.mkdir(parents=True)
            (trial / "arena-shadow.csv.spatial.csv").write_text(
                "# spatial_shadow=1 dropped=0 buffer_bytes=100\n" + HEADER + QUEUED + WORKED,
                encoding="utf-8")
            result = stage.spatial_metrics(trial.parent)
            self.assertEqual(result["copy_us_median"], 3)
            self.assertEqual(result["enqueue_us_median"], 1)
            self.assertEqual(result["worker_us_median"], 20)
            self.assertEqual(result["allocations_median"], 5)
            self.assertEqual(result["peak_live_bytes_median"], 80)

    def test_enabled_rejects_missing_allocator_profile(self):
        with tempfile.TemporaryDirectory() as temp:
            trial = Path(temp) / "c1" / "var"
            trial.mkdir(parents=True)
            (trial / "arena-shadow.csv.spatial.csv").write_text(
                "# spatial_shadow=1 dropped=0 buffer_bytes=100\n" + HEADER + QUEUED,
                encoding="utf-8")
            with self.assertRaises(ValueError):
                stage.spatial_metrics(trial.parent)


if __name__ == "__main__":
    unittest.main()
