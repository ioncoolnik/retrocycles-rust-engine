import unittest

from measure_recording_cost import parse_metrics, summarize


class RecordingCostTest(unittest.TestCase):
    def test_profile_fields_parse_and_pair_independently(self):
        base = ("mode=off,repeats=2,cpu_us=0,wall_us=0,finish_cycles=0,"
                "worker_cycles=0,allocations=0,allocated_bytes=0,"
                "deallocations=0,deallocated_bytes=0,peak_extra_live_bytes=0,log_bytes=0")
        off = parse_metrics(base + "\nprofile_plan_ns=20,profile_store_ns=4,profile_bookkeeping_ns=6", "off", 2)
        on = parse_metrics(base.replace("mode=off", "mode=on") +
                           "\nprofile_plan_ns=22,profile_store_ns=10,profile_bookkeeping_ns=8", "on", 2)
        off["pair"] = on["pair"] = 0
        delta = summarize([off, on], 1)[0]
        self.assertEqual((delta["profile_plan_ns"], delta["profile_store_ns"],
                          delta["profile_bookkeeping_ns"]), (1, 3, 1))

    def test_parse_rejects_wrong_mode_or_negative_measurement(self):
        line = ("mode=on,repeats=10,cpu_us=100,wall_us=110,finish_cycles=500,"
                "worker_cycles=700,allocations=5,"
                "allocated_bytes=20,deallocations=5,deallocated_bytes=20,"
                "peak_extra_live_bytes=10,log_bytes=100")
        parsed = parse_metrics(line, "on", 10)
        self.assertEqual((parsed["cpu_us"], parsed["repeats"], parsed["finish_cycles"]),
                         (100, 10, 500))
        with self.assertRaisesRegex(ValueError, "mode"):
            parse_metrics(line, "off", 10)
        with self.assertRaisesRegex(ValueError, "negative"):
            parse_metrics(line.replace("allocations=5", "allocations=-5"), "on", 10)

    def test_pairing_uses_matching_repeats_and_requires_both_modes(self):
        off = {"pair": 0, "mode": "off", "repeats": 10, "cpu_us": 100,
               "wall_us": 110, "finish_cycles": 200, "worker_cycles": 400,
               "allocations": 5, "allocated_bytes": 20,
               "peak_extra_live_bytes": 10}
        on = {**off, "mode": "on", "cpu_us": 130, "wall_us": 150,
              "finish_cycles": 500, "worker_cycles": 700,
              "allocations": 25, "allocated_bytes": 220,
              "peak_extra_live_bytes": 210}
        delta = summarize([on, off], 1)[0]
        self.assertEqual((delta["cpu_us"], delta["allocations"], delta["allocated_bytes"]),
                         (3, 2, 20))
        self.assertEqual(delta["peak_extra_live_bytes"], 200)
        self.assertEqual(delta["finish_cycles"], 30)
        self.assertEqual(delta["worker_cycles"], 30)
        with self.assertRaisesRegex(ValueError, "incomplete pair"):
            summarize([off], 1)


if __name__ == "__main__":
    unittest.main()
