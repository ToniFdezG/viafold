"""Concurrent, read-only client for a trusted local Viafold server."""

import http.client
import os
import re
import select
import sys
from collections.abc import Generator, Iterator, Mapping
from contextlib import contextmanager
from threading import Lock
from types import TracebackType
from typing import Literal, Self

from ._admission import (
    BUSY_RESPONSE,
    admitted,
    check_selection,
    refusal_headers,
    upload,
)
from ._queries import Queries
from ._types import Record
from ._wire import GRAPH_EXITS, QueryError, Reply, ViafoldError, encode


class BusyError(ViafoldError):
    """No client connection or server query slot was available."""

    def __init__(self, source: Literal["client", "server"]) -> None:
        self.source = source
        super().__init__(f"Viafold {source} capacity exhausted")


class WorkerUnavailableError(ViafoldError):
    """The service could not start a worker after admitting this request."""


class SnapshotUnavailableError(ViafoldError):
    """The selected graph or its updates were unavailable or expired."""


class GraphCapacityError(ViafoldError):
    """The service could not reserve enough memory to run this query."""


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
    check_selection(response)
    if response.status == 503:
        body = response.read(128)
        if response.length:
            # A bounded read that stops short of both the declared length
            # and the read limit saw an early EOF. Retain the general error
            # for a refusal longer than the client's limit.
            if len(body) < 128:
                raise ViafoldError(
                    "Incomplete Viafold refusal", code="engine_interrupted"
                )
            raise ViafoldError("Unexpected Viafold refusal size")
        if (
            not confirmed
            and body == BUSY_RESPONSE
            and refusal_headers(response.headers)
            and response.length == 0
        ):
            raise BusyError("server")
        if body == b'{"error":"request worker unavailable"}' and response.length == 0:
            raise WorkerUnavailableError("Viafold could not start a request worker")
        if body == b'{"error":"snapshot unavailable"}':
            code = response.getheader("Viafold-Error")
            if response.length == 0 and code in GRAPH_EXITS.values():
                raise SnapshotUnavailableError(
                    "Could not open the saved graph", code=code
                )
            raise SnapshotUnavailableError("Viafold graph or snapshot unavailable")
        if body == b'{"error":"graph capacity unavailable"}' and response.length == 0:
            raise GraphCapacityError("Viafold graph capacity unavailable")
    if response.status in (400, 413):
        raise QueryError("Viafold rejected the request", code="invalid_query")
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


class HttpGraphs:
    """Share one bounded connection pool across threads and graph IDs.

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
            raise ViafoldError("Open a new HTTP pool in the child process")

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

    def network(self, graph_id: str) -> "HttpGraph":
        """Select one ID without opening a socket or allocating a new pool."""
        return HttpGraph(self, graph_id)

    @contextmanager
    def _slot(self) -> Iterator[None]:
        # Admit before encoding. A rejected caller never holds another
        # copy of the input or waits for a busy network to finish.
        self._check_owner()
        with self._lock:
            if self._closed:
                raise ViafoldError("The network is closed")
            if self._active >= self._capacity:
                raise BusyError("client")
            self._active += 1
        try:
            yield
        finally:
            if os.getpid() == self._owner:
                with self._lock:
                    self._active -= 1

    @contextmanager
    def _connection(self) -> Iterator[http.client.HTTPConnection]:
        # Independent views can borrow the same socket in turn. Selection
        # is always per request, including the first after reconnection.
        # Encoding a caller's mapping may have invoked arbitrary Python.
        self._check_owner()
        with self._lock:
            connection = self._idle.pop() if self._idle else None
        try:
            if connection is not None and not _alive(connection):
                connection.close()
                connection = None
            if connection is None:
                connection = http.client.HTTPConnection(
                    "127.0.0.1", self._port, timeout=self._timeout
                )
            yield connection
            if os.getpid() == self._owner and connection.sock is not None:
                with self._lock:
                    if not self._closed:
                        self._idle.append(connection)
                        connection = None
        except (OSError, http.client.HTTPException):
            raise ViafoldError(
                "Cannot complete the local Viafold response", code="engine_interrupted"
            ) from None
        finally:
            # An inherited lock might be held by a thread that only
            # exists in the parent. Close the local file descriptor.
            if connection is not None:
                connection.close()


def _selection(graph_id: str) -> str:
    if (
        type(graph_id) is not str
        or re.fullmatch(r"[a-zA-Z0-9_-]{1,64}", graph_id) is None
    ):
        raise ValueError(
            "Use 1 to 64 ASCII letters, digits, hyphens or underscores for graph_id"
        )
    return graph_id


class _Reader(Queries):
    _pool: HttpGraphs
    _id: str | None

    @property
    def port(self) -> int:
        """Local server port."""
        return self._pool.port

    @property
    def graph_id(self) -> str | None:
        """ID sent with every request, or None for a fixed server."""
        return self._id

    @property
    def closed(self) -> bool:
        """Whether the owning pool has stopped admitting queries."""
        return self._pool.closed

    def ready(self) -> bool:
        """Probe readiness without loading or retaining a graph.

        For a named view, False includes cold, expired or publishing
        revisions. Unknown IDs and failed probes raise exceptions.
        """
        headers = {} if self._id is None else {"Viafold-Graph": self._id}
        with self._pool._slot(), self._pool._connection() as connection:
            connection.request("GET", "/readyz", headers=headers)
            with connection.getresponse() as response:
                check_selection(response)
                if response.status == 400:
                    raise QueryError("Invalid Viafold graph selection")
                body = response.read(128)
                if (
                    response.length == 0
                    and response.getheader("Content-Type") == "application/json"
                ):
                    if response.status == 200 and body == b'{"status":"ready"}':
                        return True
                    if response.status == 503 and body == b'{"status":"unavailable"}':
                        return False
                raise ViafoldError("Unexpected Viafold readiness response")

    @contextmanager
    def _response(
        self, request: Mapping[str, object]
    ) -> Iterator[tuple[Reply, http.client.HTTPResponse]]:
        with self._pool._slot():
            op, body = encode(request, local=False)
            reply = Reply(op, request)
            with self._pool._connection() as connection:
                if self._pool._wait:
                    if not admitted(connection, len(body), self._id):
                        raise BusyError("server")
                    connection.send(body)
                elif not upload(connection, body, self._id):
                    raise BusyError("server")
                del body
                with connection.getresponse() as response:
                    _check(response, confirmed=self._pool._wait)
                    yield reply, response

    def records(self, request: Mapping[str, object]) -> Generator[Record, None, None]:
        """Stream a single operation. Only a verified response can reuse its socket."""
        with self._response(request) as (reply, response):
            while not reply.complete:
                line = response.readline(self._pool._limit + 1)
                if len(line) > self._pool._limit:
                    raise ViafoldError("Viafold record exceeds max_record_bytes")
                record = reply.read(line)
                del line
                if reply.complete and (response.length or response.read(1)):
                    raise ViafoldError("Unexpected data after the final record")
                if record is not None:
                    yield record
                    self._pool._check_owner()
                    del record


class HttpGraph(_Reader):
    """A read-only graph view. Its HttpGraphs owner controls all connections."""

    def __init__(self, pool: HttpGraphs, graph_id: str) -> None:
        self._id = _selection(graph_id)
        self._pool = pool


class HttpNetwork(_Reader):
    """A thread-safe client with its own bounded connection pool.

    Omit graph_id for a fixed graph or pass a configured ID for a
    multi-graph server. Use HttpGraphs for multiple IDs in one pool.
    Close iterators before exiting the context. Requests never retry.
    """

    def __init__(
        self,
        port: int = 8787,
        *,
        graph_id: str | None = None,
        max_connections: int = 8,
        wait_for_admission: bool = False,
        timeout_s: float = 120,
        max_record_bytes: int = 64 << 20,
    ) -> None:
        self._id = None if graph_id is None else _selection(graph_id)
        self._pool = HttpGraphs(
            port,
            max_connections=max_connections,
            wait_for_admission=wait_for_admission,
            timeout_s=timeout_s,
            max_record_bytes=max_record_bytes,
        )

    def __enter__(self) -> Self:
        self._pool.__enter__()
        return self

    def __exit__(
        self,
        exc_type: type[BaseException] | None,
        exc: BaseException | None,
        traceback: TracebackType | None,
    ) -> None:
        self.close()

    def close(self) -> None:
        """Close idle sockets and let active readers finish independently."""
        self._pool.close()
