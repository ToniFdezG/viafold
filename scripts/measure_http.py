"""Measure a fixed workload on one Viafold server with concurrent clients.

Run on Linux or macOS with a non-sensitive NDJSON workload. The first
serial pass provides a reference for each request. Warm clients share one
graph and check every response, including the end of each stream.
"""

import argparse
import hashlib
import http.client
import json
import re
import resource
import selectors
import subprocess
import sys
import time
from collections.abc import Callable
from concurrent.futures import ThreadPoolExecutor
from dataclasses import dataclass, field
from pathlib import Path
from threading import Barrier
from typing import Any

# Isolated mode omits the entry point's directory. Resolve from the
# script itself, independent of the working directory.
if sys.flags.isolated:
    sys.path.insert(0, str(Path(__file__).resolve().parent))
sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "python"))
import http_limits
import http_rate
import http_recovery
import http_work
from http_rate import percentiles
from viafold._admission import BUSY_RESPONSE as BUSY_RESPONSE, admitted, refused, upload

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


class Busy(RuntimeError):
    """The local server explicitly rejected admission."""


class AdmissionConnection(http.client.HTTPConnection):
    """Time the HTTP/1.1 continue handshake separately from the query.

    Viafold sends an empty 100 response when it starts reading the body.
    Do not send an upload until that response is complete.
    """

    admitted_at: float | None = None

    def upload(self, data: bytes) -> None:
        self.admitted_at = None
        try:
            if not admitted(self, len(data)):
                raise Busy("All query slots are busy")
        except http.client.HTTPException:
            raise RuntimeError("Unexpected admission response") from None
        self.admitted_at = time.perf_counter()
        self.send(data)


def answer(conn: http.client.HTTPConnection, request: bytes, op: str) -> bytes:
    """Return one digest. Fail on missing, extra or out-of-order frames."""
    if isinstance(conn, AdmissionConnection):
        conn.upload(request)
    elif not upload(conn, request):
        raise Busy("All query slots are busy")
    digest = hashlib.sha256()
    rows = 0
    complete = False
    summary = False
    with conn.getresponse() as response:
        if not isinstance(conn, AdmissionConnection) and refused(response):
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


@dataclass
class Samples:
    latencies: list[float] = field(default_factory=list)
    admission: list[float] = field(default_factory=list)
    busy: int = 0

    def merge(self, other: "Samples") -> None:
        self.latencies.extend(other.latencies)
        self.admission.extend(other.admission)
        self.busy += other.busy

    def report(self) -> dict[str, int | float]:
        count = len(self.latencies)
        if not count or self.admission and len(self.admission) != count:
            raise RuntimeError("Incomplete latency measurements")
        result: dict[str, int | float] = {
            "warm_requests_verified": count,
            "warm_busy_responses": self.busy,
            "warm_attempts": count + self.busy,
            **percentiles(self.latencies, "warm"),
        }
        if self.admission:
            result.update(percentiles(self.admission, "warm_admission"))
        return result


Connection = Callable[[], http.client.HTTPConnection]
Workload = list[tuple[bytes, str]]


def serial_pass(
    connection: Connection, workload: Workload
) -> tuple[list[bytes], float]:
    conn = connection()
    start = time.perf_counter()
    try:
        replies = [answer(conn, data, op) for data, op in workload]
    finally:
        conn.close()
    return replies, round((time.perf_counter() - start) * 1000, 3)


def verify_recovery(
    connection: Connection, workload: Workload, expected: list[bytes]
) -> dict[str, int | float]:
    """Repeat the serial workload after releasing every worker."""
    recovered, elapsed = serial_pass(connection, workload)
    if recovered != expected:
        raise RuntimeError("Response changed during recovery")
    return {"recovery_requests_verified": len(recovered), "recovery_ms": elapsed}


def fixed_arrivals(
    rate: http_rate.Schedule,
    connection: Connection,
    workload: Workload,
    expected: list[bytes],
    labels: list[str],
    clients: int,
    passes: int,
    work: http_rate.WorkBudget | None,
) -> dict[str, Any]:
    connections = [connection() for _ in range(clients)]

    def send(slot: int, index: int) -> bool:
        conn = connections[slot]
        try:
            actual = answer(conn, *workload[index])
        except Busy:
            conn.close()
            return False
        if actual != expected[index]:
            raise RuntimeError(f"Response changed for workload line {index + 1}")
        return True

    try:
        counts = http_rate.run(rate, labels, clients, passes, send, work=work)
    finally:
        for conn in connections:
            conn.close()
    return {
        "rate_hz": rate.per_second,
        "budget_ms": rate.budget_ms,
        "arrival_counts": counts,
        **verify_recovery(connection, workload, expected),
    }


def measure(
    port: int,
    workload: Workload,
    clients: int,
    passes: int,
    timeout: float,
    reference: Path | None,
    retries: int = 0,
    synchronize_clients: bool = False,
    *,
    by_operation: bool = False,
    measure_admission: bool = False,
    disconnect_after_ms: int | None = None,
    rate: http_rate.Schedule | None = None,
    work: http_rate.WorkBudget | None = None,
) -> dict[str, Any]:
    def connection() -> http.client.HTTPConnection:
        if measure_admission:
            return AdmissionConnection("127.0.0.1", port, timeout=timeout)
        return http.client.HTTPConnection("127.0.0.1", port, timeout=timeout)

    if disconnect_after_ms is not None:
        http_recovery.validate(
            clients,
            passes,
            disconnect_after_ms,
            timeout,
            conflicting_mode=bool(
                rate
                or work
                or retries
                or synchronize_clients
                or measure_admission
                or by_operation
            ),
        )
        http_recovery.check_size(
            len(workload), passes, sum(len(data) for data, _ in workload)
        )
    if rate is not None and (retries or synchronize_clients or measure_admission):
        raise ValueError(
            "Fixed arrivals require independent clients without retries or handshakes"
        )
    if work and (rate is None or len(work.charges) != len(workload)):
        raise ValueError(
            "Work limits require fixed arrivals and one charge per request"
        )
    expected, first_ms = serial_pass(connection, workload)
    response_id = hashlib.sha256(b"".join(expected)).hexdigest()
    request_id = hashlib.sha256(b"\n".join(data for data, _ in workload)).hexdigest()
    if reference is not None:
        baseline = json.loads(reference.read_bytes())
        if baseline["workload_sha256"] != request_id:
            raise RuntimeError("The reference used a different workload")
        if baseline["reference_sha256"] != response_id:
            raise RuntimeError("Response changed between server runs")
    labels = [operation(data, op) if by_operation else "" for data, op in workload]
    identity = {
        "clients": clients,
        "requests_per_pass": len(workload),
        "serial_reference_ms": first_ms,
        "reference_sha256": response_id,
        "workload_sha256": request_id,
    }
    if disconnect_after_ms is not None:
        recovery = http_recovery.run(
            port, workload, clients, passes, disconnect_after_ms, timeout
        )
        return {
            **identity,
            **recovery,
            **verify_recovery(connection, workload, expected),
        }
    if rate is not None:
        return {
            **identity,
            **fixed_arrivals(
                rate, connection, workload, expected, labels, clients, passes, work
            ),
        }
    # Release the clients together. Rotate the first request so that
    # independent loads do not always hit the same cache entry at once.
    ready = Barrier(clients + 1, timeout=timeout)
    group = Barrier(clients, timeout=timeout) if synchronize_clients else None

    names = sorted(set(labels))

    def worker(offset: int) -> dict[str, Samples]:
        conn = connection()
        samples = {name: Samples() for name in names}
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
                sample = samples[labels[i]]
                sample.busy += refused
                sample.latencies.append(duration)
                if isinstance(conn, AdmissionConnection):
                    if (
                        conn.admitted_at is None
                        or not 0 <= conn.admitted_at - start <= duration
                    ):
                        raise RuntimeError("Missing or invalid admission time")
                    sample.admission.append(conn.admitted_at - start)
                if actual != expected[i]:
                    raise RuntimeError(f"Response changed for workload line {i + 1}")
        except BaseException:
            # A failed client must not strand its peers at the next request.
            if group is not None:
                group.abort()
            raise
        finally:
            conn.close()
        return samples

    with ThreadPoolExecutor(max_workers=clients) as pool:
        tasks = [pool.submit(worker, i) for i in range(clients)]
        warm = time.perf_counter()
        ready.wait()
        results = [task.result() for task in tasks]
        elapsed = time.perf_counter() - warm
    totals = Samples()
    for samples in results:
        for sample in samples.values():
            totals.merge(sample)
    count = len(totals.latencies)
    if count != passes * len(workload):
        raise RuntimeError("Incomplete workload")
    report: dict[str, Any] = {
        **identity,
        "synchronize_clients": synchronize_clients,
        "warm_elapsed_s": round(elapsed, 6),
        "warm_requests_per_s": round(count / elapsed, 3),
        "measure_admission": measure_admission,
        **totals.report(),
    }
    if by_operation:
        groups = {}
        for name in names:
            operation_samples = Samples()
            for samples in results:
                operation_samples.merge(samples[name])
            groups[name] = operation_samples.report()
        report["by_operation"] = groups
    return report


def schedule(
    parser: argparse.ArgumentParser, args: argparse.Namespace
) -> http_rate.Schedule | None:
    if args.rate_hz is None and args.budget_ms is None:
        return None
    if args.rate_hz is None or args.budget_ms is None:
        parser.error("Use --rate-hz and --budget-ms together")
    if args.retry_busy or args.synchronize_clients or args.measure_admission:
        parser.error(
            "Use fixed arrivals without retries, synchronization or admission timing"
        )
    try:
        return http_rate.Schedule(args.rate_hz, args.budget_ms)
    except ValueError as error:
        parser.error(str(error))


def read_workload(
    parser: argparse.ArgumentParser,
    args: argparse.Namespace,
    rate: http_rate.Schedule | None,
) -> tuple[Workload, http_rate.WorkBudget | None]:
    if (args.work_unit is None) != (args.max_work is None):
        parser.error("Use --work-unit and --max-work together")
    if args.max_work is not None and rate is None:
        parser.error("Work limits require --rate-hz and --budget-ms")
    charges: list[int] = []
    workload = []
    size = 0
    with args.workload.open("rb") as source:
        for i, line in enumerate(iter(lambda: source.readline((1 << 20) + 2), b""), 1):
            if args.disconnect_after_ms is not None:
                size += len(line)
                try:
                    http_recovery.check_size(i, args.passes, size)
                except ValueError as error:
                    parser.error(str(error))
            if rate is not None and i * args.passes > http_rate.MAX_SAMPLES:
                parser.error(f"Schedule at most {http_rate.MAX_SAMPLES} calls")
            data = line.rstrip(b"\r\n")
            if not data or len(data) >= 1 << 20:
                parser.error(f"Expected a request below 1 MiB on line {i}")
            request = json.loads(data)
            op = request.get("op") if isinstance(request, dict) else None
            if not isinstance(op, str) or (op not in SINGLE and op not in STREAMS):
                parser.error(f"Unsupported HTTP operation on line {i}")
            if args.work_unit is not None:
                try:
                    charges.append(http_work.charge(request, args.work_unit))
                except ValueError as error:
                    parser.error(f"Cannot count work on line {i}. {error}")
            workload.append((data, op))
    if not workload:
        parser.error("Empty workload")
    if args.work_unit is None:
        return workload, None
    try:
        return workload, http_rate.WorkBudget(
            args.work_unit, args.max_work, tuple(charges)
        )
    except ValueError as error:
        parser.error(str(error))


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
    parser.add_argument(
        "--measure-admission",
        action="store_true",
        help="Wait for HTTP 100 before upload and time admission including retries",
    )
    parser.add_argument(
        "--rate-hz",
        type=int,
        help="Schedule this many calls per second without waiting for replies",
    )
    parser.add_argument(
        "--budget-ms",
        type=int,
        help="Measure the deadline from scheduled arrival to verified reply",
    )
    parser.add_argument(
        "--work-unit",
        choices=http_work.UNITS,
        help="Count work in calls, search endpoints or pairs at each supplied time",
    )
    parser.add_argument(
        "--max-work",
        type=int,
        help="Skip a scheduled call when it would exceed this outstanding work limit",
    )
    parser.add_argument(
        "--disconnect-after-ms",
        type=int,
        help="Disconnect after all headers, then time the return of every worker",
    )
    http_limits.add_limits(parser)
    parser.add_argument("--passes", type=int, default=8)
    parser.add_argument("--timeout-s", type=int, default=120)
    parser.add_argument(
        "--reference", type=Path, help="Require agreement with a prior report"
    )
    args = parser.parse_args()
    if sys.platform not in {"darwin", "linux"}:
        parser.error("Use Linux or macOS")
    rate = schedule(parser, args)
    if args.passes <= 0 or args.timeout_s <= 0:
        parser.error("Use positive passes and timeout")
    if rate is None and args.passes % args.clients:
        parser.error("Use a multiple of clients for passes without --rate-hz")
    args.workers = http_limits.workers_for(args.clients, args.workers)
    flags = http_limits.server_flags(
        parser, args, [args.clients], fixed_rate=rate is not None
    )
    if args.disconnect_after_ms is not None:
        if (
            args.clients != args.workers
            or args.queue_timeout_ms is None
            or (args.max_queued or args.workers) < args.clients
        ):
            parser.error(
                "Use one client and at least one waiting place per worker for disconnects"
            )
        try:
            http_recovery.validate(
                args.clients,
                args.passes,
                args.disconnect_after_ms,
                args.timeout_s,
                conflicting_mode=bool(
                    rate
                    or args.retry_busy
                    or args.synchronize_clients
                    or args.by_operation
                    or args.measure_admission
                ),
            )
        except ValueError as error:
            parser.error(str(error))
        flags.extend(["--query-timeout-s", str(args.timeout_s)])
    workload, work = read_workload(parser, args, rate)
    start = time.perf_counter()
    with subprocess.Popen(
        [
            args.binary.resolve(),
            "serve",
            args.graph,
            "--port",
            "0",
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
                measure_admission=args.measure_admission,
                disconnect_after_ms=args.disconnect_after_ms,
                rate=rate,
                work=work,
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
        workers=args.workers,
        retry_busy=args.retry_busy,
        queue_timeout_ms=args.queue_timeout_ms,
        max_queued=args.max_queued,
        tcp_nodelay=args.tcp_nodelay or "server_default",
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
