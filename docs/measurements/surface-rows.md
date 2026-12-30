# Verify the cells behind an isochrone

Use the [native surface example](../../examples/measure_surfaces.rs)
to compare every minute value before tracing polygons. Its digest
includes the grid bounds, zoom, labels and all cells in origin,
percentile and grid order. The numbers are little-endian 32-bit
integers. A missing cell contributes `i32::MAX`. The output also
counts finite and zero values across the requested result, including
repeated origins and percentiles.

## Run the synthetic case

Start at the repository root with the pinned Rust toolchain.
Build a graph with the bundled street grid and scheduled transfer.

```sh
. ./scripts/env.sh
cargo build --locked --release --no-default-features --features http --bin viafold
cargo build --locked --release --no-default-features --example measure_surfaces
D=$(mktemp -d)
mkdir "$D/input"
cp tests/fixtures/grid.osm.pbf tests/fixtures/fixture.zip "$D/input"
target/release/viafold build "$D/input" "$D/demo.viafold"
PROBE=target/release/examples/measure_surfaces
"$PROBE" "$D/demo.viafold" < examples/surfaces.json
sed 's/"transit"/"walk"/' examples/surfaces.json | "$PROBE" "$D/demo.viafold"
```

The [request](../../examples/surfaces.json) contains eight points
in longitude, latitude order. The penultimate one has no link and
the last repeats the first. Each pass returns 160 cells at each of
five percentiles per origin, or 6,400 values. Compare counts and
digests with `threads` set to 1, 2, 4 and 8.

| Mode | Finite | Zero | Unreachable |
| --- | ---: | ---: | ---: |
| Transit | 5,150 | 35 | 1,250 |
| Walk | 4,265 | 35 | 2,135 |

A pass asks for the 90th, 10th, 50th, 50th and 75th percentiles.
The example checks sorted output and both occurrences of the median.
It uses a walking speed of 4.5 km/h and a 20-minute walking limit.
Transit adds a two-minute departure window with two draws per
minute on frequency service, seed 91, three rides and a two-hour
trip limit. Set the date and clock for your own service.

The example accepts at most 64 KiB of input. It accepts 1–64
origins, threads and passes. It limits the uncompressed minute
values to 512 MiB. The graph, worker scratch, cell links and
other allocations count separately. The [HTTP service](../protocol.md#reach)
has its own budget and accepts one origin per request.

## Interpret the timers

`load_ms` covers the graph load. The first entry in `times_ms`
includes grid linkage and the first search. Later calls can reuse
links if they fit the graph's cache. Each timer stops before
verifying the grid, checking the counts and hashing the values.
A different answer on a later pass fails the process.

Use [a separate build directory](../measurements.md) for each
revision. For an older revision, copy the example and request
into that checkout before compiling. Use the same graph, compiler
settings and inputs for both binaries. Compare the digests before timing
a larger workload. For the entire process count elapsed time, user
and system CPU, peak RSS and the size of the graph and executable.
Process measurements include answer verification.
