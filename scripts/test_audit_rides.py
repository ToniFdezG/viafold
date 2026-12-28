"""Independent timetable audit with checked-in GTFS sources."""

import datetime as dt
import json
import shutil
import tempfile
import unittest
from collections import Counter
from pathlib import Path
from zoneinfo import ZoneInfo

from audit_rides import Record, active, audit, difference, seconds

FIXTURES = Path(__file__).resolve().parents[1] / "tests" / "fixtures"


def leg(
    feed: str = "fixture",
    trip: str = "T1",
    route: str = "R1",
    service: str = "WKD",
    start: str = "A",
    end: str = "X",
    dep: str = "08:00:00",
    arr: str = "08:10:00",
    wait: str | None = None,
    seated: bool = False,
) -> Record:
    def key(value: str) -> Record:
        return {"feed": feed, "id": value}

    event = {
        "approximate": False,
        "conditional": False,
        "missing": False,
        "scenario": False,
    }
    return {
        "type": "transit",
        "staySeated": seated,
        "trip": key(trip),
        "route": {"id": key(route)},
        "service": key(service),
        "from": {"stop": key(start)},
        "to": {"stop": key(end)},
        "serviceDate": "2026-07-15",
        "departureTime": dep,
        "arrivalTime": arr,
        "durationSeconds": seconds(arr) - seconds(dep),
        "quality": {
            "board": dict(event),
            "alight": dict(event),
            "expected_wait": wait is not None,
            "frequency_wait": wait,
        },
    }


def candidate(*rides: Record) -> Record:
    return {"journey": {"clockDate": "2026-07-15", "legs": rides}}


class AuditTests(unittest.TestCase):
    def setUp(self) -> None:
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.directory = Path(temp.name)
        for feed in (
            "fixture",
            "through",
            "evidence",
            "headway_dwell",
            "exact_frequency",
        ):
            shutil.copy(FIXTURES / (feed + ".zip"), self.directory)

    def verify(self, *legs: Record) -> Counter[str]:
        line = json.dumps({"type": "route", "candidate": candidate(*legs)})
        return audit(self.directory, [line])

    def test_duplicates_plans_and_no_journey(self) -> None:
        plan = {
            "type": "plan",
            "candidates": [
                candidate(leg()),
                candidate(leg()),
                candidate({"type": "walk"}),
            ],
        }
        report = audit(
            self.directory,
            [json.dumps({"type": "route", "candidate": None}), json.dumps(plan)],
        )
        self.assertEqual(
            report,
            {
                "responses": 2,
                "journeys": 3,
                "rides": 2,
                "scheduled": 2,
                "mismatches": 0,
            },
        )
        for bad in (
            {"type": "route", "candidate": None},
            {"type": "error", "message": "no results"},
        ):
            with self.assertRaises(ValueError):
                audit(self.directory, [json.dumps(bad)])

    def test_wrong_date_offset_and_selectors(self) -> None:
        for error, ride in (
            ("identity", leg(route="R2")),
            ("calendar", {**leg(), "serviceDate": "2026-07-19"}),
            ("day_offset", {**leg(), "serviceOffsetS": 86400}),
            ("calls_or_clocks", leg(start="X", end="A")),
            ("calls_or_clocks", leg(arr="08:10:01")),
            ("calls_or_clocks", leg(dep="08:00:01", arr="08:10:01")),
        ):
            result = self.verify(ride)
            self.assertEqual(result["wrong_" + error], 1)
            self.assertEqual(result["mismatches"], 1)

    def test_source_data_and_cross_feed_rejections(self) -> None:
        wrong = leg()
        wrong["from"]["stop"]["feed"] = "elsewhere"
        live = leg()
        live["quality"]["alight"]["realtime"] = True
        for ride in (wrong, live, leg("missing"), leg(seated=True)):
            with self.assertRaises(ValueError):
                self.verify(ride)

    def test_calendar_exceptions_and_daylight_saving(self) -> None:
        day = dt.date(2024, 3, 10)
        zone = ZoneInfo("America/New_York")
        self.assertEqual(difference(day - dt.timedelta(days=1), day, zone), 82800)
        self.assertEqual(seconds("25:10:03"), 90603)
        self.assertTrue(active(day, {}, "1"))
        self.assertFalse(
            active(
                day,
                {"sunday": "1", "start_date": "20240101", "end_date": "20241231"},
                "2",
            )
        )
        self.assertFalse(active(day, {}, None))

    def test_through_service_requires_a_declared_pair(self) -> None:
        first = leg("through", "A:2", "L:1", "S", "A", "H:1", "08:02:00", "08:12:00")
        second = leg(
            "through",
            "B:1",
            "L:2",
            "S",
            "H:1",
            "B",
            "08:15:00",
            "08:30:00",
            seated=True,
        )
        self.assertEqual(self.verify(first, second)["scheduled"], 2)
        unlinked = leg("through", "A:1", "L:1", "S", "A", "H:1")
        self.assertEqual(self.verify(unlinked, second)["wrong_continuation"], 1)

    def test_interpolation_brackets_and_integer_remainder(self) -> None:
        def inferred(arr: str, mode: str) -> Record:
            ride = leg("evidence", end="M", arr=arr)
            ride["quality"]["alight"].update(
                missing=True, approximate=True, interpolation=mode
            )
            return ride

        self.assertEqual(
            self.verify(inferred("08:05:00", "equal_stops"))["equal_stops"], 1
        )
        self.assertEqual(
            self.verify(inferred("08:05:01", "equal_stops"))["mismatches"], 1
        )
        self.assertEqual(self.verify(inferred("08:06:01", "distance"))["distance"], 1)
        self.assertEqual(self.verify(inferred("08:10:02", "distance"))["mismatches"], 1)

    def test_frequency_phase_dwell_and_period_end(self) -> None:
        def run(feed: str, minute: int, wait: str | None) -> Counter[str]:
            return self.verify(
                leg(
                    feed,
                    "A:1",
                    "L:1",
                    "S",
                    "A",
                    "H:1",
                    f"08:{minute:02d}:00",
                    f"08:{minute + 10:02d}:00",
                    wait,
                )
            )

        self.assertEqual(run("exact_frequency", 5, None)["exact_frequency"], 1)
        for minute in (4, 10):
            self.assertEqual(run("exact_frequency", minute, None)["mismatches"], 1)
        self.assertEqual(run("headway_dwell", 5, "full_headway")["headway_estimate"], 1)
        self.assertEqual(
            run("headway_dwell", 10, "half_headway")["headway_estimate"], 1
        )
        self.assertEqual(run("headway_dwell", 10, "full_headway")["mismatches"], 1)
        self.assertEqual(run("headway_dwell", 2, "half_headway")["mismatches"], 1)
        self.assertEqual(run("headway_dwell", 5, None)["mismatches"], 1)
