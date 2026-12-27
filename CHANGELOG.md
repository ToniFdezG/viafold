# Engineering log

## 2026-12-27

### Focused source selection

Removed both full upstream trees. Pinned Peabiru core by version and
checksum, adapted the VIGO model and distance calculation and replaced
the full reference engine in tests with a tiny exhaustive timetable
witness. Preserved attribution. Replaced the city
sample with deterministic scheduled and frequency fixtures. The 14 tests,
fixture regeneration, formatting, Clippy, API docs and demo passed locally.

### Initial private prototype

Tested two pinned upstream revisions. Added a Rust library and NDJSON program that use one Peabiru
network, VIGO journey types and VIGO geodesic calculations. The VIGO
connection scan checks the two-ride timetable independently in tests.

Verified independent departure sampling, chunk order, frequency opt-in,
one-second boarding and arrival boundaries, atomic graph reload, transfer
clocks, corrupt input and stream recovery. The synthetic access walk
exposed an extra full street edge. The adapter now clips at the street
snap or omits inconsistent geometry and preserves the journey clock.

Local Rust 1.97.1 checks passed 14 tests on macOS arm64. Linux CI
also passed. [Two repeated fixture workloads](docs/measurements.md)
produced stable output digests. Cross-day detail, real-time data, full
application replay and production parity remain open.
