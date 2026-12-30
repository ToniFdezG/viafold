"""Regression decisions require paired observations and identical work."""

import argparse
import contextlib
import io
import json
from copy import deepcopy
from email.message import Message
from pathlib import Path
from threading import Barrier
import unittest
from unittest.mock import MagicMock, patch

import http_limits
import measure_http

import compare_http as bench


def observations(value: float = 10) -> bench.Record:
    return {
        "workload_sha256": "abc",
        "reference_sha256": "def",
        "requests_per_pass": 5,
        "clients": 4,
        "workers": 4,
        "routing_threads": "server_default",
        "retry_busy": 0,
        "queue_timeout_ms": None,
        "max_queued": None,
        "tcp_nodelay": "server_default",
        "measure_admission": False,
        "synchronize_clients": False,
        "warm_attempts": 40,
        "warm_busy_responses": 0,
        "warm_requests_verified": 40,
        "graph_file_bytes": 100,
        **dict.fromkeys(bench.METRICS, value),
    }


class ServerLimits(unittest.TestCase):
    def flags(self, options: str, *clients: int) -> list[str]:
        parser = argparse.ArgumentParser()
        http_limits.add_limits(parser)
        return http_limits.server_flags(
            parser, parser.parse_args(options.split()), clients
        )

    def test_check_all_groups_and_only_forward_server_options(self) -> None:
        options = (
            "--workers 8 --routing-threads 8 --queue-timeout-ms 1000 --max-queued 24"
        )
        self.assertEqual(self.flags(options, 1, 16, 32), options.split())
        self.assertEqual(self.flags(options + " --retry-busy 1", 33), options.split())
        self.assertEqual(self.flags("", 1, 4, 8), [])
        for value in ("on", "off"):
            option = f"--tcp-nodelay {value}"
            self.assertEqual(self.flags(option, 2), option.split())
        self.assertEqual(http_limits.workers_for(2, None), 2)
        self.assertEqual(http_limits.workers_for(64, None), 8)
        self.assertEqual(http_limits.workers_for(2, 4), 4)

    def test_reject_insufficient_capacity_and_invalid_queue_limits(self) -> None:
        for options in (
            "--tcp-nodelay invalid",
            "--max-queued 8",
            "--queue-timeout-ms 10000 --max-queued 65536",
            "--queue-timeout-ms 10 --max-queued 0",
            "--queue-timeout-ms 10001",
            "--queue-timeout-ms 0",
            "--queue-timeout-ms 10 --max-queued 23",
            "--routing-threads 9 --retry-busy 1",
            "--retry-busy 101",
        ):
            with (
                self.subTest(options=options),
                contextlib.redirect_stderr(io.StringIO()),
            ):
                with self.assertRaises(SystemExit):
                    self.flags(options, 1, 32)


class ComparisonTests(unittest.TestCase):
    def test_synchronized_clients_finish_each_request_before_the_next(self) -> None:
        workload = [(b"a", "info"), (b"b", "info"), (b"c", "info")]
        order: list[bytes] = []

        def observe(
            connection: object, data: bytes, op: str, retries: int, offset: int
        ) -> tuple[bytes, int]:
            order.append(data)
            return data, 0

        with (
            patch("measure_http.http.client.HTTPConnection"),
            patch("measure_http.answer", side_effect=[b"a", b"b", b"c"]),
            patch("measure_http.request_with_retry", new=observe),
        ):
            report = measure_http.measure(
                0, workload, 4, 8, 5, None, synchronize_clients=True
            )
        self.assertEqual(order, ([b"a"] * 4 + [b"b"] * 4 + [b"c"] * 4) * 2)
        self.assertTrue(report["synchronize_clients"])
        self.assertEqual(report["warm_requests_verified"], 24)

    def test_a_failed_client_releases_the_next_synchronized_round(self) -> None:
        phases = Barrier(4, timeout=5)

        def one_failure(
            connection: object, data: bytes, op: str, retries: int, offset: int
        ) -> tuple[bytes, int]:
            if offset == 0:
                raise RuntimeError("request failed")
            return data, 0

        with (
            patch("measure_http.http.client.HTTPConnection"),
            patch("measure_http.answer", return_value=b"a"),
            patch("measure_http.request_with_retry", new=one_failure),
            patch(
                "measure_http.Barrier",
                side_effect=[Barrier(5, timeout=5), phases],
            ),
            self.assertRaisesRegex(RuntimeError, "request failed"),
        ):
            measure_http.measure(
                0, [(b"a", "info")], 4, 8, 5, None, synchronize_clients=True
            )
        self.assertTrue(phases.broken)

    def test_only_a_refused_slot_can_be_retried_on_a_fresh_connection(self) -> None:
        conn = MagicMock()
        busy = MagicMock()
        rejected = busy.__enter__.return_value
        rejected.status = 503
        rejected.length = 0
        headers = Message()
        headers["Connection"] = "close"
        headers["Content-Length"] = str(len(measure_http.BUSY_RESPONSE))
        rejected.headers = headers
        rejected.read.return_value = b'{"error":"all query slots busy"}'
        ready = MagicMock()
        accepted = ready.__enter__.return_value
        accepted.status = 200
        accepted.getheader.return_value = "application/x-ndjson"
        accepted.__iter__.return_value = [b'{"type":"info"}\n']
        conn.getresponse.side_effect = [busy, ready]
        with patch("measure_http.time.sleep") as backoff:
            digest, attempts = measure_http.request_with_retry(
                conn, b"{}", "info", 1, 0
            )
        self.assertEqual(len(digest), 32)
        self.assertEqual(attempts, 1)
        self.assertEqual(conn.request.call_count, 2)
        conn.close.assert_called_once()
        backoff.assert_called_once()
        self.assertGreater(backoff.call_args.args[0], 0)
        self.assertLessEqual(backoff.call_args.args[0], 0.001)

        for budget in (0, 1, 3):
            conn.reset_mock()
            conn.getresponse.side_effect = [busy] * (budget + 1)
            with self.assertRaises(measure_http.Busy), patch("measure_http.time.sleep"):
                measure_http.request_with_retry(conn, b"{}", "info", budget, 7)
            self.assertEqual(conn.request.call_count, budget + 1)
        for error in (
            b'{"error":"snapshot unavailable"}',
            b'{"error":"all query slots',
        ):
            conn.reset_mock()
            rejected.read.return_value = error
            conn.getresponse.side_effect = [busy, ready]
            with self.assertRaisesRegex(RuntimeError, "503"):
                measure_http.request_with_retry(conn, b"{}", "info", 3, 0)
            conn.request.assert_called_once()
        conn.reset_mock()
        rejected.read.return_value = measure_http.BUSY_RESPONSE
        headers["Content-Encoding"] = "gzip"
        conn.getresponse.side_effect = [busy, ready]
        with self.assertRaisesRegex(RuntimeError, "503"):
            measure_http.request_with_retry(conn, b"{}", "info", 1, 0)
        conn.request.assert_called_once()
        conn.reset_mock()
        conn.getresponse.side_effect = [BrokenPipeError(), ready]
        with self.assertRaises(BrokenPipeError):
            measure_http.request_with_retry(conn, b"{}", "info", 3, 0)
        conn.request.assert_called_once()

    def test_driver_covers_all_documented_read_only_queries(self) -> None:
        manual = (Path(__file__).resolve().parents[1] / "docs/protocol.md").read_text(
            encoding="utf-8"
        )
        operations: set[str] = set()
        for block in manual.split("```json\n")[1:]:
            for line in block.split("```", 1)[0].splitlines():
                request = json.loads(line)
                if "op" in request:
                    operations.add(request["op"])
        self.assertEqual(operations, measure_http.SINGLE.union(measure_http.STREAMS))
        self.assertTrue(measure_http.SINGLE.isdisjoint(measure_http.STREAMS))

    def test_driver_supports_service_and_catalogue_frames(self) -> None:
        conn = MagicMock()
        response = conn.getresponse.return_value.__enter__.return_value
        response.status = 200
        response.getheader.return_value = "application/x-ndjson"
        for op in ("facilities", "catchment", "clock", "routes", "stops"):
            self.assertIn(op, measure_http.SINGLE)
            response.__iter__.return_value = [f'{{"type":"{op}"}}\n'.encode()]
            self.assertTrue(measure_http.answer(conn, b"{}", op))
        for op in ("fleet", "supply"):
            row = f'{{"type":"{op}_row"}}\n'.encode()
            response.__iter__.return_value = [row, b'{"type":"end","rows":1}\n']
            self.assertTrue(measure_http.answer(conn, b"{}", op))
            for bad_count in ["true", "1.0", "0"]:
                response.__iter__.return_value = [
                    row,
                    f'{{"type":"end","rows":{bad_count}}}\n'.encode(),
                ]
                with self.assertRaises(RuntimeError):
                    measure_http.answer(conn, b"{}", op)
        response.__iter__.return_value = [b'{"type":"end","rows":0}\n']
        self.assertTrue(measure_http.answer(conn, b"{}", "supply"))
        for op in ("clock", "fleet", "matrix"):
            with self.assertRaises(RuntimeError):
                measure_http.answer(conn, b"{}", op)

    def test_truncated_busy_response_is_not_retried(self) -> None:
        conn = MagicMock()
        response = conn.getresponse.return_value.__enter__.return_value
        response.status = 503
        response.length = 1
        response.read.return_value = measure_http.BUSY_RESPONSE
        with self.assertRaisesRegex(RuntimeError, "503"):
            measure_http.request_with_retry(conn, b"{}", "info", 2, 0)
        conn.request.assert_called_once()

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

    def test_separate_busy_totals_from_the_accepted_responses(self) -> None:
        before = observations() | {
            "retry_busy": 2,
            "warm_attempts": 44,
            "warm_busy_responses": 4,
        }
        after = observations() | {"retry_busy": 2}
        report = bench.compare([(before, after)] * 3, 0)
        self.assertEqual(
            report["warm_totals"]["baseline"],
            {
                "warm_attempts": 132,
                "warm_busy_responses": 12,
                "warm_requests_verified": 120,
            },
        )
        self.assertEqual(report["warm_totals"]["candidate"]["warm_attempts"], 120)
        self.assertEqual(report["regressions"], [])
        faults: list[bench.Record] = [
            {"workers": 1},
            {"routing_threads": 6},
            {"retry_busy": 3},
            {"queue_timeout_ms": 1000},
            {"max_queued": 12},
            {"tcp_nodelay": "on"},
            {"measure_admission": True},
            {"synchronize_clients": True},
            {"warm_busy_responses": -1, "warm_attempts": 39},
            {"warm_busy_responses": 81, "warm_attempts": 121},
            {"warm_attempts": 41},
        ]
        for fault in faults:
            with self.assertRaises(RuntimeError):
                bench.compare([(before, after | fault)], None)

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
