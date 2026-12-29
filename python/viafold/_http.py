"""Concurrent, read-only client for a trusted local Viafold server."""

import http.client
import sys
import os
import select
from collections.abc import Generator, Iterator, Mapping
from contextlib import contextmanager
from threading import Lock
from types import TracebackType
from typing import Literal, Self

from ._admission import BUSY_RESPONSE, admitted, refusal_headers, upload
from ._queries import Queries
from ._types import Record
from ._wire import QueryError, Reply, ViafoldError, encode


class BusyError(ViafoldError):
    """No client connection or server query slot was available."""

    def __init__(self, source: Literal["client", "server"]) -> None:
        self.source = source
        super().__init__(f"Viafold {source} capacity exhausted")


class SnapshotUnavailableError(ViafoldError):
    """The operator must provide a current realtime snapshot."""


def _positive(value: int, name: str) -> int:
    if type(value) is not int or value < 1:
        raise ValueError(f"{name} must be a positive integer")
    return value


def _seconds(value: float, name: str) -> float:
    if type(value) not in (int, float) or not 0 < value <= 86_400:
        raise ValueError(f"{name} must be positive and at most 86400 seconds")
    return value


def _record_bytes(value: int) -> int:
    if _positive(value, "max_record_bytes") >= sys.maxsize:
        raise ValueError("max_record_bytes is too large")
    return value


def _admission_option(value: bool) -> bool:
    if type(value) is not bool:
        raise ValueError("wait_for_admission must be a boolean")
    return value


def _check(response: http.client.HTTPResponse, *, confirmed: bool) -> None:
    if response.status == 200:
        if response.getheader("Content-Type") != "application/x-ndjson":
            raise ViafoldError("Invalid response type from Viafold")
        return
    if response.status == 503:
        body = response.read(128)
        if response.length:
            raise ViafoldError("Incomplete Viafold refusal")
        if (
            not confirmed
            and body == BUSY_RESPONSE
            and refusal_headers(response.headers)
            and response.length == 0
        ):
            raise BusyError("server")
        if body == b'{"error":"snapshot unavailable"}':
            raise SnapshotUnavailableError("Realtime snapshot unavailable")
    if response.status in (400, 413):
        raise QueryError("Viafold rejected the request")
    raise ViafoldError(f"Unexpected Viafold HTTP status {response.status}")


def _alive(connection: http.client.HTTPConnection) -> bool:
    """An idle socket with EOF, an error or extra bytes cannot be reused."""
    stream = connection.sock
    if stream is None:
        return False
    try:
        # No request is outstanding. Any readable data here, even an
        # empty read from a peer closing a keep-alive connection, means
        # this client should start with a clean connection.
        readable, _, failed = select.select([stream], [], [stream], 0)
    except (OSError, ValueError):
        return False
    return not readable and not failed


class HttpNetwork(Queries):
    """Share a bounded pool of connections to 127.0.0.1 across threads.

    Construct a new handle after forking. Use a context manager and finish
    or close each iterator. Opening a handle starts no child process. The
    first request opens the first socket. The client never retries a call.
    Set wait_for_admission to wait for permission before uploading a body.
    This costs a round trip but avoids sending large rejected requests.
    """

    def __init__(
        self,
        port: int = 8787,
        *,
        max_connections: int = 8,
        wait_for_admission: bool = False,
        timeout_s: float = 120,
        max_record_bytes: int = 64 << 20,
    ) -> None:
        self._port = _positive(port, "port")
        if self._port > 65_535:
            raise ValueError("port must be at most 65535")
        self._capacity = _positive(max_connections, "max_connections")
        self._wait = _admission_option(wait_for_admission)
        self._timeout = _seconds(timeout_s, "timeout_s")
        self._limit = _record_bytes(max_record_bytes)
        self._owner = os.getpid()
        self._lock = Lock()
        self._closed = False
        self._active = 0
        self._idle: list[http.client.HTTPConnection] = []

    @property
    def port(self) -> int:
        """Local server port."""
        return self._port

    def _check_owner(self) -> None:
        if self._owner != os.getpid():
            raise ViafoldError("Open a new HttpNetwork in the child process")

    @property
    def closed(self) -> bool:
        """Whether the pool has stopped admitting queries."""
        self._check_owner()
        with self._lock:
            return self._closed

    def __enter__(self) -> Self:
        if self.closed:
            raise ViafoldError("The network is closed")
        return self

    def __exit__(
        self,
        exc_type: type[BaseException] | None,
        exc: BaseException | None,
        traceback: TracebackType | None,
    ) -> None:
        self.close()

    def close(self) -> None:
        """Close idle sockets. Active readers may finish on their own sockets."""
        self._check_owner()
        with self._lock:
            self._closed = True
            idle, self._idle = self._idle, []
        for connection in idle:
            connection.close()

    @contextmanager
    def _response(
        self, request: Mapping[str, object]
    ) -> Iterator[tuple[str, http.client.HTTPResponse]]:
        self._check_owner()
        # Reserve capacity before encoding. A rejected caller never holds
        # an additional copy of its payload or waits behind another query.
        with self._lock:
            if self._closed:
                raise ViafoldError("The network is closed")
            if self._active >= self._capacity:
                raise BusyError("client")
            connection = self._idle.pop() if self._idle else None
            self._active += 1
        reusable = connection is not None
        try:
            op, body = encode(request, local=False)
            if connection is not None and not _alive(connection):
                reusable = False
                connection.close()
                connection = None
            if connection is None:
                connection = http.client.HTTPConnection(
                    "127.0.0.1", self._port, timeout=self._timeout
                )
            reusable = False
            if self._wait:
                if not admitted(connection, len(body)):
                    raise BusyError("server")
                connection.send(body)
            elif not upload(connection, body):
                raise BusyError("server")
            del body
            with connection.getresponse() as response:
                _check(response, confirmed=self._wait)
                yield op, response
            reusable = connection.sock is not None
        except (OSError, http.client.HTTPException):
            raise ViafoldError("Cannot complete the local Viafold response") from None
        finally:
            # An inherited lock might be held by a thread that only
            # exists in the parent. Close the local file descriptor.
            if os.getpid() == self._owner:
                with self._lock:
                    self._active -= 1
                    if connection is not None and reusable and not self._closed:
                        self._idle.append(connection)
                        connection = None
            if connection is not None:
                connection.close()

    def records(self, request: Mapping[str, object]) -> Generator[Record, None, None]:
        """Stream a single operation. Only a verified response can reuse its socket."""
        with self._response(request) as (op, response):
            reply = Reply(op)
            while not reply.complete:
                line = response.readline(self._limit + 1)
                if len(line) > self._limit:
                    raise ViafoldError("Viafold record exceeds max_record_bytes")
                record = reply.read(line)
                del line
                if reply.complete and (response.length or response.read(1)):
                    raise ViafoldError("Unexpected data after the final record")
                if record is not None:
                    yield record
                    self._check_owner()
                    del record
