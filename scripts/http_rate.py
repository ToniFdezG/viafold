"""Bound outstanding HTTP requests while pacing arrivals independently of replies."""

from collections.abc import Callable
from concurrent.futures import Future, ThreadPoolExecutor
from dataclasses import dataclass, field
import math
import time
from typing import Any, Literal

Sender = Callable[[int, int], bool]
Clock = Callable[[], float]
MAX_SAMPLES = 250_000


def percentiles(times: list[float], prefix: str) -> dict[str, float]:
    """Nearest-rank percentiles in milliseconds."""
    times.sort()
    return {
        f"{prefix}_p{p}_ms": round(times[math.ceil(p * len(times) / 100) - 1] * 1000, 3)
        for p in (50, 95, 99)
    }


@dataclass(frozen=True, slots=True)
class Sample:
    outcome: Literal["full", "expired", "busy", "on_time", "late"]
    delay: float
    elapsed: float = 0


@dataclass(frozen=True)
class Schedule:
    per_second: int
    budget_ms: int

    def __post_init__(self) -> None:
        if (
            not 1 <= self.per_second <= 1_000_000
            or not 1 <= self.budget_ms <= 86_400_000
        ):
            raise ValueError(
                "Use 1..1000000 arrivals per second and 1..86400000 ms per call"
            )

    def deliver(
        self, due: float, slot: int, index: int, send: Sender, now: Clock
    ) -> Sample:
        start = now()
        deadline = due + self.budget_ms / 1000
        if start > deadline:
            return Sample("expired", start - due)
        # Once sent, verify the result even if the caller would be too late.
        accepted = send(slot, index)
        end = now()
        if not accepted:
            return Sample("busy", start - due, end - start)
        return Sample(
            "on_time" if end <= deadline else "late", start - due, end - start
        )


@dataclass
class Totals:
    client_full: int = 0
    expired: int = 0
    busy: int = 0
    late: int = 0
    dispatch: list[float] = field(default_factory=list)
    request: list[float] = field(default_factory=list)
    total: list[float] = field(default_factory=list)

    def add(self, sample: Sample) -> None:
        self.dispatch.append(sample.delay)
        if sample.outcome == "full":
            self.client_full += 1
        elif sample.outcome == "expired":
            self.expired += 1
        elif sample.outcome == "busy":
            self.busy += 1
        else:
            self.late += int(sample.outcome == "late")
            self.request.append(sample.elapsed)
            self.total.append(sample.delay + sample.elapsed)

    def report(self) -> dict[str, int | float | None]:
        verified = len(self.total)
        sent = verified + self.busy
        if len(self.dispatch) != self.client_full + self.expired + sent:
            raise RuntimeError("Incomplete arrival counts")
        report: dict[str, int | float | None] = {
            "scheduled": len(self.dispatch),
            "sent": sent,
            "client_full": self.client_full,
            "expired_before_send": self.expired,
            "busy": self.busy,
            "verified": verified,
            "on_time": verified - self.late,
            "late": self.late,
        }
        for label, values in [
            ("dispatch", self.dispatch),
            ("request", self.request),
            ("total", self.total),
        ]:
            if values:
                report.update(percentiles(values, label))
            else:
                for p in (50, 95, 99):
                    report[f"{label}_p{p}_ms"] = None
        return report


def run(
    schedule: Schedule,
    labels: list[str],
    clients: int,
    passes: int,
    send: Sender,
    *,
    now: Clock = time.perf_counter,
    pause: Callable[[float], None] = time.sleep,
) -> dict[str, Any]:
    """Offer one pass at a time in input order without waiting for replies.

    Each slot owns one connection. An outstanding request has already
    reserved its slot, including time inside the executor. Drop excess
    arrivals on the client instead of extending the executor queue.
    """
    count = len(labels) * passes
    if not 1 <= count <= MAX_SAMPLES or not 1 <= clients <= 64:
        raise ValueError("Use 1..250000 scheduled calls and 1..64 clients")
    totals = Totals()
    groups = {name: Totals() for name in sorted(set(labels)) if name}
    free = list(range(clients))
    pending: dict[int, tuple[int, Future[Sample]]] = {}
    peak = 0

    def record(index: int, sample: Sample) -> None:
        totals.add(sample)
        if groups:
            groups[labels[index]].add(sample)

    def collect(*, drain: bool = False) -> None:
        for slot, (index, task) in list(pending.items()):
            if drain or task.done():
                record(index, task.result())
                del pending[slot]
                free.append(slot)

    with ThreadPoolExecutor(max_workers=clients) as pool:
        start = now()
        for sequence in range(count):
            index = sequence % len(labels)
            due = start + sequence / schedule.per_second
            while (remaining := due - now()) > 0:
                pause(remaining)
            collect()
            current = now()
            if current > due + schedule.budget_ms / 1000:
                record(index, Sample("expired", current - due))
            elif not free:
                record(index, Sample("full", current - due))
            else:
                slot = free.pop()
                task = pool.submit(schedule.deliver, due, slot, index, send, now)
                pending[slot] = (index, task)
                peak = max(peak, len(pending))
        collect(drain=True)
        elapsed = now() - start
    if len(totals.dispatch) != count:
        raise RuntimeError("Incomplete scheduled workload")
    result: dict[str, Any] = {
        **totals.report(),
        "max_outstanding": peak,
        "elapsed_s": round(elapsed, 6),
    }
    if groups:
        result["by_operation"] = {
            name: group.report() for name, group in groups.items()
        }
    return result
