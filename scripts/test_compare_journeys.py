"""Check the compact comparison independently of the routing process."""

import io
import json
from unittest import TestCase
from unittest.mock import MagicMock

import compare_journeys as check


class JourneyComparison(TestCase):
    def test_projection_preserves_status_and_exact_zero(self) -> None:
        cells: list[check.Record] = [
            {"status": "found", "duration_s": 0, "estimated": False},
            {"status": "estimates_required"},
            {"status": "unreachable"},
            {"status": "found", "duration_s": 12, "estimated": True},
        ]
        expected = {
            "duration_s": [0, None, None, 12],
            "estimated": [3],
            "estimates_required": [1],
        }
        self.assertEqual(check.project(cells), expected)
        for key, value in (
            ("estimated", []),
            ("estimates_required", [2]),
            ("duration_s", [None, None, 0, 12]),
        ):
            self.assertNotEqual(
                check.digest(expected), check.digest({**expected, key: value})
            )

    def test_validate_order_length_end_and_count_bytes(self) -> None:
        request = {"origins": [[0, 0]], "destinations": [[0, 0]], "at_s": [123]}
        axes = {
            "type": "duration_row",
            "origin": 0,
            "sample": 0,
            "at_s": 123,
            "arrive_by": False,
        }
        payload = {"duration_s": [0], "estimated": [], "estimates_required": []}
        for change, count in (
            ({}, 1),
            ({"sample": 1}, 1),
            ({"duration_s": []}, 1),
            ({}, 0),
        ):
            frames = [{**axes, **payload, **change}, {"type": "end", "rows": count}]
            raw = b"".join(json.dumps(f).encode() + b"\n" for f in frames)
            proc = MagicMock(stdout=io.BytesIO(raw))
            stream = check.Stream(proc)
            rows = check.rows(stream, request, "journey_durations")
            if change or not count:
                with self.assertRaises(RuntimeError):
                    list(rows)
            else:
                self.assertEqual(list(rows), [payload])
                self.assertEqual(stream.response_bytes, len(raw))
