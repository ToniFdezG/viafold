# Development

Start with the [reader guide](README.md), [architecture](ARCHITECTURE.md)
and [protocol](docs/protocol.md). Use the pinned Rust toolchain, Git and
a POSIX shell and [uv](https://docs.astral.sh/uv/) with Python 3.13. Run `. ./scripts/env.sh` in the repository root if Cargo
is unavailable in the shell. On macOS the script honors an explicit
`SDKROOT`, otherwise it selects the Command Line Tools' default SDK
when available. The project requires no machine-wide configuration edits.

## Verification

```sh
./scripts/check
cargo build --locked
uv run --no-project --python 3.13 python -IB scripts/check_http.py target/debug/viafold
cargo check --locked --no-default-features
./scripts/demo
```

Read [the repository rules](AGENTS.md) before modifying a subsystem.
The check script verifies selected sources, notices, formatting, Clippy,
workspace tests, API documentation, local links and diagram metadata.
[Executable manual tests](tests/examples.rs) run every example from the
protocol reference on a freshly constructed network. Keep the examples
and [their assertions](tests/examples.rs) in sync. Format with
`cargo fmt --all`. Use
`cargo test --locked --test routing` for transfer, clock, chunk and
frequency regressions. Use `cargo test --locked --test stream` for
mixed requests, malformed lines, overwrite protection and corrupt files.

The [fixture generator](scripts/make_grid.py) uses the Python standard
library. An 11 by 11 grid retains enough connected street vertices after
small-component pruning. Its nodes align with the scheduled test stops.
Verify reproducibility in a temporary directory.

```sh
D=$(mktemp -d)
uv run --no-project --python 3.13 scripts/make_grid.py "$D/grid.osm.pbf"
cmp "$D/grid.osm.pbf" tests/fixtures/grid.osm.pbf
uv run --no-project --python 3.13 scripts/make_timetables.py "$D"
cmp "$D/fixture.zip" tests/fixtures/fixture.zip
cmp "$D/headways.zip" tests/fixtures/headways.zip
uv run --no-project --python 3.13 scripts/make_network_cases.py "$D"
for file in tests/fixtures/*.zip; do cmp "$D/${file##*/}" "$file"; done
```

[CI](.github/workflows/ci.yml) repeats source, quality and integration
checks on Linux. For changes to performance or precision, follow the
[measurement procedure](docs/measurements.md). Keep the lockfile under
version control and review transitive changes. Keep tests independent of
large samples or a checkout of upstream repositories. Follow [upstream provenance](THIRD_PARTY.md)
for upgrades.

## Review

- Name branches `type/short-description`. Use small Conventional Commits
  with English imperative subjects.
- Test regressions first. Document units, ordering, error behavior,
  reachability and resource costs. Check both directions of travel.
- Update the engineering log for measured behavior and release notes for
  user-visible changes. Distinguish fresh numbers from historical results.
- Run `git diff --cached --check` and review `git diff --cached` before
  committing. Keep private workloads, credentials and generated networks
  out of version control. Publishing requires an explicit owner decision.
