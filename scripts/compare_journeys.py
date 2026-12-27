"""Check every journey_matrix cell against route and measure both workloads.

Read trusted, synthetic NDJSON. The public report omits requests, coordinates,
trip identifiers, paths and response digests. The process must support wait4.
"""

import argparse
import hashlib
import json
import os
import statistics
import subprocess
import sys
import time
from collections import Counter
from collections.abc import Iterator
from pathlib import Path
from typing import Any

Record = dict[str, Any]
MISSING = {"type": "error", "message": "only estimated or conditional journeys found"}


def send(proc: subprocess.Popen[bytes], request: Record) -> None:
    assert proc.stdin is not None
    proc.stdin.write(json.dumps(request, separators=(",", ":")).encode() + b"\n")
    proc.stdin.flush()


def receive(proc: subprocess.Popen[bytes]) -> Record:
    assert proc.stdout is not None
    line = proc.stdout.readline()
    if not line:
        raise RuntimeError("Viafold stopped before the end of the response")
    record: Record = json.loads(line)
    return record


def single(proc: subprocess.Popen[bytes], request: Record) -> Record:
    send(proc, request)
    r = receive(proc)
    if r == MISSING:
        return {"status": "estimates_required"}
    if r["type"] != "route":
        raise RuntimeError("individual search failed")
    c = r["candidate"]
    if c is None:
        return {"status": "unreachable"}
    j = c["journey"]
    return {
        "status": "found",
        "departure_s": c["departure_s"],
        "arrival_s": c["arrival_s"],
        "walking_s": j["walkingSeconds"],
        "duration_s": j["durationSeconds"],
        "boardings": j["boardings"],
        "estimated": c["estimated"],
    }


def rows(
    proc: subprocess.Popen[bytes], q: Record, batch: bool
) -> Iterator[list[Record]]:
    if batch:
        send(proc, q)
    base = {
        k: v
        for k, v in q.items()
        if k not in ("op", "origins", "destinations", "at_s", "cell_budget")
    }
    count = 0
    for i, origin in enumerate(q["origins"]):
        for k, at in enumerate(q["at_s"]):
            if batch:
                r = receive(proc)
                cells = r.pop("cells", [])
                if r != {
                    "type": "journey_row",
                    "origin": i,
                    "sample": k,
                    "at_s": at,
                    "arrive_by": q.get("arrive_by", False),
                } or len(cells) != len(q["destinations"]):
                    raise RuntimeError("unexpected row or axis order")
                yield cells
            else:
                yield [
                    single(
                        proc,
                        dict(base, op="route", origin=origin, destination=d, at_s=at),
                    )
                    for d in q["destinations"]
                ]
            count += 1
    if batch and receive(proc) != {"type": "end", "rows": count}:
        raise RuntimeError("missing or inconsistent end record")


def measure(
    args: argparse.Namespace, batch: bool, reference: list[bytes]
) -> tuple[dict[str, float], Counter[str]]:
    expected = bool(reference)
    counts: Counter[str] = Counter()
    n = 0
    start = time.monotonic_ns()
    with subprocess.Popen(
        [args.binary.resolve(), "stream", args.graph], stdin=-1, stdout=-1
    ) as proc:
        try:
            with args.workload.open("rb") as stream:
                for line in stream:
                    q = json.loads(line)
                    if len(line) > 1 << 20 or q.get("op") != "journey_matrix":
                        raise ValueError(
                            "use one journey_matrix query per line, up to 1 MiB"
                        )
                    for cells in rows(proc, q, batch):
                        # Compare the complete ordered row, never just totals or reachable pairs.
                        digest = hashlib.sha256(
                            json.dumps(cells, sort_keys=True).encode()
                        ).digest()
                        if expected:
                            if n >= len(reference) or digest != reference[n]:
                                raise RuntimeError(
                                    f"journey results differ at output row {n}"
                                )
                        else:
                            reference.append(digest)
                        counts.update(c["status"] for c in cells)
                        n += 1
            if not counts or len(reference) != n:
                raise RuntimeError("empty workload or unexpected row count")
            assert proc.stdin is not None
            proc.stdin.close()
            _, code, usage = os.wait4(proc.pid, 0)
            proc.returncode = os.waitstatus_to_exitcode(code)
            if proc.returncode:
                raise RuntimeError("Viafold exited unsuccessfully")
        finally:
            if proc.returncode is None:
                proc.kill()
                proc.wait()
    return {
        "wall_s": (time.monotonic_ns() - start) / 1e9,
        "cpu_s": usage.ru_utime + usage.ru_stime,
        "peak_mib": usage.ru_maxrss / (2**20 if sys.platform == "darwin" else 1024),
    }, counts


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("graph", type=Path)
    parser.add_argument("workload", type=Path)
    parser.add_argument("--binary", type=Path, default=Path("target/release/viafold"))
    parser.add_argument("--repeats", type=int, default=3)
    args = parser.parse_args()
    if args.repeats < 1 or sys.platform not in {"darwin", "linux"}:
        parser.error("use Linux or macOS and a positive repeat count")
    reference: list[bytes] = []
    samples: dict[str, list[dict[str, float]]] = {"journey_matrix": [], "route": []}
    counts: Counter[str] = Counter()
    for i in range(args.repeats):
        for name in list(samples) if i % 2 == 0 else list(reversed(samples)):
            cost, counts = measure(args, name == "journey_matrix", reference)
            samples[name].append(cost)
    medians = {
        k: {
            field: round(statistics.median(r[field] for r in runs), 6)
            for field in runs[0]
        }
        for k, runs in samples.items()
    }
    print(
        json.dumps(
            {
                "equal": True,
                "rows": len(reference),
                "cells": counts.total(),
                "counts": counts,
                "medians": medians,
                "runs": samples,
            },
            indent=2,
        )
    )


if __name__ == "__main__":
    main()
