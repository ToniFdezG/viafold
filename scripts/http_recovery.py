"""Time the return of worker slots after disconnecting on loopback."""

from contextlib import ExitStack, closing
from dataclasses import dataclass
import http.client
import json
import selectors
import socket
import time

from check_http import admitted, finish, upload_headers
from http_rate import percentiles

# Bound retained request bytes and the number of short-lived sockets.
MAX_INPUT_BYTES = 16 << 20
MAX_DISCONNECTS = 4096


def validate(
    clients: int,
    passes: int,
    delay_ms: int,
    timeout: float,
    *,
    conflicting_mode: bool,
) -> None:
    if conflicting_mode:
        raise ValueError("Run disconnects separately from other load modes")
    if not 1 <= clients <= 8 or passes <= 0 or passes % clients:
        raise ValueError(
            "Use one client per worker and a multiple of clients for passes"
        )
    if not 0 < timeout <= 86_400:
        raise ValueError(
            "Use a socket and query timeout of 1..86400 seconds for disconnects"
        )
    if not 0 <= delay_ms <= 10_000 or delay_ms >= 1000 * timeout:
        raise ValueError("Use a delay of 0..10000 ms below the socket timeout")


def check_size(count: int, passes: int, size: int) -> None:
    if not 1 <= count * passes <= MAX_DISCONNECTS:
        raise ValueError(f"Use 1..{MAX_DISCONNECTS} disconnected requests")
    if size > MAX_INPUT_BYTES:
        raise ValueError("Use at most 16 MiB of requests for disconnects")


@dataclass(frozen=True, slots=True)
class Recovery:
    """One observation per burst. All times are elapsed seconds."""

    headers: float
    delay: float
    first: float
    last: float


def inventory(port: int, timeout: float) -> bytes:
    with closing(
        http.client.HTTPConnection("127.0.0.1", port, timeout=timeout)
    ) as conn:
        conn.request("GET", "/v1/info")
        with conn.getresponse() as response:
            data = response.read()
            info = json.loads(data)
            if (
                response.status != 200
                or not isinstance(info, dict)
                or info.get("type") != "info"
            ):
                raise RuntimeError("Cannot verify graph inventory")
            return data


def reclaim(
    clients: list[socket.socket], port: int, start: float, timeout: float
) -> tuple[float, float]:
    """Withhold all bodies until the last worker grants admission."""
    head = upload_headers(port)
    with selectors.DefaultSelector() as waiting:
        for client in clients:
            waiting.register(client, selectors.EVENT_READ, client)
            client.sendall(head)
        times = []
        while waiting.get_map():
            remaining = timeout - (time.perf_counter() - start)
            if remaining <= 0 or not (ready := waiting.select(remaining)):
                raise TimeoutError("Not all workers accepted a replacement")
            for key, _ in ready:
                client = key.data
                waiting.unregister(client)
                remaining = timeout - (time.perf_counter() - start)
                if remaining <= 0:
                    raise TimeoutError("Admission deadline passed")
                client.settimeout(remaining)
                admitted(client)
                client.settimeout(timeout)
                times.append(time.perf_counter() - start)
    return times[0], times[-1]


def burst(
    port: int,
    request: bytes,
    workers: int,
    delay_ms: int,
    timeout: float,
    expected: bytes,
) -> Recovery:
    def connections(stack: ExitStack) -> list[socket.socket]:
        return [
            stack.enter_context(socket.create_connection(("127.0.0.1", port), timeout))
            for _ in range(workers)
        ]

    with ExitStack() as probes, ExitStack() as original:
        active = connections(original)
        replacements = connections(probes)
        head = upload_headers(port, len(request))
        for client in active:
            client.sendall(head)
        for client in active:
            admitted(client)
        start = time.perf_counter()
        for client in active:
            client.sendall(request)
        replies = [original.enter_context(http.client.HTTPResponse(s)) for s in active]
        for reply in replies:
            reply.begin()
            if (
                reply.status != 200
                or reply.getheader("Content-Type") != "application/x-ndjson"
            ):
                raise RuntimeError("Expected a query response before disconnecting")
        opened = time.perf_counter()
        if delay_ms:
            time.sleep(delay_ms / 1000)
        closed = time.perf_counter()
        for client in active:
            client.shutdown(socket.SHUT_RDWR)
        original.close()
        first, last = reclaim(replacements, port, closed, timeout)
        for client in replacements:
            finish(client, expected)
        return Recovery(opened - start, closed - opened, first, last)


def run(
    port: int,
    workload: list[tuple[bytes, str]],
    clients: int,
    passes: int,
    delay_ms: int,
    timeout: float,
) -> dict[str, int | float]:
    """Use one identical request per worker, then move to the next line."""
    validate(clients, passes, delay_ms, timeout, conflicting_mode=False)
    check_size(len(workload), passes, sum(len(data) for data, _ in workload))
    expected = inventory(port, timeout)
    samples = [
        burst(port, data, clients, delay_ms, timeout, expected)
        for _ in range(passes // clients)
        for data, _ in workload
    ]
    return {
        "disconnect_after_ms": delay_ms,
        "bursts": len(samples),
        "disconnected": clients * len(samples),
        "replacement_replies_verified": clients * len(samples),
        **percentiles([s.headers for s in samples], "response_headers"),
        **percentiles([s.delay for s in samples], "observed_delay"),
        **percentiles([s.first for s in samples], "first_admission"),
        **percentiles([s.last for s in samples], "last_admission"),
    }
