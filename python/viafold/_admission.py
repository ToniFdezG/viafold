"""Confirm upload permission or recognize an explicit admission refusal."""

import http.client
from email.message import Message

from ._wire import QueryError


class UnknownGraphError(QueryError):
    """The service has no graph configured for the requested ID."""

    code = "unknown_graph"


UNKNOWN = b'{"error":"unknown graph"}'
INVALID = b'{"error":"invalid graph selection"}'
BUSY_RESPONSE = b'{"error":"all query slots busy"}'


def refusal_headers(headers: Message, expected: bytes = BUSY_RESPONSE) -> bool:
    """Require the fixed-length, closing response to an unread upload."""
    return (
        not headers.defects
        and headers.get_all("Content-Length") == [str(len(expected))]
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


def check_selection(response: http.client.HTTPResponse) -> None:
    """Distinguish a known graph error from a generic status or partial reply."""
    if response.status == 404:
        if response.read(len(UNKNOWN) + 1) == UNKNOWN and response.length == 0:
            raise UnknownGraphError("Unknown Viafold graph")


def upload(
    connection: http.client.HTTPConnection, body: bytes, graph_id: str | None = None
) -> bool:
    """Send immediately. A peer can refuse before the write completes."""
    try:
        headers = {"Content-Type": "application/json"}
        if graph_id is not None:
            headers["Viafold-Graph"] = graph_id
        connection.request("POST", "/v1/query", body, headers)
    except (BrokenPipeError, ConnectionResetError):
        # A complete rejection can still be buffered on this socket.
        # Never resend the request or interpret any other reply as success.
        if connection.sock is not None:
            with connection.getresponse() as response:
                check_selection(response)
                if refused(response):
                    return False
        raise
    return True


def admitted(
    connection: http.client.HTTPConnection, size: int, graph_id: str | None = None
) -> bool:
    """Return False only for a complete refusal before the upload."""
    connection.putrequest("POST", "/v1/query")
    connection.putheader("Content-Type", "application/json")
    connection.putheader("Content-Length", str(size))
    connection.putheader("Expect", "100-continue")
    if graph_id is not None:
        connection.putheader("Viafold-Graph", graph_id)
    connection.endheaders()
    if connection.sock is None:
        raise http.client.HTTPException("Missing connection")
    # No final response can precede the upload on success. A refusal
    # closes the connection and cannot leave data for another request.
    with connection.sock.makefile("rb") as stream:
        status = stream.readline(256)
        if status == b"HTTP/1.1 100 Continue\r\n" and stream.readline(3) == b"\r\n":
            return True
        expected = {
            b"HTTP/1.1 503 Service Unavailable\r\n": BUSY_RESPONSE,
            b"HTTP/1.1 404 Not Found\r\n": UNKNOWN,
            b"HTTP/1.1 400 Bad Request\r\n": INVALID,
        }.get(status)
        if expected is not None and refusal_headers(
            http.client.parse_headers(stream), expected
        ):
            if stream.read(len(expected) + 1) == expected:
                if expected == UNKNOWN:
                    raise UnknownGraphError("Unknown Viafold graph")
                if expected == INVALID:
                    raise QueryError("Invalid Viafold graph selection")
                return False
        raise http.client.HTTPException("Unexpected admission response")
