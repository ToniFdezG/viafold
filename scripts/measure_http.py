"""Measure a fixed workload on one Viafold server with concurrent clients.

Run on Linux or macOS with a non-sensitive NDJSON workload. The first
serial pass provides a reference for each request. Warm clients share one
graph and check every response, including the end of each stream.
"""

import argparse
import hashlib
import http.client
import json
import math
import re
import resource
import selectors
import subprocess
import sys
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from threading import Barrier
from typing import Any

STREAMS = {
    "matrix": "row",
    "journey_matrix": "journey_row",
    "journey_durations": "duration_row",
    "accessibility": "score",
    "assign": "assignment_row",
    "assign_frequency": "assignment_row",
    "supply": "supply_row",
    "fleet": "fleet_row",
}
SINGLE = {
    "facilities",
    "catchment",
    "clock",
    "routes",
    "stops",
    "info",
    "alerts",
    "snap",
    "stop_access",
    "stop_board",
    "timetable",
    "station_path",
    "route",
    "plan",
    "journey_window",
    "via",
    "reach",
}


BUSY_RESPONSE = b'{"error":"all query slots busy"}'


class Busy(RuntimeError):
    """The local server explicitly rejected admission."""


def answer(conn: http.client.HTTPConnection, request: bytes, op: str) -> bytes:
    """Return one digest. Fail on missing, extra or out-of-order frames."""
    conn.request("POST", "/v1/query", request, {"Content-Type": "application/json"})
    digest = hashlib.sha256()
    rows = 0
    complete = False
    summary = False
    with conn.getresponse() as response:
        if (
            response.status == 503
            and response.read(len(BUSY_RESPONSE) + 1) == BUSY_RESPONSE
            and not response.length
        ):
            raise Busy("All query slots are busy")
        if (
            response.status != 200
            or response.getheader("Content-Type") != "application/x-ndjson"
        ):
            raise RuntimeError(f"Unexpected HTTP response ({response.status})")
        for line in response:
            if complete or not line.endswith(b"\n"):
                raise RuntimeError("Extra or truncated response")
            digest.update(line)
            frame = json.loads(line)
            kind = frame["type"]
            if op in SINGLE and kind == op:
                complete = True
            elif op in STREAMS and kind == STREAMS[op]:
                if summary:
                    raise RuntimeError("Assignment row after summary")
                summary = kind == "assignment_row" and frame.get("kind") == "summary"
                rows += 1
            elif (
                kind == "end"
                and op in STREAMS
                and (rows > 0 or op == "supply")
                and type(frame.get("rows")) is int
                and frame["rows"] == rows
            ):
                complete = True
            else:
                raise RuntimeError("Unexpected frame or failed query")
    if not complete or (STREAMS.get(op) == "assignment_row" and not summary):
        raise RuntimeError("Incomplete response")
    return digest.digest()


def request_with_retry(
    conn: http.client.HTTPConnection,
    request: bytes,
    op: str,
    retries: int,
    client: int,
) -> tuple[bytes, int]:
    """Retry explicit admission failures only. Include backoff in the latency."""
    busy = 0
    while True:
        try:
            return answer(conn, request, op), busy
        except Busy:
            # The server can decline admission before consuming the upload.
            # A fresh connection avoids reusing a closing HTTP/1 stream.
            conn.close()
            if busy >= retries:
                raise
            # Deterministically stagger retries without changing the workload.
            cap_ms = 1 << min(busy, 6)
            fraction = ((client + 1) * 37 + busy * 13) % 101 / 100
            time.sleep(cap_ms * (0.5 + 0.5 * fraction) / 1000)
            busy += 1


def listening(child: subprocess.Popen[bytes], timeout: float) -> int:
    assert child.stderr is not None
    with selectors.DefaultSelector() as selector:
        selector.register(child.stderr, selectors.EVENT_READ)
        if not selector.select(timeout):
            raise TimeoutError("Server startup timed out")
    address = re.fullmatch(
        rb"Listening on http://127\.0\.0\.1:(\d+)\n", child.stderr.readline()
    )
    if not address:
        raise RuntimeError("Server failed to start on loopback")
    return int(address[1])


def operation(data: bytes, op: str) -> str:
    """Group by a known operation and, where supported, its direction."""
    if op not in SINGLE and op not in STREAMS:
        raise ValueError("Unsupported operation")
    if op in {"plan", "via", "journey_window"}:
        query = json.loads(data)["query"]
    elif op in {"route", "journey_matrix", "journey_durations"}:
        query = json.loads(data)
    else:
        return op
    clock = "arrive_by" if query.get("arrive_by") is True else "depart_at"
    return f"{op}.{clock}"


def summarize(times: list[float], busy: int) -> dict[str, int | float]:
    """Nearest-rank latencies for verified requests, including any retries."""
    times.sort()
    return {
        "warm_requests_verified": len(times),
        "warm_busy_responses": busy,
        "warm_attempts": len(times) + busy,
        **{
            f"warm_p{p}_ms": round(times[math.ceil(p * len(times) / 100) - 1] * 1000, 3)
            for p in (50, 95, 99)
        },
    }


def measure(
    port: int,
    workload: list[tuple[bytes, str]],
    clients: int,
    passes: int,
    timeout: float,
    reference: Path | None,
    retries: int = 0,
    synchronize_clients: bool = False,
    *,
    by_operation: bool = False,
) -> dict[str, Any]:
    def connection() -> http.client.HTTPConnection:
        return http.client.HTTPConnection("127.0.0.1", port, timeout=timeout)

    conn = connection()
    start = time.perf_counter()
    try:
        expected = [answer(conn, data, op) for data, op in workload]
    finally:
        conn.close()
    first = time.perf_counter() - start
    response_id = hashlib.sha256(b"".join(expected)).hexdigest()
    request_id = hashlib.sha256(b"\n".join(data for data, _ in workload)).hexdigest()
    if reference is not None:
        baseline = json.loads(reference.read_bytes())
        if baseline["workload_sha256"] != request_id:
            raise RuntimeError("The reference used a different workload")
        if baseline["reference_sha256"] != response_id:
            raise RuntimeError("Response changed between server runs")
    # Release the clients together. Rotate the first request so that
    # independent loads do not always hit the same cache entry at once.
    ready = Barrier(clients + 1, timeout=timeout)
    group = Barrier(clients, timeout=timeout) if synchronize_clients else None

    labels = [operation(data, op) if by_operation else "" for data, op in workload]
    names = sorted(set(labels))

    def worker(offset: int) -> tuple[dict[str, list[float]], dict[str, int]]:
        conn = connection()
        latencies: dict[str, list[float]] = {name: [] for name in names}
        busy = dict.fromkeys(names, 0)
        try:
            ready.wait()
            for step in range(len(workload) * (passes // clients)):
                if group is not None:
                    group.wait()
                    i = step % len(workload)
                else:
                    i = (step + offset) % len(workload)
                data, op = workload[i]
                start = time.perf_counter()
                actual, refused = request_with_retry(conn, data, op, retries, offset)
                duration = time.perf_counter() - start
                name = labels[i]
                busy[name] += refused
                latencies[name].append(duration)
                if actual != expected[i]:
                    raise RuntimeError(f"Response changed for workload line {i + 1}")
        except BaseException:
            # A failed client must not strand its peers at the next request.
            if group is not None:
                group.abort()
            raise
        finally:
            conn.close()
        return latencies, busy

    with ThreadPoolExecutor(max_workers=clients) as pool:
        tasks = [pool.submit(worker, i) for i in range(clients)]
        warm = time.perf_counter()
        ready.wait()
        results = [task.result() for task in tasks]
        elapsed = time.perf_counter() - warm
    times = [t for values, _ in results for samples in values.values() for t in samples]
    if len(times) != passes * len(workload):
        raise RuntimeError("Incomplete workload")
    refusals = {name: sum(busy[name] for _, busy in results) for name in names}
    report: dict[str, Any] = {
        "clients": clients,
        "synchronize_clients": synchronize_clients,
        "requests_per_pass": len(workload),
        "serial_reference_ms": round(first * 1000, 3),
        "reference_sha256": response_id,
        "workload_sha256": request_id,
        "warm_elapsed_s": round(elapsed, 6),
        "warm_requests_per_s": round(len(times) / elapsed, 3),
        **summarize(times, sum(refusals.values())),
    }
    if by_operation:
        report["by_operation"] = {
            name: summarize(
                [t for values, _ in results for t in values[name]], refusals[name]
            )
            for name in names
        }
    return report


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("graph", type=Path)
    parser.add_argument("workload", type=Path)
    parser.add_argument("--binary", type=Path, default=Path("target/release/viafold"))
    parser.add_argument("--clients", type=int, default=1, choices=range(1, 65))
    parser.add_argument(
        "--synchronize-clients",
        action="store_true",
        help="Send the same request together and wait for every client before advancing",
    )
    parser.add_argument(
        "--by-operation",
        action="store_true",
        help="Also report warm latencies and attempts by operation and journey direction",
    )
    parser.add_argument("--workers", type=int, choices=range(1, 9))
    parser.add_argument("--routing-threads", type=int)
    parser.add_argument("--retry-busy", type=int, default=0)
    parser.add_argument("--queue-timeout-ms", type=int)
    parser.add_argument("--passes", type=int, default=8)
    parser.add_argument("--timeout-s", type=int, default=120)
    parser.add_argument(
        "--reference", type=Path, help="Require agreement with a prior report"
    )
    args = parser.parse_args()
    if sys.platform not in {"darwin", "linux"}:
        parser.error("Use Linux or macOS")
    if args.passes <= 0 or args.passes % args.clients or args.timeout_s <= 0:
        parser.error(
            "Use a positive multiple of clients for passes and a positive timeout"
        )
    workers = args.workers or min(args.clients, 8)
    if not 0 <= args.retry_busy <= 100:
        parser.error("Use 0..100 retries per request")
    flags = []
    capacity = workers
    if args.queue_timeout_ms is not None:
        if not 1 <= args.queue_timeout_ms <= 10000:
            parser.error("Use 1..10000 milliseconds for queued requests")
        flags.extend(["--queue-timeout-ms", str(args.queue_timeout_ms)])
        capacity += workers
    if args.clients > capacity and not args.retry_busy:
        parser.error("Use --retry-busy for more clients than active and waiting slots")
    if args.routing_threads is not None:
        if not workers <= args.routing_threads <= 8 * workers:
            parser.error("Use from one to eight routing threads per worker in total")
        flags.extend(["--routing-threads", str(args.routing_threads)])
    workload = []
    with args.workload.open("rb") as source:
        for i, line in enumerate(source, 1):
            data = line.rstrip(b"\r\n")
            if not data or len(data) >= 1 << 20:
                parser.error(f"Expected a request below 1 MiB on line {i}")
            request = json.loads(data)
            op = request.get("op") if isinstance(request, dict) else None
            if not isinstance(op, str) or (op not in SINGLE and op not in STREAMS):
                parser.error(f"Unsupported HTTP operation on line {i}")
            workload.append((data, op))
    if not workload:
        parser.error("Empty workload")
    start = time.perf_counter()
    with subprocess.Popen(
        [
            args.binary.resolve(),
            "serve",
            args.graph,
            "--port",
            "0",
            "--workers",
            str(workers),
            *flags,
        ],
        stdin=subprocess.DEVNULL,
        stdout=subprocess.DEVNULL,
        stderr=subprocess.PIPE,
    ) as child:
        try:
            port = listening(child, args.timeout_s)
            launch = time.perf_counter() - start
            result = measure(
                port,
                workload,
                args.clients,
                args.passes,
                args.timeout_s,
                args.reference,
                args.retry_busy,
                args.synchronize_clients,
                by_operation=args.by_operation,
            )
        finally:
            child.terminate()
            try:
                child.wait(timeout=5)
            except subprocess.TimeoutExpired:
                child.kill()
                child.wait()
                raise
    # The server is the sole subprocess in this standalone invocation.
    usage = resource.getrusage(resource.RUSAGE_CHILDREN)
    result.update(
        workers=workers,
        retry_busy=args.retry_busy,
        queue_timeout_ms=args.queue_timeout_ms,
        routing_threads=args.routing_threads
        if args.routing_threads is not None
        else "server_default",
        launch_to_listening_ms=round(launch * 1000, 3),
        child_cpu_total_s=round(usage.ru_utime + usage.ru_stime, 6),
        child_peak_rss_mib=round(
            usage.ru_maxrss / (2**20 if sys.platform == "darwin" else 1024), 2
        ),
        child_minor_faults=usage.ru_minflt,
        child_major_faults=usage.ru_majflt,
        graph_file_bytes=args.graph.stat().st_size,
    )
    print(json.dumps(result, indent=2))


if __name__ == "__main__":
    main()
