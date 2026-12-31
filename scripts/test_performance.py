"""The performance archive must never reward missing work or expose raw input."""

from dataclasses import replace
import hashlib
import json
from pathlib import Path
import tempfile
import unittest

from performance import workloads as suite
from performance import result, sample, runner
from test_compare_http import observations


def line(record: object) -> bytes:
    return json.dumps(record, separators=(",", ":")).encode() + b"\n"


def matrix(minutes: list[int | None]) -> bytes:
    return line(
        dict(
            type="row",
            origin=0,
            sample=0,
            percentile=50,
            departure_s=28500,
            network_has_frequencies=False,
            minutes=minutes,
        )
    )


class Answers(unittest.TestCase):
    def setUp(self) -> None:
        self.query = line(
            dict(
                op="matrix",
                origins=[[0, 0]],
                destinations=[[1, 1], [2, 2]],
                departures_s=[28500],
            )
        ).strip()
        self.end = line(dict(type="end", rows=1))

    def test_equal_totals_do_not_hide_a_lost_trip(self) -> None:
        old = suite.decode([self.query], matrix([0, None]) + self.end)
        new = suite.decode([self.query], matrix([None, 1]) + self.end)
        self.assertEqual(old.found, 1)
        self.assertEqual(
            old.difference(new), dict(lost=1, gained=1, changed=0, responses=1)
        )
        self.assertEqual(
            old.difference(suite.decode([self.query], matrix([3, None]) + self.end))[
                "changed"
            ],
            1,
        )
        self.assertEqual(old.reference, hashlib.sha256(old.digests[0]).hexdigest())

    def test_details_count_even_with_the_same_arrival(self) -> None:
        def reply(leg: int) -> suite.Answers:
            return suite.decode(
                [b'{"op":"route"}'],
                line(
                    dict(
                        type="route",
                        candidate={"estimated": True, "arrival_s": 120, "legs": [leg]},
                    )
                ),
            )

        first = reply(1)
        self.assertEqual(first.estimated, 1)
        self.assertEqual(first.difference(reply(2))["changed"], 1)
        self.assertEqual(
            first.difference(
                suite.decode(
                    [b'{"op":"route"}'], line(dict(type="route", candidate=None))
                )
            )["lost"],
            1,
        )

    def test_partial_or_misaligned_stream_is_a_failure(self) -> None:
        row = matrix([0, None])
        for bad in (
            b"",
            row,
            row + self.end[:-1],
            row + self.end + self.end,
            row + row + self.end,
            matrix([1]) + self.end,
            row + line(dict(type="end", rows=0)),
            row + line(dict(type="end", rows=True)),
            row.replace(b'"origin":0', b'"origin":false') + self.end,
            row.replace(b'"sample":0', b'"sample":false') + self.end,
            row.replace(b'"origin":0', b'"origin":1') + self.end,
            line(dict(type="error", detail="/private/request")),
            row.replace(b"[0,", b"[false,") + self.end,
        ):
            with self.subTest(bad=bad), self.assertRaises(ValueError):
                suite.decode([self.query], bad)

    def test_fixed_inputs_and_six_distinct_workloads(self) -> None:
        with tempfile.TemporaryDirectory() as work:
            for service in suite.SERVICES:
                root = Path(work) / service
                a, b = (root.with_suffix(suffix) for suffix in (".a", ".b"))
                self.assertEqual(suite.network(a, service), suite.network(b, service))
                self.assertEqual(len(list(a.iterdir())), 2)
            self.assertEqual(len(suite.SERVICES), 2)
            self.assertEqual(len(suite.OPERATIONS), 3)
            for op in suite.OPERATIONS:
                items = suite.requests(op)
                self.assertEqual(suite.requests(op), items)
                for data in items:
                    request = json.loads(data)
                    self.assertEqual(request["limits"]["seed"], suite.SEED)
                    if op != "matrix":
                        self.assertEqual(request["arrive_by"], op == "arrive")


class Signals(unittest.TestCase):
    def test_require_both_orders_to_exceed_self_noise(self) -> None:
        flat = [1.0, 1.0, 1.0, 1.0]
        noise = [1.0, 0.8, 1.05, 1.02]
        self.assertFalse(result.slower([1.2] * 4, noise))
        self.assertFalse(result.slower([1.5, 0.99, 1.6, 1.3], flat))
        self.assertTrue(result.slower([1.5] * 4, noise))
        self.assertFalse(result.slower(flat, flat))
        with self.assertRaises(ValueError):
            result.slower([2, 2, 2], flat)


def example(cost: float, *, found: bool = True) -> sample.Observation:
    metrics = observations(cost)
    for k in result.METRICS:
        metrics.setdefault(k, 1.0)
    answers = suite.Answers(
        (b"same" if found else b"lost",), (1 if found else None,), 0
    )
    metrics["reference_sha256"] = answers.reference
    return sample.Observation(b"graph", answers, metrics)


class Publication(unittest.TestCase):
    def setUp(self) -> None:
        self.base = example(2.0)
        self.control: result.Pairs = [(self.base, self.base)] * 4

    def test_loss_invalidates_a_faster_result(self) -> None:
        other = example(0.5, found=False)
        row = result.summarize([(self.base, other)] * 4, self.control)
        self.assertEqual(row["status"], "unstable")
        control: result.Pairs = [(other, other)] * 4
        row = result.summarize([(self.base, other)] * 4, control)
        self.assertEqual(row["status"], "lost")
        self.assertEqual(row["coverage"]["lost"], 1)
        self.assertFalse(row["signals"])
        self.assertTrue(all(m["change_pct"] is None for m in row["metrics"].values()))

    def test_a_slowdown_and_a_changed_graph_are_different(self) -> None:
        other = example(3)
        row = result.summarize([(self.base, other)] * 4, self.control)
        self.assertIn("warm_p95_ms", row["signals"])
        self.assertEqual(row["metrics"]["warm_p95_ms"]["change_pct"], 50)
        self.assertEqual(row["status"], "matched")
        revised = replace(self.base, graph_digest=b"other")
        row = result.summarize([(revised, self.base)] * 4, self.control)
        self.assertEqual(row["status"], "graph")
        self.assertIsNone(row["metrics"]["child_peak_rss_mib"]["change_pct"])

    def test_cli_changes_are_independent_of_http(self) -> None:
        slow = replace(self.base, metrics={**self.base.metrics, "stream_p95_ms": 3.0})
        row = result.summarize([(self.base, slow)] * 4, self.control)
        self.assertEqual(row["signals"], ["stream_p95_ms"])
        self.assertEqual(row["metrics"]["warm_p95_ms"]["change_pct"], 0)

    def test_failure_is_never_an_unreachable_result(self) -> None:
        error = result.Failure("http")
        control = self.control[:-1] + [(self.base, error)]
        row = result.summarize([(self.base, example(4))] * 4, control)
        self.assertFalse(row["calibrated"])
        self.assertFalse(row["signals"])
        self.assertEqual(
            result.summarize(control, control),
            {"status": "failed", "failures": 1, "stages": [error.stage]},
        )

    def test_alternates_and_keeps_pairs_in_baseline_order(self) -> None:
        starts = []

        def one(path: Path) -> runner.Batch:
            starts.append(path.name)
            return {"test": self.base if path.name == "a" else result.Failure("build")}

        runs = list(runner.pairs(Path("a"), Path("b"), 4, one))
        self.assertEqual("".join(starts), "abbaabba")
        for a, b in runs:
            self.assertEqual(a["test"], self.base)
            self.assertIsInstance(b["test"], result.Failure)
        with self.assertRaises(ValueError):
            list(runner.pairs(Path("a"), Path("b"), 1, one))
