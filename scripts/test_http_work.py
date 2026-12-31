"""Bound the amount of requested work in a fixed-arrival HTTP experiment."""

from concurrent.futures import Future
import io
from pathlib import Path
from tempfile import TemporaryDirectory
from threading import Event
from typing import Any
import unittest
from unittest.mock import patch

import http_rate
from http_work import charge
import measure_http


class WorkBudget(unittest.TestCase):
    def test_explicit_times_direction_and_repeated_points(self) -> None:
        axes: dict[str, object] = {
            "origins": [[1, 0]] * 2,
            "destinations": [[0, 1]] * 3,
        }
        times = [1, 2, 1, 4]
        matrix = dict(axes, op="matrix", departures_s=times)
        self.assertEqual(charge(matrix, "calls"), 1)
        self.assertEqual(charge(matrix, "endpoints"), 8)
        self.assertEqual(charge(matrix, "pairs"), 24)
        for op in ("journey_matrix", "journey_durations"):
            request = dict(axes, op=op, at_s=times)
            self.assertEqual(charge(request, "endpoints"), 8)
            self.assertEqual(charge({**request, "arrive_by": True}, "endpoints"), 12)
            self.assertEqual(charge({**request, "arrive_by": True}, "pairs"), 24)
        for unit in ("calls", "endpoints", "pairs"):
            self.assertEqual(charge({"op": "route", "arrive_by": True}, unit), 1)
        self.assertEqual(charge({"op": "info"}, "calls"), 1)

    def test_unsupported_work_cannot_disappear_into_a_zero_cost(self) -> None:
        for query in (
            {"op": "plan"},
            {"op": "matrix", "origins": [], "destinations": [[]], "departures_s": [3]},
            {"op": "matrix", "origins": [[]], "destinations": [[]], "departures_s": 1},
            {
                "op": "journey_durations",
                "origins": [[]],
                "destinations": "private",
                "at_s": [1],
            },
            {
                "op": "matrix",
                "origins": [[]],
                "destinations": [[]],
                "departures_s": [1],
                "sampling": {},
            },
        ):
            with self.assertRaises(ValueError) as error:
                charge(query, "pairs")
            self.assertNotIn("private", str(error.exception))
        with self.assertRaises(ValueError):
            charge({"op": "route"}, "unknown")

    def test_large_calls_can_be_refused_while_a_smaller_call_still_fits(self) -> None:
        started, released = Event(), Event()
        attempts: list[int] = []
        current = [0.0]

        def send(slot: int, index: int) -> bool:
            attempts.append(index)
            if index == 0:
                started.set()
                self.assertTrue(released.wait(3))
            else:
                released.set()
            return True

        def pause(seconds: float) -> None:
            self.assertTrue(started.wait(3))
            current[0] += seconds

        report = http_rate.run(
            http_rate.Schedule(1, 5000),
            ["matrix", "matrix", "route"],
            3,
            1,
            send,
            work=http_rate.WorkBudget("pairs", 5, (4, 4, 1)),
            now=lambda: current[0],
            pause=pause,
        )
        self.assertEqual(attempts, [0, 2])
        self.assertEqual(report["scheduled"], 3)
        self.assertEqual(report["work_limited"], 1)
        self.assertEqual(report["peak_work"], 5)
        self.assertEqual(report["sent"], 2)
        self.assertEqual(report["busy"], 0)
        self.assertEqual(report["client_full"], 0)
        self.assertEqual(report["largest_requests"]["scheduled"], 2)
        self.assertEqual(report["largest_requests"]["work_limited"], 1)
        self.assertEqual(report["by_operation"]["route"]["on_time"], 1)
        self.assertEqual(report["by_operation"]["matrix"]["work_limited"], 1)

    def test_completion_and_busy_both_release_the_full_charge(self) -> None:
        def immediate(fn: Any, *args: Any) -> Future[http_rate.Sample]:
            result: Future[http_rate.Sample] = Future()
            result.set_result(fn(*args))
            return result

        current = [0.0]

        def pause(seconds: float) -> None:
            current[0] += seconds

        with patch("http_rate.ThreadPoolExecutor") as executor:
            executor.return_value.__enter__.return_value.submit.side_effect = immediate
            report = http_rate.run(
                http_rate.Schedule(10, 500),
                ["matrix", "route"],
                1,
                3,
                lambda slot, index: index == 1,
                work=http_rate.WorkBudget("pairs", 4, (4, 1)),
                now=lambda: current[0],
                pause=pause,
            )
        self.assertEqual(report["peak_work"], 4)
        self.assertEqual(report["busy"], 3)
        self.assertEqual(report["on_time"], 3)
        self.assertEqual(report["work_limited"], 0)
        self.assertIsNone(report["largest_requests"]["total_p95_ms"])

    def test_deadline_gaps_follow_schedule_order_despite_late_completions(self) -> None:
        ledger = http_rate.Arrivals(
            ["matrix", "route", "matrix", "matrix"],
            2,
            http_rate.WorkBudget("pairs", 7, (3, 1, 3, 3)),
        )
        ok = http_rate.Sample("on_time", 0.1, 0.1)
        missed = http_rate.Sample("busy", 0.01)
        # Schedule order  0 1 2 3  4 5 6 7
        # Met the budget  + + - -  - + - +
        for index in (1, 5, 0, 7):
            ledger.record(index, ok)
        for index in (3, 2, 6):
            ledger.record(index, missed)
        ledger.record(4, http_rate.Sample("late", 0.1, 2.0))
        report = ledger.report()
        self.assertEqual(report["longest_missed_run"], 3)
        self.assertEqual(report["largest_requests"]["longest_missed_run"], 4)
        self.assertEqual(report["by_operation"]["matrix"]["longest_missed_run"], 4)
        self.assertEqual(report["by_operation"]["route"]["longest_missed_run"], 0)
        self.assertEqual(ledger.report(), report)

    def test_malformed_budgets_are_rejected_before_launch(self) -> None:
        for bound, costs in ((0, (1,)), (1, ()), (2, (0,)), (2, (-1,)), (2, (3,))):
            with self.assertRaises(ValueError):
                http_rate.WorkBudget("pairs", bound, costs)
        with self.assertRaises(ValueError):
            http_rate.run(
                http_rate.Schedule(1, 1000),
                ["one"],
                1,
                1,
                lambda *_: True,
                work=http_rate.WorkBudget("pairs", 4, (3, 4)),
            )
        fixed = ["--rate-hz", "5", "--budget-ms", "5000"]
        choice = ["--work-unit", "pairs", "--max-work", "10"]
        with TemporaryDirectory() as root:
            data = Path(root) / "requests"
            data.write_bytes(b'{"op":"info"}\n')
            for flags in [
                choice,
                [*fixed, *choice[:2]],
                [*fixed, *choice[2:]],
                [*fixed, *choice],
            ]:
                with (
                    patch("sys.argv", ["measure_http.py", "unused", str(data), *flags]),
                    patch("sys.stderr", new_callable=io.StringIO),
                    patch("measure_http.measure_process.server") as launch,
                    self.assertRaises(SystemExit) as failure,
                ):
                    measure_http.main()
                self.assertEqual(failure.exception.code, 2)
                launch.assert_not_called()

    def test_schedule_cannot_drop_or_double_count_a_slot(self) -> None:
        arrivals = http_rate.Arrivals(["one"], 2, None)
        first = http_rate.Sample("on_time", 0.1)
        arrivals.record(0, first)
        with self.assertRaises(RuntimeError):
            arrivals.record(0, first)
        with self.assertRaises(RuntimeError):
            arrivals.report()

    def test_a_request_larger_than_the_budget_fails_before_launch(self) -> None:
        with TemporaryDirectory() as root:
            data = Path(root) / "requests"
            data.write_bytes(
                b'{"op":"matrix","origins":["private"],"destinations":[1,2],"departures_s":[1,2]}\n'
            )
            with (
                patch(
                    "sys.argv",
                    [
                        "measure_http.py",
                        "unused",
                        str(data),
                        "--rate-hz",
                        "5",
                        "--budget-ms",
                        "5000",
                        "--work-unit",
                        "pairs",
                        "--max-work",
                        "3",
                    ],
                ),
                patch("sys.stderr", new_callable=io.StringIO) as errors,
                patch("measure_http.measure_process.server") as launch,
                self.assertRaises(SystemExit) as failure,
            ):
                measure_http.main()
            self.assertEqual(failure.exception.code, 2)
            launch.assert_not_called()
            self.assertIn("fit the limit", errors.getvalue())
            self.assertNotIn("private", errors.getvalue())
