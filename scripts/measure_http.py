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

STREAMS = {
    "matrix": "row",
    "journey_matrix": "journey_row",
    "journey_durations": "duration_row",
    "accessibility": "score",
    "assign": "assignment_row",
    "assign_frequency": "assignment_row",
}
SINGLE = {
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


def answer(conn: http.client.HTTPConnection, request: bytes, op: str) -> bytes:
    """Return one digest. Fail on missing, extra or out-of-order frames."""
    conn.request("POST", "/v1/query", request, {"Content-Type": "application/json"})
    digest = hashlib.sha256()
    rows = 0
    complete = False
    summary = False
    with conn.getresponse() as response:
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
            elif kind == "end" and rows > 0 and frame["rows"] == rows:
                complete = True
            else:
                raise RuntimeError("Unexpected frame or failed query")
    if not complete or (STREAMS.get(op) == "assignment_row" and not summary):
        raise RuntimeError("Incomplete response")
    return digest.digest()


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


def measure(
    port: int,
    workload: list[tuple[bytes, str]],
    clients: int,
    passes: int,
    timeout: float,
    reference: Path | None,
) -> dict[str, int | float | str]:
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

    def worker(offset: int) -> list[float]:
        conn = connection()
        latencies = []
        try:
            ready.wait()
            for step in range(len(workload) * (passes // clients)):
                i = (step + offset) % len(workload)
                data, op = workload[i]
                start = time.perf_counter()
                actual = answer(conn, data, op)
                latencies.append(time.perf_counter() - start)
                if actual != expected[i]:
                    raise RuntimeError(f"Response changed for workload line {i + 1}")
        finally:
            conn.close()
        return latencies

    with ThreadPoolExecutor(max_workers=clients) as pool:
        tasks = [pool.submit(worker, i) for i in range(clients)]
        warm = time.perf_counter()
        ready.wait()
        times = [duration for task in tasks for duration in task.result()]
        elapsed = time.perf_counter() - warm
    times.sort()
    if len(times) != passes * len(workload):
        raise RuntimeError("Incomplete workload")
    return {
        "clients": clients,
        "requests_per_pass": len(workload),
        "serial_reference_ms": round(first * 1000, 3),
        "reference_sha256": response_id,
        "workload_sha256": request_id,
        "warm_requests_verified": len(times),
        "warm_elapsed_s": round(elapsed, 6),
        "warm_requests_per_s": round(len(times) / elapsed, 3),
        "warm_p50_ms": round(times[math.ceil(0.50 * len(times)) - 1] * 1000, 3),
        "warm_p95_ms": round(times[math.ceil(0.95 * len(times)) - 1] * 1000, 3),
    }


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("graph", type=Path)
    parser.add_argument("workload", type=Path)
    parser.add_argument("--binary", type=Path, default=Path("target/release/viafold"))
    parser.add_argument("--clients", type=int, default=1, choices=range(1, 9))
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
            str(args.clients),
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
