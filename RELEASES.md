# Release notes

## Unreleased

Only the selected model, geographic routines and synthetic feeds ship
in the source tree. The standalone demo no longer requires vendor data.
The model is available at `viafold::model`.

Private Rust preview. Build a reusable graph from OSM and GTFS, then
stream walking and transit matrices and individual journeys in one
process. The [protocol](docs/protocol.md) is experimental. Use static
single-clock service data and inspect quality flags before relying on
results. There is no published package or supported production migration.
