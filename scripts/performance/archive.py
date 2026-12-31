"""Allow only aggregate v1 records in the public archive and Pages build."""

from datetime import datetime
import json
import math
from pathlib import Path
import re
import shutil
from typing import Any

import compare_http

from . import experiment, workloads
from .result import BASELINES, HTTP_AND_BUILD, METRICS, SIGNALS, STATUS, Record

SITE = experiment.ROOT / "docs" / "performance"
RUNS = "https://github.com/ToniFdezG/viafold/actions/runs/"
MAX_BYTES = 96000
HEX = r"[0-9a-f]{64}"
VERSION = r"[0-9]+\.[0-9]+\.[0-9]+"


def require(ok: bool) -> None:
    if not ok:
        raise ValueError("invalid performance aggregate")


def fields(obj: Record, *names: str) -> None:
    require(isinstance(obj, dict) and set(obj) == set(names))


def token(value: str, pattern: str) -> None:
    require(isinstance(value, str) and re.fullmatch(pattern, value) is not None)


def count(n: Any) -> bool:
    return type(n) is int and 0 <= n < 2**53


def finite(n: Any) -> bool:
    return type(n) in (float, int) and math.isfinite(n)


def check_comparison(row: Record, role: str, suite: Record) -> None:
    status = row["status"]
    require(status in STATUS and count(row["failures"]))
    if status == "failed":
        fields(row, "status", "failures", "stages")
        require(
            0 < row["failures"] <= 2 * suite["pairs"]
            and isinstance(row["stages"], list)
            and 0 < len(row["stages"]) <= 3
            and set(row["stages"]) <= {"build", "stream", "http"}
        )
        return
    require(row["failures"] == 0)
    if status == "unstable":
        fields(row, "status", "failures")
        return
    fields(row, "status", "failures", "signals", "calibrated", "metrics", "coverage")
    require(type(row["calibrated"]) is bool and isinstance(row["signals"], list))
    signals = row["signals"]
    legacy = suite["protocol"] == 1
    allowed = compare_http.LIMITED if legacy else SIGNALS
    require(set(signals) <= set(allowed) and len(signals) == len(set(signals)))
    if role == "control" or status != "matched" or not row["calibrated"]:
        require(not signals)
    c = row["coverage"]
    fields(
        c,
        "total",
        "baseline",
        "candidate",
        "baseline_estimated",
        "candidate_estimated",
        "lost",
        "gained",
        "changed",
        "responses",
    )
    require(all(count(n) for n in c.values()))
    require(
        0 < c["total"]
        and c["baseline_estimated"] <= c["baseline"] <= c["total"]
        and c["candidate_estimated"] <= c["candidate"] <= c["total"]
    )
    require(
        c["baseline"] - c["lost"] + c["gained"] == c["candidate"]
        and c["lost"] + c["changed"] <= c["baseline"]
        and c["gained"] + c["baseline"] <= c["total"]
        and c["responses"] <= suite["requests"]
    )
    require(
        bool(c["lost"]) == (status == "lost")
        and bool(c["responses"]) == (status in {"lost", "changed"})
    )
    if not c["responses"]:
        require(
            not c["changed"]
            and not c["gained"]
            and c["baseline_estimated"] == c["candidate_estimated"]
        )
    fields(row["metrics"], *(HTTP_AND_BUILD if legacy else METRICS))
    for metric in row["metrics"].values():
        fields(metric, "baseline", "candidate", "change_pct")
        for side in ("baseline", "candidate"):
            values = metric[side]
            require(
                isinstance(values, list)
                and len(values) == 3
                and all(finite(x) for x in values)
                and 0 < values[0] <= values[1] <= values[2]
            )
        change = metric["change_pct"]
        require(finite(change) if status == "matched" else change is None)


def validate(report: Record) -> None:
    fields(
        report,
        "schema",
        "run",
        "attempt",
        "started",
        "builds",
        "host",
        "suite",
        "results",
        "series",
        "tag",
        "url",
    )
    require(type(report["schema"]) is int and report["schema"] == 1)
    require(count(report["run"]) and count(report["attempt"]) and report["attempt"] > 0)
    require(report["url"] == run_link(report["run"], report["attempt"]))
    token(report["started"], r"\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d\+00:00")
    datetime.fromisoformat(report["started"])
    machine = report["host"]
    fields(machine, "system", "kernel", "arch", "cpu", "cpus", "python", "memory_mib")
    require(machine["system"] in ("Darwin", "Linux"))
    for name in ("kernel", "arch", "cpu"):
        token(machine[name], r"[A-Za-z0-9+@()., _-]{1,160}")
    for name in ("cpus", "memory_mib"):
        require(count(machine[name]) and machine[name] > 0)
    token(machine["python"], VERSION)
    fields(report["builds"], "current", "previous", "release")
    for build in report["builds"].values():
        fields(build, "commit", "version", "rustc", "sha256")
        token(build["commit"], r"[0-9a-f]{40}")
        token(build["version"], VERSION)
        token(build["rustc"], VERSION)
        token(build["sha256"], HEX)
    require(report["tag"] == "v" + report["builds"]["release"]["version"])
    suite = report["suite"]
    fields(
        suite,
        "protocol",
        "seed",
        "clients",
        "pairs",
        "requests",
        "passes",
        "requests_sha256",
        "inputs",
    )
    for name in ("protocol", "seed", "clients", "pairs", "requests", "passes"):
        require(count(suite[name]) and suite[name] > 0)
    require(suite["protocol"] in (1, 2))
    require(suite["pairs"] % 2 == 0 and suite["passes"] % suite["clients"] == 0)
    require(report["series"] == experiment.series(report))
    fields(suite["requests_sha256"], *workloads.OPERATIONS)
    for value in suite["requests_sha256"].values():
        token(value, HEX)
    fields(suite["inputs"], *workloads.SERVICES)
    fields(report["results"], *workloads.SERVICES)
    for service, ops in report["results"].items():
        inputs = suite["inputs"][service]
        fields(
            inputs,
            "grid.osm.pbf",
            "grid.zip" if service == "scheduled" else "loop_frequencies.zip",
        )
        for value in inputs.values():
            token(value, HEX)
        fields(ops, *workloads.OPERATIONS)
        for comparisons in ops.values():
            fields(comparisons, *BASELINES)
            for role, row in comparisons.items():
                check_comparison(row, role, suite)


def run_link(run: int, attempt: int) -> str | None:
    return f"{RUNS}{run}/attempts/{attempt}" if run else None


def encode(report: Record) -> str:
    try:
        validate(report)
        encoded = json.dumps(
            report, sort_keys=True, separators=(",", ":"), allow_nan=False
        )
        require(len(encoded) < MAX_BYTES)
        return encoded
    except (TypeError, KeyError, ValueError, OverflowError) as err:
        raise ValueError("cannot publish this performance record") from err


def render(folder: Path, output: Path) -> None:
    """Rebuild from the complete Git snapshot without relying on CI artifacts."""
    output.mkdir()
    runs = output / "runs"
    runs.mkdir()
    index = []
    for path in folder.iterdir():
        require(
            path.is_file()
            and not path.is_symlink()
            and path.stat().st_size <= MAX_BYTES
        )
        report = json.loads(path.read_bytes())
        text = encode(report)
        require(path.name == f"{report['run']}-{report['attempt']}.json")
        (runs / path.name).write_text(text + "\n", encoding="utf-8")
        index.append(
            {k: report[k] for k in ("run", "attempt", "tag", "series", "started")}
            | {"commit": report["builds"]["current"]["commit"]}
        )
    require(bool(index))
    index.sort(key=lambda i: (i["started"], i["run"], i["attempt"]), reverse=True)
    (output / "index.json").write_text(
        json.dumps(index, separators=(",", ":")) + "\n", encoding="utf-8"
    )
    for name in ("index.html", "style.css", "app.js"):
        shutil.copyfile(SITE / name, output / name)
    shutil.copyfile(SITE.parent / "assets/viafold.png", output / "viafold.png")
