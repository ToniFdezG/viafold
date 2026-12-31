"""Measure an installed HTTP client with synthetic, pre-encoded uploads.

Run once per process on Linux or macOS. A JSON info request padded with
spaces isolates transport cost. Only aggregate counts and timings leave
the process. Use a disposable graph built from the public fixture.
"""

import argparse
import json
import math
import resource
import sys
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from threading import Barrier
from unittest.mock import patch

import viafold

if sys.flags.isolated:
    sys.path.insert(0, str(Path(__file__).resolve().parent))
import measure_process

INFO = b'{"op":"info"}'


def peak_mib(usage: resource.struct_rusage) -> float:
    return round(usage.ru_maxrss / (2**20 if sys.platform == "darwin" else 1024), 3)


def measure(
    graph: Path, size: int, clients: int, calls: int, wait: bool
) -> dict[str, float | int]:
    body = INFO.ljust(size, b" ")

    def encoded(*args: object, **kwargs: object) -> tuple[str, bytes]:
        return "info", body

    flags = [
        "--workers",
        "8",
        "--routing-threads",
        "8",
        "--queue-timeout-ms",
        "10000",
        "--max-queued",
        "24",
    ]
    with (
        measure_process.server(viafold.executable(), graph, flags, 30) as (
            trial,
            port,
            launch,
        ),
        viafold.HttpNetwork(
            port, max_connections=32, wait_for_admission=wait
        ) as client,
    ):
        listening = time.perf_counter()
        expected = client.info()
        first = time.perf_counter()
        ready = Barrier(clients + 1, timeout=30)

        def worker() -> list[float]:
            latencies = []
            ready.wait()
            for _ in range(calls // clients):
                start = time.perf_counter()
                response = client.info()
                latencies.append(time.perf_counter() - start)
                if response != expected:
                    raise RuntimeError(
                        "The installed client received a different reply"
                    )
            return latencies

        # Every thread uses the same immutable bytes. The socket pool,
        # transmission, server decoding and reply parsing are unmodified.
        with (
            patch("viafold._http.encode", new=encoded),
            ThreadPoolExecutor(max_workers=clients) as pool,
        ):
            tasks = [pool.submit(worker) for _ in range(clients)]
            warm = time.perf_counter()
            ready.wait()
            times = [value for task in tasks for value in task.result()]
            elapsed = time.perf_counter() - warm

    if len(times) != calls:
        raise RuntimeError("Incomplete workload")
    times.sort()
    python = resource.getrusage(resource.RUSAGE_SELF)
    return {
        "wait_for_admission": wait,
        "clients": clients,
        "upload_bytes": size,
        "graph_file_bytes": graph.stat().st_size,
        "warm_requests_verified": len(times),
        "launch_to_listening_ms": round(1000 * launch, 3),
        "serial_reference_ms": round(1000 * (first - listening), 3),
        "warm_elapsed_s": round(elapsed, 6),
        "server_cpu_s": round(trial.cost.cpu_s, 6),
        "server_peak_mib": round(trial.cost.peak_bytes / 2**20, 3),
        "client_cpu_s": round(python.ru_utime + python.ru_stime, 6),
        "client_peak_mib": peak_mib(python),
        **{
            f"warm_p{p}_ms": round(times[math.ceil(p * calls / 100) - 1] * 1000, 3)
            for p in (50, 95, 99)
        },
    }


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("graph", type=Path)
    parser.add_argument("--bytes", type=int, default=65_536, dest="size")
    parser.add_argument("--clients", type=int, default=32, choices=range(1, 33))
    parser.add_argument("--calls", type=int, default=1024)
    parser.add_argument("--wait-for-admission", action="store_true")
    args = parser.parse_args()
    if not len(INFO) <= args.size <= 1 << 20:
        parser.error("Use an upload between 13 bytes and 1 MiB")
    if not 1 <= args.calls <= 1_000_000 or args.calls % args.clients:
        parser.error("Use a positive multiple of clients up to 1000000")
    result = measure(
        args.graph, args.size, args.clients, args.calls, args.wait_for_admission
    )
    print(json.dumps(result, indent=2))


if __name__ == "__main__":
    main()
