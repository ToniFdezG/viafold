"""Benchmark and verify CSV and Parquet using an independent reader.

Use Python 3.13 on Linux or macOS with DuckDB in an isolated uv environment.
Times include process launch, graph load, search, write and sync. DuckDB runs
only after all measurements. Each export uses a fresh process and path.
"""

import argparse
import json
import os
import shutil
import statistics
import subprocess
import sys
import tempfile
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
FORMATS = ("parquet", "csv")


def inputs(axis: int) -> dict[str, dict]:
    """Build deterministic street and transit cases, including unlinked points."""
    pts = [
        [
            round(-77.05 + (i * 37 % 2001) / 100000, 5),
            round(38.9 + (i * 61 % 1001) / 100000, 5),
        ]
        for i in range(axis)
    ]
    pts[-1] = [0.0, 0.0]
    matrix = {
        "op": "matrix",
        "mode": "walk",
        "date": 20260715,
        "departures_s": [28500],
        "origins": pts,
        "destinations": list(reversed(pts)),
        "limits": {"threads": 1, "max_snap_m": 500},
    }
    small = json.loads((ROOT / "examples/transfer.ndjson").read_bytes().splitlines()[0])
    del small["op"]
    small["origins"].append([0, 0])
    small["limits"]["max_snap_m"] = 100
    scores = {
        "op": "accessibility",
        "query": small,
        "opportunities": [[3.125, 7.5], [0.0, 0.0]],
        "cutoffs": [16, 36],
    }
    deadlines = {k: v for k, v in small.items() if k != "departures_s"}
    deadlines.update(op="journey_matrix", at_s=[30600, 30601, 30600], arrive_by=True)
    return {
        "matrix": matrix,
        "scores": scores,
        "deadlines": deadlines,
        "durations": {**deadlines, "op": "journey_durations"},
    }


def run(binary: Path, graph: Path, request: Path, table: Path) -> dict:
    """Collect per-child resource usage, never the reader or previous children."""
    with request.open("rb") as source, tempfile.TemporaryFile() as result:
        begin = time.perf_counter()
        with subprocess.Popen(
            [binary, "export", graph, table], stdin=source, stdout=result
        ) as process:
            _, status, usage = os.wait4(process.pid, 0)
            process.returncode = os.waitstatus_to_exitcode(status)
            elapsed = time.perf_counter() - begin
            if process.returncode:
                raise RuntimeError(f"export failed with exit {process.returncode}")
        result.seek(0)
        data = json.load(result)
    return {
        "rows": data["rows"],
        "nulls": data["nulls"],
        "bytes": table.stat().st_size,
        "cpu_ms": round(1000 * (usage.ru_utime + usage.ru_stime), 3),
        "wall_ms": round(1000 * elapsed, 3),
        "peak_mib": round(
            usage.ru_maxrss / (2**20 if sys.platform == "darwin" else 1024), 3
        ),
    }


def compare(folder: Path, results: dict) -> None:
    """Compare every record, field, null and original position in bounded batches."""
    import duckdb

    with duckdb.connect(config={"threads": 1}) as db:
        for name, cases in results.items():
            left = db.cursor()
            right = db.cursor()
            left.execute(
                "SELECT * FROM read_parquet(?)", [str(folder / f"{name}.parquet")]
            )
            right.execute(
                "SELECT * FROM read_csv(?, header=true, sample_size=-1)",
                [str(folder / f"{name}.csv")],
            )
            if [col[0] for col in left.description] != [
                col[0] for col in right.description
            ]:
                raise RuntimeError("column names changed")
            rows = nulls = 0
            while True:
                a = left.fetchmany(8192)
                b = right.fetchmany(8192)
                if a != b:
                    raise RuntimeError(f"{name} mismatch after {rows} records")
                if not a:
                    break
                rows += len(a)
                nulls += sum(row[-1] is None for row in a)
            for runs in cases.values():
                if any((rows, nulls) != (r["rows"], r["nulls"]) for r in runs):
                    raise RuntimeError("record counts disagree")
            left.close()
            right.close()


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=ROOT / "target/release/viafold")
    parser.add_argument("--axis", type=int, default=1024)
    parser.add_argument("--repeats", type=int, default=5)
    args = parser.parse_args()
    if (
        sys.platform not in ("darwin", "linux")
        or not 2 <= args.axis <= 4000
        or not 1 <= args.repeats <= 100
    ):
        parser.error("use Linux or macOS, 2..4000 points and 1..100 repeats")
    binary = args.binary.resolve(strict=True)
    with tempfile.TemporaryDirectory() as tmp:
        folder = Path(tmp)
        for f in ("grid.osm.pbf", "fixture.zip"):
            shutil.copyfile(ROOT / "tests/fixtures" / f, folder / f)
        graph = folder / "demo.viafold"
        subprocess.run([binary, "build", folder, graph], check=True)
        results = {}
        for name, query in inputs(args.axis).items():
            request = folder / f"{name}.json"
            request.write_text(json.dumps(query), encoding="utf-8")
            paths = [folder / f"{name}.{fmt}" for fmt in FORMATS]
            runs = {fmt: [] for fmt in FORMATS}
            for repeat in range(args.repeats):
                for out in paths if repeat % 2 == 0 else reversed(paths):
                    out.unlink(missing_ok=True)
                    runs[out.suffix[1:]].append(run(binary, graph, request, out))
            results[name] = runs
        compare(folder, results)
        medians = {
            name: {
                fmt: {k: statistics.median(r[k] for r in runs) for k in runs[0]}
                for fmt, runs in groups.items()
            }
            for name, groups in results.items()
        }
        print(
            json.dumps(
                {"equal": True, "axis": args.axis, "medians": medians, "runs": results},
                indent=2,
            )
        )


if __name__ == "__main__":
    main()
