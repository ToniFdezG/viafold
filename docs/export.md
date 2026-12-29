# Analytical tables

Use **Parquet** for large origin–destination matrices and accessibility
studies. The native writer compresses typed columns with Snappy. Use
**CSV** for small extracts, text tools or a smaller memory budget. Use
the [NDJSON stream](protocol.md) for a consumer that needs the next
row immediately. No file conversion or database server is required.

## Write a file

From the checkout use the graph from [your first network](installation.md#your-first-network).
The file extension selects the writer. Supply one `matrix`,
`journey_matrix`, `journey_durations` or `accessibility` request on standard input.

```sh
head -n 1 examples/transfer.ndjson | viafold export "$D/demo.viafold" "$D/times.parquet"
head -n 1 examples/transfer.ndjson | viafold export "$D/demo.viafold" "$D/times.csv"
```

The example produces four records. Two are unreachable. Standard output
reports `{"format":"parquet","rows":4,"nulls":2}` for the first command.
A new process loads the graph once for that command.

For many tables, keep one graph open. This example starts a child once
and passes file names to it. Only the summaries cross into Python.

```python
import json
from pathlib import Path
import viafold

query = json.loads(Path("examples/transfer.ndjson").read_bytes().splitlines()[0])
del query["op"]
with viafold.Network("demo.viafold", output_dir=".") as net:
    times = net.export_matrix("matrix.parquet", **query)
    scores = net.export_accessibility(
        "jobs.parquet", **query, opportunities=[[3.125, 7.5]], cutoffs=[16, 36]
    )
    assert times == {"format": "parquet", "rows": 4, "nulls": 2}
    assert scores["rows"] == 4
```

Supply the actual graph path and an existing trusted output directory.
A [Rust client](../tests/tables.rs) can pass a `TableRequest` and a path
to `Engine::export`. For the CLI equivalent start
`viafold stream demo.viafold --output-dir study` and send one line.

```json
{"op":"export","file":"table.parquet","query":{"op":"matrix","date":20260715,"departures_s":[28500],"origins":[[-77.05,38.9]],"destinations":[[-77.03,38.91]],"limits":{"walk_minutes":5}}}
```

Successful stream responses include `"type":"export"` and the three
summary fields. File names start with an ASCII letter or digit and use
only letters, digits, dot, underscore and hyphen, up to 180 bytes.
Directory components are rejected. The ordinary stream and HTTP service
cannot write files.

## Schema

One record per matrix cell or per opportunity and cutoff. Both formats
preserve input indices including duplicate coordinates and departure
times. Save the original ordered axes, request and network revision
alongside your study so later joins are unambiguous. There are no
coordinates, feed identifiers or file paths in the table.

### Sampled times and accessibility

| Column | Type | Meaning |
| --- | --- | --- |
| `date` | INT32 | GTFS service date YYYYMMDD |
| `sample` | INT32 | Zero-based departure window index |
| `departure_s` | INT32 | Window start in local service seconds |
| `origin` | INT32 | Zero-based origin index |
| `percentile` | INT32 | Selected travel-time percentile |
| `network_has_frequencies` | BOOLEAN | At least one frequency service on the graph |
| `destination` | INT32 | Matrix only, zero-based destination index |
| `minutes` | nullable INT32 | Matrix only, whole minutes |
| `opportunity` | INT32 | Scores only, zero-based attribute index |
| `cutoff_minutes` | INT32 | Scores only, cutoff or 0 for fixed exponential decay |
| `value` | nullable DOUBLE | Scores only, unrounded weighted total |

An unreachable cell or rejected projection stays null. Zero remains
zero. CSV uses a header, comma separators, UTF-8, LF and empty fields
for nulls. Numeric cells and booleans are locale independent.
Store each query in a new file. File names become visible only after a
successful write and sync. This requires hard links on the output
filesystem. An interrupted process can leave a sibling `.part` file.

Example in DuckDB, counting reachable destinations while retaining
origins with no service.

```sql
SELECT sample, origin, percentile, count(minutes) AS reachable
FROM read_parquet('times.parquet')
GROUP BY sample, origin, percentile
ORDER BY sample, origin, percentile;
```

The [request limits](protocol.md#matrix) still apply. The Parquet writer
holds at most 16,384 records per group plus a column, compression buffers
and footer metadata. CSV uses a 64 KiB output buffer. This is separate
from routing scratch, request memory and the resident network.

### Journey times

A [journey matrix](protocol.md#journey-matrix) uses its own columns, in
the order below. An arrival deadline can be later than the arrival of
the chosen trip. Keep `at_s` alongside the returned clocks when joining
results. Every origin, sample and destination has a row.

| Column | Type | Meaning |
| --- | --- | --- |
| `date` | INT32 | GTFS service date YYYYMMDD |
| `origin`, `sample` | INT32 | Zero-based origin and clock indices |
| `at_s` | INT32 | Requested departure or deadline in service seconds |
| `destination` | INT32 | Zero-based destination index |
| `arrive_by` | BOOLEAN | True for deadlines |
| `status` | STRING | `found`, `unreachable` or `estimates_required` |
| `departure_s`, `arrival_s` | nullable INT32 | Door-to-door service clocks |
| `duration_s`, `walking_s` | nullable INT32 | Travel time including waits and time on foot, in seconds |
| `boardings` | nullable INT32 | Vehicles boarded |
| `estimated` | nullable BOOLEAN | The trip relies on an estimate |

Only `found` supplies the last six fields. Both other statuses contribute
to the export summary's `nulls` count.

With [`journey_durations`](protocol.md#duration-only), keep the first
seven columns through `status`, then `duration_s` and `estimated`, in that
order. Both values are null on a missing trip. As with the full table,
the final columns describe the selected trip, including when it arrives
before its deadline. The [JSON array indices](protocol.md#duration-only)
become row-level status and estimate fields here.

## Reproduce the comparison

The [independent reader test](../scripts/compare_tables.py) alternates
fresh child processes. Each includes launch, graph load, search, write
and sync. DuckDB compares the column names and every record in order
after timing. The checker uses a temporary directory, a generated
street grid, a transit accessibility query and both journey formats.

```sh
. ./scripts/env.sh
cargo build --release --locked
uv run --no-project --python 3.13 --with duckdb==1.5.6 python -IB scripts/compare_tables.py
```

Five pairs on macOS arm64, ten logical CPUs, Rust 1.97.1, 2026-12-27.
Medians below include a single worker. The 1,024 × 1,024 walking
matrix had 304,276 nulls. Both formats matched on all 1,048,576 cells.

| Format | Bytes | CPU ms | Wall ms | Peak RSS MiB |
| --- | ---: | ---: | ---: | ---: |
| Parquet | 665,602 | 73.43 | 79.80 | 7.36 |
| CSV | 37,769,965 | 122.10 | 128.24 | 4.63 |

The small grid has repeated values. Compression and timing depend on
the data, host and filesystem. The 16-record score table was smaller as
CSV. These results compare two Viafold encoders on synthetic inputs.
