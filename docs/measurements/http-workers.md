# Serve simultaneous queries after a worker refusal

[Admission](../http.md#capacity-and-privacy) assigns a permit before
reading the request body. The [worker pool](../../src/bin/viafold/http/workers.rs)
assigns the blocking work after that read. A caller may receive
HTTP 100 and still receive HTTP 503 later if the operating system
refuses a thread start. In that case the server releases the permit.
A [kernel worker refusal](worker-availability.md) during a running
job takes a different path. The current thread finishes those jobs.

## Check failure and recovery

At the repository root, use the [first network](../installation.md#your-first-network)
and a release binary with HTTP enabled. Set `D` as in the
example and `NEXT` to the release executable.

```sh
. ./scripts/env.sh
cargo test --locked --no-default-features --features http --bin viafold http::workers::tests
cargo test --locked --no-default-features --features http --bin viafold refused_worker
uv run --no-project --python 3.13 python -IB scripts/check_graphs.py \
    "$NEXT" --queued 512 --bursts 24
uv run --no-project --python 3.13 python -B scripts/check_shutdown.py \
    "$NEXT" "$D/demo.viafold" --rounds 32
```

The shutdown check needs Linux or macOS. The [pool tests](../../src/bin/viafold/http/workers/tests.rs)
control the order of work with channels. They reject a thread
start with no worker running and with an existing worker occupied.
They also cover a panic after assignment, a pending refresh,
immediate worker expiry and an idle worker at shutdown. The
[router test](../../tests/support/http.rs) checks the failure response,
the returned permit and the health check.

For a separate loopback test, make the first three attempts to
start blocking workers fail with `WouldBlock`. Use disposable
builds. In the previous version inject the error at the blocking
thread factory in the locked Tokio dependency. In the candidate,
inject it in the server's own factory. The production builds have
no such switch. Keep one worker, alternate inventory requests by
GET and POST, open a fresh connection per request and probe
`/healthz` after each.

| Build | First three requests | Next five | Health probes | Worker panics |
| --- | --- | --- | --- | ---: |
| Earlier | Connection closed without a response | 5 × 200 | 8 × 200 | 3 |
| Candidate | 3 × 503 with the worker error | 5 × 200 | 8 × 200 | 0 |

This isolates the response to a thread start refusal without
exhausting actual process resources. Neither run tested an
allocation failure or a machine-wide outage.

With ordinary thread starts the public graph check recovered
6,144 waiting places in 24 bursts. The 32 shutdowns completed
all 512 admitted and waiting matrix streams on macOS.

From [Python](../python.md#share-one-graph-across-threads), repeat
the injected failure with one connection. Test direct uploads and
`wait_for_admission=True` independently. Each mode detected three
worker errors, returned five matching inventories and passed a
readiness probe after each request.

Then run the same build with four workers, 28 waiting places and
an eight-second queue deadline. For each upload mode, launch 32
fresh processes. For each process, share one 32-connection pool
between 32 clients. Synchronize before the first query and again
before a second. Probe readiness after each burst. Require exactly
three worker errors in the first burst and a matching inventory
from every caller in the second.

| Upload | Worker errors | Matching inventories | Readiness checks |
| --- | ---: | ---: | ---: |
| Direct | 96 | 1,952 | 64 |
| After HTTP 100 | 96 | 1,952 | 64 |

The source package and the installed client at `c26c3fc` produced
the same counts independently. With normal worker starts, repeat
the [one MiB upload check](python-readers.md#confirm-large-uploads-from-python)
from the installed package in 128 processes per mode. All 16,384
requests from 32 clients matched.

## Compare normal operation

On 30 December 2026 use [the same host](concurrent-routing.md#workload)
and [format 8 graphs](graph-admission.md#match-the-requests-and-resources).
Compare `6f8e3c8` with `980f483`. Build both with the locked release
profile, HTTP enabled and file exports disabled. The binaries
occupy 9,951,680 and 10,008,400 bytes. Exclude compilation and
graph construction. Keep automatic retries off.

Run two experiments with [the same six requests](concurrent-routing.md#workload)
on each graph. Set the seed to 91. Each process makes six serial
reference calls and 64 warm passes. Alternate the order of the
two builds in six fresh process pairs per row.

- With 32 callers, use [synchronized bursts](worker-availability.md#send-bursts-through-four-workers).
  Allow four workers, ten routing threads and 28 waiting places
  with an eight-second queue deadline.
- With eight callers, use the same commands with `--clients 8`
  and omit `--synchronize-clients`, `--workers`, `--routing-threads`,
  `--max-queued` and `--queue-timeout-ms`. Each caller proceeds at
  its own pace. The server admits eight, shares ten routing threads
  and has no waiting places.

All 28,080 replies matched. The first value in each cell is the
earlier build. Each value is the median across processes. The
percentages below are medians of changes within pairs. Start ends
at the listening announcement. First pass measures all six serial
requests. CPU and peak RSS cover the server's lifetime. Warm wall
time includes any synchronization. Per-request latency starts
after the barrier when one is present.

| Graph | Clients | Start ms | First pass ms | p99 ms |
| --- | ---: | ---: | ---: | ---: |
| A | 32 | 52.0 → 50.7 | 108.2 → 100.2 | 169.63 → 175.46 |
| B | 32 | 153.6 → 159.1 | 242.8 → 243.1 | 958.12 → 936.18 |
| C | 32 | 189.1 → 191.3 | 945.7 → 901.1 | 837.04 → 846.89 |
| A | 8 | 50.5 → 52.0 | 121.5 → 116.3 | 93.43 → 92.99 |
| B | 8 | 135.2 → 138.7 | 264.4 → 282.9 | 312.02 → 318.47 |
| C | 8 | 181.9 → 176.8 | 936.2 → 900.9 | 297.98 → 302.38 |

| Graph | Clients | CPU s | Peak MiB | Warm s | p50 ms | p95 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 32 | 7.068 → 7.129 | 100.3 → 98.7 | 0.926 → 0.953 | 36.14 → 38.51 | 135.49 → 136.87 |
| B | 32 | 47.728 → 47.851 | 319.1 → 319.9 | 6.511 → 6.294 | 269.13 → 257.24 | 710.61 → 696.29 |
| C | 32 | 28.922 → 28.787 | 302.4 → 302.1 | 3.750 → 3.743 | 52.77 → 51.05 | 686.85 → 689.23 |
| A | 8 | 9.669 → 9.689 | 98.2 → 97.8 | 1.177 → 1.161 | 12.96 → 13.41 | 77.92 → 72.15 |
| B | 8 | 51.014 → 50.884 | 330.4 → 328.7 | 6.811 → 6.715 | 121.99 → 118.97 | 270.61 → 274.36 |
| C | 8 | 27.288 → 27.356 | 296.3 → 299.5 | 3.524 → 3.540 | 23.37 → 24.00 | 247.43 → 240.14 |

| Graph | Clients | CPU | Peak | All p95 | Matrix p95 | Depart p95 | Arrive p95 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 32 | +0.7% | -1.7% | +2.5% | +5.6% | +6.0% | +4.0% |
| B | 32 | +0.2% | +0.8% | -2.2% | -2.5% | -2.7% | +0.1% |
| C | 32 | 0.0% | +0.1% | +0.8% | -0.6% | +5.0% | -2.6% |
| A | 8 | +0.6% | -0.3% | -4.9% | +17.6% | -1.3% | +11.0% |
| B | 8 | -0.2% | -0.2% | +0.6% | -6.8% | -1.1% | -8.1% |
| C | 8 | -0.4% | +1.4% | -3.5% | +3.0% | +2.8% | -0.2% |

The [smaller public example](worker-availability.md#send-bursts-through-four-workers)
with 32 callers also matched on all 2,340 replies, including the
serial references.

## Recheck the larger changes

The largest relative increase in p95 was for matrices on A with
eight callers. The medians went from 17.78 to 19.57 ms. Arrival
queries on the same graph went from 73.22 to 74.39 ms.
In synchronized bursts the p95 for departures rose from 169.63
to 175.46 ms on A and from 708.48 to 749.47 ms on C.

Repeat both experiments for A and C, starting the first pair with
the newer binary. Keep the table in revision order. All 31,200
replies in ten additional pairs per row matched.

| Graph | Clients | Start ms | First pass ms | p99 ms |
| --- | ---: | ---: | ---: | ---: |
| A | 32 | 51.5 → 52.8 | 104.1 → 107.8 | 172.30 → 174.56 |
| C | 32 | 193.2 → 193.5 | 881.1 → 894.2 | 850.22 → 825.36 |
| A | 8 | 52.4 → 52.4 | 121.7 → 117.3 | 93.22 → 91.30 |
| C | 8 | 185.2 → 176.1 | 927.2 → 903.7 | 312.26 → 302.06 |

| Graph | Clients | CPU s | Peak MiB | Warm s | p50 ms | p95 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 32 | 7.075 → 7.180 | 100.0 → 100.1 | 0.925 → 0.947 | 36.69 → 36.93 | 136.34 → 136.82 |
| C | 32 | 28.653 → 28.641 | 300.7 → 301.4 | 3.755 → 3.711 | 50.79 → 51.20 | 695.40 → 688.60 |
| A | 8 | 9.805 → 9.568 | 98.4 → 98.1 | 1.199 → 1.117 | 14.30 → 12.97 | 73.51 → 70.28 |
| C | 8 | 27.551 → 27.248 | 296.7 → 295.9 | 3.499 → 3.522 | 23.23 → 23.68 | 243.04 → 245.26 |

| Graph | Clients | Matrix p95 ms | Departure p95 ms | Arrival p95 ms |
| --- | ---: | ---: | ---: | ---: |
| A | 32 | 51.87 → 52.39 | 172.30 → 174.56 | 73.65 → 74.82 |
| C | 32 | 83.13 → 82.28 | 758.26 → 732.80 | 844.65 → 822.18 |
| A | 8 | 20.03 → 17.94 | 93.22 → 91.30 | 73.93 → 70.40 |
| C | 8 | 32.61 → 33.27 | 182.27 → 180.97 | 312.26 → 302.06 |

The p95 increases with eight callers on A and for synchronized
departures on C changed direction. The small increase for 32
callers on A persisted. Warm wall time was also higher on A with
32 callers in both comparisons. These runs cover one host.
Recheck its short requests under the expected arrival pattern
before drawing conclusions about overhead. The reason to use the
new dispatcher is the explicit failure and recovery behavior.
