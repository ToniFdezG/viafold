"""Check both journey matrix formats against route and measure all three workloads.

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


class Stream:
    def __init__(self, process: subprocess.Popen[bytes]) -> None:
        self.process = process
        self.response_bytes = 0

    def send(self, request: Record) -> None:
        assert self.process.stdin is not None
        self.process.stdin.write(
            json.dumps(request, separators=(",", ":")).encode() + b"\n"
        )
        self.process.stdin.flush()

    def receive(self) -> Record:
        assert self.process.stdout is not None
        line = self.process.stdout.readline()
        if not line:
            raise RuntimeError("Viafold stopped before the end of the response")
        self.response_bytes += len(line)
        record: Record = json.loads(line)
        return record


def single(stream: Stream, request: Record) -> Record:
    stream.send(request)
    r = stream.receive()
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


def project(cells: list[Record]) -> Record:
    """Derive the compact wire representation independently from full results."""
    return {
        "duration_s": [c.get("duration_s") for c in cells],
        "estimated": [i for i, c in enumerate(cells) if c.get("estimated")],
        "estimates_required": [
            i for i, c in enumerate(cells) if c["status"] == "estimates_required"
        ],
    }


def digest(data: Any) -> bytes:
    return hashlib.sha256(json.dumps(data, sort_keys=True).encode()).digest()


def rows(stream: Stream, q: Record, method: str) -> Iterator[Record]:
    if method != "route":
        stream.send({**q, "op": method})
    base = {
        k: v
        for k, v in q.items()
        if k not in ("op", "origins", "destinations", "at_s", "cell_budget")
    }
    count = 0
    for i, origin in enumerate(q["origins"]):
        for k, at in enumerate(q["at_s"]):
            if method == "route":
                yield {
                    "cells": [
                        single(
                            stream,
                            dict(
                                base, op="route", origin=origin, destination=d, at_s=at
                            ),
                        )
                        for d in q["destinations"]
                    ]
                }
            else:
                r = stream.receive()
                compact = method == "journey_durations"
                axes = {
                    "type": "duration_row" if compact else "journey_row",
                    "origin": i,
                    "sample": k,
                    "at_s": at,
                    "arrive_by": q.get("arrive_by", False),
                }
                field = "duration_s" if compact else "cells"
                if (
                    any(r.pop(key, None) != val for key, val in axes.items())
                    or len(r.get(field, [])) != len(q["destinations"])
                    or (not compact and set(r) != {"cells"})
                ):
                    raise RuntimeError("unexpected row or axis order")
                yield r
            count += 1
    if method != "route" and stream.receive() != {"type": "end", "rows": count}:
        raise RuntimeError("missing or inconsistent end record")


def measure(
    args: argparse.Namespace, method: str, reference: list[tuple[bytes, bytes]]
) -> tuple[dict[str, float], Counter[str]]:
    expected = bool(reference)
    counts: Counter[str] = Counter()
    n = 0
    start = time.monotonic_ns()
    with subprocess.Popen(
        [args.binary.resolve(), "stream", args.graph], stdin=-1, stdout=-1
    ) as proc:
        client = Stream(proc)
        try:
            with args.workload.open("rb") as stream:
                for line in stream:
                    q = json.loads(line)
                    if len(line) > 1 << 20 or q.get("op") != "journey_matrix":
                        raise ValueError(
                            "use one journey_matrix query per line, up to 1 MiB"
                        )
                    for row in rows(client, q, method):
                        # A full row is compared with every field. The projection
                        # also checks null positions and the order of both index lists.
                        if method == "journey_durations":
                            valid = (
                                n < len(reference) and digest(row) == reference[n][1]
                            )
                            required = len(row.get("estimates_required", []))
                            missing = row["duration_s"].count(None)
                            counts.update(
                                {
                                    "found": len(row["duration_s"]) - missing,
                                    "unreachable": missing - required,
                                    "estimates_required": required,
                                }
                            )
                        else:
                            cells = row["cells"]
                            pair = (digest(cells), digest(project(cells)))
                            valid = not expected or (
                                n < len(reference) and pair == reference[n]
                            )
                            if not expected:
                                reference.append(pair)
                            counts.update(c["status"] for c in cells)
                        if not valid:
                            raise RuntimeError(
                                f"journey results differ at output row {n}"
                            )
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
        "response_bytes": client.response_bytes,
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
    reference: list[tuple[bytes, bytes]] = []
    samples: dict[str, list[dict[str, float]]] = {
        "journey_matrix": [],
        "route": [],
        "journey_durations": [],
    }
    counts: Counter[str] = Counter()
    for i in range(args.repeats):
        order = list(samples)
        offset = i % len(order)
        for name in order[offset:] + order[:offset]:
            cost, counts = measure(args, name, reference)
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
