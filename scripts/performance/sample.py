"""Fresh graph builders and loopback servers. No paths or reply data leave this layer."""

from dataclasses import dataclass
import http.client
import json
from pathlib import Path
import time

import compare_builds
import compare_http
import measure_http
import measure_process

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


def serve(
    binary: Path, graph: Graph, queries: list[bytes], expected: workloads.Answers
) -> Observation:
    workload = [(q, str(json.loads(q)["op"])) for q in queries]
    flags = ["--workers", str(CLIENTS), "--routing-threads", str(CLIENTS)]
    with measure_process.server(binary, graph.path, flags, TIMEOUT) as (
        trial,
        port,
        launch,
    ):
        conn = http.client.HTTPConnection("127.0.0.1", port, timeout=TIMEOUT)
        try:
            begin = time.perf_counter()
            first = measure_http.answer(conn, *workload[0])
            first_ms = (time.perf_counter() - begin) * 1000
        finally:
            conn.close()
        if first != expected.digests[0]:
            raise RuntimeError("first request differs from the CLI")
        report = measure_http.measure(port, workload, CLIENTS, PASSES, TIMEOUT, None)
        if report["reference_sha256"] != expected.reference:
            raise RuntimeError("serial responses differ from the CLI")

    report.update(graph.metrics)
    report.update(
        launch_to_listening_ms=launch * 1000,
        first_request_ms=first_ms,
        child_cpu_total_s=trial.cost.cpu_s,
        child_peak_rss_mib=trial.cost.peak_bytes / 2**20,
        workers=CLIENTS,
        routing_threads=CLIENTS,
        retry_busy=0,
        queue_timeout_ms=None,
        max_queued=None,
        tcp_nodelay="server_default",
    )
    return Observation(graph.digest, expected, report)
