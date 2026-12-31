# Installation

Choose the [Docker image](docker.md), [Python wheel](#install-from-a-wheel)
or [standalone command](#install-the-standalone-command) for your system.
Each includes the same offline example. For wheels and ZIPs, match the
[platform tag](#platform-scope) on [PyPI](https://pypi.org/project/viafold/0.1.0/)
or [GitHub Releases](https://github.com/ToniFdezG/viafold/releases/tag/v0.1.0).
If your target is unavailable, [build from source](#build-from-source).
Use Cargo for the Rust library. For an existing installation, [check
compatibility and plan the switch](upgrading.md).
The [MIT License](../LICENSE) covers original Viafold code. Keep the
[third-party notices](../THIRD_PARTY.md) with redistributed builds.
The `publish = false` settings and `Private :: Do Not Upload` classifier
guard against uploading preview builds to package registries.

| Use case | Entry point | Where the graph lives |
| --- | --- | --- |
| Local scripts and notebooks | [Python package](python.md) | One local child per open `Network` |
| Concurrent Python queries | [`viafold.serve` or `HttpNetwork`](python.md#share-one-graph-across-threads) | One graph shared by the client threads |
| Independent graphs from Python | [`serve_graphs` or `HttpGraphs`](python.md#select-independent-graphs) | One process with a shared pool of connections |
| Linux containers | [Public image 0.1.0-r1](docker.md) | A graph volume shared with read-only consumers |
| Batch jobs and clients in any language | [Command-line stream](protocol.md) | One process across requests |
| Several trusted local programs | [HTTP service](http.md) | One process across clients |
| A Rust application | [Library example](../examples/transfer.rs) | In your application, no child or HTTP |

Choose one owner for each loaded graph. Starting several independent
processes also creates several graph copies. Use `HttpNetwork` to
connect to an existing server. A `Network` opens its own process.

## Try the CLI without any files

With Docker, run this command from any directory. The first run
downloads the [Linux image](docker.md) without a registry login.

```sh
docker run --rm --network none --read-only ghcr.io/tonifdezg/viafold:0.1.0-r1 demo
```

In a [source build](#build-from-source) after 0.1.0, use `viafold demo`.
It builds the synthetic grid and timetable in memory and runs the
[three requests](../examples/transfer.ndjson) without reading standard
input or creating a file. Expect two rows, an end record and two
journeys. Check [the times and the missed connection](first-journey.md#compare-a-departure-with-a-deadline).

Use `viafold COMMAND --help` or `-h` for `demo`, `validate`, `build`,
`stream`, `export` and, with HTTP enabled, `serve`. Help exits before
opening any supplied data or listening for connections. Each command
links to the manual for the CLI's base version. For the original 0.1.0
downloads, use `viafold --help` and the [ZIP example](#try-the-bundled-cli-example).

## Install from a wheel

Use a verified wheel for your operating system and CPU with Python
3.11 or later. [Source checks](../.github/workflows/ci.yml) cover Python
3.11 through 3.14, including a free-threaded 3.14 interpreter on Linux.
The [published wheel checks](#platform-scope) cover the minimum and a
recent Python version separately. A wheel bundles the native
executable and a typed standard-library wrapper. A Rust compiler,
Java and R are unnecessary on the destination machine. The
[offline example](python.md#try-a-matrix-offline) includes a small
synthetic map, a scheduled feed and their [notices](../THIRD_PARTY.md).

### From PyPI

Install [Viafold 0.1.0](https://pypi.org/project/viafold/0.1.0/) with
[uv](https://docs.astral.sh/uv/) in your project. In a new empty
directory, run `uv init --bare` first. On a
[supported platform](#platform-scope), this installs the library
and the native command together.

```sh
uv add "viafold==0.1.0" --no-build
uv run --offline --no-sync viafold --version
```

Expect `viafold 0.1.0`. Run the [two departures](python.md#try-a-matrix-offline)
with `uv run --offline --no-sync python`. Check the first row for
`[15, 35]` and the second for `[None, None]`. To use an existing Python
3.13 interpreter, add `--python 3.13` to both `uv init` and `uv add`.
If there is no compatible wheel, use the [standalone command](#install-the-standalone-command)
or [build from source](#build-from-source).

### In an existing virtual environment

Activate the environment and use its Python to install the
[PyPI wheel](https://pypi.org/project/viafold/0.1.0/#files).
The [binary-only option](https://pip.pypa.io/en/stable/cli/pip_install/#cmdoption-only-binary)
stops if your CPU, system or interpreter has no matching build.

```sh
python -m pip install --only-binary=:all: "viafold==0.1.0"
python -c "import sys, viafold; print(sys.executable, viafold.executable())"
```

Both paths should belong to the same environment. If the second
command fails, compare `python -m pip --version` with `python -c "import sys; print(sys.executable)"`
before reinstalling. See the [supported builds](#platform-scope).

### Open the notebook

Save [first-trip.ipynb](https://raw.githubusercontent.com/ToniFdezG/viafold/main/examples/first-trip.ipynb)
in a new directory. You can [read the cells](../examples/first-trip.ipynb)
before running them. From that directory, create a [JupyterLab project](https://docs.astral.sh/uv/guides/integration/jupyter/).
Pin the interpreter on both `uv init` and `uv add` so the resolver
keeps the same Python.

```sh
uv init --bare --python 3.13
uv add --python 3.13 --no-build "viafold==0.1.0" jupyterlab matplotlib
uv run --offline --no-sync python -c "import sys; print(sys.executable)"
uv run --offline --no-sync jupyter lab first-trip.ipynb
```

Select Python 3 and run the first cell. Match its interpreter path to
the path printed by the terminal and check for Viafold 0.1.0. If they
differ, switch the kernel to the project environment before continuing.
Use **Restart Kernel and Run All Cells**. Clear outputs before sharing
the file to remove the local interpreter path.

The two maps use the synthetic street grid and timetable bundled
with the wheel. The 07:55 row includes a zero-minute trip to
the origin and a 35-minute journey to Bravo. At 08:00 only the
origin remains reachable. In the detailed search, requiring 301
seconds to change buses rules out the five-minute connection.
[Check the individual legs](first-journey.md#compare-a-departure-with-a-deadline).
JupyterLab and Matplotlib are optional. [Run the matrix in a terminal](python.md#try-a-matrix-offline)
with just Viafold.

### From a local file

Check the SHA-256 against a trusted record. Place a single matching
wheel under `dist/`. Choose one installation method.

```sh
# Add the library and command to an existing Python application.
uv add ./dist/*.whl
uv run viafold --version
```

```sh
# Use an existing Python 3.13 without changing a project.
uv run --offline --no-index --no-build --no-project --python 3.13 \
  --with ./dist/*.whl viafold --version
```

```sh
# Install only the command in an isolated tool environment.
uv tool install ./dist/*.whl
viafold --help
```

In a shell without wildcard expansion, substitute the wheel filename.
Run `uv add` in your application, outside the Viafold source tree.
If you already have a `pyproject.toml`, skip `uv init`. For an offline
install, run `uv add --offline ./dist/*.whl` with the other dependencies
available locally. Use `--no-cache` if the cache is read-only.
With several interpreters installed, use the same `--python` option
for project creation, installation and the first run. For example,
`uv add --offline --python 3.13 ./dist/*.whl` selects Python 3.13.
For a first check without a project, use the offline command with
an installed Python 3.13.
[Try the matrix](python.md#try-a-matrix-offline) with the same wheel.
An isolated tool installation puts the command on the tool path.
Use a project environment to import the module in your application.

## Verify an offline installation

From a checkout, use an already installed Python interpreter and
[the consumer check](../scripts/check_wheel.py). Place one trusted
wheel in each directory. Verify checksums separately before running
downloaded code.

```sh
uv run --offline --no-project --python 3.13 python -IB scripts/check_wheel.py dist/*.whl
uv run --offline --no-project --python 3.13 python -IB scripts/check_wheel.py \
  dist/*.whl --previous previous/*.whl
```

The first command checks the wheel records and compares the candidate's
Python modules, typing marker, example files and notice texts against
the checkout. It checks the dependency graph against the
[reviewed inventory](../THIRD_PARTY.md#binary-distribution-terms)
without running Cargo. Run this check at the packaging revision.
The script creates a temporary project outside the checkout with
`uv init --bare --offline` and adds the wheel by its local path.
It passes the installed interpreter explicitly and skips initialization
on subsequent installs. The consumer runs with an empty executable
search path and an isolated interpreter. It uses no package index,
compilation, persistent cache or downloads. It checks the installed
paths, Python files, package data, version and binary digest.
The candidate must match the checkout's
[project page](#check-the-python-project-page). The script runs
its first Python block from an empty directory and checks stdout
exactly. Then it repeats the block and the line closure together
and builds a new network from the two synthetic inputs using the
local-data instructions. The same check runs all four Python examples
in the [Viafold skill](agents.md). Its local-data steps rebuild and
reopen a graph using only the two inputs in the wheel.
A Python audit hook rejects socket use inside these blocks. The
native CLI runs locally. This check does not provide OS-level
network isolation.
It also builds the [transfer graph](first-journey.md)
and verifies [two matrix rows and the deadline](../examples/transfer.py)
and the 10- and 40-minute isochrones.

The second command installs the previous build, the candidate and the
previous build again in one environment. The two wheels must have
different executables and support the same saved graph. Each script
run checks the installed binary against its wheel. The graph must
remain byte-identical. Two previews can have the same version and
filename. Keep them at distinct paths so the package manager can
identify the correct hash. With `--previous`, check the installed
[client against both commands and graphs](upgrading.md#rehearse-a-switch)
over the stream and HTTP. Use two trusted, compatible wheels and
allow local loopback connections for this test. Registry
version selection requires a separate check after publication.

## Check the Python project page

Use a verified preview wheel built at the checkout revision.
The [package description](../python/PYPI.md) is separate from the
repository README. Render the Markdown **from the wheel** with the
[PyPA renderer](https://pypi.org/project/readme-renderer/).

```sh
./scripts/with_release_tools scripts/check_project_page.py dist/*.whl
```

[Check the metadata and rendered content](../scripts/check_project_page.py)
before [running the examples](#verify-an-offline-installation).
The renderer is a development dependency. CI verifies headings,
the calculation table, the example text, linked badges, alternative
text and local targets. It checks revision pins and local headings
without depending on an external host. Check the public URLs and
rendering separately before a release.

For an additional local check, run Twine in strict mode on the same
wheel. This reads the metadata without uploading the file.

```sh
./scripts/with_release_tools -m twine check --strict dist/*.whl
```

The [review environment](../scripts/with_release_tools) uses CPython
3.13. On Windows it builds one Markdown extension, `comrak` 0.0.16,
from source, which requires Rust on the build host. The extension and
Twine are absent from Viafold's runtime dependencies. The consumer
installation always disables source builds.

Keep the documentation, assets and examples in a reviewed commit
before updating the full revision in the page and the Examples URL
in [pyproject.toml](../pyproject.toml). For a release, pin them to
the corresponding release content. Check the install command against
the approved artifact and retain the upload guard throughout preview.
For a distribution build use the [exact revision](#test-distribution-metadata)
when invoking the page and wheel checks.

Review the rendered page with and without images on phones and desktop,
in both color schemes. Keep the viewport, renderer version, screenshots
and wheel digest with the local review. Track first-time usability
separately. Ask a new reader to reproduce both departures, explain
both missing values and find the local-data instructions without coaching.

## Install the standalone command

Use a trusted Viafold ZIP for your operating system and CPU if you
only need the command line. The ZIP contains the native executable,
all license notices, a CycloneDX dependency inventory and the
[offline example](#try-the-bundled-cli-example). Running
the command requires neither Python nor Rust. Choose the ZIP whose
name ends in your [platform tag](#platform-scope) and its matching
`.zip.sha256` file from [GitHub Releases](https://github.com/ToniFdezG/viafold/releases/tag/v0.1.0).
You can also [build the ZIP locally](#build-a-command-archive).

Keep each build in a separate directory. On macOS or Linux, place
one ZIP and its matching `.zip.sha256` file in `dist`. Compare the
hash with a trusted source first. A checksum distributed with the
archive can detect damage but cannot identify its publisher.

```sh
(cd dist && shasum -a 256 -c ./*.zip.sha256)
install_dir=$(mktemp -d)
unzip -q ./dist/*.zip -d "$install_dir"
"$install_dir/viafold" --version
```

On Windows, download `viafold-0.1.0-win_amd64.zip` and compare
the first command's output with the verified [manifest](#platform-scope).
Only after it matches, extract with PowerShell into a new directory.

```powershell
Get-FileHash -Algorithm SHA256 .\viafold-0.1.0-win_amd64.zip
Expand-Archive -LiteralPath .\viafold-0.1.0-win_amd64.zip -DestinationPath .\viafold
.\viafold\viafold.exe --version
```

Keep the notices with the command. Use the full path to `viafold` or `viafold.exe`
when [building a graph](#your-first-network) or
[starting the server](http.md#start-a-server). If you need to roll
back, select the previous directory. Keep the previous graph too
if the [release notes](../RELEASES.md) require rebuilding.

### Try the bundled CLI example

Run the following commands in the directory you just extracted.
Choose a new graph path. Keep the two input files together in
`example/input`. The requests come from the archive and require
no download, repository or interpreter.

```sh
cd "$install_dir"
./viafold build example/input demo.viafold
./viafold stream demo.viafold < example/transfer.ndjson
```

On Windows open **Command Prompt** in the extracted folder.
Use `cmd.exe` for the input redirection on the second line.

```bat
viafold.exe build example\input demo.viafold
viafold.exe stream demo.viafold < example\transfer.ndjson
```

The first two rows contain `[15, 35]` and `[null, null]` minutes.
The traveler starting at 08:00 cannot board the first bus in time.
A missing journey is distinct from a trip taking zero minutes.
After the matrix end record, the forward and reverse journeys both
arrive at 08:30:01. The latest departure is 07:58:58.
[Inspect the transfer](first-journey.md#compare-a-departure-with-a-deadline)
or [build from local data](#your-first-network).

### Build a command archive

From a checkout with one [verified wheel](#build-from-source)
in `dist`, use the packaging interpreter on the same platform.

```sh
uv run --no-project --python 3.13 python -IB scripts/package_cli.py dist/*.whl
uv run --no-project --python 3.13 python -IB scripts/check_cli.py dist/*.zip
```

The [builder](../scripts/package_cli.py) verifies the wheel records,
version, platform tags, dependency graph, notices and example files.
The builder compares each archived file with the wheel before
replacing the ZIP and checksum. Repacking the same wheel uses fixed
timestamps and modes. Recompiling the same version can change the
executable or dependency metadata.

The [consumer check](../scripts/check_cli.py) compares the candidate's
dependency graph, notice texts and example files with the checkout
before extraction. It then empties the command search path, builds the
[transfer graph](first-journey.md) from the extracted example in a
temporary directory and checks the matrix, stream terminator and
two journeys. To switch between builds, put
a compatible earlier ZIP with a different executable and its
checksum in `previous`. Use a separate directory even when the file
names match.

```sh
uv run --no-project --python 3.13 python -IB scripts/check_cli.py \
  dist/*.zip --previous previous/*.zip
```

This runs the previous, candidate and previous commands on a
byte-identical saved graph. Build each archive with its own packaging
scripts. The rollback test accepts the smaller notice list from
`b5646b3` only for the previous command. It checks the complete
[current list](../THIRD_PARTY.md#binary-distribution-terms) for
the candidate. Verify a rollback archive against its own trusted
revision and digest. Its notices and inputs can differ from the
current checkout. The test does not update a running service.
[Drain outstanding requests](http.md#stop-a-server) before switching.

## Build from source

Use [rustup](https://rustup.rs/) and a C linker. Install Apple's Command
Line Tools on macOS. The [toolchain file](../rust-toolchain.toml) pins
the compiler. Use the root of a clean checkout in a POSIX shell.

```sh
git clone https://github.com/ToniFdezG/viafold.git
cd viafold
. ./scripts/env.sh
./scripts/demo
```

For a durable CLI from this checkout use

```sh
cargo install --locked --path .
viafold --version
```

To build a wheel for the current host install uv, then run

```sh
./scripts/package
uv run --no-project --python 3.13 --with ./dist/*.whl python -IB scripts/check_install.py
uv run --no-project --python 3.13 --with ./dist/*.whl python -IB scripts/check_readers.py
```

The packaging script remaps compiler paths, normalizes local file IDs
in the CycloneDX inventory and verifies notices, hashes, executable
permissions and Python module inclusion. It writes into `dist/`.
Use `--out-dir PATH` to keep revisions separate. Verify trusted hashes
before installing artifacts. A local preview can share the version
of a release. Record the Git revision and wheel digest to identify a specific
build. Use a fresh environment when comparing revisions.

## Prepare a local candidate

Record the commit and the hashes of the wheel and standalone ZIP.
Keep these local builds separate from the [published files](#platform-scope).

From a clean checkout with the pinned compiler, Cargo dependencies
and uv, choose a **new** directory for each build. These steps do
not publish anything.

```sh
. ./scripts/env.sh
./scripts/with_release_tools scripts/prepare_candidate.py --out-dir dist/preview
(cd dist/preview && shasum -a 256 -c SHA256SUMS)
```

The [preparation script](../scripts/prepare_candidate.py) builds the
wheel, derives the ZIP, checks the rendered project page and runs both
offline consumer checks. Building can download dependencies. The consumer
tests use a fresh directory, a local wheel or ZIP and an empty tool
search path. Add `--previous previous/dist` to rehearse replacement
and rollback using a compatible earlier pair and its ZIP checksum.
Keep the earlier build in a separate directory.

The directory contains the wheel, the command ZIP, its `.zip.sha256`
file and a `SHA256SUMS` list for both archives. `CANDIDATE.json`
records the revision, version, Python interpreter, platform tag, system,
architecture and both hashes. It is an unsigned local test record.
Compare the hashes to an independently trusted source before running
downloaded files.

Before writing the record, the [pair check](../scripts/package_cli.py)
compares every file in the command ZIP with the corresponding wheel
member, including the executable and the exact inventory. It checks
the member list and permissions. This works on a different host
without extracting or running the command. Test installation and
rollback on the target system as well.

Rebuilding the same commit can produce different hashes. On macOS,
two clean builds of `94975c9` in different directories differed in
48 of 8,852,896 executable bytes. All differences were in the Mach-O
UUID and the code signature slot for the first page. In the inventory,
the creation time, serial number and format of the root package ID
also varied. All 95 component identities and 194 dependency edges
matched. An ad hoc signature on a local build does not authenticate
its publisher.

Maturin [checks the platform](https://www.maturin.rs/distribution.html)
during packaging. A plain `linux_x86_64` wheel is unsuitable for
PyPI. Inspect the resulting [compatibility tag](https://packaging.python.org/en/latest/specifications/platform-compatibility-tags/)
and test on the claimed systems. Do not relabel an unverified binary.
Follow the [publication checklist](#before-publishing) before changing
the preview guards.

## Test distribution metadata

The default build and `pyproject.toml` always require the
[`Private :: Do Not Upload` classifier](https://packaging.python.org/en/latest/guides/writing-pyproject-toml/#classifiers).
Prepare distribution files separately. The following commands build
and check a **registry-ready wheel** in a new directory. They make
no upload. Run them in a clean checkout at the reviewed commit.

```sh
. ./scripts/env.sh
revision=$(git rev-parse HEAD)
./scripts/with_release_tools scripts/prepare_candidate.py --out-dir dist/distribution \
  --distribution-revision "$revision"
./scripts/with_release_tools scripts/check_project_page.py dist/distribution/*.whl \
  --distribution-revision "$revision"
uv run --offline --no-project --python 3.13 \
  python -IB scripts/check_wheel.py dist/distribution/*.whl \
  --distribution-revision "$revision"
```

The [metadata conversion](../scripts/release_metadata.py) starts with
a guarded wheel. It removes the private classifier from the distribution
copy, pins the documentation to the build commit and replaces the local
installation steps with the exact version from Cargo. The build writes
the updated wheel record before consumer tests. It never edits the
source manifest. The ordinary checks reject distribution metadata and
the distribution checks reject previews.

The clean install resolves the package by name and version against
the local directory with indexes, downloads and compilation disabled.
Add `--previous previous/dist` to the preparation command to test
rollback by file path as well. A public PyPI install remains a
separate check. Never mix a preview and distribution in one directory.
The filenames can be identical. Keep the `kind` field in
`CANDIDATE.json` with the hashes.

## Recover from a failed request

These diagnostics are in the development build. The 0.1.0 downloads
may only report a general failure. Use a matching command and Python
package when testing recovery. In all versions, wait for the complete
response before accepting a result.

| Code | CLI exit if the command stops | How to recover |
| --- | ---: | --- |
| `graph_missing` | 10 | Verify the graph path and the working directory. For a named HTTP graph check the directory of the manifest. |
| `graph_archive` | 11 | A ZIP signature appeared in place of a saved graph. For a GTFS feed, [check the ZIP](#check-one-feed-before-building) and [build with an OSM PBF](#your-first-network). Open the resulting `.viafold` file. |
| `graph_version` | 12 | Use a compatible Viafold version or rebuild from the original inputs at a new path. Keep the existing graph for rollback. |
| `graph_unreadable` | 13 | Check file permissions, graph limits and integrity. Restore a verified copy if needed. |
| `engine_interrupted` | 14 | Discard partial results. Reconnect or open a fresh network. Check for side effects before repeating a command. |
| `invalid_query` | 15 | Check the [operation, field names, types and size](protocol.md). Send a corrected request. |

Graph codes describe opening an existing graph. Recognizing a ZIP
signature does not validate the archive. A server can reject an
oversized graph before reading the signature. Do not share real
inputs, paths or query records in a public report.

- **CLI** reports the code first on standard error when a command
  stops with one of these statuses. The `stream` command keeps running
  after a [rejected line](protocol.md#errors). Inspect each reply.
  A killed process may leave just a signal or a truncated stream.
- **Python** provides [`error.code` and `error.recovery`](python.md#streams-errors-and-cancellation).
  A malformed request raises `QueryError`. A cold graph that fails
  to load over HTTP raises `SnapshotUnavailableError`.
- **HTTP** preserves the [status and response body](http.md#handle-failures).
  Inspect `Viafold-Error` and `Viafold-Recovery` when present. An
  [unknown ID](graphs.md) differs from a missing file for a known ID.
- **Rust** exposes [`NetworkError::kind()`](../crates/kernel/src/error.rs)
  on the kernel readers, including [`GraphFile::open`](#pin-an-open-graph).
  Its display text can include a private path. Keep it local.

In the [first example](first-journey.md), the 08:00 matrix row
contains two unreachable destinations. Accept it only after the
final row count agrees. A failed operation supplies no result,
even if it produced rows before the error.

## Your first network

Follow the [worked tutorial](first-journey.md) for expected results
and a line closure on the same graph.

This uses generated data and the two scheduled vehicles in the
[fixture](../tests/fixtures). With the command available, run

```sh
D=$(mktemp -d)
cp tests/fixtures/grid.osm.pbf tests/fixtures/fixture.zip "$D/"
viafold validate "$D/fixture.zip"
viafold build "$D" "$D/demo.viafold"
viafold stream "$D/demo.viafold" < examples/transfer.ndjson
```

For a new dataset create a separate directory with a single OSM PBF
and optional GTFS ZIPs. Every feed needs an unambiguous file stem.
For example, a route filter for `service.zip` uses `"feed": "service"`.
If you rename the ZIP before importing it, update your filters too.
Use trusted files, record their checksums and keep inputs outside
version control. A street-only graph supports walk, bike and drive.
For transit, verify the service calendar, agency time zone and
[transfer rules](protocol.md#calendars-and-transfer-rules).

Choose a **new output path** ending in `.viafold`. The CLI uses
same-directory hard links for exclusive publication. Keep the previous
graph available to current readers. To upgrade, build a new graph from
source, check `info`, replay known queries, then switch your application
and restart readers. See [graph migrations](../RELEASES.md).
New builds write format 8. Format 7 also loads and preserves
[its original precision](stations.md#reading-existing-graphs).

The [access profile](stations.md#choose-a-profile) defaults to
`standard`. Set `viafold build input step-free.viafold --profile step_free`
to avoid reported barriers, or `--profile wheelchair` to require
positive GTFS declarations as well. Choose the profile before building.
Check it later with `info`.

### Reuse a saved graph after checking its inputs

Use a **dedicated path** for a network that is rebuilt frequently
from a stable, trusted directory. One cache path holds one base graph.
Choose separate paths to keep several profiles or versions. For an
immutable deployment, keep using a new output path and explicit
[upgrades](#your-first-network).

Pass `--reuse` from the first import onward. The first call below
prints `{"status":"created"}`. The second prints `{"status":"reused"}`.
Changing the profile prints `{"status":"rebuilt"}`.

```sh
D=$(mktemp -d)
mkdir "$D/input"
cp tests/fixtures/grid.osm.pbf tests/fixtures/fixture.zip "$D/input/"
viafold build "$D/input" "$D/service.viafold" --reuse
viafold build "$D/input" "$D/service.viafold" --reuse
viafold build "$D/input" "$D/service.viafold" --reuse --profile step_free
```

The status is the only JSON object on standard output. Review warnings
on standard error. Without `--reuse` an existing file still causes an
error, including one managed by the cache. Use
[Python](python.md#reuse-the-import-between-runs) or call the Rust
library directly.

```rust
use viafold::{BuildStatus, Engine, kernel::BuildOptions};

fn start() -> Result<Engine, String> {
    let mut options = BuildOptions::default();
    options.n_threads = 1;
    let (engine, status) =
        Engine::build_cached("input", "service.viafold", &options)?;
    if status == BuildStatus::Reused {
        println!("Loaded the verified graph");
    }
    Ok(engine)
}
```

| Status | What happened |
| --- | --- |
| `created` | Imported the sources and published a new file without replacing an existing entry. |
| `reused` | Loaded the graph, checked its format and checksum and matched every selected input. No graph write. |
| `rebuilt` | Verified the previous managed graph and atomically replaced it after a successful import. Existing readers keep their graph. |

Viafold checks the **contents** of the selected PBF, the active elevation
raster and every GTFS archive. Input names and order matter. A different
feed stem can change scoped identifiers and the filesystem listing order
can affect ties. An unchanged input directory can move. A timestamp change
alone between calls has no effect. Every import option, including reader
count, the Viafold version, the import revision and the graph format enter
the key. The key is a digest. It does not contain the source directory.

Each lookup reads all the selected input bytes. Use `Engine::load` when
you already know which immutable graph to open. The [checks](../tests/build_cache/reuse.rs)
cover same-size replacements with preserved timestamps, active settings,
concurrent builders, damaged files and a failed refresh.

Keep inputs stable throughout a call. Use a private local directory
with file locking, hard links and atomic rename. Builders for a path
wait on a zero-byte `.lock` sibling. Leave it in place. Process exit
releases the lock. A crash can leave a `.part` sibling which lookups
ignore. Allow space for both the old and new graph during a rebuild.

Viafold refuses an ordinary graph, a derived graph, damaged data and
links at the target or lock. Move an unusable file aside after stopping
writers, or choose another path. To evict an entry, stop writers and
remove only that managed graph. Do not mix independent file replacements
with this operation. HTTP queries never invoke the importer.

### Walk around an outdoor pedestrian area

Some [OSM multipolygons](https://wiki.openstreetmap.org/wiki/Relation:multipolygon)
describe a pedestrian square on a relation. Its outline can consist of
several ways without their own highway tags. Use an opt-in build to
follow the outside of such a square. Compare two graphs before using
the extra links. A new nearest street can change how a stop or an
address connects to the network.

```sh
D=$(mktemp -d)
cp tests/fixtures/areas.osm.pbf "$D/"
viafold build "$D" "$D/plain.viafold"
viafold build "$D" "$D/rings.viafold" --pedestrian-boundaries
for graph in plain rings; do
  viafold stream "$D/$graph.viafold" <<'END'
{"op":"route","date":20260715,"at_s":28800,"origin":[-77.030,38.903],"destination":[-77.018,38.903],"mode":"walk","limits":{"max_snap_m":5,"walk_minutes":30}}
END
done
```

With a five-metre [projection limit](protocol.md#check-projections),
the ordinary build gives a null candidate. The second graph connects
a short footway to the street grid along the perimeter. The journey
takes 1,129 seconds and both street gaps are zero. Without the limit,
the first graph can charge a long straight connector. Neither a short
gap nor a mapped boundary guarantees a usable crossing.

- The relation must have `type=multipolygon` and
  [`highway=pedestrian`](https://wiki.openstreetmap.org/wiki/Tag:highway%3Dpedestrian).
  `area` can be absent or `yes`. Every member must be a way with an
  explicit `outer` or `inner` role. All rings must close. Missing nodes,
  shared ring vertices and repeated segments disqualify the relation.
- Only outer ways can gain access, on foot in both directions. Existing
  routable ways retain their own rules. Small components can now
  survive pruning, including streets usable by bicycle because a
  bicycle can be walked along the perimeter. Inner rings receive no new
  links. The builder follows consecutive map nodes, with no shortcuts
  across the interior or between disconnected rings.
- The [eligibility checks](../crates/kernel/src/street/build/areas.rs)
  reject, among other cases, a restricted outer member or node, a barrier,
  a conditional foot rule, an ambiguous level or `abandoned=yes`.
  [Step-free filters](stations.md#choose-a-profile) apply as well.
  The check covers topology. It cannot certify polygon geometry, the
  absence of obstacles or public access.

Set `pedestrian_boundaries=True` in [Python](python.md#first-query).
In Rust, set `viafold::kernel::BuildOptions::pedestrian_boundaries`
and call `Engine::build_with_options`. The extra PBF pass runs only
when enabled. Save the build options alongside the input manifest.
The graph stores the resulting edges. Rebuild to change this choice.
See the [comparison with OpenTripPlanner](accuracy.md#test-a-pedestrian-perimeter).

### Check one feed before building

Run `viafold validate FEED.zip` on a trusted local GTFS Schedule archive.
Exit 0 means no blocking loader errors. Exit 2 means at least one HIGH
issue. Both return one JSON object with complete `high`, `medium`, `low`
and `unknown` counts plus up to 64 `issues`, highest priority first.
Each issue contains the table, CSV record (header 1, whole table 0),
field, kind and priority. The report omits row values and paths. Exit 1
signals a failed check such as an unreadable ZIP. Discard its output.

The `population` object records how many valid stop positions the
offline [GPWv4.11 mask](../THIRD_PARTY.md#population-screening-for-gtfs-stops)
could assess. `checked` includes the `flagged` subset in sparse cells.
`uncovered` counts positions with no estimate. Invalid coordinates
retain their own diagnostics. Optional indoor nodes without a position
are skipped. The mask is shared within a process and needs no download.

A medium `SuspectStopLocationError` can indicate a sparse cell or
invalid coordinates. Check the original location before editing the
feed. The estimate uses 2015 data and quarter-degree cells. A rural
stop can be legitimate. Population does not affect graph construction,
trip selection or travel times.

The checks mirror the native loader's single-feed diagnostics. Expect
further checks at build time for calendars, transfer rules, identifiers
and cross-feed compatibility. Validation does not establish full GTFS
compliance or street connectivity. The bounded sample limits output size,
while the validator still reads a whole feed and collects its diagnostics.
For the Rust API call `viafold::validate_gtfs(&bytes)`. For Python see
[checking feeds](python.md#checking-feeds). No HTTP endpoint reads files.

## Embed Rust

For a sibling checkout, add the following dependency to the consuming
project's Cargo.toml. Pin the source revision in your build system.

```toml
[dependencies]
viafold = { path = "../viafold", default-features = false }
```

This minimal build excludes both HTTP and Parquet. Add
`features = ["parquet"]` to that dependency for compressed table
exports without HTTP. Default wheels and CLI builds include both.

Run the [typed example](../examples/transfer.rs) in the Viafold checkout
with the fixture created above.

```sh
cargo run --locked --example transfer -- "$D/demo.viafold"
cargo doc --locked --workspace --no-deps
```

`Engine::load` owns a graph. Reuse an `&Engine` or share
`Arc<Engine>` across threads. Set explicit concurrency and memory limits.
Use the `_with_cancel` variants of route, plan, via, matrix, journey
matrix, accessibility and reach to stop an individual request. Keep
one token per request. Clone it to signal cancellation from another
thread. To bound work using a monotonic timer, pass
`viafold::CancelToken::with_deadline(std::time::Instant::now() + budget)`
with a `std::time::Duration`. A cancellation is an error. Discard any
partial rows. See [the executable examples](../tests/cancellation.rs).

The lower-level `viafold::kernel` API and `Engine::network()` give
access to [advanced analysis](advanced.md) on the same graph.

### Share routing threads

Set `Engine::with_routing_threads` before sharing the engine or
applying realtime updates. For example, with four application workers
and a budget of six routing threads, use

```rust
use std::{path::Path, sync::Arc};
use viafold::Engine;

fn shared_graph(path: &Path) -> Result<Arc<Engine>, String> {
    let graph = Engine::load(path)?.with_routing_threads(4, 6)?;
    Ok(Arc::new(graph))
}
```

Limit the number of callers separately. Each active caller always
has its own thread. The two spare threads are available across all
calls and subsequent realtime views, including a request still using
an older view. A query can run with fewer workers than `limits.threads`.
The first argument must be positive. The second includes all calling
threads and must be at least as large. Set them equal to run on the
application's own fixed pool. Without this setting embedded calls
retain their per-call limits.

The first parallel query leaves a share for subsequent calls. With
four callers and six threads it can use at most two, even when idle.
A call requesting fewer threads leaves its surplus for later callers.
Starting more than four callers would add their own threads. It cannot
increase the pool of two extras.

An active matrix can hold its reservation between rows. Keep sinks
short and give each caller a deadline. Resource checks still use the
requested maximum. A busy service cannot bypass a memory check.
The budget excludes graph construction and calls to the raw kernel.

If the operating system refuses an extra thread, the [kernel](../ARCHITECTURE.md#parallel-jobs)
finishes the unstarted jobs on the caller. A refusal can make
the call slower. It preserves input order and sampling. The
reservation still lasts until the prepared query ends. A later
batch can try to start workers again.

### Share capacity across networks

Use one `RoutingBudget` for several engines. Bound the total number of
calls across all of them. The budget counts extra computation threads.
It never spawns threads or queues requests. For example, an application
with four worker threads can allow two extra threads in total.

```rust
use viafold::{Engine, RoutingBudget};

fn share(first: Engine, second: Engine) -> Result<[Engine; 2], String> {
    let budget = RoutingBudget::new(4, 6)?;
    Ok([first, second].map(|graph| graph.with_routing_budget(&budget)))
}
```

Clone the same budget when adding a graph or replacing a revision.
A fresh `RoutingBudget::new` creates an independent allowance. A
realtime view keeps the budget of its base at creation. Reassigning
one engine leaves earlier views and active callers alone. Assign the
budget before serving requests to include those older readers.
Use [separate admission](http.md#capacity-and-privacy) for loading,
query count and memory. The [reservation tests](../tests/support/parallelism.rs)
exercise simultaneous readers and release on cancellation.

### Pin an open graph

When loading operator-managed files, use `viafold::kernel::GraphFile`
to check the saved size and header before allocating the network.

```rust
use std::path::Path;
use viafold::{Engine, kernel::{GraphFile, GraphRevision}};

fn load(path: &Path, max_bytes: u64) -> Result<(GraphRevision, Engine), String> {
    let file = GraphFile::open(path, max_bytes).map_err(|e| e.to_string())?;
    let revision = file.revision();
    let graph = file.load().map_err(|e| e.to_string())?;
    Ok((revision, Engine::new(graph)?))
}
```

The size limit includes the header. Reserve space separately for decoded
tables, temporary buffers and indexes. Use regular files in a trusted
directory. Publish a complete replacement with `Network::save`. Keep
each published file immutable. The open descriptor continues reading
the selected revision even after the name points to another one.

An unchanged header allows a trusted publisher's reader to skip work.
It includes a non-cryptographic checksum. Only `load` checks the payload
and tables. Keep the last working graph until the new one has loaded
and passed application validation. [Tests](../crates/kernel/src/saved/tests/file.rs)
cover same-size replacements, size limits and invalid contents.

## Verify the Rust packages

For a preview install, use a checkout or the [standalone command](#build-a-command-archive).
To inspect a possible Rust distribution, start with a clean clone.
Use the pinned toolchain and cache the locked dependencies first.

```sh
. ./scripts/env.sh
cargo fetch --locked
D=$(mktemp -d)
uv run --no-project --python 3.13 python -IB scripts/check_crates.py \
  --out-dir "$D/crates"
```

[The check](../scripts/check_crates.py) selects tracked files from the
two Cargo manifests, copies the shared notices into each package
and uses Cargo offline. It compares all source files with the staged
copies and checks the normalized manifests, dependency locks and
notice inventory before running code. The workspace stays unchanged.
The optional output directory must be new. Omitting `--out-dir`
discards the archives after verification. Save the two printed SHA-256
digests with the source revision.

The kernel library builds separately. Its unit tests use the synthetic
fixtures from `viafold`. To inspect both packages, extract the main
crate first, then place the extracted kernel directory at
`crates/kernel` under that root. The check uses that layout to run the
two test suites. It installs a debug command into a fresh directory
and verifies the [transfer example](first-journey.md#compare-a-departure-with-a-deadline)
with no executables on the search path.

Both preview manifests keep `publish = false`. The normalized dependency
pins the exact kernel version. The local check patches registry
resolution to the matching extracted kernel because it is unpublished.
These packages test source contents, compatibility and installation.
A registry release will need separate resolution and installation checks
against the published kernel, including the registry checksum.

## Platform scope

The [Docker image](docker.md) supports Linux AMD64 and ARM64. Its
container revision `0.1.0-r1` includes `demo` and per-command help.
Use the [index digest](docker.md#pin-the-image) to identify the build.

The [0.1.0 build](https://github.com/ToniFdezG/viafold/actions/runs/52825307756)
used [`c2ab2f8`](https://github.com/ToniFdezG/viafold/commit/c2ab2f8f34dcde46a8bb3ff0281569eafc223333)
for all six packages. [Fresh installations](https://github.com/ToniFdezG/viafold/actions/runs/52828624271)
checked the published ZIP and PyPI wheel on each host below. Both
delivered the same executable and ran the bundled examples.
The platform tag in a filename does not establish support for every
version of an operating system.

| Test host and job | CPU | CPython | Platform tag |
| --- | --- | --- | --- |
| [Ubuntu 24.04.5 LTS](https://github.com/ToniFdezG/viafold/actions/runs/52828624271/job/163532349389) | x86_64 | 3.13.16 | `manylinux_2_34_x86_64` |
| [macOS 15.8.3](https://github.com/ToniFdezG/viafold/actions/runs/52828624271/job/163532348845) | arm64 | 3.13.17 | `macosx_11_0_arm64` |
| [Windows Server 2025](https://github.com/ToniFdezG/viafold/actions/runs/52828624271/job/163532349357) | x86_64 | 3.13.17 | `win_amd64` |

The [release manifest](https://github.com/ToniFdezG/viafold/releases/download/v0.1.0/PROVENANCE.json)
lists SHA-256 values for each ZIP and wheel. The [release notes](../RELEASES.md#010)
record the reviewed manifest digest. PyPI also provides an attestation
for each [wheel](https://pypi.org/project/viafold/0.1.0/#files). The macOS binary has an ad hoc
signature without an Apple Developer ID. The Windows executable has no
Authenticode signature.

On macOS 26.6 arm64, clean PyPI installs with CPython 3.11.17,
3.11.18, 3.13.16, 3.14.8 and 3.15.3 reproduced both [matrix rows](python.md#try-a-matrix-offline)
and the 08:30:01 arrival. On 3.13.16, 39 [installation tests](../scripts/check_install.py)
and 27 [reader tests](../scripts/check_readers.py) passed, including
concurrent queries on loopback.

The [first-use workflow](../.github/workflows/first-use.yml) tests the
0.1.0 downloads independently of new source builds. It extracts the
ZIP with `unzip` or `Expand-Archive`, runs the documented shell
commands and compares the executable with PyPI installs on CPython
3.11 and 3.15. It also executes [the notebook](#open-the-notebook)
on Linux with Python 3.13. [Reproduce the checks](releasing.md#repeat-first-use-checks).

### Local installation and rollback

The [platform check](../.github/workflows/platforms.yml)
retrieves the previous release from GitHub and PyPI before testing
the candidate. [Verify the rollback pair](releasing.md#verify-the-rollback-pair)
against the reviewed manifest. Each installed client must work with
the old and new commands on both saved graphs. Restore the earlier
wheel and require the original executable hash and unchanged graph
bytes. See [the tested versions](upgrading.md#rehearse-a-switch).
[Earlier checks](https://github.com/ToniFdezG/viafold/actions/runs/52597287347)
at `b5646b3` used `5201703` for rollback.

[Regular Linux CI](../.github/workflows/ci.yml) also runs the wheel
with CPython 3.11 through 3.14 and free-threaded 3.14. On a separate
macOS 26.6 arm64 host, the wheel at `9e12058` passed the offline
install check and 65 installed tests on each of CPython 3.11.17,
3.12.15, 3.13.16, 3.14.8 and free-threaded 3.14.8. Test the specific
wheel, interpreter and OS you plan to deploy. These checks
use local packages. They do not cover registry installation, signing
by a publisher or cross-compilation. Review [privacy and deployment](../SECURITY.md)
before serving data.

The [concurrent reader checks](measurements/graph-admission.md#verify-the-integrated-preview)
used the local macOS pair. A second build from a clean checkout
reproduced the examples, notices and dependency graph. Its executable
differed in 48 bytes in the Mach-O build UUID and ad hoc signature.
The inventory also records its own identifier and timestamp.
Verify each archive against the hash for that specific build.

## Before publishing

1. Keep the candidate record from a clean commit. Retain the matching
   [notices](../THIRD_PARTY.md#binary-distribution-terms), inventory and
   hashes for each platform. Routine CI discards the files. Use the
   [release procedure](releasing.md#retain-one-approved-build) to
   retain one verified set from an approved commit.
2. Check the [rendered project description](#check-the-python-project-page),
   [skill](agents.md) and [release notes](../RELEASES.md). Track a first
   reader's experience with the example and local data separately.
3. Confirm control of the PyPI project name, the intended publisher,
   the release commit and explicit approval for each destination.
   Keep the preview guards until then. A missing registry page does
   not establish ownership. [A pending PyPI publisher](https://docs.pypi.org/trusted-publishers/creating-a-project-through-oidc/)
   cannot reserve a name.
4. After approval, [prepare distribution metadata](#test-distribution-metadata),
   repeat the checks and record the resulting hashes. Keep both
   Cargo publication guards and the ordinary preview classifier.
5. After release, repeat the [first-use checks](agents.md#measure-discovery-separately)
   from the registry and release downloads on clean systems before
   recommending those install commands.
