"""Measure one Viafold child on a fixed, replayable NDJSON workload.

Use as a standalone command on Linux or macOS. Use an info request and
zero replays to isolate loading. Report timings and an output digest
without logging coordinates. Never benchmark production traffic.
"""

import argparse
import hashlib
import json
import resource
import statistics
import subprocess
import sys
import time
from pathlib import Path


def replay(
    child: subprocess.Popen[bytes], requests: list[bytes]
) -> tuple[str, int, int]:
    """Drain each complete response so neither OS pipe can deadlock."""
    assert child.stdin is not None and child.stdout is not None
    digest = hashlib.sha256()
    rows = found = 0
    for request in requests:
        child.stdin.write(request + b"\n")
        child.stdin.flush()
        emitted = 0
        while True:
            line = child.stdout.readline()
            if not line:
                raise RuntimeError("child exited before completing its response")
            digest.update(line)
            record = json.loads(line)
            match record["type"]:
                case "info" if emitted == 0 and json.loads(request) == {"op": "info"}:
                    break
                case "row" | "journey_row" | "duration_row":
                    emitted += 1
                    if record["type"] == "journey_row":
                        found += sum(c["status"] == "found" for c in record["cells"])
                    elif record["type"] == "duration_row":
                        found += sum(s is not None for s in record["duration_s"])
                case "end" if record["rows"] == emitted and emitted > 0:
                    rows += emitted
                    break
                case "route" if emitted == 0:
                    found += int(record["candidate"] is not None)
                    break
                case _:
                    raise RuntimeError("query failed or received unexpected output")
    return digest.hexdigest(), rows, found


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("graph", type=Path)
    parser.add_argument("workload", type=Path)
    parser.add_argument("--binary", type=Path, default=Path("target/release/viafold"))
    parser.add_argument(
        "--repeats", type=int, default=5, help="warm passes after the first (default 5)"
    )
    args = parser.parse_args()
    if args.repeats < 0 or sys.platform not in {"darwin", "linux"}:
        parser.error("use Linux or macOS and a nonnegative repeat count")
    inputs = args.workload.read_bytes().splitlines()
    if not inputs or any(not r.strip() or len(r) >= 1 << 20 for r in inputs):
        parser.error("use nonempty request lines shorter than 1 MiB")
    started = time.perf_counter()
    with subprocess.Popen(
        [args.binary.resolve(), "stream", args.graph],
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
    ) as child:
        try:
            expected = replay(child, inputs)
            first = time.perf_counter() - started
            warm = []
            for _ in range(args.repeats):
                start = time.perf_counter()
                actual = replay(child, inputs)
                warm.append(time.perf_counter() - start)
                if actual != expected:
                    raise RuntimeError("response changed on replay")
        finally:
            assert child.stdin is not None
            child.stdin.close()
            if child.wait() != 0:
                raise RuntimeError("Viafold exited unsuccessfully")
    usage = resource.getrusage(resource.RUSAGE_CHILDREN)
    print(
        json.dumps(
            {
                "requests_per_pass": len(inputs),
                "matrix_rows_per_pass": expected[1],
                "journeys_per_pass": expected[2],
                "response_sha256": expected[0],
                "launch_load_first_pass_ms": round(first * 1000, 3),
                "warm_pass_median_ms": (
                    round(statistics.median(warm) * 1000, 3) if warm else None
                ),
                "passes_including_first": 1 + len(warm),
                "child_cpu_total_s": round(usage.ru_utime + usage.ru_stime, 6),
                "child_peak_rss_mib": round(
                    usage.ru_maxrss / (2**20 if sys.platform == "darwin" else 1024), 2
                ),
                "graph_file_bytes": args.graph.stat().st_size,
            },
            indent=2,
        )
    )


if __name__ == "__main__":
    main()
