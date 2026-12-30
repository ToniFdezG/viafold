"""A failed or missing replacement must never count as a recovered slot."""

from contextlib import ExitStack
from io import StringIO
import socket
import subprocess
import time
import unittest
from unittest.mock import patch

from check_http import upload_headers
import http_recovery
import measure_http


class Recovery(unittest.TestCase):
    def test_require_every_admission_before_sending_a_replacement_body(self) -> None:
        with ExitStack() as stack:
            clients = []
            peers = []
            for _ in range(4):
                client, peer = socket.socketpair()
                clients.append(stack.enter_context(client))
                peers.append(stack.enter_context(peer))
                client.settimeout(1)
                peer.settimeout(1)
            for peer in reversed(peers):
                peer.sendall(b"HTTP/1.1 100 Continue\r\n\r\n")
            first, last = http_recovery.reclaim(clients, 1, time.perf_counter(), 2)
            self.assertTrue(0 <= first <= last)
            head = upload_headers(1)
            for peer in peers:
                with peer.makefile("rb", buffering=0) as source:
                    self.assertEqual(source.read(len(head)), head)
                    peer.setblocking(False)
                    self.assertIsNone(source.read(1))

    def test_bound_the_number_of_sockets_and_retained_workload_bytes(self) -> None:
        http_recovery.check_size(
            1, http_recovery.MAX_DISCONNECTS, http_recovery.MAX_INPUT_BYTES
        )
        for count, passes, size in [
            (0, 1, 0),
            (1, 0, 1),
            (2, http_recovery.MAX_DISCONNECTS, 10),
            (1, 1, http_recovery.MAX_INPUT_BYTES + 1),
        ]:
            with self.assertRaises(ValueError):
                http_recovery.check_size(count, passes, size)

    def test_refusal_and_timeout_are_failures(self) -> None:
        client, peer = socket.socketpair()
        with client, peer:
            peer.sendall(b"HTTP/1.1 503 Service Unavailable\r\n\r\n")
            with self.assertRaisesRegex(RuntimeError, "admission"):
                http_recovery.reclaim([client], 1, time.perf_counter(), 2)
            with self.assertRaises(TimeoutError):
                http_recovery.reclaim([client], 1, 0, 0)

    def test_count_replacements_and_repeat_every_serial_request(self) -> None:
        workload = [(b"a", "matrix"), (b"b", "route")]
        serial = ([b"first", b"second"], 0.1)
        samples = [
            http_recovery.Recovery(0.001, 0.008, 0.001, d)
            for d in (0.002, 0.009, 0.003, 0.004)
        ]
        with (
            patch.object(measure_http, "serial_pass", return_value=serial) as check,
            patch.object(http_recovery, "inventory", return_value=b"inventory"),
            patch.object(http_recovery, "burst", side_effect=samples) as burst,
        ):
            report = measure_http.measure(
                1, workload, 4, 8, 1, None, disconnect_after_ms=8
            )
        self.assertEqual(check.call_count, 2)
        self.assertEqual([x.args[1] for x in burst.call_args_list], [b"a", b"b"] * 2)
        self.assertEqual(report["bursts"], 4)
        self.assertEqual(report["disconnected"], 16)
        self.assertEqual(report["replacement_replies_verified"], 16)
        self.assertEqual(report["recovery_requests_verified"], 2)
        self.assertEqual(report["first_admission_p95_ms"], 1)
        self.assertEqual(report["last_admission_p50_ms"], 3)
        self.assertEqual(report["last_admission_p95_ms"], 9)
        self.assertNotIn("warm_requests_verified", report)
        with (
            patch.object(
                measure_http, "serial_pass", side_effect=[serial, ([b"changed"], 1.0)]
            ),
            patch.object(http_recovery, "run", return_value={}),
            self.assertRaisesRegex(RuntimeError, "during recovery"),
        ):
            measure_http.measure(1, workload, 4, 8, 1, None, disconnect_after_ms=0)

    def test_reject_incompatible_settings_before_starting_a_server(self) -> None:
        args = [
            "driver",
            "graph",
            "workload",
            "--clients",
            "4",
            "--queue-timeout-ms",
            "5000",
            "--disconnect-after-ms",
            "1",
        ]
        for invalid in (
            ["--workers", "3"],
            ["--max-queued", "2"],
            ["--rate-hz", "20", "--budget-ms", "300"],
            ["--measure-admission"],
            ["--synchronize-clients"],
            ["--by-operation"],
            ["--retry-busy", "2"],
            ["--disconnect-after-ms", "-1"],
            ["--timeout-s", "1", "--disconnect-after-ms", "1000"],
        ):
            with (
                self.subTest(invalid=invalid),
                patch("sys.argv", [*args, *invalid]),
                patch("sys.stderr", StringIO()),
                patch.object(subprocess, "Popen") as start,
                self.assertRaises(SystemExit) as stopped,
            ):
                measure_http.main()
            self.assertEqual(stopped.exception.code, 2)
            start.assert_not_called()
        for passes in (0, 5, 4100):
            with self.assertRaises(ValueError):
                http_recovery.run(1, [(b"a", "matrix")], 4, passes, 0, 1)
