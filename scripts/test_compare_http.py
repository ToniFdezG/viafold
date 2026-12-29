"""Regression decisions require paired observations and identical work."""

from copy import deepcopy
import unittest
from unittest.mock import MagicMock

import measure_http

import compare_http as bench


def observations(value: float = 10) -> bench.Record:
    return {
        "workload_sha256": "abc",
        "reference_sha256": "def",
        "requests_per_pass": 5,
        "clients": 4,
        "warm_requests_verified": 40,
        "graph_file_bytes": 100,
        **dict.fromkeys(bench.METRICS, value),
    }


class ComparisonTests(unittest.TestCase):
    def test_assignment_requires_a_final_summary_and_matching_count(self) -> None:
        conn = MagicMock()
        response = conn.getresponse.return_value.__enter__.return_value
        response.status = 200
        response.getheader.return_value = "application/x-ndjson"
        pair = b'{"type":"assignment_row","kind":"pair"}\n'
        total = b'{"type":"assignment_row","kind":"summary"}\n'
        end = b'{"type":"end","rows":2}\n'
        for op in ("assign", "assign_frequency"):
            response.__iter__.return_value = [pair, total, end]
            self.assertTrue(measure_http.answer(conn, b"{}", op))
            for invalid in [
                [total, pair, end],
                [pair, pair, end],
                [total, end],
                [pair, total],
            ]:
                response.__iter__.return_value = invalid
                with self.assertRaises(RuntimeError):
                    measure_http.answer(conn, b"{}", op)

    def test_compare_ratios_within_each_pair_and_keep_slow_tails(self) -> None:
        pairs = [(observations(v), observations(v)) for v in (1, 10, 100)]
        for (_, candidate), p95 in zip(pairs, (1.25, 30, 101), strict=True):
            candidate["warm_p95_ms"] = p95
        self.assertEqual(bench.compare(pairs, 25)["regressions"], [])
        report = bench.compare(pairs, 24)
        self.assertEqual(report["regressions"], ["warm_p95_ms"])
        self.assertEqual(report["metrics"]["warm_p95_ms"]["change_pct"], 25)
        self.assertEqual(report["metrics"]["warm_p95_ms"]["candidate"], 30)

    def test_only_resource_limits_and_warm_latencies_trigger_a_failure(self) -> None:
        pairs = [(observations(), observations(20))]
        self.assertEqual(bench.compare(pairs, None)["regressions"], [])
        self.assertEqual(
            set(bench.compare(pairs, 0)["regressions"]),
            {"warm_p50_ms", "warm_p95_ms", "child_peak_rss_mib", "child_cpu_total_s"},
        )

    def test_mismatch_and_unmeasurable_costs_cannot_pass(self) -> None:
        base = observations()
        for key in (
            "clients",
            "graph_file_bytes",
            "requests_per_pass",
            "warm_requests_verified",
            "workload_sha256",
            "reference_sha256",
        ):
            other = deepcopy(base)
            other[key] = 0
            with self.assertRaises(RuntimeError):
                bench.compare([(base, base), (other, other)], None)
        for v in (float("nan"), -1, 0):
            with self.assertRaises(ValueError):
                bench.compare([(base, observations(v))], 5)

    def test_alternate_execution_order_and_check_across_worker_counts(self) -> None:
        calls: list[tuple[str, int]] = []

        def sample(binary: str, clients: int) -> bench.Record:
            calls.append((binary, clients))
            return observations() | {"clients": clients}

        result = bench.run(("base", "next"), [1, 4], 2, sample, 0)
        self.assertEqual(
            calls,
            [
                ("base", 1),
                ("next", 1),
                ("next", 1),
                ("base", 1),
                ("base", 4),
                ("next", 4),
                ("next", 4),
                ("base", 4),
            ],
        )
        self.assertEqual([x["clients"] for x in result], [1, 4])
        with self.assertRaises(RuntimeError):
            bench.run(
                ("base", "next"),
                [1, 4],
                2,
                lambda b, c: sample(b, c) | {"reference_sha256": str(c)},
                0,
            )

    def test_a_change_in_concurrency_cannot_move_the_median(self) -> None:
        # Simulate different throughput for the first run after changing
        # client count. The two binaries do exactly the same work.
        previous: int | None = None

        def sample(binary: str, clients: int) -> bench.Record:
            nonlocal previous
            cost = 8 if previous != clients else 10
            previous = clients
            return observations(cost) | {"clients": clients}

        for counts in ([1, 4], [4, 1], [1, 2, 4]):
            groups = bench.run(("base", "next"), counts, 6, sample, 0)
            for record in groups:
                self.assertEqual(record["regressions"], [])
                self.assertEqual(
                    record["metrics"]["child_cpu_total_s"]["change_pct"], 0
                )
