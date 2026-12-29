"""Verify the installed framing rules and the loopback client."""

import json
import unittest

import viafold
from viafold._wire import Reply


class Framing(unittest.TestCase):
    def test_assignment_requires_exactly_one_final_summary(self) -> None:
        row = b'{"type":"assignment_row","kind":"pair"}\n'
        total = b'{"type":"assignment_row","kind":"summary"}\n'
        for op in ("assign", "assign_frequency"):
            with self.subTest(op=op):
                missing = Reply(op)
                missing.read(row)
                with self.assertRaises(viafold.ViafoldError):
                    missing.read(b'{"type":"end","rows":1}\n')
                self.assertFalse(missing.complete)
                for extra in (row, total):
                    after = Reply(op)
                    after.read(total)
                    with self.assertRaises(viafold.ViafoldError):
                        after.read(extra)
                valid = Reply(op)
                self.assertEqual(valid.read(row), json.loads(row))
                self.assertEqual(valid.read(total), json.loads(total))
                self.assertIsNone(valid.read(b'{"type":"end","rows":2}\n'))
                self.assertTrue(valid.complete)

    def test_malformed_streams_and_query_failures_remain_distinct(self) -> None:
        row = b'{"type":"row"}\n'
        for invalid in (
            b'{"type":"end","rows":true}\n',
            b'{"type":"end","rows":0}\n',
            b'{"type":"info"}\n',
            b'{"type":"end","rows":1}',
            b'{"type":3}\n',
            b"[]\n",
            b"{\n",
            b"",
        ):
            state = Reply("matrix")
            self.assertEqual(state.read(row), json.loads(row))
            with self.assertRaises(viafold.ViafoldError):
                state.read(invalid)
            self.assertFalse(state.complete)
        failed = Reply("matrix")
        failed.read(row)
        with self.assertRaises(viafold.QueryError):
            failed.read(b'{"type":"error","message":"cancelled"}\n')
        self.assertTrue(failed.complete)
        with self.assertRaises(viafold.ViafoldError):
            failed.read(row)

    def test_one_reply_does_not_consume_the_following_query(self) -> None:
        state = Reply("route")
        data = b'{"type":"route","candidate":null}\n'
        self.assertIsNone(state.read(data)["candidate"])
        self.assertTrue(state.complete)
        with self.assertRaises(viafold.ViafoldError):
            state.read(data)


if __name__ == "__main__":
    unittest.main()
