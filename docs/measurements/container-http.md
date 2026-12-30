# HTTP response time inside a Linux container

A small matrix can take longer to reach the client than to compute.
On an ARM64 Linux container a client reusing a loopback connection
received the HTTP headers quickly, then waited about 41 ms for the
body of the [two-row matrix](../../examples/transfer.ndjson). A new
connection to the same process gave a complete reply in under 1 ms
at the median. Health probes stayed fast in both cases.

## Isolate the wait

To reproduce the 30 December 2026 test, start from [the first image build](https://github.com/ToniFdezG/viafold/commit/493dd598e0e4407472608e96f5639c328eb31399).
Run the [example graph](../docker.md#build-once-and-query-offline)
with two HTTP workers and two routing threads. With Python 3.13.16
use HTTP/1.1 on loopback. Post just the first line of the example.
Read the entire response and compare it byte for byte with the CLI.
Discard four calls and take the median of the next 30. Repeat with
a new connection per call. Check health separately.

With a four-place queue and 100 ms maximum wait, the median on a
reused connection was 42.20 ms. Reading the body after the headers
accounted for 41.22 ms at the median. A new connection took 0.27 ms
in total. With the queue disabled the corresponding reused and new
totals were 41.75 and 0.21 ms.

The server can write the headers, a short body and the last chunk
separately. With [TCP_NODELAY](https://docs.rs/tokio/latest/tokio/net/struct.TcpStream.html#method.set_nodelay)
a short write can go out without waiting for more data or a peer
acknowledgement. In an initial build enabling just that option, the
reused median was 0.14 ms with either queue setting. All bodies
matched. This is consistent with small writes waiting for a delayed
acknowledgement. The experiment did not inspect packets. The
[regression test](../../src/bin/viafold/http/transport/tests.rs)
checks the option on successive accepted sockets. It imposes no
timing threshold on shared CI runners.

## Compare the same executable with both settings

Use [the tested server revision](https://github.com/ToniFdezG/viafold/commit/b6d00b524b5affe7673d783b1e4b31e0660c76de)
and [the six requests](concurrent-routing.md#workload) on each of
three saved graphs. A, B and C occupy 52,443,256, 176,487,280 and
226,522,544 bytes respectively. Each pass issues four matrices and
two journey duration queries, one for departure and one for arrival.
Keep seed 91 and verify every result against the earlier serial
response digests. Check the digests of the input graphs again at
the end. These inputs are private. The public transfer example can
reproduce the transport check above.

Run [the HTTP driver](../../scripts/measure_http.py) with
`--clients 2 --workers 2 --routing-threads 2 --queue-timeout-ms 100 --max-queued 4 --passes 16 --by-operation`.
Use the server default first, then add `--tcp-nodelay on`. Take
four pairs on each system. Each process runs six serial reference
requests and 96 warm calls without retries. Rotate graph order and
alternate the order of the settings within each system. Keep
the clients and the server in the same operating system.

Use the packaging build from the change introducing `--tcp-nodelay`
on top of [the integrated image](https://github.com/ToniFdezG/viafold/commit/fa480320e62d135f4281779b77a493e683d1b71e),
Rust 1.97.1 and Python 3.13.16. The host was an Apple M5 with ten
logical CPUs and 24 GiB running macOS 26.6. Docker Desktop ran
Linux ARM64 with Engine 29.8.2. Limit the container to two CPUs and
1 GiB including the driver. Disable external networking. Mount the
graph and test tools read-only. Run the measurement driver with the
builder's standalone Python as the container entrypoint. Select
`/opt/viafold/viafold` as the child. No TLS gateway participates.
The native macOS run used the standalone command and had no CPU quota.

Report medians across processes. Listen time starts with the server
process and includes loading. The next column times the six serial
queries together. Latency uses nearest ranks within each warm run.
Warm elapsed time covers both clients. CPU time and peak RSS cover
only the server from launch to exit, including the serial pass.
Exclude compilation, graph construction, container creation, VM
memory and client resource use. Compare settings within each table.
Differences across tables also include the OS, file mounts, CPU
quota and memory accounting.

### Linux ARM64 in Docker

| Graph | TCP_NODELAY | Listen ms | First six ms | Warm p50 ms | Warm p95 ms | Warm s | CPU s | Peak MiB |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| A | Default | 47.0 | 233.9 | 41.40 | 47.16 | 2.008 | 1.429 | 64.6 |
| A | On | 47.1 | 116.9 | 6.38 | 40.20 | 0.738 | 1.618 | 64.5 |
| B | Default | 155.9 | 352.2 | 44.32 | 108.09 | 2.749 | 5.890 | 234.1 |
| B | On | 150.8 | 350.9 | 45.10 | 108.24 | 2.730 | 5.867 | 234.1 |
| C | Default | 177.9 | 914.8 | 43.70 | 93.07 | 2.604 | 4.078 | 250.6 |
| C | On | 182.0 | 842.4 | 7.88 | 99.03 | 1.490 | 3.950 | 250.7 |

### Native macOS ARM64

| Graph | TCP_NODELAY | Listen ms | First six ms | Warm p50 ms | Warm p95 ms | Warm s | CPU s | Peak MiB |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| A | Default | 27.4 | 100.6 | 5.95 | 31.00 | 0.623 | 1.370 | 76.6 |
| A | On | 28.0 | 101.2 | 5.90 | 31.42 | 0.629 | 1.369 | 76.4 |
| B | Default | 88.5 | 307.3 | 41.36 | 84.22 | 2.390 | 5.119 | 273.4 |
| B | On | 83.4 | 306.4 | 40.63 | 81.64 | 2.333 | 5.007 | 273.1 |
| C | Default | 104.7 | 798.8 | 6.93 | 85.05 | 1.307 | 3.510 | 276.0 |
| C | On | 106.5 | 795.6 | 6.90 | 87.20 | 1.324 | 3.531 | 276.0 |

All 288 serial and 4,608 warm replies matched, including missing
values and stream terminators. No request was refused. In the
container, the median for the four matrix requests on each pass
went from 41.10 to 5.80 ms on A, 43.40 to 43.27 ms on B and 41.82
to 7.62 ms on C. The entire mix took less warm wall time on A and C.
On A server CPU rose by 13%. On C the p95 across all requests rose
by 6%. On B the median for the whole mix rose slightly. Peak RSS
changed by less than 1 MiB within each pair of settings.

Use the [option](../http.md#send-small-responses-on-reused-connections)
only after measuring the intended workload. More frequent writes can
cost CPU, and shorter waits can change how often expensive calls run
together. These measurements do not separate those effects. They do
not establish a general advantage for either environment.
