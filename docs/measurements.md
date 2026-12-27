# Measuring cost and accuracy together

Use a release build. Run one child per network and keep it open for
several passes. The [measurement tool](../scripts/measure.py) requires a
POSIX host running macOS or Linux and Python 3.13. It uses only the
standard library. Run from a fresh checkout with uv.

```sh
. ./scripts/env.sh
cargo build --release --locked
D=$(mktemp -d)
mkdir "$D/transfer"
cp tests/fixtures/grid.osm.pbf vendor/vigo/test/fixtures/format-0.5.0/fixture.zip "$D/transfer/"
target/release/viafold build "$D/transfer" "$D/transfer.viafold"
target/release/viafold build vendor/peabiru/r/inst/extdata/spo "$D/spo.viafold"
uv run --no-project --python 3.13 scripts/measure.py "$D/transfer.viafold" examples/transfer.ndjson
uv run --no-project --python 3.13 scripts/measure.py "$D/spo.viafold" examples/spo.ndjson
```

## Initial smoke measurements

On 27 December 2026, macOS arm64, ten logical CPUs, 24 GiB, Rust
1.97.1, release profile, one query thread. Each row represents one
process. The first pass includes launch and network load. The median
uses five warm passes. CPU and maximum resident set size (RSS) cover the
entire child process across six passes. Wall time includes input, response
drain and parsing. CPU excludes the client. Graph construction is separate.

| Fixture | Requests per pass | Graph bytes | First pass ms | Warm median ms | Total CPU ms | Peak RSS MiB |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Synthetic transfer | 3 | 17,256 | 23.07 | 1.82 | 14.35 | 3.83 |
| Bundled São Paulo subset | 2 | 1,357,920 | 16.42 | 3.90 | 24.94 | 8.83 |

The output digest matched across repetitions of each input. These tiny
cases exercise the protocol. They cannot establish city-scale efficiency
or routing parity. Other host activity and filesystem caches were
uncontrolled. CPU time does not measure electrical energy.

## Before replacing a reference engine

1. Record OS, CPU allocation, memory limit, versions, input hashes, feed
   order, calendar coverage and seeds. Use public or synthetic test data
   here. Keep private datasets and application replay outside this repository.
2. Run reference and candidate on the same origin and destination order,
   dates, time zone, access limits, walking speed, transfers, horizon,
   rounding, frequency assumptions and thread counts. Alternate run order.
   Compare **every** cell keyed by departure, origin and destination,
   including missing pairs. Vary thread count and origin chunk size.
3. Test forward and reverse journeys at the boundary, one second earlier
   and one second later. Audit walking access, disconnected streets,
   overnight service, transfer rules, stop and trip identities, arrival
   deadlines, unavailable shapes and uncertain schedules. Distinguish
   an unsupported query from a missing route. Replay entire days in the
   consuming application.
4. Isolate build, cold load, warm throughput and steady state. Compare
   end-to-end p50 and p95, CPU seconds per successful workload, memory
   peak, idle memory, disk, minor and major faults, swap and error counts.
   On Linux use an isolated cgroup for combined peak memory, including
   helpers. Test at least three contrasting networks with one and four
   clients and at least one multi-feed input. Never trade missing results
   for throughput.
5. The proposed adoption target is at least 50% lower CPU and peak RAM on
   equivalent work without worse p95, unexplained coverage losses or
   invalid accepted schedules. It is an engineering target. No production
   claim has been established.
