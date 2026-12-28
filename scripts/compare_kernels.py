"""Compare native transit matrices under one Rust build on macOS and Linux.

Run with trusted, immutable inputs in a local directory. Only aggregate
measurements leave the temporary workspace. Distinguish an output mismatch
from a failed build or query. There are no timing thresholds.
"""

import argparse
import json
import os
import statistics
import subprocess
import sys
import tempfile
import time
from pathlib import Path
from typing import Any

Record = dict[str, Any]
ENGINES = ("peabiru", "viafold", "batch")


def measure(
    binary: Path, action: str, engine: str, source: Path, graph: Path
) -> Record:
    start = time.perf_counter()
    with subprocess.Popen(
        [binary, action, engine, source, graph],
        stdout=subprocess.PIPE,
        stderr=subprocess.DEVNULL,
    ) as process:
        assert process.stdout is not None
        payload = process.stdout.read()
        _, status, usage = os.wait4(process.pid, 0)
        process.returncode = os.waitstatus_to_exitcode(status)
        if process.returncode:
            raise RuntimeError(f"{engine} {action} failed (exit {process.returncode})")
    wall = time.perf_counter() - start
    report: Record = json.loads(payload)
    report.update(
        engine=engine,
        elapsed_s=wall,
        cpu_s=usage.ru_utime + usage.ru_stime,
        peak_bytes=usage.ru_maxrss * (1 if sys.platform == "darwin" else 1024),
    )
    return report


def graph_dir(root: Path, engine: str) -> Path:
    return root / ("peabiru" if engine == "peabiru" else "viafold")


def summary(records: list[Record]) -> Record:
    result: Record = {}
    for engine in ENGINES:
        runs = [r for r in records if r["engine"] == engine]
        all_warm = [t for r in runs for t in r["calls_s"][1:]]
        result[engine] = {
            field: statistics.median(r[field] for r in runs)
            for field in ("load_s", "cpu_s", "elapsed_s", "peak_bytes")
        }
        result[engine]["first_s"] = statistics.median(r["calls_s"][0] for r in runs)
        result[engine]["warm_s"] = statistics.median(all_warm) if all_warm else None
        result[engine]["warm_p95_s"] = (
            sorted(all_warm)[(95 * len(all_warm) - 1) // 100] if all_warm else None
        )
    return result


def compare(
    binary: Path, source: Path, workload: Path, repeats: int, root: Path
) -> Record:
    builds = [
        measure(binary, "build", engine, source, graph_dir(root, engine))
        for engine in ENGINES[:2]
    ]
    feed_order = [r.pop("order") for r in builds]
    if feed_order[0] != feed_order[1]:
        raise RuntimeError("feed load order differs")
    queries = []
    reference = None
    for i in range(repeats):
        k = i % len(ENGINES)
        for engine in ENGINES[k:] + ENGINES[:k]:
            row = measure(binary, "search", engine, workload, graph_dir(root, engine))
            result = (
                row.pop("digest"),
                row["cells"],
                row["reachable"],
                len(row["calls_s"]),
            )
            if reference is None:
                reference = result
            if result != reference:
                raise RuntimeError(
                    f"different matrix results for {engine} in round {i + 1}"
                )
            queries.append(row)
    return {
        "builds": builds,
        "medians": summary(queries),
        "queries": queries,
        "matching_results": True,
    }


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "source", type=Path, help="directory with one PBF and static GTFS archives"
    )
    parser.add_argument(
        "workload", type=Path, help="JSON file as in examples/kernels.json"
    )
    parser.add_argument(
        "--binary", type=Path, default=Path("target/release/examples/compare_kernels")
    )
    parser.add_argument(
        "--repeats", type=int, default=3, help="fresh query processes per variant"
    )
    args = parser.parse_args()
    if sys.platform not in ("darwin", "linux"):
        parser.error("requires macOS or Linux for process peak memory")
    if args.repeats < 1:
        parser.error("use at least one repetition")
    if not (args.binary.is_file() and args.source.is_dir() and args.workload.is_file()):
        parser.error(
            "expected a compiled example, input directory and JSON workload file"
        )
    if (
        sum(p.is_file() and p.suffix.lower() == ".pbf" for p in args.source.iterdir())
        != 1
    ):
        parser.error("provide exactly one PBF per comparison")
    try:
        with tempfile.TemporaryDirectory() as work:
            result = compare(
                args.binary.resolve(),
                args.source,
                args.workload,
                args.repeats,
                Path(work),
            )
    except RuntimeError as err:
        parser.error(str(err))
    print(json.dumps(result, indent=2))


if __name__ == "__main__":
    main()
