"""Confirm upload permission or recognize an explicit admission refusal."""

import http.client
from email.message import Message

BUSY_RESPONSE = b'{"error":"all query slots busy"}'


def refusal_headers(headers: Message) -> bool:
    """Require the fixed-length, closing response to an unread upload."""
    return (
        not headers.defects
        and headers.get_all("Content-Length") == [str(len(BUSY_RESPONSE))]
        and headers.get_all("Connection") == ["close"]
        and "Content-Encoding" not in headers
        and "Transfer-Encoding" not in headers
    )


def refused(response: http.client.HTTPResponse) -> bool:
    """Check the complete reply before treating a write failure as busy."""
    return (
        response.status == 503
        and refusal_headers(response.headers)
        and response.read(len(BUSY_RESPONSE) + 1) == BUSY_RESPONSE
        and response.length == 0
    )


def upload(connection: http.client.HTTPConnection, body: bytes) -> bool:
    """Send immediately. A peer can refuse before the write completes."""
    try:
        connection.request(
            "POST", "/v1/query", body, {"Content-Type": "application/json"}
        )
    except (BrokenPipeError, ConnectionResetError):
        # A complete rejection can still be buffered on this socket.
        # Never resend the request or interpret any other reply as success.
        if connection.sock is not None:
            with connection.getresponse() as response:
                if refused(response):
                    return False
        raise
    return True


def admitted(connection: http.client.HTTPConnection, size: int) -> bool:
    """Return False only for a complete refusal before the upload."""
    connection.putrequest("POST", "/v1/query")
    connection.putheader("Content-Type", "application/json")
    connection.putheader("Content-Length", str(size))
    connection.putheader("Expect", "100-continue")
    connection.endheaders()
    if connection.sock is None:
        raise http.client.HTTPException("Missing connection")
    # No final response can precede the upload on success. A refusal
    # closes the connection and cannot leave data for another request.
    with connection.sock.makefile("rb") as stream:
        status = stream.readline(256)
        if status == b"HTTP/1.1 503 Service Unavailable\r\n":
            headers = http.client.parse_headers(stream)
            if (
                refusal_headers(headers)
                and stream.read(len(BUSY_RESPONSE) + 1) == BUSY_RESPONSE
            ):
                return False
        if status != b"HTTP/1.1 100 Continue\r\n" or stream.readline(3) != b"\r\n":
            raise http.client.HTTPException("Unexpected admission response")
    return True
