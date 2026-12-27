# Engineering log

## 2026-12-27

Imported two complete pinned upstream source snapshots with separate
commits. Added a Rust library and NDJSON program that use one Peabiru
network, VIGO journey types and VIGO geodesic calculations. The VIGO
connection scan checks the two-ride timetable independently in tests.

Verified independent departure sampling, chunk order, frequency opt-in,
one-second boarding and arrival boundaries, atomic graph reload, transfer
clocks, corrupt input and stream recovery. The synthetic access walk
exposed an extra full street edge. The adapter now clips at the street
snap or omits inconsistent geometry and preserves the journey clock.

Local Rust 1.97.1 checks passed 14 tests on macOS arm64. [Linux CI](https://github.com/ToniFdezG/viafold/actions/runs/52150329367)
also passed. [Two repeated fixture workloads](docs/measurements.md)
produced stable output digests. Cross-day detail, real-time data, full
application replay and production parity remain open.
