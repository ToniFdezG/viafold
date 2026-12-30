# Concurrent readers in the installed Python package

A service can release every accepted socket and still keep memory
after a burst. Measure the process after loading, during a mixed
workload, after closing the client and again after the workers have
been idle. A finite run cannot establish a memory ceiling.

## Close a full pool

To reproduce the [installed reader check](../../scripts/check_readers.py)
from a checkout, put one verified wheel for this host in `dist/`.
Use an installed Python 3.13 and the synthetic transfer fixture.
The test starts a temporary server on loopback.

```sh
uv run --offline --no-index --no-build --no-project --python 3.13 \
  --with ./dist/*.whl python -IB scripts/check_readers.py -k close_a_full_pool
```

The server has two workers and two waiting places. Sixteen callers
share a pool of four connections. Each admitted reader holds its
first row until all callers reach a barrier. The last caller closes
the pool. Check that four readers can still finish both rows and
the terminal count. The other twelve must receive `BusyError` with source
`"client"`. The closed pool must have no active requests or idle
sockets and must refuse a new inventory query. Repeat with and
without [permission to upload](../python.md#wait-before-uploading-a-large-request).

Let every reader finish before [stopping the server](../http.md#stop-a-server).
To check the server separately, [fill the waiting queue](graph-admission.md#exercise-a-full-queue)
and verify that the server can reuse places after a client disconnects.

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


## Confirm large uploads from Python

When an HTTP server refuses admission immediately, the reply can
arrive while the client is still sending the request. The [Python
client](../python.md#wait-before-uploading-a-large-request) normally
sends the entire body. It can also wait for permission.

### Reproduce a refusal

On macOS ARM64 with ten logical CPUs and 24 GiB, use Python 3.13,
the full release wheel, the [transfer graph](../first-journey.md)
and one worker without a queue. Follow the [installed
test](../../scripts/check_readers.py). Hold the only worker after
it sends HTTP 100 and before the client sends the body. Have each
of the other clients try once on a separate connection. Complete the
held upload and verify that both the pool and server are usable.

Run 12 bursts with each payload. Use eight clients for 16 bytes
and 32 for the others. Pad a valid `info` request with JSON whitespace.
The table counts explicit busy replies. The remaining calls failed
at the transport. Every failed attempt closed its connection.

| Bytes | Attempts | Immediate delivery at `2e74c9b` | Immediate delivery at `a1ab0d5` | Wait at `a1ab0d5` |
| ---: | ---: | ---: | ---: | ---: |
| 16 | 96 | 96 | 96 | 96 |
| 65,536 | 384 | 384 | 384 | 384 |
| 524,288 | 384 | 1 | 384 | 384 |
| 1,048,575 | 384 | 1 | 384 | 384 |

The earlier client stopped on a broken pipe or connection reset.
Reading the same socket after that error recovered the complete
fixed-length refusal in this run. An [incomplete or ambiguous reply](../../scripts/test_python_upload.py)
still fails. A different host can discard the pending bytes before
the client reads them. With confirmation enabled the client never
sends the body of a refused request.

### Measure the cost when every request is accepted

Use the installed wheel at `a1ab0d5` and the [upload driver](../../scripts/measure_uploads.py)
on the same host on 29 December 2026. Run from a checkout. For
example, after building the [first network](../installation.md#your-first-network)
and a wheel in `dist`, run

```sh
uv run --no-project --python 3.13 --with ./dist/*.whl python -IB \
  scripts/measure_uploads.py "$D/demo.viafold" --clients 32 --bytes 65536 --calls 1024
uv run --no-project --python 3.13 --with ./dist/*.whl python -IB \
  scripts/measure_uploads.py "$D/demo.viafold" --clients 32 --bytes 65536 --calls 1024 \
  --wait-for-admission
```

Use eight workers, eight routing threads, a ten-second queue
timeout and 24 waiting places. Reuse a single immutable encoded
body across clients. This isolates sending, server decoding, and
receiving and parsing replies. It excludes the cost of constructing
large matrices and encoding separate requests in Python.

Use six alternating pairs of fresh processes per group. With both
one and 32 clients, use 2,048 calls each for 16 and 8,192 bytes,
1,024 for 65,536 bytes and 256 for 1,048,575 bytes. Validate each
reply against the initial request. All 129,024 warm checks passed.

Show the median of each column, immediate upload first and confirmed
upload second. CPU and maximum resident memory include startup and
the serial request. Warm wall time covers all clients together.
The server is the only subprocess.

| Clients | Bytes | Server CPU s | Server peak MiB | Warm s |
| ---: | ---: | ---: | ---: | ---: |
| 1 | 16 | 0.048 → 0.059 | 5.6 → 5.6 | 0.137 → 0.173 |
| 1 | 8,192 | 0.048 → 0.060 | 5.6 → 5.6 | 0.136 → 0.174 |
| 1 | 65,536 | 0.047 → 0.055 | 6.1 → 5.9 | 0.091 → 0.113 |
| 1 | 1,048,575 | 0.121 → 0.122 | 10.5 → 9.9 | 0.150 → 0.160 |
| 32 | 16 | 0.060 → 0.070 | 6.8 → 6.7 | 0.127 → 0.153 |
| 32 | 8,192 | 0.065 → 0.076 | 7.3 → 7.0 | 0.126 → 0.155 |
| 32 | 65,536 | 0.057 → 0.062 | 12.2 → 9.2 | 0.067 → 0.080 |
| 32 | 1,048,575 | 0.156 → 0.141 | 46.7 → 41.4 | 0.036 → 0.039 |

| Clients | Bytes | Client CPU s | Client peak MiB | Start ms | First ms |
| ---: | ---: | ---: | ---: | ---: | ---: |
| 1 | 16 | 0.142 → 0.160 | 32.4 → 32.3 | 4.27 → 4.05 | 1.12 → 1.12 |
| 1 | 8,192 | 0.138 → 0.157 | 32.4 → 32.4 | 4.06 → 3.99 | 1.05 → 1.09 |
| 1 | 65,536 | 0.095 → 0.104 | 32.3 → 32.4 | 3.99 → 3.98 | 1.05 → 1.11 |
| 1 | 1,048,575 | 0.075 → 0.078 | 33.2 → 33.3 | 4.03 → 3.99 | 1.16 → 1.20 |
| 32 | 16 | 0.261 → 0.329 | 35.4 → 35.5 | 4.10 → 3.93 | 1.09 → 1.06 |
| 32 | 8,192 | 0.262 → 0.331 | 35.4 → 35.5 | 3.97 → 4.08 | 1.06 → 1.10 |
| 32 | 65,536 | 0.163 → 0.195 | 35.3 → 35.4 | 4.04 → 3.95 | 1.09 → 1.11 |
| 32 | 1,048,575 | 0.127 → 0.128 | 36.5 → 36.4 | 3.94 → 3.95 | 1.10 → 1.11 |

Nearest-rank percentiles include the complete response. They
exclude the final comparison against the expected result.

| Clients | Bytes | p50 ms | p95 ms | p99 ms |
| ---: | ---: | ---: | ---: | ---: |
| 1 | 16 | 0.065 → 0.083 | 0.079 → 0.102 | 0.103 → 0.124 |
| 1 | 8,192 | 0.066 → 0.083 | 0.076 → 0.098 | 0.089 → 0.119 |
| 1 | 65,536 | 0.086 → 0.108 | 0.100 → 0.124 | 0.122 → 0.150 |
| 1 | 1,048,575 | 0.591 → 0.638 | 0.620 → 0.681 | 0.691 → 0.760 |
| 32 | 16 | 1.660 → 2.278 | 4.251 → 3.356 | 5.719 → 4.194 |
| 32 | 8,192 | 1.645 → 2.304 | 4.226 → 3.364 | 5.813 → 4.115 |
| 32 | 65,536 | 1.707 → 2.344 | 4.428 → 3.484 | 6.256 → 4.540 |
| 32 | 1,048,575 | 3.918 → 4.483 | 7.274 → 6.127 | 8.721 → 7.957 |

The median increased in all eight groups. At 32 clients p95 fell
in all four, including 7.27 to 6.13 ms for the largest body. Peak
server RSS there fell from 46.7 to 41.4 MiB. Total warm time rose
from 36 to 39 ms. An earlier diagnostic on this host also found a
lower p95 (15.09 to 11.85 ms) and a higher median (7.06 to 8.26 ms)
for the same size and client count. Absolute costs vary between runs.

Keep the permission check optional. It can avoid sending a large
body to an occupied worker pool. It also adds a round trip when a
worker is available. These transport measurements cannot predict
the cost of a routing workload.
