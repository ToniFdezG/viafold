"""Synthetic responses for the native comparison tool. No external binaries."""

import json
import unittest

from compare_routes import (
    Answer,
    Case,
    Record,
    answer,
    compare,
    compare_walking,
    report,
)


def request(reverse: bool = False) -> Record:
    return {
        "date": "2026-07-15",
        "origin": [-77.05, 38.9],
        "destination": [-77.03, 38.91],
        "at_s": 30601 if reverse else 28500,
        "arrive_by": reverse,
    }


class ComparisonTests(unittest.TestCase):
    def test_strict_translation_and_clocks(self) -> None:
        for reverse in (False, True):
            case = Case.parse(request(reverse))
            first = json.loads(case.encode())
            self.assertEqual(first["date"], 20260715)
            self.assertEqual(first["at_s"], case.at)
            self.assertIs(first["arrive_by"], reverse)
            self.assertEqual(first["limits"]["rides"], 3)
            self.assertEqual(first["origin"], case.origin)
            self.assertEqual(first["destination"], case.destination)
            self.assertEqual(first["policy"]["board_slack_s"], 0)
        invalid: list[Record] = [
            {"arrive_by": 1},
            {"at_s": 86_400},
            {"origin": [0, float("nan")]},
            {"origin": [0, 91]},
            {"date": "2026-02-29"},
            {"unrecognized": True},
            {"mode": "ride"},
            {"mode": "bike", "walk_intersections": True},
            {"walk_intersections": 1},
        ]
        for bad in invalid:
            with self.assertRaises((ValueError, TypeError)):
                Case.parse({**request(), **bad})

    def test_direct_modes_and_pedestrian_turns(self) -> None:
        for mode in ("transit", "walk", "bike", "drive"):
            turns = mode in ("transit", "walk")
            row = {**request(), "mode": mode, "walk_intersections": turns}
            wire = json.loads(Case.parse(row).encode())
            self.assertEqual(wire.get("mode", "transit"), mode)
            self.assertEqual(wire["policy"].get("walk_intersections", False), turns)
        plain = json.loads(Case.parse(request()).encode())
        self.assertNotIn("mode", plain)
        self.assertNotIn("walk_intersections", plain["policy"])

    def test_a_missing_journey_is_distinct_from_a_failed_search(self) -> None:
        case = Case.parse(request())
        self.assertIsNone(answer(b'{"type":"route","candidate":null}', case).endpoint)
        for response in (
            {"type": "error"},
            {"type": "route"},
            {"type": "route", "candidate": {}},
            {"type": "route", "candidate": {"journey": None}},
            None,
        ):
            with self.assertRaises(ValueError):
                answer(json.dumps(response).encode(), case)

    def test_changed_evidence_is_visible_even_with_unchanged_clocks(self) -> None:
        case = Case.parse(request())
        a = answer(b'{"type":"route","candidate":null}', case)
        b = answer(b'{"type":"route","candidate":null,"estimated":true}', case)
        self.assertEqual(a.endpoint, b.endpoint)
        with self.assertRaises(ValueError):
            compare([case], [a], [b], True)
        coverage = compare([case], [a], [b], False)
        self.assertEqual(coverage["neither"], 1)
        self.assertEqual(coverage["changed_replies"], 1)
        self.assertEqual(compare([case], [a], [a], True)["changed_replies"], 0)

    def test_detect_missed_deadlines_and_distinguish_coverage_from_timing(self) -> None:
        forward, reverse = (Case.parse(request(r)) for r in (False, True))
        journey = {
            "departureTime": "07:58:58",
            "arrivalTime": "08:30:01",
            "durationSeconds": 1863,
            "legs": [{"type": "walk"}],
        }
        line = json.dumps({"type": "route", "candidate": {"journey": journey}}).encode()
        a, b = answer(line, forward), answer(line, reverse)
        self.assertEqual((a.endpoint, b.endpoint), (30601, 28738))
        self.assertEqual(a.shapes, 0)
        miss = Answer(b"missing", None)
        metrics = compare(
            [forward, reverse, forward, reverse, forward],
            [a, b, a, miss, miss],
            [Answer(b"a", 30600), Answer(b"b", 28739), miss, b, miss],
            False,
        )
        self.assertEqual(metrics["earlier_arrival_or_later_departure_viafold"], 2)
        self.assertEqual(metrics["median_absolute_gap_s"], 1)
        self.assertEqual(
            (metrics["neither"], metrics["reference_only"], metrics["viafold_only"]),
            (1, 1, 1),
        )
        with self.assertRaises(ValueError):
            compare([forward], [a], [Answer(b"different", 30601, 1)], True)
        earlier = Case.parse({**request(True), "at_s": 30600})
        with self.assertRaises(ValueError):
            answer(line, earlier)

    def test_compare_walking_keeps_clocks_boardings_and_coverage(self) -> None:
        case = Case.parse(request())
        self.assertTrue(
            json.loads(case.encode(prefer_less_walking=True))["policy"][
                "prefer_less_walking"
            ]
        )
        self.assertNotIn("prefer_less_walking", json.loads(case.encode())["policy"])
        with self.assertRaises(ValueError):
            Case.parse({**request(), "mode": "walk"}).encode(prefer_less_walking=True)

        def reply(walk: int, wait: int, rides: int = 1, duration: int = 600) -> Answer:
            journey: Record = {
                "departureTime": "07:55:00",
                "arrivalTime": "08:05:00" if duration == 600 else "08:05:01",
                "durationSeconds": duration,
                "walkingSeconds": walk,
                "waitingSeconds": wait,
                "boardings": rides,
                "legs": [],
            }
            line = {
                "type": "route",
                "candidate": {"journey": journey, "estimated": False},
            }
            return answer(json.dumps(line).encode(), case)

        old = reply(20, 40)
        miss = Answer(b"missing", None)
        r = compare_walking(
            [old, old, old, miss], [reply(10, 55), reply(2, 30), old, miss]
        )
        self.assertEqual(
            r,
            dict(
                less_walking=2,
                walking_saved_s=28,
                with_extra_wait=1,
                extra_wait_s=15,
                waiting_saved_s=10,
                estimate_status_changes=0,
            ),
        )
        for bad in [miss, reply(21, 40), reply(1, 1, 2), reply(0, 0, 1, 601)]:
            with self.assertRaises(ValueError):
                compare_walking([old], [bad])

    def test_no_warm_results_when_there_was_one_pass(self) -> None:
        stats = report(
            [
                {
                    "cpu_s": 1,
                    "elapsed_s": 1,
                    "peak_bytes": 10,
                    "startup_and_first_reply_ms": 8,
                    "first_pass": [2.0, 4.0],
                    "replays": [],
                }
            ],
            [],
        )
        self.assertEqual(stats["first_pass"]["p50_ms"], 3.0)
        self.assertEqual(stats["first_pass"]["p95_ms"], 4.0)
        self.assertIsNone(stats["replays"]["p50_ms"])
        self.assertEqual(stats["replays"]["responses"], 0)
