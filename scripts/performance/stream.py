"""Warm, single-client queries over the CLI's pipes, independent of HTTP."""

from hashlib import sha256
import json
import os
from pathlib import Path
import subprocess
from threading import Timer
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
) -> dict[str, float]:
    """Check all replies against a separate run. Exclude hashing from latency."""
    requests = [
        (q + b"\n", _frames(q), digest)
        for q, digest in zip(queries, expected.digests, strict=True)
    ]
    if not requests or passes < 1:
        raise ValueError("expected at least one request and one warm pass")
    samples: list[float] = []
    with (
        measure_process.meter() as meter,
        subprocess.Popen(
            [*meter.prefix, binary, "stream", graph],
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.DEVNULL,
            start_new_session=True,
        ) as child,
    ):
        assert child.stdin is not None and child.stdout is not None
        # A partial response can otherwise leave both sides waiting for input.
        timer = Timer(
            timeout, measure_process.stop_group, args=(child,), kwargs={"force": True}
        )
        timer.start()
        try:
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
            child.stdin.close()
            if child.stdout.read(1):
                raise RuntimeError("extra stream output")
            _, status, usage = os.wait4(child.pid, 0)
            child.returncode = os.waitstatus_to_exitcode(status)
            if child.returncode:
                raise RuntimeError("stream replay failed")
        finally:
            timer.cancel()
            timer.join()
            if child.poll() is None:
                measure_process.stop_group(child, force=True)
        stats = percentiles(samples, "stream")
        return {
            "stream_p50_ms": stats["stream_p50_ms"],
            "stream_p95_ms": stats["stream_p95_ms"],
            "stream_cpu_total_s": usage.ru_utime + usage.ru_stime,
            "stream_peak_rss_mib": meter.peak_bytes(usage) / 2**20,
        }
