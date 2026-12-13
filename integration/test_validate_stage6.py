"""Offline parser tests for the automated Stage 6 report runner."""
import unittest

import validate_stage6 as stage


class MetricParserTests(unittest.TestCase):
    def test_parses_independent_synthetic_metrics(self):
        output = "test benchmark ...\nSTAGE6_WORKER samples=600 median_us=700.5 allocations_median=281\nok\n"
        self.assertEqual(stage.parse_metric(output, "WORKER"), {
            "samples": "600", "median_us": "700.5", "allocations_median": "281"})

    def test_missing_marker_fails(self):
        with self.assertRaises(ValueError):
            stage.parse_metric("test passed without measurement", "REPLAY")


if __name__ == "__main__":
    unittest.main()
