"""Warm, single-client queries over the CLI's pipes, independent of HTTP."""

from collections.abc import Callable
from hashlib import sha256
import json
from pathlib import Path
import subprocess
import time

from http_rate import percentiles
import measure_process

from .workloads import Answers


def _frames(request: bytes) -> int:
    """The public suite asks for one sample, one percentile and no optional frames."""
    query = json.loads(request)
    return 1 if query["op"] == "route" else len(query["origins"]) + 1


def measure(
    binary: Path,
    graph: Path,
    queries: list[bytes],
    expected: Answers,
    passes: int,
    *,
    timeout: float = 60,
    after_replay: Callable[[int], None] | None = None,
) -> dict[str, float]:
    """Check all replies against a separate run. Exclude hashing from latency."""
    requests = [
        (q + b"\n", _frames(q), digest)
        for q, digest in zip(queries, expected.digests, strict=True)
    ]
    if not requests or passes < 1:
        raise ValueError("expected at least one request and one warm pass")
    samples: list[float] = []
    with measure_process.command(
        [binary, "stream", graph],
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
        timeout=timeout,
    ) as trial:
        child = trial.child
        assert child.stdin is not None and child.stdout is not None
        for index in range(passes + 1):
            for payload, frames, digest in requests:
                started = time.perf_counter()
                child.stdin.write(payload)
                child.stdin.flush()
                response = [child.stdout.readline(1 << 20) for _ in range(frames)]
                elapsed = time.perf_counter() - started
                if sha256(b"".join(response)).digest() != digest:
                    raise RuntimeError("stream replay differs from the reference")
                if index:
                    samples.append(elapsed)
        if after_replay is not None:
            after_replay(child.pid)
        child.stdin.close()
        if child.stdout.read(1):
            raise RuntimeError("extra stream output")
    stats = percentiles(samples, "stream")
    return {
        "stream_p50_ms": stats["stream_p50_ms"],
        "stream_p95_ms": stats["stream_p95_ms"],
        "stream_cpu_total_s": trial.cost.cpu_s,
        "stream_peak_rss_mib": trial.cost.peak_bytes / 2**20,
    }
