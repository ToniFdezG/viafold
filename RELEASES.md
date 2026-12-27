# Release notes

## Unreleased

Deadline searches reuse street work and return the final second through
forward replay. Seeded frequency matrices share one draw plan per query.

Rebuild legacy graphs from the source PBF and GTFS archives. The new
file records walking rules and transfers, and reconstructs last-mile
distances on demand. The production library uses a focused Rust kernel. The standalone demo no longer requires vendor data.
The model is available at `viafold::model`.

Private Rust preview. Build a reusable graph from OSM and GTFS, then
stream walking and transit matrices and individual journeys in one
process. The [protocol](docs/protocol.md) is experimental. Use static
single-clock service data and inspect quality flags before relying on
results. There is no published package or supported production migration.
