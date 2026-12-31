"""Account for every scheduled request, including the ones never sent."""

import io
import math
from pathlib import Path
from tempfile import TemporaryDirectory
from threading import Event
import unittest
from unittest.mock import patch

import http_rate
import measure_http


class FixedArrivals(unittest.TestCase):
    def test_deadline_is_inclusive_before_sending_and_after_verifying(self) -> None:
        clock = http_rate.Schedule(8, 125)
        for t, after in (
            (math.nextafter(1.125, 0), False),
            (1.125, False),
            (math.nextafter(1.125, 2), True),
        ):
            with self.subTest(t=t):
                attempts: list[tuple[int, int]] = []

                def send(slot: int, index: int) -> bool:
                    attempts.append((slot, index))
                    return True

                times = iter([1.0, t])
                sample = clock.deliver(1.0, 0, 1, send, lambda: next(times))
                self.assertEqual(attempts, [(0, 1)])
                self.assertEqual(sample.outcome, "late" if after else "on_time")
                attempts.clear()
                second = clock.deliver(1.0, 1, 0, send, lambda: t)
                self.assertEqual(second.outcome, "expired" if after else "on_time")
                self.assertEqual(attempts, [] if after else [(1, 0)])

    def test_report_counts_do_not_treat_missing_observations_as_zero_ms(self) -> None:
        group = http_rate.Totals()
        for call in (
            http_rate.Sample("full", 0.0005),
            http_rate.Sample("busy", 0.001, 0.008),
            http_rate.Sample("expired", 0.001),
        ):
            group.add(call)
        report = group.report()
        self.assertEqual(report["scheduled"], 3)
        self.assertEqual(report["sent"], 1)
        self.assertEqual(report["busy"], 1)
        self.assertEqual(report["client_full"], 1)
        self.assertEqual(report["expired_before_send"], 1)
        self.assertEqual(report["verified"], 0)
        self.assertIsNone(report["total_p95_ms"])
        self.assertIsNone(report["request_p50_ms"])
        self.assertEqual(report["dispatch_p95_ms"], 1)
        group.add(http_rate.Sample("late", 0.004, 0.02))
        group.add(http_rate.Sample("on_time", 0.003, 0.005))
        report = group.report()
        self.assertEqual(report["scheduled"], 5)
        self.assertEqual(report["verified"], 2)
        self.assertEqual(report["on_time"], 1)
        self.assertEqual(report["late"], 1)
        self.assertEqual(report["request_p95_ms"], 20)
        self.assertEqual(report["total_p95_ms"], 24)

    def test_a_blocked_client_drops_arrivals_instead_of_queuing_in_the_driver(
        self,
    ) -> None:
        first = Event()
        release = Event()
        now = [0.0]
        attempts: list[int] = []

        def wait(seconds: float) -> None:
            self.assertTrue(first.wait(2))
            now[0] += seconds
            if now[0] >= 2:
                release.set()

        def send(slot: int, index: int) -> bool:
            attempts.append(index)
            first.set()
            self.assertTrue(release.wait(2))
            return True

        report = http_rate.run(
            http_rate.Schedule(1, 1000),
            ["a", "b", "a"],
            1,
            1,
            send,
            now=lambda: now[0],
            pause=wait,
        )
        self.assertEqual(report["scheduled"], 3)
        self.assertEqual(report["by_operation"]["b"]["client_full"], 1)
        self.assertEqual(report["late"], 1)
        self.assertNotIn(1, attempts)
        self.assertEqual(report["max_outstanding"], 1)
        self.assertEqual(report["client_full"] + report["verified"], 3)
        self.assertEqual(report["sent"], len(attempts))

    def test_invalid_load_cannot_start(self) -> None:
        for rate, budget in [
            (0, 1),
            (-1, 1),
            (1, 0),
            (1, -1),
            (1, 86_400_001),
            (1_000_001, 1),
        ]:
            with self.assertRaises(ValueError):
                http_rate.Schedule(rate, budget)
        with self.assertRaises(ValueError):
            http_rate.run(
                http_rate.Schedule(1, 1), ["x"], 1, 10_000_000, lambda a, b: True
            )

    def test_no_retry_and_recovery_agrees_with_the_initial_serial_pass(self) -> None:
        with (
            patch("measure_http.http.client.HTTPConnection"),
            patch(
                "measure_http.answer", side_effect=[b"x", measure_http.Busy(), b"x"]
            ) as responses,
        ):
            data = measure_http.measure(
                0, [(b"{}", "info")], 1, 1, 2, None, rate=http_rate.Schedule(100, 5000)
            )
        self.assertEqual(data["arrival_counts"]["busy"], 1)
        self.assertEqual(data["arrival_counts"]["verified"], 0)
        self.assertEqual(data["recovery_requests_verified"], 1)
        self.assertEqual(responses.call_count, 3)
        for replies in ([b"x", b"y"], [b"x", b"x", b"y"]):
            with (
                self.subTest(replies=replies),
                patch("measure_http.http.client.HTTPConnection"),
                patch("measure_http.answer", side_effect=replies),
            ):
                with self.assertRaisesRegex(RuntimeError, "changed"):
                    measure_http.measure(
                        0,
                        [(b"{}", "info")],
                        1,
                        1,
                        2,
                        None,
                        rate=http_rate.Schedule(100, 5000),
                    )

    def test_bad_arguments_are_rejected_before_launch(self) -> None:
        rate = ["--rate-hz", "200", "--budget-ms", "1"]
        cases = [
            rate[:2],
            rate[2:],
            ["--rate-hz", "0", *rate[2:]],
            [*rate, "--passes", str(http_rate.MAX_SAMPLES + 1)],
            [*rate, "--synchronize-clients"],
            [*rate, "--retry-busy", "1"],
            [*rate, "--measure-admission"],
            [*rate, "--workers", "4", "--routing-threads", "3"],
            ["--clients", "4", "--workers", "2"],
        ]
        with TemporaryDirectory() as root:
            data = Path(root) / "requests"
            data.write_bytes(b'{"op":"info"}\n')
            for flags in cases:
                with (
                    self.subTest(flags=flags),
                    patch("sys.argv", ["measure_http.py", "unused", str(data), *flags]),
                    patch("sys.stderr", new_callable=io.StringIO),
                    patch("measure_http.measure_process.server") as launch,
                    self.assertRaises(SystemExit) as failure,
                ):
                    measure_http.main()
                self.assertEqual(failure.exception.code, 2)
                launch.assert_not_called()

    def test_sleeping_past_a_deadline_does_not_move_future_arrivals(self) -> None:
        now = [0.0]
        pauses: list[float] = []

        def oversleep(seconds: float) -> None:
            pauses.append(seconds)
            now[0] += seconds + (0.25 if len(pauses) == 1 else 0)

        report = http_rate.run(
            http_rate.Schedule(1, 125),
            ["first", "missed", "last"],
            3,
            1,
            lambda slot, index: True,
            now=lambda: now[0],
            pause=oversleep,
        )
        self.assertEqual(pauses, [1, 0.75])
        self.assertEqual(report["by_operation"]["missed"]["expired_before_send"], 1)
        self.assertEqual(report["by_operation"]["missed"]["sent"], 0)
        self.assertEqual(report["by_operation"]["last"]["on_time"], 1)
        self.assertEqual(report["scheduled"], 3)
        self.assertEqual(report["expired_before_send"] + report["sent"], 3)
        self.assertEqual(report["dispatch_p95_ms"], 250)

    def test_transport_failure_cannot_be_recorded_as_a_refusal(self) -> None:
        with (
            patch("measure_http.http.client.HTTPConnection") as factory,
            patch("measure_http.answer", side_effect=[b"x", ConnectionError()]),
            self.assertRaises(ConnectionError),
        ):
            measure_http.measure(
                0, [(b"{}", "info")], 3, 1, 2, None, rate=http_rate.Schedule(100, 5000)
            )
        self.assertEqual(factory.return_value.close.call_count, 4)
