"""Compare verified HTTP workloads on two local Viafold binaries.

Each process supplies one complete measurement including startup.
Use per-pair changes to reduce bias from changing host speed. By default
only disagreements fail. Supply a budget on a controlled host to also
fail if the median cost increase exceeds that percentage.
"""

import argparse
from collections.abc import Callable
import hashlib
import json
import math
from pathlib import Path
import statistics
import subprocess
import sys
from typing import Any

Record = dict[str, Any]
LIMITED = ("child_cpu_total_s", "child_peak_rss_mib", "warm_p50_ms", "warm_p95_ms")
METRICS = LIMITED + (
    "warm_p99_ms",
    "launch_to_listening_ms",
    "serial_reference_ms",
    "warm_elapsed_s",
    "warm_requests_per_s",
)
IDENTITY = (
    "workload_sha256",
    "reference_sha256",
    "requests_per_pass",
    "warm_requests_verified",
    "graph_file_bytes",
)


CONCURRENCY = (
    "clients",
    "workers",
    "routing_threads",
    "retry_busy",
    "queue_timeout_ms",
    "synchronize_clients",
)


def compare(pairs: list[tuple[Record, Record]], budget: float | None) -> Record:
    """Compare like for like. The caller chooses any regression budget."""
    first = pairs[0][0]
    for pair in pairs:
        for report in pair:
            if any(report[k] != first[k] for k in (*IDENTITY, *CONCURRENCY)):
                raise RuntimeError(
                    "workload, concurrency or answers changed between runs"
                )
            verified = report["warm_requests_verified"]
            busy = report["warm_busy_responses"]
            if (
                not 0 <= busy <= verified * report["retry_busy"]
                or report["warm_attempts"] != verified + busy
            ):
                raise RuntimeError("inconsistent attempt count")
    metrics = {}
    failures = []
    for key in METRICS:
        values = [(a[key], b[key]) for a, b in pairs]
        if any(not math.isfinite(v) or v <= 0 for row in values for v in row):
            raise ValueError(
                f"{key} must be positive and finite. Increase the workload"
            )
        ratio = statistics.median(b / a for a, b in values)
        if key in LIMITED and budget is not None and ratio > 1 + budget / 100:
            failures.append(key)
        metrics[key] = {
            "baseline": statistics.median(a for a, _ in values),
            "candidate": statistics.median(b for _, b in values),
            "change_pct": round(100 * (ratio - 1), 4),
        }
    return {
        **{k: first[k] for k in (*IDENTITY, *CONCURRENCY)},
        "warm_totals": {
            name: {
                key: sum(pair[i][key] for pair in pairs)
                for key in (
                    "warm_requests_verified",
                    "warm_busy_responses",
                    "warm_attempts",
                )
            }
            for i, name in enumerate(("baseline", "candidate"))
        },
        "metrics": metrics,
        "regressions": failures,
    }


def run(
    binaries: tuple[str, str],
    clients: list[int],
    repeats: int,
    sample: Callable[[str, int], Record],
    budget: float | None,
) -> list[Record]:
    """Hold concurrency fixed while alternating the order of the binaries."""
    groups: dict[int, list[tuple[Record, Record]]] = {c: [] for c in clients}
    expected: Record | None = None
    # Reversing both loops together assigns the same binary to every
    # transition between client counts. Even a self-check can then show
    # a repeatable difference in CPU time and latency.
    for c in clients:
        for i in range(repeats):
            order = 1 if i % 2 == 0 else -1
            records = []
            for binary in binaries[::order]:
                row = sample(binary, c)
                if expected is None:
                    expected = row
                if row["clients"] != c or any(row[k] != expected[k] for k in IDENTITY):
                    raise RuntimeError("client count, workload or answers changed")
                records.append(row)
            a, b = records[::order]
            groups[c].append((a, b))
    return [compare(pairs, budget) for pairs in groups.values()]


def fingerprint(file: Path) -> str:
    with file.open("rb") as source:
        return hashlib.file_digest(source, "sha256").hexdigest()


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("graph", type=Path)
    parser.add_argument("workload", type=Path)
    parser.add_argument("--baseline", type=Path, required=True)
    parser.add_argument("--binary", type=Path, default=Path("target/release/viafold"))
    parser.add_argument(
        "--clients", type=int, nargs="+", default=[1, 4], choices=range(1, 65)
    )
    parser.add_argument(
        "--synchronize-clients",
        action="store_true",
        help="Send the same request together and wait for every client before advancing",
    )
    parser.add_argument("--workers", type=int, choices=range(1, 9))
    parser.add_argument("--routing-threads", type=int)
    parser.add_argument("--retry-busy", type=int, default=0)
    parser.add_argument("--queue-timeout-ms", type=int)
    parser.add_argument("--passes", type=int, default=4)
    parser.add_argument("--repeats", type=int, default=5)
    parser.add_argument(
        "--max-regression-pct",
        type=float,
        help="Allowed increase per metric for CPU, peak RSS and warm p50 and p95",
    )
    args = parser.parse_args()
    budget = args.max_regression_pct
    if budget is not None and (not math.isfinite(budget) or budget < 0):
        parser.error("Use a nonnegative finite regression budget")
    if len(set(args.clients)) != len(args.clients) or args.repeats < 1:
        parser.error("Use distinct client counts and positive repeats")
    if args.passes <= 0 or any(args.passes % c for c in args.clients):
        parser.error("Passes must be a positive multiple of every client count")

    if not 0 <= args.retry_busy <= 100:
        parser.error("Use 0..100 retries per request")
    flags = ["--retry-busy", str(args.retry_busy)]
    if args.synchronize_clients:
        flags.append("--synchronize-clients")
    capacity = args.workers or 8
    if args.queue_timeout_ms is not None:
        if not 1 <= args.queue_timeout_ms <= 10000:
            parser.error("Use 1..10000 milliseconds for queued requests")
        flags.extend(["--queue-timeout-ms", str(args.queue_timeout_ms)])
        capacity *= 2
    if max(args.clients) > capacity and not args.retry_busy:
        parser.error("Use --retry-busy for more clients than active and waiting slots")
    if args.workers is not None:
        flags.extend(["--workers", str(args.workers)])
    if args.routing_threads is not None:
        for count in args.clients:
            workers = args.workers or min(count, 8)
            if not workers <= args.routing_threads <= 8 * workers:
                parser.error("Invalid routing thread total for a client group")
        flags.extend(["--routing-threads", str(args.routing_threads)])

    def sample(binary: str, clients: int) -> Record:
        command = [
            sys.executable,
            "-IB",
            str(Path(__file__).with_name("measure_http.py")),
            str(args.graph),
            str(args.workload),
            "--binary",
            binary,
            "--clients",
            str(clients),
            "--passes",
            str(args.passes),
            *flags,
        ]
        proc = subprocess.run(command, capture_output=True)
        if proc.returncode:
            raise RuntimeError(
                "HTTP measurement failed. Check each binary with measure_http.py"
            )
        data: Record = json.loads(proc.stdout)
        if data["warm_requests_verified"] != args.passes * data["requests_per_pass"]:
            raise RuntimeError("incomplete verification")
        return data

    files = {"baseline": args.baseline, "candidate": args.binary, "graph": args.graph}
    before = {k: fingerprint(file) for k, file in files.items()}
    groups = run(
        (str(args.baseline), str(args.binary)),
        args.clients,
        args.repeats,
        sample,
        budget,
    )
    if any(fingerprint(file) != before[k] for k, file in files.items()):
        raise RuntimeError("a binary or the graph changed during measurement")
    print(
        json.dumps(
            {
                "sha256": before,
                "pairs": args.repeats,
                "order": "grouped_by_clients",
                "passes": args.passes,
                "max_regression_pct": budget,
                "groups": groups,
            },
            indent=2,
        )
    )
    if any(g["regressions"] for g in groups):
        raise SystemExit(1)


if __name__ == "__main__":
    main()
