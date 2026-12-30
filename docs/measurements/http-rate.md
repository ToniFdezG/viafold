# HTTP load at a fixed arrival rate

Judge capacity by the fraction of all scheduled calls that finish
before the caller deadline. A server can stop refusing requests while
the client runs out of connections or the answers arrive too late.
This experiment measures both effects.

## Reproduce the schedule

Use the [same host, three graphs and six requests](concurrent-routing.md#workload)
as the [closed-loop comparison](http-admission.md). On 29 December 2026
run the HTTP release `2e74c9b` (9,696,768 bytes) and the
[fixed-rate driver](../measurements.md#schedule-arrivals-at-a-fixed-rate)
at `e9f5278`. Use 32 clients, eight workers, eight routing threads and
128 connection slots. Keep the four matrices and two journey queries
in order. Use the same serial fingerprints checked against the stream
CLI. Verify the complete output including nulls and stream terminators.

Start a fresh process for every observation. Use
`--clients 32 --workers 8 --routing-threads 8 --passes 64 --rate-hz 128 --budget-ms 250 --by-operation`
and a matching `--reference`. Repeat at 64, 256 and 512 calls per
second. Compare immediate refusal with `--queue-timeout-ms 1000 --max-queued 24`
in four alternating pairs at each rate on each graph. Do not retry.
Check 250 ms from scheduled arrival to verified reply. Allow
in-flight work to finish even when the answer misses the deadline.
The six calls before and six after each run are separate.

## Count the entire demand

Across 96 processes, 36,864 calls were due. 3,234 lacked an available
client and 4,131 received an explicit refusal. All 29,499 completed
replies matched, including 1,888 late answers. All 1,152 serial
replies matched. No dispatch ran past the budget before sending.

Each side of each row covers 1,536 scheduled arrivals. Read each pair
as immediate refusal → 24 waiting places. Counts are sums across runs.
End-to-end p95 is the median of the four nearest-rank percentiles
of verified responses, including late completions.

| Graph | Calls/s | On time | Late | Refused | No client | p95 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 64 | 1,536 → 1,536 | 0 → 0 | 0 → 0 | 0 → 0 | 35.8 → 35.9 |
| A | 128 | 1,536 → 1,536 | 0 → 0 | 0 → 0 | 0 → 0 | 33.2 → 33.1 |
| A | 256 | 1,536 → 1,536 | 0 → 0 | 0 → 0 | 0 → 0 | 36.3 → 34.9 |
| A | 512 | 1,392 → 1,536 | 0 → 0 | 144 → 0 | 0 → 0 | 42.1 → 44.4 |
| B | 64 | 1,533 → 1,536 | 0 → 0 | 3 → 0 | 0 → 0 | 109.5 → 105.8 |
| B | 128 | 1,097 → 391 | 0 → 921 | 439 → 0 | 0 → 224 | 136.3 → 365.8 |
| B | 256 | 624 → 140 | 0 → 578 | 912 → 0 | 0 → 818 | 133.6 → 368.9 |
| B | 512 | 316 → 110 | 0 → 307 | 1,220 → 0 | 0 → 1,119 | 138.7 → 363.3 |
| C | 64 | 1,536 → 1,536 | 0 → 0 | 0 → 0 | 0 → 0 | 93.0 → 94.1 |
| C | 128 | 1,529 → 1,536 | 0 → 0 | 7 → 0 | 0 → 0 | 110.7 → 108.6 |
| C | 256 | 1,036 → 1,240 | 0 → 48 | 500 → 0 | 0 → 248 | 125.5 → 243.8 |
| C | 512 | 630 → 677 | 0 → 34 | 906 → 0 | 0 → 825 | 122.6 → 251.4 |

On A, waiting absorbed the excess demand at 512 calls/s. On B at
128 calls/s it raised completed responses from 1,097 to 1,312 but
reduced on-time responses from 1,097 to 391. At that rate 224
requests never left the client with the larger queue. On C at 256
calls/s the same queue gave 204 additional on-time responses.

CPU and peak RSS cover the server lifetime, including startup and
both serial checks. Wall time starts with the first scheduled call
and includes the drain. These are medians of four runs at 128 calls/s.
The number of completed requests differs by policy.

| Graph | Listen ms | First six ms | CPU s | Peak MiB | Wall s | Final six ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 24.8 → 25.2 | 108.3 → 105.5 | 4.26 → 4.17 | 75.4 → 75.3 | 3.02 → 3.02 | 81.4 → 83.0 |
| B | 79.1 → 78.5 | 313.1 → 317.2 | 21.79 → 26.17 | 311.5 → 317.9 | 3.08 → 3.32 | 305.0 → 311.6 |
| C | 101.8 → 100.2 | 833.6 → 812.8 | 13.82 → 13.62 | 279.7 → 279.2 | 3.09 → 3.09 | 169.6 → 174.6 |

## Vary both waiting time and queue capacity

Use 256 passes per process. At 256 and 512 calls/s, try four
policies. Keep waiting disabled or allow eight places for one
second, 24 for 100 ms or 24 for one second. For each graph and
rate, run four rounds. Use the first, second, fourth and third
policies in round one, then advance every position one policy
cyclically in each round. Each policy appears once at each position.

All 86,785 completed replies out of 147,456 scheduled calls matched,
including 4,461 late responses. The client had no free slot 22,493
times and Viafold refused 38,178 calls. All 1,152 serial replies
matched. Each column counts on-time responses out of 6,144 scheduled
calls. Keep every run, including those with higher scheduling delays.

| Graph | Calls/s | No queue | 8 for 1 s | 24 for 100 ms | 24 for 1 s |
| --- | ---: | ---: | ---: | ---: | ---: |
| A | 256 | 6,144 | 6,139 | 6,144 | 6,144 |
| A | 512 | 5,191 | 5,700 | 5,685 | 5,771 |
| B | 256 | 2,408 | 2,231 | 2,370 | 127 |
| B | 512 | 1,046 | 1,016 | 1,128 | 105 |
| C | 256 | 3,624 | 4,442 | 4,319 | 3,943 |
| C | 512 | 2,177 | 2,359 | 2,075 | 2,036 |

On B at 256 calls/s a long queue admitted work unlikely to finish
within the budget. The breakdown and resource medians for that
rate show why the total number of refusals is insufficient.

| Graph | Places | Wait ms | On time | Late | Refused | No client | p95 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| B | 0 | 0 | 2,408 | 1 | 3,735 | 0 | 140.1 |
| B | 8 | 1000 | 2,231 | 63 | 3,850 | 0 | 236.9 |
| B | 24 | 100 | 2,370 | 67 | 3,087 | 620 | 241.0 |
| B | 24 | 1000 | 127 | 2,265 | 0 | 3,752 | 402.7 |

| Graph | Places | Wait ms | Listen ms | First six ms | CPU s | Peak MiB | Wall s | Final six ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| B | 0 | 0 | 80.7 | 327.5 | 46.42 | 321.6 | 6.06 | 321.1 |
| B | 8 | 1000 | 79.2 | 328.0 | 48.89 | 323.1 | 6.18 | 318.6 |
| B | 24 | 100 | 79.2 | 326.1 | 49.13 | 321.9 | 6.18 | 324.5 |
| B | 24 | 1000 | 81.9 | 329.7 | 50.38 | 320.4 | 6.34 | 329.4 |

## Sustain the load for one minute

Schedule 30,720 calls per process at 512 calls/s for 5,120 passes.
Keep 32 clients. Run one minute with immediate refusal and one with
eight waiting places for up to one second on each graph. This is a
recovery check with one observation per configuration. Use the
repeated tests above to assess variability. Of 184,320 arrivals,
87,309 completed. Every response matched, including 160 late ones.
The server refused 96,526 requests. Another 469 calls had no free
client and 16 expired before sending. The 72 serial checks passed.

| Graph | Places | Wait ms | On time | Late | Refused | No client | Expired | p95 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 0 | 0 | 26,591 | 0 | 4,129 | 0 | 0 | 46.4 |
| A | 8 | 1000 | 28,146 | 0 | 2,574 | 0 | 0 | 64.5 |
| B | 0 | 0 | 5,454 | 65 | 24,735 | 450 | 16 | 150.0 |
| B | 8 | 1000 | 5,746 | 84 | 24,871 | 19 | 0 | 231.2 |
| C | 0 | 0 | 10,573 | 0 | 20,147 | 0 | 0 | 138.7 |
| C | 8 | 1000 | 10,639 | 11 | 20,070 | 0 | 0 | 193.8 |

| Graph | Places | Wait ms | Listen ms | First six ms | CPU s | Peak MiB | Wall s | Final six ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 0 | 0 | 28.3 | 104.5 | 411.17 | 94.4 | 60.02 | 98.2 |
| A | 8 | 1000 | 25.8 | 105.2 | 473.43 | 93.2 | 60.05 | 75.2 |
| B | 0 | 0 | 86.8 | 329.4 | 446.65 | 321.5 | 60.07 | 283.2 |
| B | 8 | 1000 | 84.9 | 309.7 | 475.22 | 318.6 | 60.18 | 323.6 |
| C | 0 | 0 | 108.4 | 847.5 | 463.78 | 287.4 | 60.12 | 180.3 |
| C | 8 | 1000 | 103.5 | 850.7 | 476.34 | 288.2 | 60.19 | 173.4 |

Measure dispatch delay across every arrival. Compute request p95
from first attempt to verification. Total p50, p95 and p99 also
include dispatch delay. All times are milliseconds. The last three
columns count on-time answers out of 20,480 matrices, 5,120 departure
queries and 5,120 arrival queries respectively.

| Graph | Places | Dispatch p95 | Request p95 | Total p50 | Total p99 | Matrix | Depart | Arrive |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 0 | 0.50 | 46.0 | 10.6 | 50.5 | 18,124 | 4,363 | 4,104 |
| A | 8 | 0.67 | 64.0 | 25.0 | 72.6 | 18,770 | 4,759 | 4,617 |
| B | 0 | 4.06 | 148.9 | 72.0 | 270.2 | 3,640 | 940 | 874 |
| B | 8 | 0.63 | 230.5 | 155.5 | 254.5 | 3,885 | 911 | 950 |
| C | 0 | 0.54 | 138.3 | 15.2 | 149.4 | 6,991 | 1,784 | 1,798 |
| C | 8 | 0.61 | 193.3 | 70.0 | 216.9 | 7,103 | 1,782 | 1,754 |

Sample server RSS in MiB and the total thread count with `ps` from
a separate process about every five seconds. The thread count
includes the transport thread. Samples can miss short peaks.
The last observation still includes active work.

| Graph | Places | Samples | First | Highest | Last | Most threads |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 0 | 12 | 81.5 | 94.4 | 94.4 | 9 |
| A | 8 | 11 | 82.7 | 88.3 | 88.3 | 9 |
| B | 0 | 12 | 266.1 | 281.4 | 187.8 | 9 |
| B | 8 | 12 | 265.7 | 275.9 | 275.9 | 9 |
| C | 0 | 12 | 240.2 | 245.0 | 245.0 | 9 |
| C | 8 | 12 | 241.2 | 248.3 | 248.3 | 9 |

The driver had larger scheduling delays in the first run on B.
Dispatch p99 reached 51.4 ms and 16 calls expired before sending.
Retain that result. Repeating B with the waiting policy first gave
5,462 on-time replies with eight places and 4,463
without waiting. No call expired before sending. In the same order,
p95 was 239.3 and 193.4 ms, CPU time 473.5 and 460.7 s, peak RSS
323.25 and 323.27 MiB and elapsed time 60.18 and 60.09 s. All 10,094
completed responses and 24 serial replies matched. The change in
on-time counts between runs limits comparisons of small differences.

These checks establish response integrity and recovery on these
three inputs. Repeating the same six calls shares warm indexes and
does not represent unrelated workloads or a service target. A fixed
worker count bounds parallel work. It does not cap total memory or
guarantee delivery. Keep waiting disabled by default. Choose a queue
only after comparing the on-time fraction at the intended rate,
with client and server resources measured separately.

## Check the packaged command

On 30 December 2026 run the command from the [standalone ZIP](../installation.md#install-the-standalone-command)
at `3876443`. The wheel has the same 8,852,896-byte executable. Use
macOS 26.6 arm64, ten logical CPUs, 24 GiB, Rust 1.97.1 and CPython
3.13.16. Exclude compilation and graph building. The graph files for
A, B and C have 52,443,256, 176,487,280 and 226,522,544 bytes.
The 18 stream replies matched the earlier serial references.

Use the [same schedule](#reproduce-the-schedule) and the driver at
`3876443`. A waiting place allows up to one second. The caller
budget stays at 250 ms, with 32 clients, eight workers, eight routing
threads and no retries. Count every scheduled call. The p95 includes
late answers. In each table, add counts across processes and take
medians for the other columns. CPU and peak RSS include server startup
and the serial checks. Wall time covers the schedule and drain.
An independent [three-graph service](graph-admission.md#check-recovery-for-two-hours)
remained loaded on the host. Run between bursts on that service.

### Short runs

Repeat the four alternating pairs at all four rates on each graph.
Of 36,864 calls, 29,603 matched, including 1,864 late responses.
The server refused 4,057 requests and 3,204 had no available client.
All 1,152 serial checks passed. These three rates illustrate why the
choice of queue depends on the work. Each row covers 1,536 arrivals.

| Graph | Calls/s | Places | On time | Late | Refused | No client | p95 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 512 | 0 | 1,431 | 0 | 105 | 0 | 38.2 |
| A | 512 | 24 | 1,536 | 0 | 0 | 0 | 45.2 |
| B | 128 | 0 | 1,115 | 0 | 421 | 0 | 131.8 |
| B | 128 | 24 | 408 | 903 | 0 | 225 | 365.7 |
| C | 256 | 0 | 1,016 | 0 | 520 | 0 | 129.8 |
| C | 256 | 24 | 1,246 | 48 | 0 | 242 | 242.5 |

| Graph | Calls/s | Places | Listen ms | First six ms | CPU s | Peak MiB | Wall s | Last six ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 512 | 0 | 27.5 | 106.5 | 4.7 | 89.1 | 0.8 | 70.8 |
| A | 512 | 24 | 29.2 | 112.1 | 5.6 | 93.4 | 0.8 | 71.3 |
| B | 128 | 0 | 83.9 | 314.1 | 21.9 | 308.4 | 3.1 | 302.4 |
| B | 128 | 24 | 85.1 | 309.4 | 26.3 | 315.2 | 3.3 | 302.0 |
| C | 256 | 0 | 103.0 | 831.2 | 12.1 | 288.3 | 1.6 | 170.7 |
| C | 256 | 24 | 103.2 | 851.4 | 13.9 | 288.9 | 1.7 | 174.6 |

On B, allowing 24 places avoided every refusal at 128 calls/s.
Only 408 of 1,536 scheduled replies arrived on time, down from 1,115.
On C the same policy at 256 calls/s added 230 timely responses.

### One minute per queue setting

Use the [one-minute schedule](#sustain-the-load-for-one-minute) at
512 calls/s, one process per graph and setting. Of 184,320 arrivals,
75,084 matched, including 2,834 late responses. There were 108,971
refusals and 265 missed dispatches for lack of a client. All 72 serial
checks passed. Each row covers 30,720 arrivals.

| Graph | Places | On time | Late | Refused | No client | p95 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 0 | 26,764 | 0 | 3,956 | 0 | 46.3 |
| A | 8 | 26,249 | 0 | 4,471 | 0 | 71.5 |
| B | 0 | 3,839 | 33 | 26,827 | 21 | 214.2 |
| B | 8 | 1,640 | 1,904 | 27,028 | 148 | 399.0 |
| C | 0 | 7,203 | 39 | 23,438 | 40 | 201.2 |
| C | 8 | 6,555 | 858 | 23,251 | 56 | 278.9 |

| Graph | Places | Listen ms | First six ms | CPU s | Peak MiB | Wall s | Last six ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 0 | 28.4 | 100.8 | 395.0 | 92.9 | 60.0 | 82.7 |
| A | 8 | 31.7 | 123.8 | 464.4 | 94.1 | 60.1 | 107.1 |
| B | 0 | 153.2 | 402.7 | 457.4 | 290.1 | 60.1 | 465.6 |
| B | 8 | 102.9 | 347.1 | 438.9 | 327.9 | 60.3 | 430.5 |
| C | 0 | 145.4 | 884.4 | 458.3 | 287.4 | 60.1 | 257.9 |
| C | 8 | 134.8 | 963.0 | 463.0 | 292.2 | 60.2 | 325.4 |

Compared with the earlier one-minute check above, with eight waiting
places on B, timely replies fell from 5,746 to 1,640. On C they fell
from 10,639 to 6,555. Check both versions again under the same load
before attributing this to the packaged command.

### Alternate the two executables

Keep the same driver, host, graph files and eight waiting places at
512 calls/s. Run the earlier HTTP build (`2e74c9b`, 9,696,768 bytes)
and the packaged command for one minute each on each graph. Reverse
the order in round two. Each row covers 61,440 calls.

| Graph | Build | On time | Late | Refused | No client | p95 ms |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| A | Earlier | 45,678 | 0 | 15,689 | 73 | 82.9 |
| A | ZIP | 45,990 | 4 | 15,325 | 121 | 83.7 |
| B | Earlier | 6,446 | 2,101 | 52,805 | 88 | 322.5 |
| B | ZIP | 6,316 | 2,162 | 52,885 | 77 | 322.8 |
| C | Earlier | 18,321 | 270 | 42,824 | 25 | 222.1 |
| C | ZIP | 17,999 | 365 | 43,075 | 1 | 227.5 |

| Graph | Build | Listen ms | First six ms | CPU s | Peak MiB | Wall s | Last six ms |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| A | Earlier | 54.1 | 110.5 | 464.4 | 94.0 | 60.1 | 120.5 |
| A | ZIP | 28.0 | 101.6 | 463.9 | 93.9 | 60.1 | 111.1 |
| B | Earlier | 138.5 | 341.6 | 463.5 | 315.7 | 60.2 | 405.1 |
| B | ZIP | 132.3 | 328.1 | 465.8 | 322.8 | 60.2 | 414.8 |
| C | Earlier | 135.1 | 807.4 | 471.8 | 291.7 | 60.2 | 235.6 |
| C | ZIP | 148.4 | 807.6 | 465.5 | 288.7 | 60.2 | 253.2 |

Of 368,640 arrivals across the two builds, 145,652 matched,
including 4,902 late responses. There were 222,603 refusals and
385 missed dispatches for lack of a client. The 144 serial checks
passed. Each of the 216 samples taken about five seconds apart
during these and the six preceding one-minute runs showed nine
server threads, including the transport thread.

The change in timely replies per minute for the ZIP was −1,037
then +1,349 on A, +395 then −525 on B and −226 then −96 on C.
Only C fell in both pairs. Peak RSS was about 7 MiB higher on B
and 3 MiB lower on C. The earlier build also served far fewer
timely replies on B than in the previous day's one-minute check.

The two builds differ in enabled features and source revision.
Host load also varied. No call expired before sending in any of
these checks. Treat the results as tests of overload and answer
integrity on this host. [Limit the work in flight](../measurements.md#limit-the-work-in-flight-at-the-caller)
and recheck the fraction of all arrivals that meet your deadline
with your own requests.
