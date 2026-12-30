"""Check the generated boarding workload without retaining generated networks."""

from pathlib import Path
import tempfile
import unittest

from make_schedules import generate, timetable


def seconds(clock: str) -> int:
    hours, minutes, seconds = map(int, clock.split(":"))
    return (hours * 60 + minutes) * 60 + seconds


class ScheduleTests(unittest.TestCase):
    def test_departure_crossings_only_between_terminals(self) -> None:
        for overtake in (False, True):
            with self.subTest(overtake=overtake):
                rows = timetable(1024, overtake)["stop_times"].splitlines()[1:]
                self.assertEqual(len(rows), 1024 * 32)
                pairs = zip(rows[:32], rows[32:64], strict=True)
                for pos, (earlier, later) in enumerate(pairs):
                    _, first_arrival, first_departure, stop, sequence = earlier.split(
                        ","
                    )
                    _, next_arrival, next_departure, second, _ = later.split(",")
                    self.assertEqual(stop, second)
                    self.assertEqual(int(sequence), pos + 1)
                    self.assertLess(seconds(first_arrival), seconds(next_arrival))
                    difference = seconds(first_departure) - seconds(next_departure)
                    self.assertEqual(
                        difference, 1 if overtake and 0 < pos < 31 else -56
                    )
                    self.assertLess(
                        seconds(first_departure) - seconds(first_arrival), 60
                    )

    def test_invalid_load_and_dwell(self) -> None:
        for trips, cross in [(0, False), (8193, False), (96, True), (976, True)]:
            with self.assertRaises(ValueError):
                timetable(trips, cross)

    def test_archives_are_reproducible_without_replacing_inputs(self) -> None:
        with tempfile.TemporaryDirectory() as work:
            a = Path(work) / "a"
            b = Path(work) / "b"
            generate(a, 96, False)
            generate(b, 96, False)
            with self.assertRaises(FileExistsError):
                generate(b, 1, False)
            for name in ("grid.zip", "grid.osm.pbf"):
                self.assertEqual((a / name).read_bytes(), (b / name).read_bytes())
