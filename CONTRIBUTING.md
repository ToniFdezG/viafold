# Development

Start with the [reader guide](README.md), [architecture](ARCHITECTURE.md)
and [protocol](docs/protocol.md). Use the pinned Rust toolchain, Git and
a POSIX shell and [uv](https://docs.astral.sh/uv/) with Python 3.13. Run `. ./scripts/env.sh` in the repository root if Cargo
is unavailable in the shell. On macOS the script honors an explicit
`SDKROOT`, otherwise it selects the Command Line Tools' default SDK
when available. The project requires no machine-wide configuration edits.

## Report a problem or propose a change

Follow the [code of conduct](CODE_OF_CONDUCT.md) and check the
[support guide](SUPPORT.md) before posting. Include a small synthetic
[problem report](.github/ISSUE_TEMPLATE/problem.yml) or a
[question or proposal](.github/ISSUE_TEMPLATE/question.yml). The
[pull request template](.github/PULL_REQUEST_TEMPLATE.md) asks what
changes and how you checked it. Keep software vulnerabilities in
[private reports](SECURITY.md).

## Contributions and licensing

Submit original contributions under the [MIT License](LICENSE). When
adapting existing work, identify the revision and the portions used,
mark modifications and retain the original terms and notices in the
[source record](THIRD_PARTY.md). Use synthetic examples that others
can run without access to a private dataset.

### Working from an older checkout

The public history starts with the first build using selected components.
If your checkout predates the history change, keep any local work and
clone the current repository into a separate directory. Apply your own
changes there as patches. Merging an old branch can bring back entire
source trees through its parents.

The [source check](scripts/provenance) rejects a top-level `vendor/`
directory, including one added and removed in a branch's history.
CI fetches the complete history for this check. Shallow checkouts and
source archives can only check the current files.

## Check routing contracts

Keep the [routing schema](schemas/routing.schema.json), the
[wire types](src/bin/viafold/wire.rs) and [protocol examples](docs/protocol.md#validate-a-routing-request-or-response)
in step. After `cargo build --locked`, run

```sh
uv run --no-project --python 3.13 --with jsonschema==4.26.0 \
    python -IB scripts/check_contract.py target/debug/viafold
```

Pass `--previous` with a second trusted command to compare all
successful records on these examples. The [platform check](.github/workflows/platforms.yml)
uses verified archives for the two commands. The schema check is a
development tool. Applications can use the installed client without
installing a validator. Include a malformed input, a valid null and
a stream ending early in tests for new row types.

## Packaging

Run `./scripts/check_python` for static checks and follow the
[installation guide](docs/installation.md) to build the wheel. The
[installed-package tests](scripts/check_install.py) run the native command
and Python under isolated mode. The [reader tests](scripts/check_readers.py)
verify response framing, interrupted reads and graph selection across
a shared connection pool. Run the
[offline consumer check](docs/installation.md#verify-an-offline-installation)
with one wheel, then with a compatible previous build to exercise
replacement and rollback without a compiler on the consumer PATH.
Check supported interpreters, a missing graph and every protocol
example. Regenerate the synthetic street and schedule inputs with
[`make_grid.py`](scripts/make_grid.py) and [`make_timetables.py`](scripts/make_timetables.py).
Keep the copies of `grid.osm.pbf` and `fixture.zip` in
`python/viafold/_example_data/` identical to the two in `tests/fixtures/`.
Run [the offline example](examples/first_matrix.py) from an empty directory.
Keep the executable and wrapper at the same revision. Never
check wheels or command archives into source control.

[Render the wheel description](docs/installation.md#check-the-python-project-page)
and execute the displayed examples before changing the project page.
Keep the first Python block identical to [the installed example](examples/first_matrix.py).
For concurrent clients test the installed wrapper with both ordinary
and free-threaded CPython. Check the GIL state after importing Viafold.

[Test the two Rust packages](docs/installation.md#verify-the-rust-packages)
from a clean checkout. Each carries the same notices. Keep the Cargo
include lists and package inventory tests in sync with any new source,
example or fixture needed outside the workspace. CI tests the extracted
pair offline and does not upload the archives.

For a first release, [prepare both files together](docs/installation.md#prepare-a-local-candidate)
from a clean commit. Keep the candidate record and trusted digests
outside Git. A local preview still carries the upload guard. Repeat
the checks for the exact builds intended for distribution.

Build the [standalone archive](docs/installation.md#build-a-command-archive)
from the same reviewed wheel. Check its checksum, command and
license list. [Regenerate registry and compiler notices](THIRD_PARTY.md#binary-distribution-terms)
when a dependency, the Rust toolchain or the target set changes. The
wheel inventory must match all locked packages and non-test edges.
Keep the rollback build's own packager with its revision. The
[platform workflow](.github/workflows/platforms.yml)
runs when the packaging scripts change and can also be started
manually. It builds a pinned earlier revision in a separate checkout.
When changing the graph format or license set, select an appropriate
compatible baseline and test incompatible upgrades separately. Keep
the earlier revision pinned to a full commit and record the reason.

Each [pull request](https://docs.github.com/en/actions/reference/workflows-and-actions/events-that-trigger-workflows#pull_request)
checks the proposed merge on Linux. A push to `main` checks the integrated
commit. Topic branches use local checks until a pull request opens.
Run the manual Verify Viafold workflow for a standalone branch check.
Manual runs also build for macOS. Use synthetic data for all jobs.
Actions logs are public. Routine runs discard the wheels. Use
`./scripts/package` for a local copy. The [release procedure](docs/releasing.md)
requires a separate manual run on the reviewed main commit to keep
the exact files. Get approval before retaining a public artifact.

## Verification

```sh
./scripts/check
cargo build --locked
uv run --no-project --python 3.13 python -IB scripts/render_examples.py target/debug/viafold
uv run --no-project --python 3.13 python -IB scripts/check_http.py target/debug/viafold
uv run --no-project --python 3.13 python -IB scripts/check_graphs.py target/debug/viafold
uv run --no-project --python 3.13 python -IB scripts/compare_clocks.py target/debug/viafold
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

[The illustrated guide](docs/computations.md) uses CLI results from
the transfer fixture. Run `scripts/render_examples.py` as above to
verify the data diagrams. To update them, review any mismatch, edit
the renderer, add `--write` to that command and inspect each SVG at
both wide and narrow widths. Update the text equivalents in the same
commit. Keep the fixture and its assertions independent of the renderer.

The [execution trace](ARCHITECTURE.md), [street index](ARCHITECTURE.md#street-directions),
station paths, transfer, passenger bands and fleet chart use
hand-authored SVG. Edit both layouts. The renderer maintains only the dark palette in these files.
Keep the original fill and stroke attributes for print. Review the
`--write` diff. Check labels, arrows, chart scales and alternative text
at phone and desktop sizes. The [illustrated guide](docs/computations.md#reproduce-the-diagrams)
lists the checks for each figure.

For import and storage changes with a stable file format, compare
[graph builds](docs/measurements.md#compare-graph-builds) on immutable
inputs and check the resulting bytes. With an intentional migration
compare behavior on both revisions and document the rebuild.

For detailed searches, [compare routes](docs/measurements.md#compare-native-journeys)
with a previous release on a shared graph. Include new endpoints, shifted
clocks and warm requests. Treat changes in coverage separately from
elapsed time. [Check the rides against the GTFS](docs/accuracy.md#audit-the-vehicles-in-a-reply)
before changing the timing policy.

For changes to sampled transit run the [native comparison](docs/measurements.md#compare-native-routers)
on a fixed workload before and after the change. The two references
serve different purposes. [Small fixtures](tests/reference.rs) show
which assertion failed. The native comparison measures CPU and memory
across the entire workload and checks its output digest.

The [fixture generator](scripts/make_grid.py) uses the Python standard
library. An 11 by 11 grid retains enough connected street vertices after
small-component pruning. Its nodes align with the scheduled test stops.
The [pedestrian area generator](scripts/make_areas.py) extends this grid
with closed and broken rings, holes, disconnected components and access
restrictions. The [station map](scripts/make_station_streets.py) adds
two islands beside offset entrances. Removing a flight of steps takes
one island below the size limit. The same generator places a station exit
over an open, covered or underground footway. Only the tags differ.
Use `--directions` to add escalators and directional restrictions
across the grid diagonals. The `--endpoints` maps put the two platforms
on one-way landings. Verify the files in a temporary directory.

```sh
D=$(mktemp -d)
uv run --no-project --python 3.13 scripts/make_grid.py "$D/grid.osm.pbf"
cmp "$D/grid.osm.pbf" tests/fixtures/grid.osm.pbf
uv run --no-project --python 3.13 python -B scripts/make_areas.py "$D/areas.osm.pbf"
cmp "$D/areas.osm.pbf" tests/fixtures/areas.osm.pbf
uv run --no-project --python 3.13 python -B scripts/make_station_streets.py "$D/station_islands.osm.pbf"
cmp "$D/station_islands.osm.pbf" tests/fixtures/station_islands.osm.pbf
uv run --no-project --python 3.13 python -B scripts/make_station_streets.py --directions "$D/station_directions.osm.pbf"
cmp "$D/station_directions.osm.pbf" tests/fixtures/station_directions.osm.pbf
for direction in forward backward; do
    file="station_$direction.osm.pbf"
    uv run --no-project --python 3.13 python -B scripts/make_station_streets.py --endpoints "$direction" "$D/$file"
    cmp "$D/$file" "tests/fixtures/$file"
done
for kind in surface tunnel covered; do
    file="station_$kind.osm.pbf"
    uv run --no-project --python 3.13 python -B scripts/make_station_streets.py --approach "$kind" "$D/$file"
    cmp "$D/$file" "tests/fixtures/$file"
done
uv run --no-project --python 3.13 scripts/make_timetables.py "$D"
cmp "$D/fixture.zip" tests/fixtures/fixture.zip
cmp "$D/headways.zip" tests/fixtures/headways.zip
uv run --no-project --python 3.13 scripts/make_network_cases.py "$D"
for file in tests/fixtures/*.zip; do cmp "$D/${file##*/}" "$file"; done
uv run --no-project --python 3.13 --with gtfs-realtime-bindings==3.0.0 --with protobuf==7.37.1 python -IB scripts/make_updates.py "$D"
for file in tests/fixtures/*.pb; do cmp "$D/${file##*/}" "$file"; done
```

[CI](.github/workflows/ci.yml) repeats source, quality and integration
checks on Linux. For changes to performance or precision, follow the
[measurement procedure](docs/measurements.md). Keep the lockfile under
version control and review transitive changes. Keep tests independent of
large samples or a checkout of upstream repositories. Follow [upstream provenance](THIRD_PARTY.md)
for upgrades.

## Native coverage

```sh
. ./scripts/env.sh
rustup component add llvm-tools-preview
uv run --no-project --python 3.13 python -IB scripts/coverage.py --html
```

The [coverage script](scripts/coverage.py) runs a separate instrumented
build of the workspace's unit, binary and integration tests. It uses
the pinned compiler's LLVM tools to merge profiles from this run only.
Read `target/coverage/summary.json` or open
`target/coverage/html/index.html`. The CI job reports lines, functions
and regions separately and fails below the following line floors.

| Sources | Minimum |
| --- | ---: |
| Public routing library and analysis | 90% |
| CLI and local HTTP | 75% |
| Internal algorithms and data loaders | 70% |

The counts include in-module tests in Rust source files. They exclude
external dependencies, separate test files, Python, doctests and the
installed-wheel checks. Those checks run independently. A passing
percentage says nothing about a particular timetable or boundary.
Keep independent oracles, malformed inputs and signed error distributions
in the verification plan.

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

## Integrating a change

Work in a local clone. Push the topic branch and review its pull request.
When the head changes, check the new diff and wait for fresh verification,
coverage and package jobs. Use a merge commit to preserve the branch's
history. Confirm that `main` now contains the reviewed head and that the
post-merge checks complete. Delete the merged branch on the remote and
in the local clone. Keep it if another commit arrived during the merge
or a worktree still uses it. Never force a local deletion.
