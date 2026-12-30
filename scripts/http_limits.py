"""One set of admission and thread limits for both HTTP measurement drivers."""

import argparse
from collections.abc import Sequence


def add_limits(parser: argparse.ArgumentParser) -> None:
    parser.add_argument("--workers", type=int, choices=range(1, 9))
    parser.add_argument("--routing-threads", type=int)
    parser.add_argument("--retry-busy", type=int, default=0)
    parser.add_argument("--queue-timeout-ms", type=int)
    parser.add_argument("--max-queued", type=int)
    parser.add_argument("--tcp-nodelay", choices=("on", "off"))


def workers_for(clients: int, workers: int | None) -> int:
    return min(clients, 8) if workers is None else workers


def server_flags(
    parser: argparse.ArgumentParser,
    args: argparse.Namespace,
    groups: Sequence[int],
    *,
    fixed_rate: bool = False,
) -> list[str]:
    """Validate every group before the first process starts.

    Leave implicit worker counts to the individual measurement. Retry
    counts belong to the client and never reach the server.
    """
    if not 0 <= args.retry_busy <= 100:
        parser.error("Use 0..100 retries per request")
    wait = args.queue_timeout_ms
    if wait is not None and not 1 <= wait <= 10000:
        parser.error("Use 1..10000 milliseconds for queued requests")
    if args.max_queued is not None and (
        wait is None or not 1 <= args.max_queued <= 65535
    ):
        parser.error("Use --max-queued 1..65535 with --queue-timeout-ms")
    for clients in groups:
        workers = workers_for(clients, args.workers)
        waiting = (args.max_queued or workers) if wait is not None else 0
        if clients > workers + waiting and not args.retry_busy and not fixed_rate:
            parser.error(
                "Use --retry-busy for more clients than active and waiting slots"
            )
        if (
            args.routing_threads is not None
            and not workers <= args.routing_threads <= 8 * workers
        ):
            parser.error(
                "Use from one to eight routing threads per worker in every group"
            )

    flags = []
    for option in (
        "workers",
        "routing_threads",
        "queue_timeout_ms",
        "max_queued",
        "tcp_nodelay",
    ):
        value = getattr(args, option)
        if value is not None:
            flags.extend(["--" + option.replace("_", "-"), str(value)])
    return flags
