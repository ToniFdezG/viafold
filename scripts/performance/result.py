"""Compare ratios only inside a pair and separate quality from timing signals."""

from collections.abc import Sequence
from dataclasses import dataclass
import math
from statistics import median
from typing import Any, Literal

import compare_http

from .sample import Observation


# All costs refer to a single process launch, except the request percentiles.
HTTP_AND_BUILD = (
    "warm_p50_ms",
    "warm_p95_ms",
    "warm_requests_per_s",
    "child_cpu_total_s",
    "child_peak_rss_mib",
    "first_request_ms",
    "launch_to_listening_ms",
    "build_ms",
    "build_cpu_ms",
    "build_rss_mib",
    "graph_file_bytes",
)
STREAM = ("stream_p50_ms", "stream_p95_ms", "stream_cpu_total_s", "stream_peak_rss_mib")
METRICS = HTTP_AND_BUILD + STREAM
SIGNALS = compare_http.LIMITED + STREAM
BASELINES = ("control", "previous", "release")
STATUS = ("matched", "lost", "changed", "graph", "failed", "unstable")


@dataclass(frozen=True)
class Failure:
    stage: Literal["build", "stream", "http"]


Trial = Observation | Failure
Pairs = list[tuple[Trial, Trial]]
Record = dict[str, Any]


def slower(ratios: Sequence[float], control: Sequence[float]) -> bool:
    """Require every pair in both orders to exceed even the largest self variation."""
    if (
        len(ratios) != len(control)
        or len(control) < 2
        or len(control) % 2
        or any(x <= 0 or not math.isfinite(x) for x in (*ratios, *control))
    ):
        raise ValueError("expected complete positive pairs")
    return min(ratios) > max(max(x, 1 / x) for x in control)


def spread(values: list[float]) -> list[float]:
    return [min(values), median(values), max(values)]


def stable(rows: list[Observation]) -> bool:
    return all(
        r.graph_digest == rows[0].graph_digest and r.answers == rows[0].answers
        for r in rows
    )


def summarize(pairs: Pairs, control: Pairs, *, self_check: bool = False) -> Record:
    """Never compute a speed change across different work, even if counts agree."""
    failures = [t.stage for pair in pairs for t in pair if isinstance(t, Failure)]
    if failures:
        return dict(
            status="failed", failures=len(failures), stages=sorted(set(failures))
        )
    before = [a for a, _ in pairs if isinstance(a, Observation)]
    after = [b for _, b in pairs if isinstance(b, Observation)]
    check = [r for pair in control for r in pair if isinstance(r, Observation)]
    if not stable(before) or not stable(after + check):
        return dict(status="unstable", failures=0)
    left, right = before[0], after[0]
    a, b = left.answers, right.answers
    diff = a.difference(b)
    coverage = dict(
        total=len(a.cells),
        baseline=a.found,
        candidate=b.found,
        baseline_estimated=a.estimated,
        candidate_estimated=b.estimated,
        **diff,
    )
    status = "matched"
    if diff["responses"]:
        status = "lost" if diff["lost"] else "changed"
    elif left.graph_digest != right.graph_digest:
        status = "graph"
    if status == "matched":
        # Reuse the private comparison's checks on every response, retry and client.
        compare_http.compare(
            [(x.metrics, y.metrics) for x, y in zip(before, after, strict=True)], None
        )
    metrics = {}
    signals = []
    calibrated = len(check) == len(pairs) * 2
    for key in METRICS:
        x = [v.metrics[key] for v in before]
        y = [v.metrics[key] for v in after]
        if any(not math.isfinite(value) or value <= 0 for value in x + y):
            raise ValueError("expected positive measurements")
        metric: Record = {
            "baseline": spread(x),
            "candidate": spread(y),
            "change_pct": None,
        }
        if status == "matched":
            ratios = [n / d for d, n in zip(x, y, strict=True)]
            metric["change_pct"] = round(100 * (median(ratios) - 1), 4)
            if calibrated and not self_check and key in SIGNALS:
                noise = [
                    q.metrics[key] / p.metrics[key]
                    for p, q in zip(check[::2], check[1::2], strict=True)
                ]
                if slower(ratios, noise):
                    signals.append(key)
        metrics[key] = metric
    return dict(
        status=status,
        failures=0,
        coverage=coverage,
        metrics=metrics,
        signals=signals,
        calibrated=calibrated,
    )


def cases(data: dict[str, Pairs]) -> dict[str, Record]:
    return {
        key: summarize(data[key], data["control"], self_check=key == "control")
        for key in BASELINES
    }
