"""Classify refused uploads without resending a request or exposing its body."""

import io
import sys
import unittest
from email.message import Message
from pathlib import Path
from unittest.mock import MagicMock, patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "python"))
import viafold

BUSY = b'{"error":"all query slots busy"}'
REJECTED = (
    b"HTTP/1.1 503 Service Unavailable\r\nConnection: close\r\n"
    + f"Content-Length: {len(BUSY)}\r\n\r\n".encode()
)


def connection(status: int = 503, data: bytes = BUSY) -> MagicMock:
    conn = MagicMock()
    reply = conn.getresponse.return_value.__enter__.return_value
    reply.status = status
    reply.length = 0
    reply.read.return_value = data
    headers = Message()
    headers["Content-Length"] = str(len(BUSY))
    headers["Connection"] = "close"
    reply.headers = headers
    return conn


class UploadAdmission(unittest.TestCase):
    def assert_error(
        self, client: viafold.HttpNetwork, conn: MagicMock, *, refused: bool = False
    ) -> None:
        with patch("http.client.HTTPConnection", return_value=conn) as start:
            with self.assertRaises(viafold.ViafoldError) as failure:
                client.info()
        error = failure.exception
        if refused:
            assert isinstance(error, viafold.BusyError)
            self.assertEqual(error.source, "server")
        else:
            self.assertIs(type(error), viafold.ViafoldError)
        self.assertNotIn("sensitive", str(error))
        start.assert_called_once()
        conn.close.assert_called_once()

    def test_a_failed_write_can_still_have_a_complete_refusal(self) -> None:
        with viafold.HttpNetwork(max_connections=1) as client:
            for status, data in (
                (503, BUSY),
                (503, BUSY[:-1]),
                (503, BUSY + b"extra"),
                (503, b'{"error":"snapshot unavailable"}'),
                (500, BUSY),
                (200, BUSY),
            ):
                for error in (BrokenPipeError, ConnectionResetError):
                    with self.subTest(status=status, data=data, error=error):
                        conn = connection(status, data)
                        conn.request.side_effect = error("sensitive")
                        self.assert_error(
                            client, conn, refused=status == 503 and data == BUSY
                        )
                        conn.request.assert_called_once()
                        conn.getresponse.assert_called_once()

    def test_do_not_extend_timeouts_or_read_an_absent_connection(self) -> None:
        with viafold.HttpNetwork() as client:
            for error in (TimeoutError, ConnectionResetError):
                with self.subTest(error=error):
                    conn = connection()
                    conn.request.side_effect = error("sensitive")
                    if error is ConnectionResetError:
                        conn.sock = None
                    self.assert_error(client, conn)
                    conn.getresponse.assert_not_called()
                    conn.request.assert_called_once()

    def test_uncertain_framing_is_never_an_explicit_refusal(self) -> None:
        with viafold.HttpNetwork() as client:
            for name, value in (
                ("Content-Length", str(len(BUSY))),
                ("Connection", "keep-alive"),
                ("Transfer-Encoding", "chunked"),
                ("Content-Encoding", "gzip"),
            ):
                for error in (None, BrokenPipeError):
                    with self.subTest(header=name, error=error):
                        conn = connection()
                        conn.request.side_effect = error
                        reply = conn.getresponse.return_value.__enter__.return_value
                        reply.headers[name] = value
                        self.assert_error(client, conn)
                        conn.request.assert_called_once()

    def test_wait_for_explicit_permission_before_sending(self) -> None:
        confirmed = b"HTTP/1.1 100 Continue\r\n\r\n"
        with viafold.HttpNetwork(wait_for_admission=True) as client:
            for response in (
                confirmed,
                confirmed[:-2],
                b"HTTP/1.1 200 OK\r\n\r\n",
                b"HTTP/1.1 403 Forbidden\r\n\r\nsensitive",
                b"",
            ):
                with self.subTest(response=response):
                    conn = connection()
                    conn.sock.makefile.return_value = io.BytesIO(response)
                    # After permission, even a complete busy response is ambiguous.
                    self.assert_error(client, conn)
                    conn.request.assert_not_called()
                    conn.endheaders.assert_called_once_with()
                    if response == confirmed:
                        conn.send.assert_called_once_with(b'{"op":"info"}' + b"\n")
                        conn.getresponse.assert_called_once_with()
                    else:
                        conn.send.assert_not_called()
                        conn.getresponse.assert_not_called()

    def test_refused_upload_skips_the_body_and_releases_capacity(self) -> None:
        with viafold.HttpNetwork(max_connections=1, wait_for_admission=True) as client:
            for data in (BUSY[:-1], BUSY + b"x", BUSY):
                with self.subTest(data=data):
                    conn = connection()
                    conn.sock.makefile.return_value = io.BytesIO(REJECTED + data)
                    self.assert_error(client, conn, refused=data == BUSY)
                    conn.request.assert_not_called()
                    conn.send.assert_not_called()
