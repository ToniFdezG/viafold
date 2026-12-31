"""Fresh graph builders and loopback servers. No paths or reply data leave this layer."""

from dataclasses import dataclass
import http.client
import json
import os
from pathlib import Path
import resource
import signal
import subprocess
import sys
import time

import compare_builds
import compare_http
import measure_http

from . import workloads

CLIENTS = 2
PASSES = 4
REPEATS = 4
TIMEOUT = 15


@dataclass(frozen=True)
class Graph:
    path: Path
    digest: bytes
    metrics: dict[str, float]


@dataclass(frozen=True)
class Observation:
    graph_digest: bytes
    answers: workloads.Answers
    metrics: compare_http.Record


def build(binary: Path, source: Path, graph: Path) -> Graph:
    cost, size, digest = compare_builds.build(
        binary, source, "standard", "local", 0, graph
    )
    return Graph(
        graph,
        digest,
        dict(
            graph_file_bytes=size,
            build_ms=cost["elapsed_s"] * 1000,
            build_cpu_ms=cost["cpu_s"] * 1000,
            build_rss_mib=cost["peak_bytes"] / 2**20,
        ),
    )


def _finish(server: subprocess.Popen[bytes]) -> resource.struct_rusage:
    """Reap just this process. RUSAGE_CHILDREN would include all earlier launches."""
    server.terminate()
    deadline = time.monotonic() + 5
    while True:
        pid, status, usage = os.wait4(server.pid, os.WNOHANG)
        if pid:
            server.returncode = os.waitstatus_to_exitcode(status)
            if server.returncode not in (0, -signal.SIGTERM):
                raise RuntimeError("unexpected server exit")
            return usage
        if time.monotonic() >= deadline:
            server.kill()
            server.wait()
            raise TimeoutError("shutdown timed out")
        time.sleep(0.002)


def serve(
    binary: Path, graph: Graph, queries: list[bytes], expected: workloads.Answers
) -> Observation:
    workload = [(q, str(json.loads(q)["op"])) for q in queries]
    start = time.perf_counter()
    with subprocess.Popen(
        [
            binary,
            "serve",
            graph.path,
            "--port",
            "0",
            "--workers",
            str(CLIENTS),
            "--routing-threads",
            str(CLIENTS),
        ],
        stdin=subprocess.DEVNULL,
        stdout=subprocess.DEVNULL,
        stderr=subprocess.PIPE,
    ) as server:
        try:
            port = measure_http.listening(server, TIMEOUT)
            launch = time.perf_counter() - start
            conn = http.client.HTTPConnection("127.0.0.1", port, timeout=TIMEOUT)
            try:
                begin = time.perf_counter()
                first = measure_http.answer(conn, *workload[0])
                first_ms = (time.perf_counter() - begin) * 1000
            finally:
                conn.close()
            if first != expected.digests[0]:
                raise RuntimeError("first request differs from the CLI")
            report = measure_http.measure(
                port, workload, CLIENTS, PASSES, TIMEOUT, None
            )
            if report["reference_sha256"] != expected.reference:
                raise RuntimeError("serial responses differ from the CLI")
        finally:
            usage = _finish(server)

    report.update(graph.metrics)
    report.update(
        launch_to_listening_ms=launch * 1000,
        first_request_ms=first_ms,
        child_cpu_total_s=usage.ru_utime + usage.ru_stime,
        child_peak_rss_mib=usage.ru_maxrss
        / (2**20 if sys.platform == "darwin" else 1024),
        workers=CLIENTS,
        routing_threads=CLIENTS,
        retry_busy=0,
        queue_timeout_ms=None,
        max_queued=None,
        tcp_nodelay="server_default",
    )
    return Observation(graph.digest, expected, report)
