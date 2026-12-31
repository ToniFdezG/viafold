"""Measure a fixed suite or build the read-only performance dashboard from Git."""

import argparse
from pathlib import Path
import sys

if sys.flags.isolated:
    sys.path.insert(0, str(Path(__file__).resolve().parent))

from performance import archive
from performance.experiment import experiment
from performance.result import Record


def summary(report: Record) -> str:
    lines = [
        "## Viafold performance",
        "",
        "The rows compare complete responses. Warm latencies are medians across fresh processes.",
        "",
        "| Service | Query | Baseline | Status | Reached | Lost | CLI p95 (ms) | HTTP p95 (ms) | Review |",
        "| --- | --- | --- | --- | ---: | ---: | ---: | ---: | --- |",
    ]
    for service, ops in report["results"].items():
        for op, roles in ops.items():
            for role, row in roles.items():
                note = row["status"]
                found = lost = cli = http = "—"
                if "coverage" in row:
                    c = row["coverage"]
                    found = f"{c['candidate']} / {c['total']}"
                    lost = str(c["lost"])
                    if "stream_p95_ms" in row["metrics"]:
                        cli = f"{row['metrics']['stream_p95_ms']['candidate'][1]:.3f}"
                    http = f"{row['metrics']['warm_p95_ms']['candidate'][1]:.3f}"
                review = ", ".join(row.get("signals", [])) or "—"
                lines.append(
                    f"| {service} | {op} | {role} | {note} | {found} | {lost} | {cli} | {http} | {review} |"
                )
    return "\n".join(lines) + "\n"


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    modes = parser.add_subparsers(dest="action", required=True)
    measure = modes.add_parser(
        "measure", help="Compile HEAD, its first parent and the stable release."
    )
    measure.add_argument("--release", required=True)
    measure.add_argument("--output", required=True, type=Path)
    measure.add_argument("--summary", type=Path)
    measure.add_argument("--run", type=int, default=0)
    measure.add_argument("--attempt", type=int, default=1)
    site = modes.add_parser(
        "site", help="Render a directory containing only run aggregates."
    )
    site.add_argument("archive", type=Path)
    site.add_argument("output", type=Path)
    args = parser.parse_args()
    if args.action == "site":
        archive.render(args.archive, args.output)
        return
    if args.run < 0 or args.attempt < 1 or args.output.exists():
        parser.error("use a new output file and valid run numbers")
    result, memory = experiment(
        args.release, args.run, args.attempt, sample_memory=args.summary is not None
    )
    result["url"] = archive.run_link(args.run, args.attempt)
    text = archive.encode(result)
    with args.output.open("x", encoding="utf-8") as file:
        file.write(text + "\n")
    if args.summary:
        with args.summary.open("a", encoding="utf-8") as file:
            file.write(summary(result))
            file.write(memory)
        if memory:
            print(memory, end="")


if __name__ == "__main__":
    main()
