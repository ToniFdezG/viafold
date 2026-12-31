"""Check dense crossing schedules against two independent, ordered routes.

Only route membership changes. Use this control on synthetic unpriced
matrices without route filters, through links or transfer restrictions.
"""

import argparse
import json
from pathlib import Path
from statistics import median
import sys
from tempfile import TemporaryDirectory
from typing import Any

if sys.flags.isolated:
    sys.path.insert(0, str(Path(__file__).resolve().parent))
import make_schedules
from performance import runner, sample, stream, workloads


def check(
    folder: Path, baseline: Path, candidate: Path, trips: int, pairs: int
) -> dict[str, Any]:
    queries = workloads.requests("matrix")

    def build(name: str, split: bool) -> Path:
        source = folder / name
        make_schedules.generate(source, trips, True, split=split)
        return sample.build(baseline, source, source.with_suffix(".viafold")).path

    graph = build("crossing", False)
    control = build("ordered", True)
    expected = workloads.reference(baseline, control, queries)
    if not 0 < expected.found < len(expected.cells):
        raise ValueError(
            "ordered control must include both reachable and missing cells"
        )
    previous = workloads.reference(baseline, graph, queries)
    current = workloads.reference(candidate, graph, queries)
    if current != expected:
        raise ValueError(
            f"{trips} trips differ from ordered control: {current.difference(expected)}"
        )
    report: dict[str, Any] = dict(
        trips=trips,
        cells=len(current.cells),
        found=current.found,
        control=current.reference,
        baseline_difference=previous.difference(current),
    )
    if pairs:

        def measure(binary: Path) -> dict[str, float]:
            answers = previous if binary == baseline else current
            return stream.measure(binary, graph, queries, answers, sample.PASSES)

        costs = list(runner.pairs(baseline, candidate, pairs, measure))
        report["pairs"] = pairs
        report["median_paired_change_pct"] = {
            name: 100 * median(right[name] / left[name] - 1 for left, right in costs)
            for name in costs[0][0]
        }
    return report


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "baseline",
        type=Path,
        help="Trusted CLI for both graph builds and the ordered control",
    )
    parser.add_argument(
        "candidate", type=Path, help="Trusted CLI for the crossing schedule"
    )
    parser.add_argument(
        "--pairs",
        type=int,
        default=0,
        help="Also measure an even number of alternating CLI pairs",
    )
    args = parser.parse_args()
    if args.pairs < 0 or args.pairs % 2:
        parser.error("expected a nonnegative even pair count")
    for trips in (1440, 4096):
        with TemporaryDirectory() as work:
            result = check(
                Path(work),
                args.baseline.resolve(),
                args.candidate.resolve(),
                trips,
                args.pairs,
            )
        print(json.dumps(result, sort_keys=True))


if __name__ == "__main__":
    main()
