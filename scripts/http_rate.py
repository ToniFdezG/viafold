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
class WorkBudget:
    """One charge per workload entry, repeated unchanged across passes."""

    unit: str
    limit: int
    charges: tuple[int, ...]

    def __post_init__(self) -> None:
        if not self.charges or any(not 1 <= c <= self.limit for c in self.charges):
            raise ValueError("Every request must have positive work and fit the limit")


@dataclass(frozen=True, slots=True)
class Sample:
    outcome: Literal["full", "limited", "expired", "busy", "on_time", "late"]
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
    _missed: int = 0
    longest_missed_run: int = 0
    client_full: int = 0
    work_limited: int = 0
    expired: int = 0
    busy: int = 0
    late: int = 0
    dispatch: list[float] = field(default_factory=list)
    request: list[float] = field(default_factory=list)
    total: list[float] = field(default_factory=list)

    def add(self, sample: Sample) -> None:
        self._missed = 0 if sample.outcome == "on_time" else self._missed + 1
        self.longest_missed_run = max(self.longest_missed_run, self._missed)
        self.dispatch.append(sample.delay)
        if sample.outcome == "full":
            self.client_full += 1
        elif sample.outcome == "limited":
            self.work_limited += 1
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
        if (
            len(self.dispatch)
            != self.client_full + self.work_limited + self.expired + sent
        ):
            raise RuntimeError("Incomplete arrival counts")
        report: dict[str, int | float | None] = {
            "scheduled": len(self.dispatch),
            "longest_missed_run": self.longest_missed_run,
            "sent": sent,
            "client_full": self.client_full,
            "work_limited": self.work_limited,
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


class Arrivals:
    """Keep schedule order even when calls finish in a different order.

    One slot per scheduled call, at most MAX_SAMPLES. Group and sort
    after timing the last reply so reporting cannot delay dispatch.
    """

    def __init__(self, labels: list[str], passes: int, work: WorkBudget | None) -> None:
        count = len(labels) * passes
        if not 1 <= count <= MAX_SAMPLES:
            raise ValueError("Use 1..250000 scheduled calls")
        if work and len(work.charges) != len(labels):
            raise ValueError("Supply one work charge per request")
        self.labels = labels
        self.work = work
        self.samples: list[Sample | None] = [None] * count

    def record(self, sequence: int, sample: Sample) -> None:
        if self.samples[sequence] is not None:
            raise RuntimeError("Duplicate scheduled call")
        self.samples[sequence] = sample

    def report(self) -> dict[str, Any]:
        groups: dict[str, list[Sample]] = {
            name: [] for name in set(self.labels) if name
        }
        largest = max(self.work.charges) if self.work else 0
        largest_requests: list[Sample] = []
        totals = Totals()
        for sequence, sample in enumerate(self.samples):
            if sample is None:
                raise RuntimeError("Incomplete scheduled workload")
            index = sequence % len(self.labels)
            totals.add(sample)
            if name := self.labels[index]:
                groups[name].append(sample)
            if self.work and self.work.charges[index] == largest:
                largest_requests.append(sample)
        overall = totals.report()
        del totals

        # Build timing distributions for one group at a time. A uniform
        # charge or a single operation can reuse the overall distribution.
        def summarize(calls: list[Sample]) -> dict[str, int | float | None]:
            if len(calls) == len(self.samples):
                return overall.copy()
            group = Totals()
            for item in calls:
                group.add(item)
            return group.report()

        result: dict[str, Any] = dict(overall)
        if self.work:
            result.update(
                work_unit=self.work.unit,
                max_work=self.work.limit,
                largest_request_work=largest,
                largest_requests=summarize(largest_requests),
            )
        if groups:
            result["by_operation"] = {
                name: summarize(group) for name, group in sorted(groups.items())
            }
        return result


def run(
    schedule: Schedule,
    labels: list[str],
    clients: int,
    passes: int,
    send: Sender,
    *,
    work: WorkBudget | None = None,
    now: Clock = time.perf_counter,
    pause: Callable[[float], None] = time.sleep,
) -> dict[str, Any]:
    """Offer one pass at a time in input order without waiting for replies.

    Each slot owns one connection. An outstanding request has already
    reserved its slot, including time inside the executor. Drop excess
    arrivals on the client instead of extending the executor queue.
    """
    if not 1 <= clients <= 64:
        raise ValueError("Use 1..64 clients")
    arrivals = Arrivals(labels, passes, work)
    # Only the scheduler changes the balance. A reservation lasts from
    # dispatch through collection, including time inside the executor.
    held = peak_work = 0
    free = list(range(clients))
    pending: dict[int, tuple[int, Future[Sample]]] = {}
    peak = 0

    def collect(*, drain: bool = False) -> None:
        nonlocal held
        for slot, (sequence, task) in list(pending.items()):
            if drain or task.done():
                arrivals.record(sequence, task.result())
                if work:
                    held -= work.charges[sequence % len(labels)]
                del pending[slot]
                free.append(slot)

    with ThreadPoolExecutor(max_workers=clients) as pool:
        start = now()
        for sequence in range(len(arrivals.samples)):
            index = sequence % len(labels)
            due = start + sequence / schedule.per_second
            while (remaining := due - now()) > 0:
                pause(remaining)
            collect()
            current = now()
            if current > due + schedule.budget_ms / 1000:
                arrivals.record(sequence, Sample("expired", current - due))
            elif not free:
                arrivals.record(sequence, Sample("full", current - due))
            elif work and held + work.charges[index] > work.limit:
                arrivals.record(sequence, Sample("limited", current - due))
            else:
                if work:
                    held += work.charges[index]
                    peak_work = max(held, peak_work)
                slot = free.pop()
                task = pool.submit(schedule.deliver, due, slot, index, send, now)
                pending[slot] = (sequence, task)
                peak = max(peak, len(pending))
        collect(drain=True)
        elapsed = now() - start
    if held:
        raise RuntimeError("Outstanding work after the last reply")
    result = arrivals.report()
    result.update(max_outstanding=peak, elapsed_s=round(elapsed, 6))
    if work:
        result["peak_work"] = peak_work
    return result
