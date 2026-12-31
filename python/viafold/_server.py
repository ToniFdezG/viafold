"""Lifetime of a private child running the local HTTP service."""

import os
import re
import subprocess
from collections.abc import Iterator, Sequence
from contextlib import contextmanager
from queue import Empty, Queue
from threading import Thread
from typing import TypedDict, TypeVar, Unpack

from ._client import PathLike, _binary, _check_startup
from ._http import (
    HttpGraphs,
    HttpNetwork,
    _admission_option,
    _positive,
    _record_bytes,
    _seconds,
)
from ._wire import ViafoldError


def _read_port(child: subprocess.Popen[bytes], port: Queue[int]) -> None:
    """Parse the single startup line and drain later notices without logging data."""
    assert child.stderr is not None
    line = child.stderr.readline(128)
    match = re.fullmatch(rb"Listening on http://127\.0\.0\.1:(\d{1,5})\n", line)
    port.put(int(match[1]) if match is not None else 0)
    while child.stderr.read(4096):
        pass


@contextmanager
def _listen(
    command: list[PathLike], timeout: float, shutdown_timeout_s: int | None
) -> Iterator[int]:
    owner = os.getpid()
    port: Queue[int] = Queue(maxsize=1)
    try:
        child = subprocess.Popen(
            command,
            stdin=subprocess.DEVNULL,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.PIPE,
        )
    except OSError:
        raise ViafoldError("Could not start the local Viafold server") from None
    reader = Thread(target=_read_port, args=(child, port), daemon=True)
    try:
        reader.start()
        try:
            number = port.get(timeout=timeout)
        except Empty:
            raise ViafoldError("Timed out starting Viafold") from None
        if not 1 <= number <= 65_535 or child.poll() is not None:
            _check_startup(child)
            raise ViafoldError("Viafold could not open the graph or start the server")
        yield number
    finally:
        if os.getpid() == owner:
            if child.poll() is None:
                child.terminate()
            try:
                # Give an explicitly requested drain time to finish. The
                # existing three-second limit remains for ordinary contexts.
                child.wait(timeout=(shutdown_timeout_s or 0) + 3)
            except subprocess.TimeoutExpired:
                child.kill()
                child.wait()
            if reader.ident is not None:
                reader.join()
            assert child.stderr is not None
            child.stderr.close()


class ServerOptions(TypedDict, total=False):
    """Options shared by serve and serve_graphs. Times use the indicated units."""

    workers: int
    routing_threads: int | None
    queue_timeout_ms: int | None
    max_queued: int | None
    wait_for_admission: bool
    query_timeout_s: int | None
    max_connections: int | None
    connection_timeout_s: int | None
    shutdown_timeout_s: int | None
    timeout_s: float
    startup_timeout_s: float
    max_record_bytes: int
    refresh_s: int | None
    binary: PathLike | None


_Client = TypeVar("_Client", HttpNetwork, HttpGraphs)


@contextmanager
def _service(
    client_type: type[_Client],
    target: list[PathLike],
    extras: list[PathLike],
    /,
    *,
    workers: int = 1,
    routing_threads: int | None = None,
    queue_timeout_ms: int | None = None,
    max_queued: int | None = None,
    wait_for_admission: bool = False,
    query_timeout_s: int | None = None,
    max_connections: int | None = None,
    connection_timeout_s: int | None = None,
    shutdown_timeout_s: int | None = None,
    timeout_s: float = 120,
    startup_timeout_s: float = 120,
    max_record_bytes: int = 64 << 20,
    refresh_s: int | None = None,
    binary: PathLike | None = None,
) -> Iterator[_Client]:
    if _positive(workers, "workers") > 8:
        raise ValueError("workers must be at most 8")
    if routing_threads is not None and not (
        workers <= _positive(routing_threads, "routing_threads") <= workers * 8
    ):
        raise ValueError("Use one to eight routing threads per worker in total")
    if max_queued is not None and queue_timeout_ms is None:
        raise ValueError("max_queued requires queue_timeout_ms")
    _admission_option(wait_for_admission)
    _seconds(startup_timeout_s, "startup_timeout_s")
    _seconds(timeout_s, "timeout_s")
    _record_bytes(max_record_bytes)
    command: list[PathLike] = [
        _binary(binary),
        "serve",
        *target,
        "--port",
        "0",
        "--workers",
        str(workers),
    ]
    if routing_threads is not None:
        command.extend(["--routing-threads", str(routing_threads)])
    for name, value, limit in (
        ("queue-timeout-ms", queue_timeout_ms, 10_000),
        ("max-queued", max_queued, 65_535),
        ("query-timeout-s", query_timeout_s, 86_400),
        ("max-connections", max_connections, 65_535),
        ("connection-timeout-s", connection_timeout_s, 86_400),
        ("shutdown-timeout-s", shutdown_timeout_s, 86_400),
        ("refresh-s", refresh_s, 86_400),
    ):
        if value is not None:
            if _positive(value, name) > limit:
                raise ValueError(f"{name} must be at most {limit}")
            command.extend(["--" + name, str(value)])
    command.extend(extras)
    waiting = (max_queued or workers) if queue_timeout_ms is not None else 0
    capacity = min(workers + waiting, max_connections or 128)
    with _listen(command, startup_timeout_s, shutdown_timeout_s) as port:
        with client_type(
            port,
            max_connections=capacity,
            wait_for_admission=wait_for_admission,
            timeout_s=timeout_s,
            max_record_bytes=max_record_bytes,
        ) as client:
            yield client


@contextmanager
def serve(
    graph: PathLike,
    *,
    updates: Sequence[tuple[str, int, PathLike]] = (),
    max_age_s: int | None = None,
    **options: Unpack[ServerOptions],
) -> Iterator[HttpNetwork]:
    """Run one graph on an ephemeral loopback port until context exit.

    Local processes can access the unauthenticated service. Use only on
    trusted hosts. Join client threads and finish or close row iterators
    before exiting this context. On POSIX, the child stops accepting
    connections on exit. Set shutdown_timeout_s to allow extra time
    for requests in progress. The parent force-stops the child after
    the requested interval plus three seconds, or after three seconds
    if no interval is given. Windows termination is immediate.

    queue_timeout_ms enables one waiting request per worker. Use
    max_queued to change that total without adding routing threads.
    Set wait_for_admission to withhold each body until the server
    admits its request. It affects only this client.
    max_connections limits accepted sockets and can reduce the client
    pool below the worker and queue capacity. connection_timeout_s
    bounds a complete header or a stalled write, including idle waits
    for the next header. Set query_timeout_s separately for routing.
    """
    extras: list[PathLike] = []
    for feed, date, path in updates:
        extras.extend(["--updates", feed, str(date), path])
    if max_age_s is not None:
        extras.extend(["--max-age-s", str(_positive(max_age_s, "max_age_s"))])
    with _service(HttpNetwork, [graph], extras, **options) as client:
        yield client


@contextmanager
def serve_graphs(
    manifest: PathLike, **options: Unpack[ServerOptions]
) -> Iterator[HttpGraphs]:
    """Start a loopback service and share one pool across configured IDs.

    Use pool.network(graph_id) to select a graph without opening a socket.
    Close iterators and join readers before leaving this context. The same
    server limits and shutdown rules as serve apply. Each graph's files,
    memory reservations and realtime sources belong in the manifest.
    """
    with _service(HttpGraphs, ["--graphs", manifest], [], **options) as pool:
        yield pool
