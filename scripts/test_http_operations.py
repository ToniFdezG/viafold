"""Keep rare expensive calls visible in a mixed HTTP workload."""

import json
from unittest import TestCase
from unittest.mock import patch

import compare_http as bench
import measure_http as measure
from test_compare_http import observations


class OperationTests(TestCase):
    def test_request_groups_do_not_include_user_input(self) -> None:
        for op in (
            "route",
            "plan",
            "journey_window",
            "via",
            "journey_durations",
            "journey_matrix",
        ):
            for flag in (None, False, True):
                query: dict[str, object] = {"at_s": 12345}
                if flag is not None:
                    query["arrive_by"] = flag
                data = (
                    {"query": query}
                    if op in ("plan", "journey_window", "via")
                    else query
                )
                clock = "arrive_by" if flag else "depart_at"
                self.assertEqual(
                    measure.operation(json.dumps(data).encode(), op), f"{op}.{clock}"
                )
        self.assertEqual(measure.operation(b"{}", "info"), "info")
        with self.assertRaisesRegex(ValueError, "Unsupported operation"):
            measure.operation(b"{}", "passenger text")

    def test_repeated_operations_and_clock_groups_survive_rotation(self) -> None:
        workload = [
            (b'{"arrive_by":true}', "route"),
            (b'{"op":"info"}', "info"),
            (b'{"op":"route","at_s":12345}', "route"),
            (b'{"op":"info"}', "info"),
        ]

        def reply(
            conn: object, data: bytes, op: str, retries: int, offset: int
        ) -> tuple[bytes, int]:
            return data, int(op == "route" and b"true" in data)

        for together in (True, False):
            with (
                patch("measure_http.http.client.HTTPConnection"),
                patch(
                    "measure_http.answer", side_effect=[data for data, _ in workload]
                ),
                patch("measure_http.request_with_retry", new=reply),
            ):
                report = measure.measure(
                    0, workload, 4, 8, 5, None, 1, together, by_operation=True
                )
            self.assertEqual(report["warm_requests_verified"], 32)
            self.assertEqual(report["warm_attempts"], 40)
            groups = report["by_operation"]
            self.assertEqual(
                set(groups), {"route.depart_at", "route.arrive_by", "info"}
            )
            for name, count, busy in [
                ("info", 16, 0),
                ("route.arrive_by", 8, 8),
                ("route.depart_at", 8, 0),
            ]:
                row = groups[name]
                self.assertEqual(row["warm_requests_verified"], count)
                self.assertEqual(row["warm_attempts"], count + busy)
                self.assertEqual(row["warm_busy_responses"], busy)
            self.assertNotIn("12345", json.dumps(list(groups)))

    def test_use_nearest_rank_for_each_latency(self) -> None:
        times = [i / 1000 for i in range(100, 0, -1)]
        summary = measure.Samples(times, busy=3).report()
        self.assertEqual([summary[key] for key in bench.LATENCY], [50, 95, 99])
        self.assertEqual(summary["warm_attempts"], 103)
        self.assertEqual(measure.Samples([0.001], busy=0).report()["warm_p95_ms"], 1)

    @staticmethod
    def run_sample(p95: float) -> bench.Record:
        row = observations()
        row["by_operation"] = {
            "info": measure.Samples([0.001] * 32, busy=0).report(),
            "matrix": measure.Samples([0.001] * 7 + [p95 / 1000], busy=0).report(),
        }
        return row

    def test_a_stable_overall_p95_does_not_hide_a_slower_operation(self) -> None:
        pairs = [
            (self.run_sample(base), self.run_sample(test))
            for base, test in [(10, 12), (30, 60), (50, 50)]
        ]
        report = bench.compare(pairs, 19)
        self.assertEqual(report["metrics"]["warm_p95_ms"]["change_pct"], 0)
        self.assertEqual(report["regressions"], ["matrix.warm_p95_ms"])
        self.assertEqual(bench.compare(pairs, 20)["regressions"], [])
        info = report["by_operation"]["info"]
        self.assertEqual(info["warm_totals"]["candidate"]["warm_requests_verified"], 96)
        metric = report["by_operation"]["matrix"]["metrics"]["warm_p95_ms"]
        self.assertEqual(metric, {"change_pct": 20, "baseline": 30, "candidate": 50})

    def test_incomplete_or_reassigned_samples_do_not_pass(self) -> None:
        for key, value in (
            ("warm_requests_verified", 7),
            ("warm_busy_responses", 1),
            ("warm_attempts", 9),
            ("warm_attempts", 8.0),
            ("warm_busy_responses", False),
            ("warm_p99_ms", 0),
            ("warm_p99_ms", float("inf")),
            ("warm_p99_ms", float("nan")),
            ("warm_p99_ms", True),
            ("warm_p99_ms", "1"),
        ):
            base = self.run_sample(5)
            changed = self.run_sample(5)
            changed["by_operation"]["matrix"][key] = value
            with self.subTest(key=key, value=value):
                with self.assertRaises((RuntimeError, ValueError)):
                    bench.compare([(base, changed)], None)
        base = self.run_sample(5)
        swapped = self.run_sample(5)
        groups = swapped["by_operation"]
        groups["info"], groups["matrix"] = groups["matrix"], groups["info"]
        renamed = self.run_sample(5)
        groups = renamed["by_operation"]
        groups["route.depart_at"] = groups.pop("info")
        for changed in (observations(), swapped, renamed):
            with self.assertRaises(RuntimeError):
                bench.compare([(base, changed)], None)
