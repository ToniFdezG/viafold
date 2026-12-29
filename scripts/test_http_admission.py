"""Measure the time up to permission to send each request body."""

import io
import unittest
from unittest.mock import MagicMock, patch

import measure_http as measure


def reply(data: bytes) -> measure.AdmissionConnection:
    conn = measure.AdmissionConnection("127.0.0.1")
    sock = MagicMock()
    sock.makefile.return_value = io.BytesIO(data)
    conn.sock = sock
    return conn


class AdmissionTests(unittest.TestCase):
    def test_require_the_whole_acknowledgement_before_sending(self) -> None:
        conn = reply(b"HTTP/1.1 100 Continue\r\n\r\n")
        with (
            patch.object(conn, "send") as send,
            patch("measure_http.time.perf_counter", return_value=2.5),
        ):
            conn.upload(b"body")
            headers, upload = send.call_args_list
            self.assertIn(b"Expect: 100-continue\r\n", headers.args[0])
            self.assertIn(b"Content-Length: 4\r\n", headers.args[0])
            self.assertEqual(upload.args, (b"body",))
        self.assertEqual(conn.admitted_at, 2.5)

    def test_do_not_retry_an_error_after_permission_to_upload(self) -> None:
        conn = reply(b"HTTP/1.1 100 Continue\r\n\r\n")
        response = MagicMock(status=503, length=0)
        response.read.return_value = measure.BUSY_RESPONSE
        with (
            patch.object(conn, "send") as send,
            patch.object(conn, "getresponse") as response_context,
        ):
            response_context.return_value.__enter__.return_value = response
            with self.assertRaisesRegex(RuntimeError, "503"):
                measure.request_with_retry(conn, b"body", "info", 1, 0)
            self.assertEqual(send.call_count, 2)

    def test_missing_wait_values_are_never_counted_as_zero(self) -> None:
        with self.assertRaisesRegex(RuntimeError, "Incomplete"):
            measure.Samples([0.1, 0.1], [0.01]).report()
        self.assertNotIn("warm_admission_p50_ms", measure.Samples([0.1]).report())

    def test_only_the_exact_busy_reply_can_retry_before_upload(self) -> None:
        body = measure.BUSY_RESPONSE
        headers = (
            b"HTTP/1.1 503 Service Unavailable\r\nConnection: close\r\n"
            + f"Content-Length: {len(body)}\r\n\r\n".encode()
        )
        for data in (
            headers + body,
            headers + b"x" * len(body),
            headers + body[:-1],
            headers + body + b"!",
            headers.replace(b"close", b"keep-alive") + body,
            headers.replace(b"503", b"500") + body,
            headers.replace(b"Content-Length:", b"Content-Length: 3\r\nContent-Length:")
            + body,
            headers.replace(
                b"Connection:", b"Transfer-Encoding: chunked\r\nConnection:"
            )
            + body,
            b"HTTP/1.1 100 Continue\r\n",
            b"",
        ):
            conn = reply(data)
            with self.subTest(data=data), patch.object(conn, "send") as send:
                with self.assertRaises(RuntimeError) as error:
                    conn.upload(b"body")
                self.assertEqual(
                    isinstance(error.exception, measure.Busy), data == headers + body
                )
                self.assertIsNone(conn.admitted_at)
                self.assertEqual(send.call_count, 1)

    def test_report_the_complete_wait_including_previous_attempts(self) -> None:
        def verified(
            conn: measure.AdmissionConnection,
            data: bytes,
            op: str,
            retries: int,
            client: int,
        ) -> tuple[bytes, int]:
            conn.admitted_at = 11.25
            return data, 3

        with (
            patch("measure_http.answer", return_value=b"data"),
            patch("measure_http.request_with_retry", new=verified),
            patch(
                "measure_http.time.perf_counter",
                side_effect=[1.0, 2.0, 3.0, 10.0, 12.0, 13.0],
            ),
        ):
            report = measure.measure(
                0,
                [(b"data", "info")],
                1,
                1,
                1,
                None,
                3,
                by_operation=True,
                measure_admission=True,
            )
        for sample in (report, report["by_operation"]["info"]):
            self.assertEqual(sample["warm_requests_verified"], 1)
            self.assertEqual(sample["warm_attempts"], 4)
            self.assertEqual(sample["warm_admission_p50_ms"], 1250)
            self.assertEqual(sample["warm_admission_p99_ms"], 1250)
            self.assertEqual(sample["warm_p99_ms"], 2000)
