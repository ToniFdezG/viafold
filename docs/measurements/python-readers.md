# Concurrent readers in the installed Python package

A service can release every accepted socket and still keep memory
after a burst. Measure the process after loading, during a mixed
workload, after closing the client and again after the workers have
been idle. A finite run cannot establish a memory ceiling.

## How to reproduce the workload

On 29 December 2026 use [the installed package](../installation.md#build-from-source)
from `7e4fbc4` with CPython 3.13 on the [concurrency panel host and
three graphs](concurrent-routing.md#workload). Use the packaged Rust
executable (8,466,384 bytes) with both HTTP and file exports. Exclude
compilation and installation. Start one fresh server at a time with
eight workers, eight routing threads, a 5,000 ms queue timeout and
a 60 s query timeout. Connect eight Python threads through a single
[HttpNetwork](../python.md#connect-to-a-running-service) with eight
connections and a 90 s socket timeout.

1. For each graph first collect complete reference responses over
   the local stream with the kernel from `cf7bba1`. Use the 24
   [fixed-speed journeys](../measurements.md#concurrent-requests-across-networks)
   and the first eight-by-eight [matrix](concurrent-routing.md#workload).
2. Run 256 rounds. Start the eight readers together each round. Each
   reads all 24 routes in order, starting at the sum of its zero-based
   reader and round indices modulo 24. Check every decoded record.
3. Every fourth round, each reader also requests the matrix, checks
   its first row and closes the iterator. It then sends an inventory
   query with an unknown field, requires `QueryError` and verifies the
   entire matrix on a fresh request. Use no retries. A closed iterator
   can leave work that has already reached the server.
4. Sample the server every 16 rounds using `ps` for current RSS and
   thread count and `lsof` for TCP descriptors. Include the listening
   socket. Check that the Python pool holds no active requests between
   rounds. Close the pool, wait 12 seconds and sample again. Reopen
   one connection and verify the first route before stopping the server.

The [installed tests](../../scripts/check_readers.py) exercise the
reader lifecycle on a synthetic fixture. They check a partial read
beside another active reader, overload at both admission points,
connection reuse and a failed startup.

## Results

All 147,456 full route replies and 1,536 complete matrices matched.
All 1,536 partial reads matched the first row. The same number of
invalid requests failed as expected. Each of the three post-idle
requests succeeded.

| Graph | Loaded MiB | First sample MiB | Peak MiB | Pool closed MiB | After 12 s MiB |
| --- | ---: | ---: | ---: | ---: | ---: |
| A | 68.69 | 152.64 | 153.33 | 142.11 | 141.92 |
| B | 243.70 | 333.98 | 392.16 | 339.97 | 339.77 |
| C | 266.47 | 414.50 | 415.25 | 365.55 | 365.34 |

All 48 samples during the load showed nine server threads and at
most nine TCP descriptors. One socket remained after closing the
pool. After 12 seconds each process had one thread and one socket.
RSS remained 73.23, 96.07 and 98.87 MiB above the initial readings.
These observations cannot distinguish live graph caches from
allocator retention. On B the peak was 52.19 MiB above the reading
after the pool closed. Use the peak to plan memory headroom.

| Graph | Server CPU s | Workload wall s | Route p50 ms | Route p95 ms |
| --- | ---: | ---: | ---: | ---: |
| A | 167.964 | 28.015 | 2.745 | 12.374 |
| B | 699.593 | 103.942 | 12.490 | 30.439 |
| C | 167.730 | 30.312 | 3.280 | 11.305 |

CPU and peak RSS come from `wait4` for the whole server lifetime.
Wall time includes the barriers, samples and extra requests but
excludes setup, the 12-second pause and the last request. Route
latency includes Python decoding and excludes the barrier. Each
row describes one run on a shared machine. Use the [paired checks](../measurements.md#detect-performance-regressions)
for a performance comparison.

## Repeat after limiting accepted connections

On the same day repeat the procedure once with the package from
`4799015` (8,482,912-byte executable). Use the [new defaults](../http.md#limit-connections)
for accepting and expiring connections. All 147,456 journeys and
1,536 complete matrices agreed with the stream. All partial reads,
invalid requests and post-idle calls also passed. All 48 samples
showed nine server threads and at most nine TCP descriptors. Each
process returned to one thread and one listener.

| Graph | Loaded MiB | Peak MiB | Pool closed MiB | After 12 s MiB | CPU s | Wall s | p50 ms | p95 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 68.72 | 152.48 | 141.25 | 141.05 | 174.976 | 29.498 | 2.951 | 12.814 |
| B | 243.72 | 392.23 | 343.84 | 343.64 | 707.355 | 108.550 | 12.943 | 32.125 |
| C | 266.17 | 417.91 | 417.88 | 417.67 | 166.640 | 30.279 | 3.279 | 11.124 |

RSS on C remained 151.50 MiB above startup. It dropped by only
0.21 MiB after the pool closed. The earlier run on C had a similar
peak but released more memory. Use the [paired comparison](concurrent-routing.md#compare-transport-costs)
to assess ordinary route costs. A separate allocation profile is
needed to explain memory that remains after the workers exit.
