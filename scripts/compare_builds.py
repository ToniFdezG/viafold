"""Compare two compatible Viafold graph builders on immutable inputs.

The CLI processes alternate order each round. Keep graph hashes, paths
and child messages private. Reject any byte difference before reporting
timings. Use a disposable working directory on Linux or macOS.
"""

import argparse
import hashlib
import json
import os
import statistics
import subprocess
import sys
import tempfile
import time
from pathlib import Path
from typing import TypedDict


class Measurement(TypedDict):
    role: str
    run: int
    cpu_s: float
    elapsed_s: float
    peak_bytes: int


def build(
    binary: Path, source: Path, profile: str, role: str, run: int
) -> tuple[Measurement, int, bytes]:
    """Collect child-only costs and hash the result after timing ends."""
    with tempfile.TemporaryDirectory() as work:
        graph = Path(work) / "network.viafold"
        args: list[Path | str] = [binary, "build", source, graph, "--profile", profile]
        start = time.perf_counter()
        with subprocess.Popen(
            args,
            stdin=subprocess.DEVNULL,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        ) as process:
            _, status, usage = os.wait4(process.pid, 0)
            process.returncode = os.waitstatus_to_exitcode(status)
            if process.returncode:
                raise RuntimeError(f"{role} build failed (exit {process.returncode})")
        measurement = Measurement(
            role=role,
            run=run,
            elapsed_s=time.perf_counter() - start,
            cpu_s=usage.ru_utime + usage.ru_stime,
            peak_bytes=usage.ru_maxrss * (1 if sys.platform == "darwin" else 1024),
        )
        if not graph.is_file() or graph.stat().st_size == 0:
            raise RuntimeError(f"{role} produced no graph")
        with graph.open("rb") as stream:
            digest = hashlib.file_digest(stream, "sha256").digest()
        return measurement, graph.stat().st_size, digest


def compare(
    source: Path, baseline: Path, candidate: Path, profile: str, repeats: int
) -> dict[str, object]:
    order = [("baseline", baseline), ("candidate", candidate)]
    rows = []
    expected = None
    for run in range(repeats):
        for role, binary in order:
            row, size, digest = build(binary, source, profile, role, run)
            if expected is None:
                expected = size, digest
            elif expected != (size, digest):
                raise RuntimeError(
                    f"{role} graph differs from baseline in round {run + 1}"
                )
            rows.append(row)
        order.reverse()
    if expected is None:
        raise ValueError("use at least one pair")
    medians = {}
    for role, _ in order:
        matched = [r for r in rows if r["role"] == role]
        medians[role] = {
            "cpu_s": statistics.median(r["cpu_s"] for r in matched),
            "elapsed_s": statistics.median(r["elapsed_s"] for r in matched),
            "peak_bytes": statistics.median(r["peak_bytes"] for r in matched),
        }
    return {
        "profile": profile,
        "graph_bytes": expected[0],
        "identical_graphs": True,
        "medians": medians,
        "builds": rows,
    }


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source", type=Path)
    parser.add_argument("--baseline", type=Path, required=True)
    parser.add_argument(
        "--candidate", type=Path, default=Path("target/release/viafold")
    )
    parser.add_argument("--repeats", type=int, default=4)
    parser.add_argument(
        "--profile", choices=["standard", "wheelchair", "step_free"], default="standard"
    )
    args = parser.parse_args()
    if sys.platform not in {"darwin", "linux"} or args.repeats <= 0:
        parser.error("use Linux or macOS and a positive repeat count")
    if not args.source.is_dir():
        parser.error("choose a readable input directory")
    try:
        result = compare(
            args.source.resolve(),
            args.baseline.resolve(),
            args.candidate.resolve(),
            args.profile,
            args.repeats,
        )
    except RuntimeError as err:
        parser.error(str(err))
    except OSError:
        parser.error("check both executables and the input and temporary directories")
    print(json.dumps(result, indent=2))


if __name__ == "__main__":
    main()
